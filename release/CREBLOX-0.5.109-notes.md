## Quick update (existing installs)

- **CREBLOX-0.5.109-update.zip** — 787984 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.109-update.zip — SHA-256 `a7356232d57d866eaa3ff432d072c1ceda375954c2d497e4d1f13068e3d74b08`

## Full build (fresh installs)

- **CREBLOX-0.5.109-full.zip** — 1140351 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.109-full.zip — SHA-256 `09e3d1653a7b434d675e2d3784ea3b9d3e7c9e63fcbd8b8418fca030ac6bce46`

### Fixed

- **"Add the CA to Roblox" now works on a real Mac.** It used to do nothing and leave no `~/Library/Application Support/CREBLOX/roblox-backup/` folder at all. The step needs the installed Roblox version to key its backups, and it read `Contents/Info.plist` as UTF-8 text. Roblox ships a **binary** plist, so the version was never found, the path fallback has no version to read in `/Applications/Roblox.app`, and the step stopped before its first backup. 0.5.109 reads the plist with `plutil`, falls back to a dotted version token in the binary object table, and uses the non-prunable `unversioned` backup key if no version can be read — instead of refusing.
- **Every CA result is visible, with the file and reason.** Each of the two CA files now gets its own outcome: added and read back verified, already present, or **FAILED** with the file path, the reason and the `errno` where macOS supplies one. After a successful add both files are re-read and the CREBLOX marker plus certificate count are reported per file. The last step is shown next to the buttons (not only at the bottom of the card) and is kept in `asset-proxy/roblox-ca.json` across restarts, so **Copy diagnostics** always names it.
- **A click is no longer dropped.** Pressing a CA action while the 1.5 s status check was in flight silently discarded it before. The click is now queued and starts when that check answers.
- **Roblox running is explained.** The CA buttons are disabled while a `RobloxPlayer` process exists, with a line saying to quit Roblox; before, the refusal was only printed at the bottom of the card.

### Changed

- **The launch CA bundle uses Roblox's own roots.** `asset-proxy/cacert.pem` (pointed at by `CURL_CA_BUNDLE` and `SSL_CERT_FILE`) was built from the Mac's system list; it is now built from Roblox's `Contents/Resources/ssl/cacert.pem` plus the CREBLOX root, with a fresh certificate count. It is a compatibility fallback only: **Roblox 0.660 does not honour these variables.** On the reporting Mac both were set to a bundle that contained the root, and intercepted connections still reset at 0 bytes while tunnelled ones worked — which is why the marked block inside Roblox's own CA files is the mechanism that matters.

### Improved

- **Copy diagnostics** now includes: the CA bundle path, its source and certificate count, whether the CREBLOX root is in the built bundle, the same root-present flag and certificate count for **each** Roblox CA file, keychain trust, the last CA step with its exact result, and **every recorded TLS reset with the client's alert** (for example `received fatal alert: UnknownCA`) instead of only "0 bytes". TLS failures are recorded per host when the intercepted handshake is rejected.
- The README §2.8f and `memory.md` §12 record the binary-plist cause, the per-file report and the launch-variable finding.

### Tests

- The real add code now runs against a temporary `Roblox.app` laid out like the installed one and asserts that **both** files change, **both** backups hold the original bytes, the manifest lists both, and the per-file read-back verifies the marker and root.
- A second test makes one CA file unreadable and asserts the failure names that path with its reason while the other file still changes.
- A binary-plist fixture (no macOS tools) proves the version is still read; the unknown-version key is proven never to be pruned.
- `scripts/verify.sh` passes: all vm tests, the macOS compile check and the Windows `-D warnings` check.

### Needs testing on a real Mac

- **The main path:** quit Roblox, open **Settings → Assets → Asset proxy → Trust CA in Roblox...**, click **Add the CA to Roblox**. The card must now show `Roblox <version>` and, for both `player CA file` and `installer CA file`, `added, read back verified` plus a `Re-check ... marker present` line. Confirm `~/Library/Application Support/CREBLOX/roblox-backup/<version>/files/Contents/Resources/ssl/cacert.pem` exists.
- **After that:** launch a game and confirm asset connections are intercepted rather than reset. If they still reset, **Copy diagnostics** now contains the TLS alert for the host, which is the next thing to read.
- **A refusal:** try the step while Roblox is open; the buttons must be disabled and say why. Then try with one CA file made unreadable (for example `chmod 000`) and confirm the card names that file, the reason and the errno.
- **Remove** restores both files byte-for-byte from backup and re-signs; **Restore backups** in Roblox bundle safety keeps them restored and leaves the switch off.
- The Settings card was rendered from layout fixtures at 900x700, 1280x800 and 1440x900 in both themes; it was not viewed in a live macOS window, and the real `plutil` read, `codesign` result and Roblox's acceptance of the edited bundle cannot be exercised in this VM.

### About these archives

The source archives were packaged on a host without the macOS SDK. Every macOS target was compile-checked and the VM suite is green (19 proxy loopback tests, 17 Roblox bundle tests, 6 screenshot tests, stub drift); the x86_64 Catalina link was not run against these bytes. The prebuilt app attached to this release is built and linked by the macOS release job.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
