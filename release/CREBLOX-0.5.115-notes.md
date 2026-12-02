## Quick update (existing installs)

- **CREBLOX-0.5.115-update.zip** — 836865 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.115-update.zip — SHA-256 `7feba5419011d3de330f454e190ce787cf38c22fbe0252c9e93ec4d7f99e2e9b`

## Full build (fresh installs)

- **CREBLOX-0.5.115-full.zip** — 1196843 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.115-full.zip — SHA-256 `d0a5504768a7b0e1cef39c6f662b71ef47a810d486663e34b239a6e921499fd6`

### Added — the Hosts redirect routing mode, end to end

*Settings → Assets → Asset proxy → **Routing*** now offers **Hosts redirect** beside **Launch with proxy** and **System proxy**.

- **The relay is real.** The helper binds `127.0.0.1:443` and forwards every redirected connection untouched to the proxy. No TLS in the relay: the RSA-2048 leaf, the TLS 1.2 cap and ALPN http/1.1 are the proxy's own settings from 0.5.111, and only the allowlisted asset/telemetry hosts are decrypted — everything else is a blind tunnel, and a handshake that cannot complete is tunnelled rather than retried. Loopback only, 24 connections, 90-second idle timeout.
- **Roblox launches normally in this mode:** plain `open -a` with the `roblox-player` URI, **no proxy variables**; the marked `/etc/hosts` block is what leads its asset hosts here.
- **Order on enable:** proxy listening → resolve the three asset hosts (before the block exists) → start the relay and prove 443 answers → save the hosts copy → plant → read the file back. Any failure after the relay is up stops it again, so the block never outlives the listener it points at.
- **Clean shutdown:** switching the mode off, turning the proxy off, Roblox exiting, CREBLOX quitting, a crash (helper watchdog) and the startup sweep all remove the block and stop the relay.
- **Diagnostics** now print the routing mode, helper state and version, redirect state, the hosts inside the block, the saved-copy path, `Traffic: gamejoin N connection(s), B bytes tunnelled (never decrypted)` and `Traffic: asset plaintext after handshake: B in, B out`. A non-zero count is proof the launch actually reached the proxy. The per-connection log keeps handshake result, requests, bytes in/out and who closed first.
- **Capture list:** the real path (`/v1/assets/batch`), type, size and a PNG preview inside the existing 48 MB budget. Asset ids are learned the Fleasion way — the batch answer's `requestId`/`location` pairs are remembered (512 max, **path only, never a query or signature**) and the CDN request that follows shows `asset #<id>`.

### Needs testing on a real Mac

1. Install/update the helper (it must be **0.5.115**, protocol 2: an old helper answers "protocol 1" and the card says so).
2. *Settings → Assets → Asset proxy → Routing → **Hosts redirect***, then launch a game. Expect: the card's `Redirect:` line reads `active — 3 hosts point at this Mac`, and `sudo lsof -iTCP:443 -sTCP:LISTEN` shows the helper on `127.0.0.1:443`.
3. **The launch is plain**: no `HTTP_PROXY` in the game's environment, and `CREBLOX → Copy diagnostics` shows `Routing mode: hosts (Hosts redirect)`.
4. **Traffic arrives**: diagnostics should show non-zero `Traffic: asset plaintext after handshake` and, for a join, a non-zero `gamejoin` connection count. The capture list should fill with real paths and sizes, images should show previews, and CDN rows should carry `asset #id` after a batch answer.
5. **Clean shutdown:** quit Roblox → the block is gone from `/etc/hosts` and 443 is closed. Quit CREBLOX → same. Kill CREBLOX with `kill -9` → within about 12 seconds the helper removes the block and the relay is gone. Turn the routing back to *Launch with proxy* → redirect removed.
6. Still open: **replace and strip rules** are the next step; this release only routes and reports.

### Notes

- The two source archives were packaged on a Linux host, so their **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real macOS runner.
- Checks run: 4 relay tests (both-way byte copy through an echo target, loopback-only address, `stop()` closes the port, a target on the relay's own port refused), the 5 helper-protocol tests on protocol 2, 8 hosts-file + 7 file-edit tests, 5 assetmap unit tests (numeric and quoted ids, wrapped answers, junk, bounded list, no queries kept), 2 routing-mode tests, the lib suite (109), and `cargo check --locked --target x86_64-apple-darwin --all-targets`. **Not verified:** binding 443 as root, the real 443 handoff to the proxy, a real Roblox launch through the redirect, the gamejoin counters against real traffic and the watchdog's real timing need a Mac. The UI screenshot suite was not re-run, so the new radio option and the `asset #id` row were not looked at. Windows build not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
