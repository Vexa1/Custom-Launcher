## Quick update (existing installs)

- **CREBLOX-0.5.90-update.zip** — 648003 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.90-update.zip — SHA-256 `1fcd35adabf3d8eab87c97a5e59ace7ac4346d083f1194a85607d248ca01ece6`

## Full build (fresh installs)

- **CREBLOX-0.5.90-full.zip** — 993927 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.90-full.zip — SHA-256 `788023260cec1f8dc98d20ec0104dcc1077184d3156a96eb93d689bd08c876b4`

## What changed

### Improved

- **Profile headers and friend requests keep their faces.** The keep-alive that refills a
  Friends-strip avatar now covers the profile-page header and every face in the pending
  friend-request list. A headshot Roblox is still rendering is asked for again by user id, a
  failed download is retried on a clock, and a visible face is protected from the thumbnail
  cache for as long as its page is open.
- **One shared retry rule for every face.** The per-frame decision — fetch the URL, resolve a
  blank face by user id, or leave it alone — now lives in one tested helper, so the Friends
  strip, the party row, profile headers and friend requests all behave the same way and a
  loaded face is never fetched twice.
- **No duplicate download for a profile portrait.** Profile headers paint the launcher's own
  uploaded headshot texture instead of also handing the URL to egui's image loader.

Download the quick update for an existing install, or the full build for a fresh one. User
data in `~/Library/Application Support/CREBLOX` is never touched.
