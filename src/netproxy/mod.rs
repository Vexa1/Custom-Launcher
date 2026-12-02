//! The Roblox asset proxy: routing, certificates, the listener and its diagnostics.
//!
//! This is the whole feature's control surface. The Settings -> Assets card owns one
//! [`Controller`]; everything else (launching, the process watcher, quitting) only calls the
//! small free functions at the bottom, so no code path can forget to undo a system proxy.
//!
//! Rules that hold everywhere in this module:
//!
//! * The master switch is off by default. Off means no listener, no thread and no socket.
//! * The listener binds `127.0.0.1` only; nothing is reachable from the network.
//! * Only Roblox asset and telemetry hosts are decrypted. Every other connection is a blind
//!   tunnel, and a Roblox connection that cannot complete its upstream handshake is tunnelled.
//! * Cookies, tickets and tokens are never copied, logged or stored. Diagnostics are redacted.
//! * The system proxy (the fallback routing method) is only ever changed while Roblox launches
//!   or runs, and is restored from disk on exit, on quit and at the next start after a crash.

pub mod assetmap;
pub mod ca;
pub mod ca_report;
pub mod capture;
pub mod direct;
pub mod dns;
pub mod redirect;
pub mod http;
pub mod route;
pub mod rules;
pub mod server;
pub mod tlshello;
pub mod upstream;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub use rules::DEFAULT_PORT;
pub use upstream::Upstreams;

/// How Roblox is pointed at the listener.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoutingMethod {
    /// Start the player with the conventional proxy variables (Fleasion's default since 2.4).
    /// Scoped to that one process: no system state, nothing to restore.
    #[default]
    EnvProxy,
    /// Point every enabled network service at the listener with `networksetup`. A fallback for
    /// setups where the game ignores the variables.
    SystemProxy,
    /// Point the three Roblox asset hosts at this Mac through a marked `/etc/hosts` block, so
    /// Roblox opens `https://<host>:443`, the helper's relay accepts it and forwards it to the
    /// proxy. The game itself is launched normally: no proxy variable, no system change.
    HostsRedirect,
}

impl RoutingMethod {
    pub fn key(self) -> &'static str {
        match self {
            Self::EnvProxy => "env",
            Self::SystemProxy => "system",
            Self::HostsRedirect => "hosts",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "system" => Self::SystemProxy,
            "hosts" => Self::HostsRedirect,
            _ => Self::EnvProxy,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EnvProxy => "Launch with proxy",
            Self::SystemProxy => "System proxy",
            Self::HostsRedirect => "Hosts redirect",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::EnvProxy => {
                "Starts Roblox with proxy variables for one launch. Nothing on the Mac changes, \
                 so there is nothing to restore if CREBLOX quits."
            }
            Self::SystemProxy => {
                "Points every network service at the listener while Roblox runs, and puts the \
                 previous settings back when it exits. Use this only if the game ignores the \
                 launch method."
            }
            Self::HostsRedirect => {
                "Points only Roblox's asset hosts at this Mac with a marked /etc/hosts block, \
                 and starts the game normally. Needs the helper installed; the block is removed \
                 when Roblox exits, CREBLOX quits, or the proxy stops answering."
            }
        }
    }

}

#[cfg(test)]
mod routing_tests {
    use super::RoutingMethod;

    #[test]
    fn hosts_is_its_own_routing_mode() {
        assert_eq!(RoutingMethod::from_key("hosts"), RoutingMethod::HostsRedirect);
        assert_eq!(RoutingMethod::HostsRedirect.key(), "hosts");
        assert_eq!(RoutingMethod::HostsRedirect.label(), "Hosts redirect");
        assert_ne!(RoutingMethod::HostsRedirect, RoutingMethod::EnvProxy);
        assert_ne!(RoutingMethod::HostsRedirect, RoutingMethod::SystemProxy);
        // Saved settings from before this mode existed still load as they did.
        assert_eq!(RoutingMethod::from_key("env"), RoutingMethod::EnvProxy);
        assert_eq!(RoutingMethod::from_key("system"), RoutingMethod::SystemProxy);
        assert_eq!(RoutingMethod::from_key("anything"), RoutingMethod::EnvProxy);
        assert_eq!(RoutingMethod::default(), RoutingMethod::EnvProxy);
    }

    #[test]
    fn only_the_hosts_mode_names_the_hosts_key() {
        let modes = [
            RoutingMethod::EnvProxy,
            RoutingMethod::SystemProxy,
            RoutingMethod::HostsRedirect,
        ];
        let named: Vec<RoutingMethod> = modes
            .iter()
            .copied()
            .filter(|mode| mode.key() == "hosts")
            .collect();
        assert_eq!(named, vec![RoutingMethod::HostsRedirect]);
        for mode in modes {
            assert!(!mode.label().is_empty());
            assert!(!mode.hint().is_empty());
        }
    }
}

/// What the last launch did. Place id only: the URI carries a ticket and is never stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchRecord {
    pub at: u64,
    pub place_id: u64,
    /// How the URI was handed to Roblox (`open -a`, `open --env`, `launchctl setenv + open`).
    pub method: String,
    pub proxied: bool,
    /// The watcher saw the player log reach the in-game state.
    pub in_game: bool,
    pub close_reason: Option<String>,
    pub close_state: Option<String>,
}

impl LaunchRecord {
    /// One safe diagnostics line: no URI, no ticket, no address.
    pub fn line(&self) -> String {
        format!(
            "place {} — {} ({}) — in-game: {} — closed: {}{}",
            self.place_id,
            self.method,
            if self.proxied { "proxy" } else { "no proxy" },
            if self.in_game { "yes" } else { "not seen" },
            self.close_reason.as_deref().unwrap_or("no"),
            match self.close_state.as_deref() {
                Some(state) => format!(" ({state})"),
                None => String::new(),
            }
        )
    }
}

/// The variables a launched player inherits in [`RoutingMethod::EnvProxy`] mode.
#[derive(Clone, Debug, Default)]
pub struct LaunchRouting {
    pub env: Vec<(String, String)>,
    pub proxied: bool,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub method: RoutingMethod,
    /// Why the launch is not proxied, when the user asked for it to be.
    pub notice: Option<String>,
}

/// One button or switch in the Settings card, run on a worker thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Enable(server::Config),
    /// Applies switches to a listener that is already running, without dropping connections.
    Reconfigure(server::Config),
    Disable,
    TrustCertificate,
    RemoveCertificate,
    TestConnection,
    RepairNetwork,
    ClearCapture,
    ClearDiskCache,
    /// Moves Roblox's `rbx-storage*` out of `~/Library/Roblox` into a timestamped backup.
    ClearRobloxCache,
    /// Puts the newest cache backup back into `~/Library/Roblox`.
    RestoreRobloxCache,
    /// Installs the privileged hosts-redirect helper after macOS's administrator prompt.
    InstallHelper,
    /// Removes the helper's plist, binary and socket.
    RemoveHelper,
    /// Plants the marked `/etc/hosts` block after the proxy and the relay are known to be up.
    EnableRedirect,
    /// Removes the block through the helper.
    DisableRedirect,
    /// Restores the saved copy of `/etc/hosts`, or removes a block left without one.
    RepairHosts,
    TrustRobloxCa,
    RemoveRobloxCa,
    AddRule { asset_id: u64, action: rules::Action },
    RemoveRule(u64),
    SetRuleEnabled(u64, bool),
    DisableAllRules,
}

/// The CA bundle handed to a launched player through `CURL_CA_BUNDLE` / `SSL_CERT_FILE`.
///
/// It is built from Roblox's own `Contents/Resources/ssl/cacert.pem` plus the CREBLOX root, not
/// from the Mac's system list. Roblox 0.660 resets an intercepted connection even with these
/// variables set, so they are a compatibility fallback: the mechanism that makes Roblox trust
/// the proxy is the marked block in its own CA files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrustBundleStatus {
    pub path: String,
    /// `Roblox <version> — <source path> (N certificates)` once built.
    pub source: String,
    pub certs: usize,
    pub root_present: bool,
    pub error: Option<String>,
}

/// Everything the Settings card draws, copied out of the locks once.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub running: bool,
    pub port: u16,
    /// The highest TLS version the listener offers the client; TLS 1.2 while it is off.
    pub max_tls: server::MaxTls,
    pub method: RoutingMethod,
    pub stats: server::Stats,
    pub ca: ca::CaStatus,
    pub system: route::SystemState,
    pub capture_entries: usize,
    pub capture_preview_bytes: usize,
    pub rules: usize,
    pub rules_enabled: usize,
    pub rules_list: Vec<rules::Rule>,
    pub telemetry: Vec<server::TelemetryHit>,
    pub ca_bundle: crate::roblox_bundle::CaBundleStatus,
    pub trust_bundle: TrustBundleStatus,
    /// The listener is tunnelling every `CONNECT` untouched, and why.
    pub passthrough: bool,
    pub passthrough_reason: Option<String>,
    /// The last Roblox launch this process made, for the diagnostics report.
    pub launch: Option<LaunchRecord>,
    /// The last add/remove/re-apply and its exact result, kept across restarts.
    pub last_ca: Option<crate::roblox_bundle::CaStepRecord>,
    pub roblox_running: bool,
    pub fleasion: bool,
    pub notice: Option<String>,
    /// The newest intercepted connections, allowlisted host names only.
    pub connections: Vec<server::ConnRecord>,
    /// The last self-test line: a real request through the listener, trusting only our root.
    pub self_test: Option<String>,
    /// The privileged hosts-redirect helper: installed, running, or why not.
    pub helper: crate::helper::State,
    /// The same state plus socket owner/mode, recorded uid, launchd process and connect error.
    pub helper_report: crate::helper::Report,
    /// The `/etc/hosts` redirect: active, removed, stale or damaged, as the file reads.
    pub redirect: redirect::State,
}

impl Status {
    /// The line that matters most: is Roblox actually using the listener?
    pub fn traffic_line(&self) -> String {
        if !self.running {
            return "The proxy is off.".to_string();
        }
        if self.stats.requests == 0 && self.stats.tunnelled == 0 {
            return "No Roblox traffic seen yet. Launch a game, then come back.".to_string();
        }
        let mut line = format!(
            "{} request(s): {} intercepted, {} tunnelled, {} blocked.",
            self.stats.requests, self.stats.intercepted, self.stats.tunnelled, self.stats.blocked
        );
        if self.stats.replaced > 0 || self.stats.stripped > 0 {
            line.push_str(&format!(
                " {} replaced, {} stripped.",
                self.stats.replaced, self.stats.stripped
            ));
        }
        if self.stats.handshake_no_request > 0 {
            line.push_str(&format!(
                " {} handshake(s) finished without a request.",
                self.stats.handshake_no_request
            ));
        }
        line
    }
}

struct Run {
    shared: std::sync::Arc<server::Shared>,
    handle: JoinHandle<()>,
    port: u16,
}

/// Owns at most one listener and the routing lifecycle. One per process.
pub struct Controller {
    run: Mutex<Option<Run>>,
    /// The direct-TLS backend behind the helper's 443 relay, while Hosts redirect is armed.
    direct: Mutex<Option<direct::Direct>>,
    data_dir: Mutex<PathBuf>,
    /// The last configuration a start or reconfigure applied, so diagnostics can report the
    /// TLS ceiling even while the listener is off.
    last_config: Mutex<server::Config>,
    ca_status: Mutex<ca::CaStatus>,
    system: Mutex<route::SystemState>,
    notice: Mutex<Option<String>>,
    self_test: Mutex<Option<String>>,
    last_ca: Mutex<Option<crate::roblox_bundle::CaStepRecord>>,
    roblox_running: AtomicBool,
    fleasion: AtomicBool,
    recovering: AtomicBool,
}

impl Controller {
    pub fn new(data_dir: PathBuf) -> Self {
        let last_ca = read_ca_state(&data_dir).1;
        Self {
            run: Mutex::new(None),
            direct: Mutex::new(None),
            data_dir: Mutex::new(data_dir),
            last_config: Mutex::new(server::Config::default()),
            ca_status: Mutex::new(ca::CaStatus::default()),
            system: Mutex::new(route::SystemState::default()),
            notice: Mutex::new(None),
            self_test: Mutex::new(None),
            last_ca: Mutex::new(last_ca),
            roblox_running: AtomicBool::new(false),
            fleasion: AtomicBool::new(false),
            recovering: AtomicBool::new(false),
        }
    }

    pub fn dir(&self) -> PathBuf {
        self.data_dir
            .lock()
            .map(|d| d.clone())
            .unwrap_or_else(|_| PathBuf::from("."))
    }

    fn keychain(&self) -> ca::SystemKeychain {
        ca::SystemKeychain {
            cert_path: self.dir().join(ca::CA_CERT_FILE),
        }
    }

    fn restore_path(&self) -> PathBuf {
        self.dir().join(route::RESTORE_FILE)
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn is_running(&self) -> bool {
        self.run.lock().map(|r| r.is_some()).unwrap_or(false)
    }

    pub fn port(&self) -> Option<u16> {
        self.run.lock().ok().and_then(|r| r.as_ref().map(|run| run.port))
    }

    /// Starts the Hosts-redirect backend on an ephemeral loopback port and returns that port.
    ///
    /// It shares the running listener's CA, rules, capture and captured upstreams, but it is a
    /// plain TLS server: the client reaches it through the helper's 443 relay, never through
    /// `CONNECT`. Idempotent, so enabling twice reuses the same backend.
    pub fn start_direct(&self) -> Result<u16, String> {
        let shared = self
            .run
            .lock()
            .ok()
            .and_then(|run| run.as_ref().map(|run| std::sync::Arc::clone(&run.shared)))
            .ok_or_else(|| {
                "The asset proxy is not listening, so the Hosts redirect backend has no CA or \
                 rules to serve with."
                    .to_string()
            })?;
        let mut slot = self
            .direct
            .lock()
            .map_err(|_| "the Hosts redirect backend is poisoned".to_string())?;
        if let Some(existing) = slot.as_ref() {
            return Ok(existing.port());
        }
        // A host the backend cannot serve is reported before any connection is accepted: the
        // redirect asks the root relay to splice that host straight to Roblox for a minute, so a
        // local failure cannot remove assets.
        shared.set_host_failure_hook(std::sync::Arc::new(|host: &str| {
            crate::auth::log(&format!(
                "hosts redirect: {host} could not be served here; its next connections bypass to \
                 the real address for 60 seconds"
            ));
            let _ = crate::helper::relay_fail(host);
        }));
        let backend = direct::Direct::start(shared)?;
        let port = backend.port();
        *slot = Some(backend);
        Ok(port)
    }

    /// Stops the Hosts-redirect backend and closes its port. Safe to call when it is not running.
    pub fn stop_direct(&self) {
        if let Ok(mut slot) = self.direct.lock() {
            if let Some(mut backend) = slot.take() {
                backend.stop();
            }
        }
    }


    pub fn set_notice(&self, notice: Option<String>) {
        if let Ok(mut slot) = self.notice.lock() {
            *slot = notice;
        }
    }

    pub fn set_self_test(&self, line: Option<String>) {
        if let Ok(mut slot) = self.self_test.lock() {
            *slot = line;
        }
    }

    /// Starts the listener, or updates a running one in place.
    ///
    /// Called from a worker thread: binding is immediate, the certificate work is not.
    pub fn start(&self, config: server::Config) -> Result<(), String> {
        // Interception needs Roblox to trust the proxy's leaf. Without the marked block in both
        // of Roblox's CA files, the client rejects the handshake and the game falls back to the
        // home page, so the listener starts as a pure tunnel instead.
        let mut config = config;
        config.intercept_ready = self.bundle_ca_status().installed();
        if let Ok(mut slot) = self.last_config.lock() {
            *slot = config.clone();
        }
        let mut run = self.run.lock().map_err(|_| "proxy state is poisoned".to_string())?;
        if let Some(existing) = run.as_ref() {
            if existing.port == config.port {
                existing.shared.set_config(config);
                return Ok(());
            }
        }
        if let Some(old) = run.take() {
            // A backend built on the old listener's CA and rules cannot outlive it.
            self.stop_direct();
            old.shared.stop.store(true, Ordering::Relaxed);
            let _ = old.handle.join();
        }
        let dir = self.dir();
        // A root written by an older build is replaced on this start. Its trust is dropped first,
        // while the certificate on disk is still the one the keychain was asked to trust.
        ca::retire_stale_root(
            &dir,
            &ca::SystemKeychain {
                cert_path: dir.join(ca::CA_CERT_FILE),
            },
        );
        let ca = std::sync::Arc::new(ca::Authority::load_or_create(&dir)?);
        let listener = server::bind(config.port)?;
        let rule_set = rules::RuleSet::load(&dir);
        let shared = std::sync::Arc::new(server::Shared::new(
            ca,
            dir.clone(),
            config.clone(),
            rule_set,
        ));
        if let Ok(mut stats) = shared.stats.lock() {
            stats.listening = true;
        }
        let accept_shared = std::sync::Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("creblox-proxy-accept".to_string())
            .spawn(move || server::accept_loop(listener, accept_shared))
            .map_err(|e| format!("could not start the proxy thread: {e}"))?;
        // A real request through the listener, from a client that trusts only our root. It runs
        // in its own thread so turning the proxy on never waits on the network, and its one line
        // is what Copy diagnostics prints.
        let probe = std::sync::Arc::clone(&shared);
        let probe_port = config.port;
        let _ = thread::Builder::new()
            .name("creblox-proxy-selftest".to_string())
            .spawn(move || {
                let line = match server::self_test(probe_port, server::TEST_HOST, probe.ca.cert_der())
                {
                    Ok(line) => format!("passed — {line}"),
                    Err(e) => format!("failed — {e}"),
                };
                crate::netproxy::controller().set_self_test(Some(line));
            });
        *run = Some(Run {
            shared,
            handle,
            port: config.port,
        });
        drop(run);
        self.refresh_checks();
        Ok(())
    }

    /// Stops the listener and puts any system proxy back. Blocks briefly on `networksetup`;
    /// the Settings card calls it from a worker.
    pub fn stop(&self, remove_certificate: bool) -> Result<(), String> {
        // Before the listener it serves: a Hosts-redirect backend must not outlive its Shared.
        self.stop_direct();
        let taken = self.run.lock().ok().and_then(|mut r| r.take());
        if let Some(run) = taken {
            run.shared.stop.store(true, Ordering::Relaxed);
            let _ = run.handle.join();
        }
        let mut errors = Vec::new();
        if let Err(e) = self.restore_routing() {
            errors.push(e);
        }
        if remove_certificate {
            if let Err(e) = self.remove_certificate() {
                errors.push(e);
            }
        }
        self.refresh_checks();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    /// Reaps a listener whose thread ended on its own, so `status()` never reports a ghost.
    pub fn tick(&self) {
        let finished = self
            .run
            .lock()
            .map(|r| r.as_ref().is_some_and(|run| run.handle.is_finished()))
            .unwrap_or(false);
        if finished {
            if let Ok(mut run) = self.run.lock() {
                if let Some(run) = run.take() {
                    let _ = run.handle.join();
                }
            }
        }

        // Fleasion and CREBLOX must never both be pointing Roblox at a listener. When Fleasion
        // appears, put back every system setting CREBLOX had changed and leave Roblox to it;
        // when it quits, the next launch uses CREBLOX's routing again.
        let fleasion_now = fleasion_running();
        let fleasion_before = self.fleasion.swap(fleasion_now, Ordering::Relaxed);
        if fleasion_now && !fleasion_before && self.restore_path().exists() {
            match route::restore(&route::MacBackend, &self.restore_path()) {
                Ok(n) if n > 0 => self.set_notice(Some(format!(
                    "Fleasion started. CREBLOX put back the {n} system proxy setting(s) it had \
                     changed and left Roblox's routing to Fleasion."
                ))),
                Ok(_) => {}
                Err(e) => self.set_notice(Some(format!(
                    "Fleasion started, but the system proxy could not be put back: {e}. \
                     Repair network settings tries again."
                ))),
            }
        } else if !fleasion_now && fleasion_before {
            self.set_notice(Some(
                "Fleasion quit. The next launch uses CREBLOX's routing again.".to_string(),
            ));
        }
    }

    /// Starts the listener if it is not up, then applies the selected routing for one launch.
    pub fn prepare_launch(
        &self,
        config: server::Config,
        method: RoutingMethod,
    ) -> LaunchRouting {
        let mut routing = LaunchRouting {
            env: Vec::new(),
            proxied: false,
            method,
            notice: None,
        };
        if self.fleasion.load(Ordering::Relaxed) {
            routing.notice = Some(
                "Fleasion is running. CREBLOX left its proxy off so the two do not fight over \
                 Roblox's routing; quit Fleasion to use this one."
                    .to_string(),
            );
            return routing;
        }
        if let Err(e) = self.start(config.clone()) {
            routing.notice = Some(e);
            return routing;
        }
        if !wait_ready(config.port, Duration::from_millis(900)) {
            let e = format!(
                "the proxy did not answer on 127.0.0.1:{}; Roblox was launched normally",
                config.port
            );
            self.set_notice(Some(e.clone()));
            routing.notice = Some(e);
            return routing;
        }
        match method {
            RoutingMethod::EnvProxy => {
                let (env, trust_error) = launch_env(&self.dir(), config.port);
                routing.env = env;
                routing.proxied = !routing.env.is_empty();
                if let Some(error) = trust_error {
                    self.set_notice(Some(format!(
                        "The CA bundle for this launch was not built: {error}"
                    )));
                }
            }
            RoutingMethod::SystemProxy => {
                match route::apply(&route::MacBackend, config.port, &self.restore_path()) {
                    Ok(saved) => {
                        routing.proxied = true;
                        self.set_notice(Some(format!(
                            "System proxy applied to {} network service(s); it is restored when \
                             Roblox exits.",
                            saved.count()
                        )));
                        self.spawn_watchdog(config.port);
                    }
                    Err(e) => {
                        // Nothing was left changed: `apply` restores before returning an error.
                        let line = format!("the system proxy was not changed: {e}");
                        self.set_notice(Some(line.clone()));
                        routing.notice = Some(line);
                    }
                }
            }
            RoutingMethod::HostsRedirect => {
                // Roblox is launched with no proxy variable at all: the names in the hosts block
                // lead it here, and the helper's relay forwards it to the listener.
                match redirect::enable(&self.dir()) {
                    Ok(line) => {
                        routing.proxied = true;
                        self.set_notice(Some(line));
                    }
                    Err(error) => {
                        // Nothing was left changed: every refusal happens before a byte is written,
                        // and anything after the relay is up takes the relay back down.
                        let line = format!("Roblox was launched normally: {error}");
                        self.set_notice(Some(line.clone()));
                        routing.notice = Some(line);
                    }
                }
            }
        }
        self.refresh_checks();
        routing
    }

    /// Watches a system-proxy route: if the listener stops answering, or Roblox never starts,
    /// the previous settings go back without waiting for the user.
    fn spawn_watchdog(&self, port: u16) {
        let dir = self.dir();
        let started = Instant::now();
        let _ = thread::Builder::new()
            .name("creblox-proxy-watch".to_string())
            .spawn(move || {
                let mut seen = false;
                loop {
                    thread::sleep(Duration::from_secs(2));
                    if !route::probe(port) {
                        let path = dir.join(route::RESTORE_FILE);
                        let _ = route::restore(&route::MacBackend, &path);
                        return;
                    }
                    if crate::roblox_process::roblox_running_quick() {
                        seen = true;
                    }
                    if seen {
                        // Once the game runs, the process watcher owns the restore on exit.
                        return;
                    }
                    if started.elapsed() > Duration::from_secs(45) {
                        let path = dir.join(route::RESTORE_FILE);
                        let _ = route::restore(&route::MacBackend, &path);
                        return;
                    }
                }
            });
    }

    /// Roblox was seen: the system route stays until it exits.
    pub fn roblox_started(&self) {
        // Nothing to do: the watchdog notices the process and stops guarding.
    }

    /// Roblox exited: undo a system route immediately, keep the listener for the next launch.
    pub fn roblox_exited(&self) {
        if let Err(e) = self.restore_routing() {
            self.set_notice(Some(e));
        }
    }

    fn restore_routing(&self) -> Result<(), String> {
        let path = self.restore_path();
        if !path.exists() {
            if let Ok(mut system) = self.system.lock() {
                *system = route::system_state(&path, 0);
            }
            return Ok(());
        }
        route::restore(&route::MacBackend, &path)?;
        if let Ok(mut system) = self.system.lock() {
            *system = route::system_state(&path, 0);
        }
        Ok(())
    }

    /// Quit path: stop, restore, never remove the certificate on its own.
    pub fn shutdown(&self) {
        // Before the listener closes, so Roblox is never pointed at a socket with no answer.
        redirect::remove_quiet();
        let _ = self.stop(false);
    }

    /// Hands the running listener the addresses captured before a hosts redirect, and remembers
    /// them so a later restart uses them too. The addresses are never printed.
    pub fn set_upstream(&self, upstream: Upstreams) {
        if let Ok(mut config) = self.last_config.lock() {
            config.upstream = upstream.clone();
        }
        if let Ok(run) = self.run.lock() {
            if let Some(run) = run.as_ref() {
                run.shared.dialer.set_upstream(upstream);
            }
        }
    }

    /// First-run recovery: undo a system proxy a previous process left behind.
    pub fn recover_stale_route(&self) {
        if self.recovering.swap(true, Ordering::Relaxed) {
            return;
        }
        // Off and never used: no restore file and no certificate means there is nothing to
        // recover, and startup does not shell out to `security` or `pgrep` for a card nobody
        // has opened.
        let untouched = !self.restore_path().exists() && !self.dir().join(ca::CA_CERT_FILE).exists();
        if untouched {
            self.recovering.store(false, Ordering::Relaxed);
            return;
        }
        self.fleasion.store(fleasion_running(), Ordering::Relaxed);
        let line = route::recover_on_start(&route::MacBackend, &self.restore_path());
        if let Some(line) = line {
            self.set_notice(Some(line));
        }
        self.refresh_checks();
        self.recovering.store(false, Ordering::Relaxed);
    }

    /// Runs one card action. Blocking work happens here, on the caller's worker thread.
    pub fn run(&self, action: Action) -> Result<String, String> {
        match action {
            Action::Enable(config) => {
                let port = config.port;
                self.start(config)?;
                self.refresh_checks();
                Ok(format!("The proxy is listening on 127.0.0.1:{port}."))
            }
            Action::Reconfigure(config) => {
                self.reconfigure(config);
                Ok("The proxy settings were applied.".to_string())
            }
            Action::Disable => {
                // Feature off: the redirect goes before the listener it points at.
                let _ = redirect::disable();
                let ca = self.remove_bundle_ca();
                self.stop(true)?;
                let mut line = "The proxy is off. Its certificate was removed from the keychain."
                    .to_string();
                match ca {
                    Ok(Some(note)) => {
                        line.push(' ');
                        line.push_str(&note);
                    }
                    Ok(None) => {}
                    Err(e) => line.push_str(&format!(
                        " The CA in Roblox.app could not be removed: {e} It is still in the bundle."
                    )),
                }
                Ok(line)
            }
            Action::TrustRobloxCa => self.finish_ca_step("add", self.install_bundle_ca()),
            Action::RemoveRobloxCa => {
                let result = match self.remove_bundle_ca() {
                    Ok(Some(line)) => Ok(line),
                    Ok(None) => Ok("No CREBLOX CA was found in Roblox's CA files.".to_string()),
                    Err(error) => Err(error),
                };
                self.finish_ca_step("remove", result)
            }
            Action::TrustCertificate => {
                self.install_certificate()?;
                Ok("macOS now trusts the CREBLOX certificate.".to_string())
            }
            Action::RemoveCertificate => {
                self.remove_certificate()?;
                Ok("The certificate was removed from the keychain.".to_string())
            }
            Action::TestConnection => self.test_connection(),
            Action::RepairNetwork => self.repair_network(),
            Action::ClearCapture => {
                self.clear_capture();
                Ok("The capture list was cleared.".to_string())
            }
            Action::ClearDiskCache => {
                let removed = self.disk_cache().clear();
                Ok(format!("Deleted {removed} cached file(s)."))
            }
            Action::ClearRobloxCache => {
                if crate::roblox_process::roblox_running_quick() {
                    return Err(
                        "Roblox is running. Quit it first (CREBLOX → Close Roblox).".to_string()
                    );
                }
                crate::roblox_cache::clear()
            }
            Action::RestoreRobloxCache => {
                if crate::roblox_process::roblox_running_quick() {
                    return Err(
                        "Roblox is running. Quit it first (CREBLOX → Close Roblox).".to_string()
                    );
                }
                crate::roblox_cache::restore()
            }
            Action::InstallHelper => crate::helper::install(),
            Action::RemoveHelper => {
                // The block outlives the helper it cannot be removed through, so it goes first.
                let _ = redirect::disable();
                crate::helper::remove()
            }
            Action::EnableRedirect => redirect::enable(&self.dir()),
            Action::DisableRedirect => redirect::disable(),
            Action::RepairHosts => redirect::repair(&self.dir()),
            Action::AddRule { asset_id, action } => {
                if asset_id == 0 {
                    return Err("the asset id has to be a positive number".to_string());
                }
                if let rules::Action::Replace { path } = &action {
                    rules::check_replacement(path)?;
                }
                self.change_rules(|set| {
                    set.upsert(rules::Rule {
                        asset_id,
                        action: action.clone(),
                        enabled: true,
                        note: String::new(),
                    })
                })?;
                self.refresh_checks();
                Ok(format!("Rule added for asset {asset_id}."))
            }
            Action::RemoveRule(asset_id) => {
                self.change_rules(|set| {
                    if set.remove(asset_id) {
                        Ok(())
                    } else {
                        Err(format!("there is no rule for asset {asset_id}"))
                    }
                })?;
                self.refresh_checks();
                Ok(format!("Rule for asset {asset_id} reverted."))
            }
            Action::SetRuleEnabled(asset_id, enabled) => {
                self.change_rules(|set| {
                    if set.set_enabled(asset_id, enabled) {
                        Ok(())
                    } else {
                        Err(format!("there is no rule for asset {asset_id}"))
                    }
                })?;
                self.refresh_checks();
                Ok(if enabled {
                    "The rule is on.".to_string()
                } else {
                    "The rule is off.".to_string()
                })
            }
            Action::DisableAllRules => {
                self.change_rules(|set| {
                    set.set_all_enabled(false);
                    Ok(())
                })?;
                self.refresh_checks();
                Ok("Every rule is off.".to_string())
            }
        }
    }

    /// Applies a new switch state to the running listener. The rule list and the host scope stay
    /// as they are, so no connection is dropped and no certificate is touched.
    pub fn reconfigure(&self, config: server::Config) {
        let shared = self
            .run
            .lock()
            .ok()
            .and_then(|run| run.as_ref().map(|run| std::sync::Arc::clone(&run.shared)));
        if let Some(shared) = shared {
            let mut config = config;
            config.intercept_ready = self.bundle_ca_status().installed();
            shared.set_config(config);
        }
    }

    /// The "Repair network settings" button.
    pub fn repair_network(&self) -> Result<String, String> {
        let mut lines = Vec::new();
        if self.restore_path().exists() {
            let n = route::restore(&route::MacBackend, &self.restore_path())?;
            lines.push(format!("restored {n} network service(s) from the saved settings"));
        }
        match route::repair_dead_loopback(&route::MacBackend) {
            Ok(n) if n > 0 => lines.push(format!(
                "turned off {n} proxy setting(s) that pointed at a closed local port"
            )),
            Ok(_) => {}
            Err(e) => lines.push(format!("the proxy settings could not be checked: {e}")),
        }
        self.refresh_checks();
        if lines.is_empty() {
            Ok("Network settings already look healthy.".to_string())
        } else {
            Ok(lines.join("; "))
        }
    }

    /// Trusts the root. The UI has already shown the administrator warning.
    pub fn install_certificate(&self) -> Result<(), String> {
        let dir = self.dir();
        // A certificate that has never been created yet has to exist before it can be trusted.
        if !dir.join(ca::CA_CERT_FILE).is_file() {
            ca::Authority::load_or_create(&dir)?;
        }
        ca::trust(&dir, &self.keychain())?;
        self.refresh_checks();
        Ok(())
    }

    /// Removes the root from the keychain and deletes its files.
    pub fn remove_certificate(&self) -> Result<(), String> {
        let result = ca::remove(&self.dir(), &self.keychain());
        self.refresh_checks();
        result
    }

    /// Recomputes the states that need a child process, off the UI thread.
    pub fn refresh_checks(&self) {
        let dir = self.dir();
        let keychain = self.keychain();
        self.roblox_running
            .store(crate::roblox_process::roblox_running_quick(), Ordering::Relaxed);
        let ca_status = ca::status(&dir, &keychain);
        if let Ok(mut slot) = self.ca_status.lock() {
            *slot = ca_status;
        }
        let system = route::system_state(&self.restore_path(), self.port().unwrap_or(0));
        if let Ok(mut slot) = self.system.lock() {
            *slot = system;
        }
        self.fleasion
            .store(fleasion_running(), Ordering::Relaxed);
    }

    pub fn status(&self, method: RoutingMethod) -> Status {
        let current = self.run.lock().ok().and_then(|r| {
            r.as_ref()
                .map(|run| (std::sync::Arc::clone(&run.shared), run.port))
        });
        let mut status = Status {
            method,
            ca: self.ca_status.lock().map(|c| c.clone()).unwrap_or_default(),
            system: self.system.lock().map(|s| s.clone()).unwrap_or_default(),
            notice: self.notice.lock().ok().and_then(|n| n.clone()),
            fleasion: self.fleasion.load(Ordering::Relaxed),
            ..Status::default()
        };
        if let Some((shared, port)) = current {
            status.running = true;
            status.port = port;
            status.stats = shared.stats();
            status.connections = shared.connections();
            if let Ok(capture) = shared.capture.lock() {
                status.capture_entries = capture.len();
                status.capture_preview_bytes = capture.preview_bytes();
            }
            if let Ok(rules) = shared.rules.lock() {
                status.rules = rules.rules.len();
                status.rules_enabled = rules.enabled_count();
                status.rules_list = rules.rules.clone();
            }
            status.telemetry = shared.telemetry_hits();
            let config = shared.config();
            status.max_tls = config.max_tls;
            if !config.intercept_ready {
                status.passthrough = true;
                status.passthrough_reason = Some(
                    "the CREBLOX CA is not in both of Roblox's CA files".to_string(),
                );
            }
        } else {
            // Rules are editable while the listener is off; they take effect on the next start.
            status.max_tls = self
                .last_config
                .lock()
                .map(|config| config.max_tls)
                .unwrap_or_default();
            let set = self.rules();
            status.rules = set.rules.len();
            status.rules_enabled = set.enabled_count();
            status.rules_list = set.rules;
        }
        status.ca_bundle = self.bundle_ca_status();
        status.trust_bundle = trust_bundle_status(&self.dir());
        status.last_ca = self
            .last_ca
            .lock()
            .ok()
            .and_then(|record| record.clone());
        status.roblox_running = self.roblox_running.load(Ordering::Relaxed);
        status.self_test = self.self_test.lock().ok().and_then(|line| line.clone());
        // Two path checks when the helper is absent, one short socket question when it is not;
        // this runs on the status worker, never on the UI thread. The report is the same ping
        // plus the socket's owner/mode, so a "Permission denied" has an explanation beside it.
        let helper = crate::helper::report();
        status.helper = helper.state.clone();
        status.helper_report = helper;
        // A file read, plus one loopback probe only when a block is present.
        status.redirect = redirect::state();
        status.launch = launch_record();
        status
    }

    pub fn capture_page(
        &self,
        query: &str,
        kind: Option<rules::AssetKind>,
    ) -> Vec<capture::EntryView> {
        let Some(shared) = self.shared() else {
            return Vec::new();
        };
        shared
            .capture
            .lock()
            .map(|c| c.page(query, kind))
            .unwrap_or_default()
    }

    pub fn clear_capture(&self) {
        if let Some(shared) = self.shared() {
            if let Ok(mut capture) = shared.capture.lock() {
                capture.clear();
            }
        }
    }

    pub fn disk_cache(&self) -> capture::DiskCache {
        capture::DiskCache::new(self.dir().join("cache"))
    }

    pub fn rules(&self) -> rules::RuleSet {
        match self.shared() {
            Some(shared) => shared
                .rules
                .lock()
                .map(|r| r.clone())
                .unwrap_or_default(),
            None => rules::RuleSet::load(&self.dir()),
        }
    }

    /// Persists a rule change and applies it to a running listener.
    pub fn change_rules(
        &self,
        change: impl FnOnce(&mut rules::RuleSet) -> Result<(), String>,
    ) -> Result<rules::RuleSet, String> {
        let dir = self.dir();
        let mut set = self.rules();
        change(&mut set)?;
        set.save(&dir)?;
        if let Some(shared) = self.shared() {
            if let Ok(mut live) = shared.rules.lock() {
                *live = set.clone();
            }
        }
        Ok(set)
    }

    /// A real TLS handshake to one allowlisted host through the listener. This is the check
    /// that proves interception works end to end, not just that the port is open.
    pub fn test_connection(&self) -> Result<String, String> {
        let Some(port) = self.port() else {
            return Err("the proxy is off".to_string());
        };
        let dir = self.dir();
        let authority = ca::Authority::load_or_create(&dir)?;
        server::tls_probe(port, server::TEST_HOST, authority.cert_der()).map_err(|e| {
            format!("{e} Compare this with the CA lines in Diagnostics.")
        })
    }

    /// Adds the CREBLOX root to both of Roblox's own CA files, then re-signs the app.
    ///
    /// The result names every file, why it failed (with errno) when it did, and the fresh
    /// read-back of the CREBLOX marker. Nothing about this step is allowed to be silent.
    pub fn install_bundle_ca(&self) -> Result<String, String> {
        let location = crate::roblox_bundle::detect()?;
        let dir = self.dir();
        ca::Authority::load_or_create(&dir)?;
        let ca_path = dir.join(ca::CA_CERT_FILE);
        let pem = std::fs::read_to_string(&ca_path).map_err(|error| {
            format!(
                "could not read the CREBLOX CA {}: {}",
                ca_path.display(),
                match error.raw_os_error() {
                    Some(code) => format!("{error} (errno {code})"),
                    None => error.to_string(),
                }
            )
        })?;
        let store = crate::roblox_bundle::BackupStore::user();
        let report = crate::roblox_bundle::install_ca_in_bundle(
            &store,
            &location.app,
            &location.version,
            &pem,
            crate::roblox_process::roblox_running_quick(),
            crate::roblox_bundle::resign,
        )?;
        // Read the files again from disk, independently of the apply report: this is what the
        // card and the diagnostics show.
        let status = crate::roblox_bundle::ca_bundle_status(
            &location.app,
            Some(&location.version),
            &store,
            &pem,
        );
        let mut lines = vec![format!(
            "Roblox {} — {}",
            location.version,
            location.app.display()
        )];
        for file in &report.files {
            let label = crate::roblox_bundle::ca_file_label(&file.path);
            lines.push(match file.result {
                crate::roblox_bundle::CaFileResult::Added => format!(
                    "{label}: added, read back verified ({} certificates)",
                    file.certs
                ),
                crate::roblox_bundle::CaFileResult::AlreadyPresent => format!(
                    "{label}: already had the CREBLOX root ({} certificates)",
                    file.certs
                ),
                crate::roblox_bundle::CaFileResult::Failed => {
                    format!("{label}: FAILED — {}", file.detail)
                }
                crate::roblox_bundle::CaFileResult::NotTried => {
                    format!("{label}: not tried")
                }
            });
        }
        for file in &status.files {
            let label = crate::roblox_bundle::ca_file_label(&file.path);
            match file.read_error.as_ref() {
                Some(error) => lines.push(format!("Re-check {label}: cannot read — {error}")),
                None => lines.push(format!(
                    "Re-check {label}: CREBLOX marker {}, {} certificates",
                    if file.present { "present" } else { "MISSING" },
                    file.certs
                )),
            }
        }
        if let Some(signed) = report.resign.as_ref() {
            lines.push(format!(
                "Re-signed Roblox.app; signature is {}.",
                signed.signature.label().to_lowercase()
            ));
        }
        if let Some(error) = report.resign_error.as_ref() {
            lines.push(format!("Re-signing FAILED: {error}"));
        }
        if report.ok() {
            self.record_bundle_ca(Some(&location.version));
            Ok(lines.join("\n"))
        } else {
            Err(lines.join("\n"))
        }
    }

    /// Records one CA step for Settings and Copy diagnostics, in memory and on disk.
    fn finish_ca_step(
        &self,
        action: &str,
        result: Result<String, String>,
    ) -> Result<String, String> {
        self.record_ca_step(action, &result);
        result
    }

    /// Puts both CA files back from the backup set, verifies them and re-signs.
    pub fn remove_bundle_ca(&self) -> Result<Option<String>, String> {
        let status = self.bundle_ca_status();
        if !status.any_present() {
            return Ok(None);
        }
        if crate::roblox_process::roblox_running_quick() {
            return Err(
                "Roblox is running, so its bundle was not touched. Quit Roblox and remove it again."
                    .to_string(),
            );
        }
        let location = crate::roblox_bundle::detect()?;
        let store = crate::roblox_bundle::BackupStore::user();
        let report = crate::roblox_bundle::remove_ca_from_bundle(
            &store,
            &location.app,
            &location.version,
            false,
            crate::roblox_bundle::resign,
        )?;
        self.record_bundle_ca(None);
        Ok(Some(format!(
            "Restored {} Roblox CA file(s) from backup ({} cleaned) and re-signed Roblox.app.",
            report.restored, report.stripped
        )))
    }

    /// Re-applies the CA after a Roblox update, but only while the user's switch is still on.
    /// Returns the line to show, if anything changed.
    pub fn maintain_bundle_ca(&self, wanted: bool) -> Option<Result<String, String>> {
        if !wanted {
            return None;
        }
        let status = self.bundle_ca_status();
        if status.files.is_empty() {
            return None;
        }
        let recorded = self.recorded_bundle_ca();
        if status.installed() && recorded.as_deref() == status.version.as_deref() {
            return None;
        }
        if recorded.is_none() && !status.any_present() {
            // Never installed on this machine: adding it is an explicit click, not a surprise.
            return None;
        }
        let version = status.version.clone().unwrap_or_default();
        // A new Roblox version and a new CREBLOX root both land here. Only the first is a version
        // change; the second replaces a block written for a root this build no longer serves.
        let new_roblox = recorded.as_deref() != status.version.as_deref();
        let result = self.install_bundle_ca().map(|details| {
            if new_roblox {
                format!("Roblox is now {version}; the CREBLOX CA was added to its new CA files.\n{details}")
            } else {
                format!(
                    "The CREBLOX CA inside Roblox was refreshed for this build's certificate.\n{details}"
                )
            }
        });
        self.record_ca_step("re-apply after Roblox update", &result);
        Some(result)
    }

    pub fn bundle_ca_status(&self) -> crate::roblox_bundle::CaBundleStatus {
        let mut status = crate::roblox_bundle::CaBundleStatus::default();
        let ca_pem = std::fs::read_to_string(self.dir().join(ca::CA_CERT_FILE)).unwrap_or_default();
        match crate::roblox_bundle::detect() {
            Ok(location) => {
                let store = crate::roblox_bundle::BackupStore::user();
                status = crate::roblox_bundle::ca_bundle_status(
                    &location.app,
                    Some(&location.version),
                    &store,
                    &ca_pem,
                );
            }
            Err(e) => status.error = Some(e),
        }
        status
    }

    fn bundle_ca_state_path(&self) -> PathBuf {
        self.dir().join("roblox-ca.json")
    }

    fn recorded_bundle_ca(&self) -> Option<String> {
        read_ca_state(&self.dir()).0
    }

    fn record_bundle_ca(&self, version: Option<&str>) {
        let last = self
            .last_ca
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .or_else(|| read_ca_state(&self.dir()).1);
        write_ca_state(&self.bundle_ca_state_path(), version, last.as_ref());
    }

    fn record_ca_step(&self, action: &str, result: &Result<String, String>) {
        let record = crate::roblox_bundle::CaStepRecord::new(action, result);
        if let Ok(mut slot) = self.last_ca.lock() {
            *slot = Some(record.clone());
        }
        let (version, _) = read_ca_state(&self.dir());
        write_ca_state(&self.bundle_ca_state_path(), version.as_deref(), Some(&record));
    }

    /// A redacted report for "Copy diagnostics".
    pub fn diagnostics(&self, method: RoutingMethod) -> String {
        let status = self.status(method);
        let mut out = String::new();
        out.push_str("CREBLOX asset proxy diagnostics\n");
        out.push_str(&format!("Version: {}\n", env!("CARGO_PKG_VERSION")));
        out.push_str(&format!(
            "Listener: {}\n",
            if status.running {
                format!("127.0.0.1:{}", status.port)
            } else {
                "off".to_string()
            }
        ));
        out.push_str(&format!("Routing: {}\n", status.method.label()));
        out.push_str(&format!(
            "System proxy: {}\n",
            if status.system.applied {
                format!(
                    "changed for {} service(s), listener {}",
                    status.system.services,
                    if status.system.reachable { "reachable" } else { "NOT reachable" }
                )
            } else {
                "unchanged".to_string()
            }
        ));
        out.push_str(&format!(
            "Certificate: {} ({})\n",
            status.ca.trust.label(),
            if status.ca.cert_path.is_some() {
                "created"
            } else {
                "missing"
            }
        ));
        out.push_str(&format!(
            "TLS: max {}, ALPN http/1.1 only\n",
            status.max_tls.label()
        ));
        let helper = &status.helper_report;
        out.push_str(&format!("Helper: {}\n", helper.state.label()));
        out.push_str(&format!(
            "Helper socket: {} (owner uid {}, mode {})\n",
            helper.socket,
            helper.owner_text(),
            helper.mode_text()
        ));
        out.push_str(&format!(
            "Helper user: uid {} (recorded in the launchd job)\n",
            helper.recorded_text()
        ));
        out.push_str(&format!("Helper process: {}\n", helper.process));
        out.push_str(&format!("Helper protocol: {}\n", helper.protocol_text()));
        out.push_str(&format!(
            "Helper connect: {}\n",
            helper
                .connect
                .as_deref()
                .unwrap_or("answered on the socket")
        ));
        out.push_str(&format!(
            "Helper log: {} (refused peers only)\n",
            crate::helper::control::LOG
        ));
        out.push_str(&format!(
            "Routing mode: {} ({})\n",
            method.key(),
            method.label()
        ));
        out.push_str(&format!("Hosts redirect: {}\n", status.redirect.label()));
        out.push_str(&format!(
            "Traffic: gamejoin {} connection(s), {} bytes tunnelled (never decrypted)\n",
            status.stats.gamejoin_connections, status.stats.gamejoin_bytes
        ));
        out.push_str(&format!(
            "Traffic: asset plaintext after handshake: {} in, {} out{} \n",
            status.stats.bytes_in,
            status.stats.bytes_out,
            if status.stats.bytes_in + status.stats.bytes_out > 0 {
                ""
            } else {
                " (nothing decrypted yet)"
            }
        ));
        out.push_str(&format!(
            "Hosts redirect hosts: {}\n",
            {
                let names = redirect::file()
                    .read()
                    .map(|text| crate::helper::hosts::redirected_hosts(&text))
                    .unwrap_or_default();
                if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(", ")
                }
            }
        ));
        // One line per redirected host, from the recorded connections: the three questions that
        // say whether this host's path works — handshake, a request, and bytes back out.
        out.push_str("Hosts redirect flow (from the recorded connections):\n");
        for host in crate::helper::hosts::HOSTS {
            let mut connections = 0u64;
            let mut handshakes_ok = 0u64;
            let mut requests = 0u64;
            let mut bytes_in = 0u64;
            let mut bytes_out = 0u64;
            for conn in status
                .connections
                .iter()
                .filter(|conn| conn.sni.eq_ignore_ascii_case(host))
            {
                connections += 1;
                if conn.handshake == "ok" {
                    handshakes_ok += 1;
                }
                requests += conn.requests;
                bytes_in += conn.bytes_in;
                bytes_out += conn.bytes_out;
            }
            let verdict = if connections == 0 {
                "no connection recorded since the proxy started".to_string()
            } else if handshakes_ok == 0 {
                "no handshake completed".to_string()
            } else if requests == 0 {
                "TLS completed but no request arrived".to_string()
            } else if bytes_out == 0 {
                "requests arrived but no bytes went back out".to_string()
            } else {
                "bytes flow".to_string()
            };
            out.push_str(&format!(
                "  {host} — {connections} connection(s), {handshakes_ok} handshake(s) ok, \
                 {requests} request(s), {bytes_in} bytes in / {bytes_out} bytes out — {verdict}\n"
            ));
        }
        out.push_str(&format!(
            "Hosts redirect saved copy: {}\n",
            {
                let saved = redirect::backup_path(&self.dir());
                if saved.exists() {
                    saved.display().to_string()
                } else {
                    "none".to_string()
                }
            }
        ));
        out.push_str(&format!(
            "Hosts redirect probe: {}\n",
            redirect::last_probe().unwrap_or_else(|| "not run in this run of the app".to_string())
        ));
        out.push_str(&format!(
            "Helper version: {}\n",
            helper.version.as_deref().unwrap_or("—")
        ));
        // A real request through the helper's relay: TLS with SNI, then GET /, no CONNECT in
        // the path. Only when the redirect is armed — otherwise there is nothing to ask.
        out.push_str(&format!(
            "Hosts redirect self-test: {}\n",
            if method == RoutingMethod::HostsRedirect && redirect::relay_ready() {
                match ca::root_der(&self.dir()) {
                    Some(root) => match direct::self_test(server::TEST_HOST, root) {
                        Ok(line) => format!("passed — {line}"),
                        Err(error) => format!("failed — {error}"),
                    },
                    None => "not run — the CREBLOX root certificate is missing".to_string(),
                }
            } else {
                "not run — the hosts redirect is not active".to_string()
            }
        ));
        out.push_str(&format!(
            "Self-test: {}\n",
            status
                .self_test
                .as_deref()
                .unwrap_or("not run — the proxy has not been started since this build began")
        ));
        out.push_str(&format!(
            "Connections (last {}, newest last, allowlisted host names only):\n",
            status.connections.len()
        ));
        if status.connections.is_empty() {
            out.push_str("  none\n");
        }
        for (index, conn) in status.connections.iter().enumerate() {
            let age = conn.at.elapsed().map(|d| d.as_secs()).unwrap_or(0);
            out.push_str(&format!(
                "  #{} -{}s host={} sni={} {} {} {} requests={} in={} out={} closed={}\n",
                index + 1,
                age,
                conn.host,
                conn.sni,
                conn.handshake.replace('\n', " | "),
                conn.version,
                conn.alpn,
                conn.requests,
                conn.bytes_in,
                conn.bytes_out,
                conn.closed_by
            ));
        }
        out.push_str(&format!(
            "Requests: {} total, {} intercepted, {} tunnelled, {} blocked, {} replaced, {} stripped\n",
            status.stats.requests,
            status.stats.intercepted,
            status.stats.tunnelled,
            status.stats.blocked,
            status.stats.replaced,
            status.stats.stripped
        ));
        out.push_str(&format!(
            "Handshakes with no request: {}\n",
            status.stats.handshake_no_request
        ));
        out.push_str(&format!(
            "Bytes: {} up, {} down\n",
            status.stats.bytes_in, status.stats.bytes_out
        ));
        out.push_str(&format!("Captured entries: {}\n", status.capture_entries));
        out.push_str(&format!(
            "Telemetry blocked: {}\n",
            status
                .telemetry
                .iter()
                .map(|h| format!("{} x{}", h.host, h.count))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        out.push_str(&format!(
            "Fleasion: {}\n",
            if status.fleasion { "running" } else { "not detected" }
        ));
        if let Some(error) = status.stats.last_error.as_ref() {
            out.push_str(&format!("Last error: {error}\n"));
        }
        if let Some(error) = status.ca.error.as_ref() {
            out.push_str(&format!("Certificate error: {error}\n"));
        }
        if let Some(notice) = status.notice.as_ref() {
            out.push_str(&format!("Note: {notice}\n"));
        }
        // ---- CA and TLS checks ---------------------------------------------------------
        out.push_str(&format!(
            "Roblox: {}\n",
            if status.roblox_running {
                "running (quit it before changing the CA files)"
            } else {
                "not running"
            }
        ));
        out.push_str(&format!(
            "CA bundle: {} certificate(s), CREBLOX root {}, {}\n",
            status.trust_bundle.certs,
            if status.trust_bundle.root_present { "yes" } else { "no" },
            if status.trust_bundle.path.is_empty() {
                "not built"
            } else {
                status.trust_bundle.path.as_str()
            }
        ));
        out.push_str(&format!(
            "CA bundle source: {}\n",
            if status.trust_bundle.source.is_empty() {
                "none (Roblox not found or its CA file unreadable)"
            } else {
                status.trust_bundle.source.as_str()
            }
        ));
        if let Some(error) = status.trust_bundle.error.as_ref() {
            out.push_str(&format!("CA bundle error: {error}\n"));
        }
        for file in &status.ca_bundle.files {
            let label = crate::roblox_bundle::ca_file_label(&file.path);
            match file.read_error.as_ref() {
                Some(error) => out.push_str(&format!("CA in Roblox {label}: unreadable — {error}\n")),
                None => out.push_str(&format!(
                    "CA in Roblox {label}: marker {}, CREBLOX root {}, {} certificate(s) — {}\n",
                    if file.present { "yes" } else { "no" },
                    if file.root_present { "yes" } else { "no" },
                    file.certs,
                    file.path
                )),
            }
        }
        if status.ca_bundle.files.iter().any(|file| !file.backed_up) {
            out.push_str("CA backup: missing for at least one Roblox CA file\n");
        }
        match status.last_ca.as_ref() {
            Some(step) => out.push_str(&format!("Last CA step: {}\n", step.line())),
            None => out.push_str("Last CA step: none since CREBLOX was installed\n"),
        }
        // ---- Why Roblox's own stack can reject a chain curl accepts ---------------------
        // Read-only: the certificate in each CA file beside the one this build signs leaves
        // with, a strict PEM parse of both files, the bytes around our block, and Roblox's own
        // TlsVerificationFail lines. Nothing here writes, repairs or decides anything.
        let root = ca::root_der(&self.dir());
        let root_bytes: Option<&[u8]> = root.as_ref().map(|der| der.as_ref());
        match root_bytes {
            Some(der) => out.push_str(&format!(
                "CA root fingerprint: this build's CREBLOX root SHA-256 {}\n",
                ca_report::fingerprint(der)
            )),
            None => out.push_str(
                "CA root fingerprint: this build's CREBLOX root — missing (no certificate on disk)\n",
            ),
        }
        match status.ca_bundle.app.as_deref() {
            Some(app) => {
                for file in &status.ca_bundle.files {
                    for line in ca_report::ca_file_lines(
                        &app.join(&file.path),
                        crate::roblox_bundle::ca_file_label(&file.path),
                        root_bytes,
                    ) {
                        out.push_str(&line);
                        out.push('\n');
                    }
                }
            }
            None => out.push_str("CA PEM: Roblox not found, so its CA files were not read\n"),
        }
        for line in ca_report::log_lines(ca_report::logs_dir().as_deref()) {
            out.push_str(&line);
            out.push('\n');
        }
        if status.running {
            if status.passthrough {
                out.push_str(&format!(
                    "Interception: pass-through — {}\n",
                    status
                        .passthrough_reason
                        .as_deref()
                        .unwrap_or("not needed")
                ));
            } else {
                out.push_str(
                    "Interception: on (asset and telemetry hosts; startup hosts always tunnelled)\n",
                );
            }
        }
        match status.launch.as_ref() {
            Some(record) => out.push_str(&format!("Launch: {}\n", record.line())),
            None => out.push_str("Launch: none this session\n"),
        }
        if status.stats.tls_failures.is_empty() {
            out.push_str("TLS resets: none recorded\n");
        } else {
            for failure in &status.stats.tls_failures {
                out.push_str(&format!(
                    "TLS reset: {} x{} — {}\n",
                    failure.host, failure.count, failure.last
                ));
            }
        }
        server::redact(&out)
    }

    fn shared(&self) -> Option<std::sync::Arc<server::Shared>> {
        self.run
            .lock()
            .ok()
            .and_then(|r| r.as_ref().map(|run| std::sync::Arc::clone(&run.shared)))
    }
}

fn wait_ready(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if route::probe(port) {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    route::probe(port)
}

/// The variables one launched Roblox inherits.
///
/// `CURL_CA_BUNDLE` and `SSL_CERT_FILE` point at a bundle built from Roblox's own
/// `Contents/Resources/ssl/cacert.pem` plus the CREBLOX root, not from the Mac's system list.
/// They are a compatibility fallback only: Roblox 0.660 resets an intercepted connection even
/// with both set (the diagnostics show the TLS alert), so the trust that makes interception work
/// comes from the marked block in Roblox's own CA files, added by "Trust CA in Roblox".
fn launch_env(dir: &Path, port: u16) -> (Vec<(String, String)>, Option<String>) {
    let url = format!("http://127.0.0.1:{port}");
    let mut env: Vec<(String, String)> = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"]
        .iter()
        .map(|k| (k.to_string(), url.clone()))
        .collect();
    for key in ["NO_PROXY", "no_proxy"] {
        env.push((key.to_string(), "localhost,127.0.0.1,::1".to_string()));
    }
    match build_trust_bundle(dir) {
        Ok(bundle) => {
            env.push(("CURL_CA_BUNDLE".to_string(), bundle.display().to_string()));
            env.push(("SSL_CERT_FILE".to_string(), bundle.display().to_string()));
            (env, None)
        }
        Err(error) => {
            // A stale bundle from an earlier release used the Mac's system list; it must not be
            // mistaken for the right one.
            let _ = std::fs::remove_file(trust_bundle_path(dir));
            (env, Some(error))
        }
    }
}

fn trust_bundle_path(dir: &Path) -> PathBuf {
    dir.join("cacert.pem")
}

/// Writes `<data>/asset-proxy/cacert.pem` = Roblox's own CA list + the CREBLOX root.
fn build_trust_bundle(dir: &Path) -> Result<PathBuf, String> {
    let ca_path = dir.join(ca::CA_CERT_FILE);
    let ca_pem = std::fs::read_to_string(&ca_path).map_err(|error| {
        format!(
            "could not read the CREBLOX CA {}: {error}",
            ca_path.display()
        )
    })?;
    let location = crate::roblox_bundle::detect()?;
    let relative = crate::roblox_bundle::CA_BUNDLE_FILES[0];
    let source = location.app.join(relative);
    let roblox = std::fs::read_to_string(&source).map_err(|error| {
        format!(
            "could not read Roblox's own CA file {}: {error}",
            source.display()
        )
    })?;
    let (base, _) = crate::roblox_bundle::strip_ca_block(&roblox);
    let mut text = base;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if !crate::roblox_bundle::ca_root_in_text(&ca_pem, &text) {
        text.push_str(ca_pem.trim());
        text.push('\n');
    }
    let path = trust_bundle_path(dir);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, text.as_bytes())
            .map_err(|error| format!("could not write {}: {error}", temp.display()))?;
        std::fs::rename(&temp, &path).map_err(|error| {
            let _ = std::fs::remove_file(&temp);
            format!("could not replace {}: {error}", path.display())
        })?;
    }
    Ok(path)
}

/// A read-only report of the built bundle and the Roblox CA file it came from.
fn trust_bundle_status(dir: &Path) -> TrustBundleStatus {
    let path = trust_bundle_path(dir);
    let mut status = TrustBundleStatus {
        path: path.display().to_string(),
        ..TrustBundleStatus::default()
    };
    let ca_pem = std::fs::read_to_string(dir.join(ca::CA_CERT_FILE)).unwrap_or_default();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            status.certs = crate::roblox_bundle::count_certificates(&text);
            status.root_present = crate::roblox_bundle::ca_root_in_text(&ca_pem, &text);
        }
        Err(error) => status.error = Some(format!("not built yet: {error}")),
    }
    match crate::roblox_bundle::detect() {
        Ok(location) => {
            let relative = crate::roblox_bundle::CA_BUNDLE_FILES[0];
            let source = location.app.join(relative);
            match std::fs::read_to_string(&source) {
                Ok(text) => {
                    status.source = format!(
                        "Roblox {} — {} ({} certificates)",
                        location.version,
                        source.display(),
                        crate::roblox_bundle::count_certificates(&text)
                    );
                }
                Err(error) => {
                    status.error = Some(format!(
                        "Roblox's own CA file {} could not be read: {error}",
                        source.display()
                    ));
                }
            }
        }
        Err(error) => status.error = Some(error),
    }
    status
}

/// `pgrep` for a process with this exact name. Any failure means "not running".
pub fn fleasion_running() -> bool {
    #[cfg(target_os = "macos")]
    {
        for name in ["Fleasion", "fleasion", "Fleasion-Proxy"] {
            if std::process::Command::new("/usr/bin/pgrep")
                .args(["-x", name])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn read_ca_state(
    dir: &Path,
) -> (
    Option<String>,
    Option<crate::roblox_bundle::CaStepRecord>,
) {
    let text = std::fs::read_to_string(dir.join("roblox-ca.json")).unwrap_or_default();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (None, None);
    };
    let version = value
        .get("version")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let last = value
        .get("last")
        .and_then(|value| serde_json::from_value(value.clone()).ok());
    (version, last)
}

fn write_ca_state(
    path: &Path,
    version: Option<&str>,
    last: Option<&crate::roblox_bundle::CaStepRecord>,
) {
    let mut value = serde_json::Map::new();
    if let Some(version) = version {
        value.insert("version".to_string(), serde_json::json!(version));
    }
    if let Some(last) = last {
        value.insert("last".to_string(), serde_json::json!(last));
    }
    let Ok(text) = serde_json::to_string(&serde_json::Value::Object(value)) else {
        return;
    };
    let temp = path.with_extension("json.tmp");
    if std::fs::write(&temp, text).is_ok() && std::fs::rename(&temp, path).is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn launch_slot() -> &'static Mutex<Option<LaunchRecord>> {
    static SLOT: OnceLock<Mutex<Option<LaunchRecord>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Records the handoff that just happened. Called from the launch worker thread.
pub fn record_launch(method: &str, place_id: u64, proxied: bool) {
    if let Ok(mut slot) = launch_slot().lock() {
        *slot = Some(LaunchRecord {
            at: now_secs(),
            place_id,
            method: method.to_string(),
            proxied,
            ..LaunchRecord::default()
        });
    }
}

/// The watcher saw the player log reach a live game for this launch.
pub fn record_launch_in_game() {
    if let Ok(mut slot) = launch_slot().lock() {
        if let Some(record) = slot.as_mut() {
            record.in_game = true;
        }
    }
}

/// Why Roblox was closed after a launch, with the log state that justified it.
pub fn record_launch_close(reason: &str, state: &str) {
    if let Ok(mut slot) = launch_slot().lock() {
        if let Some(record) = slot.as_mut() {
            record.close_reason = Some(reason.to_string());
            record.close_state = Some(state.to_string());
        }
    }
}

pub fn launch_record() -> Option<LaunchRecord> {
    launch_slot().lock().ok().and_then(|slot| slot.clone())
}

/// Age of the last launch, if it went through the proxy. The watcher uses this for its 60 s
/// no-close window after a proxied launch.
pub fn proxied_launch_age_ms() -> Option<u64> {
    let record = launch_record()?;
    if !record.proxied {
        return None;
    }
    let now = now_secs();
    Some(now.saturating_sub(record.at).saturating_mul(1_000))
}

/// "Play without proxy" asks for one launch to skip the routing. Keyed by place id and only
/// honoured for two minutes (a party or matchmaker launch may wait that long), so a failed
/// ticket fetch cannot leak the bypass into the next launch.
fn bypass_slot() -> &'static Mutex<Option<(u64, Instant)>> {
    static SLOT: OnceLock<Mutex<Option<(u64, Instant)>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

pub fn request_proxy_bypass(place_id: u64) {
    if let Ok(mut slot) = bypass_slot().lock() {
        *slot = Some((place_id, Instant::now()));
    }
}

pub fn clear_proxy_bypass() {
    if let Ok(mut slot) = bypass_slot().lock() {
        *slot = None;
    }
}

/// Takes the bypass for this exact place, if one is still fresh.
pub fn take_proxy_bypass(place_id: u64) -> bool {
    let Ok(mut slot) = bypass_slot().lock() else {
        return false;
    };
    match *slot {
        Some((requested, at)) if requested == place_id && at.elapsed() < Duration::from_secs(120) => {
            *slot = None;
            true
        }
        Some((_, at)) if at.elapsed() >= Duration::from_secs(120) => {
            *slot = None;
            false
        }
        _ => false,
    }
}

static CONTROLLER: OnceLock<Controller> = OnceLock::new();

/// The process-wide controller. One listener, one owner of the system proxy.
pub fn controller() -> &'static Controller {
    CONTROLLER.get_or_init(|| {
        let dir = crate::auth::data_dir().join("asset-proxy");
        Controller::new(dir)
    })
}

/// Settings snapshot the launch path needs, kept here so no caller reads the file twice.
pub fn config_from(settings: &crate::settings::Settings) -> (server::Config, RoutingMethod) {
    (
        server::Config {
            port: settings.proxy_port,
            telemetry_block: settings.proxy_telemetry_block,
            capture_memory: settings.proxy_capture,
            capture_disk: settings.proxy_capture_disk,
            max_tls: server::MaxTls::from_key(&settings.proxy_tls_max),
            intercept_ready: true,
            upstream: Upstreams::default(),
        },
        RoutingMethod::from_key(&settings.proxy_method),
    )
}

/// Called by every launch path, before Roblox is started.
pub fn prepare_launch(settings: &crate::settings::Settings) -> LaunchRouting {
    let (config, method) = config_from(settings);
    if settings.proxy_enabled && settings.proxy_ca_in_bundle {
        let controller = controller();
        if let Some(Err(e)) = controller.maintain_bundle_ca(true) {
            controller.set_notice(Some(format!("The CA in Roblox.app was not updated: {e}")));
        }
    }
    if !settings.proxy_enabled {
        return LaunchRouting {
            env: Vec::new(),
            proxied: false,
            method,
            notice: None,
        };
    }
    controller().prepare_launch(config, method)
}

/// Called once at startup, before any settings UI exists, to undo a crashed run's proxy.
pub fn startup_recovery() {
    let _ = thread::Builder::new()
        .name("creblox-proxy-recover".to_string())
        .spawn(|| {
            controller().recover_stale_route();
            // A block left by a run that died points at a port nothing answers: take it out.
            if let Some(line) = redirect::sweep() {
                controller().set_notice(Some(line));
            }
            redirect::start_keeper();
        });
}

/// Called by the process watcher when Roblox starts or exits.
/// The native picker for a replacement image. Validation happens when the rule is added.
#[cfg(target_os = "macos")]
pub fn pick_replacement_file() -> Option<String> {
    let script = "POSIX path of (choose file with prompt \"Choose the image that replaces this asset\" of type {\"public.image\"})";
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn pick_replacement_file() -> Option<String> {
    None
}

pub fn roblox_running(running: bool) {
    if running {
        controller().roblox_started();
    } else {
        controller().roblox_exited();
    }
}
