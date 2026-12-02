//! The bounded capture list and the optional capped disk cache.
//!
//! A capture entry keeps only what the Settings list draws: the host, the path without its
//! query, the type, the size and, for images, a decoded preview that is counted against a
//! fixed budget. Cookies, tickets, tokens and full request headers are never copied here, so
//! there is nothing sensitive to leak into a screenshot or `log.txt`.
//!
//! The disk cache is off by default, capped, and cleared by one button.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::netproxy::rules::AssetKind;

/// Newest entries kept in RAM.
pub const MAX_ENTRIES: usize = 300;
/// Decoded previews never grow past this, whatever the game asks for.
pub const MAX_PREVIEW_BYTES: usize = 48 * 1024 * 1024;
/// An image larger than this is listed but not decoded.
const MAX_PREVIEW_SOURCE: usize = 4 * 1024 * 1024;
/// A preview is not decoded beyond this many pixels (a 4096x4096 image is 64 MB of RGBA).
const MAX_PREVIEW_PIXELS: u64 = 8 * 1024 * 1024;
/// The disk cache cap; older files are dropped first.
pub const DISK_CAP_BYTES: u64 = 256 * 1024 * 1024;

/// A decoded image, ready for `egui` to upload once.
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Preview {
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }
}

/// One captured response.
#[derive(Clone)]
pub struct Entry {
    pub id: u64,
    pub host: String,
    /// Path only: a query can carry a signature, so it is never stored.
    pub path: String,
    pub kind: AssetKind,
    pub status: u16,
    pub bytes: u64,
    pub content_type: String,
    /// The asset id learned from the batch answer this CDN path belongs to, when one was learned.
    pub asset_id: Option<u64>,
    pub preview: Option<Arc<Preview>>,
    /// Made by CREBLOX's own self-test rather than by a game.
    pub self_test: bool,
    pub at: u64,
}

/// A row for the UI, cheap to clone out of the lock.
#[derive(Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct EntryView {
    pub id: u64,
    pub host: String,
    pub path: String,
    pub kind: AssetKind,
    pub status: u16,
    pub bytes: u64,
    pub content_type: String,
    /// The asset id learned from the batch answer, when one was learned.
    pub asset_id: Option<u64>,
    pub preview: Option<Arc<Preview>>,
    /// Made by CREBLOX's own self-test rather than by a game.
    pub self_test: bool,
    pub at: u64,
}

impl From<&Entry> for EntryView {
    fn from(e: &Entry) -> Self {
        Self {
            id: e.id,
            host: e.host.clone(),
            path: e.path.clone(),
            kind: e.kind,
            status: e.status,
            bytes: e.bytes,
            content_type: e.content_type.clone(),
            asset_id: e.asset_id,
            preview: e.preview.clone(),
            self_test: e.self_test,
            at: e.at,
        }
    }
}

#[derive(Default)]
pub struct Capture {
    entries: VecDeque<Entry>,
    preview_bytes: usize,
    next_id: u64,
    pub dropped: u64,
    pub enabled: bool,
}

impl Capture {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            next_id: 1,
            ..Self::default()
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn preview_bytes(&self) -> usize {
        self.preview_bytes
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.preview_bytes = 0;
    }

    /// Records one response. `body` is a bounded copy made by the proxy; `None` when the body
    /// was too large or streamed past the capture cap.
    pub fn record(
        &mut self,
        host: &str,
        target: &str,
        status: u16,
        content_type: &str,
        bytes: u64,
        body: Option<&[u8]>,
        asset_id: Option<u64>,
        self_test: bool,
    ) -> Option<u64> {
        if !self.enabled {
            return None;
        }
        let kind = crate::netproxy::rules::kind_of(target, content_type);
        let mut preview = body
            .and_then(decode_preview)
            .filter(|p| p.bytes() <= MAX_PREVIEW_BYTES);
        if let Some(p) = preview.as_ref() {
            self.make_room(p.bytes());
            if self.preview_bytes + p.bytes() > MAX_PREVIEW_BYTES {
                // No room even after dropping every old preview: list it without one.
                preview = None;
            }
        }
        if let Some(shared) = preview.as_ref() {
            self.preview_bytes += shared.bytes();
        }
        let entry = Entry {
            id: self.next_id,
            host: host.to_string(),
            path: clip_path(target),
            kind,
            status,
            bytes,
            content_type: content_type.to_string(),
            asset_id,
            preview,
            self_test,
            at: now_secs(),
        };
        self.next_id = self.next_id.saturating_add(1);
        self.entries.push_front(entry);
        while self.entries.len() > MAX_ENTRIES {
            if let Some(old) = self.entries.pop_back() {
                self.preview_bytes = self
                    .preview_bytes
                    .saturating_sub(old.preview.map(|p| p.bytes()).unwrap_or(0));
                self.dropped += 1;
            }
        }
        Some(self.entries.front().map(|e| e.id).unwrap_or(0))
    }

    /// Drops the oldest previews until `need` more bytes fit.
    fn make_room(&mut self, need: usize) {
        while self.preview_bytes + need > MAX_PREVIEW_BYTES {
            let Some(position) = self.entries.iter().rposition(|e| e.preview.is_some()) else {
                return;
            };
            if let Some(entry) = self.entries.get_mut(position) {
                let freed = entry.preview.take().map(|p| p.bytes()).unwrap_or(0);
                self.preview_bytes = self.preview_bytes.saturating_sub(freed);
            }
        }
    }

    /// Newest first, filtered by a case-insensitive text match and an optional type.
    pub fn page(&self, query: &str, kind: Option<AssetKind>) -> Vec<EntryView> {
        let query = query.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|e| kind.is_none_or(|k| e.kind == k))
            .filter(|e| {
                query.is_empty()
                    || e.host.to_ascii_lowercase().contains(&query)
                    || e.path.to_ascii_lowercase().contains(&query)
                    || e.kind.label().to_ascii_lowercase().contains(&query)
            })
            .map(EntryView::from)
            .take(MAX_ENTRIES)
            .collect()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The path without its query, clipped so one absurd URL cannot fill the window.
fn clip_path(target: &str) -> String {
    let without_scheme = target.split("://").nth(1).unwrap_or(target);
    let path = match without_scheme.find('/') {
        Some(i) => &without_scheme[i..],
        None => without_scheme,
    };
    let path = path.split('?').next().unwrap_or(path);
    let mut out: String = path.chars().take(120).collect();
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// Decodes a PNG into RGBA. Only PNG: it is the format Roblox textures arrive in and the only
/// decoder this build carries, so no extra dependency is pulled in for a preview.
fn decode_preview(bytes: &[u8]) -> Option<Arc<Preview>> {
    if bytes.len() > MAX_PREVIEW_SOURCE || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let (w, h) = (image.width(), image.height());
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PREVIEW_PIXELS {
        return None;
    }
    let rgba = image.to_rgba8();
    Some(Arc::new(Preview {
        width: w,
        height: h,
        rgba: rgba.into_raw(),
    }))
}

/// The optional disk cache.
pub struct DiskCache {
    dir: PathBuf,
    cap: u64,
}

impl DiskCache {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            cap: DISK_CAP_BYTES,
        }
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Writes one asset, then trims the cache back under its cap. Returns the file written.
    pub fn put(&self, asset_id: u64, content_type: &str, bytes: &[u8]) -> Option<PathBuf> {
        if asset_id == 0 || bytes.is_empty() || bytes.len() as u64 > self.cap {
            return None;
        }
        fs::create_dir_all(&self.dir).ok()?;
        let ext = match content_type {
            t if t.starts_with("image/png") => "png",
            t if t.starts_with("image/jpeg") => "jpg",
            t if t.starts_with("image/webp") => "webp",
            t if t.contains("json") => "json",
            _ => "bin",
        };
        let path = self.dir.join(format!("{asset_id}.{ext}"));
        if fs::write(&path, bytes).is_err() {
            return None;
        }
        self.enforce();
        Some(path)
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn total(&self) -> u64 {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return 0;
        };
        entries
            .flatten()
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .sum()
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn count(&self) -> usize {
        fs::read_dir(&self.dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| e.metadata().map(|m| m.is_file()).unwrap_or(false))
                    .count()
            })
            .unwrap_or(0)
    }

    /// Deletes the oldest files until the cache is under its cap.
    pub fn enforce(&self) {
        let mut files: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                Some((
                    meta.modified().unwrap_or(UNIX_EPOCH),
                    meta.len(),
                    entry.path(),
                ))
            })
            .collect();
        let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
        if total <= self.cap {
            return;
        }
        files.sort_by_key(|(time, _, _)| *time);
        for (_, len, path) in files {
            if total <= self.cap {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }

    /// Empties the cache. Returns how many files were deleted.
    pub fn clear(&self) -> usize {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return 0;
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                continue;
            }
            if fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}
