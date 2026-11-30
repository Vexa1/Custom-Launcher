//! Keystroke state for the click-through overlay.
//!
//! This polls the OS keyboard state (`CGEventSourceKeyState` on macOS, `GetAsyncKeyState` on
//! Windows). It does not hook or read Roblox, does not inject input, and does not need any
//! permission beyond ordinary key-state queries. The overlay is a separate process so a
//! launcher crash cannot leave a window on screen, and the process exits when its parent's
//! stdin pipe closes.

/// Keys the overlay can display. Keeping the list small avoids a wall of text while gaming.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    W,
    A,
    S,
    D,
    Space,
    Shift,
    Ctrl,
    Alt,
    Meta,
    LeftMouse,
    RightMouse,
    MiddleMouse,
    // Not displayed: these exist for chord shortcuts.
    L,
    O,
}

pub const ALL: [Key; 12] = [
    Key::W,
    Key::A,
    Key::S,
    Key::D,
    Key::Space,
    Key::Shift,
    Key::Ctrl,
    Key::Alt,
    Key::Meta,
    Key::LeftMouse,
    Key::RightMouse,
    Key::MiddleMouse,
];

impl Key {
    pub fn label(self) -> &'static str {
        match self {
            Key::W => "W",
            Key::A => "A",
            Key::S => "S",
            Key::D => "D",
            Key::Space => "SPACE",
            Key::Shift => "SHIFT",
            Key::Ctrl => "CTRL",
            Key::Alt => "ALT",
            Key::Meta => {
                if cfg!(target_os = "macos") {
                    "CMD"
                } else {
                    "WIN"
                }
            }
            Key::LeftMouse => "LMB",
            Key::RightMouse => "RMB",
            Key::MiddleMouse => "MMB",
            Key::L => "L",
            Key::O => "O",
        }
    }

    pub fn is_mouse(self) -> bool {
        matches!(
            self,
            Key::LeftMouse | Key::RightMouse | Key::MiddleMouse
        )
    }
}

/// Labels to show, in a stable order. Mouse buttons are omitted when the user turned them off.
pub fn visible_labels(down: &[Key], show_mouse: bool) -> Vec<&'static str> {
    down.iter()
        .filter(|key| show_mouse || !key.is_mouse())
        .map(|key| key.label())
        .collect()
}

/// Tracks the currently held keys and remembers the last non-empty set long enough for a
/// tap to be visible between two 30 Hz polls.
#[derive(Debug)]
pub struct Tracker {
    down: Vec<Key>,
    last_nonempty: Vec<Key>,
    changed_at: std::time::Instant,
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            down: Vec::new(),
            last_nonempty: Vec::new(),
            changed_at: std::time::Instant::now(),
        }
    }

    pub fn update(&mut self, down: Vec<Key>) {
        if down != self.down {
            self.down = down;
            self.changed_at = std::time::Instant::now();
        }
        if !self.down.is_empty() {
            self.last_nonempty = self.down.clone();
        }
    }

    pub fn labels(&self, show_mouse: bool) -> Vec<&'static str> {
        visible_labels(&self.down, show_mouse)
    }
}

/// Every currently held key this overlay cares about.
pub fn read_down() -> Vec<Key> {
    ALL.iter()
        .copied()
        .filter(|key| platform::is_down(*key))
        .collect()
}

/// Raw key state for a shortcut poller. Not part of the displayed key set.
pub fn is_held(key: Key) -> bool {
    platform::is_down(key)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Key;

    // kCGEventSourceStateCombinedSessionState
    const COMBINED: i32 = 0;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    }

    pub fn is_down(key: Key) -> bool {
        let (code, mouse) = match key {
            Key::A => (0, false),
            Key::S => (1, false),
            Key::D => (2, false),
            Key::W => (13, false),
            Key::Space => (49, false),
            Key::Shift => (56, false),
            Key::Ctrl => (59, false),
            Key::Alt => (58, false),
            Key::Meta => (55, false),
            Key::LeftMouse => (0, true),
            Key::RightMouse => (1, true),
            Key::MiddleMouse => (2, true),
            Key::L => (37, false),
            Key::O => (31, false),
        };
        unsafe {
            if mouse {
                CGEventSourceButtonState(COMBINED, code)
            } else {
                CGEventSourceKeyState(COMBINED, code as u16)
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::Key;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    pub fn is_down(key: Key) -> bool {
        const VK_LBUTTON: i32 = 0x01;
        const VK_RBUTTON: i32 = 0x02;
        const VK_MBUTTON: i32 = 0x04;
        const VK_SHIFT: i32 = 0x10;
        const VK_CONTROL: i32 = 0x11;
        const VK_MENU: i32 = 0x12;
        const VK_SPACE: i32 = 0x20;
        const VK_LWIN: i32 = 0x5B;
        let vk = match key {
            Key::A => 0x41,
            Key::S => 0x53,
            Key::D => 0x44,
            Key::W => 0x57,
            Key::Space => VK_SPACE,
            Key::Shift => VK_SHIFT,
            Key::Ctrl => VK_CONTROL,
            Key::Alt => VK_MENU,
            Key::Meta => VK_LWIN,
            Key::LeftMouse => VK_LBUTTON,
            Key::RightMouse => VK_RBUTTON,
            Key::MiddleMouse => VK_MBUTTON,
            Key::L => 0x4C,
            Key::O => 0x4F,
        };
        unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use super::Key;

    pub fn is_down(_key: Key) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_filter_mouse_and_keep_order() {
        let down = [Key::W, Key::LeftMouse, Key::Space];
        assert_eq!(visible_labels(&down, true), vec!["W", "LMB", "SPACE"]);
        assert_eq!(visible_labels(&down, false), vec!["W", "SPACE"]);
    }

    #[test]
    fn tracker_keeps_the_latest_set() {
        let mut tracker = Tracker::new();
        tracker.update(vec![Key::W]);
        tracker.update(vec![]);
        assert!(tracker.labels(false).is_empty());
        assert_eq!(tracker.last_nonempty, vec![Key::W]);
    }
}
