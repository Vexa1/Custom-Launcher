## Quick update (existing installs)

- **CREBLOX-0.5.108-update.zip** — 780956 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.108-update.zip — SHA-256 `30b1d087ab33f5442a124312c7f1f6dea52d92b8b177f30be28af31b15dcd795`

## Full build (fresh installs)

- **CREBLOX-0.5.108-full.zip** — 1132508 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.108-full.zip — SHA-256 `4a745f43ad88587c9bef332817c8e7bd437c1b0bae2a996a5499f2618fdfae82`

### Added

- **Trust CA in Roblox (opt-in).** Roblox validates assets against the CA files inside its own app, not the macOS keychain. **Settings → Assets → Asset proxy → Trust CA in Roblox...** warns first; **Add the CA to Roblox** backs up both `Contents/Resources/ssl/cacert.pem` and `Contents/MacOS/RobloxPlayerInstaller.app/Contents/Resources/ssl/cacert.pem`, appends the CREBLOX root inside a marked block, re-signs the app ad hoc and clears quarantine. It refuses while Roblox is running and changes no other file.
- **Remove CA from Roblox** restores both files from the bundle backups, checks each SHA-256, re-signs and reports the result. It also runs when the proxy master switch is turned off; when it fails, the card says the CA is still in the bundle.
- **Roblox updates:** the edited version is recorded in `asset-proxy/roblox-ca.json`; after a Roblox update the CA is re-applied only while the feature is still on, with a notice.
- **Diagnostics:** CA in Roblox bundle (yes/no per file), CA in keychain, and **Test connection** now performs a real TLS handshake to `assetdelivery.roblox.com` and reports success or the exact failure, including the alert type.

### Fixed

- **Restoring the bundle backups no longer looks undone.** The generic **Restore backups** in Roblox bundle safety puts the original CA files back, but the remembered CA switch stayed on and the next 1.5 s status check silently re-added the root. A successful restore now turns that switch off first, so the backup restore sticks. Found in review after 0.5.107 was published.

### Improved

- Leaves are valid for **90 days** (root 397), with a SAN for the host, serverAuth EKU and a chain to the CREBLOX root; the vm suite checks all of it with rustls' WebPKI verifier, including wrong-host rejection and expiry.

### Needs testing on a real Mac

- **The main path:** quit Roblox, open **Settings → Assets → Asset proxy → Trust CA in Roblox...**, then **Add the CA to Roblox**. Confirm both files report yes, launch a game and confirm asset connections are intercepted instead of reset. The release exists for this step; it cannot run without a real `Roblox.app`.
- **Re-signing and restore:** confirm macOS launches the ad-hoc re-signed app, then **Remove CA from Roblox** and confirm both files are byte-identical to the backups.
- **The 0.5.108 fix:** with the CA installed, click **Restore backups** in Roblox bundle safety. The CA files must stay original, the switch must be off, and no later status check may re-add the root.
- **While Roblox is open:** both CA buttons must refuse and ask you to quit Roblox.
- **A Roblox update:** install a new build and confirm the CA is re-applied with a notice while the feature is on, and untouched when it is off.
- The Settings card was rendered from layout fixtures at 900x700, 1280x800 and 1440x900 in both themes; it was not viewed in a live macOS window.

### About these archives

The source archives were packaged on a host without the macOS SDK. Every macOS target was compile-checked and the VM suite is green (19 proxy loopback tests, 14 Roblox bundle tests, 6 screenshot tests, stub drift); the x86_64 Catalina link was not run against these bytes. The prebuilt app attached to this release is built and linked by the macOS release job.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
