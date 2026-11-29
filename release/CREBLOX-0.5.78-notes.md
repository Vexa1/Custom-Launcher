## Quick update (existing installs)

- **CREBLOX-0.5.78-update.zip** — 592333 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.78-update.zip — SHA-256 `0e8cd0d77c97e2395b3298a922f5a4d89d8c861764ee94d959665be543ad61ba`

## Full build (fresh installs)

- **CREBLOX-0.5.78-full.zip** — 938394 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.78-full.zip — SHA-256 `31f8ecd15579a869952928a86940616cf3d13a1e3a609830c0ac15a0aee15fa7`

## What changed

- Releases are now drafts until their prebuilt macOS app is attached. `release-macos-prebuilt` uploads `CREBLOX-<version>-macos-x64.zip`, appends its size and SHA-256 line, and only then un-drafts the release, so a client checking GitHub can never see a tag without its fast-path asset.
- The macOS updater now waits when a release published in the last ten minutes has no prebuilt app. It shows `Waiting for prebuilt macOS binary...`, re-checks every 30 seconds even with automatic updates off, and only falls back to building the source overlay after that ten-minute window.
- A cached source overlay from an earlier attempt is also held during that window, so a manual Install press cannot start the slow local build while the prebuilt app is still uploading.
- New vm-tests cover the fresh-release wait, the ten-minute expiry, and the rule that a listed prebuilt app never waits.

Settings, logins and user data in `~/Library/Application Support/CREBLOX` are untouched.

