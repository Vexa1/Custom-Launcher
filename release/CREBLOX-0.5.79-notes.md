## Quick update (existing installs)

- **CREBLOX-0.5.79-update.zip** — 595979 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.79-update.zip — SHA-256 `bfaecfaf728bf3f834c83178a0d5e6101b535ec308ece559fdb494bd0c9132cf`

## Full build (fresh installs)

- **CREBLOX-0.5.79-full.zip** — 942026 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.79-full.zip — SHA-256 `e2c9355a8561d6c2073b791de66f1b128ead777ea2b5fa86c038d2e4b2b092ba`

## What changed

- The Home **Continue** row now shows each game's thumbnail and like percentage instead of a blank tile and `👍 --`. Continue cards were counting a wide cover from another row as if the square icon had already loaded, so the icon download was never started; entering the row now hands every resolved image to the download pool.
- Continue entries that arrive with only a place ID (or `rootPlaceId`) are resolved to their universe before game details, votes and icons are requested. Invalid and zero IDs no longer enter the thumbnail request or load-once cache.
- Like percentages now update after the separate votes response arrives instead of keeping the details-only `--` label.
- A new vm-test covers a Continue payload with place-only entries and missing icons/votes, and asserts real universe IDs, thumbnail requests and percentages.

Settings, logins and user data in `~/Library/Application Support/CREBLOX` are untouched.

