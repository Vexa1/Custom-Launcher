//! Local crash reports.
//!
//! A panic hook writes a small, redacted text report next to the launcher data. This is not
//! telemetry: nothing is uploaded, and the only network code anywhere near it is the updater.
//! The previous hook still runs, so Windows keeps the startup-log behaviour and macOS keeps
//! the standard panic output.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DIR_NAME: &str = "crash-reports";
const MAX_REPORTS: usize = 20;
const MAX_REPORT_BYTES: usize = 64 * 1024;

fn reports_dir() -> PathBuf {
    crate::auth::data_dir().join(DIR_NAME)
}

/// Remove the user's home directory and common credential shapes from a panic message.
pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(key) {
            if home.len() > 3 {
                out = out.replace(&home, "~");
            }
        }
    }
    let mut redacted = String::with_capacity(out.len());
    for line in out.lines() {
        let lower = line.to_ascii_lowercase();
        let sensitive = [
            "cookie:",
            "set-cookie:",
            "authorization:",
            "roblox-security-token",
            "password=",
            "token=",
        ]
        .iter()
        .any(|needle| lower.contains(needle));
        if sensitive {
            redacted.push_str("[redacted credential line]\n");
        } else {
            redacted.push_str(line);
            redacted.push('\n');
        }
    }
    redacted
}

fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

/// Write one report into `dir`. Exposed with an explicit directory so tests never touch the
/// real user data folder.
pub fn write_report_to(
    dir: &Path,
    version: &str,
    location: Option<&str>,
    message: &str,
) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("crash-{stamp}.txt"));
    let backtrace = std::backtrace::Backtrace::force_capture();
    let mut text = format!(
        "CREBLOX crash report\nversion: {version}\nos: {}\narch: {}\nlocation: {}\n\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        location.unwrap_or("unknown"),
    );
    text.push_str(&redact(message));
    text.push_str("\n--- backtrace ---\n");
    text.push_str(&redact(&backtrace.to_string()));
    if text.len() > MAX_REPORT_BYTES {
        text.truncate(MAX_REPORT_BYTES);
        text.push_str("\n[truncated]\n");
    }
    fs::write(&path, text)?;
    prune(dir);
    Ok(path)
}

fn prune(dir: &Path) -> Vec<PathBuf> {
    let mut reports: Vec<(SystemTime, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_string_lossy();
            if !name.starts_with("crash-") || !name.ends_with(".txt") {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    reports.sort_by(|a, b| b.0.cmp(&a.0));
    let mut removed = Vec::new();
    for (_, path) in reports.into_iter().skip(MAX_REPORTS) {
        if fs::remove_file(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

/// Every report, newest first.
pub fn list_reports() -> Vec<PathBuf> {
    let mut reports: Vec<(SystemTime, PathBuf)> = fs::read_dir(reports_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_string_lossy();
            if !name.starts_with("crash-") || !name.ends_with(".txt") {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .collect();
    reports.sort_by(|a, b| b.0.cmp(&a.0));
    reports.into_iter().map(|(_, path)| path).collect()
}

pub fn report_count() -> usize {
    list_reports().len()
}

pub fn open_reports_folder() -> Result<(), String> {
    let dir = reports_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut command = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(&dir);
        c
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("explorer");
        c.arg(&dir);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&dir);
        c
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open the reports folder: {e}"))
}

pub fn clear_reports() -> Result<usize, String> {
    let reports = list_reports();
    let mut removed = 0;
    for path in reports {
        if fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

/// Install the panic hook once, early in startup. The previous hook runs afterwards.
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let message = payload_text(info.payload());
        let _ = write_report_to(
            &reports_dir(),
            env!("CARGO_PKG_VERSION"),
            location.as_deref(),
            &message,
        );
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_credentials_and_home() {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp/example-home".to_string());
        let text = format!(
            "curl -H 'Cookie: abc' https://x\nAuthorization: Bearer t\npath={home}/x"
        );
        let out = redact(&text);
        assert!(!out.contains("Cookie: abc"));
        assert!(!out.contains("Bearer t"));
        assert!(!out.contains(&home));
        assert!(out.contains("[redacted credential line]"));
    }

    #[test]
    fn writes_and_bounds_reports() {
        let dir = std::env::temp_dir().join(format!("creblox-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for i in 0..(MAX_REPORTS + 3) {
            write_report_to(&dir, "test", Some("src/lib.rs:1"), &format!("panic {i}")).unwrap();
        }
        let reports = fs::read_dir(&dir).unwrap().count();
        assert!(reports <= MAX_REPORTS);
        let _ = fs::remove_dir_all(&dir);
    }
}
