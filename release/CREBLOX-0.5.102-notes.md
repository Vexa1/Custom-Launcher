## Quick update (existing installs)

- **CREBLOX-0.5.102-update.zip** — 724331 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.102-update.zip — SHA-256 `e71fc03fb4672488e53b74e9647233579a69a7509b076371951f091e100821a9`

## Full build (fresh installs)

- **CREBLOX-0.5.102-full.zip** — 1072593 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.102-full.zip — SHA-256 `79399329b3f3a504adae62b1b593f4bcf03efa9ec7465ae765bd1bfdfbb75041`

### Added

- **Settings → Assets → Roblox bundle safety** — Assets is the new last row of the Settings rail, directly after Extras, and this card is its first occupant. It shows the detected Roblox app and version, the app's current signature, the backup folder and an integrity report.
- The backup/restore/re-sign service behind it (`src/roblox_bundle.rs`): every file a future content override changes is copied to `~/Library/Application Support/CREBLOX/roblox-backup/<roblox-version>/files/…` and recorded in `manifest.json` with its SHA-256 and size before it is touched. An existing backup is never overwritten, so the saved copy stays the original even after a second edit.
- **Restore backups** writes only the paths listed in the manifest, verifies each restored hash, then re-signs the app. **Re-sign Roblox.app** clears `com.apple.quarantine` and runs `codesign --force --deep -s -`. Both actions are refused while Roblox is running and run on a worker thread.
- Backup sets for Roblox versions that are no longer installed are removed on the next check; only folders with a matching manifest are ever deleted. Paths are validated, so absolute paths, `..` and symlinks are refused.

### Changed

- The Settings rail now has 11 sections; the command palette lists Assets automatically.
- **No content override ships in this release.** The local content browser with preview is the next step and will use this service before its first write. Your go-ahead is still required before that first real bundle edit.

### Needs testing on a real Mac

- Open **Settings → Assets** (the last row of the Settings rail, after Extras) and confirm the **Roblox bundle safety** card appears and detects `/Applications/Roblox.app` with the real Roblox version and the backup folder path.
- Press **Check again** on an untouched install: the signature line should read "Signature valid".
- Press **Re-sign Roblox.app** on a test install and confirm `codesign` succeeds and Roblox still launches. This macOS-only path could not run in the Linux VM.
- Backup, verify, restore, damaged-copy refusal and stale pruning are covered by host tests against temporary folders, but no real Roblox file is backed up or restored in this release. That path is exercised by the first content override.
- The Assets card was rendered from the layout fixture in both themes at 900x700, 1280x800 and 1440x900, not from a live macOS window.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes, so treat them as not link-verified. The prebuilt app attached to this release is built and linked by the macOS release job, and the in-app macOS update installs that prebuilt app.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
