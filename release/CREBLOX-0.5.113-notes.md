## Quick update (existing installs)

- **CREBLOX-0.5.113-update.zip** — 814226 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.113-update.zip — SHA-256 `cf487e425371a6809d3c8483aa84520f09c02908237ac542f386070b5e8ba415`

## Full build (fresh installs)

- **CREBLOX-0.5.113-full.zip** — 1171697 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.113-full.zip — SHA-256 `57c6d199fbf4a84e6367eefe0d6201e5e06864746b3709ba7e4aa755dbf90af7`

### Added

- **The privileged helper's install, removal and control channel** — *Settings → Assets → Asset proxy → the **Asset proxy** card → **Hosts redirect helper**, just above **Diagnostics***. **Install helper...** opens a warning panel that lists exactly what root buys (edit `/etc/hosts`, listen on port 443), and **Install helper** then triggers macOS's own **administrator prompt**. One prompt runs one script: the running binary is copied to `/Library/PrivilegedHelperTools/com.creblox.helper`, a launchd job is written to `/Library/LaunchDaemons/com.creblox.helper.plist`, and it is loaded with `launchctl load -w` — the Catalina spelling, not the macOS 11 `bootstrap` command.
- **What the helper accepts:** `ping`, `status`, and **stubbed** `hosts add/remove` and `relay start/stop`. The stubs answer `stubbed — … nothing was changed`. **This release does not edit `/etc/hosts` and does not bind port 443.**
- **Who may talk to it:** one unix socket at `/var/run/com.creblox.helper.sock`, created mode `0600` before it accepts anything, and every connection is checked against the installing user's uid with the kernel's peer credential. Another account gets `denied`. There is no TCP socket, so the helper cannot be reached from another machine.
- **Remove helper** — beside it. One admin prompt unloads the job and deletes the plist, the binary and the socket, and the card then verifies all three paths and names any survivor.
- **Helper state** in the card (*not installed* / *running, helper <version>* / *installed, not answering — <reason>* / *unavailable — <reason>*), and **Copy diagnostics** now prints `Helper:` and `Helper version:`.
- **Zero cost when it is not installed:** two path checks per status refresh; the socket is only contacted when both install paths exist, and that runs on the status worker, never on the UI thread.

### Needs testing on a real Mac

- **Install:** *Settings → Assets → Asset proxy → Install helper... → Install helper*. macOS should ask for the administrator password once. Afterwards the card must read `running, helper 0.5.113`, `launchctl list | grep com.creblox.helper` should show the job, and `ls -l /Library/PrivilegedHelperTools/com.creblox.helper /Library/LaunchDaemons/com.creblox.helper.plist /var/run/com.creblox.helper.sock` should show root ownership with `0600` on the socket.
- **Nothing changed yet:** compare `sudo dscacheutil -q host`/`cat /etc/hosts` before and after, and `sudo lsof -iTCP:443 -sTCP:LISTEN` — there must be no new listener. This build must not touch either.
- **Copy diagnostics** should show `Helper: running, helper 0.5.113` and the same version on the `Helper version:` line.
- **Survives a login/restart** (`RunAtLoad`/`KeepAlive`), and still answers after the app is closed and reopened.
- **Remove:** *Settings → Assets → Asset proxy → Remove helper*. The card must go back to `not installed`, the job must disappear from `launchctl list`, and all three paths must be gone. Cancelling the password prompt must leave everything as it was and say so.
- **A different account** (or a `sudo` shell as another uid) must be refused with `denied` — this is the one check that is hard to do from the app itself; `sudo -u nobody /usr/bin/true` plus a manual socket client is enough.
- **Still open:** this does not fix `requests=0`. It is the plumbing the Hosts redirect needs next.

### Notes

- The two source archives were packaged on a Linux host, so their **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); every macOS target was compile-checked, and the published **macOS prebuilt** asset is built by CI on a real macOS runner.
- Checks run for this release: 5 new helper-protocol tests (routing, stubs, unknown commands, the uid check on a socket pair, and the socket's `0600` mode with a real filesystem client), 28 proxy/certificate tests, 2 cache move/restore tests, 18 Roblox-bundle tests and the stub-drift test on loopback, plus `cargo check --locked --target x86_64-apple-darwin --all-targets` and the packaging gate. **Not verified:** launchd, the administrator prompt and the daemon running as root cannot be exercised in this VM. The UI screenshot suite was **not** re-run, so the new card rows were not looked at. The Windows build was not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
