## What changed

### Added

- **Custom Discord Rich Presence.** Settings → Discord now opens with a live Discord-style
  profile card that updates as you type and toggle. Edit the details and state lines, the idle
  message, and use the token chips for `{game}`, `{username}`, `{display_name}`, `{place_id}`,
  `{players}`, `{region}`, `{ping}`, `{party_size}` and `{party_max}`.
- **Presence display controls.** Choose whether to show the elapsed session timer, the game
  icon, the CREBLOX badge and its hover tooltip, the View Game button, and an optional second
  button with your own label and URL. Badge text, button labels and the second button URL are
  all editable.
- **Idle presence control and reset.** Keep a customizable "Browsing CREBLOX" card between
  games, or hide the presence until a Roblox game starts. Reset to Defaults restores only the
  Discord group.

### Improved

- **Live, event-driven updates.** Presence is pushed as soon as a setting is committed or a
  toggle changes, and the sender sleeps completely when Discord is not running or Rich Presence
  is off. Identical rendered activities are deduplicated, so Discord never receives redundant
  IPC frames; turning the feature off clears the activity cleanly.
- **Clean template rendering.** Unknown values disappear together with their separators and
  units instead of leaving text such as `In {region} · ms`, and empty templates fall back to a
  readable status. The profile preview uses the same renderer as the real presence.
