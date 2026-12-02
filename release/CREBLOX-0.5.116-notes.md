## Quick update (existing installs)

- **CREBLOX-0.5.116-update.zip** — 838798 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.116-update.zip — SHA-256 `a7769705350d51989ea459541d128bb586ef19e337d2b9a60f554942e62c8262`

## Full build (fresh installs)

- **CREBLOX-0.5.116-full.zip** — 1199311 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.116-full.zip — SHA-256 `bf9316919972c2060705906f3fe35fe3c665b72bc7514555057b2f285e7d4da9`

### Fixed — a crashed app no longer leaves 443 open

- **The helper's watchdog stops the relay.** While a hosts block is planted the app pings the helper every two seconds; twelve silent seconds mean a quit, a crash or a `kill -9`. The helper takes the block out **and** stops the relay, so nothing is left answering on `127.0.0.1:443`. The relay sits in a slot shared by the `relay stop` command and the watchdog, so either path closes the same listener, and the watchdog keeps ticking until `/etc/hosts` reads back without the block.

### Fixed — an updated app replaces an old helper

- **A protocol mismatch is now a fix, not a refusal.** Updating the app does not update the root copy in `/Library/PrivilegedHelperTools`, so the old helper kept answering in protocol 1 — which every command is refused for — and the redirect could not be enabled. The helper state now reads `outdated — helper <version> speaks protocol <n> … reinstall it`, and **Enable hosts redirect** replaces the old binary with this build's own through the same one administrator prompt, verifies it answers on protocol 2, and only then plants the block. Settings → Assets also offers **Reinstall helper...**, and Enable is available while the helper is outdated.
- The quit path and the crash watchdog never install anything: no administrator prompt with nothing left to do behind it. If the replacement prompt is cancelled, the message says nothing was changed.

### Needs testing on a real Mac

1. **Upgrade path:** install 0.5.115 first, then update to 0.5.116 and open *Settings → Assets → Asset proxy*. The helper line should read `outdated — helper 0.5.115 speaks protocol 1 … reinstall it` (not "not answering"), and the button should say **Reinstall helper...**. Press **Enable hosts redirect** (or Reinstall helper) → one administrator prompt → the helper line reads `running, helper 0.5.116`, and the redirect activates.
2. **Cancelled prompt:** press Reinstall helper and cancel the macOS prompt. Nothing changes: no block, no new helper, and the message says the prompt was cancelled.
3. **Crash path:** with the redirect active and a game launched, `kill -9` CREBLOX. Within about 12 seconds:
   - `grep CREBLOX /etc/hosts` → no block;
   - `sudo lsof -iTCP:443 -sTCP:LISTEN` → **nothing** (this is the fix; 0.5.115 left the helper listening);
   - `launchctl list | grep com.creblox.helper` → still listed (the helper stays; only the block and relay go).
4. **Normal quit still clean:** quit Roblox, then CREBLOX — block gone and 443 closed, with no administrator prompt.
5. **No early watchdog fire:** leave CREBLOX idle with the redirect on for over a minute — the block and relay must stay (the heartbeat is the app's own pings, not Roblox traffic).
6. **Redirect still works:** launch a game in Hosts redirect mode. The card reads `active — 3 hosts point at this Mac`, Copy diagnostics shows the routing mode and non-zero asset (and gamejoin) traffic, and capture rows still carry `asset #id`.
7. Replace and strip rules are still the next step; this release only hardens the crash path and the upgrade path.

### Notes

- The two source archives were packaged on a Linux host, so their **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real macOS runner.
- Checks run for this change: `cargo check --locked --target x86_64-apple-darwin` (clean), the new `vm-tests/tests/helper_watchdog.rs` (1: the stand-down removes the block and stops a port-0 relay, and is idempotent), and `vm-tests/tests/helper_control.rs` (6, including the protocol-mismatch state). The relay, hosts-file and file-edit suites are unchanged from 0.5.115. **Not verified:** the 12-second watchdog on a real helper, the launchd reload after a reinstall, the administrator prompt, and the Settings rows (the screenshot suite was not re-run). Windows build not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
