## Quick update (existing installs)

- **CREBLOX-0.5.87-update.zip** — 639863 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.87-update.zip — SHA-256 `f0f0c8a16486f45479e772b3ed2d2b1a0a51e84dd0221255b1cbd9f521ae4476`

## Full build (fresh installs)

- **CREBLOX-0.5.87-full.zip** — 985659 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.87-full.zip — SHA-256 `f2a8d25fa44db7cc08a72e24dfe2a765c97cf5145a3913a3541ce7d719efea64`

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

- **Live, event-driven updates.** Presence changes as you edit a field or toggle an option,
  without waiting for Enter. Settings are still saved when the field is committed, so typing
  does not rewrite `settings.json` on every key. The sender sleeps completely when Discord is
  not running or Rich Presence is off, identical rendered activities are deduplicated, and
  turning the feature off clears the activity cleanly.
- **Clean template rendering.** Unknown values disappear together with their separators and
  units instead of leaving text such as `In {region} · ms`, and empty templates fall back to a
  readable status. The profile preview uses the same renderer as the real presence.

