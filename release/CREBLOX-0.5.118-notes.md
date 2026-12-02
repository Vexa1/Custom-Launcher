## Quick update (existing installs)

- **CREBLOX-0.5.118-update.zip** — 848223 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.118-update.zip — SHA-256 `d3b6e7b109dc6e11cdba11804dbd3413acde468d1fa5ec9d85ee8d9a95254d61`

## Full build (fresh installs)

- **CREBLOX-0.5.118-full.zip** — 1210248 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.118-full.zip — SHA-256 `f0219490116e5e4bcd48d0453009e8e3243cb7cc1dbc440b1bf45b27ae99e1ef`

### Fixed — the Hosts-redirect backend is a direct TLS server now

0.5.116 pointed the block at 127.0.0.1 and the helper relay forwarded every connection's raw bytes to the asset proxy's loopback port — which is the **CONNECT** listener. `server::handle` started with `read_connect_head`, so a TLS ClientHello was answered as a malformed CONNECT: Roblox finished nothing (requests stayed 0) and textures disappeared. The relay and the CONNECT listener were each fine; they were wired to each other.

This is the path Fleasion uses, and CREBLOX now uses the same shape:

- **Hosts file** → `127.0.0.1` for the three asset hosts (unchanged).
- **Helper relay** → still binds `127.0.0.1:443` as root and forwards bytes untouched.
- **New backend** (`src/netproxy/direct.rs`) → an ephemeral loopback port that speaks TLS itself. It reads the ClientHello with `rustls::server::Acceptor`, takes the SNI, refuses any name outside `rules::intercepts`, issues a leaf from this machine's CREBLOX root (RSA-2048 leaf, TLS 1.2 cap, ALPN http/1.1 only) and finishes the handshake on the same socket. HTTP/1.1 is then served by `server::serve` — the normal rules, capture and upstream TLS, using the real addresses captured before the block was planted. There is no CONNECT, no system proxy and no "launch with proxy" anywhere on this path.
- **Lifecycle:** `redirect::enable` starts the backend and passes its port to `helper::relay_start`; if the relay, the readiness check, the backup or the hosts write fails, both the relay and the backend stop. Disabling the redirect, quitting CREBLOX, the startup crash sweep and `Controller::stop` stop both, so no backend outlives the CA and rules it borrowed.

### Self-test and one log line per connection

- **Settings → Assets → Asset proxy → Copy diagnostics** now prints a `Hosts redirect self-test:` line, built on a worker thread so the window never freezes while a socket timeout runs out (the button reads busy until the text is on the clipboard). When the mode is Hosts redirect and the relay answers, CREBLOX opens a rustls client to `127.0.0.1:443` with SNI `assetdelivery.roblox.com`, trusts this machine's CREBLOX root, sends a real `GET /`, and prints either `passed — TLSv1_2, ALPN http/1.1, HTTP <status>, <n> bytes` or `failed — <exact error>` (handshake, write, read or timeout). When the mode is not active it prints `not run — the hosts redirect is not active`, and if the root certificate is missing it says so.
- **`~/Library/Application Support/CREBLOX/log.txt`** gets one line per connection in this mode: `hosts redirect: SNI <host> · handshake <ok|failed: …> · <n> request(s) · <n> bytes in / <n> bytes out`. Rejected names are logged as `hosts redirect: refused SNI "…" — the block never points at that name`, without a certificate.
- The same records appear in the Settings connection list, so the ✅/✗ and byte counts in the card match the log.

### Needs testing on a real Mac

1. **Update, then enable.** Settings → Updates → update to 0.5.118. Open **Settings → Assets → Asset proxy → Routing**, choose **Hosts redirect**, then press **Enable hosts redirect...** (same place; one administrator prompt). The card should read `active — 3 hosts point at this Mac`.
2. **Run the self-test.** With the redirect active, press **Copy diagnostics** in **Settings → Assets → Asset proxy** and paste it here. The important line is `Hosts redirect self-test:` — expect `passed — TLSv1_2, ALPN http/1.1, HTTP 4xx, … bytes` (a bare `GET /` on assetdelivery is not an asset, so a 4xx is a pass). If it says `failed`, the text after the dash is the exact error.
3. **Play and confirm textures.** Launch a game. Textures should load in this mode now. Then check `~/Library/Application Support/CREBLOX/log.txt` for `hosts redirect: SNI …` lines with `requests 1` (or more) and non-zero bytes in **and** out; and **Settings → Assets → Asset proxy** should show non-zero asset traffic with `requests` no longer 0.
4. **Connection list.** In **Settings → Assets → Asset proxy**, the recent-connections list should show `assetdelivery.roblox.com` with a ✅ handshake, the request count and the byte totals.
5. **Clean off.** Settings → Assets → Asset proxy → **Remove redirect** (the button next to Enable once it is active). `/etc/hosts` should have no CREBLOX block, and `sudo lsof -iTCP:443 -sTCP:LISTEN` should show nothing after removing the redirect.
6. **System proxy and Launch with proxy** are untouched by this release; they still use the CONNECT listener.

### Notes

- The two zips were packaged on a Linux host, so the **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real macOS runner.
- Checks run for this change: `cargo check --locked --target x86_64-apple-darwin` (clean, with the direct backend compiled) and the whole `vm-tests/tests/netproxy.rs` suite (30/30), including two new tests — a raw TLS connection with SNI to the backend (no CONNECT) that reaches a local TLS upstream, returns its body and records SNI/handshake/requests/bytes, and a refusal test proving no certificate is issued for a name the block never points at. Two stale tests were repaired so the suite compiles again (a missing `asset_id` argument and the test dialer's loopback fallback).
- **Not verified:** the real 443 relay hop, Roblox's own ClientHello, the self-test against the live asset host, and the actual textures — none of that can run without a Mac. Layout did not change, so the screenshot suite was not run. Windows build not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
