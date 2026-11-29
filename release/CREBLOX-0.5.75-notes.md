## Quick update (existing installs)

- **CREBLOX-0.5.75-update.zip** — 587279 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.75-update.zip — SHA-256 `3c17f66c48ea001ce079c8516d5a8ede207f368dac931388d147e9f9630cc9ad`

## Full build (fresh installs)

- **CREBLOX-0.5.75-full.zip** — 932903 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.75-full.zip — SHA-256 `23d303edcab70c22ef3444b5a4850712b4bdab5f6d91d3ff5cef2e1b3a96de9e`

## What changed

- macOS updates install a finished app built on GitHub's Mac runners: no Rust toolchain, no compile step, and the launcher reopens in a few seconds instead of after a several-minute build.
- A release without the prebuilt app still updates exactly as before: the launcher falls back to the source archive and builds it locally.
- Either download is checked against its published SHA-256 before anything is replaced. The new app is then made executable, cleared of quarantine and re-signed ad hoc.
- `Update CREBLOX.command` uses the same prebuilt app when it is sitting beside the update or in the launcher's update folder, and only builds from source when it is not.

Settings, logins and user data in `~/Library/Application Support/CREBLOX` are untouched.

