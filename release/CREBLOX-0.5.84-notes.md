## Quick update (existing installs)

- **CREBLOX-0.5.84-update.zip** — 618673 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.84-update.zip — SHA-256 `dca3673fefecf2ab4ce6bef194544e4e399182581f5dc551c43bd7889547b636`

## Full build (fresh installs)

- **CREBLOX-0.5.84-full.zip** — 964679 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.84-full.zip — SHA-256 `6fd5082fd5222abce3ad9f7081f6b51e6a373d02251326931a97fa6bc6704cb2`

## What changed

### Added

- Leaving a Roblox game now brings CREBLOX back by itself. The tucked menu-bar state ends, macOS returns to a Regular app with a Dock icon, and the launcher window is shown, raised and focused. A deliberate server hop still keeps it out of the way, and Settings → Tray still honours "Return to the launcher when I leave a game". The red Close button remains a normal quit when no game is running.

### Improved

- Game-open mode is much lighter on an 8 GB machine. Tucking into the menu bar already dropped decoded images, GPU textures, avatar meshes, video frames and profile caches; the launcher renders no UI frames while tucked, and the Roblox process/log watcher drops from the launch cadence to one scan a second once a game is actually `Playing`. Only the incremental log tail and the party socket keep working.
- The in-game overlay is event-driven. A hidden or static HUD schedules no frames at all: a small watcher wakes it only when the panels file changes or the Roblox process, front app or game window changes. A live session timer sleeps exactly to the next whole second, a panel or picture drag is the only 16 ms case, and arrived party headshots wake the frame that uploads them.
- Party headshots stay at 60×60 and are dropped on the spec reload that removes the member, including while the HUD is hidden, so leaving a party releases the textures immediately.
- Overlay panel writes now compare the installed bytes before touching disk. A tray click or a stale caller that rebuilds the same spec no longer replaces the file or wakes the overlay window's modification-time check.
- Game cards borrow the player/rating labels formatted once when the chart is parsed instead of cloning them for every visible card, and the friends row, chart grid and avatar/game grids keep culling off-screen cards and virtualising rows.

### Fixed

- The watcher's initial "no Roblox processes" report can no longer undo a "start minimized to tray" choice at launch; only a real session ending triggers the automatic return.

## Verification

- `scripts/verify.sh` passed: stub drift, macOS ↔ Windows party interoperability, the full VM test suite, the overlay/ping pipeline, all UI screenshots, the macOS all-targets check, and the Windows x64 check with warnings denied.
- New contract tests cover `GameEnded` restoring the launcher, hidden overlay redraw policy (no frame when hidden, exact next-second wake, 16 ms only while dragging), and byte-identical spec writes being no-ops.
- The source archives were compile-checked for every macOS target. The Catalina link gate was skipped in this Linux sandbox, so these archives are not link-verified; the CI-built macOS prebuilt is the runnable Mac artifact.

