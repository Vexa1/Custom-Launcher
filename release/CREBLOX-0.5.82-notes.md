## Quick update (existing installs)

- **CREBLOX-0.5.82-update.zip** — 614681 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.82-update.zip — SHA-256 `6fc11746e520a81a861a2d909751f372bb1b8fc61f37bfdd08aa1df0678766d3`

## Full build (fresh installs)

- **CREBLOX-0.5.82-full.zip** — 960687 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.82-full.zip — SHA-256 `fd7644197e3d279895a4f575576c0c8ee96458cb34b73eb732d4003723d51a2a`

## What changed

- The Overlay tab now uses real collapsible sections for Server popup, Party HUD, Live stats, FastFlags overlay, Game info and Crosshair. Each section remembers whether you left it open; disabled panels start collapsed.
- One token set in `src/theme.rs` generates Dark, Light, Mint, Rose, Ocean and Sand. The three dark elevation tiers, 7% hairlines, focused accent border, 11–26 px type scale, 4–32 px spacing and 6/8/12/999 radii all come from the same source.
- Every navigation and stat icon is a 1.5 px Lucide-style painter icon: Home, Charts, Profile, Avatar, Notifications, Settings, Search, Play, Hop, Party, Plus, Check, Star, ThumbsUp, Users, Refresh, Sliders, Terminal and Download.
- Buttons share Primary, Secondary, Ghost and Danger treatments with focus rings and disabled states. Pill toggle switches, segmented controls, inputs and sliders use the same surface, border and type tokens.
- The sidebar never clips a label, marks the active route with an accent bar and tinted pill, and notifies with a dot. The top bar keeps the search pill, `⌘K` hint, Game URL button, Robux pill and a compact live party pill.
- `⌘K` / `Ctrl+K` opens a functional command palette that searches games, Place IDs, friends and settings tabs from the data already in memory.
- Home keeps the Friends strip unchanged. Continue and Top Trending are fixed 16:9 cards with one-line titles and full hover tooltips, like/player metadata, hover Play overlay and chevron scrolling.
- Charts keeps its centered filter pills; large suffixes such as `500K` and `18.4M` are not clamped, and the responsive grid is virtualized.
- Profile and Inventory use an elevated banner, circular avatar ring, live presence, tabular stats and full-brightness item cards with real names and thumbnails.
- The Avatar editor shows a clean 3D viewport with floating 2D/3D, Rotate, Reset Camera and Play/Pause controls, optimistic equipping and a sticky Save Outfit bar.
- Settings is a left category rail with grouped cards: live theme swatches, live RAM/CPU meters beside their limits, FastFlags presets and table, markdown release notes, and a virtualized color-coded log viewer with level filter, search, auto-scroll and copy/open actions.
- Tray, startup and Discord controls use full pill toggle switches instead of tiny checkboxes. Helper text wraps rather than truncating across Performance, Overlay and Tray.
- The duplicate duration unit is fixed: overlay timers read `10 s`, never `10 s s`.
- The window stays usable down to 900 px: filter controls stack, swatches wrap, meters resize and FastFlags actions wrap.

## Verification

- `scripts/verify.sh` passed: stub drift, macOS ↔ Windows party interoperability, the full VM test suite, the overlay/ping pipeline, all 90 UI screenshots at 900x700, 1280x800 and 1440x900, the macOS all-targets check, and the Windows x64 check with warnings denied.
- Every screen and Settings tab was rendered and visually inspected in dark and light themes at 900 and 1440 widths. The Overlay tab's collapsible structure matches the captured rows.
- The source archives were compile-checked for every macOS target. The Catalina link gate was skipped in this Linux sandbox, so these archives are not link-verified; the CI-built macOS prebuilt is the runnable Mac artifact.
