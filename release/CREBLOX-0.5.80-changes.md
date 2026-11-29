## What changed

- A launcher tucked into the menu bar for a game session now paints no frames at all. Background work still updates state normally, but nothing wakes the hidden window just to redraw it.
- The Roblox log watcher reads only the bytes the client has appended since its last look. It no longer re-reads and re-scans the previous 512 KB every time the log changes, which lowers CPU during long sessions.
- The overlay panels file is compared byte-for-byte before it is written. An unchanged HUD no longer touches the disk or makes the overlay reload the same JSON.
- Thumbnail downloads release their encoded image buffer as soon as decoding finishes, before the resized copy is allocated, keeping the working set under the same RAM budget with fewer spikes.
- The live overlay timer still wakes exactly on each whole second, and hidden or static overlays stay on their low-frequency poll instead of continuous frames.

No layout, colours, text, animation or controls changed. The only visible difference is lower background CPU and memory use.
