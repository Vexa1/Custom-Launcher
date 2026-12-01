//! Scheduling priority for the Roblox game process.
//!
//! The user's choice is one of three exact requests; this module never clamps, rounds or
//! substitutes a different value. If the OS refuses - macOS only lets an administrator lower
//! a process's nice value - the caller gets the reason and shows it, so the game is not
//! silently left on a priority the user did not pick.

/// One of the three priorities Settings offers for the Roblox game process.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ProcessPriority {
    #[default]
    Default,
    AboveNormal,
    High,
}

impl ProcessPriority {
    pub const ALL: [ProcessPriority; 3] = [Self::Default, Self::AboveNormal, Self::High];

    /// The exact nice value requested from `setpriority(2)`. Pinned by tests: changing one
    /// of these changes what the user chose, so it must be deliberate.
    pub fn nice(self) -> i32 {
        match self {
            Self::Default => 0,
            Self::AboveNormal => -5,
            Self::High => -10,
        }
    }

    /// Stable `settings.json` spelling.
    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::AboveNormal => "above_normal",
            Self::High => "high",
        }
    }

    /// Anything unrecognised - including a value written by a future build - is Default.
    pub fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("above_normal") => Self::AboveNormal,
            Some("high") => Self::High,
            _ => Self::Default,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::AboveNormal => "Above normal",
            Self::High => "High",
        }
    }

    /// What the choice asks for, in the unit the OS actually uses.
    pub fn detail(self) -> &'static str {
        match self {
            Self::Default => "Normal scheduling (nice 0).",
            Self::AboveNormal => "Slightly ahead of normal work (nice -5).",
            Self::High => "The highest of the three (nice -10).",
        }
    }

    /// Compact value for the watcher's shared atomic.
    pub fn index(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::AboveNormal => 1,
            Self::High => 2,
        }
    }

    pub fn from_index(index: u8) -> Self {
        match index {
            1 => Self::AboveNormal,
            2 => Self::High,
            _ => Self::Default,
        }
    }
}

/// Asks the OS to give `pid` exactly `priority`.
///
/// `Ok(())` means the request was accepted. An `Err` names the exact value that was refused,
/// so the caller can tell the user what did not happen instead of pretending a different
/// priority is the one they chose.
#[cfg(unix)]
pub fn apply(pid: u32, priority: ProcessPriority) -> Result<(), String> {
    if pid == 0 || pid > i32::MAX as u32 {
        return Err(format!("pid {pid} is not a process id"));
    }
    let nice = priority.nice();
    let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, nice) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!(
            "setpriority(nice {nice}) was refused: {}",
            std::io::Error::last_os_error()
        ))
    }
}

#[cfg(windows)]
pub fn apply(pid: u32, priority: ProcessPriority) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
        NORMAL_PRIORITY_CLASS, PROCESS_SET_INFORMATION,
    };

    let class = match priority {
        ProcessPriority::Default => NORMAL_PRIORITY_CLASS,
        ProcessPriority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        ProcessPriority::High => HIGH_PRIORITY_CLASS,
    };
    let handle = unsafe { OpenProcess(PROCESS_SET_INFORMATION, FALSE, pid) };
    if handle.is_null() {
        return Err(format!(
            "OpenProcess({pid}) failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let ok = unsafe { SetPriorityClass(handle, class) };
    let _ = unsafe { CloseHandle(handle) };
    if ok == 0 {
        Err(format!(
            "SetPriorityClass({}) failed: {}",
            priority.label(),
            std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}

#[cfg(not(any(unix, windows)))]
pub fn apply(_pid: u32, _priority: ProcessPriority) -> Result<(), String> {
    Err("process priority is not supported on this platform".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_choice_is_one_exact_nice_value() {
        assert_eq!(ProcessPriority::Default.nice(), 0);
        assert_eq!(ProcessPriority::AboveNormal.nice(), -5);
        assert_eq!(ProcessPriority::High.nice(), -10);
    }

    #[test]
    fn keys_round_trip_and_unknown_values_are_default() {
        for priority in ProcessPriority::ALL {
            assert_eq!(ProcessPriority::from_key(Some(priority.key())), priority);
            assert_eq!(
                ProcessPriority::from_index(priority.index()),
                priority,
                "watcher atomic round trip"
            );
        }
        assert_eq!(ProcessPriority::from_key(None), ProcessPriority::Default);
        assert_eq!(
            ProcessPriority::from_key(Some("HIGH")),
            ProcessPriority::Default
        );
        assert_eq!(ProcessPriority::from_index(9), ProcessPriority::Default);
    }

    #[test]
    fn labels_and_details_are_distinct() {
        let labels: Vec<_> = ProcessPriority::ALL.iter().map(|p| p.label()).collect();
        assert_eq!(labels, ["Default", "Above normal", "High"]);
        for priority in ProcessPriority::ALL {
            assert!(!priority.detail().is_empty());
        }
    }

    #[cfg(unix)]
    #[test]
    fn applies_the_exact_value_or_names_the_refusal() {
        use std::process::{Command, Stdio};

        let mut child = Command::new("sleep")
            .arg("5")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();

        // Default is a real request too; it must be accepted for a normal process.
        assert!(apply(pid, ProcessPriority::Default).is_ok());

        // Raising the priority needs privilege. Either it worked and the process really is
        // at -10, or it was refused with that exact value in the message - never a quiet
        // substitution with a different nice value.
        match apply(pid, ProcessPriority::High) {
            Ok(()) => {
                let got = unsafe { libc::getpriority(libc::PRIO_PROCESS, pid as libc::id_t) };
                assert_eq!(got, ProcessPriority::High.nice());
            }
            Err(err) => assert!(
                err.contains("nice -10"),
                "the refusal must name the exact request, got: {err}"
            ),
        }

        assert!(apply(0, ProcessPriority::High).is_err());

        let _ = child.kill();
        let _ = child.wait();
    }
}
