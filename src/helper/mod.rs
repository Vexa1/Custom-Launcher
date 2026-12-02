//! The privileged hosts-redirect helper: install, remove, state, and the daemon entry point.
//!
//! The helper exists because pointing Roblox's asset hosts at this Mac needs root: `/etc/hosts`
//! and a listener on port 443. It installs a launchd daemon that answers the control protocol
//! (`ping`, `status`, `hosts add/remove`, `relay start/stop`), writes only the marked hosts block,
//! and forwards 443 to the proxy without decrypting anything. It is not running at all until the
//! user approves the administrator prompt in Settings → Assets → Asset proxy.
//!
//! Costs nothing when it is not installed: [`status`] checks two paths and, only if both exist,
//! asks the socket one short question. A helper left behind by an older build answers in another
//! protocol and is reported as [`State::Outdated`]; [`upgrade_if_outdated`] puts this build's
//! binary over it.
//!
//! When the app goes silent while a block is planted, the watchdog takes the block out **and**
//! closes 443, so a crashed CREBLOX leaves neither a redirect nor a listener behind.

pub mod apply;
pub mod control;
pub mod hosts;
pub mod relay;

/// launchd label and the three files an install owns.
pub const LABEL: &str = "com.creblox.helper";
pub const HELPER_BIN: &str = "/Library/PrivilegedHelperTools/com.creblox.helper";
pub const PLIST: &str = "/Library/LaunchDaemons/com.creblox.helper.plist";
pub const SOCKET: &str = "/var/run/com.creblox.helper.sock";
/// The argument launchd starts this same binary with.
pub const DAEMON_FLAG: &str = "--helper-daemon";

/// What the Settings card and Copy diagnostics show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    NotInstalled,
    Running {
        version: String,
    },
    /// Installed and answering, but in a protocol this build does not speak: the root copy is
    /// from an older CREBLOX. Every command to it is refused until it is replaced.
    Outdated {
        version: String,
        protocol: u32,
    },
    /// Installed, but the daemon did not answer: not loaded, crashed, or the socket is stale.
    Stopped {
        reason: String,
    },
    /// Installed badly, or this platform cannot host it.
    Unavailable {
        reason: String,
    },
}

impl State {
    pub fn label(&self) -> String {
        match self {
            State::NotInstalled => "not installed".to_string(),
            State::Running { version } => format!("running, helper {version}"),
            State::Outdated { version, protocol } => format!(
                "outdated — helper {version} speaks protocol {protocol} and this build needs {}; \
                 reinstall it",
                control::PROTOCOL_VERSION
            ),
            State::Stopped { reason } => format!("installed, not answering — {reason}"),
            State::Unavailable { reason } => format!("unavailable — {reason}"),
        }
    }

    pub fn version(&self) -> Option<&str> {
        match self {
            State::Running { version } => Some(version.as_str()),
            _ => None,
        }
    }

    /// What one `ping` answer means. A helper that answers in another protocol is `Outdated`,
    /// never `Running`: none of its commands may be trusted, but it is the same install and the
    /// same fix (put this build's binary over it).
    pub fn from_ping(answer: Result<control::Response, String>) -> State {
        match answer {
            Ok(response) if response.protocol != control::PROTOCOL_VERSION => State::Outdated {
                version: response.version,
                protocol: response.protocol,
            },
            Ok(response) if response.ok => State::Running {
                version: response.version,
            },
            Ok(response) => State::Stopped {
                reason: response.detail,
            },
            Err(reason) => State::Stopped { reason },
        }
    }
}

/// The helper's state, cheap enough for the status worker to ask on every refresh.
pub fn status() -> State {
    #[cfg(not(target_os = "macos"))]
    {
        State::Unavailable {
            reason: "the helper is macOS only".to_string(),
        }
    }
    #[cfg(target_os = "macos")]
    {
        let bin = std::path::Path::new(HELPER_BIN).exists();
        let plist = std::path::Path::new(PLIST).exists();
        if !bin && !plist {
            return State::NotInstalled;
        }
        if !bin || !plist {
            return State::Unavailable {
                reason: format!(
                    "the install is incomplete ({} {}, the plist {})",
                    HELPER_BIN,
                    if bin { "is there" } else { "is missing" },
                    if plist { "is there" } else { "is missing" }
                ),
            };
        }
        State::from_ping(ask_unchecked(control::Request::Ping))
    }
}

/// One request over the socket, answered or not.
#[cfg(unix)]
pub fn ask(request: control::Request) -> Result<control::Response, String> {
    let response = ask_unchecked(request)?;
    if response.protocol != control::PROTOCOL_VERSION {
        return Err(format!(
            "the helper speaks protocol {} and this build expects {}; reinstall the helper",
            response.protocol,
            control::PROTOCOL_VERSION
        ));
    }
    Ok(response)
}

/// The socket exchange without the protocol check, so `status` can recognise an old helper
/// instead of calling it a stranger. Never use this to decide whether a command is safe.
#[cfg(unix)]
fn ask_unchecked(request: control::Request) -> Result<control::Response, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::time::Duration;

    let mut stream = std::os::unix::net::UnixStream::connect(SOCKET)
        .map_err(|e| format!("could not reach the helper socket: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(700)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(700)));
    let text = serde_json::to_string(&request)
        .map_err(|e| format!("could not encode the request: {e}"))?;
    stream
        .write_all(format!("{text}\n").as_bytes())
        .map_err(|e| format!("could not ask the helper: {e}"))?;
    let _ = stream.flush();
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|e| format!("the helper did not answer: {e}"))?;
    serde_json::from_str(line.trim())
        .map_err(|_| "the helper answered something that is not a CREBLOX answer".to_string())
}

#[cfg(not(unix))]
pub fn ask(_request: control::Request) -> Result<control::Response, String> {
    Err("the helper is unix only".to_string())
}

/// Installs the daemon. One administrator prompt, one script, no other elevation.
pub fn install() -> Result<String, String> {
    #[cfg(not(target_os = "macos"))]
    {
        Err("the helper is macOS only".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe()
            .map_err(|e| format!("could not find the CREBLOX binary: {e}"))?;
        // SAFETY: getuid takes no arguments and cannot fail.
        let uid = unsafe { libc::getuid() };
        let script = install_script(&exe, uid);
        elevated(&script)?;
        match status() {
            State::Running { version } => Ok(format!(
                "The helper is installed and running (version {version}). Hosts redirect and \
                 the relay are ready."
            )),
            other => Err(format!(
                "The helper files were installed, but it did not answer: {}. Try Remove helper \
                 and Install helper again.",
                other.label()
            )),
        }
    }
}

/// Replaces an installed helper that speaks another protocol with this build's own.
///
/// Updating the app replaces its binary, but not the root copy in `/Library`; the old helper
/// then answers every command with a protocol this build refuses. The only fix is the binary,
/// so this runs the same one-prompt install rather than leaving the redirect refusing.
///
/// Only a user action calls this — never the quit path, where an administrator prompt would
/// appear with nothing left to do about it.
pub fn upgrade_if_outdated() -> Result<Option<String>, String> {
    #[cfg(not(target_os = "macos"))]
    {
        Err("the helper is macOS only".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let State::Outdated { version, protocol } = status() else {
            return Ok(None);
        };
        let note = install()?;
        match status() {
            State::Running { version: now } => Ok(Some(format!(
                "The installed helper was version {version} (protocol {protocol}); it was \
                 replaced with this build's helper ({now}). {note}"
            ))),
            other => Err(format!(
                "The old helper ({version}) was replaced, but the new one is {}. Try Remove \
                 helper and Install helper again.",
                other.label()
            )),
        }
    }
}

/// Removes the plist, the binary and the socket, and verifies all three are gone.
pub fn remove() -> Result<String, String> {
    #[cfg(not(target_os = "macos"))]
    {
        Err("the helper is macOS only".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        // `launchctl unload` is the Catalina-era spelling; `launchctl bootout` would fail there.
        let script = format!(
            "launchctl unload -w {PLIST} 2>/dev/null || true\n\
             rm -f {PLIST}\n\
             rm -f {HELPER_BIN}\n\
             rm -f {SOCKET}\n"
        );
        elevated(&script)?;
        let mut left: Vec<&str> = Vec::new();
        for path in [PLIST, HELPER_BIN, SOCKET] {
            if std::path::Path::new(path).exists() {
                left.push(path);
            }
        }
        if left.is_empty() {
            Ok("The helper is removed: plist, binary and socket are gone.".to_string())
        } else {
            Err(format!(
                "The helper is still partly installed; these remain: {}.",
                left.join(", ")
            ))
        }
    }
}

#[cfg(target_os = "macos")]
fn install_script(exe: &std::path::Path, uid: u32) -> String {
    format!(
        "set -e\n\
         mkdir -p /Library/PrivilegedHelperTools\n\
         cp -f {exe} {bin}\n\
         chown root:wheel {bin}\n\
         chmod 755 {bin}\n\
         cat > {plist} <<'CREBLOX_PLIST'\n\
         <?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>Label</key><string>{label}</string>\n\
         \x20 <key>ProgramArguments</key>\n\
         \x20 <array><string>{bin}</string><string>{flag}</string></array>\n\
         \x20 <key>EnvironmentVariables</key>\n\
         \x20 <dict><key>CREBLOX_HELPER_UID</key><string>{uid}</string></dict>\n\
         \x20 <key>RunAtLoad</key><true/>\n\
         \x20 <key>KeepAlive</key><true/>\n\
         \x20 <key>UserName</key><string>root</string>\n\
         </dict>\n\
         </plist>\n\
         CREBLOX_PLIST\n\
         chown root:wheel {plist}\n\
         chmod 644 {plist}\n\
         launchctl unload {plist} 2>/dev/null || true\n\
         launchctl load -w {plist}\n",
        exe = shell_quote(&exe.display().to_string()),
        bin = HELPER_BIN,
        plist = PLIST,
        label = LABEL,
        flag = DAEMON_FLAG,
        uid = uid
    )
}

/// Puts a saved hosts copy back over the system file after one administrator prompt, then reads
/// the file and compares it with the copy. Used by Repair when the helper is not running.
///
/// The copy must not contain a CREBLOX block: restoring one would put the redirect back.
pub fn restore_hosts_copy(saved: &std::path::Path) -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = saved;
        Err("the hosts redirect is a macOS routing path".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let text = std::fs::read_to_string(saved)
            .map_err(|e| format!("could not read {}: {e}", saved.display()))?;
        if text.len() > 1024 * 1024 {
            return Err("the saved copy is too large to be a hosts file".to_string());
        }
        match hosts::inspect(&text) {
            hosts::Planted::Absent => {}
            other => {
                return Err(format!(
                    "the saved copy is not a clean hosts file ({other:?}); refusing to restore it"
                ))
            }
        }
        let script = format!(
            "cp -f {src} {dst}\nchown root:wheel {dst}\nchmod 644 {dst}\n",
            src = shell_quote(&saved.display().to_string()),
            dst = apply::SYSTEM
        );
        elevated(&script)?;
        let after = apply::HostsFile::system()
            .read()
            .map_err(|e| format!("{e}; the file may not have been restored"))?;
        if after != text {
            return Err("the file does not match the saved copy after the restore".to_string());
        }
        Ok(())
    }
}

/// Runs a script as root after macOS's own administrator prompt.
#[cfg(target_os = "macos")]
fn elevated(script: &str) -> Result<(), String> {
    // The script goes in a private folder and is run by /bin/sh, so the AppleScript command
    // line stays short and no quoting of a long script happens inside AppleScript.
    let dir = std::env::temp_dir().join(format!("creblox-helper-{}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not prepare the installer: {e}"))?;
    let path = dir.join("run.sh");
    std::fs::write(&path, script).map_err(|e| format!("could not write the installer: {e}"))?;
    let command = format!("/bin/sh {}", shell_quote(&path.display().to_string()));
    let apple = format!(
        "do shell script {} with administrator privileges",
        applescript_string(&command)
    );
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(&apple)
        .output()
        .map_err(|e| format!("could not ask macOS for permission: {e}"))?;
    let _ = std::fs::remove_dir_all(&dir);
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    if text.contains("User canceled") || text.contains("-128") {
        return Err("the administrator prompt was cancelled, so nothing was changed".to_string());
    }
    Err(format!("macOS refused the change: {}", text.trim()))
}

/// Single-quoted for /bin/sh.
#[cfg(target_os = "macos")]
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// A double-quoted AppleScript string literal.
#[cfg(target_os = "macos")]
fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Is something answering on the port the hosts block points at?
///
/// The redirect asks this before it writes anything: a block with nothing behind it turns every
/// asset request into a failure.
pub fn relay_ready() -> bool {
    relay::listening(relay::PORT)
}

/// Starts the relay to the proxy's loopback port. Binding 443 is why this is a helper command.
pub fn relay_start(target: u16) -> Result<String, String> {
    ask(control::Request::Relay {
        action: control::Side::Start,
        port: Some(target),
    })
    .and_then(|answer| {
        if answer.ok {
            Ok(answer.detail)
        } else {
            Err(answer.detail)
        }
    })
}

/// Stops the relay and closes its port. Nothing else is affected.
pub fn relay_stop() -> Result<String, String> {
    ask(control::Request::Relay {
        action: control::Side::Stop,
        port: None,
    })
    .and_then(|answer| {
        if answer.ok {
            Ok(answer.detail)
        } else {
            Err(answer.detail)
        }
    })
}

/// How long the app may stay silent while a block is planted before the watchdog removes it.
const HEARTBEAT_GAP: std::time::Duration = std::time::Duration::from_secs(12);

/// The daemon's backend: it edits the system hosts file, and it takes the block back out when the
/// app stops answering, so a crashed or killed CREBLOX cannot leave a redirect behind.
pub struct DaemonActions {
    file: apply::HostsFile,
    /// Seconds since the daemon started, written by every `ping`.
    last_seen: std::sync::Arc<std::sync::atomic::AtomicU64>,
    started: std::time::Instant,
    watchdog: Option<std::thread::JoinHandle<()>>,
    /// The root relay, while it is up. Shared with the watchdog, so the crash path closes port
    /// 443 too: a listener the app asked for must not outlive the app.
    root_relay: std::sync::Arc<std::sync::Mutex<Option<relay::Relay>>>,
}

/// The relay slot, whether or not a panic left the mutex poisoned. A panic elsewhere in this
/// daemon must not take port 443's control away.
fn lock_relay(
    shared: &std::sync::Mutex<Option<relay::Relay>>,
) -> std::sync::MutexGuard<'_, Option<relay::Relay>> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Takes the relay out of its slot, closing port 443 if it was up. `true` if one was running,
/// so a `stop` can say whether it did anything.
pub fn take_relay(shared: &std::sync::Mutex<Option<relay::Relay>>) -> bool {
    let taken = lock_relay(shared).take();
    let had = taken.is_some();
    drop(taken);
    had
}

/// The crash path: the app has stopped answering, so the block comes out and the root listener
/// that answered it is closed. Splitting this from the watchdog thread is what lets a test drive
/// both steps without waiting out [`HEARTBEAT_GAP`].
///
/// Best effort, and idempotent: it runs on every watchdog tick until the block reads back
/// absent, and a second call with nothing planted simply closes nothing.
pub fn stand_down(file: &apply::HostsFile, shared: &std::sync::Mutex<Option<relay::Relay>>) {
    let _ = file.unplant();
    take_relay(shared);
}

impl DaemonActions {
    pub fn system() -> Self {
        Self::at(apply::HostsFile::system())
    }

    pub fn at(file: apply::HostsFile) -> Self {
        Self {
            file,
            last_seen: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            started: std::time::Instant::now(),
            watchdog: None,
            root_relay: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }

    /// What the relay is doing, for the `status` answer.
    fn relay_line(&self) -> String {
        match lock_relay(&self.root_relay).as_ref() {
            Some(relay) => format!(
                "listening on 127.0.0.1:{} and forwarding to 127.0.0.1:{}",
                relay.port(),
                relay.target()
            ),
            None => "not running, so the block points at nothing".to_string(),
        }
    }

    fn touch(&self) {
        self.last_seen.store(
            self.started.elapsed().as_secs(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Starts the watchdog once a block exists. If it already ran and finished, it is re-armed.
    fn arm(&mut self) {
        if self.watchdog.as_ref().is_some_and(|handle| !handle.is_finished()) {
            return;
        }
        let file = self.file.clone();
        let last_seen = std::sync::Arc::clone(&self.last_seen);
        let relay = std::sync::Arc::clone(&self.root_relay);
        let started = self.started;
        self.watchdog = std::thread::Builder::new()
            .name("creblox-helper-watchdog".to_string())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let now = started.elapsed().as_secs();
                let seen = last_seen.load(std::sync::atomic::Ordering::Relaxed);
                if now.saturating_sub(seen) > HEARTBEAT_GAP.as_secs() {
                    // The app stopped talking: a quit, a crash or a kill. Best effort every tick;
                    // a failed write is retried rather than reported, because nobody is left to
                    // read the answer. The listener goes with the block.
                    stand_down(&file, &relay);
                }
                if matches!(file.state(), Ok(hosts::Planted::Absent)) {
                    return;
                }
            })
            .ok();
    }
}

impl control::Actions for DaemonActions {
    fn ping(&mut self) -> control::Response {
        self.touch();
        control::Response::pong()
    }

    fn status(&mut self) -> control::Response {
        match self.file.state() {
            Ok(hosts::Planted::Present { hosts, duplicates }) => control::Response::status(
                format!(
                    "hosts redirect is in place for {} hosts{}; relay is {}",
                    hosts.len(),
                    if duplicates > 0 {
                        format!(" ({duplicates} duplicate block(s) present)")
                    } else {
                        String::new()
                    },
                    self.relay_line(),
                ),
            ),
            Ok(hosts::Planted::Absent) => control::Response::status(
                "no hosts redirect is in place; the file is untouched".to_string(),
            ),
            Ok(hosts::Planted::Malformed { reason }) => {
                control::Response::error(format!("the marked block is damaged: {reason}"))
            }
            Err(error) => control::Response::error(error),
        }
    }

    fn hosts(&mut self, action: control::Side) -> control::Response {
        match action {
            control::Side::Add => match self.file.plant() {
                Ok(_) => {
                    self.touch();
                    self.arm();
                    control::Response::done(
                        "planted",
                        format!(
                            "The block points {} hosts at this Mac. Every other line is unchanged; 
                             it is removed when CREBLOX stops answering.",
                            hosts::HOSTS.len()
                        ),
                    )
                }
                Err(error) => control::Response::error(error),
            },
            control::Side::Remove => match self.file.unplant() {
                Ok(true) => control::Response::done(
                    "removed",
                    "The block is gone and the file reads back without it.".to_string(),
                ),
                Ok(false) => control::Response::done(
                    "removed",
                    "There was no block; the file is unchanged.".to_string(),
                ),
                Err(error) => control::Response::error(error),
            },
            other => control::Response::error(format!("hosts takes add or remove, not {}", other.label())),
        }
    }

    fn relay(&mut self, action: control::Side, port: Option<u16>) -> control::Response {
        match action {
            control::Side::Start => {
                let Some(port) = port else {
                    return control::Response::error("relay start needs the proxy port");
                };
                take_relay(&self.root_relay);
                match relay::Relay::start(relay::PORT, port) {
                    Ok(relay) => {
                        let line = format!(
                            "The relay is listening on 127.0.0.1:{} and forwards to \
                             127.0.0.1:{port}. TLS is the proxy's own; nothing is decrypted \
                             here.",
                            relay.port()
                        );
                        *lock_relay(&self.root_relay) = Some(relay);
                        control::Response::done("relay", line)
                    }
                    Err(error) => control::Response::error(error),
                }
            }
            control::Side::Stop => {
                if take_relay(&self.root_relay) {
                    control::Response::done(
                        "relay",
                        "The relay is stopped and port 443 is closed.".to_string(),
                    )
                } else {
                    control::Response::done("relay", "The relay was not running.".to_string())
                }
            }
            other => control::Response::error(format!(
                "relay takes start or stop, not {}",
                other.label()
            )),
        }
    }
}

/// `creblox --helper-daemon`: the launchd side. Root only, one uid allowed, no GUI, no log.
pub fn run_daemon() -> Result<(), String> {
    #[cfg(not(unix))]
    {
        Err("the helper daemon is unix only".to_string())
    }
    #[cfg(unix)]
    {
        // SAFETY: geteuid takes no arguments.
        let uid = unsafe { libc::geteuid() };
        if uid != 0 {
            return Err("the helper only runs as root".to_string());
        }
        let allowed: u32 = std::env::var("CREBLOX_HELPER_UID")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .ok_or_else(|| {
                "CREBLOX_HELPER_UID is missing from the launchd job; refusing to start"
                    .to_string()
            })?;
        if allowed == 0 {
            return Err("CREBLOX_HELPER_UID is 0; refusing to serve root".to_string());
        }
        let listener = control::listen(std::path::Path::new(SOCKET))
            .map_err(|e| format!("could not open {SOCKET}: {e}"))?;
        let mut actions = DaemonActions::system();
        control::serve(listener, allowed, &mut actions);
        Ok(())
    }
}
