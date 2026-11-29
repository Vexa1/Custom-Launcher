## Quick update (existing installs)

- **CREBLOX-0.5.83-update.zip** — 616928 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.83-update.zip — SHA-256 `55b0baf4b3cf47625c3547096acc43ee241aba4e912822a2b8fe72647ee71e71`

## Full build (fresh installs)

- **CREBLOX-0.5.83-full.zip** — 962935 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.83-full.zip — SHA-256 `7d079d19280ee92204cd404da3806cef31246c66a3a81bc7ecdce54c86b03571`

## What changed

- Settings' category rail now renders as a real 170 px vertical column: Accounts, Appearance, Performance, Overlay, FastFlags, Tray, Discord, Updates and Logs each get a 1.5 px icon, a full-width 31 px row, 4 px spacing, an accent bar and a clean hover state. The old card frame inherited the page's horizontal layout, which crushed every tab after Accounts into one line.
- The FastFlags preset actions are one shared segmented control (Max FPS / Quality / Reset) instead of three loose buttons. The selected segment follows the config in memory, and Reset still clears a hand-edited config.
- Non-blocking toast feedback: applying a FastFlags preset now confirms through the themed top-centre toast host (auto-dismiss, pause on hover, no focus grab, close button), and the toast surface now comes from the active theme's card token instead of a hard-coded near-black.
- The top-bar shortcut is a padded, semibold `⌘K` / `Ctrl K` keycap instead of a compressed 10.5 px glyph run.
- Account rows show a coloured initial badge when the Roblox headshot texture is not loaded, so fresh or in-flight accounts no longer appear as blank black circles.

## Verification

- `scripts/verify.sh` passed: stub drift, macOS ↔ Windows party interoperability, the full VM test suite, the overlay/ping pipeline, all 90 UI screenshots at 900x700, 1280x800 and 1440x900, the macOS all-targets check, and the Windows x64 check with warnings denied.
- Settings → Accounts, Appearance, Overlay and FastFlags were rendered and inspected at 900x700 and 1280x800, plus light themes at 900: all nine category tabs stack with zero overlap, the account avatars carry initials, and the FastFlags segmented control fits.
- The source archives were compile-checked for every macOS target. The Catalina link gate was skipped in this Linux sandbox, so these archives are not link-verified; the CI-built macOS prebuilt is the runnable Mac artifact.

