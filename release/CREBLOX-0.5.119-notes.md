## Quick update (existing installs)

- **CREBLOX-0.5.119-update.zip** — 848838 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.119-update.zip — SHA-256 `80c17075b10c05930310fe0b14a3f67f45e7cedb7ba95295ace62b4341cee7f7`

## Full build (fresh installs)

- **CREBLOX-0.5.119-full.zip** — 1211645 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.119-full.zip — SHA-256 `d214e27ecfaa1a7cc223264f1dcc979b9ebe00aca513646b5aa5fee1d7cb6ae9`

### Changed — the hosts redirect names one verified host

0.5.118 redirected three asset hosts at once. Only `assetdelivery.roblox.com` was proven end to end, so one of the other two failing would have looked like the redirect failing. The block now names one host.

- **One host list.** `src/helper/hosts.rs::HOSTS` is the only place a host is named, and it holds just `assetdelivery.roblox.com`. `fts.rbxcdn.com` and `contentdelivery.roblox.com` stay out until each is tested on a real Mac — adding one later is one line, because the block (`hosts::block`), the upstream capture (`redirect::enable`), the relay target and the diagnostics all read the list.
- **Only verified names get through.** The direct backend still refuses any SNI outside `rules::intercepts`, so a host that is not in the block never gets a certificate.
- **The card follows the list.** The redirect line reads `active — 1 host points at this Mac` (it pluralizes), and the Hosts redirect description and its confirmation box name the hosts from `HOSTS` instead of a hardcoded three. The helper's install message does the same.

### Diagnostics — per host, does traffic actually flow?

**Settings → Assets → Asset proxy → Copy diagnostics** now prints one `Hosts redirect flow:` line for each redirected host:

```
Hosts redirect flow (from the recorded connections):
  assetdelivery.roblox.com — 2 connection(s), 2 handshake(s) ok, 3 request(s), 812 bytes in / 4096 bytes out — bytes flow
```

`bytes flow` appears only when a handshake completed **and** requests > 0 **and** bytes went back out. Otherwise the line names the missing step: `no handshake completed`, `TLS completed but no request arrived`, `requests arrived but no bytes went back out`, or `no connection recorded since the proxy started`. The counts come from the same recorded connections shown below it, so the flow line and the connection list always agree.

### Needs testing on a real Mac

1. **Update, then enable.** Settings → Updates → update to 0.5.119. Open **Settings → Assets → Asset proxy → Routing**, choose **Hosts redirect**, then press **Enable hosts redirect...** (one administrator prompt). The card should now read `active — 1 host points at this Mac`, and `cat /etc/hosts` should show exactly one `127.0.0.1 assetdelivery.roblox.com` line inside the CREBLOX markers, with no `fts.rbxcdn.com` or `contentdelivery.roblox.com`.
2. **Run the self-test.** With the redirect active, press **Copy diagnostics** in **Settings → Assets → Asset proxy**. `Hosts redirect self-test:` should read `passed — TLSv1_2, ALPN http/1.1, HTTP 4xx, … bytes`; if it says `failed`, the text after the dash is the exact error.
3. **Read the flow line after playing.** Launch a game, let it load, then press **Copy diagnostics** again. `Hosts redirect flow: assetdelivery.roblox.com` should say `bytes flow`, with `request(s)` > 0 and non-zero bytes in and out. That is the "this host works end to end" evidence this release is for. If it says `no connection recorded since the proxy started`, Roblox never asked for that host in this session; if it says `TLS completed but no request arrived`, paste the line here.
4. **Connection list.** The recent-connections list just below should show `assetdelivery.roblox.com` with a ✅ handshake and the same request/byte counts.
5. **Clean off.** Settings → Assets → Asset proxy → **Remove redirect**. `/etc/hosts` should have no CREBLOX block, and `sudo lsof -iTCP:443 -sTCP:LISTEN` should show nothing after removing it.
6. **System proxy and Launch with proxy** are untouched; they still use the CONNECT listener.

### Notes

- The two zips were packaged on a Linux host, so the **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real macOS runner.
- Checks run for this change: `cargo check --locked --target x86_64-apple-darwin --jobs 2` (clean), `vm-tests/tests/helper_hosts.rs` (8/8, now asserting the list is exactly `assetdelivery.roblox.com`, that the planted block names only it, and that the unverified asset hosts never appear), `helper_apply.rs` (7/7) and the full `netproxy.rs` suite (30/30).
- **Not verified:** the real `/etc/hosts` edit, Roblox's traffic to that host, and the flow counters with live connections — none of that can run without a Mac. The Settings strings changed but no layout did, so the screenshot suite was not run. Windows build not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
