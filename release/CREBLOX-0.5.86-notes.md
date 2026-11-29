## Quick update (existing installs)

- **CREBLOX-0.5.86-update.zip** — 633398 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.86-update.zip — SHA-256 `d16d7980bdf9cd2d5a61cf719e649079c237aa784895559baa0f6265fd4b0e26`

## Full build (fresh installs)

- **CREBLOX-0.5.86-full.zip** — 978920 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.86-full.zip — SHA-256 `415180a0aac4f8d11fa112432d2fad6a87e3566414ba350753bb5aef223f74f8`

## What changed

### Fixed

- **Overlay watchdog memory growth on macOS.** The one-second background watcher called AppKit
  (`NSWorkspace`, `frontmostApplication`, `localizedName`) and CoreGraphics
  (`CGWindowListCopyWindowInfo`) without an autorelease pool. Background threads do not get one
  from the run loop, so every `NSRunningApplication`, `NSArray`, `NSDictionary` and `NSString`
  temporary stayed in memory for the life of the overlay, even while it was hidden. Every tick
  now runs inside an explicit `@autoreleasepool` and drains before sleeping.
- **CoreFoundation window-list ownership.** The `CGWindowListCopyWindowInfo` array is now held by
  an RAII guard that calls `CFRelease` on every return path, including early exits, instead of a
  manual release at the tail of the scan.
- **Idle probes are skipped.** The watchdog checks the cached Roblox PID with `kill(pid, 0)` and
  rescans processes first. With no Roblox process running it no longer calls
  `CGWindowListCopyWindowInfo` or `NSWorkspace` at all; both probes stay on their half-second
  cadence only while a game is running.
- **Tray reopen watcher.** The 400 ms Dock/reopen watcher now also creates and drains an
  autorelease pool every tick, so its AppKit window and activation queries cannot accumulate
  objects either.

### Added

- A `vm-tests` regression drives the watchdog through 1,200 idle ticks and 1,200 active ticks,
  asserting no probe while idle, no surviving simulated autoreleased object after any tick, and
  that the window probes keep their cadence. A static test checks the overlay watcher, tray
  watcher, `NSWorkspace` query and CG window scan are all pool-scoped and that the CF array has
  one RAII release.

