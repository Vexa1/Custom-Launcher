## Quick update (existing installs)

- **CREBLOX-0.5.74-update.zip** — 583787 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.74-update.zip — SHA-256 `054aaaf9abeab65244ca1b537a6963ffaa8d0657c83a8a05fdcda652b4a68cdf`

## Full build (fresh installs)

- **CREBLOX-0.5.74-full.zip** — 929411 bytes — https://github.com/Vexa1/Custom-Launcher/raw/main/release/CREBLOX-0.5.74-full.zip — SHA-256 `da2579952d0564ae14271ce792dad1a9a59c1c22d66d35ecc6861c6aaac3660c`

## What changed

**Thumbnails are load-once now.** A picture that is already uploaded is never asked for again. `request_thumbs` had a 120-second "refresh" that re-resolved and re-downloaded every visible card while automatic refresh was on; it now requests only ids with no texture in RAM at all, and a genuinely failed download still retries after 10 s. Refreshing a list, switching tabs or scrolling back to a row costs no request.

**Roblox's rotated CDN signatures are no longer treated as new pictures.** Every thumbnail re-resolution returns the same image under a fresh `?t=…` query. The app compared the whole URL, so each refresh looked like a new icon, forgot the loaded texture and downloaded it again. URLs are now compared by path (`thumb_pipeline::same_image`), so a rotated signature keeps the entry the card already paints; only a real path change is adopted, and that still bridges through the old texture until the replacement is uploaded.

**The card texture cache is byte-capped and least-recently-used.** It used to hold 192 textures (~28 MB), so two or three screens of scrolling evicted rows the user had just looked at and scrolling back re-downloaded them through a grey placeholder. The card lane now holds 96 MB of uploaded art (~650 256x144 covers, inside the 80–110 MB design range and the 192 MB total), touches every card still on screen each frame, and is only trimmed while strictly over the cap. Gallery and Game Store pass pictures keep their own separate lanes.

**No dimming or placeholder flash over an image that is already on screen.** The hover tint is drawn only when real pixels were painted this frame and never during a fling, so a fast scroll cannot flash a dim rectangle over cards passing under the pointer. Game Details revalidation keeps the gallery and pass URLs it already uploaded instead of re-fetching them, and a genuinely new picture still swaps on one frame when its texture is ready.

**The Friends strip stops greying out on every presence poll.** A poll returns the same headshots with a new CDN signature, and the old code called `forget_image` on each changed URL, dropping the texture egui was painting. Only a genuinely different headshot invalidates the old URL now; a rotated signature keeps the loaded one. The same rule applies to the account's own avatar and profile pictures.

**Tests.** `vm-tests/tests/thumb_load_once.rs` pins both guarantees you asked for: merging a refreshed list or re-visiting already-scrolled rows produces zero requests for cached ids, and a loaded thumbnail never transitions back to Loading/Unloaded through a refresh. `thumb_budget.rs` now checks the byte cap, the strict-over-cap rule and LRU eviction; `thumb_pipeline.rs` checks the 80–110 MB lane size.

`scripts/verify.sh` passes on this host: every vm-test suite, the UI screenshot/layout suite, the full macOS target check and the Windows target check with warnings denied. The final Catalina link could not be run here (no macOS SDK), so the archives were packaged with `CREBLOX_SKIP_LINK_GATE=1`; the source still compile-checks for every macOS target.

