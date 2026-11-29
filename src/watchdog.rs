//! Shared cadence and process gate for the overlay and tray watchdogs.
//!
//! The expensive macOS probes (`NSWorkspace.frontmostApplication` and
//! `CGWindowListCopyWindowInfo`) walk every application and window, and each temporary they
//! return is autoreleased. They are pointless while no Roblox process exists, so this module
//! decides when a tick actually needs them and keeps that rule in one testable place.
//!
//! The caller runs the whole tick inside [`crate::autorelease::autoreleasepool`]; production
//! [`poll`] does that itself so a new caller cannot forget.

use std::time::Duration;

/// How often the cached Roblox PID and process list are refreshed.
pub const PROCESS_INTERVAL: Duration = Duration::from_millis(1_500);
/// How often AppKit/CoreGraphics may be asked about the front app and game window.
pub const WINDOW_INTERVAL: Duration = Duration::from_millis(500);

/// The expensive probes a watchdog can perform.
pub trait Platform {
    type Front;
    type Window: Copy + PartialEq;

    /// Current Roblox player PIDs. Implementations may serve a short-lived cache.
    fn scan_processes(&mut self) -> Vec<u32>;
    /// A cheap `kill(pid, 0)`/equivalent check for the last known PID.
    fn pid_alive(&mut self, pid: u32) -> bool;
    /// The frontmost application, via AppKit on macOS.
    fn frontmost(&mut self) -> Option<Self::Front>;
    /// The Roblox game window, via CoreGraphics on macOS.
    fn roblox_window(&mut self) -> Option<Self::Window>;
}

/// What one watchdog tick did, and the fresh values when it queried the window server.
pub struct Poll<F, W> {
    pub scanned: bool,
    pub queried: bool,
    pub active: bool,
    pub front: Option<F>,
    pub window: Option<W>,
}

/// Watchdog cadence and the last known Roblox process identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollState {
    pub roblox_running: bool,
    pub roblox_pid: Option<u32>,
    next_process_scan: Duration,
    next_window_query: Duration,
}

impl Default for PollState {
    fn default() -> Self {
        Self::new()
    }
}

impl PollState {
    pub const fn new() -> Self {
        Self {
            roblox_running: false,
            roblox_pid: None,
            next_process_scan: Duration::ZERO,
            next_window_query: Duration::ZERO,
        }
    }

    pub fn process_scan_due(&self, now: Duration, force: bool) -> bool {
        force || now >= self.next_process_scan
    }

    pub fn window_query_due(&self, now: Duration, cached_pid_alive: bool) -> bool {
        (self.roblox_running || cached_pid_alive) && now >= self.next_window_query
    }

    pub fn record_processes(&mut self, now: Duration, pids: &[u32]) {
        self.roblox_running = !pids.is_empty();
        self.roblox_pid = pids.first().copied();
        self.next_process_scan = now.saturating_add(PROCESS_INTERVAL);
        if !self.roblox_running {
            self.next_window_query = now;
        }
    }

    pub fn record_window_query(&mut self, now: Duration) {
        self.next_window_query = now.saturating_add(WINDOW_INTERVAL);
    }

    pub fn note_window(&mut self, seen: bool) {
        if seen {
            self.roblox_running = true;
        }
    }
}

/// Runs one watchdog tick, creating an autorelease pool around every probe it performs.
///
/// Process scanning is cheap enough to gate the expensive AppKit/CoreGraphics half: when the
/// cached PID is dead and the scan finds nothing, the two window probes are not called at all.
pub fn poll<P: Platform>(
    state: &mut PollState,
    now: Duration,
    platform: &mut P,
    force_scan: bool,
) -> Poll<P::Front, P::Window> {
    crate::autorelease::autoreleasepool(|| {
        let cached_pid = state.roblox_pid;
        let cached_alive = cached_pid.is_some_and(|pid| platform.pid_alive(pid));
        let scanned = state.process_scan_due(now, force_scan);
        if scanned {
            let processes = platform.scan_processes();
            state.record_processes(now, &processes);
            // libproc can race with a just-launched client. Keep the last PID if it is still
            // alive instead of dropping the only cheap signal we have.
            if processes.is_empty() {
                if let Some(pid) = cached_pid.filter(|pid| platform.pid_alive(*pid)) {
                    state.roblox_pid = Some(pid);
                    state.roblox_running = true;
                }
            }
        }

        let cached_alive =
            state.roblox_pid.is_some_and(|pid| platform.pid_alive(pid)) || cached_alive;
        let queried = state.window_query_due(now, cached_alive);
        let (front, window) = if queried {
            let front = platform.frontmost();
            let window = platform.roblox_window();
            state.record_window_query(now);
            state.note_window(window.is_some());
            (front, window)
        } else {
            (None, None)
        };

        Poll {
            scanned,
            queried,
            active: state.roblox_running || cached_alive,
            front,
            window,
        }
    })
}
