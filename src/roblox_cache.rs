//! Roblox's own download cache, moved aside instead of deleted.
//!
//! The client keeps `rbx-storage*` in `~/Library/Roblox`. An entry left half-written when a
//! launch is closed is a plausible reason a proxied launch keeps asking for an asset and never
//! plays it, so this module renames the six known items into a timestamped folder under the
//! CREBLOX data folder and can put them back. Nothing here deletes a cache item: every move is
//! a rename, and a restore refuses to overwrite anything that has appeared since.
//!
//! `InExperience_cache` and `UniversalApp_cache` are deliberately **not** touched.

use std::fs;
use std::path::{Path, PathBuf};

/// The six items the Roblox client writes in `~/Library/Roblox`.
pub const NAMES: [&str; 6] = [
    "rbx-storage",
    "rbx-storage-sc",
    "rbx-storage.db",
    "rbx-storage.db-shm",
    "rbx-storage.db-wal",
    "rbx-storage.id",
];

/// `~/Library/Roblox`, where the client keeps its cache.
pub fn roblox_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join("Library").join("Roblox")
}

/// `<data>/roblox-cache-backup`, one folder per clear.
pub fn backup_root() -> PathBuf {
    crate::auth::data_dir().join("roblox-cache-backup")
}

/// A path with the home folder replaced by `~`, so no user name is shown or copied out.
fn pretty(path: &Path) -> String {
    let text = path.display().to_string();
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.is_empty() && text.starts_with(&home) {
        text.replacen(&home, "~", 1)
    } else {
        text
    }
}

/// `YYYY-MM-DD-HHMMSS` in UTC: sortable, folder-safe, no date crate.
fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let (month, year) = if mp < 10 {
        (mp + 3, year)
    } else {
        (mp - 9, year + 1)
    };
    format!(
        "{year:04}-{month:02}-{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// The newest backup folder under `backups`, by its sortable name.
pub fn newest_backup_in(backups: &Path) -> Option<PathBuf> {
    let mut newest: Option<(String, PathBuf)> = None;
    for entry in fs::read_dir(backups).ok()?.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if newest
            .as_ref()
            .map(|(best, _)| name > best.as_str())
            .unwrap_or(true)
        {
            newest = Some((name.to_string(), path));
        }
    }
    newest.map(|(_, path)| path)
}

/// Moves every cache item that exists from `~/Library/Roblox` into a fresh backup folder.
pub fn clear() -> Result<String, String> {
    clear_in(&roblox_dir(), &backup_root())
}

/// Puts the newest backup back, skipping anything Roblox has already recreated.
pub fn restore() -> Result<String, String> {
    restore_from(&roblox_dir(), &backup_root())
}

/// The body of [`clear`], with both folders named, so a test never needs `~/Library`.
pub fn clear_in(source: &Path, backups: &Path) -> Result<String, String> {
    if !source.is_dir() {
        return Err(format!("{} does not exist.", pretty(source)));
    }
    let present: Vec<&str> = NAMES
        .into_iter()
        .filter(|name| source.join(name).exists())
        .collect();
    if present.is_empty() {
        return Ok(format!(
            "Nothing to move: {} has none of the six Roblox cache items.",
            pretty(source)
        ));
    }
    let dest = backups.join(stamp());
    if let Err(error) = fs::create_dir_all(&dest) {
        return Err(format!("Could not create {}: {error}", pretty(&dest)));
    }
    let mut moved: Vec<&str> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for name in present {
        match fs::rename(source.join(name), dest.join(name)) {
            Ok(()) => moved.push(name),
            Err(error) => failed.push(format!("{name} ({error})")),
        }
    }
    if moved.is_empty() {
        let _ = fs::remove_dir(&dest);
        return Err(format!(
            "Roblox's cache could not be moved: {}",
            failed.join(", ")
        ));
    }
    let mut line = format!(
        "Moved {} item(s) to {}. Roblox downloads them again on the next launch.",
        moved.len(),
        pretty(&dest)
    );
    if !failed.is_empty() {
        line.push_str(&format!(" Not moved: {}.", failed.join(", ")));
    }
    Ok(line)
}

/// The body of [`restore`], with both folders named.
pub fn restore_from(destination: &Path, backups: &Path) -> Result<String, String> {
    let Some(backup) = newest_backup_in(backups) else {
        return Err(format!(
            "There is no cache backup in {} to restore.",
            pretty(backups)
        ));
    };
    if let Err(error) = fs::create_dir_all(destination) {
        return Err(format!(
            "Could not create {}: {error}",
            pretty(destination)
        ));
    }
    let mut moved: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for name in NAMES {
        let from = backup.join(name);
        if !from.exists() {
            continue;
        }
        let to = destination.join(name);
        if to.exists() {
            skipped.push(name.to_string());
            continue;
        }
        match fs::rename(&from, &to) {
            Ok(()) => moved.push(name.to_string()),
            Err(error) => skipped.push(format!("{name} ({error})")),
        }
    }
    if moved.is_empty() {
        return Err(format!(
            "Nothing was restored from {}: {}",
            pretty(&backup),
            if skipped.is_empty() {
                "the folder holds no cache items".to_string()
            } else {
                skipped.join(", ")
            }
        ));
    }
    if skipped.is_empty() {
        // The folder is empty and every item is back; removing it deletes no cache data.
        let _ = fs::remove_dir(&backup);
    }
    let mut line = format!("Restored {} item(s) from {}.", moved.len(), pretty(&backup));
    if !skipped.is_empty() {
        line.push_str(&format!(
            " Left in the backup because Roblox already has one: {}.",
            skipped.join(", ")
        ));
    }
    Ok(line)
}
