//! The hosts-file redirect: what it is, and every way back out of it.
//!
//! The block is written by the privileged helper, never by this process. This module decides
//! whether planting it is safe at all, keeps the saved copy, verifies what the file says after
//! every change, and takes the block out when the feature is off, when Roblox exits, when
//! CREBLOX quits, or when the thing that is supposed to answer on port 443 stops answering.
//!
//! Order is deliberate and is the whole safety argument: resolve the real addresses first, make
//! sure something will answer the redirected connections second, plant third. A step that cannot
//! be completed leaves the file untouched.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

use crate::helper::apply::HostsFile;
use crate::helper::{self, control, hosts};
use crate::netproxy::Upstreams;

/// The port the block points at. The relay that will answer there is a later step.
pub const RELAY_PORT: u16 = 443;

const BACKUP_DIR: &str = "hosts-backup";
const BACKUP_FILE: &str = "hosts";

/// True while a block of ours is planted: what the keeper watches and the heartbeat keeps alive.
static ARMED: AtomicBool = AtomicBool::new(false);

/// The saved copy is only written once, before the very first edit.
pub fn backup_path(data_dir: &Path) -> PathBuf {
    data_dir.join(BACKUP_DIR).join(BACKUP_FILE)
}

/// The real file. Reading it needs no privilege; writing it does, and only the helper does.
pub fn file() -> HostsFile {
    HostsFile::system()
}

/// What the redirect is doing, as the card and Copy diagnostics show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// No block in the file. This is the normal, safe state.
    #[default]
    Off,
    Active {
        hosts: usize,
    },
    /// A block is there, but nothing would answer the connections it points at this Mac.
    Stale {
        reason: String,
    },
    /// A marker without its pair, or a file that cannot be read.
    Damaged {
        reason: String,
    },
}

impl State {
    pub fn label(&self) -> String {
        match self {
            State::Off => "removed — the file has no CREBLOX block".to_string(),
            State::Active { hosts } if *hosts == 1 => {
                format!("active — {hosts} host points at this Mac")
            }
            State::Active { hosts } => format!("active — {hosts} hosts point at this Mac"),
            State::Stale { reason } => format!("stale — {reason}"),
            State::Damaged { reason } => format!("damaged — {reason}"),
        }
    }

}

/// Whether something would accept a connection on the port the block points at.
///
/// The block says `127.0.0.1`, so a redirected connection arrives here; if nothing is listening,
/// the redirect turns every asset request into a failure. This is the check that keeps the
/// feature from being enabled into a dead end.
pub fn relay_ready() -> bool {
    helper::relay_ready()
}

/// Reads the file and says what it means. Never changes anything.
pub fn state() -> State {
    if !cfg!(target_os = "macos") {
        // Off everywhere else: the redirect is a macOS routing path.
        return State::Off;
    }
    match file().state() {
        Err(error) => State::Damaged { reason: error },
        Ok(hosts::Planted::Absent) => State::Off,
        Ok(hosts::Planted::Malformed { reason }) => State::Damaged { reason },
        Ok(hosts::Planted::Present { hosts, .. }) => {
            if relay_ready() {
                State::Active { hosts: hosts.len() }
            } else {
                State::Stale {
                    reason: format!("the relay on 127.0.0.1:{RELAY_PORT} is not answering"),
                }
            }
        }
    }
}

/// Writes the saved copy the first time, and never overwrites it afterwards.
///
/// The copy must be the file as it was *without* our block, so a restore can never put a block
/// back, and it is read again after writing to prove the bytes match.
fn ensure_backup(data_dir: &Path) -> Result<PathBuf, String> {
    let path = backup_path(data_dir);
    if path.exists() {
        let saved = std::fs::read_to_string(&path)
            .map_err(|e| format!("the saved hosts copy cannot be read: {e}"))?;
        match hosts::inspect(&saved) {
            hosts::Planted::Absent => return Ok(path),
            _ => {
                return Err(
                    "The saved hosts copy contains a CREBLOX block, so it cannot be used to \
                     restore the file. Use Repair hosts file, which removes the block directly."
                        .to_string(),
                )
            }
        }
    }
    let current = file().read()?;
    match hosts::inspect(&current) {
        hosts::Planted::Absent => {}
        hosts::Planted::Malformed { reason } => {
            return Err(format!(
                "The hosts file has a damaged CREBLOX block ({reason}), so this run has no copy \
                 without one. Use Repair hosts file first."
            ))
        }
        hosts::Planted::Present { .. } => {
            return Err(
                "The hosts file already has a CREBLOX block from an earlier run, so there is no \
                 copy without one to save. Remove the redirect first."
                    .to_string(),
            )
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create the hosts backup folder: {e}"))?;
    }
    std::fs::write(&path, current.as_bytes())
        .map_err(|e| format!("could not save the hosts copy: {e}"))?;
    let written = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read the saved hosts copy back: {e}"))?;
    if written != current {
        return Err("The saved hosts copy does not match the file; nothing was changed.".to_string());
    }
    Ok(path)
}

/// Turns the redirect on. Every refusal happens before any byte is written.
pub fn enable(data_dir: &Path) -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("The hosts redirect is a macOS routing path.".to_string());
    }
    let controller = crate::netproxy::controller();
    if controller.port().is_none() {
        return Err(
            "The asset proxy is not listening. Turn it on first: the redirect points Roblox at \
             this Mac and needs the proxy running."
                .to_string(),
        );
    }
    // An app update replaces this binary but not the root copy in /Library, so an old helper
    // answers with a protocol this build refuses and every command to it fails. Replace it
    // with this build's helper (the same one administrator prompt) instead of refusing the
    // redirect: nothing else can fix a protocol mismatch.
    let upgraded = match helper::status() {
        helper::State::Running { .. } => None,
        helper::State::Outdated { version, protocol } => Some(
            helper::upgrade_if_outdated()
                .map_err(|error| {
                    format!(
                        "The installed helper is version {version} (protocol {protocol}), and this \
                         build could not replace it: {error} Nothing was changed."
                    )
                })?
                .unwrap_or_default(),
        ),
        other => {
            return Err(format!(
                "The helper is {}. Install it under Hosts redirect helper first; nothing was \
                 changed.",
                other.label()
            ))
        }
    };
    let current = file().read()?;
    if let hosts::Planted::Malformed { reason } = hosts::inspect(&current) {
        return Err(format!(
            "The hosts file has a damaged CREBLOX block ({reason}). Use Repair hosts file; \
             nothing was changed."
        ));
    }
    // Resolve before the block exists: afterwards these names answer 127.0.0.1.
    let upstream = Upstreams::resolve(&hosts::HOSTS, RELAY_PORT);
    let missing = upstream.missing(&hosts::HOSTS);
    if !missing.is_empty() {
        return Err(format!(
            "Could not look up {} before redirecting, so nothing was changed. Check the \
             connection or the VPN and try again.",
            missing.join(", ")
        ));
    }
    // 3. The backend has to be a direct TLS server, not the CONNECT listener: in this mode
    // Roblox opens https://<asset host>:443 and sends a ClientHello, never `CONNECT`. The
    // helper binds 443 as root and forwards raw bytes to this port.
    let backend = controller.start_direct().map_err(|error| {
        format!("{error} Nothing was written.")
    })?;
    helper::relay_start(backend).map_err(|error| {
        controller.stop_direct();
        format!("{error} Nothing was written.")
    })?;
    if !relay_ready() {
        let _ = helper::relay_stop();
        controller.stop_direct();
        return Err(format!(
            "The relay started but nothing answers on 127.0.0.1:{RELAY_PORT}, so redirecting would \
             break asset loading. Nothing was written."
        ));
    }
    let captured = upstream.len();
    // 4. The saved copy comes next, and any refusal below takes the relay back down.
    let backup = match ensure_backup(data_dir) {
        Ok(path) => path,
        Err(error) => {
            let _ = helper::relay_stop();
            controller.stop_direct();
            return Err(error);
        }
    };
    let planted = match plant(&controller, upstream, &backup, captured) {
        Ok(line) => line,
        Err(error) => {
            // Never leave Roblox pointed at a relay for a block that is not there.
            let _ = helper::relay_stop();
            controller.stop_direct();
            return Err(error);
        }
    };
    ARMED.store(true, Ordering::Relaxed);
    Ok(match upgraded {
        Some(note) if !note.is_empty() => format!("{note} {planted}"),
        _ => planted,
    })
}

/// Hands the listener the captured addresses and plants the block, then reads the file back.
fn plant(
    controller: &crate::netproxy::Controller,
    upstream: Upstreams,
    backup: &Path,
    captured: usize,
) -> Result<String, String> {
    // Hand the running listener the captured addresses before the name starts answering us.
    controller.set_upstream(upstream);
    let answer = helper::ask(control::Request::Hosts {
        action: control::Side::Add,
    })
    .map_err(|error| format!("{error}. Nothing was written."))?;
    if !answer.ok {
        return Err(answer.detail);
    }
    // What the file says now is the only success: read it ourselves.
    let after = file().read()?;
    if !hosts::points_at_us(&after) {
        return Err(
            "The helper reported the block, but the file does not read back as redirected. Use \
             Repair hosts file."
                .to_string(),
        );
    }
    Ok(format!(
        "Hosts redirect is active for {} hosts. Every other line is unchanged; the copy saved \
         before the first edit is at {}.",
        captured,
        backup.display()
    ))
}

/// Turns it off, and proves the block is gone. The relay always stops afterwards, so the
/// block cannot outlive the thing that answered it.
pub fn disable() -> Result<String, String> {
    let result = withdraw();
    let _ = helper::relay_stop();
    crate::netproxy::controller().stop_direct();
    result
}

fn withdraw() -> Result<String, String> {
    ARMED.store(false, Ordering::Relaxed);
    if !file().path().exists() {
        return Ok("The hosts file is not there, so there is nothing to remove.".to_string());
    }
    match file().state()? {
        hosts::Planted::Absent => return Ok("The hosts redirect was already removed.".to_string()),
        _ => {}
    }
    match helper::status() {
        helper::State::Running { .. } => {}
        other => {
            return Err(format!(
                "The helper is {}, so the block cannot be removed without an administrator \
                 prompt. Use Repair hosts file.",
                other.label()
            ))
        }
    }
    let answer = helper::ask(control::Request::Hosts {
        action: control::Side::Remove,
    })
    .map_err(|error| format!("{error}. The block may still be in place; use Repair hosts file."))?;
    if !answer.ok {
        return Err(answer.detail);
    }
    match file().state()? {
        hosts::Planted::Absent => Ok("The hosts redirect is removed and the file reads back without it.".to_string()),
        hosts::Planted::Malformed { reason } => Err(format!(
            "The block was removed but the file has a damaged marker left ({reason}). Use Repair \
             hosts file."
        )),
        _ => Err("The helper reported the block removed, but it is still in the file. Use Repair hosts file.".to_string()),
    }
}

/// Best-effort removal on the quit path: no prompt, no long wait, and nothing to report.
pub fn remove_quiet() {
    ARMED.store(false, Ordering::Relaxed);
    if !cfg!(target_os = "macos") {
        return;
    }
    if !matches!(file().state(), Ok(hosts::Planted::Present { .. })) {
        return;
    }
    if matches!(helper::status(), helper::State::Running { .. }) {
        let _ = helper::ask(control::Request::Hosts {
            action: control::Side::Remove,
        });
    }
    // Whatever did or did not happen to the file, the quit path leaves no listener behind.
    let _ = helper::relay_stop();
    crate::netproxy::controller().stop_direct();
}

/// Repair: the saved copy if there is one, otherwise the helper's own block removal.
///
/// Both paths read the file afterwards and compare; a repair that did not take is an error, not
/// a success message.
pub fn repair(data_dir: &Path) -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("The hosts redirect is a macOS routing path.".to_string());
    }
    let saved = backup_path(data_dir);
    if saved.exists() {
        helper::restore_hosts_copy(&saved)?;
        let want = std::fs::read(&saved).map_err(|e| format!("could not read the saved copy: {e}"))?;
        let got = std::fs::read(file().path())
            .map_err(|e| format!("could not read the hosts file back: {e}"))?;
        if got != want {
            return Err(
                "The restore ran but the file does not match the saved copy. Nothing else was \
                 changed."
                    .to_string(),
            );
        }
        ARMED.store(false, Ordering::Relaxed);
        return Ok(format!(
            "The hosts file matches the saved copy again ({} bytes, verified by reading it back).",
            got.len()
        ));
    }
    // No copy: if the block is simply there, the helper can take it out without one.
    match file().state()? {
        hosts::Planted::Absent => Ok("The hosts file has no CREBLOX block, so there is nothing to repair.".to_string()),
        hosts::Planted::Malformed { .. } => Err(
            "There is no saved copy, and the block is damaged, so it cannot be removed \
             automatically. Remove the CREBLOX lines from /etc/hosts by hand."
                .to_string(),
        ),
        hosts::Planted::Present { .. } => {
            match helper::status() {
                helper::State::Running { .. } => {}
                other => {
                    return Err(format!(
                        "There is no saved copy, and the helper is {}. Install it, then use \
                         Remove redirect.",
                        other.label()
                    ))
                }
            }
            let answer = helper::ask(control::Request::Hosts {
                action: control::Side::Remove,
            })
            .map_err(|error| format!("{error}. The block may still be in place."))?;
            if !answer.ok {
                return Err(answer.detail);
            }
            match file().state()? {
                hosts::Planted::Absent => {
                    ARMED.store(false, Ordering::Relaxed);
                    Ok("The block is removed and the file reads back without it.".to_string())
                }
                _ => Err("The block was reported removed but is still there.".to_string()),
            }
        }
    }
}

/// Startup: a block left by a run that died points at a port nothing answers.
///
/// If the helper is running it is removed right away; if not, the state says `stale` and Repair
/// is the way out, because removing it needs root.
pub fn sweep() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let current = file().read().ok()?;
    if matches!(hosts::inspect(&current), hosts::Planted::Absent) {
        return None;
    }
    let answers = relay_ready();
    if !hosts::stale(&current, answers) {
        // Either something answers there (a live redirect, not a leftover) or the marker is
        // damaged and there is no block to take out. Only the first case is worth arming.
        if matches!(hosts::inspect(&current), hosts::Planted::Present { .. }) {
            ARMED.store(true, Ordering::Relaxed);
        }
        return None;
    }
    match helper::status() {
        helper::State::Running { .. } => {
            let _ = helper::ask(control::Request::Hosts {
                action: control::Side::Remove,
            });
            let _ = helper::relay_stop();
            crate::netproxy::controller().stop_direct();
            match file().state() {
                Ok(hosts::Planted::Absent) => Some(
                    "A hosts redirect left by an earlier run was pointing at a port nothing \
                     answers; it was removed at startup."
                        .to_string(),
                ),
                _ => Some(
                    "A hosts redirect from an earlier run is still in /etc/hosts and points at a \
                     port nothing answers. Use Repair hosts file."
                        .to_string(),
                ),
            }
        }
        other => Some(format!(
            "A hosts redirect from an earlier run is still in /etc/hosts and the helper is {}. \
             Use Repair hosts file to restore the saved copy.",
            other.label()
        )),
    }
}

/// One background loop for the app's whole lifetime: the helper's heartbeat, the Roblox-exit
/// trigger and the relay-is-gone trigger. Started once at startup.
pub fn start_keeper() {
    static ONCE: AtomicU8 = AtomicU8::new(0);
    if ONCE.swap(1, Ordering::Relaxed) != 0 {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("creblox-hosts-keeper".to_string())
        .spawn(move || {
            let mut saw_roblox = false;
            let mut quiet_ticks = 0u32;
            loop {
                std::thread::sleep(Duration::from_secs(2));
                if !ARMED.load(Ordering::Relaxed) {
                    saw_roblox = false;
                    quiet_ticks = 0;
                    continue;
                }
                // The helper removes the block on its own when these stop arriving.
                let _ = helper::ask(control::Request::Ping);
                if !relay_ready() {
                    let _ = disable();
                    continue;
                }
                if crate::roblox_process::roblox_running_quick() {
                    saw_roblox = true;
                    quiet_ticks = 0;
                } else if saw_roblox {
                    quiet_ticks += 1;
                    // Roblox can take a moment to settle between its own processes.
                    if quiet_ticks >= 3 {
                        let _ = disable();
                        saw_roblox = false;
                        quiet_ticks = 0;
                    }
                }
            }
        });
}
