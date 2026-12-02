#![recursion_limit = "1024"]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod app;
mod assets;
mod auth;
mod auto_update;
mod autorelease;
mod avatar_anim;
/// egui from the one place this crate gets it, so shared modules can name its types
/// without a direct `egui` dependency.
pub use eframe::egui;

mod avatar_3d;
mod avatar_render;
mod avatar_scene;
mod avatar_sync;
mod chart_feed;
mod companion;
mod crash_report;
mod discord_rpc;
mod extras;
mod fastflag_profiles;
mod fastflags;
mod friend_names;
mod keystrokes;
mod keystrokes_window;
mod launcher_shortcuts;
mod game_log;
mod game_overlay;
mod helper;
mod global_shortcuts;
mod home_hydrate;
mod i18n;
mod inventory;
mod live_refresh;
mod log_tail;
mod matchmaker;
mod mcp;
mod mcp_protocol;
mod news;
mod news_feed;
mod memory_pressure;
#[cfg(target_os = "macos")]
mod memory_pressure_macos;
mod net_probe;
mod netproxy;
mod overlay_spec;
mod overlay_window;
mod party;
mod party_hud;
mod party_server;
mod platform;
mod playtime;
mod process_priority;
mod profile_cache;
mod ram_budget;
mod refresh_policy;
mod release_links;
// The content-override release calls `backup` and `BundleStore` directly; this release ships
// the service and its inspection UI, so a few of its API items have no in-crate caller yet.
#[allow(dead_code)]
mod roblox_bundle;
mod roblox_cache;
mod roblox_process;
mod scroll;
mod server_hop;
mod settings;
mod settings_json;
mod sha256;
mod shortcuts;
mod startup_log;
mod strap_import;
#[allow(dead_code)]
mod telemetry;
mod theme;
mod theme_packs;
mod thumb_alias;
mod thumb_pipeline;
mod thumbnail_cache;
mod tray;
mod types;
mod ui;
mod updater;
mod uri_handoff;
mod video_preview;
mod watchdog;
mod window_lifecycle;

#[cfg(windows)]
mod zip_update;

use std::env;

use app::Creblox;
use auth::log;
use roblox_process::launch_from_uri;

// A frame of this UI allocates a lot of short-lived vertex, text and string
// buffers. mimalloc handles that pattern with less CPU and less fragmentation
// than the system allocator, on both macOS and Windows.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> eframe::Result<()> {
    // Before any argument, settings or window work: a GUI build has no console, so a panic
    // or an unexplained close must leave a file behind.
    #[cfg(windows)]
    {
        crate::startup_log::install();
        crate::startup_log::milestone("start");
    }
    crate::crash_report::install();
    let result = app_main();
    crate::startup_log::exit_milestone(if result.is_ok() { 0 } else { 1 });
    result
}

fn app_main() -> eframe::Result<()> {
    let args: Vec<String> = env::args().collect();
    // In-game overlay window (transparent, click-through, follows the Roblox window).
    if args
        .get(1)
        .is_some_and(|a| a == game_overlay::OVERLAY_WINDOW_FLAG)
    {
        if let Some(spec) = args.get(2) {
            // Never swallow this: if the window cannot be created the whole overlay is gone,
            // and the launcher would only see "the child exited" with no reason.
            if let Err(e) = overlay_window::run(std::path::PathBuf::from(spec)) {
                log(&format!("overlay: window failed to start: {e}"));
            }
        }
        crate::startup_log::set_exit_reason("overlay_child");
        return Ok(());
    }
    // Headless helper that outlives the launcher window while a game is running.
    if args.get(1).is_some_and(|a| a == companion::COMPANION_FLAG) {
        companion::run();
        crate::startup_log::set_exit_reason("companion");
        return Ok(());
    }
    if args
        .get(1)
        .is_some_and(|a| a == keystrokes_window::WINDOW_FLAG)
    {
        crate::startup_log::set_exit_reason("keystrokes_window");
        return keystrokes_window::run();
    }
    // The privileged helper, started by launchd as root. Before anything else so it never
    // touches the GUI, the data folder or `log.txt`.
    if args.get(1).is_some_and(|a| a == helper::DAEMON_FLAG) {
        if let Err(error) = helper::run_daemon() {
            eprintln!("creblox helper: {error}");
            std::process::exit(2);
        }
        return Ok(());
    }
    // Local, opt-in, read-only MCP server on stdin/stdout. Never opens a listen socket.
    if args.get(1).is_some_and(|a| a == "--mcp") {
        if let Err(e) = mcp::run() {
            log(&format!("mcp: {e}"));
        }
        crate::startup_log::set_exit_reason("mcp");
        return Ok(());
    }
    if updater::try_run_quiet_apply_cli(&args) {
        crate::startup_log::set_exit_reason("quiet_apply");
        return Ok(());
    }
    if let Some(u_args) = updater::try_parse_updater_cli(&args) {
        crate::startup_log::set_exit_reason("updater_window");
        return updater::run_updater_window(u_args);
    }
    updater::cleanup_old_binary();
    // Started by a roblox-player: link from the website? Launch the game and exit.
    if let Some(arg) = args.get(1) {
        if let Some(uri) = uri_handoff::extract_player_uri(arg) {
            if let Err(e) = launch_from_uri(&uri, false) {
                log(&format!("Launch failed: {e}"));
            }
            crate::startup_log::set_exit_reason("uri_launch");
            return Ok(());
        }
        let uri = arg.as_str();
        // A party invite link opens the launcher with the code already in the join box.
        if uri.starts_with("creblox://party/") {
            party::set_pending_invite(uri);
        }
    }
    // Windows: the `creblox:` scheme has to exist in the per-user registry for a link to
    // reach this process at all. Best effort, no elevation, and harmless to repeat.
    #[cfg(windows)]
    if let Err(e) = roblox_process::register_invite_protocol() {
        log(&format!(
            "party: could not register the creblox: link handler: {e}"
        ));
    }

    log(&format!(
        "app: CREBLOX v{} starting",
        env!("CARGO_PKG_VERSION")
    ));
    let boot_settings = auth::load_settings();
    crate::startup_log::milestone("config_loaded");
    let start_in_tray = tray::should_start_in_tray(&args, boot_settings.tray_enabled);
    // A restarted-after-update instance must not defer to the copy that is still closing.
    let relaunched = args.iter().any(|a| a == "--updated");
    if !relaunched
        && !start_in_tray
        && boot_settings.tray_enabled
        && tray::try_focus_existing_instance()
    {
        crate::startup_log::set_exit_reason("existing_instance");
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1200.0, 780.0])
        .with_min_inner_size([900.0, 600.0]);
    if start_in_tray {
        viewport = viewport.with_visible(false);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        // A launcher is event-driven: it only needs a frame when something changed. Vsync
        // stays on so a burst of repaints cannot tear, and the event loop blocks instead of
        // returning: `run_native` runs until the last window closes, then `main` exits.
        glow_options: eframe::egui_glow::GlowConfiguration {
            vsync: true,
            ..Default::default()
        },
        run_and_return: false,
        ..Default::default()
    };
    let result = eframe::run_native(
        "CREBLOX",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            crate::startup_log::milestone("window_created");
            let mut app = Creblox::new(cc, start_in_tray);
            app.apply_startup_invite();
            app.sync_keystrokes_on_startup();
            Ok(Box::new(app))
        }),
    );
    crate::startup_log::set_exit_reason(if result.is_ok() {
        "run_native_ok"
    } else {
        "run_native_err"
    });
    if let Err(e) = &result {
        // A bundled app has no terminal: log it and tell the user, instead of the icon
        // bouncing and the app closing with no explanation.
        log(&format!("app: failed to start: {e}"));
        #[cfg(target_os = "macos")]
        {
            let message = e
                .to_string()
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', " ");
            let script = format!(
                "display alert \"CREBLOX could not start\" message \"{message}\" as critical"
            );
            let _ = std::process::Command::new("/usr/bin/osascript")
                .args(["-e", &script])
                .status();
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use crate::roblox_process::{
        LogSessionState, extract_active_place_id_from_log, inspect_player_log_text,
        parse_crash_handler_attachment,
    };
    use std::path::PathBuf;

    #[test]
    fn parses_crash_handler_pid_and_log() {
        let cmd = r#"RobloxCrashHandler.exe --attachment=attachment_0.747_Player_E6E63_last.log=C:\Users\Test User\AppData\Local\Roblox\logs\0.747.0_Player_E6E63_last.log --database=C:\logs --annotation=PID=4208 --annotation=PlatformId=2"#;
        let parsed = parse_crash_handler_attachment(cmd);
        assert_eq!(
            parsed,
            Some((
                4208,
                PathBuf::from(
                    r"C:\Users\Test User\AppData\Local\Roblox\logs\0.747.0_Player_E6E63_last.log"
                )
            ))
        );
    }

    #[test]
    fn detects_roblox_log_lifecycle_states() {
        let tray_log = "AppState/TrayMode\nInfo [FLog::Systray] Systray initialized in sync mode\nInfo [FLog::WndProcessCheck] waitForNewPlayerProcess";
        assert_eq!(
            inspect_player_log_text(tray_log, tray_log.len() as u64),
            (LogSessionState::TrayOnly, true)
        );

        let playing_teleport = "[FLog::SingleSurfaceApp] launchUGCGame: (stage:Native).\n[FLog::SessionTransitionFSM] Entered play session.\n[FLog::SingleSurfaceApp] setStage: (stage:UGCGame)\n[FLog::SessionTransitionFSM] Teleported.\n[FLog::SessionTransitionFSM] Entered play session.";
        assert_eq!(
            inspect_player_log_text(playing_teleport, playing_teleport.len() as u64),
            (LogSessionState::Playing, false)
        );

        let finished_play = format!(
            "{playing_teleport}\n[FLog::SingleSurfaceApp] returnToLuaApp: (stage:UGCGame).\n[FLog::SingleSurfaceApp] setStage: (stage:LuaApp)\n[FLog::SessionTransitionFSM] Entered app session."
        );
        assert_eq!(
            inspect_player_log_text(&finished_play, finished_play.len() as u64),
            (LogSessionState::AppAfterPlay, false)
        );

        let resumed_play =
            format!("{finished_play}\n[FLog::SessionTransitionFSM] Entered play session.");
        assert_eq!(
            inspect_player_log_text(&resumed_play, resumed_play.len() as u64),
            (LogSessionState::Playing, false)
        );

        let app_only = "[FLog::SingleSurfaceApp] setStage: (stage:LuaApp)\n[FLog::SessionTransitionFSM] Entered app session.";
        assert_eq!(
            inspect_player_log_text(app_only, app_only.len() as u64),
            (LogSessionState::AppOnly, false)
        );

        // Some Roblox builds only write returnToLuaApp when the player leaves; without the
        // FSM marker this must still end the session instead of staying on Playing forever.
        let return_only = "[FLog::SingleSurfaceApp] launchUGCGame: (stage:Native).\n\
[FLog::SessionTransitionFSM] Entered play session.\n\
[FLog::SingleSurfaceApp] returnToLuaApp: (stage:UGCGame).";
        assert_eq!(
            inspect_player_log_text(return_only, 40_000),
            (LogSessionState::AppAfterPlay, false)
        );
    }

    #[test]
    fn extracts_latest_joined_place_id_from_player_log() {
        let log = "2026-06-16T12:28:19Z,28.4,a9,6 [FLog::Output] ! Joining game 'cf9da149-3ee6' place 1818 at 128.116.1.1\n\
                   2026-06-16T12:35:00Z,42.1,b1,6 [FLog::Output] ! Joining game '11111111-2222' place 2753915549 at 128.116.2.2";
        assert_eq!(extract_active_place_id_from_log(log), Some(2753915549));
        assert_eq!(extract_active_place_id_from_log("random text"), None);
    }
}
