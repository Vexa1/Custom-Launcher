## Needs testing on a real Mac

This release changes the macOS proxy launch path, and this build VM has no Roblox client. **The
join itself has to be confirmed on a real Mac**, in both modes:

1. Proxy on, CA **not** in Roblox: the diagnostics say `Interception: pass-through`, and a game
   joins exactly like a normal launch.
2. Proxy on, **Add the CA to Roblox** completed: the same game joins, and diagnostics say
   `Interception: on`.
3. **Launch without proxy** under Play joins while the proxy stays on.

If a launch still opens the home page, `Copy diagnostics` now has the line needed:
`Launch: place <id> — <method> (proxy) — in-game: ... — closed: ...`, plus the passthrough reason.

## Quick update (existing installs)

- **CREBLOX-0.5.110-update.zip** — 792947 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.110-update.zip — SHA-256 `4fff37137a1a22be38f13ac9df0794c4af430aa5dec7aa7f6766848447d5fa6a`

## Full build (fresh installs)

- **CREBLOX-0.5.110-full.zip** — 1146641 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.110-full.zip — SHA-256 `88c8416a54f4272928336abfada0df669ce3a8dd29eac405dd1c9fa1c991c0c4`

### Fixed

- **A proxied launch joins the game again.** "Launch with proxy" used to try `open --env ... -a Roblox.app <uri>` and, when that macOS refused `--env`, fall back to starting `RobloxPlayer` directly with the `roblox-player:` URI as an argument. That skips LaunchServices' URI delivery: Roblox opened its main app/home page and never joined, and the watcher then closed it. The direct spawn is removed. A proxy launch now uses the **same single `open -a` URI handoff as a normal launch**, with `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, their lowercase forms, `NO_PROXY`/`no_proxy` and the launch CA bundle variables added through `open --env` when supported, or through a temporary `launchctl setenv` session environment that is restored right after `open` returns.
- **No more early close during a slow join.** The watcher and the companion do not close Roblox in the first 60 s of a proxied launch, and they also keep a CREBLOX Play whose player log has neither reached `Playing` nor returned `AppAfterPlay` (an unresolved session). Every close now writes its reason and the log state to `log.txt`.
- **Startup requests cannot be broken by interception.** `auth`, `login`, `www`, `apis`, `clientsettings*`, `games`, `users`, `avatar`, `thumbnails*` and the rest of Roblox's startup hosts are never decrypted, even while capture, replacements or telemetry blocking are on.
- **Fail open on any interception failure.** A failed upstream handshake, leaf issuance or server TLS setup now tunnels that connection instead of answering it with a proxy error, and never retries.

### Added

- **Passthrough mode.** While the CREBLOX CA is not in both of Roblox's CA files, nothing is decrypted: every `CONNECT` is a blind tunnel, so the launch behaves like a normal one. `Copy diagnostics` reports `Interception: pass-through — <reason>`.
- **Launch without proxy** on Game Details, under Play, whenever the proxy master switch is on. It applies to exactly one launch of that place (two-minute expiry); a normal Play clears a pending bypass, and Settings is untouched.
- **More diagnostics**: launch method, place id, whether the client reached the in-game state, why it was closed, and the interception mode with its reason. The URI, tickets, cookies and addresses are never recorded.

### Tests

- The loopback proxy suite now proves a startup host stays a blind tunnel while interception is ready, and that with no trusted CA an asset host's `CONNECT` is tunnelled byte-for-byte.
- A new launch-URI test reads the place id from a real `placelauncherurl` (encoded and plain) and returns 0 when absent.
- `scripts/verify.sh` passes, including the macOS and Windows `-D warnings` compile checks. The Game Details render with the new button was viewed at 1280x800.
