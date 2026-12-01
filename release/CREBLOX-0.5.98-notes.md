## Quick update (existing installs)

- **CREBLOX-0.5.98-update.zip** — 694459 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.98-update.zip — SHA-256 `17f161f0cc9aafb6bec4f3305c6654fd848493745be80f5152ce94caada5ce45`

## Full build (fresh installs)

- **CREBLOX-0.5.98-full.zip** — 1040998 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.98-full.zip — SHA-256 `0b81be1f4316ee8e6cc93d30bb28331b07dbb8759b9ec471679d67d92e152d73`

### Added

- **Matchmaker**: a new **Best server** launch mode that lists the place's public servers, ranks them by ping with free seats breaking a tie, and joins the best one instead of whatever server Roblox assigns.
- Settings → Performance has a **Matchmaker** card: **Use the best server when I press Play** (off by default, so every Play stays a normal launch), a **preferred region** stored as a ping ceiling using the same latency bands as the server browser, and a **skipped servers** list with **Clear list**.
- **Join best server** on any game page runs the lookup on demand, and **Skip in Matchmaker** under a server row adds that server to the skip list - including the server you are already in.
- When no server qualifies, the launch falls back to a normal one and the status line says why, for example `No server qualified of 12 listed (9 full, 3 over 60 ms) - launching normally`.

Nothing is closed and nothing launches until a target server has been chosen, so a failed lookup or an empty room list never costs you the game you are in. A party host with members still coordinates one server for the whole party, as before.

The Matchmaker is a native Rust implementation inspired by Voidstrap (KloBraticc/Voidstrap, GPL-3.0); no Voidstrap code or binary ships in CREBLOX.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes, so treat them as not link-verified. The prebuilt app attached to this release is built and linked by the macOS release job, and the in-app macOS update installs that prebuilt app.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
