## Quick update (existing installs)

- **CREBLOX-0.5.111-update.zip** — 801105 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.111-update.zip — SHA-256 `9dea4dada647248bd65ab8499b04494c7a3ee4f197fde5b595006c5852adaf16`

## Full build (fresh installs)

- **CREBLOX-0.5.111-full.zip** — 1156684 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.111-full.zip — SHA-256 `12bd585f2aa634768259cb7c230052c34ef08aa2e707fafda6555e6d9b53a3a0`

### Fixed

- **Interception no longer dies with `peer closed connection without sending TLS close_notify`.** The leaf certificate the proxy presented repeated the authority's own name (`CN=CREBLOX Asset Proxy CA`), and the OpenSSL inside the Roblox client reads a depth-zero certificate whose subject equals its issuer as **self-signed** (error 18) — so the handshake verified against the CA and was then dropped. That is why 0.5.110 counted 110 intercepted connections and moved 0 bytes through them. Leaves are now named after the host (`CN=assetdelivery.roblox.com`, `O=CREBLOX`) with the authority as issuer, so the chain builds the way OpenSSL expects.
- Every key is now **RSA-2048** (root and leaves), instead of the ECDSA root 0.5.110 wrote.
- The client-facing listener is capped at **TLS 1.2** and offers **ALPN `http/1.1` only**, so the handshake cannot land on a hTLS 1.3 / h2 path the listener does not implement.
- The asset allowlist gained `contentdelivery.roblox.com` and an explicit `fts.rbxcdn.com` entry; every sign-in, `www`, `apis` and settings host stays a blind tunnel and still fails open.

### Added

- **Copy diagnostics now shows what interception actually did.** Two new blocks: a per-connection log of the last 20 connections (allowlisted host and SNI only — no addresses, URIs, query strings, cookies or bodies), each line carrying the handshake result with rustls' own error and alert, the TLS version, ALPN, requests served, the plaintext **bytes after the handshake** in each direction, and who closed first (`client` / `upstream` / `timeout` / `proxy`); and a **built-in self-test** that opens the listener with a rustls client trusting only this machine's root, handshakes and sends a real `GET /`, printing `Self-test: passed — HTTP 200 from assetdelivery.roblox.com over TLSv1_2, ALPN http/1.1, N bytes back`. Both reset when the proxy starts; the self-test runs off the UI thread, so turning the proxy on never waits on the network.
- The CA root is now replaced cleanly on upgrade: the old root's keychain trust is dropped before the new one is written, trusting the new certificate removes any CREBLOX certificate already in the keychain, and a CREBLOX block written into Roblox's own CA files for an older root is replaced rather than reported as already present. There is always exactly one CREBLOX block per Roblox CA file.
- `proxy_tls_max` in `settings.json` raises the interception ceiling to `1.3` if a future Roblox build ever needs it; Copy diagnostics prints the value in force.

### Needs testing on a real Mac

- **The one that matters:** launch a game with the proxy on and check Copy diagnostics for connections with `handshake=ok` and non-zero `in=`/`out=` — that is the proof this release is about. 0.5.110 would show `handshake=` with a failing alert or an empty byte count.
- Expect **one new keychain approval** after updating, because the root was regenerated (RSA-2048, metadata version 2). Settings → Assets must say *Trusted* only after you approve it.
- **Add the CA to Roblox again:** Settings → Assets → **Asset proxy** card → **Trust CA in Roblox** section → press **Trust CA in Roblox…**, then **Add the CA to Roblox** in the panel that appears. Both buttons are greyed out while Roblox is running — quit Roblox first with CREBLOX → Close Roblox. This writes into `/Applications/Roblox.app` and re-signs it, so keep the pristine backup it makes.
- The self-test line in Copy diagnostics should read `passed — HTTP 200 … over TLSv1_2, ALPN http/1.1`; if it says `failed`, the text names the exact stage that broke.
- Reproduce the certificate check from Terminal, with CREBLOX open and the proxy on:

  ```bash
  curl -v --proxytunnel -x http://127.0.0.1:58444 --cacert ~/Library/Application\ Support/CREBLOX/asset-proxy/creblox-proxy-ca.pem https://assetdelivery.roblox.com/
  ```

  Expected after the fix: 'SSL certificate verify ok' and an HTTP status line. Before the fix it printed 'self-signed certificate (18)'. Run it with the proxy on and CREBLOX open.

### Notes

- The two source archives were packaged on a Linux host, so their **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); every macOS target was compile-checked instead, and the published **macOS prebuilt** asset is built by CI on a real macOS runner — that is the one the updater installs first.
- Checks run for this release: 27 proxy/certificate tests plus the stub-drift test on loopback, `cargo check --locked --target x86_64-apple-darwin --all-targets`, and the packaging gate. The UI screenshot suite was **not** re-run (no page layout changed); the Windows build was not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
