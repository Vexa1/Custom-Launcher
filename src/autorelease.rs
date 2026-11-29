//! Explicit Objective-C autorelease pools.
//!
//! AppKit and CoreFoundation create autoreleased temporaries on every query. The main thread
//! gets a pool from the application run loop, but the overlay and tray watchdog threads do not:
//! without one, `frontmostApplication`, `windows`, `NSString` and their `NSArray`/`NSDictionary`
//! wrappers accumulate until the process exits. Every polling tick must create and drain a pool
//! before it sleeps again.

/// Runs `f` inside a new `@autoreleasepool` on macOS, and as a plain call elsewhere.
#[cfg(target_os = "macos")]
#[inline]
pub fn autoreleasepool<R>(f: impl FnOnce() -> R) -> R {
    objc2::rc::autoreleasepool(|_| f())
}

/// Non-Apple builds have no Objective-C runtime to drain; keep the same call shape so shared
/// watchdog code and the VM tests compile unchanged.
#[cfg(not(target_os = "macos"))]
#[inline]
pub fn autoreleasepool<R>(f: impl FnOnce() -> R) -> R {
    f()
}
