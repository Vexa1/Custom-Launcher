//! Runtime state for the Settings -> Assets section.
//!
//! The bundle safety service itself lives in `roblox_bundle`; this is only what the card has to
//! remember between frames. The content browser in the next release adds its own fields here.

use crate::roblox_bundle::BundleSnapshot;

pub struct AssetsState {
    pub snapshot: Option<BundleSnapshot>,
    pub busy: bool,
    /// A check has been asked for; opening the section starts exactly one.
    pub loaded: bool,
    pub error: Option<String>,
    /// The user pressed Restore once and is looking at the confirmation row.
    pub confirm_restore: bool,
}

impl Default for AssetsState {
    fn default() -> Self {
        Self {
            snapshot: None,
            busy: false,
            loaded: false,
            error: None,
            confirm_restore: false,
        }
    }
}
