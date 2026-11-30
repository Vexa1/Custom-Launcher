//! Where thumbnail textures live between the upload pump and the widgets.
//!
//! The app uploads decoded pixels a few per frame and publishes the whole map here once it
//! has changed. A card looks its image URL up and paints that `TextureHandle`; the handle
//! itself stays owned by the app's cache for as long as the picture is resident, so a frame
//! can never create and drop a GPU texture.
//!
//! Keys are image URLs, not universe ids: one game has both a wide cover and an icon, and the
//! gallery, pass, headshot and inventory lanes have no universe id at all. A `u64` key would
//! collide those lanes and repaint a card with the wrong picture. Query parameters are not
//! part of the key either - the app normalizes URLs before they reach this map, which is what
//! stops a rotated CDN token from looking like a new image.
//!
//! The module is deliberately free of downloads, threads and I/O. It is the published view of
//! a cache, not a loader, so everything here runs on the UI thread inside a frame.

use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The published texture map.
pub type ThumbTextures = Arc<HashMap<String, egui::TextureHandle>>;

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

pub fn publish_textures(ctx: &egui::Context, textures: ThumbTextures) {
    ctx.data_mut(|d| d.insert_temp(texture_id(), textures));
}

pub fn publish_owned(ctx: &egui::Context, owned: ThumbOwned) {
    ctx.data_mut(|d| d.insert_temp(owned_id(), owned));
}

pub fn texture(ctx: &egui::Context, url: &str) -> Option<egui::TextureHandle> {
    ctx.data(|d| {
        d.get_temp::<ThumbTextures>(texture_id())
            .and_then(|map| map.get(url).cloned())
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
/// that has just been published is painted on the same frame.
pub fn state(ctx: &egui::Context, url: &str) -> ThumbState {
    if let Some(texture) = texture(ctx, url) {
        ThumbState::Loaded(texture)
    } else if is_owned(ctx, url) {
        ThumbState::Pending
    } else {
        ThumbState::Failed
    }
}
