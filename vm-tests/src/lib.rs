//! Dev-only harness for the launcher's host-independent modules.
//!
//! Each module below is the *real* source file from `src/`, included by path and backed by the
//! small stand-ins in this crate for the parts that need a window, a Roblox session or macOS.
//! `cargo test --manifest-path vm-tests/Cargo.toml` therefore exercises the shipping code in a
//! Linux VM, where the GUI crate itself cannot compile.
//!
//! This package is not referenced by `Cargo.toml` at the repository root and ships in no
//! release artifact.

// `src/settings_json.rs` writes settings.json with one long `json!` block.
#![recursion_limit = "512"]

pub mod api;
pub mod auth;
pub mod roblox_process;
pub mod types;

// Headless UI rendering (dev-only): real egui, software rasterizer, PNGs in `artifacts/`.
pub mod gallery;
pub mod hud;
pub mod screens;
pub mod shots;

#[path = "../../src/ui/icons.rs"]
pub mod icons;

#[path = "../../src/avatar_anim.rs"]
pub mod avatar_anim;

pub use ::egui;

#[path = "../../src/avatar_render.rs"]
pub mod avatar_render;

#[path = "../../src/avatar_scene.rs"]
pub mod avatar_scene;

#[path = "../../src/avatar_sync.rs"]
pub mod avatar_sync;

#[path = "../../src/chart_feed.rs"]
pub mod chart_feed;

#[path = "../../src/home_hydrate.rs"]
pub mod home_hydrate;

#[path = "../../src/friend_names.rs"]
pub mod friend_names;

#[path = "../../src/live_refresh.rs"]
pub mod live_refresh;

#[path = "../../src/thumbnail_cache.rs"]
pub mod thumbnail_cache;

#[path = "../../src/thumb_alias.rs"]
pub mod thumb_alias;

#[path = "../../src/thumb_pipeline.rs"]
pub mod thumb_pipeline;

#[path = "../../src/game_log.rs"]
pub mod game_log;

#[path = "../../src/log_tail.rs"]
pub mod log_tail;

#[path = "../../src/matchmaker.rs"]
pub mod matchmaker;

#[path = "../../src/inventory.rs"]
pub mod inventory;

#[path = "../../src/net_probe.rs"]
pub mod net_probe;

#[path = "../../src/ui/controls.rs"]
pub mod controls;

#[path = "../../src/ui/update_card.rs"]
pub mod update_card;

#[path = "../../src/overlay_spec.rs"]
pub mod overlay_spec;

#[path = "../../src/autorelease.rs"]
pub mod autorelease;

#[path = "../../src/watchdog.rs"]
pub mod watchdog;

#[path = "../../src/settings.rs"]
pub mod settings;

#[path = "../../src/process_priority.rs"]
pub mod process_priority;

#[path = "../../src/launcher_shortcuts.rs"]
pub mod launcher_shortcuts;

#[path = "../../src/strap_import.rs"]
pub mod strap_import;

#[path = "../../src/startup_log.rs"]
pub mod startup_log;

#[path = "../../src/uri_handoff.rs"]
pub mod uri_handoff;

#[path = "../../src/fastflag_profiles.rs"]
pub mod fastflag_profiles;

#[path = "../../src/theme_packs.rs"]
pub mod theme_packs;

#[path = "../../src/crash_report.rs"]
pub mod crash_report;

#[path = "../../src/keystrokes.rs"]
pub mod keystrokes;

#[path = "../../src/mcp_protocol.rs"]
pub mod mcp_protocol;

#[path = "../../src/i18n.rs"]
pub mod i18n;

#[path = "../../src/shortcuts.rs"]
pub mod shortcuts;

#[path = "../../src/news.rs"]
pub mod news;

#[path = "../../src/discord_rpc.rs"]
pub mod discord_rpc;

#[path = "../../src/theme.rs"]
pub mod theme;

#[path = "../../src/settings_json.rs"]
pub mod settings_json;

#[path = "../../src/profile_cache.rs"]
pub mod profile_cache;

#[path = "../../src/memory_pressure.rs"]
pub mod memory_pressure;

#[path = "../../src/auto_update.rs"]
pub mod auto_update;

#[path = "../../src/party_hud.rs"]
pub mod party_hud;

#[path = "../../src/ram_budget.rs"]
pub mod ram_budget;

#[path = "../../src/refresh_policy.rs"]
pub mod refresh_policy;

#[path = "../../src/party.rs"]
pub mod party;

#[path = "../../src/party_server.rs"]
pub mod party_server;

#[path = "../../src/scroll.rs"]
pub mod scroll;

#[path = "../../src/server_hop.rs"]
pub mod server_hop;

#[path = "../../src/release_links.rs"]
pub mod release_links;

#[path = "../../src/sha256.rs"]
pub mod sha256;

#[path = "../../src/roblox_bundle.rs"]
pub mod roblox_bundle;

#[path = "../../src/roblox_cache.rs"]
pub mod roblox_cache;

// The privileged helper's control protocol and socket: the shipping code, run on a socket pair
// and on a real unix socket, so the permission check is the same code the daemon uses.
#[path = "../../src/helper/control.rs"]
pub mod helper_control;
#[path = "../../src/helper/hosts.rs"]
pub mod helper_hosts;
// The real module, so anything that names `crate::helper` compiles here too. Its macOS-only
// branches drop out on the test host; `status` then answers `unavailable`.
#[path = "../../src/helper/mod.rs"]
pub mod helper;
#[path = "../../src/netproxy/upstream.rs"]
pub mod netproxy_upstream;

#[path = "../../src/netproxy/mod.rs"]
pub mod netproxy;

#[path = "../../src/window_lifecycle.rs"]
pub mod window_lifecycle;

#[path = "../../src/zip_update.rs"]
pub mod zip_update;
