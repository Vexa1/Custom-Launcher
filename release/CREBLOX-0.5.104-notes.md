## Quick update (existing installs)

- **CREBLOX-0.5.104-update.zip** — 772693 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.104-update.zip — SHA-256 `407a1d27b235a4bac0bbbd81a0e9f669babe6fcda8f935c8e9056b5dc2078ea1`

## Full build (fresh installs)

- **CREBLOX-0.5.104-full.zip** — 1122409 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.104-full.zip — SHA-256 `1ca30f9ebda9c19d58470d54f8d4e47e1b656303f874254f92441093f992fdbe`

### Added

- **Settings → Assets → Traffic and capture** — a new card directly below **Asset proxy**, above **Roblox bundle safety**. Both of its switches are off by default and do nothing while the proxy is off.
- **Telemetry blocking**: requests to `ecsv2.roblox.com`, `telemetry.roblox.com`, `metrics.roblox.com`, `monitoring.roblox.com`, `tracing.roblox.com` and `events.roblox.com` are answered locally with an empty `403` before they reach the network. The card lists every host with its hit count for the session and shows the total blocked. Game traffic and asset downloads are untouched.
- **Capture list**: keeps the newest 300 responses in RAM for review. Each row shows the asset type, the asset id, the host, the path without its query and the size; PNG responses up to 4 MB and 8 megapixels also get a decoded thumbnail. Thumbnails share a fixed **48 MB** budget and are dropped oldest first, so the list cannot grow without a bound. Turning capture off clears the list.
- **Search and filter**: search by type, host or path, filter by asset type (textures, decals, meshes, animations, audio, other) and **Clear list** empties the store. A missing match says so instead of showing an empty card.
- **Optional disk cache**: off by default, writes captured asset files to `~/Library/Application Support/CREBLOX/asset-proxy/cache/`, capped at **256 MB** with **Clear disk cache**. Nothing is written when the switch is off.
- Nothing sensitive is captured: no cookies, tickets, tokens or request headers; paths are stored without their query strings.

### Changed

- Telemetry and capture switches apply to a **running** listener through a new `Reconfigure` action: no restart, no dropped connection and no certificate prompt when you flip them.
- The proxy card's description now says what the feature actually does (inspect, block, replace) instead of describing the first release only.
- README §2.8e documents both new controls; `memory.md` §12 records the release split and the live-switch rule.

### Needs testing on a real Mac

- **Telemetry blocking against real Roblox**: with the proxy on and a game running, confirm the blocked count rises and that the game still loads assets normally. The loopback test proves the local `403` and that the request never reaches the upstream, but Roblox's real telemetry hosts were not contacted from here.
- **The host list itself**: whether Roblox uses any telemetry host that is not on the list. If the count stays at 0 while a game runs, the diagnostics' intercepted count shows whether traffic reached the proxy at all.
- **Thumbnails**: whether the PNG decoder shows real textures on Catalina. The tile is drawn even when a preview could not be decoded; a decoded preview is only kept while its budget allows.
- **Disk cache**: that files appear under `asset-proxy/cache/` when enabled, that the folder stays under 256 MB in a long session, and that **Clear disk cache** removes them.
- **Live switches**: flip telemetry or capture while a game is connected; the change must apply without the listener restarting and without a certificate prompt.
- The new card was rendered from a layout fixture in both themes; the gallery sizes and the tall card artifact were checked, not a live macOS window.

### Not in this release

Replace and strip rules are next (0.5.105). Neither 0.5.103 nor 0.5.104 modifies `Roblox.app`, and no certificate is trusted until you ask for it.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes. The prebuilt app attached to this release is built and linked by the macOS release job. The proxy suite in the VM now has 17 loopback tests (`cargo test --manifest-path vm-tests/Cargo.toml --test netproxy`), including a live-switch test.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
