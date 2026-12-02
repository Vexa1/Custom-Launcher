## Quick update (existing installs)

- **CREBLOX-0.5.107-update.zip** — 780845 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.107-update.zip — SHA-256 `4aee0a0b1442faac2fcebedae38553fda163d9ffc9205d06fa62dd64fe99e271`

## Full build (fresh installs)

- **CREBLOX-0.5.107-full.zip** — 1132347 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.107-full.zip — SHA-256 `54ac38297911b3bfd529328e099a3758eb7037df4e2a0d0caa4674030e8963f9`

### Added

- **Trust CA in Roblox (opt-in).** Roblox validates its asset connections against the CA files bundled inside `Roblox.app`, not against the macOS keychain — which is why 0.5.105 intercepted connections were reset while the keychain said the root was trusted. **Settings → Assets → Asset proxy → Trust CA in Roblox...** now opens a plain-language warning; **Add the CA to Roblox** appends the CREBLOX root to both `Contents/Resources/ssl/cacert.pem` and `Contents/MacOS/RobloxPlayerInstaller.app/Contents/Resources/ssl/cacert.pem`. Each file is backed up first, a file that already has the marked block is left alone, then the app is re-signed ad hoc (`codesign --force --deep -s -`) and quarantine is cleared. The step is refused while Roblox is running and touches no other file in the bundle.
- **Remove CA from Roblox.** The same card restores both files from the bundle backup store, verifies each SHA-256 against the manifest, re-signs and reports what was restored. It also runs automatically when the proxy master switch is turned off. If either file cannot be put back, the card says the CA is still in the bundle instead of pretending it was removed.
- **Roblox update handling.** `asset-proxy/roblox-ca.json` records the version that was edited. When Roblox updates and the feature is still on, the CA is re-applied to the new bundle at launch or on the next Assets check and the card says so. With the feature off, nothing is re-applied.
- **Diagnostics.** The card now shows **CA in Roblox bundle** with a yes/no for each file, and **CA in keychain**. **Test connection** performs a real TLS handshake through the listener to `assetdelivery.roblox.com` and reports success or the exact failure, including the alert type.

### Improved

- Leaf certificates are now issued for **90 days** instead of 397, with a SAN for the requested host, the serverAuth EKU and a chain to the CREBLOX root. The vm tests verify all four properties through rustls' WebPKI verifier, including a wrong-host rejection and expiry at the end of the window.
- README §2.8f and `memory.md` §12 record the CA step, its exact Settings location and the backup/re-sign/restore behaviour.

### Needs testing on a real Mac

- **The main path:** quit Roblox, open **Settings → Assets → Asset proxy**, click **Trust CA in Roblox...**, read the warning, then **Add the CA to Roblox**. Confirm the card and diagnostics say yes for both files, launch a game and confirm asset connections are intercepted instead of reset. This is the change the release exists for and it cannot be exercised without a real `Roblox.app`.
- **Re-signing:** the `codesign --force --deep -s -` call and the quarantine clear are only compile-checked here. Confirm macOS still launches the re-signed app.
- **Restore:** click **Remove CA from Roblox** and confirm both files are byte-identical to the backups, the app still launches and re-signing succeeds. Then turn the proxy master switch off with the CA installed and confirm removal also runs there.
- **While Roblox is open:** with the player running, try both buttons; the card must refuse and say to quit Roblox.
- **A Roblox update:** install a new Roblox build, open the Assets card and confirm the CA is re-applied with a notice, or stays untouched after turning the feature off.
- **Test connection:** with the proxy running, confirm it reports the TLS handshake success; then stop the listener and confirm it reports the exact connection failure.
- The Settings card was rendered from layout fixtures at 900x700, 1280x800 and 1440x900 in both themes; it was not viewed in a live macOS window.

### This release modifies Roblox.app — only when asked

The CA step is the first CREBLOX feature that writes inside `Roblox.app`. It writes only the two CA files above, only after the warning's second click, and only while Roblox is closed. The bundle backup store used by **Roblox bundle safety** holds the originals, and **Remove CA from Roblox** (or turning the proxy off) puts them back. No game content is overridden in this release.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes. The prebuilt app attached to this release is built and linked by the macOS release job. The VM suite is green: 19 proxy loopback tests (including the TLS probe and the WebPKI leaf checks), 14 Roblox bundle tests, the full gallery (6 screenshot tests) and the stub-drift check.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
