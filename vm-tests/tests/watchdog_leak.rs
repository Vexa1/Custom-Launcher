//! Regression coverage for the macOS watchdog leak.
//!
//! The real AppKit/CoreGraphics calls cannot run in the Linux VM, so this test exercises the
//! exact shipping cadence and process gate with a probe that models autoreleased objects, and
//! separately checks the source contract: every watchdog path is pool-scoped and every
//! `CGWindowListCopyWindowInfo` result has one RAII `CFRelease`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use creblox_vm_tests::watchdog::{poll, Platform, PollState};

const OVERLAY: &str = include_str!("../../src/overlay_window.rs");
const TRAY: &str = include_str!("../../src/tray_macos.rs");
const WATCHDOG: &str = include_str!("../../src/watchdog.rs");
const AUTORELEASE: &str = include_str!("../../src/autorelease.rs");

struct Object {
    live: Rc<Cell<usize>>,
}

impl Object {
    fn new(live: &Rc<Cell<usize>>) -> Self {
        live.set(live.get() + 1);
        Self {
            live: Rc::clone(live),
        }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        self.live.set(self.live.get().saturating_sub(1));
    }
}

/// Stands in for the NSRunningApplication/NSArray/NSDictionary temporaries AppKit would
/// autorelease during one query.
struct MockProbe {
    processes: Rc<RefCell<Vec<u32>>>,
    live: Rc<Cell<usize>>,
    queries: Rc<Cell<usize>>,
    pool: Vec<Object>,
}

impl MockProbe {
    fn new(processes: Rc<RefCell<Vec<u32>>>) -> Self {
        Self {
            processes,
            live: Rc::new(Cell::new(0)),
            queries: Rc::new(Cell::new(0)),
            pool: Vec::new(),
        }
    }

    fn query(&mut self) -> u64 {
        self.queries.set(self.queries.get() + 1);
        // Two temporaries per window-server query, like the NSArray + NSDictionary pair.
        self.pool.push(Object::new(&self.live));
        self.pool.push(Object::new(&self.live));
        1
    }

    /// The explicit `@autoreleasepool` drain that the shipping wrapper performs before the
    /// watchdog sleeps. The test asserts it leaves no object behind on every single tick.
    fn drain_pool(&mut self) {
        self.pool.clear();
        assert_eq!(self.live.get(), 0, "watchdog object survived its pool");
    }
}

impl Platform for MockProbe {
    type Front = u64;
    type Window = u64;

    fn scan_processes(&mut self) -> Vec<u32> {
        self.processes.borrow().clone()
    }

    fn pid_alive(&mut self, pid: u32) -> bool {
        self.processes.borrow().contains(&pid)
    }

    fn frontmost(&mut self) -> Option<Self::Front> {
        Some(self.query())
    }

    fn roblox_window(&mut self) -> Option<Self::Window> {
        Some(self.query())
    }
}

#[test]
fn idle_watchdog_skips_appkit_and_every_tick_drains_its_pool() {
    let processes = Rc::new(RefCell::new(Vec::new()));
    let mut probe = MockProbe::new(Rc::clone(&processes));
    let mut state = PollState::new();
    let mut now = Duration::ZERO;

    // More than the 1,000 requested iterations, all with no Roblox process.
    for _ in 0..1_200 {
        now += Duration::from_secs(1);
        let tick = poll(&mut state, now, &mut probe, true);
        assert!(!tick.active);
        assert!(!tick.queried, "AppKit queried without a Roblox process");
        assert_eq!(probe.queries.get(), 0);
        probe.drain_pool();
    }

    // A process appears: the next tick probes once and still drains cleanly.
    *processes.borrow_mut() = vec![4242];
    for _ in 0..1_200 {
        now += Duration::from_secs(1);
        let tick = poll(&mut state, now, &mut probe, true);
        assert!(tick.active);
        assert!(tick.queried);
        assert!(tick.front.is_some());
        assert!(tick.window.is_some());
        probe.drain_pool();
    }
    assert!(probe.queries.get() >= 1_200);

    // Process exits: the cached PID is dead, so the expensive probes stop immediately.
    processes.borrow_mut().clear();
    now += Duration::from_secs(1);
    let before = probe.queries.get();
    let tick = poll(&mut state, now, &mut probe, true);
    assert!(!tick.active);
    assert!(!tick.queried);
    assert_eq!(probe.queries.get(), before);
    probe.drain_pool();
}

#[test]
fn window_probes_keep_the_half_second_and_process_cadence() {
    let processes = Rc::new(RefCell::new(vec![7]));
    let mut probe = MockProbe::new(processes);
    let mut state = PollState::new();

    // First tick scans and probes.
    let first = poll(&mut state, Duration::ZERO, &mut probe, false);
    assert!(first.scanned);
    assert!(first.queried);
    probe.drain_pool();

    // Within 500 ms the window server is not touched, and within 1.5 s the process list is
    // not rescanned either.
    let quiet = poll(&mut state, Duration::from_millis(499), &mut probe, false);
    assert!(!quiet.scanned);
    assert!(!quiet.queried);
    probe.drain_pool();

    let half = poll(&mut state, Duration::from_millis(500), &mut probe, false);
    assert!(!half.scanned);
    assert!(half.queried);
    probe.drain_pool();

    let scan = poll(&mut state, Duration::from_millis(1_500), &mut probe, false);
    assert!(scan.scanned);
    assert!(scan.queried);
    probe.drain_pool();
}

#[test]
fn appkit_watchdogs_are_pool_scoped_and_cf_is_raii_owned() {
    assert!(
        AUTORELEASE.contains("objc2::rc::autoreleasepool"),
        "the macOS wrapper must use a real autorelease pool"
    );
    assert!(
        body(WATCHDOG, "pub fn poll").contains("crate::autorelease::autoreleasepool"),
        "the shared watchdog must pool every probe tick"
    );

    let watcher = body(OVERLAY, "fn spawn_state_watcher");
    assert!(
        watcher.contains("crate::autorelease::autoreleasepool"),
        "the overlay background watchdog loop must create a pool each tick"
    );
    assert!(
        watcher.contains("crate::watchdog::poll"),
        "the overlay watcher must use the shared process-gated tick"
    );

    let front = body(
        OVERLAY,
        "#[cfg(target_os = \"macos\")]\nfn frontmost_application",
    );
    assert!(
        front.contains("crate::autorelease::autoreleasepool"),
        "NSWorkspace queries must drain their autoreleased objects"
    );

    let window = body(
        OVERLAY,
        "#[cfg(target_os = \"macos\")]\nfn find_roblox_window",
    );
    assert!(
        window.contains("crate::autorelease::autoreleasepool"),
        "CGWindowListCopyWindowInfo must run inside a pool"
    );
    assert!(
        window.contains("CfOwned::from_create"),
        "the +1 CGWindowList array must be wrapped in RAII"
    );
    assert!(
        !window.contains("CFRelease(list)"),
        "the array must have exactly one owner, not a manual tail release"
    );
    assert!(
        body(OVERLAY, "impl Drop for CfOwned").contains("CFRelease(self.0)"),
        "the RAII guard must release its CoreFoundation object"
    );
    assert_eq!(
        OVERLAY
            .matches("CfOwned::from_create(CGWindowListCopyWindowInfo(")
            .count(),
        1,
        "the window list should have exactly one creation site"
    );

    let reopen = body(TRAY, "pub fn start_reopen_watcher");
    assert!(
        reopen.contains("crate::autorelease::autoreleasepool"),
        "the tray reopen watcher must create a pool each tick"
    );
}

fn body<'a>(source: &'a str, needle: &str) -> &'a str {
    let start = source
        .find(needle)
        .unwrap_or_else(|| panic!("{needle} not found"));
    let open = start + source[start..].find('{').expect("opening brace");
    let mut depth = 0usize;
    for (offset, ch) in source[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &source[open..=open + offset];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed body for {needle}");
}
