## Quick update (existing installs)

- **CREBLOX-0.5.105-update.zip** — 774884 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.105-update.zip — SHA-256 `a8b9cbc70b0ad1d9021ae351ed54f36eefa109d1472b13739ad67cb3af78aa3b`

## Full build (fresh installs)

- **CREBLOX-0.5.105-full.zip** — 1125156 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.105-full.zip — SHA-256 `0c44d925daec8a40e4888b4210c68e42fd3b38b0cb69be3020ce130cadc696ef`

### Added

- **Settings → Assets → Replacements and strips** — a new card below **Traffic and capture** and above **Roblox bundle safety**.
- **Replace by asset id**: type the id, press **Choose image...** (native picker) or type a path, then **Add rule**. The file is validated before anything is saved — PNG, JPEG or WebP read from its header, at most 8 MB and 4096 px on a side — and a rejected file keeps the existing rule untouched. A valid replacement is served from disk with the right content type, so the game never asks Roblox for that asset.
- **Strip by category**: textures and decals are answered with a valid 1×1 transparent PNG; meshes, animations, audio and other types get `204 No Content`, because those have no valid empty form. The card says so, since some games will not render a stripped mesh.
- **Rule list**: every rule shows its asset id, a one-line summary, a switch and **Revert** (which deletes the rule). **Disable all** turns the whole list off without deleting it. Rules are saved in `~/Library/Application Support/CREBLOX/asset-proxy/asset-rules.json`, capped at 200, and applied to a running listener immediately.
- The rule list is editable while the proxy is off; the rules take effect the next time it starts.

### Changed

- The proxy worker now owns rule persistence and live application, so the UI never reads or writes `asset-rules.json` itself.
- README §2.8e documents replace, strip and the rule list; `memory.md` §12 records this release.

### Needs testing on a real Mac

- **A real replacement**: pick a PNG, add a rule for an asset id you can see in the capture list, and confirm the game shows your image. Only the loopback harness proves the served bytes here.
- **The native image picker** (`osascript` with `public.image`). The Bloxstrap importer uses the same mechanism, but the image file type is new; if the dialog refuses WebP, pick a PNG or JPEG.
- **Strips in game**: a stripped texture should disappear (transparent), while a stripped mesh or audio asset may make the object invisible or silent — or the game may keep the old asset. Both are documented, neither was seen on a real client.
- **Persisted rules across restarts**: add two rules, quit and reopen, and confirm they are listed and still enabled. The list is parsed from JSON in the VM, but the app was not restarted on a Mac.
- **Revert and Disable all** while a game is connected: both are live changes; the next request for that asset must use the original again.
- The card was rendered from a layout fixture at 1280x900, not from a live macOS window.

### Not in this release

Fleasion coexistence and the last polish pass are 0.5.106. No release in this series modifies `Roblox.app`, and no certificate is trusted until you ask for it.

### About these archives

The two source archives above were packaged on a host without the macOS SDK. Every macOS target was compile-checked with `cargo check --locked --target x86_64-apple-darwin --all-targets`, but the x86_64 Catalina link was **not** run against these exact bytes. The prebuilt app attached to this release is built and linked by the macOS release job. The proxy suite in the VM has 17 loopback tests.

Update from inside CREBLOX, or unpack the update zip over your existing folder; a fresh install uses the full zip. Your user data in `~/Library/Application Support/CREBLOX` is never touched.
