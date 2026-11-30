//! Where thumbnail textures live between the upload pump and the widgets.
//!
//! The app and the widgets share one [`ThumbCache`] behind an `RwLock`. The upload pump takes
//! the write lock only to insert or remove a single texture; a card takes the read lock for
//! its lookup. Nothing rebuilds or clones the whole map on an upload frame.
//!
//! Keys are image URLs, not universe ids: one game has both a wide cover and an icon, and the
//! gallery, pass, headshot and inventory lanes have no universe id at all. A `u64` key would
//! collide those lanes and repaint a card with the wrong picture. Query parameters are not
//! part of the key either - the app normalizes URLs before they reach this map, which is what
//! stops a rotated CDN token from looking like a new image.
//!
//! The module is deliberately free of downloads, threads and I/O. It is the published view of
//! a cache, not a loader, so everything here runs on the UI thread inside a frame.

use crate::thumb_alias::Aliases;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

/// The textures and replacement aliases the cards may paint.
#[derive(Default)]
pub struct ThumbCache {
    /// Uploaded textures by image URL.
    pub textures: HashMap<String, egui::TextureHandle>,
    /// New image URL -> the URL it replaced, resolved when the new texture is not ready.
    pub aliases: Aliases,
}

/// The live cache shared by the upload pump and every widget.
pub type SharedThumbCache = Arc<RwLock<ThumbCache>>;

/// The published set of URLs the launcher downloads itself.
pub type ThumbOwned = Arc<HashSet<String>>;

/// What a widget should paint for one thumbnail URL.
#[derive(Clone)]
pub enum ThumbState {
    /// Ours, on its way: no texture yet, but a worker owns the URL.
    Pending,
    /// Uploaded and resident: paint this handle.
    Loaded(egui::TextureHandle),
    /// Nothing owns it and nothing is uploaded. The caller decides whether its own loader
    /// may fetch it.
    Failed,
}

/// Decodes one downloaded picture on the calling (worker) thread.
///
/// `egui::Context::load_texture` only accepts pixels, never encoded bytes: a `Vec<u8>`
/// interpreted as RGBA is a corrupt texture. Every download lane therefore goes through
/// this one decoder and hands the UI a ready [`egui::ColorImage`].
pub fn decode(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let rgba = decode_rgba(bytes)?;
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err("decoded an empty picture".to_string());
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        rgba.as_raw(),
    ))
}

/// The decoded RGBA buffer, before it becomes an egui image. Kept separate so a lane that
/// must crop or scale first (a card cover) can still decode here and not re-read the bytes.
pub fn decode_rgba(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    Ok(decode_dynamic(bytes)?.to_rgba8())
}

/// The full-size decode, for a lane that crops or downscales before upload.
pub fn decode_dynamic(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    image::load_from_memory(bytes).map_err(|e| e.to_string())
}

fn texture_id() -> egui::Id {
    egui::Id::NULL.with("creblox-thumb-textures")
}

fn owned_id() -> egui::Id {
    egui::Id::NULL.with("creblox-thumb-owned")
}

/// Creates the one cache the app will share with the widgets.
pub fn new_cache() -> SharedThumbCache {
    Arc::new(RwLock::new(ThumbCache::default()))
}

/// Makes `cache` the live cache the widgets read. The app keeps its own clone and mutates it
/// under the write lock; there is no per-frame publication step.
pub fn publish_cache(ctx: &egui::Context, cache: SharedThumbCache) {
    ctx.data_mut(|d| d.insert_temp(texture_id(), cache));
}

pub fn publish_owned(ctx: &egui::Context, owned: ThumbOwned) {
    ctx.data_mut(|d| d.insert_temp(owned_id(), owned));
}

fn cache(ctx: &egui::Context) -> Option<SharedThumbCache> {
    ctx.data(|d| d.get_temp::<SharedThumbCache>(texture_id()))
}

/// The texture to paint for `url`: its own if uploaded, otherwise the newest one along its
/// replacement chain. This is the same direct-first-then-alias order the old published map
/// encoded, now resolved under a read lock instead of copied into a new map.
pub fn texture(ctx: &egui::Context, url: &str) -> Option<egui::TextureHandle> {
    let cache = cache(ctx)?;
    let cache = cache.read().unwrap_or_else(|e| e.into_inner());
    cache.textures.get(url).cloned().or_else(|| {
        crate::thumb_alias::find(&cache.textures, &cache.aliases, url).cloned()
    })
}

/// Whether one of our workers owns this URL: uploaded, downloading or queued.
///
/// A page that paints a picture directly (a profile header) uses this to keep egui's loader
/// from downloading the same URL a second time while ours is on the way.
pub fn is_owned(ctx: &egui::Context, url: &str) -> bool {
    ctx.data(|d| {
        d.get_temp::<ThumbOwned>(owned_id())
            .is_some_and(|set| set.contains(url))
    })
}

/// Resolves one URL to what a widget should paint. `Loaded` wins over `Pending`, so a handle
/// that has just been inserted is painted on the same frame.
pub fn state(ctx: &egui::Context, url: &str) -> ThumbState {
    if let Some(texture) = texture(ctx, url) {
        ThumbState::Loaded(texture)
    } else if is_owned(ctx, url) {
        ThumbState::Pending
    } else {
        ThumbState::Failed
    }
}
