## Quick update (existing installs)

- **CREBLOX-0.5.80-update.zip** — 601711 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.80-update.zip — SHA-256 `edb078c875c945a43ce910cee2a7849ba0d5fb0d7a3ab5815bdf2e4a6c4ffcdd`

## Full build (fresh installs)

- **CREBLOX-0.5.80-full.zip** — 947745 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.80-full.zip — SHA-256 `de9a3fb7b85f15272f3e0c23accd665f4b5890c29027ef1306689441c1feb6f0`

## What changed

- A launcher tucked into the menu bar for a game session now paints no frames at all. Background work still updates state normally, but nothing wakes the hidden window just to redraw it.
- The Roblox log watcher reads only the bytes the client has appended since its last look. It no longer re-reads and re-scans the previous 512 KB every time the log changes, which lowers CPU during long sessions.
- The overlay panels file is compared byte-for-byte before it is written. An unchanged HUD no longer touches the disk or makes the overlay reload the same JSON.
- Thumbnail downloads release their encoded image buffer as soon as decoding finishes, before the resized copy is allocated, keeping the working set under the same RAM budget with fewer spikes.
- The live overlay timer still wakes exactly on each whole second, and hidden or static overlays stay on their low-frequency poll instead of continuous frames.

No layout, colours, text, animation or controls changed. The only visible difference is lower background CPU and memory use.

