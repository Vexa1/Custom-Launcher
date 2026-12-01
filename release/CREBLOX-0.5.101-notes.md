## Quick update (existing installs)

- **CREBLOX-0.5.101-update.zip** — 711835 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.101-update.zip — SHA-256 `63644205528c8645c7f83fdad20f07c795e01564ee67812091c39e7924250c59`

## Full build (fresh installs)

- **CREBLOX-0.5.101-full.zip** — 1059276 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.101-full.zip — SHA-256 `bc7dc7ea7642a72c34b7ad8838c071afaef066b1049745548dc7aa9d7414f719`

### Added

- **Import from Bloxstrap or Fishstrap** in Settings → FastFlags: choose a copied data folder, `Settings.json`, or `ClientAppSettings.json`. The preview shows how many FastFlags are new, changed or unchanged before anything is written.
- FastFlags merge into your custom flags. `DFIntTaskSchedulerTargetFps`, `FFlagDebugDisplayFPS`, `FIntDebugForceMSAASamples` and `DFIntDebugFRMQualityLevelOverride` become the native FPS cap, FPS counter, MSAA and quality controls; `UseDiscordRichPresence` becomes the Discord Rich Presence toggle.
- Unsupported Bloxstrap/Fishstrap settings are listed as not transferable, and nested flag values are skipped and counted. Nothing is uploaded.
- The import never writes into `Roblox.app`.

### Changed

- macOS FastFlags now write only `~/Library/Preferences/com.roblox.Roblox/ClientAppSettings.json`. The legacy in-bundle `ClientSettings` copy is no longer written, so `Roblox.app` keeps its signature. This is deliberate under the new Roblox-bundle policy.

### Needs testing on a real Mac

- Pick a real Bloxstrap/Fishstrap data folder (or a copied one) with a few hundred flags and confirm the preview counts and the merge.
- The native folder and JSON pickers, including cancelling them.
- Import, then launch Roblox and confirm the imported FPS cap, FPS counter, MSAA, quality and Discord state actually apply from the preferences file.
- Confirm FastFlags still load on the Catalina Roblox build now that the in-bundle copy is not written. This is the key regression risk.
- No `Roblox.app` edit, backup, restore, `codesign` or version-change path runs in this release, so none of those were exercised.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes, so treat them as not link-verified. The prebuilt app attached to this release is built and linked by the macOS release job, and the in-app macOS update installs that prebuilt app.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
