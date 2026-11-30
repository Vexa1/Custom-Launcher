## Quick update (existing installs)

- **CREBLOX-0.5.89-update.zip** — 646734 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.89-update.zip — SHA-256 `e36581384c1a2161081a8e4990558d9a8e77d8aeac0ce7e132571ad7eb340714`

## Full build (fresh installs)

- **CREBLOX-0.5.89-full.zip** — 992658 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.89-full.zip — SHA-256 `80b03e81bf8c6632f66f0244a6d126f8c82bfe4fd382a00d822f79e1efd4070c`

## What changed

### Fixed

- **Every friend's face loads on the Home strip again.** A headshot Roblox is still
  rendering used to come back empty and stay a grey circle until the next friends refresh;
  the launcher now asks again for that face, and a face that failed to download is retried
  instead of being forgotten. Friends and party members are re-checked every frame Home is
  open rather than only when the friends list changes.
- **The game grid no longer starves the strip.** Friend and party headshots are not rows in
  the game grid: scrolling Home or Charts no longer prunes their fetches, and a loaded face
  the strip is showing is protected from the thumbnail cache's eviction. Face pictures also
  upload ahead of game art, so a busy grid cannot leave most of the strip blank.
- **A blank headshot is never remembered as "no picture".** A pending avatar render is
  retried, and a batch of friends is resolved in one `150x150` request per 100 users.

### Improved

- **Horizontal scrolling through friends is instant.** The strip keeps the next twelve faces
  loaded to the right, so swiping across a long friends list finds pictures already there.

Download the quick update for an existing install, or the full build for a fresh one. User
data in `~/Library/Application Support/CREBLOX` is never touched.
