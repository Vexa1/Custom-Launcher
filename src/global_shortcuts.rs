//! Local global shortcuts.
//!
//! `Cmd/Ctrl+Shift+L` restores the launcher and `Cmd/Ctrl+Shift+O` toggles the server HUD. The
//! poller reads the OS key state and sends the same `Msg::TrayAction` events the tray menu
//! already uses, so there is one implementation of each action and no new OS hotkey registration
//! or accessibility prompt. Disabled by default; a user must opt in from Extras.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::shortcuts::{Shortcut, chord_action};
use crate::tray::TrayEvent;

static ENABLED: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn modifier_key() -> crate::keystrokes::Key {
    if cfg!(target_os = "macos") {
        crate::keystrokes::Key::Meta
    } else {
        crate::keystrokes::Key::Ctrl
    }
}

/// Start the poller once. The thread lives for the process; when disabled it only sleeps.
pub fn install(tx: Sender<crate::types::Msg>) {
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let mut last_l = false;
        let mut last_o = false;
        loop {
            std::thread::sleep(Duration::from_millis(40));
            if !enabled() {
                last_l = false;
                last_o = false;
                continue;
            }
            use crate::keystrokes::{Key, is_held};
            let action = chord_action(
                is_held(modifier_key()),
                is_held(Key::Shift),
                is_held(Key::L),
                is_held(Key::O),
            );
            let l = action == Some(Shortcut::ShowLauncher);
            let o = action == Some(Shortcut::ToggleServerHud);
            // Rising edge only: holding the chord must not replay the action every 40 ms.
            if l && !last_l {
                let _ = tx.send(crate::types::Msg::TrayAction(TrayEvent::ShowAndFocus));
            }
            if o && !last_o {
                let _ = tx.send(crate::types::Msg::TrayAction(
                    TrayEvent::ToggleServerOverlay,
                ));
            }
            last_l = l;
            last_o = o;
        }
    });
}
