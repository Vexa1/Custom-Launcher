## Quick update (existing installs)

- **CREBLOX-0.5.97-update.zip** — 686634 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.97-update.zip — SHA-256 `7a809394084dca35975711b64e9cd32b4fd6db7ebd85ea80669fd1260d8b977e`

## Full build (fresh installs)

- **CREBLOX-0.5.97-full.zip** — 1032583 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.97-full.zip — SHA-256 `7e1081d5171babc7d0728ba5e91d42752a210a735fc4dd37c00b4db7e6e3e8ba`

### Added

- A new **Extras** settings tab with native tools that stay local and never hook Roblox.
- **FastFlag profiles and search**: save, apply and delete named custom-flag sets, search the live map, and remove a match in place.
- **Theme packs**: save the current colours, background, glass and corners as a reusable theme, and apply one without touching accounts, performance or flags.
- **Keystroke overlay**: a separate transparent, click-through window shows held keys on macOS and Windows, with an option for mouse buttons.
- **Local crash reports**: redacted reports stay beside the launcher data, with the newest 20 kept and nothing uploaded.
- **Language selector**: the settings rail and Extras headings are available in English, Spanish, French, German and Brazilian Portuguese, with English fallback.
- **Global shortcuts**: opt in to Cmd/Ctrl+Shift+L to show the launcher and Cmd/Ctrl+Shift+O to toggle the server HUD.
- **Release news** in Extras, loaded from the project's public GitHub releases.
- **Read-only MCP** on `creblox --mcp`, exposing status, safe settings and custom flags over local stdio only.
- Complete `roblox-player:` handoff on macOS, including LaunchServices registration and a restorable backup.

These native Extras tools are a Rust reimplementation inspired by Voidstrap (KloBraticc/Voidstrap, GPL-3.0); no Voidstrap binary, C# or .NET code ships in CREBLOX.

