## Quick update (existing installs)

- **CREBLOX-0.5.117-update.zip** — 842680 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.117-update.zip — SHA-256 `437e12330e6cd350bf9c88d7bf8d3ab568d1256c4ce0a80e4aaa1a19cbbe89af`

## Full build (fresh installs)

- **CREBLOX-0.5.117-full.zip** — 1204007 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.117-full.zip — SHA-256 `f57d8427429e066d3b2adf520c0ac441c3293f59931e0346dd9fe4a12a17f11d`

### Fixed — the helper socket now belongs to your user

The launchd helper binds `/var/run/com.creblox.helper.sock` as root, so 0.5.115 left it `srw------- root`. Your account could not connect at all: every Hosts-redirect action failed with `Permission denied (os error 13)` while the card said "installed, not answering" and `launchctl` showed a healthy pid.

- **Install records your uid.** `helper::install` takes `getuid()` from the CREBLOX process — the real user, never root (it refuses to install from a root session) — and writes it into the launchd job's `CREBLOX_HELPER_UID`.
- **The daemon hands the socket over.** After binding, the helper calls `chown(2)` to that uid and sets mode `0600` (Catalina-safe calls, group unchanged), after checking `/var/run` is traversable by other accounts. If it cannot, it refuses to start instead of advertising a socket nobody can reach.
- **Every connection checks the peer.** `LOCAL_PEERCRED` must report the recorded uid or root. Anyone else gets `denied`, and a line with the refused uid and the reason is appended to `/var/log/com.creblox.helper.log` (0644; no request, no address, no cookie).
- **Install replaces cleanly.** `launchctl unload -w`, then `launchctl remove` (both Catalina-era spellings), then the old plist, binary and socket are deleted **before** the new copy is written and loaded, so a loaded job cannot keep the old binary or its root-owned socket.
- **Remove is complete.** Remove helper does the same and then verifies the files are gone *and* that launchd no longer lists `com.creblox.helper`, so a stale or unresponsive helper still goes away.

### Diagnostics you can act on

Settings → Assets → Asset proxy → **Hosts redirect helper** now shows the helper state, the socket path with its owner uid and mode, the uid recorded in the launchd job, the version and protocol, whether launchd has the process (with its pid), and the exact connect error. **Copy diagnostics** prints the same fields plus the helper log path. The card no longer calls hosts/relay commands "stubbed" — they are real in this build.

The **Hosts redirect** radio refuses to switch when the helper is not answering and puts the reason in the status bar instead of letting the next launch fail.

### Needs testing on a real Mac

1. **Update once, then reinstall the helper.** Settings → Updates → update to 0.5.117. The helper from 0.5.116 keeps its root-owned socket and cannot repair itself, so open **Settings → Assets → Asset proxy → Hosts redirect helper** and press **Install helper...** once (one administrator prompt). The line should change from `installed, not answering — could not reach the helper socket: Permission denied (os error 13)` to `running, helper 0.5.117`.
2. **Check the socket by hand.** `ls -l /var/run/com.creblox.helper.sock` → `srw------- 1 <your user> <group>` (owner is **you**, not root); the card's socket line reads `owner uid 501, mode 0600` and `Installed for uid 501`.
3. **Enable the redirect and play.** Settings → Assets → Asset proxy → Routing → **Hosts redirect**, then **Enable hosts redirect...**, then launch a game. The card reads `active — 3 hosts point at this Mac`, diagnostics show the routing mode and non-zero asset/gamejoin traffic.
4. **Radio refusal.** Press **Remove helper** (Settings → Assets → Asset proxy → Hosts redirect helper), then try to switch Routing to **Hosts redirect**: the radio must refuse and the status bar must say the helper is not installed, nothing changed. Copy diagnostics should show `Helper socket: … (owner uid unknown, mode unknown)`, `Helper process: not installed`, and the connect error.
5. **Clean replacement.** With the helper installed, press **Install helper...** again: one prompt, no duplicate job (`launchctl list | grep com.creblox.helper` shows one entry), and the redirect keeps working.
6. **Clean removal.** Quit the game, remove the redirect (Settings → Assets → Asset proxy → **Remove redirect**), then **Remove helper**. Expect: `/Library/LaunchDaemons/com.creblox.helper.plist`, `/Library/PrivilegedHelperTools/com.creblox.helper` and `/var/run/com.creblox.helper.sock` are gone, `launchctl list | grep com.creblox` prints nothing, and the card reads `Helper: not installed`.
7. **Crash path still holds** (from 0.5.116): with the redirect active, `kill -9` CREBLOX; within ~12 s `/etc/hosts` has no CREBLOX block and `sudo lsof -iTCP:443 -sTCP:LISTEN` shows nothing.
8. Replace and strip rules are still the next step; this release only fixes the helper's permission model.

### Notes

- The two source archives were packaged on a Linux host, so their **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real macOS runner.
- Checks run for this change: `cargo check --locked --target x86_64-apple-darwin` (clean), `vm-tests/tests/helper_control.rs` (8: socket owner and mode after `own_socket`, `/var/run` traversability on 0700 vs 0755, accept for the recorded uid, refusal for another uid, protocol mismatch), and `helper_watchdog` (1). **Not verified:** the launchd reload on a real Mac, the administrator prompt, the actual `/var/run` socket ownership, and the Settings rows (the screenshot suite was not re-run; no layout changed). Windows build not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
