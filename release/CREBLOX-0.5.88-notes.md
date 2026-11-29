## Quick update (existing installs)

- **CREBLOX-0.5.88-update.zip** — 643202 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.88-update.zip — SHA-256 `f99a7e0730659afe4f079904f1f126f81b74c3db04431dd70bc7b611d75c546e`

## Full build (fresh installs)

- **CREBLOX-0.5.88-full.zip** — 989126 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.88-full.zip — SHA-256 `fb47e514d66678c7aed7ad3b36b5ce296154385fd8192d7aa8cbc1d5eef6a02d`

## What changed

### Fixed

- **Scrolling no longer balloons RAM.** The game-card thumbnail lane is capped at 64 MB of
  exact RGBA bytes instead of 96 MB, and eviction now protects every card the grid is drawing
  and takes the rows behind the user first. A scroll through 1,500+ games stays flat instead of
  climbing toward 400 MB.
- **Player Inventory thumbnails follow the same rules.** Decoded pictures wait in a byte-capped
  queue and upload a handful per frame, the CPU pixels are dropped the moment the GPU has them,
  the uploaded lane is byte-capped, and assets scrolled out of view are evicted before the
  cards on screen.
- **Grid thumbnails are right-sized.** Cards request and decode `256x144` (never a `512x512`
  cover), icons and inventory stay at `150x150`, pass art at `256x256`, and every picture is
  downscaled to its exact display size on the worker thread. The UI thread never holds the
  download size.

### Improved

- **Visible rows load first and finish first.** The two LIFO lanes and lookahead band still
  order the metadata calls, but a download worker now re-checks the live viewport before its
  HTTP request and again before it decodes, so a row the user flicked past stops costing
  bandwidth and RAM immediately. 100 ids per `thumbnails.roblox.com` call, 8 keep-alive workers
  on one pooled agent, and six texture uploads per frame.
- **A screen no longer half-loads.** When a 32-image download batch finishes, the remaining
  visible URLs are handed to the pool instead of waiting for the next scroll, and decoded
  pictures for rows that left the viewport are discarded instead of queued for upload.
