//! The user-facing settings struct and its two colour-mode enums.
//!
//! Kept free of `egui` and of the window types so `vm-tests` can compile the real value and
//! drive the real `settings.json` round trip in a headless VM.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BgMode {
    #[default]
    ThemeDefault,
    SolidColor,
    Wallpaper,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextColorMode {
    #[default]
    Auto,
    White,
    Green,
    Dark,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub dark: bool,
    pub bg_mode: BgMode,
    pub bg_color: [u8; 3],
    pub bg_wallpaper: String,
    pub bg_overlay: f32,
    pub text_mode: TextColorMode,
    pub borders_color: Option<[u8; 3]>,
    pub profile_color: Option<[u8; 3]>,
    pub friends_color: Option<[u8; 3]>,
    pub games_border_color: Option<[u8; 3]>,
    pub text_border_color: Option<[u8; 3]>,
    pub target_fps: Option<u32>,
    pub ram_limit_mb: Option<u32>,
    pub cpu_limit_pct: Option<u8>,
    pub glass_edition: bool,
    pub glass_opacity: f32,
    pub glass_highlight: f32,
    pub corner_roundness: u8,
    pub discord_rpc_enabled: bool,
    pub discord_rpc_show_idle: bool,
    pub discord_rpc_app_id: String,
    pub discord_rpc_details: String,
    pub discord_rpc_state: String,
    pub discord_rpc_idle_text: String,
    pub discord_rpc_show_elapsed: bool,
    pub discord_rpc_show_game_icon: bool,
    pub discord_rpc_show_badge: bool,
    pub discord_rpc_badge_text: String,
    pub discord_rpc_show_game_button: bool,
    pub discord_rpc_game_button_label: String,
    pub discord_rpc_show_second_button: bool,
    pub discord_rpc_second_button_label: String,
    pub discord_rpc_second_button_url: String,
    pub tray_enabled: bool,
    pub tray_minimize_on_close: bool,
    pub start_with_windows: bool,
    pub start_minimized_to_tray: bool,
    pub auto_close_roblox: bool,
    /// Launch a separate Roblox copy per Play instead of reusing the running app.
    pub multi_instance: bool,
    pub notifications_silent: bool,
    pub auto_check_updates: bool,
    /// Check every 30 seconds, then download, install and restart without a click when no
    /// Roblox match is running. Persisted, so the loop resumes after the restart it performs.
    pub auto_update: bool,
    /// Download an available update automatically; installing still needs a click.
    pub auto_download_updates: bool,
    /// Silently re-fetch game lists, player counts and friends activity in the background.
    /// Off means data is only fetched on load, tab change, filter change or an explicit refresh.
    pub auto_refresh: bool,
    /// Show the server region popup on top of the Roblox game window.
    pub overlay_enabled: bool,
    /// Draw the separate click-through key display while a game is running.
    pub keystrokes_enabled: bool,
    pub keystrokes_show_mouse: bool,
    /// BCP-47-ish tag; `i18n::normalize` maps unknown values to English.
    pub locale: String,
    /// Cmd/Ctrl+Shift+L and +O, polled locally; no OS hotkey registration.
    pub global_shortcuts_enabled: bool,
    /// 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right.
    pub overlay_corner: u8,
    /// Seconds before the overlay hides itself; 0 = stay until the game closes.
    pub overlay_duration_secs: u8,
    pub overlay_opacity: f32,
    pub overlay_show_ip: bool,
    pub overlay_show_job_id: bool,
    /// Where the user dragged each in-game HUD panel, in points from that panel's corner
    /// anchor. Written by the tray's "Edit Overlay Position" mode; a missing panel sits in
    /// its corner slot, which is already stacked clear of the others.
    pub overlay_panels: Vec<crate::overlay_spec::PanelOffset>,
    /// Show the "Connected server" badge in the launcher window.
    pub show_server_badge: bool,
    /// Bring the launcher to the front when you leave a game.
    pub return_to_launcher_on_leave: bool,
    /// Minimize the launcher when a game is launched.
    pub minimize_on_game_launch: bool,
    /// Quit the launcher window while a game runs (a tiny headless helper reopens it).
    pub close_launcher_during_game: bool,
    pub overlay_stats_enabled: bool,
    /// The party member strip: who is in the party and which server they are in.
    pub party_overlay: bool,
    pub party_overlay_corner: u8,
    pub overlay_stats_corner: u8,
    pub overlay_stats_cpu: bool,
    pub overlay_stats_ram: bool,
    pub overlay_stats_ping: bool,
    pub overlay_stats_session: bool,
    pub overlay_stats_clock: bool,
    pub overlay_stats_fps_cap: bool,
    pub overlay_flags_enabled: bool,
    pub overlay_flags_corner: u8,
    pub overlay_flags_max_lines: u8,
    /// Show the game name / players / place ID overlay in game.
    pub overlay_game_enabled: bool,
    pub overlay_game_corner: u8,
    /// Optional picture (PNG / JPG / WEBP) drawn inside the game.
    pub overlay_image_enabled: bool,
    pub overlay_image_path: String,
    /// 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right.
    pub overlay_image_corner: u8,
    /// Picture height as a percentage of the game window height.
    pub overlay_image_size: u8,
    pub overlay_image_opacity: f32,
    pub overlay_image_offset_x: i16,
    pub overlay_image_offset_y: i16,
    /// The box the HUD editor saved, in points from the game area's top-left. `w`/`h` at 0
    /// mean "use the corner, height and offsets above", so a picture that was never dragged
    /// keeps following its size slider. `x`/`y` are only read while `w`/`h` are set, so the
    /// offset sliders below keep their own meaning.
    pub overlay_image_x: i16,
    pub overlay_image_y: i16,
    pub overlay_image_w: u16,
    pub overlay_image_h: u16,
    /// Draw a crosshair in the middle of the Roblox window.
    pub crosshair_enabled: bool,
    /// 0 dot, 1 cross, 2 circle, 3 cross + dot.
    pub crosshair_style: u8,
    pub crosshair_size: u8,
    pub crosshair_thickness: u8,
    pub crosshair_gap: u8,
    pub crosshair_color: [u8; 3],
    pub crosshair_opacity: f32,
    pub crosshair_offset_x: i8,
    pub crosshair_offset_y: i8,
    /// Master switch: off means no moving interface at all.
    pub animations_enabled: bool,
    /// Hover fades, selection rings and the sliding nav indicator (needs the master switch).
    pub hover_animations: bool,
    /// Animated login backdrop and appearance previews.
    pub animated_backgrounds: bool,
    /// Play game preview videos (uses RAM, CPU and data).
    pub video_previews: bool,
    /// PNG drawn as the crosshair instead of the shapes (empty = shapes).
    pub crosshair_image: String,
    /// Server browser quick filters - these stack with each other.
    pub server_filter_low_ping: bool,
    pub server_filter_few_players: bool,
    pub server_filter_good_fps: bool,
    /// Optional ranges for the server browser.
    pub server_min_players: Option<u32>,
    pub server_max_players: Option<u32>,
    pub server_max_ping: Option<u32>,
    /// Show the people in each server (fetched on demand, never for every server at once).
    pub server_show_players: bool,
    /// Matchmaker: list public servers and join the best-ranked one instead of the default.
    /// Off means every Play is a normal launch, exactly as before.
    pub matchmaker_enabled: bool,
    /// Ping ceiling for a server to qualify (0 = no limit). Independent of the server
    /// browser's `server_max_ping` so filtering the list does not change where Play goes.
    pub matchmaker_max_ping: Option<u32>,
    /// Servers the player asked to never be sent to again by the Matchmaker.
    pub matchmaker_skip: Vec<String>,
    /// Scheduling priority requested for the Roblox game process. The exact nice value in
    /// `process_priority` is applied; a refusal is shown, never replaced with another value.
    pub roblox_priority: crate::process_priority::ProcessPriority,
    /// Master switch for the asset proxy. Off means no listener, no thread and no socket.
    pub proxy_enabled: bool,
    /// `env` (launch variables, the default), `system` (networksetup fallback) or `hosts`
    /// (the marked `/etc/hosts` block, which needs the helper).
    pub proxy_method: String,
    /// Loopback port. 58444 on purpose: Fleasion uses 58443, and both may run.
    pub proxy_port: u16,
    /// Block Roblox telemetry hosts while the proxy is on.
    pub proxy_telemetry_block: bool,
    /// Keep the bounded in-memory capture list.
    pub proxy_capture: bool,
    /// Also write captured assets to a capped disk cache (off by default).
    pub proxy_capture_disk: bool,
    /// Highest TLS version offered on the client-facing side of an intercepted connection:
    /// `1.2` (default, what the Roblox client negotiates) or `1.3`. Reported by Copy diagnostics.
    pub proxy_tls_max: String,
    /// Remember that the CREBLOX CA was added to Roblox's own CA files, so a Roblox update can
    /// re-apply it without asking again. Off means the feature was never used.
    pub proxy_ca_in_bundle: bool,
}

impl Settings {
    /// Reset the whole Discord group, leaving every other setting alone.
    pub fn reset_discord_presence(&mut self) {
        let d = Self::default();
        self.discord_rpc_enabled = d.discord_rpc_enabled;
        self.discord_rpc_show_idle = d.discord_rpc_show_idle;
        self.discord_rpc_app_id = d.discord_rpc_app_id;
        self.discord_rpc_details = d.discord_rpc_details;
        self.discord_rpc_state = d.discord_rpc_state;
        self.discord_rpc_idle_text = d.discord_rpc_idle_text;
        self.discord_rpc_show_elapsed = d.discord_rpc_show_elapsed;
        self.discord_rpc_show_game_icon = d.discord_rpc_show_game_icon;
        self.discord_rpc_show_badge = d.discord_rpc_show_badge;
        self.discord_rpc_badge_text = d.discord_rpc_badge_text;
        self.discord_rpc_show_game_button = d.discord_rpc_show_game_button;
        self.discord_rpc_game_button_label = d.discord_rpc_game_button_label;
        self.discord_rpc_show_second_button = d.discord_rpc_show_second_button;
        self.discord_rpc_second_button_label = d.discord_rpc_second_button_label;
        self.discord_rpc_second_button_url = d.discord_rpc_second_button_url;
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: false,
            bg_mode: BgMode::ThemeDefault,
            bg_color: [22, 30, 46],
            bg_wallpaper: String::new(),
            bg_overlay: 0.42,
            text_mode: TextColorMode::Auto,
            borders_color: None,
            profile_color: None,
            friends_color: None,
            games_border_color: None,
            text_border_color: None,
            target_fps: None,
            ram_limit_mb: None,
            cpu_limit_pct: None,
            glass_edition: false,
            glass_opacity: 0.56,
            glass_highlight: 0.72,
            corner_roundness: 12,
            discord_rpc_enabled: true,
            discord_rpc_show_idle: true,
            discord_rpc_app_id: String::new(),
            discord_rpc_details: "{game}".to_string(),
            discord_rpc_state: "{region} · {ping} ms".to_string(),
            discord_rpc_idle_text: "Browsing CREBLOX".to_string(),
            discord_rpc_show_elapsed: true,
            discord_rpc_show_game_icon: true,
            discord_rpc_show_badge: true,
            discord_rpc_badge_text: "CREBLOX Launcher".to_string(),
            discord_rpc_show_game_button: true,
            discord_rpc_game_button_label: "View Game".to_string(),
            discord_rpc_show_second_button: false,
            discord_rpc_second_button_label: "Party Invite".to_string(),
            discord_rpc_second_button_url: String::new(),
            tray_enabled: true,
            tray_minimize_on_close: true,
            start_with_windows: false,
            start_minimized_to_tray: true,
            auto_close_roblox: true,
            multi_instance: false,
            notifications_silent: false,
            auto_check_updates: true,
            auto_update: false,
            auto_download_updates: false,
            auto_refresh: true,
            overlay_enabled: true,
            keystrokes_enabled: false,
            keystrokes_show_mouse: true,
            locale: "en".to_string(),
            global_shortcuts_enabled: false,
            overlay_corner: 3,
            overlay_duration_secs: 10,
            overlay_opacity: 0.92,
            overlay_show_ip: true,
            overlay_show_job_id: false,
            show_server_badge: true,
            return_to_launcher_on_leave: true,
            minimize_on_game_launch: false,
            close_launcher_during_game: false,
            // On by default: the server panel already defaults on, and a default install
            // that shows a region but no CPU/RAM/ping reads as "the stats are broken".
            overlay_stats_enabled: true,
            party_overlay: true,
            party_overlay_corner: 2,
            overlay_stats_corner: 1,
            overlay_stats_cpu: true,
            overlay_stats_ram: true,
            overlay_stats_ping: true,
            overlay_stats_session: true,
            overlay_stats_clock: false,
            overlay_stats_fps_cap: true,
            overlay_flags_enabled: false,
            overlay_flags_corner: 0,
            overlay_panels: Vec::new(),
            overlay_flags_max_lines: 12,
            overlay_game_enabled: false,
            overlay_game_corner: 2,
            overlay_image_enabled: false,
            overlay_image_path: String::new(),
            overlay_image_corner: 0,
            overlay_image_size: 25,
            overlay_image_opacity: 0.9,
            overlay_image_offset_x: 0,
            overlay_image_offset_y: 0,
            overlay_image_x: 0,
            overlay_image_y: 0,
            overlay_image_w: 0,
            overlay_image_h: 0,
            crosshair_enabled: false,
            crosshair_style: 3,
            crosshair_size: 18,
            crosshair_thickness: 2,
            crosshair_gap: 4,
            crosshair_color: [255, 60, 60],
            crosshair_opacity: 0.9,
            crosshair_offset_x: 0,
            crosshair_offset_y: 0,
            animations_enabled: true,
            hover_animations: true,
            animated_backgrounds: true,
            video_previews: true,
            crosshair_image: String::new(),
            server_filter_low_ping: false,
            server_filter_few_players: false,
            server_filter_good_fps: false,
            server_min_players: None,
            server_max_players: None,
            server_max_ping: None,
            server_show_players: true,
            matchmaker_enabled: false,
            matchmaker_max_ping: None,
            matchmaker_skip: Vec::new(),
            roblox_priority: crate::process_priority::ProcessPriority::Default,
            proxy_enabled: false,
            proxy_method: "env".to_string(),
            proxy_port: crate::netproxy::DEFAULT_PORT,
            proxy_telemetry_block: false,
            proxy_capture: false,
            proxy_capture_disk: false,
            proxy_tls_max: crate::netproxy::server::MaxTls::default()
                .key()
                .to_string(),
            proxy_ca_in_bundle: false,
        }
    }
}
