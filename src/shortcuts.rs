//! Pure chord mapping for the global shortcut poller.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    ShowLauncher,
    ToggleServerHud,
}

/// Which shortcut a key combination means. Both modifiers are required; holding both letter
/// keys at once is deliberately ambiguous and does nothing.
pub fn chord_action(modifier: bool, shift: bool, l: bool, o: bool) -> Option<Shortcut> {
    if !(modifier && shift) {
        return None;
    }
    match (l, o) {
        (true, false) => Some(Shortcut::ShowLauncher),
        (false, true) => Some(Shortcut::ToggleServerHud),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_chords_match_and_need_both_modifiers() {
        assert_eq!(
            chord_action(true, true, true, false),
            Some(Shortcut::ShowLauncher)
        );
        assert_eq!(
            chord_action(true, true, false, true),
            Some(Shortcut::ToggleServerHud)
        );
        assert_eq!(chord_action(true, false, true, false), None);
        assert_eq!(chord_action(false, true, true, false), None);
        assert_eq!(chord_action(true, true, true, true), None);
    }
}
