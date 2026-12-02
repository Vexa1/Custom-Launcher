//! Runtime state for the Settings -> Assets section.
//!
//! The bundle safety service itself lives in `roblox_bundle`; this is only what the card has to
//! remember between frames. The content browser in the next release adds its own fields here.

use crate::netproxy::Status;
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
    pub proxy_error: Option<String>,
    /// The trust warning was opened and the administrator prompt is one click away.
    pub proxy_confirm_cert: bool,
    pub proxy_loaded: bool,
    pub proxy_loaded_at: Option<std::time::Instant>,
    /// A test, repair or certificate result, shown under the buttons.
    pub proxy_result: Option<String>,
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
            proxy_error: None,
            proxy_confirm_cert: false,
            proxy_loaded: false,
            proxy_loaded_at: None,
            proxy_result: None,
        }
    }
}
