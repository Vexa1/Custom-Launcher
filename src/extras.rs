//! Runtime state for the Settings -> Extras tab.
//!
//! Kept out of `app.rs` so the growing set of small tools has one home and the main struct does
//! not gain a field for every text box.

use std::process::{Child, Command, Stdio};

pub struct ExtrasState {
    pub profile_name: String,
    pub flag_query: String,
    pub theme_name: String,
    pub shortcut_target: crate::launcher_shortcuts::ShortcutTarget,
    pub shortcut_format: crate::launcher_shortcuts::ShortcutFormat,
    pub shortcut_name: String,
    pub shortcut_place: String,
    pub shortcut_icon: String,
    pub shortcut_folder: String,
    pub strap_plan: Option<crate::strap_import::StrapPlan>,
    pub strap_error: Option<String>,
    pub strap_busy: bool,
    pub status: String,
    pub news: Vec<crate::news::NewsItem>,
    pub news_rx: Option<std::sync::mpsc::Receiver<Result<Vec<crate::news::NewsItem>, String>>>,
    pub news_loaded: bool,
    pub news_error: String,
    keystrokes_child: Option<Child>,
}

impl Default for ExtrasState {
    fn default() -> Self {
        Self {
            profile_name: String::new(),
            flag_query: String::new(),
            theme_name: String::new(),
            shortcut_target: crate::launcher_shortcuts::ShortcutTarget::default(),
            shortcut_format: crate::launcher_shortcuts::ShortcutFormat::default(),
            shortcut_name: String::new(),
            shortcut_place: String::new(),
            shortcut_icon: String::new(),
            shortcut_folder: crate::launcher_shortcuts::default_folder()
                .to_string_lossy()
                .to_string(),
            strap_plan: None,
            strap_error: None,
            strap_busy: false,
            status: String::new(),
            news: Vec::new(),
            news_rx: None,
            news_loaded: false,
            news_error: String::new(),
            keystrokes_child: None,
        }
    }
}

impl ExtrasState {
    pub fn keystrokes_running(&mut self) -> bool {
        if let Some(child) = self.keystrokes_child.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return true;
            }
        }
        self.keystrokes_child = None;
        false
    }

    /// Start the helper once. The child inherits the read end of a pipe; we keep the write end
    /// in `Child::stdin`, so parent exit closes it and the helper exits.
    pub fn start_keystrokes(&mut self) -> Result<(), String> {
        if self.keystrokes_running() {
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let child = Command::new(exe)
            .arg(crate::keystrokes_window::WINDOW_FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not start the keystroke overlay: {e}"))?;
        self.keystrokes_child = Some(child);
        Ok(())
    }

    pub fn stop_keystrokes(&mut self) {
        if let Some(mut child) = self.keystrokes_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ExtrasState {
    fn drop(&mut self) {
        self.stop_keystrokes();
    }
}
