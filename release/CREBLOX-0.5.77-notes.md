## Quick update (existing installs)

- **CREBLOX-0.5.77-update.zip** — 589813 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.77-update.zip — SHA-256 `276f42bb6ac6e2c1d46d153039d6fdbfaf0480f2b570ce83ec8a61506dcc4343`

## Full build (fresh installs)

- **CREBLOX-0.5.77-full.zip** — 935722 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.77-full.zip — SHA-256 `9eb5e88c2a1d87841790116bf1d0060bfa1433ffe8a2d79979fd0809b68d080f`

## What changed

- Home's Continue/Favorites rows and the Game Details fallback hero now report their pictures as visible, so the byte-capped LRU touches them instead of evicting a row the user is looking at.
- Strict load-once now checks both image lanes: a card painted from its square icon counts as resolved, so a background refresh no longer re-resolves it every few seconds.
- A resolved URL stays owned after an eviction. A known card paints our placeholder while the queue fetches it back, never a grey frame from egui's loader, and only visible/lookahead cards may download.
- An empty or pending thumbnail reply can no longer replace a loaded URL. A genuinely replaced game icon or avatar keeps painting the old texture until the new one is uploaded, then swaps on one frame.
- Friend and profile headshots use their own small cache lane, so a long Charts scroll cannot evict the Friends strip; a changed avatar aliases to its old picture instead of blinking to grey.
- New vm-tests cover icon-only cards across ten refreshes, a new game arriving in a refreshed list, and revisiting rows hours later: zero requests for cached ids, and no loaded state returning to Loading/Unloaded.

Settings, logins and user data in `~/Library/Application Support/CREBLOX` are untouched.

