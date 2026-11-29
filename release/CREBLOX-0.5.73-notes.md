## Quick update (existing installs)

- **CREBLOX-0.5.73-update.zip** — 580899 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.73-update.zip — SHA-256 `9d141ea6a95dfcb2a11e04e46c464743c3ad05ca3c031333358d53ae5867f09b`

## Full build (fresh installs)

- **CREBLOX-0.5.73-full.zip** — 926210 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.73-full.zip — SHA-256 `7dd6a0028c1dcef41669fe5fb63b5d3689ba917d414a267652fe07758d740cef`

## What changed

- **`scripts/verify.sh` now finishes on a fresh cloud VM.** The macOS check failed on a missing `CARGO_TARGET_X86_64_APPLE_DARWIN_LINKER`, and the Windows check (warnings denied) failed because cc-rs passes `--target=x86_64-pc-windows-gnu`, which zig's own target query cannot parse. The script now points the macOS target at its zig cc shim and creates a Windows cc shim that drops that one flag and pins zig's mingw target, so both release-target checks - the macOS one with `--all-targets`, the Windows one with `-D warnings` - pass here instead of being skipped by mistake.
- **The Catalina dispatch symbol is still guarded.** `src/memory_pressure_macos.rs` and `src/tray_macos.rs` use the exported `_dispatch_main_q` queue object (`std::ptr::addr_of!`), never the `dispatch_get_main_queue()` macro, and the pre-flight grep in `scripts/verify.sh` refuses the function form before any other check runs.
- **The design-token overhaul from the previous session is verified end to end.** All 38 VM suites pass, including the UI screenshot/layout suite, which renders Home, Charts, Game details, Party, Profile, Inventory, Notifications/sidebar, Settings (every tab), Updater and the overlay HUD at 1280×800 and 1440×900 in both palettes and fails on clipping, overlap, text wider than its box, hit targets under 24×24 or contrast below 4.5:1.

No app code changed in this release: it ships so the release gate that produced it is what is published, with the archives rebuilt from this exact tree.
