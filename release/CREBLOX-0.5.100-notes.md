## Quick update (existing installs)

- **CREBLOX-0.5.100-update.zip** — 706049 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.100-update.zip — SHA-256 `fb86481055ef06a73931a54f7906ac046b7c09eb4eda392476aa59f29ab7195d`

## Full build (fresh installs)

- **CREBLOX-0.5.100-full.zip** — 1053407 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.100-full.zip — SHA-256 `2142b31248d1b157e6ebb556ba756d8bdc838086bcd59bab1d9ea8a2f4cd7323`

### Added

- **Launcher shortcuts** in Settings → Extras: create a named `.app` or `.command` that opens **CREBLOX**, **Roblox**, or one game by place ID.
- A `.app` takes any PNG, JPEG or ICNS image as its icon, converted locally with `sips`/`iconutil`; a `.command` is a plain script and Finder shows the Terminal icon for it.
- Choose the destination folder. Existing files are never overwritten (`Game.app`, then `Game 2.app`), and a folder inside any `.app` bundle is refused, so `Roblox.app` and `CREBLOX.app` are never modified and their signatures stay valid.
- macOS only in this release; Windows remains paused.

### Checks

- `launcher_shortcuts`: 6 unit and 7 integration tests, covering names, unique destinations, plist contents, shell quoting, target commands and the app-bundle destination guard.
- `shots`: 4/4; the new Extras card was inspected at 900×700 and 1280×800 in dark and light.
- `cargo check --locked --target x86_64-apple-darwin --all-targets` and `RUSTFLAGS="-D warnings" cargo check --locked --target x86_64-pc-windows-gnu` passed.
- The icon conversion and the native file pickers need a macOS session and were not exercised in this sandbox. The pure builders they depend on are tested.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes, so treat them as not link-verified. The prebuilt app attached to this release is built and linked by the macOS release job, and the in-app macOS update installs that prebuilt app.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
