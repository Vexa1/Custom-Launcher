//! Runtime state for the Settings -> Assets section.
//!
//! The bundle safety service itself lives in `roblox_bundle`; this is only what the card has to
//! remember between frames. The content browser in the next release adds its own fields here.

use std::collections::HashMap;

use crate::netproxy::capture::EntryView;
use crate::netproxy::rules::AssetKind;
use crate::netproxy::{Action, Status};
use crate::roblox_bundle::BundleSnapshot;

pub struct AssetsState {
    pub snapshot: Option<BundleSnapshot>,
    pub busy: bool,
    /// A check has been asked for; opening the section starts exactly one.
    pub loaded: bool,
    pub error: Option<String>,
    /// The user pressed Restore once and is looking at the confirmation row.
    pub confirm_restore: bool,

    // ---- Asset proxy card -------------------------------------------------------------
    pub proxy: Option<Status>,
    pub proxy_busy: bool,
    /// A click that arrived while a status check was running. It runs when that check finishes
    /// instead of being dropped without a trace.
    pub pending_proxy_action: Option<(Action, &'static str)>,
    pub proxy_error: Option<String>,
    /// The trust warning was opened and the administrator prompt is one click away.
    pub proxy_confirm_cert: bool,
    /// The CA-in-Roblox warning was opened and the bundle edit is one click away.
    pub proxy_confirm_ca_bundle: bool,
    /// The warning panel before an administrator prompt for the privileged helper.
    pub proxy_confirm_helper: bool,
    /// The warning panel before the first `/etc/hosts` edit.
    pub proxy_confirm_redirect: bool,
    pub proxy_loaded: bool,
    pub proxy_loaded_at: Option<std::time::Instant>,
    /// When the certificate and system-proxy checks last ran. Those shell out, so a card that
    /// refreshes every 1.5 s must not run them that often on a 2012 Mac.
    pub proxy_checks_at: Option<std::time::Instant>,
    /// A test, repair or certificate result, shown under the buttons.
    pub proxy_result: Option<String>,

    // ---- Capture list -----------------------------------------------------------------
    pub capture_query: String,
    pub capture_kind: Option<AssetKind>,
    /// Uploaded thumbnails, keyed by asset id and preview size. Bounded; cleared on Clear.
    proxy_previews: HashMap<(u64, usize), eframe::egui::TextureHandle>,

    // ---- Replace / strip rules ---------------------------------------------------------
    pub rule_input_id: String,
    pub rule_replace: bool,
    pub rule_category: AssetKind,
    pub rule_path: String,
    pub rule_error: Option<String>,
}

impl AssetsState {
    /// Uploads a decoded preview once and keeps the texture while the list shows it.
    pub fn preview_texture(
        &mut self,
        ctx: &eframe::egui::Context,
        row: &EntryView,
    ) -> Option<eframe::egui::TextureHandle> {
        let preview = row.preview.as_ref()?;
        let key = (row.id, preview.bytes());
        if let Some(texture) = self.proxy_previews.get(&key) {
            return Some(texture.clone());
        }
        // A long session keeps replacing ids; drop the old set instead of growing the GPU
        // memory without a bound.
        if self.proxy_previews.len() >= 64 {
            self.proxy_previews.clear();
        }
        let image = eframe::egui::ColorImage::from_rgba_unmultiplied(
            [preview.width as usize, preview.height as usize],
            &preview.rgba,
        );
        let texture = ctx.load_texture(
            format!("proxy-preview-{}", row.id),
            image,
            eframe::egui::TextureOptions::LINEAR,
        );
        self.proxy_previews.insert(key, texture.clone());
        Some(texture)
    }

    pub fn clear_previews(&mut self) {
        self.proxy_previews.clear();
    }
}

impl Default for AssetsState {
    fn default() -> Self {
        Self {
            snapshot: None,
            busy: false,
            loaded: false,
            error: None,
            confirm_restore: false,
            proxy: None,
            proxy_busy: false,
            pending_proxy_action: None,
            proxy_error: None,
            proxy_confirm_cert: false,
            proxy_confirm_ca_bundle: false,
            proxy_confirm_helper: false,
            proxy_confirm_redirect: false,
            proxy_loaded: false,
            proxy_loaded_at: None,
            proxy_checks_at: None,
            proxy_result: None,
            capture_query: String::new(),
            capture_kind: None,
            proxy_previews: HashMap::new(),
            rule_input_id: String::new(),
            rule_replace: true,
            rule_category: AssetKind::Texture,
            rule_path: String::new(),
            rule_error: None,
        }
    }
}
