## Quick update (existing installs)

- **CREBLOX-0.5.99-update.zip** — 698699 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.99-update.zip — SHA-256 `b06609b6aaece4060de85d2b03bf713ea4a01a051cc61aad1b06706f912e8c01`

## Full build (fresh installs)

- **CREBLOX-0.5.99-full.zip** — 1045619 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.99-full.zip — SHA-256 `a67ad76ff45e780e14d4acc51971261d2ab244989c09518eef4c276b4c02f648`

### Added

- **Process priority** in Settings → Performance: **Default**, **Above normal** or **High** makes CREBLOX ask the system to schedule the Roblox game process at that exact level (nice 0, -5 or -10).
- The choice applies to every Roblox process the launcher sees, including a second copy from multi-instance, and can be changed while a game is running.
- macOS only lets an administrator lower a process's nice value, so Above normal and High can be refused. The status line and a notification then say which value was refused and why; the game is never silently left on a different priority.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes, so treat them as not link-verified. The prebuilt app attached to this release is built and linked by the macOS release job, and the in-app macOS update installs that prebuilt app.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
