## Quick update (existing installs)

- **CREBLOX-0.5.106-update.zip** — 775368 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.106-update.zip — SHA-256 `acbd0efaa9ea083086649e3e91fe6b60a582baa3b5205b7ee53628efd14b282b`

## Full build (fresh installs)

- **CREBLOX-0.5.106-full.zip** — 1125744 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.106-full.zip — SHA-256 `b07b7c07b9ef340978f4893cc2b90611885eb8f178d8b49f73175f2c7345bcc6`

### Added

- **Fleasion coexistence**: while Fleasion is running, CREBLOX leaves Roblox's routing to it. Launching a game says so instead of starting a second listener, and if CREBLOX had changed the system proxy it puts every previous value back the moment Fleasion appears — so the two are never both in effect. When Fleasion quits, the next launch uses CREBLOX's routing again, and the card states which state it is in.
- The diagnostics count now includes assets replaced and stripped, not only intercepted, tunnelled and blocked.

### Changed

- The certificate and system-proxy checks (`security`, `networksetup`, `pgrep`) now run at most every **10 s** while the Assets card is open, instead of every refresh. Live counts still update every 1.5 s; only the child-process checks are throttled.
- README §2.8e and `memory.md` §12 record the Fleasion behaviour and the reason CREBLOX steps aside rather than chaining two intercepting proxies.

### Needs testing on a real Mac

- **Fleasion running**: start Fleasion, then launch Roblox from CREBLOX. The game must launch without CREBLOX starting its listener or changing anything, and the card must say Fleasion is running.
- **The restore path**: with Routing set to **System proxy**, get CREBLOX to change the proxy, then start Fleasion and confirm the original network settings come back. This uses the same `networksetup` restore that was only exercised against a fake backend.
- **After Fleasion quits**: launch again and confirm CREBLOX routes Roblox as before, with the notice gone.
- **Idle cost**: leave the Assets section open and confirm the machine stays quiet — the child-process checks now run every 10 s, not every 1.5 s.
- The card changes were rendered from layout fixtures, not from a live macOS window.

### This completes the asset-proxy series

0.5.103 routing, certificate, watchdog and diagnostics; 0.5.104 telemetry blocking and the capture list; 0.5.105 replace and strip; 0.5.106 Fleasion coexistence and polish. Every control lives in **Settings → Assets**: **Asset proxy**, **Traffic and capture** and **Replacements and strips**, above **Roblox bundle safety**. No release in the series modifies `Roblox.app`, and no certificate is trusted until you ask for it.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes. The prebuilt app attached to this release is built and linked by the macOS release job. The VM suite is green: 17 proxy loopback tests, the full gallery (6 screenshot tests) and the stub-drift check.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
