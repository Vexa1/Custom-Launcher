## Quick update (existing installs)

- **CREBLOX-0.5.120-update.zip** — 862566 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.120-update.zip — SHA-256 `b2b4e9af5f3e565c35a4da987e1d35c25e4fa83967db4db14586cff52c01ab7c`

## Full build (fresh installs)

- **CREBLOX-0.5.120-full.zip** — 1226627 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.120-full.zip — SHA-256 `738728e2c88bab52aa7e3e9c9409b353947621e6d8e207e35ba3d377615784d8`

### Changed — a failed intercept now falls back instead of removing assets

- **The real address is confirmed before the block is written.** `redirect::enable` resolves the hosts first, then re-resolves each one with a direct A query to `1.1.1.1` (falling back to `8.8.8.8`) over UDP, never through the file being edited. A loopback or link-local answer is refused; if neither resolver answers, the redirect does not start and `/etc/hosts` is untouched. The confirmed address is cached and handed to the root relay.
- **The relay can splice a host straight to the real address.** It reads the ClientHello far enough to take the SNI, forwards those bytes unchanged, and sends the connection to the proxy as before. When the proxy reports that it could not serve that host (no leaf, refused or failed TLS, upstream error, timeout), the host is marked for **60 seconds** and its new connections are spliced raw to `<real ip>:443` — no TLS termination, no interception — so Roblox still gets the asset. After 60 seconds the proxy is tried again.
- **Enabling probes every redirected host through the relay.** If a probe fails, that host is removed from the block (the helper only accepts verified names), the system DNS cache is flushed (`dscacheutil -flushcache`, `HUP mDNSResponder`), and the reason stays visible as `Last redirect check:` in the card and `Hosts redirect probe:` in Copy diagnostics. If no host passes, the block is removed, DNS is flushed, the relay and backend stop, and enabling reports why.
- **The block comes out on every exit.** Repair hosts file, quitting CREBLOX, the helper's heartbeat watchdog, and now the helper's own SIGTERM/SIGINT all remove it; the relay closes 443 with it.

### Replaces the helper once

The helper control protocol is now version 3 (relay routes, per-host failure, DNS flush). An older installed helper is replaced automatically the first time the redirect is enabled, so **one administrator prompt may appear again**.

### Needs testing on a real Mac

1. **Update.** Settings → Updates → update to 0.5.120, then reopen CREBLOX.
2. **Enable.** **Settings → Assets → Asset proxy → Hosts redirect** (under **Hosts redirect helper**) → **Enable hosts redirect...**. Accept the administrator prompt if it appears (the helper is replaced once). The card should read `Redirect: active — 1 host points at this Mac`, followed by a new `Last redirect check: All 1 redirected host(s) answered through the relay: assetdelivery.roblox.com — TLS … HTTP … .`
3. **Check the file.** `cat /etc/hosts` shows exactly one `127.0.0.1 assetdelivery.roblox.com` line inside the CREBLOX markers.
4. **Play, then read the report.** Launch a game, let assets load, then press **Copy diagnostics** (same card). `Hosts redirect probe:` repeats the probe result, and the per-host flow line should say `bytes flow`. If any `log.txt` line begins `hosts redirect: … could not be served here; its next connections bypass to the real address for 60 seconds`, assets should still load — that is the fallback doing its job — and that line is the one to paste back here.
5. **Clean off.** **Remove redirect**, then `sudo lsof -iTCP:443 -sTCP:LISTEN` should show nothing, and `/etc/hosts` should have no CREBLOX block. Also try quitting CREBLOX and stopping the helper (`sudo launchctl bootout system/com.creblox.helper` or `killall com.creblox.helper`): the block must be gone afterwards.

### Notes

- The two zips were packaged on a Linux host, so the **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real macOS runner.
- Checks run for this change: `cargo check --locked --target x86_64-apple-darwin --jobs 2` (clean); `vm-tests` `helper_control` 9/9, `helper_relay` 7/7 (raw splice only for a marked host with a recorded address; every other connection still reaches the proxy), `helper_hosts` 9/9, `helper_apply` 7/7, `netproxy` 30/30, and 27 module unit tests including the new ClientHello and DNS parsers.
- Not verified here: the real `/etc/hosts` edit, live DNS answers, the 60-second bypass, and the probe/quarantine against Roblox's own traffic.
