//! Windows startup diagnostics.
//!
//! A GUI-subsystem process has no console, so a close or panic can leave no evidence. This
//! module writes a small, rotated log under `%LOCALAPPDATA%\creblox\startup.log` on Windows:
//! one line per milestone, every explicit close/exit request, and the panic hook. It is used
//! only by the Windows build; the wrappers are no-ops elsewhere so the call sites stay the
//! same on every platform.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// One launch's diagnostics. Tests construct this directly with a temporary path.
pub struct Log {
    path: PathBuf,
    started: Instant,
    seen: Mutex<std::collections::HashSet<&'static str>>,
    exit_logged: Mutex<bool>,
    exit_reason: Mutex<Option<String>>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Log {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            started: Instant::now(),
            seen: Mutex::new(std::collections::HashSet::new()),
            exit_logged: Mutex::new(false),
            exit_reason: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Writes a milestone once. Harmless when called from a path that runs every frame.
    pub fn milestone(&self, name: &'static str) {
        let first = self
            .seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name);
        if first {
            self.record(&format!("milestone: {name}"));
        }
    }

    pub fn close_requested(&self, reason: &str) {
        self.record(&format!(
            "close_requested reason={}",
            sanitize(reason)
        ));
    }

    /// Records the close reason before the caller sends it. Kept separate from the egui call
    /// so a test can assert that the log is already on disk when the send happens.
    #[cfg(test)]
    pub fn close_with_reason_with<F: FnOnce()>(&self, reason: &str, send: F) {
        self.close_requested(reason);
        send();
    }

    pub fn set_exit_reason(&self, reason: &str) {
        *self.exit_reason.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(sanitize(reason));
    }

    pub fn exit_milestone(&self, code: i32) {
        let mut logged = self.exit_logged.lock().unwrap_or_else(|e| e.into_inner());
        if *logged {
            return;
        }
        *logged = true;
        let reason = self
            .exit_reason
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| "main_return".to_string());
        self.record(&format!("milestone: exit code={code} reason={reason}"));
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn process_exit(&self, code: i32, reason: &str) {
        self.record(&format!(
            "process_exit code={code} reason={}",
            sanitize(reason)
        ));
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn panic(&self, message: &str, location: &str, backtrace: &str) {
        self.record(&format!(
            "panic: {message} at {location}\n{backtrace}"
        ));
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn record(&self, line: &str) {
        let Some(parent) = self.path.parent() else {
            return;
        };
        if fs::create_dir_all(parent).is_err() {
            return;
        }
        if fs::metadata(&self.path)
            .map(|m| m.len() >= MAX_LOG_BYTES)
            .unwrap_or(false)
        {
            let backup = self.path.with_extension("log.1");
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&self.path, &backup);
        }
        let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        else {
            return;
        };
        let line = sanitize(line);
        let _ = writeln!(file, "[{} ms] {line}", self.started.elapsed().as_millis());
    }
}

/// The live log, installed once by the Windows entry point.
#[cfg_attr(not(windows), allow(dead_code))]
static GLOBAL: OnceLock<Log> = OnceLock::new();

#[cfg_attr(not(windows), allow(dead_code))]
fn global() -> Option<&'static Log> {
    GLOBAL.get()
}

#[cfg(windows)]
fn log_path() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("creblox").join("startup.log"),
        _ => std::env::temp_dir().join("creblox").join("startup.log"),
    }
}

/// Installs the panic hook before any application init. Windows only.
#[cfg(windows)]
pub fn install() {
    let log = GLOBAL.get_or_init(|| Log::new(log_path()));
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| {
                info.payload()
                    .downcast_ref::<String>()
                    .map(|s| s.clone())
            })
            .unwrap_or_else(|| "non-string panic payload".to_string());
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown location".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        log.panic(&message, &location, &backtrace);
    }));
}

pub fn milestone(name: &'static str) {
    #[cfg(windows)]
    if let Some(log) = global() {
        log.milestone(name);
    }
    #[cfg(not(windows))]
    let _ = name;
}

pub fn set_exit_reason(reason: &str) {
    #[cfg(windows)]
    if let Some(log) = global() {
        log.set_exit_reason(reason);
    }
    #[cfg(not(windows))]
    let _ = reason;
}

pub fn exit_milestone(code: i32) {
    #[cfg(windows)]
    if let Some(log) = global() {
        log.exit_milestone(code);
    }
    #[cfg(not(windows))]
    let _ = code;
}

fn log_close(reason: &str) {
    #[cfg(windows)]
    if let Some(log) = global() {
        log.close_requested(reason);
    }
    #[cfg(not(windows))]
    let _ = reason;
}

/// The one close path: record which code asked before sending the viewport command.
pub fn close_with_reason(ctx: &eframe::egui::Context, reason: &str) {
    log_close(reason);
    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
}

/// The one process-exit path: record the caller tag before leaving.
pub fn exit_with_reason(code: i32, reason: &str) -> ! {
    #[cfg(windows)]
    if let Some(log) = global() {
        log.process_exit(code, reason);
    }
    #[cfg(not(windows))]
    let _ = (code, reason);
    std::process::exit(code)
}

/// Removes profile roots from any logged text. Panic payloads and backtraces are the only
/// data that can contain them; no settings, tokens or cookie values are logged.
#[cfg_attr(not(windows), allow(dead_code))]
fn sanitize(text: &str) -> String {
    let mut out = text.to_string();
    for key in ["USERPROFILE", "LOCALAPPDATA", "HOME"] {
        if let Some(root) = std::env::var_os(key) {
            let root = root.to_string_lossy();
            if !root.is_empty() {
                out = out.replace(root.as_ref(), "<home>");
            }
        }
    }
    out = out.replace("C:\\Users\\", "<home>\\");
    out = out.replace("/Users/", "<home>/");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_log(tag: &str) -> Log {
        let dir = std::env::temp_dir().join(format!(
            "creblox-startup-log-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        Log::new(dir.join("startup.log"))
    }

    #[test]
    fn every_milestone_is_written_once_per_launch() {
        let log = temp_log("milestones");
        for name in ["start", "config_loaded", "window_created", "first_frame"] {
            log.milestone(name);
            log.milestone(name);
        }
        let text = fs::read_to_string(log.path()).unwrap();
        for name in ["start", "config_loaded", "window_created", "first_frame"] {
            assert_eq!(
                text.matches(&format!("milestone: {name}")).count(),
                1,
                "milestone {name} was not written exactly once:\n{text}"
            );
        }
    }

    #[test]
    fn close_is_logged_before_send() {
        let log = temp_log("close");
        let mut sent = false;
        log.close_with_reason_with("test_close", || {
            sent = true;
            let text = fs::read_to_string(log.path()).unwrap();
            assert!(text.contains("close_requested reason=test_close"));
        });
        assert!(sent);
    }

    #[test]
    fn exit_milestone_is_written_once_and_redacts_profile_paths() {
        let log = temp_log("exit");
        log.set_exit_reason("test_exit C:\\Users\\alice\\creblox.exe");
        log.exit_milestone(0);
        log.exit_milestone(1);
        let text = fs::read_to_string(log.path()).unwrap();
        assert_eq!(text.matches("milestone: exit code=").count(), 1);
        assert!(!text.contains("C:\\Users\\alice"));
        assert!(!text.contains("C:\\Users\\"));
    }
}
