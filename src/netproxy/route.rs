//! How Roblox is pointed at the loopback listener, and how that is undone.
//!
//! Two methods, both selectable in Settings:
//!
//! * **Launch with proxy** (default, and what Fleasion v2.4 made its default on macOS): Roblox
//!   is started with the conventional proxy variables aimed at `127.0.0.1:<port>`. Nothing
//!   outside that one process changes, so there is no system state to restore and a crash
//!   cannot leave the Mac without a network.
//! * **System proxy** (fallback): `networksetup` points every enabled service at the listener.
//!   The previous values are written to `system-proxy-restore.json` *before* the first change,
//!   restored on disable, on Roblox exit, on quit, and at the next start if CREBLOX died.
//!   While the route is applied a watchdog checks that the listener still answers; if it does
//!   not, the saved values go back immediately.
//!
//! A hosts-file redirect is deliberately not offered: it needs port 443 and administrator
//! rights, and if the listener stops the machine has no working HTTPS at all. The two methods
//! above cover the same traffic without that failure mode.

use std::fs;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const RESTORE_FILE: &str = "system-proxy-restore.json";
pub const RESTORE_VERSION: u32 = 1;

/// One HTTP or HTTPS proxy setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn describe(&self) -> String {
        if self.enabled {
            format!("{}:{}", self.host, self.port)
        } else {
            "off".to_string()
        }
    }
}

/// A service's settings before CREBLOX touched anything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceSnapshot {
    pub service: String,
    pub web: Endpoint,
    pub secure: Endpoint,
}

/// The file that makes a crash recoverable.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub version: u32,
    /// The listener port that was applied, so a watchdog can tell "ours" from someone else's.
    pub port: u16,
    pub created_at: u64,
    pub services: Vec<ServiceSnapshot>,
}

impl Saved {
    pub fn count(&self) -> usize {
        self.services.len()
    }
}

/// The OS side of the system proxy. A trait so the save/restore logic runs in the VM tests.
pub trait Backend: Send + Sync {
    fn services(&self) -> Result<Vec<String>, String>;
    fn endpoint(&self, service: &str, secure: bool) -> Result<Endpoint, String>;
    fn set(&self, service: &str, secure: bool, endpoint: &Endpoint) -> Result<(), String>;
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// macOS' `networksetup`. Every call is a short, bounded child process.
pub struct MacBackend;

#[cfg(target_os = "macos")]
impl Backend for MacBackend {
    fn services(&self) -> Result<Vec<String>, String> {
        let out = std::process::Command::new("/usr/sbin/networksetup")
            .arg("-listallnetworkservices")
            .output()
            .map_err(|e| format!("networksetup could not run: {e}"))?;
        if !out.status.success() {
            return Err("networksetup could not list the network services".to_string());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut services = Vec::new();
        for line in text.lines().skip(1) {
            let line = line.trim();
            if line.is_empty() || line.starts_with('*') {
                // A leading asterisk marks a disabled service; leaving it alone is correct.
                continue;
            }
            services.push(line.to_string());
            if services.len() >= 16 {
                break;
            }
        }
        if services.is_empty() {
            return Err("no enabled network service was found".to_string());
        }
        Ok(services)
    }

    fn endpoint(&self, service: &str, secure: bool) -> Result<Endpoint, String> {
        let flag = if secure {
            "-getsecurewebproxy"
        } else {
            "-getwebproxy"
        };
        let out = std::process::Command::new("/usr/sbin/networksetup")
            .args([flag, service])
            .output()
            .map_err(|e| format!("networksetup could not run: {e}"))?;
        if !out.status.success() {
            return Err(format!("networksetup could not read {service}"));
        }
        parse_endpoint(&String::from_utf8_lossy(&out.stdout))
    }

    fn set(&self, service: &str, secure: bool, endpoint: &Endpoint) -> Result<(), String> {
        let set_flag = if secure {
            "-setsecurewebproxy"
        } else {
            "-setwebproxy"
        };
        let state_flag = if secure {
            "-setsecurewebproxystate"
        } else {
            "-setwebproxystate"
        };
        if endpoint.enabled {
            let out = std::process::Command::new("/usr/sbin/networksetup")
                .args([
                    set_flag,
                    service,
                    &endpoint.host,
                    &endpoint.port.to_string(),
                ])
                .output()
                .map_err(|e| format!("networksetup could not run: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "networksetup refused the proxy for {service}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        let out = std::process::Command::new("/usr/sbin/networksetup")
            .args([
                state_flag,
                service,
                if endpoint.enabled { "on" } else { "off" },
            ])
            .output()
            .map_err(|e| format!("networksetup could not run: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "networksetup refused the proxy state for {service}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl Backend for MacBackend {
    fn services(&self) -> Result<Vec<String>, String> {
        Err("the system proxy can only be changed on macOS".to_string())
    }

    fn endpoint(&self, _service: &str, _secure: bool) -> Result<Endpoint, String> {
        Err("the system proxy can only be read on macOS".to_string())
    }

    fn set(&self, _service: &str, _secure: bool, _endpoint: &Endpoint) -> Result<(), String> {
        Err("the system proxy can only be changed on macOS".to_string())
    }
}

/// Parses `networksetup -getwebproxy` / `-getsecurewebproxy` output.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn parse_endpoint(text: &str) -> Result<Endpoint, String> {
    let mut endpoint = Endpoint::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "enabled" => endpoint.enabled = value.trim().eq_ignore_ascii_case("yes"),
            "server" => endpoint.host = value.trim().to_string(),
            "port" => endpoint.port = value.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    Ok(endpoint)
}

/// Writes the undo information before anything is changed.
fn save(path: &Path, saved: &Saved) -> Result<(), String> {
    let text =
        serde_json::to_string_pretty(saved).map_err(|e| format!("proxy snapshot: {e}"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut file = fs::File::create(&tmp)
        .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    file.write_all(text.as_bytes())
        .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    file.sync_all().ok();
    fs::rename(&tmp, path).map_err(|e| format!("could not move {} into place: {e}", path.display()))
}

pub fn load_saved(path: &Path) -> Option<Saved> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Saved>(&text).ok()
}

/// Applies the listener to every enabled service, saving the old values first.
///
/// A stale restore file is applied before anything else, so an interrupted previous run can
/// never be stacked under a new snapshot.
pub fn apply(backend: &dyn Backend, port: u16, save_path: &Path) -> Result<Saved, String> {
    if save_path.exists() {
        restore(backend, save_path)?;
    }
    let services = backend.services()?;
    let mut saved = Saved {
        version: RESTORE_VERSION,
        port,
        created_at: now_secs(),
        services: Vec::with_capacity(services.len()),
    };
    for service in &services {
        saved.services.push(ServiceSnapshot {
            service: service.clone(),
            web: backend.endpoint(service, false)?,
            secure: backend.endpoint(service, true)?,
        });
    }
    save(save_path, &saved)?;
    let endpoint = Endpoint {
        enabled: true,
        host: "127.0.0.1".to_string(),
        port,
    };
    for snapshot in &saved.services {
        if let Err(e) = backend.set(&snapshot.service, false, &endpoint) {
            let _ = restore(backend, save_path);
            return Err(e);
        }
        if let Err(e) = backend.set(&snapshot.service, true, &endpoint) {
            let _ = restore(backend, save_path);
            return Err(e);
        }
    }
    Ok(saved)
}

/// Puts every saved value back. The file is only removed once every service was restored, so a
/// partial failure is retried on the next start instead of being forgotten.
pub fn restore(backend: &dyn Backend, save_path: &Path) -> Result<usize, String> {
    let Some(saved) = load_saved(save_path) else {
        let _ = fs::remove_file(save_path);
        return Ok(0);
    };
    let mut errors = Vec::new();
    for snapshot in &saved.services {
        if let Err(e) = backend.set(&snapshot.service, false, &snapshot.web) {
            errors.push(e);
        }
        if let Err(e) = backend.set(&snapshot.service, true, &snapshot.secure) {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        fs::remove_file(save_path)
            .map_err(|e| format!("could not remove {}: {e}", save_path.display()))?;
        Ok(saved.services.len())
    } else {
        Err(errors.join("; "))
    }
}

/// True when something accepts connections on the loopback port.
pub fn probe(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

/// What the diagnostics card says about the system proxy.
#[derive(Clone, Debug, Default)]
pub struct SystemState {
    /// A restore file exists: CREBLOX believes it changed the system proxy.
    pub applied: bool,
    pub services: usize,
    pub reachable: bool,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub error: Option<String>,
}

pub fn system_state(path: &Path, port: u16) -> SystemState {
    match load_saved(path) {
        Some(saved) => SystemState {
            applied: true,
            services: saved.count(),
            reachable: probe(if port == 0 { saved.port } else { port }),
            error: None,
        },
        None => SystemState {
            applied: false,
            services: 0,
            reachable: probe(port),
            error: None,
        },
    }
}

/// On start: undo anything a previous process left behind. Returns a line to log when it did.
pub fn recover_on_start(backend: &dyn Backend, save_path: &Path) -> Option<String> {
    if !save_path.exists() {
        return None;
    }
    if let Some(saved) = load_saved(save_path) {
        if probe(saved.port) {
            // Another CREBLOX instance is already serving; leaving its route alone is right.
            return Some("another proxy still answers; leaving the system proxy alone".to_string());
        }
    }
    match restore(backend, save_path) {
        Ok(n) => Some(format!("restored the system proxy for {n} network service(s)")),
        Err(e) => Some(format!("could not restore the system proxy: {e}")),
    }
}

/// Turns off a proxy setting that points at a loopback port nothing is listening on.
///
/// This is the repair path for a stale proxy another tool (or an earlier CREBLOX crash) left
/// behind: a dead `127.0.0.1` proxy is the one case where the Mac has no working network and
/// the right value is unambiguously "off". A live port is never touched.
pub fn repair_dead_loopback(backend: &dyn Backend) -> Result<usize, String> {
    let mut changed = 0;
    for service in backend.services()? {
        for secure in [false, true] {
            let endpoint = backend.endpoint(&service, secure)?;
            let loopback = matches!(
                endpoint.host.trim().to_ascii_lowercase().as_str(),
                "127.0.0.1" | "localhost" | "::1"
            );
            if endpoint.enabled && loopback && !probe(endpoint.port) {
                backend.set(&service, secure, &Endpoint::default())?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}
