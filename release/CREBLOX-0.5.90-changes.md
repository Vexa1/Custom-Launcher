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
