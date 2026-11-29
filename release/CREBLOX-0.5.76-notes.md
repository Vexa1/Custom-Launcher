## Quick update (existing installs)

- **CREBLOX-0.5.76-update.zip** — 587440 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.76-update.zip — SHA-256 `31367ef44c8417affc735a1aef64f832e1de96beadeec63b9068e15d29e00990`

## Full build (fresh installs)

- **CREBLOX-0.5.76-full.zip** — 933064 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.76-full.zip — SHA-256 `22cab2f5f530e79ece37631f2f6c73102b1fc10c636f28435843437479e310d2`

## What changed

- macOS updates keep the prebuilt app as the fast path, and the source fallback now always downloads the small in-place update archive instead of the larger full build when both are attached to a release.
- Nothing else changes: either archive is still checked against its published SHA-256 before it is installed.

Settings, logins and user data in `~/Library/Application Support/CREBLOX` are untouched.

