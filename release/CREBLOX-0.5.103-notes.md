## Quick update (existing installs)

- **CREBLOX-0.5.103-update.zip** — 770157 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.103-update.zip — SHA-256 `e402f480f0a611524bb8e5c74131bb515b6450424677f6964b3e158919d6ddd3`

## Full build (fresh installs)

- **CREBLOX-0.5.103-full.zip** — 1119454 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.103-full.zip — SHA-256 `7400d47902844739c3dc061a2f24893c20ba7cf4c514f0840a0a2e834e00adf9`

### Added

- **Settings → Assets → Asset proxy** — the first card in the Assets section, above **Roblox bundle safety**. The master switch is off by default; while it is off there is no listener, no proxy thread and no open socket.
- **Two routing methods**, selectable on the card. **Launch with proxy (recommended)** is the default and mirrors what Fleasion v2.4 does on macOS: Roblox is launched with `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` (and the lowercase spellings) plus `NO_PROXY=localhost,127.0.0.1,::1`, aimed at `127.0.0.1:58444`. Nothing on the Mac changes, so there is nothing to restore. If this macOS build refuses `open --env`, the player binary is started directly instead so it still inherits the variables. **System proxy** is the fallback: CREBLOX points every enabled network service at the listener with `networksetup`, only while Roblox launches or runs.
- **Network safety**: before the first system-proxy change the previous values of every service are written to `~/Library/Application Support/CREBLOX/asset-proxy/system-proxy-restore.json`, and restored on Roblox exit, on disable, on quit, at the next start after a crash, and by a watchdog if the listener stops answering. **Repair network settings** restores them on demand and also clears a dead loopback proxy left behind by another tool.
- **Per-machine certificate**: a root (`CREBLOX Asset Proxy CA`) is generated in `~/Library/Application Support/CREBLOX/asset-proxy/` with its key at mode 0600, and a leaf is issued on demand for each Roblox host. Trusting it warns first, then asks for the administrator password and adds the root to the System keychain trusted for SSL only. **Remove certificate** runs on request and when the proxy is turned off; if macOS keeps trusting it, the card says so.
- **Diagnostics card**: listener state, routing method, system-proxy state, certificate state, requests seen (intercepted / tunnelled / blocked), the last error, **Test connection**, **Copy diagnostics** (a redacted report: no addresses, no query strings, no tokens) and the "no Roblox traffic seen yet" line until a launch reaches the listener.
- **Scope**: only Roblox asset and telemetry hosts are decrypted, and this release only passes them through and counts them. Every other `CONNECT` is a blind tunnel. The upstream TLS handshake is completed before anything is decrypted; if it fails (pin, corporate proxy, unexpected protocol) the connection is tunnelled once with no retry and no downgrade.

### Changed

- Launching Roblox now passes the routing variables for that one process, in both the macOS and non-macOS launch paths.
- `settings.json` gains six `proxy_*` fields, all off by default; existing files load unchanged.
- README §2.8e documents the feature; `memory.md` §12 records the approved Phase 4 policy and the release split.

### Routing: what was reused from Fleasion and what was rejected

- Fleasion v2.4's macOS default is a loopback proxy plus proxy environment variables on launch (its older hosts-file mode is legacy). CREBLOX uses the same method on port **58444** so both can run side by side; its system-proxy mode is the fallback.
- A hosts-file redirect was deliberately **not** offered: it needs port 443 and administrator rights, and a bad entry can leave the Mac without HTTPS.

### Needs testing on a real Mac

- **`open --env` on 10.15.7**: whether the flag is accepted. The direct-spawn fallback exists for the case it is not, but neither path could be run on Catalina here.
- **Whether Roblox honours the proxy variables at all.** The diagnostics card is the test: launch a game with the proxy on and check that requests are counted. If it says "no Roblox traffic seen yet", switch Routing to **System proxy** and try again.
- **TLS interception**: whether Roblox trusts a root added to the System keychain. If the game pins its certificates, connections are tunnelled by design and the intercepted count stays at 0 — that is a limitation, not a hang.
- **The administrator prompt** and `security add-trusted-cert … -p ssl` on Catalina, and the "still trusted" message if removal is refused.
- **System proxy mode** on Wi-Fi and Ethernet: apply, launch, quit Roblox and confirm the previous settings return; then quit CREBLOX mid-session and confirm the next start restores them. `networksetup` was only exercised against a fake backend.
- **Repair network settings** against a real dead loopback proxy.
- The card was rendered from the layout fixture in both themes at 900x700, 1280x800 and 1440x900, not from a live macOS window.

### Not in this release

No telemetry blocking, no capture list, no replace or strip rules yet; those are the next releases. 0.5.103 does not modify `Roblox.app` at all, and no certificate is trusted until you ask for it.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes, so treat them as not link-verified. The prebuilt app attached to this release is built and linked by the macOS release job, and the in-app macOS update installs that prebuilt app. The 16 loopback tests for this feature ran in the VM (`cargo test --manifest-path vm-tests/Cargo.toml --test netproxy`).

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
