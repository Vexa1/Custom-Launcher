# CREBLOX — custom Roblox launcher in pure Rust

**Repository:** `Vexa1/Custom-Launcher` · **Version:** 0.5.121
**Target platform:** macOS **10.15.7 (Catalina)** and newer, x86_64 Intel first-class (Apple Silicon via a universal build).
**Windows** builds are supported from the same source tree.

> ### Names and identifiers
>
> The product is **CREBLOX**, and since 0.4.15 the machine identifiers say so too: crate and
> binary `creblox`, bundle id `com.creblox.app`, app bundle `CREBLOX.app`, data folder
> `~/Library/Application Support/CREBLOX` (Windows: `%LOCALAPPDATA%\creblox`).
>
> Installs from before that rename kept their data under `Aurora` / `aurora`.
> `auth::data_dir` migrates those folders once, newest first, so saved sessions, accounts,
> FastFlags and playtime survive. The migration is one-way — do not re-introduce the old
> paths, and do not expect a second migration to run.
>
> The *file* names inside the data folder (`settings.json`, `accounts.dat`, …) are still a
> frozen contract; see *§7 invariant 6*.

---

## 1. Overview

CREBLOX is a native desktop launcher for Roblox that replaces the website with a fast,
keyboard-and-trackpad-friendly shell: browse charts and search, see friends' presence, launch
games into the installed Roblox client, tune the client's FastFlags, play with friends in the
same server through an ephemeral party, hop to another public server without leaving the game,
and keep a small in-game HUD (server region, CPU/RAM/ping, the party, active flags, crosshair)
on top of the game window.

It is written in **pure Rust** with no Electron/WebView, no JavaScript runtime and no C++
application layer:

* one process, no bundled Chromium, no DOM;
* immediate-mode UI (`egui`) that redraws at the display's refresh rate;
* the Roblox client is never downloaded or replaced — CREBLOX speaks the same
  `roblox-player:` deep link the website uses and hands it to the **installed** Roblox app
  through LaunchServices, and a bundle write is opt-in, backed up and re-signed through
  *Settings → Assets*;
* aggressive resource discipline (RAM-budgeted texture cache, background threads for every
  network call, an idle animation pacer when the window is hidden).

The point of the Catalina target is that a 2012–2015 MacBook must still get a working, smooth
launcher: OpenGL instead of Metal-only code paths, no Big Sur+ AppKit selectors, no
dependencies that link against newer `libSystem` symbols.

### Compatibility matrix

| | Status |
|---|---|
| macOS 10.15.7 Catalina (Intel) | **Primary target.** Deployment target pinned to `10.15`. |
| macOS 11–15 (Intel / Apple Silicon) | Supported (universal `.app`). |
| Windows 10/11 x64 | Supported (separate code paths in `tray_windows.rs`, `roblox_process.rs`). |
| Linux | **Not supported.** `tray`, `roblox_process` and font paths are `cfg(windows)`/`cfg(macos)` only. |

---

## 2. Feature reference

Everything listed here exists in the code today. File references point at the implementation.

### 2.1 Roblox sign-in and accounts

| Feature | How it works |
|---|---|
| **Official Quick Login** (`ui/page_login.rs`, `auth.rs`) | Requests a one-time login code from Roblox's official quick-login endpoint, renders it as a QR code and as a copyable code, polls for completion, then stores the `.ROBLOSECURITY` cookie. No password is ever handled or stored. |
| **Encrypted session at rest** (`auth.rs:466-535`) | The cookie is encrypted with AES-256-GCM (`aes-gcm`) using a random key in `session.key` (mode `0600`, created with `OpenOptionsExt`). Plaintext cookies never hit the disk. |
| **Multi-account** (`accounts.dat`, `app.rs:1075-1170`) | Every signed-in account is kept (id, name, display name, headshot, encrypted cookie) so the top-bar switcher can swap without re-authenticating. Removing an account only drops its stored record. |
| **Session refresh** (`sync_auth_session`) | Periodically re-validates the cookie and refreshes profile/Robux, silently recovering from expired sessions with a "session expired" banner instead of a crash. |
| **Account menu** (`app.rs:3960-4130`) | Chevron menu with account list (current account marked), *Add account*, Profile, Avatar, Settings, theme toggle, Sign out. |

### 2.2 Game discovery

| Feature | How it works |
|---|---|
| **Home feed** (`ui/page_home.rs`) | Friends strip (presence dot, "Playing <game>", right-click → *Join game*), first Explore sort as a 6-across grid, "Continue" row from recent games, Favorites row, then every remaining sort as a horizontal row. |
| **Charts** (`ui/page_charts.rs`) | Every game the explore API will hand over: a cursor-followed, deduplicated grid that keeps loading as you scroll. |
| **Search** (`ui/page_search.rs`, `api.rs`) | Accepts a game name, a bare Place ID or a pasted Roblox game URL; resolves whichever it is and shows results as cards. |
| **Game details** (`ui/page_game.rs`) | Media carousel (image thumbnails plus real **animated video previews**), creator + verified badge, maturity, rating and player counts, Play / Favorite / vote, private-server entry, server list with sorting (ping/players), region lookup, game passes, badges and social tabs. |
| **Video previews** (`video_preview.rs`, `app.rs:2646-2746`) | Game previews are VP8-in-WebM; they are demuxed with `matroska-demuxer`, decoded with `vp8-decoder` on a worker thread, downscaled to RGBA and streamed into an egui texture on hover. Includes a monotonic frame clock and looping. |
| **Thumbnails + RAM budget** (`app.rs:3234-3300`) | Thumbnails are requested in batches on background threads and held in a byte-capped cache: the card lane is capped at 64 MB (~450 256x144 covers) inside the 192 MB total, and is only trimmed while strictly over that cap, evicting off-screen rows before any card still being drawn. A picture already uploaded is never re-fetched, reset or greyed by a refresh; decoded pixels are dropped the instant the GPU has them (`enforce_ram_cache_budget`, `thumb_pipeline::TextureBudget`). |
| **Manual game link** (`app.rs:2963-3160`) | "+ Game URL" opens a modal that resolves a pasted link/Place ID and offers *Open*, *Play* or *Favorite*. |
| **Playtime** (`playtime.rs`) | Per-universe total seconds and last-played timestamp, added once when a session ends (zero cost while playing). |

### 2.3 Launching Roblox

| Feature | How it works |
|---|---|
| **Authenticated launch** (`roblox_process.rs:1100-1175`) | `POST https://auth.roblox.com/v1/authentication-ticket` with CSRF handling → read `rbx-authentication-ticket` → build the `roblox-player:1+launchmode:play+gameinfo:…+placelauncherurl:…` URI → hand it to the Roblox app. Runs on a worker thread; the UI shows "Getting launch ticket…". |
| **Server / private-server join** | `RequestGameJob` and `RequestPrivateGame` PlaceLauncher URLs (`build_place_launcher_url`). |
| **Bundle-aware process hand-off** (`roblox_process.rs:1066-1090`) | Resolves the Roblox bundle from the player binary that was actually found and runs `/usr/bin/open -a <bundle> <uri>`, so a browser that grabbed the `roblox-player:` scheme cannot intercept the launch, and Roblox installed in `~/Applications` still works. |
| **Install discovery** (`find_player`) | `/Applications/Roblox.app`, `~/Applications/Roblox.app`, then `~/Library/Application Support/Roblox/Versions/*/RobloxPlayer.app` (newest wins). |
| **Deep links** (`main.rs:57-66`) | If CREBLOX is started with a `roblox-player:` argument it launches and exits — this is what makes it usable as a scheme handler. |
| **Session tracking** (`roblox_process.rs:800-1050`) | Watches Roblox's own log to distinguish *tray only*, *playing*, *back in app* and *app only*; drives the overlay lifetime, the "hide launcher during game" behaviour, auto-close and Discord presence. |
| **Auto-close Roblox** | Optional: when you leave a game, the leftover background Roblox tray app is closed (and restored later). |
| **Hide / minimize / close during game** | Three independent settings: minimize on launch, close the launcher window entirely while playing (a headless `--companion` helper reopens it), and return the launcher to the front when you leave. |

### 2.4 FastFlags and graphics tuning

| Feature | How it works |
|---|---|
| **Presets** (`fastflags.rs:146-176`) | *Competitive* (Metal on macOS / D3D11 on Windows, Voxel lighting, no shadows, low-quality textures, no post-FX, no grass, telemetry off) and *Quality* (automatic renderer, Future lighting, telemetry off). |
| **Toggles** | Renderer (Auto / Metal / OpenGL on macOS), lighting mode (Default / Voxel / ShadowMap / Future), shadows, texture quality, post-FX, grass, telemetry, in-game FPS counter, MSAA (1/2/4/8), quality level override (1–21), FPS cap (`DFIntTaskSchedulerTargetFps`). |
| **Custom flags** | A free-form `key → JSON value` map with typed parsing (`true`, `false`, `null`, integers, floats, strings) in the FastFlags editor. |
| **Import / export** (`fastflags.rs`) | Export the effective flags as JSON; import a JSON blob back into the custom map. **Settings → FastFlags → Import from Bloxstrap or Fishstrap** reads a copied Bloxstrap/Fishstrap folder (or `Settings.json`): their FastFlags merge into the custom map, and the FPS cap, FPS counter, MSAA, quality and Discord Rich Presence map to the native controls. A preview shows new/changed/unchanged flags and what will not transfer; nothing is uploaded. |
| **Where flags are written** (`fastflags.rs`) | macOS: `~/Library/Preferences/com.roblox.Roblox/ClientAppSettings.json` only. The legacy in-bundle `ClientSettings` copy is no longer written, so `Roblox.app` stays signed. Windows: `ClientSettings/ClientAppSettings.json` in the active version folder. |
| **Managed keys** (`BUILTIN_MANAGED_KEYS`) | Turning a toggle off *removes* its keys instead of writing `false`, so Roblox's own defaults return. |
| **Apply on launch** (`sync_saved_fastflags_before_launch`) | Flags are re-synced immediately before every launch so editing them in Settings takes effect on the next join without restarting CREBLOX. |

### 2.5 In-game overlay (separate process)

| Feature | How it works |
|---|---|
| **Transparent overlay window** (`main.rs:36-42`, `overlay_window.rs`) | A second copy of the binary runs with `--overlay-window <spec.json>`: borderless, transparent, click-through, always-on-top, non-activating window positioned over the Roblox window (including fullscreen Spaces). |
| **Server panel** (`game_overlay.rs`) | Corner-selectable panel showing server region, IP and job id, with auto-hide duration. |
| **Stats panel** | Live CPU, RAM, ping (ICMP to the game server), session timer, clock and the active FPS cap. The session timer is ticked by the overlay window from the server's join timestamp, not by the launcher rewriting the file. |
| **FastFlags panel** | Read-only view of the flags currently applied to the client. |
| **Party overlay** | A strip of party member tiles - 60x60 headshot in a rounded square (initials while it loads) with a 2 px outline: green when the member is in this exact server (place *and* job id), grey while they load or wait in the lobby, red for the 30 s after their connection drops. Toggled from the tray or Settings, rewritten into the panels file within one overlay step. |
| **Crosshair** | Style, size, gap, thickness, colour and opacity. Endpoints are snapped to device-pixel centres and the dark backing is exactly one physical pixel, so it stays sharp on both Retina and 1x Catalina displays. See *HUD design system*. |
| **Driver** | `game_overlay.rs` writes a JSON spec from a background thread whenever something observable changes — server, region, ping, flags, config — and keeps the overlay process alive, restarting it if it dies mid-session. The clock is not written: each timer row carries a `joined_at_unix_ms` anchor plus an `{elapsed}` token, and the overlay window turns that into `m:ss` itself, so a quiet second costs no file write. A config change sets a wake flag that cuts the tick short, so a tray toggle lands within 100 ms. Works identically from the launcher or from `--companion`. |

#### HUD design system (`overlay_window.rs`)

Understated native utility, not gamer UI: one surface, one hairline, two text weights, and
colour only where it carries meaning.

| Element | Spec | Where |
|---|---|---|
| Surface | `rgba(14, 15, 18, 0.82)`, 8 pt radius, scaled by the overlay opacity setting | `SURFACE_RGB` / `SURFACE_ALPHA` (`overlay_window.rs:255`) |
| Edge | 1 device-pixel **inner** stroke at `rgba(255, 255, 255, 0.09)`, so the panel reads against both a bright skybox and a dark interior | `paint_panels` (`:810`) |
| Micro-label | 10 pt uppercase, tracked with U+2009 (egui has no letter-spacing), `#8E939E` | `tracked()` (`:292`), `LABEL_RGB` |
| Value | 12.5 pt **monospace**, right-aligned, so digits never shift width as ping or FPS change | `value_font` in `paint_panels` |
| Rhythm | 16 pt margin, 12 pt padding, 8 pt gaps, 17 pt rows, hairline separators between rows | `paint_panels` |
| Status dot | 5 px, semantic only: ping under 60 ms emerald, under 120 ms amber, above that coral; server/region rows neutral grey | `tone_rgba()` (`:317`) |
| Crosshair | Pixel-snapped endpoints, `thickness` floored at one physical pixel, exactly 1 px of dark backing (the old 2 pt halo blurred at 1x) | `paint_crosshair()` (`:1034`) |
| Parsing | `"Label: value"` is split once per spec change into `Row`s, so the render loop never re-parses or allocates strings per frame | `reload_spec()` (`:550`) |
| Snapping | Panel rects snap to the physical pixel grid, strokes to pixel centres — correct at both 2x Retina and 1x 1080p | `snap_px()` (`:306`), `snap_half_px()` (`:312`) |

No glows, gradients, pulsing borders or per-metric accent colours: the only chromatic
elements are the crosshair (user-chosen) and those 5 px dots. Every setting in Settings →
Overlay still drives it live — opacity, corner, crosshair style/size/gap/thickness/colour/
opacity/offset, the custom image overlay, and the per-metric panel toggles.

#### Where every number comes from

Nothing on the HUD is a placeholder: if a value cannot be measured it prints `—`.

| Readout | Source | Where |
|---|---|---|
| Server region | Game server IP parsed from Roblox's own player log, resolved through `lookup_server_location` on a worker thread and cached per IP | spec loop in `game_overlay.rs` |
| CPU % | Delta of the Roblox process's own CPU time over the sample window via `proc_pidinfo(PROC_PIDTASKINFO)` — instantaneous, and 100 % means one busy core, the same scale Activity Monitor uses for a process | `process_counters` (`game_overlay.rs:467`), `Usage` (`:620`) |
| RAM | `pti_resident_size` of that same process, never system-wide memory | `Usage::sample` (`game_overlay.rs:620`) |
| Ping | Four tiers, in order: the Roblox client's own latency sample from its log (no packets), the public room list's ping for the exact job, a regional-edge handshake in the server's city, then ICMP/RakNet/TCP against the server itself - skipped for `128.116.x.x` relays, which blackhole unsolicited packets. Re-measured every 2 s and cleared when the server changes; `—` until a server is known | `net_probe::preferred_ping`, `measure_ping` (`game_overlay.rs`) |
| FastFlags | Preset derived from the config actually on disk (`Competitive` / `Quality` / `Custom`) plus the exact count of applied flags | `active_preset_name` (`game_overlay.rs:66`) |
| Session / clock | Local monotonic timer and `localtime_r` | `fmt_session`, `local_clock` |

Windows measures the same two numbers through `GetProcessTimes` + `GetProcessMemoryInfo`
(`game_overlay.rs:523`), so the stats panel is real on both platforms.

#### Why the panel could sit empty (fixed in 0.4.22)

There is exactly one overlay renderer: `main.rs` dispatches `--overlay-window` straight to
`overlay_window::run` (`main.rs:44`), and the launcher's manager thread (`game_overlay.rs`)
feeds it a JSON spec. No `NSPanel`, `CALayer`, `NSTextField` or multi-viewport path exists
anywhere in `src/` — `grep` for them returns nothing — so a blank HUD was never a second
renderer winning; it was data never arriving. The broken links:

| Link | What went wrong | Fix |
|---|---|---|
| Log → session state | `inspect_player_log_full` only parsed the join banner **when the FSM state was exactly `Playing`**. macOS logs that do not carry that marker (or that roll it out of the 512 KB tail) came back `Unknown`, so the address in the file was never read | The banner is trusted on its own now: it is only written when a game is really joined (`roblox_process.rs`, `left_game` gate) |
| Watcher → app | `active_server` was only assigned inside `if is_playing`, so the same unrecognised state also blocked delivery | Adopted for every state except the ones that mean *left the game* (`AppAfterPlay` / `AppOnly` / `TrayOnly`), which clear it |
| Network line parser | Fallback required the words "connected to" **and** "server" on one line; the client writes `Connection accepted from 1.2.3.4\|53640` and `UDMUX Address = …` | Explicit marker list, `ip\|port` aware |
| GeoIP | `ipinfo.io` throttles anonymous traffic, `ip-api.com` rate-limits; both failed silently | Third endpoint (`ipapi.co`) plus a `geoip:` line in the log for every failure |
| CPU / RAM | A single short `proc_pidinfo` read was treated as failure and left `--` for the session | Any write large enough for the four fields is accepted |
| Session state vs. loading screen | `inspect_player_log_text` chose `AppAfterPlay` whenever an app-stage marker was newer than the last play marker, and `has_play` was true for **any** log over 32 KB. macOS writes `setStage: (stage:LuaApp)` while the loading screen is up, so a live session could be classified *played, then left* - and the `left_game` gate then threw away the server address sitting in the same file | A join banner that no `returnToLuaApp` / `Entered app session.` follows is `Playing` outright, whatever the app markers say (0.4.28) |
| Stats panel default | `overlay_enabled` defaulted on while `overlay_stats_enabled` defaulted off, so a fresh install showed a region but no CPU/RAM/ping and read as broken | Both default on; the five sub-toggles were already `true` (0.4.28) |

Ping still needs a real server address: with no IP it prints `—` rather than a number for a
website, and the next 2 s tick picks it up as soon as the address is known.

#### Why the launcher did not come back (fixed in 0.4.23)

The Dock dot without a window was never a broken window: it was a process whose window was
ordered out while nothing could restore it. Three links, all in the macOS path:

| Link | What went wrong | Fix |
|---|---|---|
| Hidden window → `App::update()` | With `Visible(false)` (or a minimized window) eframe stops drawing frames, so the `Msg::TrayAction(ShowAndFocus)` the watcher sent was **never polled** - and `ctx.request_repaint()` cannot wake a viewport that is ordered out. The restore code was correct and simply never ran | Restoration is dispatched straight onto the AppKit main thread with `dispatch_async_f` (`tray_macos.rs::dispatch_main`), which works with egui completely idle. `activate_app` there does `[NSApp unhide:nil]`, `setActivationPolicy:Regular`, `deminiaturize:` + `makeKeyAndOrderFront:` per window and `activateIgnoringOtherApps:` |
| Dock click | A Dock click is `applicationShouldHandleReopen:hasVisibleWindows:`. winit does not implement it, so AppKit activated the app, found no window and stopped - the icon kept its dot and every click looked dead | The method is added to winit's **own** delegate class with `class_addMethod` (`tray_macos.rs::install_dock_reopen_handler`), so every other winit callback stays intact. It restores the window immediately, and the watcher is the fallback if the class already had the method |
| Leaving a game | The "game ended" message travelled the same dead channel, and `return_to_launcher` only runs inside `update()`. Nothing at all was watching the game once the window was hidden | The watcher polls every 400 ms while the window is hidden: `set_hidden_for_game(true)` marks a hide *for a game* (a tray hide or `Cmd+H` is never undone), and `game_still_running` re-reads the Roblox process list plus each player log. An empty process list or an explicit `AppAfterPlay`/`AppOnly` state for **every** log restores the launcher in under a second; `Unknown` counts as playing, so the window can never pop up mid-game. (Superseded in 0.5.16: a game tuck is no longer undone when the game ends — only **Open CREBLOX** restores the window.) |
| `--companion` | The headless copy ran under a **Regular** activation policy, so it sat in the Dock with a dot and zero windows - a click activated a process with nothing to show and no reopen delegate | `set_accessory_policy()` keeps it out of the Dock entirely; it still relaunches the GUI from the enclosing bundle when the game ends (`companion.rs::relaunch_launcher`), and its game detection now also accepts `Unknown` + a join banner |

As a last resort, if a process owns **no** window at all (`key_window_count() == 0` after
five seconds of uptime) and the app is activated, the watcher relaunches from the enclosing
`.app` bundle with `open -n` and exits, so a Dock dot always leads somewhere.

#### Why the HUD could be invisible for a whole session (fixed in 0.4.24)

The overlay window is its own process: `main.rs:37` sees `--overlay-window` and calls
`overlay_window::run` **before** the single-instance guard, so the launcher being hidden,
minimised or closed cannot freeze it. There are no egui secondary viewports, no
`show_viewport_deferred`, no `NSPanel`/`CALayer` renderer anywhere in `src/` - the HUD is one
transparent, click-through `NSWindow` (level 1000, all Spaces, `orderFrontRegardless`) drawn
with egui, fed by a JSON spec the launcher rewrites only when something changes (the `In server`
and `Session` rows carry an anchor, and the window ticks them itself).

That architecture was sound; the visibility *condition* was not:

| Link | What went wrong | Fix |
|---|---|---|
| Visibility gate | The overlay only drew when the launcher said `game_active` (`app.rs:4065`), and that flag required `active_roblox_place_id` to be set. The place id only exists when `! Joining game … place N` parses, so **any log the parser could not classify meant `game_active = false` for the entire session** - the window stayed at alpha 0 and nothing was ever drawn, however good the rest of the pipeline was | The overlay now decides for itself: `roblox_process::session_banner_active()` (`roblox_process.rs`) reads each player log and returns true when a join banner exists and the state is not one that means *left the game*. Visibility is `(game_active \|\| session_active) && roblox_running && (in front \|\| grace)`, so either independent signal is enough |
| Window bring-up | `with_active(false)` told winit not to activate the app - and an inactive accessory process is the one winit is least willing to order front, so the window could exist yet never be placed on screen | Removed; `tweak_overlay_window` already sets the level, all-Spaces behaviour and `orderFrontRegardless`, and the accessory policy keeps Roblox's focus |
| Startup failure | `main.rs` ran the overlay with `let _ = run(...)`, throwing away a window-creation error, so a failed overlay looked identical to a running one | The error is logged to `overlay.log` |
| Silent hide | The overlay hid with no trace of why | Every change of visibility logs one line to `overlay.log`: `show=… (edit=…, game_active=…, session=…, roblox=…, in_front=…, grace=…)` |

`overlay.log` (in `~/Library/Application Support/CREBLOX/`) is therefore the first place to
look: `spec loaded (N panels)` proves the data arrived, and the `show=` line names the exact
condition that kept the window hidden.

#### Preview and drag-to-position without a game

*Tray → Edit Overlay Position* starts the overlay process even when Roblox is not running
(`app.rs:4056` only skips the start when editing is off), makes the window accept clicks
(`setIgnoresMouseEvents:NO`, `makeKeyAndOrderFront:`), and draws the real HUD with a
`CREBLOX overlay · preview` panel of **sample** values - clearly labelled, never presented as
live - so there is something to place. Every card has its own dashed box and its own drag
hitbox: move one and only that card moves. `Enter`/Confirm saves every panel's position to
`settings.json` and hands input back to the game (`setIgnoresMouseEvents:YES`), `Esc` reverts.
The per-panel outlines, the active card's accent border, edge guides, its live `x, y` readout
and the Reset/Confirm bar are drawn in `overlay_window.rs::paint_edit`.

#### The frozen event loop, and the two panels that never got data (fixed in 0.4.25)

A real Catalina run produced this, which pins both bugs down:

```text
overlay: overlay window started (pid 14494, panels file overlay-panels-1795676335066070000.json)
watcher: closing Roblox pid 14493 after leaving the game (state Some(AppAfterPlay))
dock: reopen requested while the app had no visible window
dock: reopen requested while the app had no visible window
```

`window: restoring the launcher` never appears - twice detected, never restored.

| Link | What the log proves | Fix |
|---|---|---|
| Hide path | `hide_to_tray` used `ViewportCommand::Visible(false)` = `orderOut:`. An ordered-out window gives winit nothing to do, so `App::update()` stops being called; the `Msg` queued by the watcher and the one queued by the Dock click were **never read**. The watchdog was awake and shouting into an empty room | macOS now hides with `[NSApp hide:]` (`tray_macos.rs::hide_launcher_window`): the app leaves the screen but the window stays ordered in, so the loop keeps ticking and those messages are read |
| Restore path | Nothing on the main thread ever ran the AppKit sequence | `tray_macos.rs::show_launcher_window` logs `window: restoring the launcher` and performs the full sequence - `setActivationPolicy:Regular`, `unhide:`, `deminiaturize:` + `makeKeyAndOrderFront:` per window, `activateIgnoringOtherApps:YES`. The watcher calls it through `dispatch_main`, and `restore_from_tray` calls it directly (`app.rs`), so restoration no longer depends on a frame ever running |
| Hidden vs. invisible | `[NSApp hide:]` keeps windows *ordered in*, so `isVisible` stays true and "no visible window" alone can no longer detect the hidden state | The watcher also checks `[NSApp isHidden]` (`app_is_hidden`), so both the Dock click and the post-game restore fire in either state |
| Server panel | `Server: …` / `ROBLOX STATS` sat on `Server info unavailable` and `Ping --` for the whole session: the parser never matched a line | `ip_from_network_lines` matched only `UDMUX Address` / `Connection accepted from` / `Connected to`. It now matches **`serverId:`**, the line a normal join writes, plus `raknet`; it scans the whole 512 KB chunk instead of the last 600 lines (a long session pushes the connect line far back); it skips loopback/private/link-local candidates so a local UDMUX relay can never be GeoIP'd into `Unknown location`; and `placeId:` / `PlaceId:` is parsed when the `! Joining game … place N` banner is missing |

### Catalina FFI invariants (read before adding any AppKit/libdispatch call)

These are build-breaking rules, not style preferences. `cargo check` cannot catch the first
one, which is why 0.4.25 shipped and 0.4.26 fixed it.

| Rule | Why |
|---|---|
| **Never declare `dispatch_get_main_queue` as an `extern "C"` function.** It is a C *macro* in `<dispatch/queue.h>` that expands to `&_dispatch_main_q`; there is no such symbol to link against | Declaring it compiles, then `ld` fails with `Undefined symbols: "_dispatch_get_main_queue", referenced from creblox::tray::platform::dispatch_main`. Use the real exported global: `static _dispatch_main_q: c_void;` and pass `&_dispatch_main_q` as the queue (`tray_macos.rs::dispatch_main`) |
| `dispatch_async_f` is an ordinary function and may be declared normally | It has been exported since 10.6, so it is safe on 10.15 |
| Every framework symbol must come from a framework actually linked | CoreGraphics, CoreFoundation and `objc` are declared with `#[link(name = ...)]`; anything from AppKit is reached through `objc_msgSend` with a runtime selector, so no 11.0+ symbol can leak in |
| Verify with `cargo build --release --target x86_64-apple-darwin`, not `cargo check` | Only the release build runs `cc`/`ld`; a check-only workflow cannot see a missing symbol. Enforced: `scripts/package-release.sh` calls `scripts/verify-release-link.sh`, which runs that exact build and exits non-zero, so no archive is ever written from a check-only tree |

### The CREBLOX design system (0.4.26)

One token module drives every view. Pages ask for a role - card, control, modal, section,
metadata - and never hard-code a radius, a size or a border colour, so a change here moves
the whole app at once.

| Token | Where | Value |
|---|---|---|
| Spacing rhythm | `theme.rs` | `SPACE_1..SPACE_8` = 4 / 8 / 12 / 16 / 24 / 32 px |
| Radii | `theme.rs` | controls `8 px`, cards and modals `12 px`, pills fully rounded (`RADIUS_PILL`) - `apply_theme` derives the widget and window radii from one `corner_radius` token, so a custom roundness setting still wins |
| Type scale | `theme.rs` | title `28 px` semibold, page header `20 px` semibold, section `14 px` semibold, body `13 px`, helper `12 px`, metadata `11 px`; `font_tabular` is monospaced for every number |
| Roles | `theme.rs:945`, `theme.rs:961` | `Tokens { hairline, hairline_strong, text, muted, accent }`, resolved per frame from the live palette (custom backgrounds and glass still apply) |
| Components | `theme.rs:1003`–`theme.rs:1050` | `page_header`, `section_header`, `paint_status_dot`, `value_pill` |

#### Palettes

| Surface | Dark (Precision Obsidian) | Light (Crisp Studio Alabaster) |
|---|---|---|
| Canvas | `#0B0C10` | `#F6F7F9` |
| Chrome | `#0E1015` | `#ECEEF2` |
| Card / surface | `#12141A` | `#FFFFFF` |
| Raised / hover | `#171A22` | `#EAECEF` |
| Selected / active control | `#1E222C` | `#E2E5EA` |
| Hairline (resting) | `rgba(255,255,255,0.06)` | `rgba(0,0,0,0.07)` |
| Hairline (hover/focus) | `rgba(255,255,255,0.13)` | `rgba(0,0,0,0.15)` |

Semantic colour is reserved for 5 px status dots only (`EMERALD` in game, `AMBER` away,
`CORAL` warning) - never for borders, text or chrome. One accent drives primary actions and
the focused-input ring. No glows, no gradients, no bracket decorations, no emoji icons.

#### What changed in the shared components

| Component | Before | Now |
|---|---|---|
| Game card (`widgets.rs:292`) | 19 px titles, stacked stats row, border that thickened on hover | 13 px body title on one line, one metadata line in tabular figures (`94%` · `12.4K`), hairline border that only changes colour on hover, 52 px reserved text height |
| Stats row (`widgets.rs:141`) | proportional digits, `•` bullets | monospaced digits, 11 px muted labels via `font_meta` |
| Friends strip (`widgets.rs:576`) | 96 px avatars in 108 px cells | 48 px avatars in 72 px cells, 5 px semantic dot with a canvas ring, 1 px ring that never thickens |
| Section headers (`widgets.rs:212`) | 19 px bold, ad-hoc spacing | 14 px semibold through `section_header`, 24 px above / 8 px below |
| Buttons and pills | mixed radii (14, 16, 20) | one `8 px` control radius, fully rounded `value_pill`, `toggle_switch` and `segmented` controls - both painter-drawn, keyboard focusable and motion-aware |

The `+ Add URL` action, Home headers and the friends strip are converted; the remaining
pages inherit the new palette, typography, radii and control metrics automatically because
they draw through `card_frame`, `pal`, `tokens` and this widget set.

What to expect in `~/Library/Application Support/CREBLOX/`: `window: hidden to the menu bar (NSApp hide, event loop stays alive)` when a game starts, `window: game ended while in the menu bar - staying there` when it ends, `window: restoring the launcher` only when you choose **Open CREBLOX**, and `overlay.log` showing `spec loaded (N panels)` followed by a `Server: <city>, <region>` title within a second of the join.

#### Window lifecycle

| Moment | What happens |
|---|---|
| A game starts (`Playing`, or a launch from CREBLOX) | The window is hidden, the Dock icon is dropped (`NSApplicationActivationPolicyAccessory`) and the launcher is marked as tucked into the menu bar. It keeps running: the menu-bar icon, the in-game overlays and the settings stay live. |
| The game ends (`AppAfterPlay`, Roblox gone) | Nothing. CREBLOX stays in the menu bar; a finished game never moves the player's screen or reopens the window. |
| Menu bar → **Open CREBLOX** (also a page shortcut or launching CREBLOX again) | The tucked state clears, the activation policy goes back to Regular and the window is shown, raised and focused. |
| The red close button, not in a game | A normal quit. `CloseRequested` is not intercepted into a menu-bar hide on macOS. |

The transitions are one pure table in `window_lifecycle.rs`, asserted in `vm-tests/tests/window_lifecycle.rs`; `app.rs` applies them and `tray_macos.rs` reads the published flag in the Dock-reopen handler and the reopen watcher.

#### Edit Overlay Position (tray → drag → confirm)

1. **Menu bar → Edit Overlay Position…** (same entry in the Windows tray menu). The overlay
   opens even when no game is running, so the HUD can be placed any time.
2. Every HUD card gets its own dashed box and its own drag hitbox: `CREBLOX OVERLAY`, the
   preview card, `ROBLOX STATS`, the FastFlags card and the game card all move independently.
   The card under the pointer (or being dragged) gets a crisp accent border, the bar shows its
   id and live `X, Y` offset, and guides appear near screen edges. Each card is clamped to the
   visible area on its own, so none can be lost off-screen.
3. **Confirm** (or Enter) saves **every** panel's position to `settings.json`
   (`overlay_panels`, one `{id, x, y}` per card), rewrites `overlay-panels-<id>.json` with
   those offsets, restores click-through and non-activating behaviour, and puts the tray
   item back. **Esc** reverts to the last saved positions; **Reset** puts every card back in
   its corner slot.

Only an offset from each panel's own corner is stored, never an absolute screen position, so
the HUD stays anchored across resolution and display changes. A panel with no saved entry
sits in its corner slot, already stacked clear of the others; a pre-0.5.17 settings file with
one `overlay_offset_x`/`overlay_offset_y` has that offset folded into the server card. The
editor lives in `paint_edit` (`overlay_window.rs`); the answer travels back to the launcher
through `overlay-position.json` (`take_position_result`, `game_overlay.rs`) because the
overlay process owns the pointer while the launcher owns the config.

#### Player Inventory Viewer (`inventory.rs`, `ui/page_inventory.rs`)

Open it from a profile's **•••** menu, a friend's right-click menu (*View Inventory*) or a
party member's context menu. It is one modal over the current page and it never prefetches.
The page keeps its full brightness: the dimming scrim is painted on egui's *middle* layer,
strictly behind the opaque card, so it never darkens the inventory or its own cards.

| Tab | Roblox asset types |
|---|---|
| Accessories | Hat 8, Hair 41, Face 42, Neck 43, Shoulder 44, Front 45, Back 46, Waist 47 |
| Clothing | Classic Shirt 11, Classic Pants 12, T-Shirt 2 |
| Faces & Heads | Face 18, Head 17, Dynamic Head 79 |
| Gear & Animations | Gear 19, Emotes 61, Idle/Run/Walk/Climb/Fall/Jump/Swim 51/53/55/48/50/52/54 |
| Badges & Passes | Badges (`badges.roblox.com`) and Game Passes 34 |

- **Lazy per-tab fetching.** Only the clicked tab is requested, from
  `inventory.roblox.com/v2/users/{id}/inventory/{assetTypeId}?limit=50&sortOrder=Desc`.
  That endpoint names its rows `assetId` / `assetName` (badges and passes use `id` / `name`),
  so `parse_inventory` accepts both spellings; a row with no id is dropped rather than
  becoming `0`. Results are cached per `(user_id, category)` in an 8-entry LRU, so switching
  back to a tab is instant and never repeats a request; a tab already in flight is never asked
  for twice (`needs_fetch`).
- **Privacy is terminal.** A `403` or Roblox's *"User's inventory is hidden"* becomes the
  "This player's inventory is private" state, cached with the tab: no retry loop, no error
  spam.
- **429s back off.** The tab waits out `Retry-After` (non-blocking), shows a quiet notice and
  retries once; other statuses keep their message.
- **Culled grid.** `ScrollArea::show_rows` lays out only the visible rows, so a 5,000-item
  inventory costs the same per frame as a 50-item one.
- **Batched thumbnails.** Only the cards the grid actually laid out are requested, 24 at a
  time, through the thumbnail *metadata* endpoint for their kind
  (`/v1/assets`, `/v1/badges/icons`, `/v1/game-passes` at `150x150`); the `imageUrl`s are then
  downloaded eight at a time on a worker and uploaded as textures, capped at 320 per viewer.
  Cards paint a decoded texture or the type label - never a per-card HTTP request, which used
  to receive JSON and draw a broken-image glyph. Zero ids are never requested.
- **Card actions.** Click opens the catalog page; right-click offers *Open on Roblox*, *Copy
  Asset ID* and, in your own inventory, *Try On*. The full name is the hover tooltip.

`vm-tests/tests/inventory.rs` covers the JSON (a real `assetId`/`assetName` page, badges,
cursors, thumbnail batching), the private and 429 policies and the LRU/in-flight rules without
a network; `screens.rs` renders the populated grid and the private empty state as
`inventory-*.png`, and the navigation rail as `sidebar-*.png` (a label wider than its item box
fails the layout check, which is the `Notificat` clipping).

#### Game Charts: an endless feed (`chart_feed.rs`, `ui/page_charts.rs`)

Charts is not a fixed list. The explore endpoint answers with a handful of sorts, each carrying
games, plus a `nextSortsPageToken`; the page follows that token for as long as one comes back
and shows *"End of chart"* only when the API sends no cursor.

- **Prefetch two rows early.** The grid reports when its bottom is within ~2.5 rows of the
  viewport (the grid's `GridView::near_end`, from its measured row height), and the page requests
  the next cursor then. One request is in flight at a time, keyed by the cursor it was started
  for, so a fling cannot fire the same page twice.
- **Back-off that never locks up.** A `429` stores the server's own `Retry-After` (clamped
  1–120 s) and the footer says when it will resume; the feed retries by itself afterwards, and
  the **Retry** link clears the window immediately. Any other failure keeps its message and
  waits for that link instead of looping.
- **No duplicate cards.** `ChartFeed` owns a `HashSet<u64>` of `universe_id`s; a game that
  arrives again under another sort or page is dropped. A page that only repeats games ends the
  feed, so a cursor that cycles cannot spin.
- **Flat cost as the list grows.** `wide_grid` asks `visible_rows` which rows the clip rect can
  show and builds only those; every other row only reserves its measured height, which keeps
  the scrollbar honest. The first unmeasured frame uses the card's image height as the row
  estimate instead of building thousands of cards, and the measured height replaces it at once.
- **Formatted on arrival.** Player counts and like ratios are written into the game when it is
  parsed (`fill_labels`), so a drawn card reads strings instead of formatting numbers.
- Thumbnails are still requested through the launcher's capped loader and
  `enforce_ram_cache_budget`, so scrolling deep does not grow RAM without bound.
- **Type-to-filter.** The Players / Like % / Visits pills are real `TextEdit`s whose `String`
  lives in the app (`chart_feed::FilterBox`), not in the frame. Typing applies live (`1.5k`,
  `2m`, `45%` and `1,250` all parse) and is never overwritten while the caret is in the box:
  only an actual slider drag (while unfocused) or the caret leaving normalizes the text.
- **Min *and* Max players.** `Players: [Min] - [Max]`: the minimum has a rail beside it, the
  maximum is the pill past the en dash. An empty, `Max` or `0` ceiling
  (`FilterBox::edited_ceiling`) means no upper limit, so `<= 500` or `<= 5,000` is one number
  away. Clear empties both pills along with Like % and Visits.
- **Typed numbers are exact and unclamped.** `parse_filter_amount` takes plain digits,
  separators and `k`/`m`/`b`, and the filter keeps the value - `10` filters by 10, `500K` by
  500,000. Only the rail's thumb is bounded: `rail_position(value, rail_max)` is a display copy
  clamped to the slider's span, so egui's own snap-to-step and range clamp can no longer rewrite
  a typed value (which used to turn `10` into 0 and `500K` into `100K`). `in_player_range`
  keeps the band inclusive at both ends.
- **Centred pills.** A filter pill paints its own rounded frame and hosts a frameless text box
  in a centred, justified child with `TextEdit::align(CENTER_CENTER)`, so a two-character value
  sits in the middle of the box instead of the top-left corner - hint text takes the same
  alignment, which is how `Min` / `Max` read as centred placeholders.

`vm-tests/tests/charts.rs` covers the page decoder, a 1,250-game cursor walk, cross-page and
cross-sort dedupe, the in-flight/`429` guards and the viewport row window.

#### Why the overlay costs almost nothing

- **Event-driven repaints** (`overlay_window.rs:1959`): 16 ms only while dragging. With a
  live session timer on screen the next frame is scheduled for the exact milliseconds left
  until its next whole second, so the clock ticks on the boundary and the overlay wakes once
  per second with nothing in between; without one, 500 ms while the HUD is on screen and
  1000 ms while it is hidden. The previous build repainted every 150 ms *and* ran a 400 ms
  heartbeat thread, i.e. ~9 transparent composites a second while idle.
- **No per-frame text layout.** Every label and value is measured once per spec change and
  cached (`relayout`, `overlay_window.rs:934`); `paint_layout` (`:1071`) only translates and
  draws those galleys.
- **A window the size of the HUD.** With text panels only — no crosshair, no picture — the
  window shrinks to the HUD's bounding box instead of covering the game, so Catalina
  composites a few hundred pixels rather than a full-screen transparent quad.
- **One syscall per second** for CPU/RAM instead of forking `/bin/ps`, and every region
  lookup, game lookup and ping runs on a worker thread, never on the UI thread.

### 2.6 Memory, refresh and scroll discipline

The launcher is built to stay flat while the user scrolls all day, and to give memory back the
moment it is not being looked at.

| Mechanism | Rule | Where |
|---|---|---|
| RAM ceiling | Uploaded textures, decoded images, VP8 preview frames and the 3D avatar scene are all charged their real bytes. `plan` drops the cheapest cache first (video, avatar, profiles, then the page's own pictures) so an endless scroll cannot sit above 192 MB, and a tray tuck leaves every tracked cache at zero. Settings -> Performance prints the same total. | `ram_budget.rs` |
| macOS memory pressure | The dispatch source only records a level and wakes egui, because a flush may not drop textures mid-frame. The next frame turns `Warn` into `Flush` and `Critical` into `DeepFlush`, debounced for 30 s, and does nothing while the launcher already lives in the menu bar - the pending level is considered again when the window is shown. | `memory_pressure.rs`, `memory_pressure_macos.rs` |
| Automatic refresh | One switch (`auto_refresh`) gates every periodic fetch: game lists, player counts and friends activity only refresh on load, tab change, filter change or an explicit refresh when it is off. A thumbnail already in RAM is load-once: refresh, tab changes and scrolling back never re-fetch it. | `refresh_policy.rs` |
| Scroll pacing | A decaying estimate of how fast the page is moving suppresses hover animations, tooltips and preview lookups while the content flies past, and restores them the moment it settles. A per-frame budget also caps how much decoded avatar work a single frame adopts. | `scroll.rs` |
| Thumbnail lanes | Two LIFO lanes - cards inside the viewport, then two lookahead rows - pruned against the frame's visible set, so an id the user scrolled past is cancelled before its request is sent, and the workers re-check that same set before a fetch and before a decode. 100 ids per `thumbnails.roblox.com` call, 8 keep-alive download workers, a 256x144 request and decode target (never a 512x512 cover), and nothing ever touches the disk. Once uploaded, a texture is load-once: a card on screen touches it every frame, and the 64 MB byte-capped lane evicts only off-screen pictures while over the cap. A re-resolved URL whose CDN signature merely rotated keeps the entry it already has, and a genuinely new picture is bridged through `thumb_alias` until the replacement is uploaded, so no loaded card ever flashes a placeholder. | `thumb_pipeline.rs`, `thumb_alias.rs` |
| Stale-while-revalidate | A refresh folds the fresh answer into the cards already on screen by `universe_id`; a failed or empty answer leaves the visible list untouched rather than blanking it. | `live_refresh.rs` |

### 2.7 Party: play in the same server

The Party bar sits at the top of **Home** (`ui/party.rs`). *Create Party* opens an ephemeral
room; *Join* takes a `CRB-…` invite code, or a `creblox://party/<code>` link the process was
started with. The bar then shows the room label, every member with their status (*Ready*,
*Launching*, *In game*), the Ready Check / Game Vote board, and one button that joins the
server the host is playing in.

The design constraint is that there is nothing to deploy and nothing to sign up for:

| Rule | How |
|---|---|
| **The host is the server** | Create Party binds a TCP listener inside the launcher process (UPnP asks the router for a port for up to 5 s, then falls back to LAN), and guests dial it directly over a WebSocket. A CREBLOX-only magic header and a per-room token are required before the handshake completes, so a stray HTTP client is refused at the door. |
| **Nothing runs when idle** | One dedicated worker thread blocks on its command channel; no listener, socket or timer exists until a party is created or joined. While a party is open it wakes every 25 ms and reads each socket with a 1 ms timeout - a handful of syscalls a second, and nothing at all once the party closes. |
| **No Roblox credentials on the wire** | Members are identified by public user id, name, display name and headshot URL. The launch ticket and `.ROBLOSECURITY` never leave the machine: each member's own client joins the same `(place id, job id)`. |
| **Bounded and honest** | `MAX_PARTY_SIZE` is 8; a ninth friend is refused rather than silently dropped. A keepalive every 5 s, a silent peer dropped after 5 s (guests ping every 2 s) and a 16 s reconnect backoff bound every stale state. |
| **A party survives a closed port** | When the host cannot be dialled (CGNAT, strict router, refused port mapping) members keep the party alive by polling the host's public Roblox presence every 4 s and launching into whatever server the host enters. The bar says the direct link is down instead of pretending it is connected. |
| **Capacity-aware server selection** | A party launch lists public servers for the place, ranks the rooms that can take the whole party (ping and free slots, not just "not full"), fetches another page only when page one has nothing, and explains the failure when no room fits. A late joiner is checked against how many slots are actually left. |
| **Party overlay** | Settings -> Overlay HUD -> *Party overlay* draws the member strip inside the game: 60x60 headshot tiles with a 2 px outline, green in this exact server (place *and* job id), grey while loading or waiting in the lobby, red for 30 s after the connection drops. |

`vm-tests` runs the real socket code over loopback (`party_loopback`, `party_cross_platform`,
`party_follow`, `party_slots`, `party_capacity`, `party_board`, `party_hud`): create, join,
roster changes, kicks, a host that disappears, presence fallback, and a macOS-tagged client
talking to a Windows-tagged host.

### 2.8 Server hop

Mid-game, the tray's **Server Hop** submenu (`server_hop.rs`) moves the player to another public
server of the same experience without touching the browser:

| Mode | Ranking |
|---|---|
| **Quick Hop** | Any joinable server that is not the one being played. Three pages are fetched and one is picked at random. |
| **Least Players** | Fewest players first, then lowest ping. One ascending page is enough to find the emptiest room. |
| **Lowest Ping** | Lowest reported ping first, falling back to Quick Hop when Roblox publishes no ping for the experience. Three pages are fetched, because ping telemetry only appears on busier pages. |

Servers that are full, unjoinable, the current server, or were seen in the last few minutes are
dropped before ranking. The running client is closed **only after** a target has been chosen, so
a failed lookup never costs the player the game they are in, and a 45 s window suppresses the
"you left the game" restore while the old client exits and the new one joins. The submenu is
disabled unless the log watcher has published a live session (place and job id).

### 2.8a Matchmaker (best server at launch)

With **Matchmaker** on (Settings → Performance), Play lists the place's public servers, drops
the ones that cannot be joined - full, above the preferred region's ping ceiling, or on the skip
list - and joins the one with the lowest ping, using free seats to break a tie (`matchmaker.rs`).
Nothing is closed and nothing launches until a target has been chosen, so a failed lookup leaves
a running game untouched.

| Setting | What it does |
|---|---|
| **Use the best server when I press Play** | Off by default: every Play is a normal launch. On: Play goes through the Matchmaker. |
| **Preferred region** | The same latency bands as the server browser's region filter (Close / Same region / Long distance), stored as a ping ceiling. A server reporting a higher ping, or none, is not chosen. |
| **Skipped servers** | Job IDs that are never chosen, even when they rank best. Add one with **Skip in Matchmaker** under any server row; **Clear list** empties it. |

**Join best server** on a game page runs the same lookup whatever the Play mode is. When no
server qualifies the launch falls back to the normal one and the status line says why (for
example `No server qualified of 12 listed (9 full, 3 over 60 ms) - launching normally`). A party
host with members still coordinates one server for the whole party, as before.

### 2.8b Process priority

Settings → Performance → **Process priority** asks the OS to schedule the Roblox game process
above normal work. The choice is applied to every Roblox process the launcher sees, including a
second copy started by multi-instance, and can be changed while a game is running.

| Choice | Exact request |
|---|---|
| **Default** | Normal scheduling (nice `0`; normal priority class on Windows). |
| **Above normal** | nice `-5` (above-normal priority class on Windows). |
| **High** | nice `-10` (high priority class on Windows). |

The launcher never substitutes a different value. macOS only lets an administrator lower a
process's nice value, so **Above normal** and **High** are normally refused for a user-owned game
process; the status line and a notification then say which value was refused and why, and the
game keeps the priority it had. Windows uses the matching priority class instead. This tunes
scheduling only: no affinity and no efficiency mode.

### 2.8c Launcher shortcuts

Settings → Extras → **Launcher shortcuts** writes a normal launcher file to a folder you choose.
It opens **CREBLOX**, **Roblox**, or one game by place ID, under any name.

| Choice | Result |
|---|---|
| **.app** | A small app bundle with the name and, optionally, any PNG, JPEG or ICNS image as its icon. |
| **.command** | A plain executable shell script. Finder shows the Terminal icon, so use .app when the icon matters. |

The icon is converted locally with `sips`/`iconutil`; the image is never uploaded. A new shortcut
never overwrites an existing file (`Game.app`, then `Game 2.app`). The target is resolved through
LaunchServices (`open -a` for the installed CREBLOX or Roblox bundle) or the
`roblox://experiences/start?placeId=…` URI for a game. The chosen folder must exist and must not
be inside any `.app` bundle, so `Roblox.app` and `CREBLOX.app` are never modified and their
signatures stay valid. macOS only in this release; Windows remains paused.

### 2.8d Roblox bundle safety (Settings → Assets)

**Settings → Assets → Roblox bundle safety** is the new home for anything that can touch
`Roblox.app`. Assets is the last row of the Settings rail, after Extras. This release ships the
backup/restore/re-sign service, not a content edit.

| Piece | Behaviour |
|---|---|
| **Backup** | Before a content override changes a file, its original is copied to `~/Library/Application Support/CREBLOX/roblox-backup/<roblox-version>/files/…` and recorded in `manifest.json` with its SHA-256 and size. An existing backup is never overwritten, so the saved copy stays pristine after a second edit. |
| **Verify** | The card re-hashes every saved copy and the matching file in the bundle: unchanged, modified (an override is applied) or damaged. A damaged saved copy is reported and never written over Roblox. |
| **Restore** | One click restores only the paths listed in the manifest, verifies each restored hash, then re-signs. Files CREBLOX did not back up are untouched. Restore is refused while Roblox is running. |
| **Re-sign** | `xattr -dr com.apple.quarantine` plus `codesign --force --deep -s -` on the bundle; both failures are surfaced. |
| **Roblox updates** | The installed version comes from `Contents/Info.plist` (XML or binary, read with `plutil` when the plist is binary). Backup sets for versions that are no longer installed are dropped on the next check, and only folders with a matching manifest are ever removed. If the version cannot be read at all, the set is stored under `unversioned` and is never pruned, so an edit can always be undone. |
| **Scope** | Only relative paths inside the bundle are accepted: no absolute paths, no `..`, no symlinks. Account data and cookies are never read or written. Every action runs on a worker thread. |

No content override ships in 0.5.102. The card shows the detected bundle, its signature, the
backups for the current Roblox version and the integrity report, and offers **Restore backups**
and **Re-sign Roblox.app** when there is something to do. The opt-in local content browser with
preview follows in the next release and calls this service before writing.

### 2.8e Asset proxy (Settings → Assets)

**Settings → Assets → Asset proxy** is the first card in the Assets section, above **Roblox
bundle safety**. It is off by default: while the master switch is off there is no listener, no
proxy thread and no open socket.

| Piece | Behaviour |
|---|---|
| **Routing** | **Launch with proxy** is the default: Roblox is started once with the conventional proxy variables aimed at `127.0.0.1:58444`, the same method Fleasion v2.4 made its macOS default. Nothing outside that process changes, so there is no system state to restore. **System proxy** is the fallback: `networksetup` points every enabled service at the listener, but only while Roblox launches or runs. |
| **Save and restore** | Before the first `networksetup` change the previous values for every service are written to `asset-proxy/system-proxy-restore.json`. They go back when Roblox exits, when the proxy is turned off, when CREBLOX quits, and at the next start if CREBLOX crashed. A watchdog restores them at once if the listener stops answering, or if Roblox never starts. **Repair network settings** also turns off a loopback proxy left behind by another tool when its port is closed. |
| **Certificate** | One root certificate per machine (`CREBLOX Asset Proxy CA`) plus a short-lived leaf (90 days) issued on demand for each host. The key lives at `~/Library/Application Support/CREBLOX/asset-proxy/creblox-proxy-ca.key` with mode 0600 and never leaves the Mac. Trusting it is a separate, explicit step: the card warns first, then macOS asks for an administrator password and stores the root in the System keychain, trusted for SSL only. **Remove certificate** runs on request and when the proxy is turned off; if macOS still trusts it afterwards, the card says so. The keychain alone is not enough for Roblox — it validates against its own CA files; see §2.8f. |
| **Scope** | Only Roblox asset and telemetry hosts are decrypted. Every other `CONNECT` is a blind tunnel. For a Roblox host the upstream TLS handshake is completed before anything is decrypted; if it fails (a pinned certificate, a corporate proxy, an unexpected protocol) the connection is tunnelled once, with no retry and no downgrade. |
| **Telemetry blocking** | **Settings → Assets → Traffic and capture** (below the Asset proxy card) has its own switch, off by default. Requests to `ecsv2`, `telemetry`, `metrics`, `monitoring`, `tracing` and `events.roblox.com` are answered locally with an empty 403 so they never leave the Mac; the card lists every host with its hit count for the session. Asset downloads and game traffic are unaffected. The switch applies to the running listener immediately. |
| **Capture list** | The same card can keep the newest 300 responses in RAM: type, asset id, host, path without its query, size and, for PNGs up to 4 MB and 8 megapixels, a decoded thumbnail. Thumbnails share a 48 MB budget and are dropped oldest first; turning capture off clears the list. The list is searchable by type, host or path, filterable by asset type, and **Clear list** empties it. The optional disk cache writes captured asset files to `asset-proxy/cache/`, capped at 256 MB with **Clear disk cache**. Cookies, tickets, tokens and request headers are never captured. |
| **Replace** | **Settings → Assets → Replacements and strips** maps an asset id to a PNG, JPEG or WebP file. The file is validated before the rule is saved — format from its header, at most 8 MB and 4096 px on a side — and served from disk with the right content type, so the game never contacts Roblox for that id. **Choose image...** opens the native picker; a path can also be typed. |
| **Strip** | The same card can strip one asset id by category: textures and decals are answered with a valid 1×1 transparent PNG, while meshes, animations, audio and other types get `204 No Content` (there is no valid empty form for those). The card says so, because some games will not render a stripped mesh. |
| **Rule list** | Every rule shows its asset id, what it does, a switch and **Revert**; **Disable all** turns the whole list off without deleting it. Rules persist in `asset-proxy/asset-rules.json`, are capped at 200, and apply to the running listener as soon as they are saved. |
| **Diagnostics** | The card shows the listener, routing method, system-proxy state, certificate state, **CA in Roblox bundle** (per file, with certificate counts), **CA in keychain**, the CA bundle handed to Roblox (source, certificate count, root present), the **last CA step** with its exact result, every recorded **TLS reset** with its alert, requests seen (intercepted vs tunnelled vs blocked), the last error and a note. **Test connection** does a real TLS handshake through the listener to `assetdelivery.roblox.com`, validates the certificate against the CREBLOX root (SAN, serverAuth EKU, chain, validity) and reports success or the exact failure, including the alert type; **Copy diagnostics** copies a redacted report (no addresses, no query strings, no tokens) and says "no Roblox traffic seen yet" until a launch reaches it. |
| **Fleasion** | If Fleasion is running, CREBLOX does not route Roblox at all: launching the game says so instead of fighting over the same listener, and a system proxy CREBLOX had changed is put back the moment Fleasion appears. When Fleasion quits, the next launch uses CREBLOX's routing again. The card and the diagnostics name the state. |
| **Not in this release** | Nothing else from the proxy plan; no content override ships in this release. The CA step in §2.8f is opt-in and only runs when you ask for it. |

### 2.8f Trust CA in Roblox (Settings → Assets)

Roblox does not use the macOS keychain for its asset connections: it validates against the CA
files bundled inside its own app. Trusting the CREBLOX root in the keychain is therefore not
enough, and 0.5.105 showed exactly that on a real Mac (intercepted connections reset, 0 bytes,
while tunnelled connections worked and the keychain said trusted).

| Piece | Behaviour |
|---|---|
| **Turning it on** | **Settings → Assets → Asset proxy → Trust CA in Roblox...** opens a plain-language warning; **Add the CA to Roblox** is the second click. The step is off by default and nothing touches `Roblox.app` until you do this. |
| **What is written** | Only `Contents/Resources/ssl/cacert.pem` and `Contents/MacOS/RobloxPlayerInstaller.app/Contents/Resources/ssl/cacert.pem`. Each is copied to the normal `Roblox bundle safety` backup store first, then the CREBLOX root is appended inside a marked `# CREBLOX Asset Proxy CA` block. A file that already contains the block is left alone. No other file in the bundle is read into a write path. |
| **Every result is shown** | Each file gets its own outcome: added and read back verified, already present, or **FAILED** with the file path, the reason and the `errno` where the OS supplies one. After a successful add the card re-reads both files and reports the CREBLOX marker and certificate count per file. The last step is kept next to the buttons and in **Copy diagnostics**, including across restarts. A click is never dropped while a status check is running: it is queued and runs when that check answers. |
| **Why it used to do nothing** | The step needs the installed Roblox version to key its backups. 0.5.108 read `Contents/Info.plist` as UTF-8 text, but Roblox ships a **binary** plist, so version detection failed on a real Mac and the whole step stopped before its first backup — leaving no `roblox-backup/` folder and no visible outcome. 0.5.109 reads the plist with `plutil`, falls back to a dotted version token in the binary object table, and if no version can be found uses the non-prunable `unversioned` key instead of refusing. |
| **Signing** | After the append, `codesign --force --deep -s -` re-signs the app ad hoc and the quarantine attribute is cleared, both through the existing `roblox_bundle` code. If macOS refuses either step, the exact error is shown and the CA is reported per file. The whole step is refused while Roblox is running, and the buttons say why. |
| **Removing it** | **Remove CA from Roblox** in the same card restores both files from the backup, verifies each SHA-256 against the manifest, re-signs, and reports how many files were restored. It also runs automatically when the proxy master switch is turned off. If restoration fails, the card says **the CA is still in the bundle** and the files are left for a retry rather than silently half-restored. **Restore backups** in Roblox bundle safety also turns the switch off, so the next check does not quietly re-add the CA. |
| **Roblox updates** | `asset-proxy/roblox-ca.json` records the Roblox version that was edited. On launch and on the Assets card's periodic check, if the installed version differs and the feature is still on, the CA is re-applied to the new bundle and the card says so. If the feature is off, nothing is re-applied. |
| **Launch CA bundle** | The bundle behind `CURL_CA_BUNDLE` and `SSL_CERT_FILE` is built from Roblox's own `Contents/Resources/ssl/cacert.pem` plus the CREBLOX root, not from the Mac's system list. Roblox 0.660 **does not honour** those variables: with both set it still reset intercepted connections at 0 bytes while tunnelled ones worked, which is why the keychain was not enough and why 0.5.109 stopped relying on them. They remain a harmless compatibility fallback for any component that does read libcurl's variables; the trust that makes interception work is the marked block in Roblox's own files. The diagnostics name the source, certificate count and whether the root is in the built bundle. |
| **Why Roblox rejects the chain** | **Copy diagnostics** prints the SHA-256 of the root this build signs leaves with beside the certificate inside each CA file's CREBLOX block (`matches` / `DOES NOT match`), a strict PEM parse with line numbers, the exact bytes on each side of our block, and the CA-file path and failure counts from Roblox's own newest player log. Read-only; see §2.8r. |
| **Verification** | Leaves are issued for 90 days (the root keeps 397), with a SAN for the requested host, the serverAuth EKU and a chain to the CREBLOX root. **Test connection** proves the listener completes a real TLS handshake with that certificate; the vm suite checks the same properties with rustls' WebPKI verifier, including a wrong-host rejection and expiry after the window. The vm suite also lays out a temporary `Roblox.app` with both CA files, runs the real add code, and asserts both files change, both backups hold the original bytes, the manifest lists both, and a deliberately unreadable file is reported by path while the other still changes. |
| **Not verified here** | A real Mac is still needed for the administrator prompt, the actual `codesign` result, the `plutil` read against Roblox's shipping `Info.plist`, and whether Roblox accepts the edited bundle. See the release notes. |

### 2.8g Proxy launch that joins (0.5.110)

| Piece | Behaviour |
|---|---|
| **Normal launch** | One LaunchServices handoff: `/usr/bin/open -a /Applications/Roblox.app "roblox-player:1+launchmode:play+gameinfo:<ticket>+launchtime:<ms>+placelauncherurl:<encoded URL with placeId%3D...>"`. `open` starts or activates Roblox and delivers the URI; Roblox performs the join itself. |
| **Proxy launch** | The **same single `open` handoff with the same URI**, with the proxy environment added around it: `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, their lowercase forms and `NO_PROXY`/`no_proxy` pointing at `http://127.0.0.1:<port>`, plus `CURL_CA_BUNDLE` and `SSL_CERT_FILE` when the launch CA bundle exists. With `-n` when multi-instance is on. No URI is ever passed to the player binary as an argument any more. |
| **How the environment reaches the app** | `open --env KEY=VALUE` when this macOS supports it (probed with `open -h`), otherwise `launchctl setenv` for each variable, `open`, a short settle delay, then the previous session values are restored. Either way the URI is delivered by `open`, so the handoff that performs the join is intact. |
| **Why the direct spawn is gone** | 0.5.109 and earlier fell back to `RobloxPlayer <uri>` when `open --env` failed. That starts the client without the LaunchServices URI delivery: Roblox showed its home page and never joined, and the watcher then closed it. The fallback was the reported regression. |
| **Passthrough** | While the CREBLOX CA is **not** in both of Roblox's CA files, the listener decrypts nothing: every `CONNECT` is dialled and tunnelled byte-for-byte, so a launch behaves exactly like a normal one. The card and `Copy diagnostics` say `Interception: pass-through — <reason>`. |
| **Startup hosts** | `auth`, `login`, `www`, `apis`, `clientsettings*`, `games`, `users`, `avatar`, `thumbnails*` and the rest of Roblox's startup surface are never decrypted, whatever switches are on. Fail open: if the upstream handshake, leaf issuance or server TLS setup fails for an asset or telemetry host, that same connection is tunnelled once, with no retry. |
| **No early close** | After any proxied launch the watcher and the companion keep every Roblox process for the first **60 s**. After that, a CREBLOX Play whose log never reached a game (`Playing`) and never returned to the app (`AppAfterPlay`) counts as an **unresolved session** and is still not closed. Every close writes `close: Roblox pid <pid> — <reason> — state <state>` to `log.txt`, and the guarded case writes `close: keeping Roblox pid <pid> — <reason>`. The companion's own leave-game close has the same 60 s guard. |
| **Launch without proxy** | A second button under **Play** on Game Details, shown whenever the proxy master switch is on. It asks for exactly one launch to skip routing, keyed to that place id and valid for two minutes; a normal Play clears any pending bypass. The routing is not changed in Settings. |
| **Copy diagnostics** | Adds `Launch: place <id> — <method> (<proxy|no proxy>) — in-game: <yes|not seen> — closed: <reason> (<state>)` and the interception mode with its reason. Only the place id is recorded: never the URI, ticket, cookie or any address. |
| **Not verified here** | This VM has no Mac and no Roblox client, so the actual join, `open --env` availability on 10.15.7, `launchctl` inheritance and the watcher against a real client are **not** proven by the build. The loopback tests prove the tunnelling and interception decisions; the release notes say what needs a real Mac. |

### 2.8h A chain Roblox accepts (0.5.111)

The listener presented a leaf whose subject was the authority's own name, so the OpenSSL inside
the Roblox client read the depth-zero certificate as **self-signed** (error 18) before it ever
looked at the chain: the handshake verified against the CA, then the client dropped it, and every
intercepted connection ended with *peer closed connection without sending TLS close_notify*.

| Piece | Behaviour |
|---|---|
| **Leaf subject** | `CN=<host>` plus `O=CREBLOX`, never the authority's `CN=CREBLOX Asset Proxy CA`. The issuer is still the authority, so the chain is unchanged and only the name that confused OpenSSL moved. |
| **Keys** | RSA-2048 for the root and for every leaf. ring signs with RSA but cannot generate a key, and `aws-lc-rs` would have to compile C for the macOS target, so key generation is `rsa`'s and the PKCS#8 it writes is loaded back into rcgen/rustls through the same ring backend. One leaf key serves every host; the certificate binds the host, not its key. |
| **Profile** | Root: `CN=CREBLOX Asset Proxy CA`, `O=CREBLOX`, `CA:TRUE` critical, `keyUsage` keyCertSign + cRLSign + digitalSignature critical, a subject key identifier, ten years. Leaf: `CN=<host>`, `O=CREBLOX`, issuer the root's exact subject, `CA:FALSE` critical, `keyUsage` digitalSignature + keyEncipherment critical, EKU serverAuth, its own subject key identifier and an authority key identifier naming the root's, 825 days. Both start five minutes in the past, so a Mac whose clock is slightly behind still sees them as valid. |
| **Leaf reuse** | One leaf is cached per host and reused only while its CN, issuer and key identifiers still belong to the root this process serves; replacing the root drops the whole cache with it. |
| **Version** | The client-facing side is capped at **TLS 1.2** by default, the version the Roblox client's bundled stack negotiates, so a handshake cannot land on a 1.3 path it has not been exercised against. The ceiling is the `proxy_tls_max` setting (`1.2` or `1.3`), and **Copy diagnostics** prints the value in force: `TLS: max TLS 1.2, ALPN http/1.1 only`. |
| **ALPN** | `http/1.1` only. A client that also offers `h2` is answered with `http/1.1`, never with a framing this listener does not implement. |
| **Allowlist** | `assetdelivery`, `assetgame`, `contentdelivery`, `data` and the `rbxcdn.com` CDN (including `fts.rbxcdn.com`) are decrypted; telemetry hosts are decrypted only to be blocked. Sign-in, `www`, `apis`, settings, games, users, avatar and every other startup host stay blind tunnels. |
| **Root rotation** | The root's metadata is version 2, so a version 1 (ECDSA) root from 0.5.110 or earlier is replaced on the next start. Its keychain trust is dropped first, and trusting the new certificate removes any CREBLOX certificate already there, so exactly one root remains. **One approval is needed again:** Settings → Assets shows *Not trusted* until **Trust certificate** is pressed. The block inside Roblox's own CA files is refreshed on the next start while that switch is on (or with **Add CA to Roblox**). |
| **Trust check** | Trust means the keychain holds *this machine's* certificate, compared by bytes, not merely one with the CREBLOX common name: an older root left in the keychain can no longer make the card say "Trusted". |
| **Roblox CA files** | A CREBLOX block written for an older root is **replaced** by the current root (pristine backup kept, bundle re-signed, read back and verified) instead of being reported as already present, and interception stays pass-through until the root inside both files is this machine's. |
| **Copy diagnostics: connection log** | The last 20 intercepted connections, newest last, each one line: the allowlisted `CONNECT` host and SNI, the handshake result (rustls' error and alert when it failed), TLS version, ALPN, requests served, plaintext **bytes after the handshake** in each direction, and who closed first (`client`, `upstream`, `timeout`, `proxy`). Only allowlisted host names are recorded — everything else prints `(not allowlisted)` — and no address, URI, query, cookie or body is ever copied. The log and the counters are cleared when the proxy starts. |
| **Copy diagnostics: self-test** | A rustls client that trusts **only this machine's root** opens the listener, handshakes and sends one `GET /` to `assetdelivery.roblox.com`, so `Self-test: passed — HTTP 200 from assetdelivery.roblox.com over TLSv1_2, ALPN http/1.1, N bytes back` is evidence about the whole path rather than about a certificate. It runs on its own thread after the listener binds, so turning the proxy on never waits on the network, and the line stays in diagnostics while the proxy is off. |
| **Test connection** | Names the negotiated version beside the leaf size: `TLS handshake with <host> succeeded (TLSv1_2, leaf N bytes, chain trusted for the host).` |
| **Not verified here** | No Mac and no Roblox client in this VM, so the real handshake through the game's own TLS stack, the keychain approval and the bundle re-sign are **not** proven by the build. The loopback tests prove the leaf names, the RSA-2048 keys (modulus parsed from the SPKI), issuer-equals-root-subject, `CA:FALSE`, serverAuth and the SAN, the 1.2 negotiation, the rotation, the stale-block replacement, the connection log and the self-test. |

### 2.8i Proxy evidence and the Roblox cache (0.5.112)

The 0.5.111 certificate is accepted on a real Mac, but every proxied connection there ended
`requests=0 in=0 out=0 closed=client`: the `CONNECT` is answered, the handshake finishes, and
then the client sends nothing at all. This release makes that visible where the user is
already looking, and adds the one thing that can rule Roblox's own download cache out.

| Piece | Behaviour |
|---|---|
| **Interception is counted at the request** | `Stats::intercepted` now moves when the **first request** is read, not when a `CONNECT` is answered, and a separate `handshake_no_request` counter counts the sessions that stop in between. The traffic line reads `N request(s): I intercepted, T tunnelled, B blocked. H handshake(s) finished without a request.`, and **Copy diagnostics** prints `Handshakes with no request: H`. |
| **The per-connection log is on the card** | Settings → Assets → Asset proxy → **Diagnostics** lists the same last 20 records Copy diagnostics prints, newest first: `#n host · handshake ok, N request(s) · TLS version · in x out y · closed by …`. A failed handshake is red, a handshake that carried no request is orange. |
| **Clear Roblox cache** | Settings → Assets → Asset proxy → inside the **Asset proxy** card, on the row beside *Clear disk cache* → **Clear Roblox cache**. Greyed with *Quit Roblox first.* while the client runs, and the action re-checks. Moves `rbx-storage`, `rbx-storage-sc`, `rbx-storage.db`, `rbx-storage.db-shm`, `rbx-storage.db-wal` and `rbx-storage.id` from `~/Library/Roblox` into `~/Library/Application Support/CREBLOX/roblox-cache-backup/<YYYY-MM-DD-HHMMSS>/`. It **renames**, never deletes, and never touches `InExperience_cache` or `UniversalApp_cache`. The exact result (`Moved 6 item(s) to …`, or each item that failed and why) is shown under the buttons. |
| **Restore cache** | Beside it. Moves the newest backup back into `~/Library/Roblox`, refuses to overwrite anything Roblox has recreated since (that item stays in the backup and is named in the result), and removes the backup folder only when it is empty. Runs on the action worker thread, never on the UI thread. |
| **Self-test entries** | The self-test's request carries `x-creblox-self-test: 1`, so its capture row is labelled `self-test` instead of passing for a game asset. **Test connection** only completes a handshake, so it produces no capture entry to label. |
| **Not verified here** | No Mac in this VM: move and restore are proven on temp folders, and the new rows compile but were not looked at. Nothing here claims to fix the `requests=0` session itself. |

### 2.8j The privileged helper's control channel (0.5.113)

A `CONNECT` that is answered and then goes quiet cannot be fixed from inside the proxy: if the
client never writes a request, there is nothing to forward. The next routing mode (a Fleasion
style **Hosts redirect**) needs root — `/etc/hosts` and a listener on port 443. This release is
only the privileged part's plumbing, so it can be reviewed before it is allowed to touch anything.

| Piece | Behaviour |
|---|---|
| **Install helper** | Settings → Assets → Asset proxy → inside the **Asset proxy** card, above **Diagnostics** → **Hosts redirect helper** → **Install helper...** opens a warning panel that lists exactly what root buys (*edit /etc/hosts*, *listen on port 443*), then **Install helper** triggers macOS's own **administrator prompt**. One prompt runs one script: copy the running binary to `/Library/PrivilegedHelperTools/com.creblox.helper`, write `/Library/LaunchDaemons/com.creblox.helper.plist` (root:wheel, 644), `launchctl load -w`. |
| **Catalina** | The job is loaded with `launchctl load -w`, the 10.15 spelling; `launchctl bootstrap`/`bootout` (11.0+) is never used. The plist is plain XML with `RunAtLoad`, `KeepAlive`, `UserName root` and `CREBLOX_HELPER_UID` naming the installing user. |
| **What it can do** | `creblox --helper-daemon` answers exactly four commands: `ping`, `status`, `hosts add/remove`, `relay start/stop`. The last four are **stubbed** in this build and answer `stubbed — … nothing was changed`. Nothing edits `/etc/hosts`, and nothing binds 443. |
| **Who may talk to it** | One unix socket at `/var/run/com.creblox.helper.sock`, created mode `0600` before it accepts anything, and every connection is checked against the installing uid with the kernel's peer credential (`LOCAL_PEERCRED` on Darwin, `SO_PEERCRED` elsewhere). A different account gets `denied`. There is no TCP socket anywhere, so the helper is not reachable from another machine. |
| **Remove helper** | Beside **Install helper...**. One admin prompt unloads the job with `launchctl unload -w` and deletes the plist, the binary and the socket, then the app checks all three paths and reports any survivor by name. |
| **State** | The card shows *not installed*, *running, helper <version>*, *installed, not answering — <reason>* or *unavailable — <reason>*. Copy diagnostics prints `Helper:` and `Helper version:`; the state is read on the status worker, never on the UI thread. |
| **Cost when off** | Two `exists()` checks per status refresh. The socket is only contacted when both install paths exist. Nothing runs, nothing is scheduled, no launchd job exists until the user installs it. |
| **Not verified here** | No Mac in this VM: the launchd install, the admin prompt and the daemon as root are **not** proven by the build. The protocol, the socket mode and the uid check are covered by `vm-tests/tests/helper_control.rs` — the same `handle` the daemon calls, on a real socket pair. |

### 2.8k The `/etc/hosts` redirect and its recovery (0.5.114)

The proxy only sees traffic that is actually sent to it. A hosts-file redirect is the routing
path that sends Roblox's asset hosts here without touching the game or a system proxy setting,
and this release adds it together with every way back out. It is the one feature that can break
Roblox networking, so recovery was written and tested first.

Everything lives in Settings → Assets → Asset proxy, in the **Hosts redirect** section under
**Hosts redirect helper**: **Enable hosts redirect...**, **Remove redirect**, **Repair hosts file**,
and a **Redirect:** state line.

**Order of operations, and why.** Enabling does five things in this order, and any step that
cannot finish leaves the file untouched:

1. **The proxy must be listening.** The block points at this Mac; there has to be something here
   to answer. Refused with a sentence, nothing written.
2. **The real addresses are resolved first**, for every host in the one host list
   (`helper::hosts::HOSTS`: `assetdelivery.roblox.com` today). After the block exists those names
   answer `127.0.0.1`, so a lazy
   lookup would dial the proxy itself forever. The pick prefers a global IPv4, accepts a global
   IPv6, and never takes a loopback, link-local or unspecified address — WARP and VPN clients
   differ in what they return. The addresses are handed to the running listener as its next hop
   and are **never** printed in a diagnostic, a log line or the card.
3. **The relay must be answering on 127.0.0.1:443.** If nothing listens there, a redirect turns
   every asset request into a failure, so the redirect refuses to start. In this build the relay
   does not exist yet, which means **Enable hosts redirect always refuses** — by design — until
   the relay step lands.
4. **A copy of `/etc/hosts` is saved** to `asset-proxy/hosts-backup/hosts` in CREBLOX's data
   folder, once, before the first edit, and read back to prove the bytes match. It is never
   overwritten, and a copy that contains a block is refused.
5. **The block is planted by the helper**, then the app reads the file itself. Success means the
   file reads back with the block pointing at `127.0.0.1` for exactly the hosts in that list; the
   helper saying so is not enough.

The block is one marked pair of comment lines around one `127.0.0.1 <host>` line per host in the
list — one host while the others are being verified. Planting
removes every earlier block first, so a stale one is replaced and duplicates collapse to one.
No other line is ever rewritten; the write is a temp file in the same folder, flushed and renamed
over the original, so a crash mid-write leaves the old file intact.

**Every way back out:**

| Trigger | What happens |
|---|---|
| **Remove redirect** | The helper removes the block and the app re-reads the file to confirm it is gone. |
| **Feature off** (turning the master switch off) | The redirect is removed before the listener stops. |
| **Roblox exits** | The app's keeper notices Roblox gone for three checks (about six seconds) and removes the block. |
| **CREBLOX quits** | Removal runs on the quit path, before the listener closes. |
| **CREBLOX crashes** | The helper's watchdog removes the block after twelve seconds without the app's heartbeat. |
| **Next start** | A block that points at a port nothing answers is removed at startup, with a line in the card. If the helper is not running, the state says `stale` and Repair is the way out. |
| **Relay or listener stops answering** | The keeper removes the redirect immediately. |

**Repair hosts file** restores the saved copy over `/etc/hosts` after one administrator prompt and
compares the file with the copy byte for byte; a restore that did not take is an error, never a
success message. With no saved copy it asks the helper to remove the block and verifies it is gone.

**States shown:** `active — 1 host points at this Mac` (the count follows the host list), `removed — the file has no CREBLOX block`,
`stale — the relay on 127.0.0.1:443 is not answering`, `damaged — <reason>`. Copy diagnostics prints
the state, the hosts inside the block, and the path of the saved copy.

**Not verified here:** no Mac in this VM. The file rules and recovery paths are covered by
`vm-tests/tests/helper_hosts.rs` and `helper_apply.rs` against temp files (byte-for-byte
preservation, duplicate folding, half-written block refusal, crash recovery against the saved
copy, atomic write, stale detection), but the launchd daemon, the administrator prompt, the
watchdog timing and a real `/etc/hosts` edit still need a Mac.

### 2.8l The Hosts redirect routing mode, end to end (0.5.115)

*Settings → Assets → Asset proxy → **Routing*** now has three modes: **Launch with proxy** (the
default), **System proxy**, and **Hosts redirect**. In **Hosts redirect**, Roblox is started
normally — plain `open -a` with the `roblox-player` URI, **no proxy variables** — and the marked
`/etc/hosts` block is what leads its asset hosts to this Mac.

**The relay.** Roblox's redirected connections open `https://<asset host>:443`, so the helper
binds `127.0.0.1:443` and forwards each connection untouched to the proxy's loopback port. No TLS
is done in the relay: the RSA-2048 leaf, the TLS 1.2 cap and ALPN http/1.1 are the proxy's own
settings from 0.5.111, and only the allowlisted asset/telemetry hosts are decrypted — everything
else is a blind tunnel, and a handshake that cannot complete is tunnelled rather than retried.
The relay is loopback only, has the proxy's 24-connection budget and a 90-second idle timeout,
and stops on every path that removes the block (mode off, Roblox exit, CREBLOX quit, crash
watchdog, startup sweep) because `disable` always stops it after withdrawing the block.

**Order on enable:** proxy listening → resolve the three asset hosts → start the relay and prove
`127.0.0.1:443` answers → save the hosts copy → plant → read the file back. Any failure after the
relay is up stops it again, so the block can never outlive the listener it points at.

**Diagnostics** (Settings → Assets → Asset proxy → Copy diagnostics) now print, in order: the
routing mode (`hosts (Hosts redirect)`), the helper state and version, the redirect state, the
hosts inside the block, the saved-copy path, `Traffic: gamejoin N connection(s), B bytes
tunnelled (never decrypted)` and `Traffic: asset plaintext after handshake: B in, B out` — a
non-zero count is proof the launch actually reached the proxy, which is the question a
"requests=0" launch has to answer. The per-connection log below it keeps, per intercepted
connection, the handshake result, request count, bytes in/out and who closed first.

**Capture list.** Each row keeps the real path (`/v1/assets/batch`), the type, the size and, for
PNG images, a decoded preview inside the existing 48 MB preview budget. Asset ids are learned
the way Fleasion does it: the `/v1/assets/batch` answer names, per entry, the `requestId` and the
CDN `location`, those pairs are remembered (at most 512, oldest dropped, **path only — queries
and signatures are never stored**), and the CDN request that follows gets its asset id from that
map and shows it in the list.

**Not verified here:** no Mac in this VM. The relay's forwarding, loopback binding, stop and
refusal paths are covered by `vm-tests/tests/helper_relay.rs`; the batch-answer parsing by five
unit tests (numeric and quoted ids, wrapped answers, junk, bounded list, no queries kept); the
routing mode by two unit tests. Binding 443 as root, the real 443 handoff, and whether a real
Roblox launch reaches gamejoin and the asset hosts still need a Mac.

### 2.8m The crash path and old helpers (0.5.116)

**The watchdog closes 443.** While a block is planted the app pings the helper every two seconds;
twelve silent seconds mean a quit, a crash or a `kill -9`. The helper then takes the block out
and, from this release, also stops the relay, so a dead CREBLOX leaves nothing answering on
`127.0.0.1:443`. The relay sits in a mutex shared with the watchdog: `relay stop` and the crash
path close the same listener through `helper::stand_down` (`vm-tests/tests/helper_watchdog.rs`),
and the watchdog keeps ticking until the file reads back without the block.

**An updated app replaces an old helper.** Updating the app does not update the root copy in
`/Library/PrivilegedHelperTools`, so the old helper keeps answering — in protocol 1, which every
command is refused for. `helper::status` now reports that as `outdated — helper <version> speaks
protocol <n> … reinstall it` instead of "not answering", and **Enable hosts redirect** replaces
the binary with the same one-prompt install, verifies the new helper answers on protocol 2, and
only then plants the block. Settings → Assets offers **Reinstall helper...** and lets Enable run
while outdated. The quit path never installs anything: no administrator prompt with nothing left
to do behind it.

**Not verified here:** no Mac in this VM. The stand-down is covered on a temp hosts file and a
port-0 relay, and the protocol state by a unit test; the watchdog's real timing, the launchd
reload after a reinstall and the administrator prompt still need a Mac.

### 2.8n The helper socket belongs to the user (0.5.117)

A real Mac running 0.5.115 saw `Permission denied (os error 13)` from
`/var/run/com.creblox.helper.sock`: the launchd daemon binds it as root, so the file was
`srw------- root`, and the app card could only say "installed, not answering" while
`launchctl` showed a healthy pid.

**Install records the user.** `helper::install` reads `getuid()` from the CREBLOX process — the
real user, not root, and it refuses to install at all from a root session — and writes it into
the launchd job's `CREBLOX_HELPER_UID`. **After binding, the daemon hands the socket over:**
`control::own_socket` calls `chown(2)` to that uid and sets mode `0600` (Catalina-safe calls;
the group is left alone), after checking `/var/run` is traversable by others. **Every connection
checks the peer** with `LOCAL_PEERCRED` and accepts only that uid or root; anyone else gets
`denied`, and a line with the refused uid and the reason is appended to
`/var/log/com.creblox.helper.log` (0644, no request, no address, no cookie).

**Install replaces cleanly.** `launchctl unload -w` then `launchctl remove` (both Catalina-era
spellings), then the old plist, binary and socket are deleted before the new copy is written and
loaded, so a loaded job cannot keep the old binary or its root-owned socket. **Remove** does the
same and verifies the files are gone *and* that launchd no longer lists the job, so a stale or
unresponsive helper still goes away.

**Diagnostics** (card and Copy diagnostics) now print the socket path, its owner uid and mode,
the uid recorded in the launchd job, whether launchd has the process (with its pid), the helper
version and protocol, and the exact connect error. The card no longer calls hosts/relay
"stubbed" — they are real in this build. The **Hosts redirect** radio refuses to switch when the
helper is not answering and puts the reason in the status bar instead of letting the next launch
fail.

**Not verified here:** no Mac. `vm-tests/tests/helper_control.rs` covers the socket owner and
mode after `own_socket`, `runtime_reachable` on 0700 vs 0755, and peer acceptance/refusal
(watched uid and another uid); the launchd reload, the administrator prompt and the real
`/var/run` socket still need a Mac.

### 2.8o The Hosts-redirect backend is a direct TLS server (0.5.118)

0.5.116 pointed the block at 127.0.0.1, the helper relay forwarded the raw bytes to the proxy's
loopback port — which is the **CONNECT** listener — and `server::handle` began by reading
`CONNECT host:443`. A ClientHello is not a CONNECT, so the handshake was never served there:
requests stayed at 0 and textures disappeared. The relay and the CONNECT listener were each
correct; they were wired to each other.

`src/netproxy/direct.rs` is the backend Fleasion has behind its 443 relay:

- `Direct::start` binds an ephemeral loopback port and accepts.
- `handle` reads the ClientHello with `rustls::server::Acceptor`, takes the SNI, refuses any name
  outside `rules::intercepts`, issues a leaf from this machine's root (`server::tls_config`:
  RSA-2048 leaf, TLS 1.2 cap, ALPN http/1.1 only) and finishes TLS on the same socket.
- `server::serve` then serves HTTP/1.1 directly — rules, capture and upstream TLS through the
  addresses captured before the block was planted. There is no CONNECT anywhere on this path.
- `redirect::enable` starts this backend and gives its port to `helper::relay_start`; every
  failure path stops both. `disable`, the quit path, the startup sweep and `Controller::stop`
  stop both, so a backend cannot outlive the listener it borrowed.

**Self-test and one log line.** Copy diagnostics prints `Hosts redirect self-test: …`: a rustls
client connects to `127.0.0.1:443` with SNI `assetdelivery.roblox.com`, trusts this machine's
root, sends a real `GET /` and reports the TLS version/ALPN, the HTTP status, bytes received, or
the exact error. The report is built on a worker thread (`Msg::Diagnostics`), so pressing Copy
diagnostics never freezes the window while a socket timeout runs out. Each connection writes one
`log.txt` line with the SNI, handshake result, request count and bytes in/out.

**Not verified here:** no Mac. Two loopback tests cover the backend without a CONNECT (a real
GET reaching a local TLS upstream) and its refusal of a name the block never points at; the full
netproxy suite (30 tests) passes. The real relay hop, Roblox's ClientHello and the textures still
need a Mac.

### 2.8p The hosts redirect names one verified host at a time (0.5.119)

0.5.118 redirected three asset hosts at once. Only `assetdelivery.roblox.com` had been seen end
to end, so the other two were unverified traffic pointed at a relay: if one of them did not work,
the failure looked like the redirect, not like that host.

- **One list, one host today.** `src/helper/hosts.rs::HOSTS` is the only place a host is named,
  and it now holds just `assetdelivery.roblox.com`. `fts.rbxcdn.com` and
  `contentdelivery.roblox.com` stay out until each is tested on a real Mac. Adding one is one
  line: the block (`hosts::block`), the upstream capture (`redirect::enable`), the relay target
  and the diagnostics all read the list.
- **The backend still accepts only allowlisted names.** `direct::handle` refuses any SNI outside
  `rules::intercepts`, so a host that is not in the block never gets a certificate.
- **Per-host flow in diagnostics.** **Copy diagnostics** now prints one
  `Hosts redirect flow:` line per redirected host — connections recorded, handshakes ok,
  requests, bytes in and bytes out — and a verdict: `bytes flow` only when a handshake
  completed, a request arrived and bytes went back out; otherwise the exact missing step (`no
  handshake completed`, `TLS completed but no request arrived`, `requests arrived but no bytes
  went back out`) or `no connection recorded since the proxy started`.
- **The card follows the list.** The redirect line reads `active — 1 host points at this Mac`,
  and the Hosts redirect description and its confirmation box name the hosts from `HOSTS`
  instead of a hardcoded three.

**Not verified here:** no Mac. `vm-tests/tests/helper_hosts.rs` now asserts the list is exactly
`assetdelivery.roblox.com`, that the planted block names only it, and that the unverified asset
hosts never appear. `helper_apply.rs` and the full netproxy suite (30 tests) still pass. The
real `/etc/hosts` edit, Roblox's traffic to that one host, and the flow line with live counters
still need a Mac.

### 2.8q A failed intercept bypasses instead of removing assets (0.5.120)

The hosts redirect names one host in `/etc/hosts` and answers it from this Mac. If the local
answer fails — no leaf, a refused handshake, an upstream error, a timeout — Roblox's asset
requests have nowhere else to go. This release makes every step of that path reversible.

- **The real address is confirmed first, by direct DNS.** `redirect::enable` still resolves
  before anything is written, then replaces that answer with a direct A query to `1.1.1.1`
  (falling back to `8.8.8.8`) from the new `src/netproxy/dns.rs`: the query goes to the resolver's
  address and never through the file being edited. A loopback or link-local answer is refused. If
  neither server answers, the redirect does not start and nothing is written. The confirmed
  address is cached in the listener's upstream table and handed to the root relay as the
  fallback route.
- **The relay can splice a host raw.** `src/helper/relay.rs` peeks at the ClientHello
  (`src/netproxy/tlshello.rs`), forwards every byte it read unchanged, and normally sends the
  connection to the proxy as before. When the proxy reports a host it cannot serve,
  `Shared::note_host_failure` → `helper::relay_fail` marks that host for **60 seconds**; its new
  connections go straight to `<real ip>:443`, with TLS untouched and nothing intercepted. A
  failure with no confirmed address is never spliced.
- **Every backend failure is reported.** `direct::handle` calls the hook when a leaf cannot be
  issued, TLS cannot start or finish, or `server::serve` returns an upstream or framing error.
- **Enabling probes each host through the relay.** After planting, `redirect::probe_hosts` makes
  the same TLS + `GET /` the diagnostics self-test makes, once per redirected host. A failure
  rewrites the block without that host (`helper::plant_only`; the helper accepts only names in
  `HOSTS`), flushes the system DNS cache through the helper (`dscacheutil -flushcache` and
  `HUP mDNSResponder`), and keeps the reason for the card. If no host passes, the block is
  removed, DNS is flushed, the relay and backend stop, and enabling says why.
- **The card and diagnostics say which.** Settings shows `Last redirect check: …` under
  `Redirect:`, and **Copy diagnostics** prints `Hosts redirect probe: …`, so a quarantined host
  and its reason are visible outside the log.
- **The block comes out on every exit.** Repair hosts file, quitting CREBLOX, the helper's
  heartbeat watchdog, and now the helper's own SIGTERM/SIGINT (`control::serve_until` →
  `stand_down`) all remove it, and the relay closes 443 with it.
- **Control protocol 3.** `Request::{Hosts{hosts}, Relay{routes}, RelayFail, FlushDns}`. The app
  replaces an older helper the first time it is needed, so one administrator prompt may appear.

**Settings locations:** **Settings → Assets → Asset proxy → Hosts redirect** (under **Hosts
redirect helper**): **Enable hosts redirect...**, **Remove redirect**, **Repair hosts file**,
**Copy diagnostics**, and the new `Last redirect check:` line. Installing or replacing the helper
is the same card's **Hosts redirect helper → Install helper...**.

**Not verified here:** no Mac in this build environment. `cargo check --target
x86_64-apple-darwin` is clean; the vm tests cover the ClientHello parser, the routing decision,
raw splicing in both directions, the DNS query and answer parser, protocol-3 routing, subset
planting and the existing helper suites. The real `/etc/hosts` edit, the DNS answers on a live
network, the 60-second bypass and the probe/quarantine on Roblox's own traffic still need a Mac.

### 2.8r What Roblox's CA files actually hold (0.5.121)

Roblox's own log recorded `TlsVerificationFail` with `self-signed certificate in certificate
chain (19)` for `assetdelivery.roblox.com`, while `curl` with the same `cacert.pem` verified the
chain. **Copy diagnostics** now answers that from the files themselves. It only reads: no file,
certificate or setting changes.

- **Fingerprints side by side.** Diagnostics print the SHA-256 (uppercase, colon-separated) of
  the CREBLOX root this build signs leaves with, then the fingerprint of the certificate inside
  the CREBLOX block of each of Roblox's two `cacert.pem` files, each with `matches` or `DOES NOT
  match` and the file path.
- **A strict PEM parse of each file**, the shape a strict OpenSSL reader wants: LF line endings,
  a `BEGIN` line that is exactly the marker, a newline after `END`, nothing but whitespace
  outside a certificate block, a base64 body whose length and padding decode, and a DER length
  that matches its bytes. Every problem is listed with its line number; the two CREBLOX marker
  comment lines are allowed.
- **The bytes around our block**, escaped and in hex (up to 24 bytes each side), so a block
  appended without a preceding newline, or followed by a stray carriage return, is visible.
- **Roblox's own log.** The newest player log in `~/Library/Logs/Roblox` is named, with counts
  of lines containing `TlsVerificationFail` and `self-signed certificate in certificate chain`,
  and every line that names a CA file (`CAINFO`, `cacert.pem`, `SSL_CERT_FILE`,
  `CURL_CA_BUNDLE`).

**Settings location:** **Settings → Assets → Asset proxy → Copy diagnostics** (under **Hosts
redirect helper**). The new lines are `CA root fingerprint:`, `CA PEM:`, `CA block bytes:`,
`Roblox log:` and `Roblox CA path in log:`.

**Not verified here:** no Mac. `cargo check --target x86_64-apple-darwin` is clean and the new
`vm-tests/tests/ca_report.rs` (12 tests) covers clean, CRLF, missing final newline, stray bytes,
truncated DER, matching and mismatching roots, the block bytes, the log counts and the CA-path
lines; the real CA files and the real Roblox log were not read on a Mac.

### 2.9 Shell, menu bar and integrations

| Feature | How it works |
|---|---|
| **Menu-bar item** (`tray_macos.rs`) | Native `NSStatusItem` via `tray-icon`, drawn as a **template image** so it is black on a light menu bar and white on a dark one. Left click brings the launcher forward; right click gives Open/Hide, the page shortcuts, a live status line, the server line, Copy Job ID, Close Roblox, the three overlay toggles, Discord Rich Presence and Quit. The **update check** entry is dormant. See *System tray and live sync*. |
| **Single instance** (`tray_macos.rs:610-640`) | `.instance.lock` in the data folder; a second launch focuses the existing window instead of starting a rival process. |
| **Launch at login** (`set_startup`) | Writes a login item/LaunchAgent for the resolved bundle path. |
| **Discord Rich Presence** (`discord_rpc.rs`) | A hand-written Discord IPC client (Unix socket / named pipe, 8-byte frame header, `SET_ACTIVITY`), so no `discord-rich-presence` dependency. Settings → Discord has a live profile-card preview, editable details/state/idle templates (`{game}`, `{username}`, `{display_name}`, `{place_id}`, `{players}`, `{region}`, `{ping}`, `{party_size}`, `{party_max}`), elapsed-time/icon/badge/button toggles, custom idle text and Reset to Defaults. The sender is event-driven: it blocks on its channel, sleeps while Discord is absent or Rich Presence is off, and only writes when the rendered payload changes. Default app id `1005469189907173486`, overridable in Settings. |
| **Notifications** (`ui/notifications.rs`, `auth.rs:730-745`) | Roblox notifications, friend requests and system alerts, with unread badges on the nav rail, top-centre toast popups, a "silent" mode and a `seen_notifications.json` ledger. The page also shows two status cards (Roblox API health, background Roblox processes). |
| **Updates** | In-app: **Settings → Updates** checks GitHub Releases and installs after SHA-256 verification — macOS installs the prebuilt `CREBLOX-<version>-macos-x64.zip` app in seconds and falls back to rebuilding from `CREBLOX-<version>-update.zip` when a release has no prebuilt app; Windows swaps in `CREBLOX-<version>-windows-x64.zip` and reopens. The manual path still works: download `CREBLOX-<version>-update.zip` and double-click **`Update CREBLOX.command`**, which installs a prebuilt app when one is present or rebuilds your source folder in place, keeping settings, logins, playtime and FastFlags. |
| **Live `hotfix.json`** (`updater.rs`) | Dormant with the rest of the update subsystem: no client fetches it. |
| **Theme packs** (`ui/page_settings.rs:37-110`) | Light, Dark, Mint, Rose, Ocean, Sand, plus fully custom: background (theme default / solid colour / wallpaper with drag-and-drop image and dim overlay), text colour mode, per-surface border colours, corner roundness, and the "Liquid Glass" edition (opacity + highlight), all persisted. |
| **Animations toggle** | Global: `animation_time = 0` in egui plus the page cross-fade is skipped. |
| **Logging** (`auth.rs:55-80`) | `log.txt` in the data folder; the UI can open the folder from Settings. |

---

## 3. Architecture and directory map

```
src/
  main.rs            Entry point + CLI dispatch:
                       --overlay-window <spec>  in-game overlay process
                       --companion              headless session watcher
                       --update-* / quiet apply updater helper modes
                       roblox-player:<uri>      deep-link launch & exit
                     Builds the eframe ViewportBuilder (size, min size, icon,
                     Renderer::Glow) and the App.

  app.rs             The application shell and all state. ~7.5k lines.
                       * `Creblox` struct: settings, session,
                         caches, page state, worker channels (Msg queue),
                         tray/overlay handles.
                       * `impl eframe::App::ui` — layout order: left nav rail,
                         top bar, status bar, CentralPanel with the page
                         ScrollArea, then modals/toasts, then `Action` handling.
                       * `poll()` drains background worker messages; returns
                         "needs repaint".
                       * `spawn(job)` — the ONLY sanctioned way to do I/O.
                       * Launch helpers, account switching, updates, overlay and
                         tray synchronisation, RAM budget, page transition.

  theme.rs           Design system. `Palette` (semantic colours derived from
                     settings/presets), `apply_theme()` (visuals, corner radii,
                     widget states, animation time), `pal(ui)` thread-local palette
                     cache, `TYPE` typography scale, `SPACE` spacing scale,
                     `NAV_RAIL_WIDTH`/`NAV_ITEM_SIZE`, `on_accent()`,
                     `robux_gold()`, `stat_colors()`, `card_frame()`,
                     `install_fonts()` (macOS/Windows system font chains:
                     SF/Apple Symbols/Arial + Bold/Black families).

  ui/
    mod.rs              module list
    widgets.rs          Shared widgets: game card, wide/icon grid + rows,
                        horizontal-wheel bridge, avatar bubble, thumbnails with
                        video badge, stat row, section headers, refresh control
    controls.rs         `toggle_switch` and `segmented` (theme-only, so the
                        Linux previews and tests render the shipping controls);
                        disabled colours, arrow-key selection
    update_card.rs      Release-notes markdown (headings, bullets, inline bold
                        and code, download material in a Details drawer) and
                        the expandable compiler log for a failed install
    menu.rs             Left nav rail item (icon, hover/selected animation,
                        unread badge, silent marker)
    page_home.rs        Home feed
    page_charts.rs      Charts
    page_search.rs      Search results
    page_game.rs        Game detail (media, play, servers, passes, badges)
    page_profile.rs     Own/friend profile, bio editing, stats, badge grids
    page_avatar.rs      Avatar editor: 2D preview + 3D viewer, inventory tabs,
                        body colours, outfits
    page_add_friend.rs  Friend search, requests, followers/following
    page_login.rs       Quick Login card, QR rendering, Rec Room-style backdrop
    page_notifications.rs Notification feed + status cards
    page_settings.rs    Every setting (~5k lines): theme and appearance,
                        FastFlags editor, performance and RAM, servers, the
                        overlay HUD (panels, party strip, picture, crosshair),
                        Discord, tray, updates, Roblox install, data folder,
                        Extras and the Assets / Roblox bundle safety card
    page_inventory.rs   The inventory viewer modal: tabs, culled grid, batched
                        thumbnails, private / rate-limited states
    party.rs            Home's party bar and the invite window

  api.rs             All Roblox HTTP: JSON GET/POST with CSRF + cookie, games,
                     sorts, thumbnails, video ids, friends, presence, profiles,
                     avatar catalog/outfits, badges, passes, servers, votes,
                     favourites, notifications, user search, link resolution,
                     and `lookup_server_location`.
  auth.rs            Data dir, settings load/save, logging, AES-GCM cookie
                     storage, saved accounts, notification ledger, HOME paths.
  roblox_process.rs  Roblox discovery, launching, process enumeration (Windows
                     toolhelp/NtQueryInformationProcess, macOS `ps`), Roblox log
                     parsing (session state machine), FPS flag application,
                     roblox-player handler status/registration.
  roblox_bundle.rs   Roblox.app safety service: per-file backup + manifest under
                     `~/Library/Application Support/CREBLOX/roblox-backup/<version>/`,
                     integrity verify, manifest-only restore, stale-version pruning,
                     `codesign --force --deep -s -` and quarantine clearing. Backs
                     the Settings → Assets card; no content edit of its own.
  fastflags.rs       FastFlags model, presets, JSON import/export, ClientAppSettings
                     generation, per-OS sync, `build_client_app_settings`.
  game_overlay.rs    Overlay manager: spec generation, overlay process lifecycle,
                     server region/ping sampling.
  overlay_window.rs  The overlay GUI process itself (transparent click-through
                     viewport, AppKit tweaks through the Objective-C runtime,
                     window-follow logic, crosshair/panel painters).
  companion.rs       `--companion`: headless watcher that runs overlays and
                     reopens the launcher when the game ends.
  updater.rs         Update check (ETag/If-None-Match), release parsing, SHA-256
                     verification, download/install (patch & full), update window,
                     hotfix.json, CLI helpers, macOS .app swap and Windows binary swap.
  auto_update.rs     The automatic-update scheduler: 30 s cadence, gameplay
                     deferral and the failed-tag guard.
  tray.rs            Thin cross-platform facade over the tray implementations.
  tray_macos.rs      NSStatusItem, menu items, activation, single-instance lock,
                     login item management.
  tray_windows.rs    Win32 tray icon + menu.
  discord_rpc.rs     Discord IPC client (frames, reconnect on demand, template rendering,
                     payload equality gate, activity/clear payloads).
  playtime.rs        playtime.json read/write.
  video_preview.rs   VP8/WebM decode → RGBA frames with downscaling.
  avatar_3d.rs       Avatar 3D loader (OBJ/MTL/textures over HTTPS) and a CPU
                     rasteriser with a real z-buffer, cached per (yaw,pitch,zoom);
                     decoded looks are kept in a bounded RAM cache keyed by mesh +
                     texture hashes, so re-equipping a recent item paints in 0 ms.
                     Triangles are grouped into R15/R6 limbs by welding them into
                     mesh islands and placing each island from its own bounds
                     (Roblox's OBJ calls its materials `Part12Mtl`, so the names
                     identify nothing), so clicking an animation item poses the
                     mesh per frame in the viewport. The composite's groups are
                     hidden and re-shown locally, and an item the composite does not
                     have yet is drawn from its own mesh - `assets-thumbnail-3d`
                     rendered on a standard body, whose body is stripped by keeping
                     each rig part's largest island - so equipping never waits for
                     the avatar to be re-rendered. Every download is dumped to
                     `<data dir>/avatar3d/` with its per-part triangle counts in
                     the log, and posed frames are timed so a heavy avatar is
                     redrawn less often instead of saturating a core.
  avatar_render.rs   How the 3D viewport looks. Parses Roblox's `.mtl` (`Kd`, `map_Kd`,
                     `map_d`, `d`/`Tr`, `rbx_alphamode`, `doubleSided`), multiplies `Kd`
                     into the texture and the vertex colour, cuts out or blends per-pixel
                     alpha so hair, eyebrows and face decals keep their shape, lights the
                     avatar with a neutral key, a cool fill and a rim over a hemisphere
                     ambient, and reads `camera`/`aabb`/`fov` from the `avatar-3d`
                     metadata so the default view and the orbit centre are Roblox's own.
                     Colour textures are sampled bilinearly and the frame is rendered at
                     2x and box-filtered down, which is where the clean edges come from.
                     No eframe and no network, so `vm-tests` renders a real viewport PNG
                     from it (`artifacts/avatar_viewport_real.png`).
  avatar_anim.rs     R15/R6 joint hierarchy, hierarchical forward kinematics, the
                     joint bands calibrated against the head the model actually
                     has (a tall hat must not move the waist), the keyframed
                     Idle/Walk/Run/Jump/Fall/Swim/Climb/Emote clips and the
                     click-to-play player (no work while stopped, cost-paced
                     while playing).
  avatar_sync.rs     Avatar editor equip state: optimistic toggles, the 300 ms
                     single-request debounce, the monotonic revision that discards
                     stale 3D responses, rollback on failure and the mesh cache's
                     LRU/budget policy.
  avatar_scene.rs    What the 3D viewport shows, independent of Roblox: the worn
                     set, which composite materials belong to which asset (each
                     worn item is drawn with its own texture atlas), which items
                     have their own decoded mesh, and what still needs fetching.
                     An equip or unequip is a visibility flip on the click frame, before
                     the save: nothing here waits for `set-wearing-assets` and the scene
                     never re-renders the composite itself. Roblox's freshly baked avatar
                     is polled at 150/300/500 ms after an edit and swapped in when it
                     lands, so the click is instant *and* the result is the real model.
  profile_cache.rs   Player Profiles without a loading screen: the optimistic seed
                     (the user record the click already carried - names, headshot,
                     presence, place), the section-by-section assembly as each of the
                     nine parallel requests lands, and the 32-entry LRU shelf with a
                     5-minute TTL that serves a revisit instantly and refreshes a stale
                     one underneath. Plus the 120 ms hover dwell that warms a profile
                     from the friends strip without a mouse sweep starting anything.
  live_refresh.rs    Stale-while-revalidate for the game lists. `Freshness` says whether a list
                     is on its first load (the only time a skeleton is honest), refreshing
                     silently behind cards, ready, or failed with nothing to show;
                     `merge_games`/`merge_sorts` fold a fresh answer into the list that is
                     already on screen by `universe_id`, keeping every id (and therefore every
                     cached texture) and appending only the cards that are genuinely new. An
                     empty or failed answer leaves the visible list untouched; Home rows are
                     trimmed back to `HOME_ROW_CAP` (24) after a merge, a chart sort takes the
                     fresh ranking order instead of the positions it happened to have, and
                     `patch_games` gives the ranked grid the fresh numbers without moving a card.
  thumb_alias.rs     Thumbnail swaps with no grey frame. A refresh that changes an image URL
                     records the replacement (`new -> old`), and `published` aliases the new URL
                     to the old URL's already-uploaded `TextureHandle` until the new image is
                     decoded and uploaded, at which point the same lookup returns it on one
                     frame. A card is never set back to "no image" in between. Game Details
                     gallery pictures go through the same texture pool (`record_media`, with
                     aspect-preserving `download_gallery_images`), so a revalidated hero keeps
                     the picture it is showing instead of flashing a placeholder.
  ram_budget.rs      The RAM ceiling for everything the launcher can rebuild: byte accounting
                     for uploaded thumbnails (`w*h*4`), decoded images waiting for an upload
                     slot, VP8 preview frames and the 3D avatar scene. `plan` drops the
                     cheapest caches first (video, avatar, profiles, then the page's own
                     pictures) so an endless scroll can never sit above 192 MB, and the tray
                     flush leaves every tracked cache at zero. The profile shelf is charged its
                     real bytes (each cached profile's strings and game lists, `ProfileCache::
                     bytes`), and Settings -> Performance prints the same total, so a tray tuck
                     can be confirmed at a glance.
  friend_names.rs    What a friend's bubble says. `friends.roblox.com` now often answers
                     `/friends` with ids only, so the loader batch-resolves every id through
                     `POST users.roblox.com/v1/users` (100 per request), remembers
                     `id -> (displayName, username, verified)` in a process-wide book, and labels
                     a bubble displayName -> username -> "Player". The book is why a presence
                     refresh cannot flash the placeholder again, and why the tooltip can still
                     show `@username`.
  thumb_pipeline.rs  Which thumbnail is fetched first. Two LIFO lanes - cards inside the
                     viewport, then the two lookahead rows built above and below it - and
                     pruning against the frame's visible set, so an id the user scrolled
                     past is cancelled before its request is sent and again by the download
                     workers before a fetch or decode. Also the shared batch size (100 ids
                     per `thumbnails.roblox.com` call), the 8-worker download pool, the
                     per-frame upload budget, the 64 MB card byte cap, the inventory lane
                     and the 256x144/150x150 decode targets. Everything here is in RAM: no
                     thumbnail ever touches the disk.
  telemetry.rs       RAM sampling, self-imposed RAM/CPU limits, the
                     window-visibility key used by the idle animation pacer.
  chart_feed.rs      Cursor-following state for the endless Charts feed: one
                     request in flight, dedupe by universe id, 429 back-off,
                     labels formatted on arrival, visible-row window.
  game_log.rs        The Roblox client log -> the server the player is on.
                     Pure parsing, every spelling the client has shipped.
  inventory.rs       Inventory endpoints' JSON, per-tab cache, privacy and 429
                     policy, batched thumbnails. No egui, no I/O.
  net_probe.rs       Ping against the game server in four tiers: the client's own
                     latency sample, the room list's job ping, a regional edge,
                     then ICMP/RakNet/TCP (never for 128.116.x.x relays).
  overlay_spec.rs    The panels JSON the overlay window draws, assembled without
                     egui so the "no server yet -> live ping" transition is
                     testable in vm-tests.
  party.rs           Ephemeral party rooms: invite codec, host listener, guest
                     sockets, ready check / game vote, presence fallback.
  party_server.rs    Capacity-aware server selection for a whole party.
  party_hud.rs       Party overlay tiles and their in-server / loading /
                     disconnected outlines.
  server_hop.rs      Quick Hop / Least Players / Lowest Ping, and the 45 s window
                     that keeps the launcher hidden across the relaunch.
  settings.rs        The `Settings` value and its colour-mode enums, free of egui
                     so vm-tests round-trips the real struct through the file.
  settings_json.rs   `settings.json` read/write and the schema migrations; a newer
                     file is merged into, never overwritten.
  memory_pressure.rs What a macOS memory-pressure level should do this frame.
  memory_pressure_macos.rs  The dispatch source that reports it.
  refresh_policy.rs  When an automatic background refresh may run.
  scroll.rs          Fling detection and the per-frame adopt budgets.
  window_lifecycle.rs One pure table of when the window is on screen.
  release_links.rs   Which release archive belongs to this platform, and its hash.
  sha256.rs          SHA-256 in plain Rust for the updater's verification.
  zip_update.rs      Reading `creblox.exe` out of a Windows release zip.
  types.rs           Data model: Game, Profile, User, Friend, Settings (+ Default),
                     Page/Action/Msg enums, NavIcon, AvatarTab, SocialTab, etc.
  platform.rs        OS-specific UI strings ("menu bar" vs "system tray").
```

**State flow.** There is exactly one mutable owner: the app struct. UI code never performs
I/O; it pushes an `Action`. `app.rs` translates actions into either state changes or
`self.spawn(closure)` jobs. Jobs return a `Msg` over an `mpsc` channel; `poll()` drains the
channel at the top of every frame and requests a repaint. This keeps the frame loop free of
network, disk and process work.

**Rendering.** One glow (OpenGL) context, egui immediate mode. All colour, radius, spacing
and typography comes from `theme.rs`; page code reads a palette via `pal(ui)` and never
hard-codes a colour for a themed surface.

---

### System tray and live sync

The menu-bar item is the launcher's second face: with a game fullscreen it is the only way
to reach CREBLOX without leaving the session.

**Menu contents** — built in `TrayController::new` (`tray_macos.rs:148`):

| Item | Source of truth | Behaviour |
|---|---|---|
| Open CREBLOX / Hide to Menu Bar | `TrayState.window_visible` | `restore_from_tray` (`app.rs:4061`) sends `Visible(true)`, `Minimized(false)` and `Focus`, then calls AppKit `activateIgnoringOtherApps:` and re-raises across 8 frames, so a hidden or occluded window returns over a fullscreen game. |
| Page shortcuts (Home, Profile, Avatar, Notifications, Settings, FastFlags) | `TrayState.signed_in` | Disabled while signed out; each restores the window, then switches `Page`. |
| Live status line | `tray_state_snapshot` (`app.rs:3853`) | `Playing: <game> — @user`, `Signed in: @user`, or `Not signed in`. The game name comes from the same place-Id lookup Discord presence uses. |
| Server line + Copy Job ID | `server_info`, `server_locations` | Region when resolved, `locating…` while the lookup runs; Copy Job ID is disabled until a join id exists. |
| Switch Account | `TrayState.accounts` (the active one carries a ✓) | Four fixed slots, because the native menu is built once at startup. A click reports only the slot index; the app resolves it against `saved_accounts`, so a stale menu can never switch to a deleted account. |
| FastFlags Preset | `self.fastflags` | `Quality` and `Max FPS` run the same two preset calls the Settings buttons use, then persist and push them to a running client. |
| Close Roblox | `TrayState.roblox_running` | Calls `kill_all_roblox_processes` (`roblox_process.rs:932`) — the same function Settings uses — **on a worker thread**, reporting the count back through `Msg::RobloxKilled`, so a tray click cannot stall the window while the kills run. Disabled when no player process is alive. macOS menu only; Windows keeps the action in Settings. |
| Server region / Stats / Crosshair | `settings.overlay_enabled`, `overlay_stats_enabled`, `crosshair_enabled` | Checkmarks mirror Settings; a click writes `settings.json` and re-applies the overlay config. |
| Discord Rich Presence | `settings.discord_rpc_enabled` | Checkmark plus an immediate presence refresh. |
| Edit Overlay Position… | — | Opens the on-screen HUD editor, from the tray or from Settings → Overlay HUD: every card starts exactly where it is on screen and gets its own dashed box, so each one drags on its own. The custom image is draggable too and resizes from four corner handles (Shift keeps its aspect ratio, 24 pt minimum, never off-screen). The bar shows the active element's live `(x, y)` and `W × H`. Confirm (Enter) saves every card's position and the picture's box (`overlay_image_x/y/w/h`) to `settings.json`, Esc reverts, Reset restores the corner slots and the picture's height percentage. Disabled while the editor is open, and when every overlay is off. |
| Dock icon (click) | — | Reopens a window you hid yourself (Hide to Menu Bar, `Cmd+H`). While CREBLOX is tucked in the menu bar for a game there is no Dock icon and no automatic restore: **Open CREBLOX** is the way back. See [Window lifecycle](#window-lifecycle). |
| Quit CREBLOX | — | Drops the status item, stops the instance listener and the overlay helper. |

**Live sync in both directions.** A menu click becomes `Msg::TrayAction` on the existing
channel; the handler at `app.rs:2695` applies it exactly like the corresponding Settings
control, persists it, and calls `sync_tray_state` (`app.rs:3907`) so the menu shows the new
value on the same frame. Changes made in the window arrive the same way, because the tray
state is rebuilt from `Settings` plus the live session on every sync. The tray reader thread
calls `ctx.request_repaint()` when it forwards a click, so a minimized or idle launcher wakes
immediately instead of waiting for a mouse move.

**The overlay follows without a restart.** Toggling from the menu runs
`maybe_show_game_overlay` (`app.rs:3943`), which pushes an `OverlayConfig` into
`OverlayManager::start` (`game_overlay.rs:252`) — spawning the helper, or updating the
running one's shared config. The helper rewrites the JSON spec (`game_overlay.rs:350`) and
the overlay window re-reads it when the file's stamp changes, polling at 150 ms
(`overlay_window.rs:543`). A config change also sets a wake flag (`Shared.dirty`,
`game_overlay.rs:216`) that cuts the one-second tick short, so the spec is rewritten within one
100 ms step instead of waiting out the tick. The overlay window is click-through and never
becomes key, so the game keeps keyboard and mouse focus.

**Threading.** Every `NSStatusItem` / `NSMenu` mutation happens on the main thread:
`TrayController::new` and `sync` are called from eframe's UI thread. The background thread
only drains `MenuEvent` / `TrayIconEvent` and pushes to the channel; it never touches AppKit.

**One instance.** A second launch (Finder, Dock, Spotlight) fails the `flock` in
`try_focus_existing_instance`, then asks the running copy over a Unix socket
(`notify_running_instance_show` → `start_instance_listener`, `tray_macos.rs:774`) to show its
window, instead of starting a duplicate that would fight over the status item.

### Installing from the release page

The source archives are **not signed installers**; `CREBLOX-<version>-macos-x64.zip`, when a
release carries it, is the finished Intel app built on GitHub's Mac runners. Pick one:

| Archive | Use it when | What you do |
|---|---|---|
| **`CREBLOX-<version>-full.zip`** | You have never installed CREBLOX, or you want a clean source tree (new machine, or you deleted the old folder). | Unzip it, double-click **`Build CREBLOX.command`**, and it builds the app and installs `CREBLOX.app`. |
| **`CREBLOX-<version>-update.zip`** | You already have a CREBLOX source folder and want the new version. It carries only the changed files. | Unzip it, double-click **`Update CREBLOX.command`**, and it copies the files into the folder it remembers, rebuilds, and replaces the installed app. `settings.json`, saved accounts, playtime and FastFlags are kept. |
| **`CREBLOX-<version>-macos-x64.zip`** | You want the update without a compiler. It is attached to the release when the macOS build job has run. | Let the in-app updater download it, or put the zip beside **`Update CREBLOX.command`** from the update archive and double-click that. Either path installs `CREBLOX.app` in seconds, with no Cargo build. |

The update archive is listed first in the notes because the in-app updater downloads the first zip link it finds. Each archive's byte size and SHA-256 are printed next to its link; check a download with
`shasum -a 256 CREBLOX-<version>-update.zip` before running it.

Requirements are the same for both: **macOS 10.15.7 or newer**, the Xcode Command Line Tools
(`xcode-select --install`) and Rust 1.85+ (`curl https://sh.rustup.rs -sSf | sh`). Nothing else
is installed, and the build needs no network beyond the crate downloads.

### Updating an existing install (manual)

Updates are pulled from GitHub by hand — that is the supported path today.

1. Open **Releases** and download either the *quick update* archive
   (`CREBLOX-<version>-update.zip`) or, when it is attached, the prebuilt Intel app
   (`CREBLOX-<version>-macos-x64.zip`). Every download lists its size and SHA-256 in the
   notes; check it with `shasum -a 256 <archive>`.
2. Double-click **`Update CREBLOX.command`** inside the unzipped update folder. If the
   prebuilt app zip is beside the command or already in the launcher's update folder, it
   installs that bundle and reopens CREBLOX in seconds. Otherwise it locates your source
   folder (the one holding `build.rs` and `name = "creblox"` in `Cargo.toml`), copies the
   changed files into it, rebuilds, and replaces the installed `.app`.
   `settings.json`, saved accounts, playtime and FastFlags are kept.
3. It remembers the folder in `~/Library/Application Support/CREBLOX/source-folder`. If
   that pointer is missing it searches Desktop, Documents, Downloads and Developer, and
   otherwise asks you to pick the folder.

On a machine that has never run CREBLOX, use the *full build* archive and double-click
**`Build CREBLOX.command`** instead.

The in-app updater is the primary path. Settings → Launcher Updates checks GitHub, and
**Automatic updates** (`auto_update` in `settings.json`) checks every 30 seconds with an
`If-None-Match` ETag, downloads and verifies the release, and installs/restarts without a
click once no Roblox match is running. macOS takes the prebuilt app when the release has one
and otherwise builds the source overlay locally. It waits for the lobby when a match starts mid-update,
keeps retrying after the restart it performs, and remembers a failed tag for the session so
the 30-second loop cannot rebuild it forever; a newer tag is still tried. `src/updater.rs`
and `src/auto_update.rs` hold the install flow and the scheduler rules.

## 4. Data and configuration paths (macOS)

Everything CREBLOX owns lives in **`~/Library/Application Support/CREBLOX/`** (`auth::data_dir`;
pre-0.4.15 `Aurora` folders are migrated into it on first run):

| File | Contents |
|---|---|
| `settings.json` | Serialized `Settings` (see below). Missing keys fall back to `Default`, so old and new configs both load. |
| `fastflags.json` | Serialized `FastFlagsConfig`: renderer, lighting, toggles, `msaa`, `quality_level`, `custom_flags`. |
| `session.dat` | AES-256-GCM encrypted `.ROBLOSECURITY` cookie. |
| `session.key` | 32-byte AES key, mode `0600`. Deleting it logs the user out. |
| `accounts.dat` | Encrypted saved-account list for the switcher. |
| `playtime.json` | `{ "<universeId>": {"seconds": N, "last_played": <unix>} }`. |
| `favorites.txt` | One Place ID per line. |
| `seen_notifications.json` | Notification ids already shown (drives the unread badge). |
| `log.txt` | Plain-text app log (`auth::log`). |
| `.instance.lock` | Single-instance guard (pid of the running launcher). |
| `original_command.txt` | Windows only: backup of the original `roblox-player` handler command. |

Roblox-side paths CREBLOX reads or writes:

| Path | Why |
|---|---|
| `/Applications/Roblox.app` | Preferred client bundle. |
| `~/Applications/Roblox.app` | User-level install. |
| `~/Library/Application Support/Roblox/Versions/*/RobloxPlayer.app` | Versioned layouts; newest is used. |
| `~/Library/Preferences/com.roblox.Roblox/ClientAppSettings.json` | macOS FastFlags (primary). |
| `<RobloxPlayer.app>/Contents/MacOS/ClientSettings/ClientAppSettings.json` | Legacy FastFlags location (also written). |
| Roblox log directory (resolved at runtime by `roblox_logs_dir()`) | Session state detection. |

### `settings.json` schema

Source of truth: `src/settings.rs::Settings`; the file mapping and migrations live in
`src/settings_json.rs`. All fields are optional on read, so old and new configs both load.

| Group | Keys |
|---|---|
| Appearance | `dark`, `bg_mode` (`theme_default`/`solid_color`/`wallpaper`), `bg_color: [r,g,b]`, `bg_wallpaper`, `bg_overlay`, `text_mode` (`auto`/`white`/`green`/`dark`), `borders_color`, `profile_color`, `friends_color`, `games_border_color`, `text_border_color`, `glass_edition`, `glass_opacity`, `glass_highlight`, `corner_roundness`, `animations_enabled`, `hover_animations`, `animated_backgrounds`, `video_previews` |
| Performance | `target_fps`, `ram_limit_mb`, `cpu_limit_pct`, `roblox_priority` (`default`/`above_normal`/`high`) |
| Behaviour | `tray_enabled`, `tray_minimize_on_close`, `start_with_windows` (launch at login), `start_minimized_to_tray`, `auto_close_roblox`, `multi_instance`, `notifications_silent`, `auto_check_updates` / `auto_download_updates` (dormant update UI), `auto_refresh`, `minimize_on_game_launch`, `close_launcher_during_game`, `return_to_launcher_on_leave`, `show_server_badge` |
| Overlay HUD | `overlay_enabled`, `overlay_corner`, `overlay_duration_secs`, `overlay_opacity`, `overlay_show_ip`, `overlay_show_job_id`, `overlay_panels` (one `{id,x,y}` per card), `overlay_stats_enabled`, `overlay_stats_corner`, `overlay_stats_cpu/ram/ping/session/clock/fps_cap`, `party_overlay`, `party_overlay_corner`, `overlay_flags_enabled`, `overlay_flags_corner`, `overlay_flags_max_lines`, `overlay_game_enabled`, `overlay_game_corner` |
| Overlay picture & crosshair | `overlay_image_enabled`, `overlay_image_path`, `overlay_image_corner`, `overlay_image_size`, `overlay_image_opacity`, `overlay_image_offset_x/y`, `overlay_image_x/y/w/h` (the box the HUD editor saved; `w`/`h` at 0 fall back to the slider), `crosshair_enabled`, `crosshair_style`, `crosshair_size`, `crosshair_thickness`, `crosshair_gap`, `crosshair_color`, `crosshair_opacity`, `crosshair_offset_x/y`, `crosshair_image` |
| Server browser | `server_filter_low_ping`, `server_filter_few_players`, `server_filter_good_fps`, `server_min_players`, `server_max_players`, `server_max_ping`, `server_show_players` |
| Matchmaker | `matchmaker_enabled` (off by default), `matchmaker_max_ping` (preferred region as a ping ceiling; `null` = any), `matchmaker_skip` (Job IDs never chosen, at most 64, hex and hyphens only) |
| Integrations | `discord_rpc_enabled`, `discord_rpc_show_idle`, `discord_rpc_app_id`, `discord_rpc_details`, `discord_rpc_state`, `discord_rpc_idle_text`, `discord_rpc_show_elapsed`, `discord_rpc_show_game_icon`, `discord_rpc_show_badge`, `discord_rpc_badge_text`, `discord_rpc_show_game_button`, `discord_rpc_game_button_label`, `discord_rpc_show_second_button`, `discord_rpc_second_button_label`, `discord_rpc_second_button_url` |

The file also carries a `schema` number (`SETTINGS_VERSION`). A newer build's `settings.json`
is never overwritten: this build merges its own keys into it, keeps every key it does not know,
keeps the newer schema number, and Settings says so. Older files are migrated on read - a
version 1 file, for example, keeps a dragged picture's position in the offsets, while version 2
reads it only from `overlay_image_x/y` so the offset sliders keep their own meaning.

### `fastflags.json` schema

```json
{
  "renderer": "auto | d3d11 | vulkan | opengl | metal",
  "lighting": "default | voxel | shadow_map | future",
  "disable_shadows": false,
  "low_quality_textures": false,
  "disable_post_fx": false,
  "disable_grass": false,
  "disable_telemetry": false,
  "show_fps": false,
  "msaa": null,
  "quality_level": null,
  "custom_flags": { "DFIntTaskSchedulerTargetFps": 240 }
}
```

---

## 5. Build and run (macOS 10.15.7)

### Prerequisites

* macOS 10.15.7 or newer, Xcode Command Line Tools (`xcode-select --install`).
* Rust **1.85+** (edition 2024): `curl https://sh.rustup.rs -sSf | sh`.
* No other system libraries: TLS is `rustls` with bundled roots, image decoding is pure Rust.

### Commands

```bash
# type-check the Catalina target (the deployment target is pinned in .cargo/config.toml)
cargo check

# build a release binary
cargo build --release            # -> target/release/creblox

# build + assemble + ad-hoc sign + install dist/CREBLOX.app
scripts/build-macos-app.sh       # NO_INSTALL=1 to skip the install step

# package the release archives (quick update + full build)
# runs scripts/verify-release-link.sh first: the real x86_64 Catalina link must
# succeed, otherwise no archive is written
scripts/package-release.sh

# package the .app itself: same gate, then it refuses to zip an app whose
# binary has no x86_64 slice
scripts/package-release-macos.sh
```

### Releasing (macOS only for now)

**Every fix or update must be fully released before the change is finished.** Never leave a
fix sitting only in local commits: bump the version, package the archives, push `main`,
publish the GitHub Release with its archives and SHA-256 hashes, and verify every release check
in the same turn. Committed-but-unreleased work is unfinished work.

**Windows is paused until further notice.** Releases carry the macOS archives only: the
`build-windows` workflow is not dispatched, not waited on, and not a release gate, and no
`CREBLOX-<ver>-windows-x64.zip` is packaged, attached or listed in the notes. The Windows code
paths and the workflow stay in the tree, so bringing it back is a dispatch rather than a port
(`AGENTS.md` keeps the exact contract for that day).

`memory.md` is the full runbook. A release is:

1. Bump `Cargo.toml` / `README.md`, refresh `Cargo.lock`, and package the macOS archives with
   `scripts/package-release.sh`; commit `release/CREBLOX-<ver>-update.zip` and
   `release/CREBLOX-<ver>-full.zip` and push `main`.
2. Create the GitHub release for tag `v<ver>` as a **draft** with the notes (byte size +
   SHA-256 per archive, update archive linked first).
3. Dispatch `.github/workflows/release-macos-prebuilt.yml` with `release_tag: v<ver>`. It builds
   and attaches `CREBLOX-<ver>-macos-x64.zip`, appends its size and SHA-256 line, and only then
   un-drafts the release. GitHub does not fire `release: created` for drafts, so the dispatch is
   the trigger; the release stays a draft until the asset is attached.
4. Verify the release before calling it done: the prebuilt asset is attached with its notes
   line, the raw archives return `200` at the printed sizes, `/releases/latest` is this tag and
   not a draft, and the first zip in the notes is the update archive with a hash that matches
   the file. No Windows asset is expected, so its absence is not a failure.

`MACOSX_DEPLOYMENT_TARGET` is pinned to `10.15` in `.cargo/config.toml`, so
`MACOSX_DEPLOYMENT_TARGET=10.15 cargo check` and a bare `cargo check` are equivalent (an
externally set value still wins). Note that `scripts/build-macos-app.sh` builds for the host
CPU (`-C target-cpu=native`) unless `CREBLOX_PORTABLE=1` is set, and it does **not** `lipo`
the slices: a release that must run on Catalina has to be built on an Intel Mac (or built
portable), because an arm64-only bundle cannot launch there.

Bundle fields that matter: `CFBundleIdentifier com.creblox.app`,
`LSMinimumSystemVersion 10.15`, `NSHighResolutionCapable`,
`NSSupportsAutomaticGraphicsSwitching`.

### Verifying from a non-macOS machine (for AI/CI sandboxes)

The crate only compiles for macOS/Windows (`tray`, `roblox_process` and the font tables are
`cfg`-gated). To type-check the macOS code paths from Linux:

```bash
rustup target add x86_64-apple-darwin
# ring's build script assembles Mach-O objects; zig ships a clang that can target darwin
CC_x86_64_apple_darwin=/path/to/zig-cc-darwin \
AR_x86_64_apple_darwin="zig ar" \
cargo check --target x86_64-apple-darwin --all-targets
```

where `zig-cc-darwin` forwards to `zig cc -target x86_64-macos "$@"` and drops the
`--target=x86_64-apple-macosx` argument the `cc` crate injects. This **type-checks** only —
it cannot link AppKit or sign a bundle, so it never replaces a real macOS build. For the same
reason `scripts/verify-release-link.sh` refuses to run on a non-Darwin host instead of
reporting a link it could not have performed.

### Automated VM verification (zero release overhead)

Every change is checked by one command, and none of it reaches a release build:

```bash
scripts/verify.sh
```

| Step | What it proves | Runs where |
|---|---|---|
| `cargo test --locked --manifest-path vm-tests/Cargo.toml --test stub_drift` | Every restated struct field, enum payload and function signature the harness relies on still matches the real `types.rs`, `api.rs`, `auth.rs` and `roblox_process.rs` | Any host |
| `cargo test --locked --manifest-path vm-tests/Cargo.toml --test party_cross_platform` | A macOS-tagged client and a Windows-tagged host create, join, sync HUD statuses and launch over loopback | Any host |
| `cargo test --locked --manifest-path vm-tests/Cargo.toml` | The real `party`, `party_server`, `server_hop`, `net_probe`, `settings_json`, `window_lifecycle`, `memory_pressure`, `refresh_policy`, `scroll`, `release_links`, `sha256`, `zip_update`, chart, inventory, avatar and thumbnail code, plus loopback end-to-end joins | Any host, including a Linux VM where the GUI crate cannot compile |
| `cargo test --locked --manifest-path vm-tests/Cargo.toml --test overlay_ping_e2e` | A replayed Roblox log, mock UDMUX relays on loopback, the real probe chain, the panels JSON written atomically, and the HUD rendered from those bytes | Any host |
| `cargo test --locked --manifest-path vm-tests/Cargo.toml --test shots` | Renders every page in both the dark and light palettes at 1280x800 and 1440x900 with the real egui, and fails on clipped, collapsed or overlapping widgets, text that does not fit, hit targets under 24x24 and contrast below 4.5:1 | Any host |
| `cargo check --locked --target x86_64-apple-darwin` | The whole GUI crate, including `#[cfg(macos)]` FFI and every `#[cfg(test)]` module, still compiles for the release target | Any host with the target installed |
| `cargo test --locked` (macOS only) | The in-crate suites: layout, updater parsing, auth paths, theme tokens, Roblox log parser | A Mac; they need the window and OS APIs |

`vm-tests/` is a **separate package with its own `[workspace]`** that includes the real source
files by path (`#[path = "../../src/party.rs"]`) and supplies stand-ins only for what needs a
window, a Roblox session or macOS (`eframe` stub, `api`, `auth`, `roblox_process`). Add a module
there when you want host-runnable coverage of it, and put new checks in `vm-tests/tests/`.

### Headless UI screenshots

`cargo test --manifest-path vm-tests/Cargo.toml --test shots` renders the launcher's pages with
the real `egui` (0.37, the version the app uses) through a small software rasterizer, at 1280x800
and 1440x900 **in both palettes**, and writes `vm-tests/artifacts/<page>-<width>x<height>.png` and
`<page>-light-<width>x<height>.png`. The pages are Home, Charts, Game details, Party, Settings,
the in-app Updater, the overlay HUD, the inventory viewer (populated and private), the navigation
rail and a player profile - 44 images per run.

The same test is the automated layout check, run once per theme. Every registered widget must
stay inside the window, keep a non-zero size, avoid illegal overlap, fit its text, offer a hit
target of at least 24x24 when interactive, and keep 4.5:1 contrast. That contrast rule is what
keeps accent *text* readable on the light canvas: accents are fills, so their text form goes
through `theme::text_ink` / `theme::ink` (unchanged on dark, an `*_INK` or hue-preserving darker
shade on light), and filled accent buttons paint `ON_ACCENT` rather than white. UI changes
additionally require looking at the images - a green test is not a visual check; the rule is in
`AGENTS.md`.

The GUI crate cannot be linked on a Linux host (`src/ui/*` needs `crate::app::Creblox`, eframe and
the OS APIs), so the screens in `vm-tests/src/screens.rs` mirror `src/ui/*`, `src/theme.rs` and
the overlay; keep them in step when a page's layout changes (and ink accent text at the call
site there, so a fixture that forgets it is caught by the shots test). `vm-tests/artifacts/` is gitignored,
and none of it is part of a release build.

A stand-in can go stale without breaking the harness, so `vm-tests/tests/stub_drift.rs`
re-reads `src/types.rs`, `src/api.rs`, `src/auth.rs` and `src/roblox_process.rs` and fails when
a restated struct field, variant payload or function signature no longer matches the real one.
`scripts/verify.sh` runs it first, so a shape change fails there instead of passing quietly.

Why a release build is untouched:

* the root package does not depend on `vm-tests`, so `cargo build --release` never compiles it;
* every test detail lives in `#[cfg(test)]` or `vm-tests/tests/`, and no test crate appears in
  `[dependencies]` (`[dev-dependencies]` only, which release builds ignore);
* no test flag, thread, timer or log line exists in runtime code, so there is nothing to switch
  off in the shipped app;
* `scripts/package-release.sh` copies an explicit file list (`assets scripts src`, the manifest
  and the two `.command` files) that does not include `vm-tests/`, so no test code or test
  dependency can reach a release archive.

---

## 6. Troubleshooting (Catalina)

| Symptom | Cause / fix |
|---|---|
| "CREBLOX is damaged and can't be opened" | The `.app` is ad-hoc signed. Download through a browser so quarantine is applied normally, or `xattr -dr com.apple.quarantine /Applications/CREBLOX.app`. CREBLOX never modifies the Roblox bundle's signature itself, but FastFlags written inside `RobloxPlayer.app` can invalidate Roblox's own signature — delete that `ClientSettings` folder if Roblox refuses to start. |
| Window opens then closes / `Error: ...` on launch | OpenGL context creation failed. eframe uses glow (OpenGL 3.3+); Catalina on any Metal-capable Mac provides OpenGL 4.1. Very old GPUs without 3.3 cannot run the UI. Check `log.txt` in the data folder. |
| Blurry text or wrong hitboxes | HiDPI is handled by egui; if a scaling tool (e.g. a custom `NSHighResolutionCapable=NO` plist edit) forces 1x, restore the shipped plist. |
| Roblox not detected | Re-scan in Settings → Roblox. Install locations supported: `/Applications`, `~/Applications`, versioned folders. |
| Games launch in a browser instead of Roblox | A browser captured `roblox-player:`. CREBLOX launches the discovered bundle explicitly; re-register Roblox with `open -a Roblox` once, or set the default handler in Safari's preferences. |
| FastFlags don't apply | They are written on launch (`sync_saved_fastflags_before_launch`) and on save. Check both `~/Library/Preferences/com.roblox.Roblox/ClientAppSettings.json` and the bundle copy; Roblox updates wipe the bundle copy. |
| TLS/certificate errors | Networking is `rustls` + bundled `webpki-roots` — it does not use Catalina's system root store, so expired system certificates cannot break it. A corporate MITM proxy will. |
| Menu bar icon missing | `tray_enabled` is off, or another instance owns `.instance.lock`. |
| Party won't connect | The host dialled is the router's answer: a CGNAT or strict router can refuse the port mapping. The party keeps working through the host's Roblox presence, so members still follow the host's server; the bar says the direct link is down. LAN-only parties connect without a mapping at all. |
| Server Hop is greyed out | It needs a live session with a parsed place id; it enables once the log watcher has seen the join banner. A hop also needs at least one other joinable server that is not full. |
| Won't update | Updates are manual: download the archive from **Releases** and run `Update CREBLOX.command` (or `Build CREBLOX.command` on a new machine). There is no in-app update check to debug. If the script cannot find your source folder, check `~/Library/Application Support/CREBLOX/source-folder` and the `Cargo.toml` inside it. |

---

## 7. AI developer context / invariants

Read this before editing. These are not preferences; breaking them breaks Catalina users.

1. **macOS 10.15.7 is the floor.** Never raise `MACOSX_DEPLOYMENT_TARGET`, never call an
   AppKit/Security/UTType API introduced in 11.0+, and never add a dependency whose minimum
   OS is newer. `objc2-app-kit` and `tray-icon` are already at the edge of what Catalina
   allows — check availability annotations before adding more.
2. **glow/OpenGL only.** `wgpu`/Metal-only rendering is deliberately excluded. Do not
   re-enable it "for performance".
3. **Never block the UI thread.** `ui()`, `poll()`, page functions and action handlers must
   not do network requests, file hashing, archive/binary work, `process::Command::status()`
   or sleeps. Use `self.spawn(closure) -> Msg` and handle the result in `poll()`. Process
   enumeration in UI code must use the cached variant.
4. **No `unwrap()`/`expect()` on I/O, network, paths or FFI.** Surface a status string or an
   error card instead. `unwrap()` is acceptable only inside `#[cfg(test)]`.
5. **One theme.** Colours, radii, spacing and type sizes come from `src/theme.rs`
   (`pal(ui)`, `TYPE`, `SPACE`, `on_accent`, `stat_colors`, `card_frame`). No new hard-coded
   hex value for a themed surface, no new magic font size.
6. **Frozen identifiers.** The data-folder *file* names — `settings.json`, `fastflags.json`,
   `playtime.json`, `favorites.txt`, `accounts.dat`, `session.dat`/`session.key` — and the
   FastFlags key names are a data contract: add fields with defaults, never rename or move
   them without a migration. The crate/binary (`creblox`), bundle id (`com.creblox.app`) and
   data folder (`CREBLOX`) were renamed in 0.4.15 behind a one-way migration; do not move
   them back. User-facing strings say CREBLOX.
7. **Preserve launcher features.** FastFlags presets, custom flags, multi-account, overlay,
   tray and deep links all ship. Fix them; don't delete them. The dormant update
   subsystem is the one exception: it is scheduled for deletion, not preservation.
8. **The release contract is `memory.md`.** `Cargo.toml` version == tag, normal release,
   exact asset names, binaries built from the tagged commit, never re-upload an asset.
9. **The macOS binary must contain an x86_64 slice.** Catalina is Intel-only; keep the
   universal build in `scripts/build-macos-app.sh` working.
10. **Test on the target.** `scripts/verify.sh` (VM tests + the `x86_64-apple-darwin` check)
    is the minimum for every change; UI changes are unverified until the app has actually been
    seen on Catalina (or at least on the macOS build you ship).
11. **Project house rule (`AGENTS.md`):** don't read the same file twice in one task unless it
    changed. Search with line numbers, then read one window.

---

## 8. Credits

The native Extras tools from 0.5.97 onward — URI handoff, FastFlag profiles/search, theme packs,
local crash reports, the keystroke overlay, the read-only MCP server, the string catalog, global
shortcuts, launcher shortcuts and the release news feed — are informed by Voidstrap (KloBraticc/Voidstrap,
[github.com/KloBraticc/Voidstrap](https://github.com/KloBraticc/Voidstrap)).
Voidstrap is licensed under [GPL-3.0](https://www.gnu.org/licenses/gpl-3.0.html); these are a
native Rust reimplementation, and no Voidstrap binary, C# or .NET code ships in CREBLOX.

## 9. License

GPL-3.0-only. See `LICENSE`.

*CREBLOX is an unofficial third-party launcher. It is not affiliated with or endorsed by
Roblox Corporation. It never stores passwords, only the session cookie the official login
flow returns.*
