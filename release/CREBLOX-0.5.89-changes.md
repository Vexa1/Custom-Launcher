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
