## Quick update (existing installs)

- **CREBLOX-0.5.85-update.zip** — 629805 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.85-update.zip — SHA-256 `6ebf05bfa7d1040955b67efb1eefbf8930da210ec7f6b0e8913f3577d7705e38`

## Full build (fresh installs)

- **CREBLOX-0.5.85-full.zip** — 975355 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.85-full.zip — SHA-256 `bf74860c3c0f5b880ee6c6721710425a40c2ba727ec25663668118cc3c5b6c6f`

## What changed

### Added

- The launcher's navigation, top bar, Settings tabs, Home cards, toasts and carousel controls now use the official Lucide icon set instead of hand-drawn approximations and text symbols. Every mark shares Lucide's 24×24 grid, rounded joins and stroke weight, so the UI reads as one family at every size.
- Icons are compiled into CREBLOX and rasterized once at startup. They need no network connection, appear on the first frame, and keep the app a single standalone binary.

### Improved

- All 21 icons tint from the active theme's text or accent colour, so they stay sharp and correctly weighted across Dark, Light, Mint, Rose, Ocean and Sand without reloading textures.
- The complete icon set uses under 100 KB of texture memory and is reused across every screen and theme switch.

## Verification

- `scripts/verify.sh` passed: stub drift, macOS ↔ Windows party interoperability, the full VM test suite, the overlay/ping pipeline, all UI screenshots, the macOS all-targets check, and the Windows x64 check with warnings denied.
- A new coverage test rasterizes every embedded Lucide file and fails on a blank icon or a texture budget above 100 KB.
- Home, Charts and Settings were rendered in dark and light themes and inspected for crisp, properly proportioned icons with no missing glyphs.
- The source archives were compile-checked for every macOS target. The Catalina link gate was skipped in this Linux sandbox, so these archives are not link-verified; the CI-built macOS prebuilt is the runnable Mac artifact.

