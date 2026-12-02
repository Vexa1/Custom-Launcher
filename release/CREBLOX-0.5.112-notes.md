## Quick update (existing installs)

- **CREBLOX-0.5.112-update.zip** — 804992 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.112-update.zip — SHA-256 `3785651a55ee460331c0c19110b12a1b08a9f598aa38a2d1ac16bf5d68f8dd7d`

## Full build (fresh installs)

- **CREBLOX-0.5.112-full.zip** — 1161445 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.112-full.zip — SHA-256 `e88649bbc212293e113f341cbd04d0aefee44cab700b6601f1d80cbc83f7ea86`

### Added

- **Clear Roblox cache** — *Settings → Assets → Asset proxy → the Asset proxy card → the row beside \"Clear disk cache\" → **Clear Roblox cache***. Moves `rbx-storage`, `rbx-storage-sc`, `rbx-storage.db`, `rbx-storage.db-shm`, `rbx-storage.db-wal` and `rbx-storage.id` out of `~/Library/Roblox` into `~/Library/Application Support/CREBLOX/roblox-cache-backup/<YYYY-MM-DD-HHMMSS>/`. It **renames, never deletes**, and never touches `InExperience_cache` or `UniversalApp_cache`. Greyed out with *Quit Roblox first.* while the client is running, and the action refuses on its own as well. The exact result — `Moved 6 item(s) to …`, or each item that failed and why — is shown under the buttons.
- **Restore cache** — beside it. Moves the newest backup back into `~/Library/Roblox`, never overwrites a file Roblox has recreated in the meantime (that item stays in the backup and is named in the result), and removes the backup folder only once it is empty.
- **The per-connection log is on the diagnostics card now**, not only in Copy diagnostics: *Settings → Assets → Asset proxy → **Diagnostics*** lists the last 20 connections, newest first — `#n host · handshake ok, N request(s) · TLS version · in x out y · closed by …`. A failed handshake is red, a handshake that carried no request is orange.
- **A self-test capture entry says so.** The self-test's request carries `x-creblox-self-test: 1`, so its row in the capture list is labelled `self-test` instead of passing for a game asset. **Test connection** only completes a handshake, so it has no capture entry to label.

### Improved

- **“Intercepted” now means a request was actually read.** It used to count a `CONNECT` the moment the listener answered it, which is exactly the case that misled us: 259 connections that never sent a byte still read as intercepted. Interception is now counted at the first request, and the sessions in between are counted separately — the traffic line reads `N request(s): I intercepted, T tunnelled, B blocked. H handshake(s) finished without a request.`, and Copy diagnostics prints `Handshakes with no request: H`.

### Needs testing on a real Mac

- **The symptom, still open:** with the proxy on, Copy diagnostics should now read `0 intercepted` and a large `handshake(s) finished without a request` for a launch, matching what you saw. This release makes the count honest; it does not change what the client does after the handshake.
- **Clear Roblox cache:** quit Roblox (CREBLOX → Close Roblox), *Settings → Assets → Asset proxy → Clear Roblox cache*, then check that `~/Library/Roblox` no longer has `rbx-storage*`, that `~/Library/Application Support/CREBLOX/roblox-cache-backup/<timestamp>/` holds them, and that `InExperience_cache` and `UniversalApp_cache` are still in place. Relaunch and see whether the client still stops after the handshake.
- **Restore cache:** *Settings → Assets → Asset proxy → Restore cache*, then confirm the six items are back in `~/Library/Roblox` and the message says how many were restored. The same cache exists on both sides of this; nothing is ever deleted.
- **The card rows:** the Diagnostics block should list the last 20 connections with a coloured handshake, and the capture list should show a `self-test` row after the proxy starts.
- **Still needed from 0.5.111:** the CREBLOX root is unchanged in this release, so no new keychain approval is needed, but *Settings → Assets → Asset proxy → Trust CA in Roblox → Add the CA to Roblox* must still be done once after 0.5.110.

### Notes

- The two source archives were packaged on a Linux host, so their **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); every macOS target was compile-checked, and the published **macOS prebuilt** asset is built by CI on a real macOS runner — that is the one the updater installs first.
- Checks run for this release: 28 proxy/certificate tests, the 2 cache move/restore tests, 18 Roblox-bundle tests and the stub-drift test on loopback, plus `cargo check --locked --target x86_64-apple-darwin --all-targets` and the packaging gate. The UI screenshot suite was **not** re-run: the shots fixtures render the card from static text, so the new rows are not in them, and the new rows have not been looked at. The Windows build was not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
