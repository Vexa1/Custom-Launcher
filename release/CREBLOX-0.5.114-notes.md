## Quick update (existing installs)

- **CREBLOX-0.5.114-update.zip** — 829128 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.114-update.zip — SHA-256 `57fe335b182bbee3675a28377b34b6e41755c5d3dd5bbaa33fbe63475d66688a`

## Full build (fresh installs)

- **CREBLOX-0.5.114-full.zip** — 1188093 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.114-full.zip — SHA-256 `2c85dff15a877a2e6927de0f26e6ba9aef0a8eb16171d6ba6401e97479bb65f2`

### Added — the `/etc/hosts` redirect, with recovery built first

*Settings → Assets → Asset proxy → **Hosts redirect** (under **Hosts redirect helper**)*: **Enable hosts redirect...**, **Remove redirect**, **Repair hosts file**, and a **Redirect:** state line.

The block is one marked pair of comment lines around three lines — `assetdelivery.roblox.com`, `fts.rbxcdn.com`, `contentdelivery.roblox.com` pointing at `127.0.0.1`. No other line is rewritten, startup/auth/login hosts are never in it, and the write is a temp file renamed over the original so a crash mid-write leaves the old file intact.

Enabling does five things in this order, and any step that cannot finish leaves the file untouched:

1. the proxy must be listening;
2. the three real addresses are resolved **before** the block exists (afterwards those names answer `127.0.0.1`, so a lazy lookup would dial the proxy itself), the pick prefers a global IPv4, accepts a global IPv6, and never takes loopback/link-local/unspecified — WARP and VPN clients differ; the addresses become the listener's next hop and are **never printed** anywhere;
3. the relay must answer on `127.0.0.1:443`, because a redirect with nothing there turns every asset request into a failure;
4. a copy of `/etc/hosts` is saved to `asset-proxy/hosts-backup/hosts` in CREBLOX's data folder, once, before the first edit, and read back to prove it;
5. the helper plants the block, and then **the app reads the file itself** — the helper saying so is not success.

**Every way back out:** Remove redirect; turning the master switch off (before the listener stops); Roblox exiting (three quiet checks, about six seconds); CREBLOX quitting (before the listener closes); a CREBLOX crash (the helper's watchdog, twelve seconds without the app's heartbeat); the next start (a block pointing at a port nothing answers is removed, with a line in the card, and `stale` if the helper is not running); and the relay or listener stopping (removed immediately).

**Repair hosts file** restores the saved copy after one administrator prompt and compares the file with it byte for byte — a restore that did not take is an error, not a success message.

**States:** `active — 3 hosts point at this Mac`, `removed`, `stale — the relay on 127.0.0.1:443 is not answering`, `damaged — <reason>`. Copy diagnostics prints the state, the hosts inside the block and the saved-copy path.

### Read this before testing

**The relay on port 443 does not exist yet.** That is the next step, and it means **Enable hosts redirect refuses in this build**, by design: with nothing answering 443, planting the block would break asset loading. Nothing in this release has edited `/etc/hosts`, and no real edit will happen without your go-ahead. The refusal says exactly why and changes nothing, so you can prove the safety path first.

### Needs testing on a real Mac

- Open *Settings → Assets → Asset proxy*, find **Hosts redirect**: the state line must read `removed — the file has no CREBLOX block`, and `cat /etc/hosts` must have no CREBLOX lines.
- With the helper installed, **Enable hosts redirect... → Enable redirect** must refuse (no relay on 443) with a sentence and change nothing — confirm `cat /etc/hosts` and the card are both unchanged.
- **Repair hosts file** with no saved copy and no block must say there is nothing to repair; with the helper stopped it must say the helper is not answering instead of pretending.
- **Copy diagnostics** should show `Hosts redirect: removed …`, `Hosts redirect hosts: none`, `Hosts redirect saved copy: none`.
- If a CREBLOX block ever exists from another build: start CREBLOX and it must be removed at startup (helper running), or the card must say `stale`/`damaged` and Repair must be usable.
- Still to come with the relay: the redirect can only be exercised once something answers `127.0.0.1:443`.

### Notes

- The two source archives were packaged on a Linux host, so their **x86_64 Catalina link was not verified** here (`CREBLOX_SKIP_LINK_GATE=1`); the published **macOS prebuilt** is built by CI on a real macOS runner.
- Checks run: `vm-tests` hosts-file tests (8) and file-edit tests (7) against temp files — byte-for-byte preservation of every unrelated line, duplicate folding, a half-written block refused without touching the file, crash recovery against the saved copy, atomic write with the mode restored, stale detection — plus the 5 helper-protocol tests, 5 resolver unit tests, the lib suite (102), and `cargo check --locked --target x86_64-apple-darwin --all-targets`. **Not verified:** the launchd daemon, the administrator prompt, the watchdog's real timing, the keeper's Roblox-exit trigger and a real `/etc/hosts` edit need a Mac; the UI screenshot suite was not re-run, so the new rows were not looked at; the Windows build was not run (Windows is paused).

Install the full build with **Build CREBLOX.command**; updating with **Update CREBLOX.command** or Settings → Updates keeps your settings, logins, playtime and FastFlags — user data in `~/Library/Application Support/CREBLOX` is never touched.
