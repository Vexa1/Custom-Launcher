use eframe::egui::{self, RichText, Sense};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::api::*;
use crate::auth::*;
use crate::avatar_3d::{
    fetch_asset_overlay, fetch_asset_texture_hashes, load_avatar_3d_data_ex, Avatar3DState,
};
use crate::discord_rpc::{
    DiscordRpcClient, DiscordRpcConfig, PresenceContext, PresenceOptions, render_game_activity,
    render_idle_activity,
};
use crate::fastflags::{FastFlagsConfig, load_fastflags, save_fastflags, sync_client_fastflags};
use crate::roblox_process::*;
use crate::theme::*;
use crate::tray::{
    TrayController, TrayEvent, TrayState, is_startup_enabled, sync_startup_path_if_enabled,
};
use crate::types::*;
use crate::ui::menu::*;
use crate::ui::widgets::*;
use crate::updater::*;
use crate::video_preview;

/// One frame's "something changed on screen" bit.
///
/// `mark` is idempotent and `take` clears it, so a burst of changes inside one frame still
/// asks for a single repaint, and a frame that changed nothing asks for none.
#[derive(Default)]
struct RepaintFlag(bool);

impl RepaintFlag {
    fn mark(&mut self) {
        self.0 = true;
    }

    fn take(&mut self) -> bool {
        std::mem::take(&mut self.0)
    }
}

pub struct Creblox {
    pub ctx: egui::Context,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub sid: String,
    /// Set by `mark_dirty` when this frame changed something, consumed by `flush_repaint` at
    /// the end of the frame. A frame with no changes does not request another one.
    repaint_dirty: RepaintFlag,

    pub page: Page,
    pub back: Page,
    pub status: String,
    pub settings: Settings,
    /// Last value seen by the Settings page's "did anything change" check. Comparing
    /// against this avoids deep-cloning the whole struct on every frame the page is open.
    pub settings_snapshot: Settings,
    /// Cached tails of the two log files shown on the Logs page, refreshed at most once a
    /// second instead of being re-read from disk on every frame.
    pub logs_view: Option<(String, String)>,
    pub logs_view_at: Option<Instant>,
    /// Logs tab state: 0 = all, 1 = INFO, 2 = WARN, 3 = ERROR.
    pub logs_level: u8,
    pub logs_query: String,
    pub logs_autoscroll: bool,
    pub player_path: Option<PathBuf>,
    pub handler: String,

    pub cookie: Option<String>,
    pub quick_login: Option<QuickLoginState>,

    pub search: String,
    /// Functional Cmd/Ctrl+K palette: games, friends and settings in one list.
    pub command_palette_open: bool,
    pub command_query: String,
    pub command_selected: usize,
    pub searched: String,
    pub searching: bool,
    pub results: Option<Result<Vec<Game>, String>>,
    pub manual_game_open: bool,
    pub manual_game_input: String,
    pub manual_game_loading: bool,
    pub manual_game_focus_requested: bool,
    pub manual_game_err: Option<String>,
    pub active_private_server: Option<(u64, u64, String)>,

    pub sorts: Option<Result<Vec<Sort>, String>>,
    pub chart: usize,
    /// Which settings section is open (0 accounts ... 7 updates). Runtime only.
    pub settings_section: u8,
    /// Chart filters: minimum players online and minimum like percentage.
    /// No clamping here: the rail's thumb is clamped when it is drawn, the filter is not.
    pub chart_min_players: u64,
    /// No upper limit until the user types a maximum into its pill.
    pub chart_max_players: Option<u64>,
    pub chart_min_rating: u8,
    /// How many games each Home row shows; grows as you keep asking for more.
    /// Charts feed: natural order until the user asks for a shuffle.
    pub feed_shuffled: bool,
    /// Order used by the friends list that the home page "+" opens.
    pub friends_sort: FriendsSort,
    /// Games feed cache. Rebuilt only when a filter (or the data) changes, so drawing the
    /// feed never sorts or clones the catalogue again.
    pub feed_pool: Vec<Game>,
    pub feed_sig: u64,
    /// Recently loaded profiles, bounded and least-recently-used, so going back to a
    /// profile is instant and the shelf cannot grow without limit.
    pub profile_cache: crate::profile_cache::ProfileCache,
    /// Thumbnails waiting to be asked for: on-screen cards first, newest first.
    pub thumb_queue: crate::thumb_pipeline::ThumbQueue,
    /// Ids drawn inside the viewport or its lookahead band this frame. Only these may
    /// download a resolved URL, so a refresh cannot pull hundreds of off-screen pictures
    /// back into RAM (and evict the rows the user is looking at).
    pub thumb_visible_ids: HashSet<u64>,
    /// The same ids, shared with the download workers: a job for a row the user has already
    /// scrolled past is dropped before its request or decode starts.
    pub thumb_viewport: crate::thumb_pipeline::Viewport,
    /// Image URLs the launcher downloads itself. Cards show a placeholder for these instead
    /// of handing them back to egui's loader, so nothing is fetched twice.
    pub thumb_owned: HashSet<String>,
    pub thumb_owned_dirty: bool,
    /// Decoded, card-sized pixels waiting for a frame slot to be uploaded.
    pub thumb_pixels: std::collections::VecDeque<(String, egui::ColorImage)>,
    /// Uploaded textures and replacement aliases, shared live with the widgets. An upload
    /// takes the write lock for the one URL it adds; a card only takes the read lock.
    pub thumb_cache: crate::thumbnail_cache::SharedThumbCache,
    /// Which lane each uploaded texture came from, so gallery pictures can never evict a card
    /// thumbnail when their own budget overflows.
    pub thumb_budget: crate::thumb_pipeline::TextureBudget,
    /// Image URLs that are Game Details gallery pictures rather than card thumbnails.
    pub thumb_gallery: HashSet<String>,
    /// Image URLs that are Game Store pass pictures, which have their own cache lane.
    pub thumb_passes: HashSet<String>,
    /// Image URLs that are user headshots, which have their own small cache lane.
    pub thumb_headshots: HashSet<String>,
    /// Bytes each uploaded thumbnail texture holds, so the RAM budget is byte-accurate.
    pub thumb_bytes: HashMap<String, usize>,
    /// One thumbnail batch in flight; the next is taken when this one answers.
    pub thumb_in_flight: bool,
    /// Image URLs in the current download batch, so a failure can be forgotten (and asked
    /// for again) instead of leaving a card on its placeholder forever.
    pub thumb_downloading: HashSet<String>,
    /// URLs whose download/decode failed, and when. They stop being owned immediately (the
    /// card may fall back), and are requested again after `FAILED_RETRY`.
    pub thumb_failed_at: HashMap<String, Instant>,
    /// The Friends strip's faces for this frame: user id plus the resolved headshot URL.
    /// Set by `page_home`; they are not grid rows, so the vertical viewport never prunes them.
    pub friend_thumbs: Vec<(u64, String)>,
    /// True on a frame that drew the Friends strip, so the list above is dropped the moment
    /// Home is left instead of requesting faces from another page.
    pub friend_thumbs_live: bool,
    /// Faces the current page is drawing right now, protected from headshot-lane eviction.
    pub friend_thumbs_keep: HashSet<String>,
    /// When each friend headshot was last handed to the download pool, so a face that really
    /// cannot be fetched is retried on a clock instead of on every frame.
    pub friend_thumb_tries: HashMap<String, Instant>,
    /// User ids already in an `avatar-headshot` batch, so a pending slot is not asked twice.
    pub friend_thumb_ids_in_flight: HashSet<u64>,
    /// When each friend id was last sent to a headshot batch, so an avatar Roblox never
    /// finishes rendering is retried on a clock instead of in a loop.
    pub friend_thumb_id_tries: HashMap<u64, Instant>,
    /// Set when a section button is clicked, consumed by the page scroll area.
    pub scroll_to_top: bool,
    /// Cursor, dedupe set and back-off for the charts feed's infinite scroll.
    pub chart_feed: crate::chart_feed::ChartFeed,
    /// The filter boxes' text, owned here so typing survives every frame.
    pub chart_players_box: crate::chart_feed::FilterBox,
    pub chart_max_players_box: crate::chart_feed::FilterBox,
    pub chart_like_box: crate::chart_feed::FilterBox,
    pub chart_visits_box: crate::chart_feed::FilterBox,
    /// Seed of the random game order; "Shuffle" changes it.
    pub feed_salt: u64,
    /// Minimum visit count filter for the games feed.
    pub chart_min_visits: u64,
    /// Visit counts per universe id, fetched in the background.
    pub game_visits: HashMap<u64, u64>,
    pub visits_requested: HashSet<u64>,

    pub recent_ids: Vec<u64>, // place ids
    pub recent: Vec<Game>,
    pub fav_ids: Vec<u64>, // place ids
    pub favs: Vec<Game>,

    pub wide: HashMap<u64, String>,
    pub icon: HashMap<u64, String>,
    pub requested: HashMap<u64, Instant>,
    pub game_video_ids: HashMap<u64, Option<u64>>,
    pub video_id_requested: HashSet<u64>,
    pub decoded_videos: HashMap<u64, Arc<video_preview::DecodedPreviewVideo>>,
    pub video_lru: Vec<u64>,
    pub video_decode_requested: HashSet<u64>,
    pub hovered_game_id: Option<u64>,
    pub hover_start: Option<Instant>,
    pub hover_play_start: Option<Instant>,
    pub active_video_texture: Option<(u64, u64, egui::TextureHandle)>,
    /// Decaying estimate of how fast the page is moving, so a scroll frame can skip hover
    /// work instead of animating and previewing every card that sweeps under the pointer.
    pub scroll_pace: crate::scroll::ScrollPace,
    /// `scroll_pace` as a plain flag, published once per frame for the drawing code.
    pub fast_scroll: bool,

    pub sorts_sync_started: Option<Instant>,
    pub saved_sync_started: Option<Instant>,
    pub auth_sync_started: Option<Instant>,
    pub last_sorts_sync: Option<Instant>,
    pub last_saved_sync: Option<Instant>,
    pub last_auth_sync: Option<Instant>,
    /// Stale-while-revalidate state: Home sections, the Charts catalogue, one game's details.
    /// A refresh behind data never blanks the page; only the first load of an empty page may
    /// ever draw a skeleton.
    pub home_freshness: crate::live_refresh::Freshness,
    pub charts_freshness: crate::live_refresh::Freshness,
    pub game_freshness: crate::live_refresh::Freshness,
    /// The next `Msg::Sorts` may re-rank the chart rows. Set by an explicit refresh or a first
    /// load; a background sync only takes fresh numbers, so nothing jumps under the pointer.
    pub sorts_rerank_on_merge: bool,
    /// When and at which level macOS pressure last caused a flush, for the debounce.
    pub last_pressure_action: Option<(Instant, crate::memory_pressure::Level)>,
    /// The party HUD tiles: who is in the party, and who just dropped out of it.
    pub party_hud: crate::party_hud::Tracker,
    pub just_launched: Vec<(u64, Instant)>,
    pub pending_favs: HashMap<u64, (bool, Instant)>,
    pub was_focused: bool,
    pub auto_close_flag: Arc<AtomicBool>,
    pub watcher_stop: Arc<AtomicBool>,
    pub last_roblox_launch_ms: Arc<AtomicU64>,
    /// The priority choice, in the watcher's compact encoding. Changing Settings stores it
    /// here so the next scan re-applies the exact value to every live Roblox process.
    pub roblox_priority_flag: Arc<AtomicU8>,

    pub friend_names: Vec<String>,
    pub friends: Vec<User>,
    pub friends_err: Option<String>,
    pub adding_friend: bool,
    pub new_friend: String,
    pub friend_searched: String,
    pub friend_searching: bool,
    pub friend_search_loading_more: bool,
    pub friend_search_cursor: Option<String>,
    pub friend_search_verified: HashSet<u64>,
    pub friend_search_results: Option<Result<Vec<User>, String>>,
    pub friend_sent: HashSet<u64>,
    pub social_tab: SocialTab,
    pub social_lists: HashMap<SocialTab, Vec<User>>,
    pub social_cursors: HashMap<SocialTab, Option<String>>,
    pub social_loading: HashSet<SocialTab>,
    pub social_loading_more: HashSet<SocialTab>,
    pub social_errs: HashMap<SocialTab, String>,
    pub social_responding: HashSet<u64>,
    pub toasts: Vec<ToastNotification>,
    pub next_toast_id: u64,
    pub known_friend_requests: Option<HashSet<u64>>,
    pub last_requests_poll: Option<Instant>,
    pub update_checked: bool,
    pub notification_history: Vec<NotificationItem>,
    pub roblox_update_available: Option<(String, String)>,
    pub seen_notifications: SeenNotifications,
    pub notified_kill_pids: HashSet<u32>,
    pub last_autokill_toast: Option<Instant>,
    pub app_update_available: Option<CrebloxRelease>,
    pub app_update_checking: bool,
    pub app_update_checked: bool,
    pub app_update_status: Option<String>,
    /// True while a fresh macOS release has not attached its prebuilt app yet. The check loop
    /// skips the ETag in this state so the next poll sees the newly uploaded asset.
    pub app_update_waiting_prebuilt: bool,
    /// When the wait loop should ask GitHub again. Waiting must keep re-checking even when
    /// automatic updates are off, because the user asked for this update manually.
    pub app_update_wait_next: Option<Instant>,
    pub app_update_downloading: bool,
    pub app_update_progress: Option<(Arc<AtomicU64>, Arc<AtomicU64>)>,
    pub app_update_zip: Option<PathBuf>,
    pub app_update_installing: bool,
    /// Live stage and streamed output of the in-app installer (no Terminal window).
    pub app_update_install: Option<crate::updater::UpdateProgress>,
    pub app_update_error: Option<String>,
    /// Installer/compiler output kept after a failed install so the error row can expand it.
    pub app_update_error_log: Vec<String>,
    pub app_update_error_open: bool,
    /// Automatic updates: the 30-second loop, gameplay deferral and failed-tag guard.
    pub auto_updater: crate::auto_update::AutoUpdate,
    /// This download was started by the automatic loop, so it installs itself when ready.
    pub auto_update_download: bool,
    /// ETag of the last latest-release answer; the checking thread updates it.
    pub auto_update_etag: Arc<Mutex<Option<String>>>,
    /// The latest tag the loop already tried and failed, so the card can say so.
    pub auto_update_failed_note: Option<String>,
    pub update_token_input: String,
    pub update_token_saved: bool,
    pub app_patch_applied: Option<String>,
    pub app_staged_patch: Option<PathBuf>,

    pub username: String,
    pub me: Option<Profile>,
    pub me_err: Option<String>,

    pub my_profile: Option<FriendProfile>,
    pub my_profile_loading: bool,
    pub my_profile_err: Option<String>,
    pub profile_bio_expanded: bool,
    pub profile_editing: bool,
    pub profile_edit_bio: String,
    pub profile_saving_bio: bool,
    pub profile_save_err: Option<String>,

    pub friend_profile: Option<FriendProfile>,
    pub friend_loading: bool,
    pub friend_err: Option<String>,
    /// The profile currently streaming in, section by section.
    pub friend_stream: Option<crate::profile_cache::FriendStream>,
    /// The friend circle under the pointer, and since when, so the prefetch waits for a
    /// short dwell instead of firing on every mouse sweep.
    pub hovered_friend: Option<u64>,
    pub friend_hover_start: Option<Instant>,
    /// Friends whose profile is already being fetched, so a hover never queues twice.
    pub friend_prefetching: HashSet<u64>,

    pub avatar_state: Option<AvatarState>,
    pub avatar_palette: Vec<PaletteColor>,
    pub avatar_loading: bool,
    pub avatar_pending: u32,
    /// Optimistic equip state, debounced sync and its revision counter.
    pub avatar_sync: crate::avatar_sync::AvatarSync,
    pub avatar_seq: u64,
    pub avatar_err: Option<String>,
    pub avatar_tab: AvatarTab,
    pub avatar_search: String,
    pub avatar_color_target: BodyColorTarget,
    pub avatar_items: HashMap<AvatarTab, Vec<AvatarAsset>>,
    pub avatar_cursors: HashMap<AvatarTab, Option<String>>,
    pub avatar_items_loading: Option<AvatarTab>,
    pub avatar_items_err: Option<String>,
    pub avatar_outfits: Option<Vec<OutfitItem>>,
    pub avatar_outfits_page: u32,
    pub avatar_outfits_more: bool,
    pub avatar_outfits_loading: bool,
    pub avatar_outfits_err: Option<String>,
    pub avatar_body_part_filter: BodyPartFilter,
    pub avatar_outfit_filter: OutfitFilter,
    pub avatar_save_outfit_open: bool,
    pub avatar_save_outfit_name: String,
    pub avatar_outfit_saving: bool,
    pub avatar_3d: Avatar3DState,

    pub game_tab: GameTab,
    pub game_extra: Option<GameExtra>,
    /// Last loaded details per universe. Reopening a game paints these immediately and
    /// only revalidates when they are older than the TTL, instead of blanking the page.
    pub game_extra_cache: HashMap<u64, (GameExtra, Instant)>,
    pub game_media_idx: usize,
    pub game_passes_loading: bool,
    pub game_passes_err: Option<String>,
    pub game_servers_loading: bool,
    /// A Matchmaker launch is choosing and joining; a second Play is ignored until it answers.
    pub matchmaker_running: bool,
    pub game_servers_err: Option<String>,
    pub server_sort: ServerSort,
    pub server_exclude_full: bool,

    pub wallpaper_tex: Option<(String, egui::TextureHandle)>,
    pub wallpaper_loading: Option<String>,
    pub wallpaper_err: Option<String>,
    pub settings_advanced_open: bool,
    pub last_ram_trim_check: Option<Instant>,
    pub discord_rpc: DiscordRpcClient,
    pub app_started_epoch_secs: u64,
    pub active_roblox_place_id: Option<u64>,
    pub active_roblox_started_at: Option<u64>,
    /// Playtime per place ID, loaded once at startup and only written when a game ends.
    pub playtime: HashMap<u64, crate::playtime::GamePlay>,
    /// `(place id, start)` of the session being timed, if any.
    pub playtime_session: Option<(u64, Instant)>,
    pub server_info: Option<crate::roblox_process::ServerInfo>,
    /// Party socket: one background thread, idle until Create/Join.
    pub party: crate::party::PartyHandle,
    pub party_state: Option<crate::party::PartySnapshot>,
    pub party_join_code: String,
    pub party_error: Option<String>,
    pub party_invite_open: bool,
    /// Last presence sent to the party, so no repaint can spam the socket with frames.
    /// The last party launch whose server had no seat for this member, with the free slots
    /// the room list reported.
    pub party_full: Option<(crate::party::PartyLaunch, u64)>,
    /// A member who asked the host to move the party out of a full server.
    pub party_hop_from: Option<String>,
    /// Counts launches whose slot check is in flight, so a slower, older answer cannot
    /// launch after a newer one has taken over.
    party_follow_seq: u64,
    pub party_presence: Option<(crate::party::PartyStatus, u64, String)>,
    pub server_locations: HashMap<String, String>,
    pub server_location_pending: HashSet<String>,
    pub game_overlay: crate::game_overlay::OverlayManager,
    pub pending_discord_launch: Option<(u64, Option<Game>, Instant)>,
    pub discord_resolved_games: HashMap<u64, (Game, Option<String>)>,
    pub discord_resolving_places: HashSet<u64>,
    pub tray: TrayController,
    pub window_visible: bool,
    /// Any Roblox process is running (watcher report). Unlike `active_roblox_place_id`
    /// this does not depend on parsing the player log, so it is what keeps the overlay
    /// helper alive (and responding to tray/settings changes) during a whole session.
    pub roblox_running: bool,
    pub tray_minimize_balloon_shown: bool,
    pub allow_close_exit: bool,
    /// Whether the launcher lives in the menu bar with no window. Set when a game starts and
    /// cleared only by "Open CREBLOX": a finished game never puts the window back.
    pub lifecycle: crate::window_lifecycle::Lifecycle,
    /// While hidden: whether the app has been inactive at least once since hiding. A click
    /// on the Dock icon flips inactive -> active, which reopens the window; the menu-bar
    /// click that hid it leaves the app active, so that alone does not undo the hide.
    pub hidden_seen_inactive: bool,
    /// Watchdog for "the launcher says it is on but no window is on screen".
    pub last_window_check: Option<Instant>,
    /// Checks the real AppKit window state after a restore, not just our own flag.
    #[cfg(target_os = "macos")]
    pub last_visibility_check: Option<Instant>,
    pub last_overlay_check: Option<Instant>,
    /// The tray's "Edit Overlay Position" mode is open: the HUD is draggable and the
    /// overlay process is waiting for a Confirm / Esc.
    pub overlay_editing: bool,
    /// The Player Inventory Viewer modal, when one is open.
    pub inventory: Option<crate::ui::page_inventory::InventoryView>,
    /// Last look at the editor's answer file.
    pub last_overlay_edit_check: Option<Instant>,
    /// Frames to wait after showing the window before raising it over Roblox.
    pub raise_frames: u8,
    pub pending_start_in_tray_frames: u8,
    pub startup_err: Option<String>,

    pub saved_accounts: Vec<StoredAccount>,
    pub fastflags: FastFlagsConfig,
    pub extras: crate::extras::ExtrasState,
    pub assets: crate::assets::AssetsState,
    pub ff_new_key: String,
    pub ff_new_val: String,
    pub ff_json_buf: String,
    pub ff_json_open: bool,
    pub ff_err: Option<String>,
}

impl Creblox {
    pub fn new(cc: &eframe::CreationContext<'_>, start_in_tray: bool) -> Self {
        // Undo a system proxy a previous process left behind before anything can apply a new
        // one. The work runs on its own thread; the window opens immediately.
        crate::netproxy::startup_recovery();
        // Once an image is on the GPU, egui does not need its CPU-side pixels.
        // Dropping them frees tens of MB with thumbnails, wallpapers and video
        // frames loaded, and nothing in the app reads image data back.
        cc.egui_ctx.options_mut(|o| o.reduce_texture_memory = true);
        let (tx, rx) = channel();
        let sid = new_session_id();
        let cookie = load_cookie();
        let logged_in = cookie.is_some();
        let mut settings = load_settings();
        crate::global_shortcuts::install(tx.clone());
        crate::global_shortcuts::set_enabled(settings.global_shortcuts_enabled);
        let startup_live = is_startup_enabled();
        if startup_live {
            sync_startup_path_if_enabled(settings.start_minimized_to_tray);
        }
        if settings.start_with_windows != startup_live {
            settings.start_with_windows = startup_live;
            save_settings(&settings);
        }
        let settings_snapshot = settings.clone();
        let tray = TrayController::new(
            TrayState {
                enabled: settings.tray_enabled,
                window_visible: !start_in_tray,
                status_line: if logged_in {
                    "Starting session...".to_string()
                } else {
                    "Not signed in".to_string()
                },
                tooltip: "CREBLOX".to_string(),
                discord_rpc_enabled: settings.discord_rpc_enabled,
                signed_in: logged_in,
                server_line: String::new(),
                job_id: String::new(),
                hop_enabled: false,
                roblox_running: false,
                accounts: Vec::new(),
                overlay_server: settings.overlay_enabled,
                overlay_stats: settings.overlay_stats_enabled,
                overlay_crosshair: settings.crosshair_enabled,
                overlay_party: settings.party_overlay,
                overlay_editing: false,
            },
            tx.clone(),
            cc.egui_ctx.clone(),
        );
        // Built before the struct literal because it needs a clone of `tx`, which the
        // literal itself takes ownership of.
        let party = crate::party::PartyHandle::new(tx.clone(), cc.egui_ctx.clone());
        let saved_accounts = load_accounts();
        let fastflags = load_fastflags();
        let _ = sync_client_fastflags(&fastflags, settings.target_fps, &[]);
        install_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, &settings);
        crate::ui::icons::preload(&cc.egui_ctx);
        let auto_update_enabled = settings.auto_update;
        let auto_close_flag = Arc::new(AtomicBool::new(settings.auto_close_roblox));
        let watcher_stop = Arc::new(AtomicBool::new(false));
        let last_roblox_launch_ms = Arc::new(AtomicU64::new(0));
        let roblox_priority_flag = Arc::new(AtomicU8::new(settings.roblox_priority.index()));
        start_roblox_watcher(
            tx.clone(),
            cc.egui_ctx.clone(),
            Arc::clone(&auto_close_flag),
            Arc::clone(&watcher_stop),
            Arc::clone(&last_roblox_launch_ms),
            Arc::clone(&roblox_priority_flag),
        );
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            tx,
            rx,
            sid,
            repaint_dirty: RepaintFlag::default(),
            page: if logged_in { Page::Home } else { Page::Login },
            back: Page::Login,
            status: if logged_in {
                String::new()
            } else {
                "Sign in with Quick Login to use the launcher.".to_string()
            },
            settings,
            settings_snapshot,
            logs_view: None,
            logs_view_at: None,
            logs_level: 0,
            logs_query: String::new(),
            logs_autoscroll: true,
            player_path: find_player(),
            handler: handler_status(),
            cookie,
            quick_login: None,
            search: String::new(),
            command_palette_open: false,
            command_query: String::new(),
            command_selected: 0,
            searched: String::new(),
            searching: false,
            results: None,
            manual_game_open: false,
            manual_game_input: String::new(),
            manual_game_loading: false,
            manual_game_focus_requested: false,
            manual_game_err: None,
            active_private_server: None,
            sorts: {
                // Instant first paint from the last session; the background sync
                // replaces this with fresh charts a moment later.
                let cached = crate::api::load_sorts_cache();
                if cached.is_empty() {
                    None
                } else {
                    Some(Ok(cached))
                }
            },
            chart: 0,
            settings_section: 0,
            chart_min_players: 0,
            chart_max_players: None,
            chart_min_rating: 0,
            feed_shuffled: false,
            friends_sort: FriendsSort::RecentlyActive,
            feed_pool: Vec::new(),
            feed_sig: 0,
            profile_cache: crate::profile_cache::ProfileCache::new(),
            thumb_queue: crate::thumb_pipeline::ThumbQueue::new(),
            thumb_visible_ids: HashSet::new(),
            thumb_viewport: std::sync::Arc::new(std::sync::Mutex::new(HashSet::new())),
            thumb_owned: HashSet::new(),
            thumb_owned_dirty: false,
            thumb_pixels: std::collections::VecDeque::new(),
            thumb_cache: crate::thumbnail_cache::new_cache(),
            thumb_budget: crate::thumb_pipeline::TextureBudget::default(),
            thumb_gallery: HashSet::new(),
            thumb_passes: HashSet::new(),
            thumb_headshots: HashSet::new(),
            thumb_bytes: HashMap::new(),
            thumb_in_flight: false,
            thumb_downloading: HashSet::new(),
            thumb_failed_at: HashMap::new(),
            friend_thumbs: Vec::new(),
            friend_thumbs_live: false,
            friend_thumbs_keep: HashSet::new(),
            friend_thumb_tries: HashMap::new(),
            friend_thumb_ids_in_flight: HashSet::new(),
            friend_thumb_id_tries: HashMap::new(),
            scroll_to_top: false,
            chart_feed: crate::chart_feed::ChartFeed::default(),
            chart_players_box: crate::chart_feed::FilterBox::default(),
            chart_max_players_box: crate::chart_feed::FilterBox::default(),
            chart_like_box: crate::chart_feed::FilterBox::default(),
            chart_visits_box: crate::chart_feed::FilterBox::default(),
            feed_salt: 0x5EED_1234_ABCD_0001,
            chart_min_visits: 0,
            game_visits: HashMap::new(),
            visits_requested: HashSet::new(),
            recent_ids: read_ids("recent.txt"),
            recent: Vec::new(),
            fav_ids: read_ids("favorites.txt"),
            favs: Vec::new(),
            wide: HashMap::new(),
            icon: HashMap::new(),
            requested: HashMap::new(),
            game_video_ids: HashMap::new(),
            video_id_requested: HashSet::new(),
            decoded_videos: HashMap::new(),
            video_lru: Vec::new(),
            video_decode_requested: HashSet::new(),
            hovered_game_id: None,
            hover_start: None,
            hover_play_start: None,
            active_video_texture: None,
            scroll_pace: crate::scroll::ScrollPace::new(),
            fast_scroll: false,
            sorts_sync_started: None,
            saved_sync_started: None,
            auth_sync_started: None,
            last_sorts_sync: None,
            last_saved_sync: None,
            last_auth_sync: None,
            home_freshness: crate::live_refresh::Freshness::default(),
            charts_freshness: crate::live_refresh::Freshness::default(),
            game_freshness: crate::live_refresh::Freshness::default(),
            sorts_rerank_on_merge: false,
            last_pressure_action: None,
            party_hud: crate::party_hud::Tracker::new(),
            just_launched: Vec::new(),
            pending_favs: HashMap::new(),
            was_focused: true,
            auto_close_flag,
            watcher_stop,
            last_roblox_launch_ms,
            roblox_priority_flag,
            friend_names: Vec::new(),
            friends: crate::api::load_friends_cache(),
            friends_err: None,
            adding_friend: false,
            new_friend: String::new(),
            friend_searched: String::new(),
            friend_searching: false,
            friend_search_loading_more: false,
            friend_search_cursor: None,
            friend_search_verified: HashSet::new(),
            friend_search_results: None,
            friend_sent: HashSet::new(),
            social_tab: SocialTab::Requests,
            social_lists: HashMap::new(),
            social_cursors: HashMap::new(),
            social_loading: HashSet::new(),
            social_loading_more: HashSet::new(),
            social_errs: HashMap::new(),
            social_responding: HashSet::new(),
            toasts: Vec::new(),
            next_toast_id: 0,
            known_friend_requests: None,
            last_requests_poll: None,
            update_checked: false,
            notification_history: Vec::new(),
            roblox_update_available: None,
            seen_notifications: load_seen_notifications(),
            notified_kill_pids: HashSet::new(),
            last_autokill_toast: None,
            app_update_available: None,
            app_update_checking: false,
            app_update_checked: false,
            app_update_status: None,
            app_update_waiting_prebuilt: false,
            app_update_wait_next: None,
            app_update_downloading: false,
            app_update_progress: None,
            app_update_zip: None,
            app_update_installing: false,
            app_update_install: None,
            app_update_error: None,
            app_update_error_log: Vec::new(),
            app_update_error_open: false,
            auto_updater: crate::auto_update::AutoUpdate::new(auto_update_enabled),
            auto_update_download: false,
            auto_update_etag: Arc::new(Mutex::new(None)),
            auto_update_failed_note: None,
            update_token_input: String::new(),
            update_token_saved: crate::updater::has_github_update_token(),
            app_patch_applied: None,
            app_staged_patch: None,
            username: String::new(),
            me: None,
            me_err: None,
            my_profile: None,
            my_profile_loading: false,
            my_profile_err: None,
            profile_bio_expanded: false,
            profile_editing: false,
            profile_edit_bio: String::new(),
            profile_saving_bio: false,
            profile_save_err: None,
            friend_profile: None,
            friend_loading: false,
            friend_err: None,
            friend_stream: None,
            hovered_friend: None,
            friend_hover_start: None,
            friend_prefetching: HashSet::new(),
            avatar_state: None,
            avatar_palette: Vec::new(),
            avatar_loading: false,
            avatar_pending: 0,
            avatar_sync: crate::avatar_sync::AvatarSync::default(),
            avatar_seq: 0,
            avatar_err: None,
            avatar_tab: AvatarTab::Wearing,
            avatar_search: String::new(),
            avatar_color_target: BodyColorTarget::All,
            avatar_items: HashMap::new(),
            avatar_cursors: HashMap::new(),
            avatar_items_loading: None,
            avatar_items_err: None,
            avatar_outfits: None,
            avatar_outfits_page: 1,
            avatar_outfits_more: false,
            avatar_outfits_loading: false,
            avatar_outfits_err: None,
            avatar_body_part_filter: BodyPartFilter::All,
            avatar_outfit_filter: OutfitFilter::All,
            avatar_save_outfit_open: false,
            avatar_save_outfit_name: String::new(),
            avatar_outfit_saving: false,
            avatar_3d: Avatar3DState::default(),
            game_tab: GameTab::About,
            game_extra: None,
            game_extra_cache: HashMap::new(),
            game_media_idx: 0,
            game_passes_loading: false,
            game_passes_err: None,
            game_servers_loading: false,
            matchmaker_running: false,
            game_servers_err: None,
            server_sort: ServerSort::Default,
            server_exclude_full: false,
            wallpaper_tex: None,
            wallpaper_loading: None,
            wallpaper_err: None,
            settings_advanced_open: false,
            last_ram_trim_check: None,
            discord_rpc: DiscordRpcClient::new(),
            app_started_epoch_secs: now_unix_ms() / 1000,
            active_roblox_place_id: None,
            roblox_running: false,
            active_roblox_started_at: None,
            playtime: crate::playtime::load(),
            playtime_session: None,
            server_info: None,
            party,
            party_state: None,
            party_join_code: String::new(),
            party_error: None,
            party_invite_open: false,
            party_presence: None,
            party_full: None,
            party_hop_from: None,
            party_follow_seq: 0,
            server_locations: HashMap::new(),
            server_location_pending: HashSet::new(),
            game_overlay: crate::game_overlay::OverlayManager::new(),
            pending_discord_launch: None,
            discord_resolved_games: HashMap::new(),
            discord_resolving_places: HashSet::new(),
            tray,
            window_visible: !start_in_tray,
            tray_minimize_balloon_shown: false,
            allow_close_exit: false,
            lifecycle: crate::window_lifecycle::Lifecycle::new(),
            hidden_seen_inactive: false,
            last_window_check: None,
            #[cfg(target_os = "macos")]
            last_visibility_check: None,
            last_overlay_check: None,
            overlay_editing: false,
            inventory: None,
            last_overlay_edit_check: None,
            raise_frames: 0,
            pending_start_in_tray_frames: if start_in_tray { 2 } else { 0 },
            startup_err: None,
            saved_accounts,
            fastflags,
            extras: crate::extras::ExtrasState::default(),
            assets: crate::assets::AssetsState::default(),
            ff_new_key: String::new(),
            ff_new_val: String::new(),
            ff_json_buf: String::new(),
            ff_json_open: false,
            ff_err: None,
        };
        crate::thumbnail_cache::publish_cache(&cc.egui_ctx, app.thumb_cache.clone());
        // Let a later launch (Finder, Dock, `open`, Spotlight) ask this instance to show
        // itself instead of the second process exiting with nothing on screen.
        #[cfg(target_os = "macos")]
        // A quit from the menu bar happens while this thread may not tick, so the tray gets
        // the overlay cleanup directly instead of waiting for a frame.
        #[cfg(target_os = "macos")]
        crate::tray::set_quit_cleanup(|| crate::game_overlay::quit_overlays());
        // macOS tells us when the system is short of memory; the source only posts a level.
        #[cfg(target_os = "macos")]
        crate::memory_pressure_macos::start();
        #[cfg(target_os = "macos")]
        crate::tray::start_instance_listener(app.tx.clone(), app.ctx.clone());
        // A Dock click while no window is on screen is an app activation, and eframe stops
        // ticking once the window is ordered out - so this cannot live in `update()`.
        #[cfg(target_os = "macos")]
        crate::tray::start_reopen_watcher(app.tx.clone(), app.ctx.clone());
        // A Dock click arrives as `applicationShouldHandleReopen:hasVisibleWindows:`, which
        // winit does not implement, so it is added to winit's own delegate class here.
        #[cfg(target_os = "macos")]
        crate::tray::install_dock_reopen_handler();
        // Starting hidden only works with a menu-bar icon; without one the process would
        // run with no window and no way to bring it back.
        if start_in_tray && !app.tray.available() {
            crate::auth::log("tray: icon unavailable at startup - showing the window");
            app.restore_from_tray();
        }
        app.apply_runtime_resource_limits(false);
        app.sync_discord_presence();
        app.sync_tray_state();
        if app.settings.bg_mode == BgMode::Wallpaper && !app.settings.bg_wallpaper.trim().is_empty()
        {
            let path = app.settings.bg_wallpaper.clone();
            app.request_wallpaper_load(path);
        }
        if app.cookie.is_some() {
            app.sync_sorts(true);
            app.sync_saved(true);
            app.sync_auth_session(true);
        }
        app
    }

    pub fn spawn(&self, job: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    pub fn is_sync_active(started: &Option<Instant>) -> bool {
        started.is_some_and(|t| t.elapsed() < Duration::from_secs(30))
    }

    pub fn is_stale(last: &Option<Instant>, started: &Option<Instant>, interval: Duration) -> bool {
        if Self::is_sync_active(started) {
            return false;
        }
        match (last, started) {
            (Some(t), _) => t.elapsed() >= interval,
            (None, None) => true,
            (None, Some(s)) => s.elapsed() >= interval,
        }
    }

    /// Prefetches one more charts page when the feed allows it.
    ///
    /// The guards matter: an in-flight request, a missing cursor, a `429` window still ticking
    /// or a scroll that fires every frame all end here, so the same page is never requested
    /// twice and a throttled API is left alone until its own wait has passed.
    pub fn request_chart_more(&mut self) {
        if self.cookie.is_none() || !self.chart_feed.can_fetch(Instant::now()) {
            return;
        }
        let Some(token) = self.chart_feed.next.clone() else {
            return;
        };
        let sid = self.sid.clone();
        let cookie = self.cookie.clone();
        self.chart_feed.in_flight = true;
        self.spawn(move || {
            Msg::ChartMore(crate::api::fetch_sorts_more(&sid, cookie.as_deref(), &token))
        });
    }

    /// Applies a silent catalogue refresh to the ranked grid without re-sorting it.
    ///
    /// The grid is a cache of every chart, so its numbers have to follow the fresh data, but
    /// re-sorting it would drag cards out from under the pointer. A card that is still in the
    /// catalogue takes the fresh game at the position it already holds; new games and a
    /// genuinely new ranking arrive through the pool rebuild on the next frame.
    pub fn patch_feed_pool(&mut self) {
        let Some(Ok(sorts)) = &self.sorts else {
            return;
        };
        if self.feed_pool.is_empty() {
            return;
        }
        let fresh: Vec<Game> = sorts
            .iter()
            .flat_map(|sort| sort.games.iter().cloned())
            .collect();
        crate::live_refresh::patch_games(&mut self.feed_pool, &fresh);
    }

    pub fn sync_sorts(&mut self, force: bool) {
        if self.cookie.is_none() {
            return;
        }
        if !force && Self::is_sync_active(&self.sorts_sync_started) {
            return;
        }
        self.sid = new_session_id();
        self.sorts_sync_started = Some(Instant::now());
        // Silent: the catalogue on screen keeps drawing while this runs.
        self.charts_freshness.request();
        // Only an explicit refresh (or the first load) may re-rank the rows; a silent one takes
        // the numbers and leaves every card where the user can see it.
        self.sorts_rerank_on_merge |= force;
        let sid = self.sid.clone();
        let cookie = self.cookie.clone();
        self.spawn(move || Msg::Sorts(fetch_sorts(&sid, cookie.as_deref())));
    }

    pub fn sync_saved(&mut self, force: bool) {
        let Some(cookie) = self.cookie.clone() else {
            return;
        };
        if !force && Self::is_sync_active(&self.saved_sync_started) {
            return;
        }
        self.saved_sync_started = Some(Instant::now());
        // Silent: Continue/Favorites keep their cards and textures while this runs.
        self.home_freshness.request();
        let uid = self.me.as_ref().map(|p| p.user.id);
        let r = self.recent_ids.clone();
        let f = self.fav_ids.clone();
        self.spawn(move || Msg::SavedSynced(fetch_saved_synced(&cookie, uid, r, f)));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_toast(
        &mut self,
        source: NotificationSource,
        kind: ToastKind,
        title: impl Into<String>,
        body: impl Into<String>,
        avatar: Option<String>,
        primary_action: Option<(String, ToastAction)>,
        secondary_action: Option<(String, ToastAction)>,
        duration: f64,
        show_popup: bool,
    ) {
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let id = self.next_toast_id;
        let now = self.ctx.input(|i| i.time);
        let title_s = title.into();
        let body_s = body.into();

        if self.notification_history.len() >= 50 {
            self.notification_history.remove(0);
        }
        self.notification_history.push(NotificationItem {
            id,
            source,
            kind,
            title: title_s.clone(),
            body: body_s.clone(),
            avatar: avatar.clone(),
            primary_action: primary_action.clone(),
            secondary_action: secondary_action.clone(),
            created_secs: now,
            read: matches!(self.page, Page::Notifications),
        });

        if show_popup && !self.settings.notifications_silent {
            if self.toasts.len() >= 4 {
                self.toasts.remove(0);
            }
            self.toasts.push(ToastNotification {
                id,
                kind,
                title: title_s,
                body: body_s,
                avatar,
                primary_action,
                secondary_action,
                created_at: now,
                duration,
                paused_at: None,
                dismissed_at: None,
            });
        }
        self.mark_dirty();
    }

    /// A short, non-blocking confirmation for something the user just did.
    ///
    /// It uses the same top-centre toast host as background alerts: no focus change, no
    /// dimmed page, auto-dismiss, the countdown pauses on hover and the card can be closed
    /// early. Silent mode still suppresses the popup, where the status line remains.
    pub fn toast(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.push_toast(
            NotificationSource::Creblox,
            ToastKind::Success,
            title,
            body,
            None,
            None,
            None,
            4.2,
            true,
        );
    }

    pub fn check_updates(&mut self, manual: bool) {
        let player = self.player_path.clone();
        if manual {
            self.status = "Checking for Roblox updates...".to_string();
        }
        self.spawn(move || Msg::UpdateCheckResult(manual, check_roblox_update(player.as_deref())));
    }

    pub fn install_app_update(&mut self) {
        // A press is always a deliberate retry, including after an automatic attempt failed.
        self.auto_updater.clear_failure();
        self.auto_update_failed_note = None;
        if self.app_update_downloading || self.app_update_installing {
            return;
        }
        let Some(zip) = self.app_update_zip.clone() else {
            return;
        };
        let Some(version) = self
            .app_update_available
            .as_ref()
            .map(|r| r.version.clone())
        else {
            return;
        };
        // A cached source overlay from an earlier attempt must not start the slow compile while
        // the release is still inside its prebuilt-app grace period. A cached prebuilt app is
        // always safe to install.
        if self
            .app_update_available
            .as_ref()
            .is_some_and(crate::updater::waits_for_prebuilt)
            && !zip
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(crate::release_links::is_macos_app_zip)
        {
            self.begin_prebuilt_wait();
            return;
        }
        self.app_update_error = None;
        self.app_update_error_log.clear();
        self.app_update_error_open = false;
        self.auto_updater.install_started();
        self.app_update_installing = true;
        self.app_update_status = Some(format!("Installing v{version}..."));
        self.status = format!("Installing CREBLOX v{version}...");
        // The installer runs here, with piped stdio. The window draws the stage, a progress
        // bar and the streamed output, and closes itself only once the build is done.
        let progress = crate::updater::UpdateProgress::new();
        self.app_update_install = Some(progress.clone());
        let ctx = self.ctx.clone();
        let log_source = progress.clone();
        self.spawn(move || {
            let result = crate::updater::install_update_in_app(&zip, &version, &progress, &ctx);
            // Keep the compiler output even though the live progress is dropped on failure.
            let lines = log_source
                .log()
                .lock()
                .map(|lines| lines.clone())
                .unwrap_or_default();
            Msg::AppInstallDone(version.clone(), result, lines)
        });
    }

    pub fn save_update_token(&mut self) {
        let token = self.update_token_input.trim().to_string();
        if token.is_empty() {
            self.app_update_error = Some("Paste a GitHub token first.".to_string());
            return;
        }
        match crate::updater::save_github_update_token(&token) {
            Ok(()) => {
                self.update_token_input.clear();
                self.update_token_saved = true;
                self.app_update_error = None;
                self.app_update_status =
                    Some("GitHub token saved. Checking releases...".to_string());
                self.check_app_updates(true);
            }
            Err(e) => {
                self.app_update_error = Some(e.clone());
                self.status = format!("Could not save GitHub token: {e}");
            }
        }
    }

    pub fn clear_update_token(&mut self) {
        match crate::updater::clear_github_update_token() {
            Ok(()) => {
                self.update_token_saved = false;
                self.app_update_status = Some(
                    "GitHub token removed. Add one to check private repository releases."
                        .to_string(),
                );
                self.app_update_error = None;
            }
            Err(e) => {
                self.app_update_error = Some(e.clone());
                self.status = format!("Could not remove GitHub token: {e}");
            }
        }
    }

    /// Any Roblox match in progress: the installer waits for the lobby.
    ///
    /// The place id is the cheap signal; `session_banner_active` covers logs the parser could
    /// not classify into a place id. It reads processes and logs, so it is only consulted at
    /// the decision points (release found, download finished), never on every frame.
    pub fn in_active_game(&self) -> bool {
        self.active_roblox_place_id.is_some()
            || (self.roblox_running && crate::roblox_process::session_banner_active())
    }

    /// Puts the update card into the prebuilt-wait state and schedules a re-check. Called from
    /// both the automatic check and a manual download press.
    fn begin_prebuilt_wait(&mut self) {
        self.app_update_waiting_prebuilt = true;
        self.app_update_wait_next = Some(Instant::now() + Duration::from_secs(30));
        self.app_update_status = Some(crate::updater::PREBUILT_WAIT_STATUS.to_string());
    }

    fn clear_prebuilt_wait(&mut self) {
        self.app_update_waiting_prebuilt = false;
        self.app_update_wait_next = None;
    }

    /// The automatic-update loop, called once per frame.
    ///
    /// It starts a check when 30 seconds have passed, resumes a release that was deferred
    /// during a match, and otherwise arms one repaint for the moment the next check is due.
    /// Nothing here runs continuous work while the launcher is idle.
    pub fn maybe_auto_update(&mut self, ctx: &egui::Context) {
        // A tucked launcher has no window to draw. Its background workers already request a
        // repaint when they have something the user must see; scheduling one here kept a
        // full invisible egui frame running every few seconds for the whole game session.
        let tucked = crate::window_lifecycle::hidden_to_tray();
        // A release seen before its prebuilt app was attached must be polled even when the
        // automatic-update setting is off: this is a manual update the user is waiting on.
        if self.app_update_waiting_prebuilt {
            let now = Instant::now();
            if self.app_update_wait_next.map_or(true, |next| now >= next) {
                self.app_update_wait_next = Some(now + Duration::from_secs(30));
                if !self.app_update_checking
                    && !self.app_update_downloading
                    && !self.app_update_installing
                {
                    self.check_app_updates(false);
                }
            }
            if !tucked {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        if !self.settings.auto_update {
            self.auto_updater.set_enabled(false);
            return;
        }
        self.auto_updater.set_enabled(true);
        let now = Instant::now();
        // The cheap place-id check is what runs every frame; the log scan inside
        // `in_active_game` is reserved for the release/download decision points.
        if self.active_roblox_place_id.is_none() {
            if let Some(tag) = self.auto_updater.take_deferred() {
                // Reuse the release that was seen during the match. Asking GitHub again would
                // answer 304 with no payload, and the deferred install would be forgotten.
                let release = self
                    .app_update_available
                    .clone()
                    .filter(|r| r.tag_name == tag);
                match release {
                    Some(_) if self.app_update_zip.is_some() => {
                        if !self.app_update_installing {
                            self.install_app_update();
                        }
                    }
                    Some(rel)
                        if crate::updater::has_update_zip(&rel)
                            && !self.app_update_downloading =>
                    {
                        self.start_auto_update_download();
                    }
                    Some(_) => {}
                    None if !self.app_update_checking && !self.app_update_downloading => {
                        self.check_app_updates(false);
                    }
                    None => {}
                }
            }
        }
        if self.auto_updater.due(now)
            && !self.app_update_checking
            && !self.app_update_downloading
            && !self.app_update_installing
        {
            self.check_app_updates(false);
        }
        if let Some(wait) = self.auto_updater.time_until_due(now) {
            // One wake-up per check: an idle launcher still draws no settled frames. While
            // tucked there is nothing to draw at all, so the check waits for the next open.
            if !tucked {
                ctx.request_repaint_after(wait.max(Duration::from_millis(250)));
            }
        }
    }

    pub fn check_app_updates(&mut self, manual: bool) {
        if self.app_update_checking || self.app_update_downloading || self.app_update_installing {
            return;
        }
        self.app_update_checking = true;
        self.auto_updater.begin_check(Instant::now());
        self.app_update_error = None;
        self.app_update_error_log.clear();
        self.app_update_error_open = false;
        if manual {
            self.app_update_status = Some("Checking GitHub releases...".to_string());
        }
        // An automatic check sends the last ETag: an unchanged latest release answers 304,
        // which costs no download and does not count against GitHub's rate limit.
        let etag = if manual || self.app_update_waiting_prebuilt {
            None
        } else {
            self.auto_update_etag
                .lock()
                .ok()
                .and_then(|slot| slot.clone())
        };
        let etag_slot = Arc::clone(&self.auto_update_etag);
        self.spawn(move || {
            let token = crate::updater::github_update_token();
            match check_creblox_update(token.as_deref(), etag.as_deref()) {
                Ok(check) => {
                    if let Some(etag) = check.etag {
                        if let Ok(mut slot) = etag_slot.lock() {
                            *slot = Some(etag);
                        }
                    }
                    Msg::AppUpdateCheckResult(manual, check.not_modified, Ok(check.release))
                }
                Err(e) => Msg::AppUpdateCheckResult(manual, false, Err(e)),
            }
        });
    }

    /// Starts a download on behalf of the automatic loop, so its completion installs itself.
    fn start_auto_update_download(&mut self) {
        if self.app_update_downloading {
            return;
        }
        self.auto_update_download = true;
        self.auto_updater.begin_download();
        self.start_app_update_download(false);
    }

    pub fn start_app_update_download(&mut self, force_restart: bool) {
        if self.app_update_downloading {
            return;
        }
        let Some(release) = self.app_update_available.clone() else {
            return;
        };
        if crate::updater::waits_for_prebuilt(&release) {
            self.begin_prebuilt_wait();
            return;
        }
        // Both platforms update from the release zip: macOS rebuilds from the source overlay,
        // Windows swaps its single exe out of `CREBLOX-<ver>-windows-x64.zip`. It is downloaded
        // inside the app, verified, then installed when the user presses Install & Restart.
        // The .exe asset path below stays as the fallback for a release that ships no zip.
        if crate::updater::has_update_zip(&release) {
            let ver = release.version.clone();
            let downloaded = Arc::new(AtomicU64::new(0));
            let total = Arc::new(AtomicU64::new(crate::updater::update_download_size(
                &release,
            )));
            self.app_update_progress = Some((Arc::clone(&downloaded), Arc::clone(&total)));
            self.app_update_downloading = true;
            self.app_update_error = None;
            self.app_update_error_log.clear();
            self.app_update_error_open = false;
            self.app_update_zip = None;
            self.app_update_status = Some(format!("Downloading v{ver}..."));
            let ctx = self.ctx.clone();
            self.spawn(move || {
                Msg::AppUpdateDownloaded(
                    ver,
                    crate::updater::download_update_zip(&release, &downloaded, &total, &ctx),
                )
            });
            return;
        }
        if force_restart || release.kind == UpdateKind::Full {
            if release.exe_url.is_none() {
                let _ = open::that(&release.html_url);
                return;
            }
            self.app_update_error = None;
            match launch_updater_process(&release) {
                Ok(()) => {
                    self.app_staged_patch = None;
                    self.allow_close_exit = true;
                    self.tray.shutdown();
                    crate::startup_log::close_with_reason(
                        &self.ctx,
                        "app_update_full_install",
                    );
                }
                Err(e) => {
                    self.app_update_error = Some(e.clone());
                    self.status = format!("Updater launch failed: {e}");
                }
            }
            return;
        }

        let ver = release.version.clone();
        let downloaded = Arc::new(AtomicU64::new(0));
        let total = Arc::new(AtomicU64::new(release.exe_size));
        self.app_update_progress = Some((Arc::clone(&downloaded), Arc::clone(&total)));
        self.app_update_downloading = true;
        self.app_update_error = None;
        self.app_update_status = Some(format!("Applying patch v{ver} in background..."));
        let ctx = self.ctx.clone();
        self.spawn(move || {
            Msg::AppPatchDone(
                ver,
                apply_small_patch_without_restart(&release, &downloaded, &total, &ctx),
            )
        });
    }

    /// Acts on the level macOS last reported, through the same flush a tray tuck uses.
    ///
    /// The dispatch source only records the level: textures may not change inside that
    /// callback, so the work happens here, on a frame, and at most once per level per debounce
    /// window (`memory_pressure::action`). A hidden launcher asks for nothing - the tray tuck
    /// already dropped everything it could.
    pub fn react_to_memory_pressure(&mut self) {
        #[cfg(target_os = "macos")]
        let level = crate::memory_pressure_macos::take_level();
        #[cfg(not(target_os = "macos"))]
        let level = crate::memory_pressure::Level::None;
        if level == crate::memory_pressure::Level::None {
            return;
        }
        let now = Instant::now();
        let action = crate::memory_pressure::action(
            level,
            self.last_pressure_action,
            crate::window_lifecycle::hidden_to_tray(),
            now,
        );
        if action == crate::memory_pressure::Action::None {
            return;
        }
        self.last_pressure_action = Some((now, level));
        self.flush_image_caches();
        if action == crate::memory_pressure::Action::DeepFlush {
            // Hand the freed pages back and re-check the budget on the spot.
            let _ = crate::telemetry::trim_process_memory();
            self.enforce_image_ram_budget();
            self.status = "Freed memory after macOS reported pressure.".to_string();
        }
    }

    pub fn sync_auth_session(&mut self, force: bool) {
        let Some(cookie) = self.cookie.clone() else {
            return;
        };
        if !force && Self::is_sync_active(&self.auth_sync_started) {
            return;
        }
        self.auth_sync_started = Some(Instant::now());
        self.spawn(move || Msg::AuthSession(fetch_authenticated_session(&cookie)));
    }

    pub fn force_refresh_games(&mut self) {
        if self.cookie.is_none() {
            return;
        }
        self.requested.clear();
        let thumb_ids: Vec<u64> = self
            .recent
            .iter()
            .chain(self.favs.iter())
            .map(|g| g.universe_id)
            .collect();
        self.request_thumbs(thumb_ids);
        self.sync_sorts(true);
        self.sync_saved(true);
        self.sync_auth_session(true);
    }

    pub fn maybe_auto_sync(&mut self, ctx: &egui::Context) {
        if self.cookie.is_none() {
            return;
        }
        // A menu-bar tuck runs no UI frames at all. The watcher, tray and background fetch
        // threads wake the loop when they have a message; the only reason this used to arm a
        // 2 s timer was the in-frame Dock watchdogs, which this state never needs.
        if crate::window_lifecycle::hidden_to_tray() {
            return;
        }
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
        let gained_focus = focused && !self.was_focused;
        self.was_focused = focused;

        // Wake often while the window is in use; rarely while it is hidden / in the background.
        // A manually hidden window (not a game tuck) still ticks twice a second so its Dock
        // activation watchdog can reopen it.
        ctx.request_repaint_after(if !self.window_visible {
            Duration::from_secs(2)
        } else if focused {
            Duration::from_secs(5)
        } else {
            Duration::from_secs(20)
        });

        let on_discovery = matches!(self.page, Page::Home | Page::Charts);
        let saved_interval = if gained_focus {
            Duration::from_secs(3)
        } else if on_discovery {
            Duration::from_secs(20)
        } else {
            Duration::from_secs(60)
        };
        let sorts_interval = if gained_focus {
            Duration::from_secs(6)
        } else if on_discovery {
            Duration::from_secs(25)
        } else {
            Duration::from_secs(90)
        };
        let auth_interval = if gained_focus {
            Duration::from_secs(5)
        } else {
            Duration::from_secs(30)
        };

        // The one switch that stops every periodic list/statistics fetch. Timers stay armed -
        // the clocks are what a page change or an explicit refresh reads - but nothing is
        // fetched while this is off, so the only requests are the user's own.
        if !self.settings.auto_refresh {
            return;
        }
        let now = Instant::now();
        if crate::refresh_policy::should_refresh(
            true,
            self.last_saved_sync,
            self.saved_sync_started,
            saved_interval,
            now,
        ) {
            self.sync_saved(false);
        }
        if crate::refresh_policy::should_refresh(
            true,
            self.last_sorts_sync,
            self.sorts_sync_started,
            sorts_interval,
            now,
        ) {
            self.sync_sorts(false);
        }
        if crate::refresh_policy::should_refresh(
            true,
            self.last_auth_sync,
            self.auth_sync_started,
            auth_interval,
            now,
        ) {
            self.sync_auth_session(false);
        }
        let req_interval = if gained_focus {
            Duration::from_secs(8)
        } else {
            Duration::from_secs(30)
        };
        let req_stale = crate::refresh_policy::should_refresh(
            true,
            self.last_requests_poll,
            None,
            req_interval,
            now,
        );
        if req_stale && !self.social_loading.contains(&SocialTab::Requests) {
            self.last_requests_poll = Some(Instant::now());
            self.load_social_tab(SocialTab::Requests, false);
        }
    }

    pub fn find_known_game_by_place(&self, pid: u64) -> Option<Game> {
        if let Page::Game(g) = &self.page {
            if g.place_id == pid {
                return Some(g.clone());
            }
        }
        for g in self.recent.iter().chain(self.favs.iter()) {
            if g.place_id == pid {
                return Some(g.clone());
            }
        }
        if let Some(Ok(sorts)) = &self.sorts {
            for s in sorts {
                if let Some(g) = s.games.iter().find(|g| g.place_id == pid) {
                    return Some(g.clone());
                }
            }
        }
        if let Some(Ok(res)) = &self.results {
            if let Some(g) = res.iter().find(|g| g.place_id == pid) {
                return Some(g.clone());
            }
        }
        if let Some(g) = self
            .friend_profile
            .as_ref()
            .and_then(|fp| fp.playing_game.as_ref())
            .filter(|g| g.place_id == pid)
        {
            return Some(g.clone());
        }
        if let Some(g) = self
            .my_profile
            .as_ref()
            .and_then(|fp| fp.playing_game.as_ref())
            .filter(|g| g.place_id == pid)
        {
            return Some(g.clone());
        }
        None
    }

    pub fn record_recent_game(&mut self, g: Game) {
        let now = Instant::now();
        self.just_launched
            .retain(|(p, t)| *p != g.place_id && t.elapsed() < Duration::from_secs(600));
        self.just_launched.insert(0, (g.place_id, now));
        self.just_launched.truncate(8);

        self.recent_ids.retain(|p| *p != g.place_id);
        self.recent_ids.insert(0, g.place_id);
        self.recent_ids.truncate(24);
        write_ids("recent.txt", &self.recent_ids);

        self.recent
            .retain(|x| x.universe_id != g.universe_id && x.place_id != g.place_id);
        self.recent.insert(0, g.clone());
        self.recent.truncate(24);
        self.request_thumbs(vec![g.universe_id]);
    }

    pub fn record_recent_place_id(&mut self, pid: u64) {
        if pid == 0 {
            return;
        }
        if let Some(g) = self.find_known_game_by_place(pid) {
            self.record_recent_game(g);
            return;
        }
        let now = Instant::now();
        self.just_launched
            .retain(|(p, t)| *p != pid && t.elapsed() < Duration::from_secs(600));
        self.just_launched.insert(0, (pid, now));
        self.just_launched.truncate(8);

        self.recent_ids.retain(|p| *p != pid);
        self.recent_ids.insert(0, pid);
        self.recent_ids.truncate(24);
        write_ids("recent.txt", &self.recent_ids);

        self.spawn(move || {
            if let Some(g) = games_by_places(&[pid]).into_iter().next() {
                Msg::RecentPlaceResolved(g)
            } else {
                Msg::Details(None)
            }
        });
    }

    pub fn load_avatar(&mut self) {
        if self.avatar_loading {
            return;
        }
        if let Some(cookie) = self.cookie.clone() {
            if let Some(p) = &self.me {
                crate::api::remember_render_urls(&p.avatar, &p.user.headshot);
            }
            self.avatar_loading = true;
            self.avatar_err = None;
            self.spawn(move || Msg::AvatarLoaded(fetch_avatar_session(&cookie)));
        }
    }

    /// Sends the single debounced `set-wearing-assets` request for the latest equip set.
    ///
    /// Called every frame from `poll`; it is a no-op until the 350 ms debounce has elapsed,
    /// and it never runs while a request is on the wire, so a burst of clicks is one POST.
    pub fn flush_avatar_equip(&mut self) {
        let Some((revision, assets)) = self.avatar_sync.take_request(Instant::now()) else {
            return;
        };
        let (Some(uid), Some(cookie)) = (
            self.me.as_ref().map(|p| p.user.id),
            self.cookie.clone(),
        ) else {
            return;
        };
        self.spawn(move || {
            Msg::AvatarEquipped(
                revision,
                apply_avatar_assets(uid, &cookie, &assets, "Avatar updated.".to_string()),
            )
        });
    }

    /// Makes the 3D viewport match the worn set on this frame.
    ///
    /// The composite and its per-asset groups are already in memory, so hiding an item is a
    /// visibility flip, and so is showing one that the composite already contains. Items the
    /// composite has never had are fetched one at a time - the texture list that splits the
    /// composite by asset, and the item's own mesh - and appear the moment they arrive.
    /// Nothing here waits for `set-wearing-assets` and nothing here reloads the composite.
    pub fn refresh_avatar_scene(&mut self) {
        let worn: Vec<u64> = self
            .avatar_sync
            .desired
            .iter()
            .filter(|a| {
                let kind = if a.asset_type_id != 0 {
                    a.asset_type_id
                } else {
                    crate::avatar_sync::asset_type_id_from_name(&a.asset_type_name)
                };
                // Animations, emotes and body-scale entries are not geometry; an item whose
                // type could not be named is still worth a look, so it is included.
                kind == 0 || crate::avatar_scene::is_worn_geometry(kind)
            })
            .map(|a| a.id)
            .filter(|id| *id != 0)
            .collect();
        let changed = self.avatar_3d.scene.apply_worn(&worn);

        // One mesh request per item the viewport has not decoded yet, started on the click
        // that wore it (or earlier, when the pointer rested on its card).
        let decoded: std::collections::HashSet<u64> =
            self.avatar_3d.overlays.keys().copied().collect();
        for id in self.avatar_3d.scene.queue(|id| decoded.contains(&id)) {
            self.spawn(move || Msg::AvatarAssetMesh(id, fetch_asset_overlay(id)));
        }

        // Which materials of the composite belong to which item. One small manifest per worn
        // item, once per session; without it the composite stays whole under `BASE`.
        for id in worn {
            if self.avatar_3d.asset_textures.contains_key(&id) {
                continue;
            }
            self.avatar_3d.asset_textures.insert(id, Vec::new());
            self.spawn(move || Msg::AvatarAssetTextures(id, fetch_asset_texture_hashes(id)));
        }

        debug_assert_eq!(
            self.avatar_3d.scene.base_reloads, 0,
            "the local scene must never ask for a composite re-render"
        );
        if changed {
            self.ctx.request_repaint();
        }
    }

    /// Waits for Roblox to finish baking the edited avatar and swaps it in when it does.
    ///
    /// Nothing the user sees waits on it: the local scene already drew the click, the viewport
    /// keeps showing that model, and the baked mesh replaces it the moment the service reports
    /// a new render. The loader polls at 150/300/500 ms instead of the old 1.5 s steps.
    pub fn poll_avatar_bake(&mut self) {
        if self.avatar_3d.loading {
            self.avatar_3d.reload_queued = true;
            return;
        }
        // Require a mesh different from the one on screen: the old render is still served for
        // a moment after the edit, and adopting it would silently undo the click.
        self.avatar_3d.expect_change = true;
        self.load_avatar_3d();
    }

    /// Splits the composite by asset: a material whose texture belongs to a worn item is that
    /// item's group. Re-run whenever a texture set arrives or a new model is adopted.
    fn refresh_material_owners(&mut self) {
        let Some(model) = self.avatar_3d.model.as_ref() else {
            return;
        };
        let owners = crate::avatar_scene::owners_from_textures(
            &model.texture_hashes,
            &self.avatar_3d.asset_textures,
        );
        if owners != self.avatar_3d.material_owners {
            self.avatar_3d.material_owners = owners;
            self.ctx.request_repaint();
        }
    }

    pub fn load_avatar_3d(&mut self) {
        if self.avatar_3d.loading {
            // An edit landed while a load was running: that load may show the old avatar,
            // so run another one as soon as it finishes instead of dropping the request.
            self.avatar_3d.reload_queued = true;
            return;
        }
        let Some(uid) = self.me.as_ref().map(|p| p.user.id) else {
            return;
        };
        let cookie = self.cookie.clone();
        // After an avatar edit, wait for Roblox to serve a model different from the old one.
        let stale_hash = if std::mem::take(&mut self.avatar_3d.expect_change) {
            self.avatar_3d
                .model
                .as_ref()
                .map(|m| m.obj_hash.clone())
                .filter(|h| !h.is_empty())
        } else {
            None
        };
        self.avatar_3d.loading = true;
        self.avatar_3d.err = None;
        // Tag the fetch with the avatar revision it was started for. If the user equips
        // something else before it lands, the result is discarded rather than painted.
        let revision = self.avatar_sync.revision;
        self.spawn(move || {
            let res = load_avatar_3d_data_ex(uid, cookie.as_deref(), stale_hash.as_deref());
            Msg::Avatar3DLoaded(uid, revision, res)
        });
    }

    pub fn ensure_avatar_loaded(&mut self) {
        if self.avatar_state.is_none() && !self.avatar_loading {
            self.load_avatar();
        }
        if self.avatar_3d.model.is_none() && !self.avatar_3d.loading {
            self.load_avatar_3d();
        }
        self.ensure_avatar_tab_loaded(self.avatar_tab);
    }

    pub fn ensure_my_profile_loaded(&mut self) {
        if self.my_profile_loading {
            return;
        }
        let Some(me) = self.me.as_ref() else {
            return;
        };
        let uid = me.user.id;
        let user = me.user.clone();
        let cookie = self.cookie.clone();
        // A profile inside the cache TTL is painted without any network work.
        if self.profile_cache.get(uid).is_some() && !self.profile_cache.needs_refresh(uid) {
            self.my_profile = self.profile_cache.get(uid);
            self.my_profile_err = None;
            return;
        }
        self.my_profile_loading = true;
        self.my_profile_err = None;
        let uid = user.id;
        self.spawn(move || Msg::MyProfile(uid, fetch_friend_profile(user, cookie)));
    }

    /// Opens a profile with a header that is already complete. The seed is the cached
    /// profile when there is one, otherwise the user record the click carried (id, names,
    /// headshot, presence and the place they are in), so the avatar, the name and the
    /// buttons are there on frame 1 - no blank page, no spinner.
    pub fn open_friend_profile(&mut self, user: User) {
        let uid = user.id;
        // The LRU hands out a copy and marks the entry used, so a reopen is instant.
        self.friend_profile = match self.profile_cache.get(uid) {
            Some(cached) => Some(cached),
            None => Some(crate::profile_cache::seed(&user)),
        };
        self.friend_loading = false;
        self.friend_err = None;
        self.page = Page::Friend(user.clone());
        // A stream for the profile we just left is dropped with its receiver; clear its
        // prefetch mark too, or that friend could never be hovered again this session.
        if let Some(previous) = self.friend_stream.take() {
            self.friend_prefetching.remove(&previous.uid);
        }
        // A complete copy inside the TTL is served as-is; everything else streams, so a
        // stale profile paints immediately and refreshes underneath.
        if self.profile_cache.needs_refresh(uid) {
            self.start_friend_stream(user);
        }
    }

    /// Starts the parallel fetch. Each section is applied on the frame it lands, so the
    /// page fills in while the slowest endpoint is still running.
    fn start_friend_stream(&mut self, user: User) {
        let uid = user.id;
        let seed = self
            .friend_profile
            .as_ref()
            .filter(|p| p.user.id == uid)
            .cloned()
            .unwrap_or_else(|| crate::profile_cache::seed(&user));
        let (tx, rx) = std::sync::mpsc::channel();
        self.friend_stream = Some(crate::profile_cache::FriendStream::new(uid, seed, rx));
        self.friend_prefetching.insert(uid);
        let cookie = self.cookie.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            stream_friend_profile(user, cookie, |update| {
                let _ = tx.send(update);
                // Wake the UI so the section is painted the frame it arrives.
                ctx.request_repaint();
            });
        });
    }

    /// Applies every section that arrived since the last frame. The receiver stays until
    /// the loader reports `Done`; a finished, complete profile joins the shelf.
    pub fn poll_friend_stream(&mut self) {
        let Some(mut stream) = self.friend_stream.take() else {
            return;
        };
        let (applied, finished) = stream.drain();
        let on_page = matches!(&self.page, Page::Friend(u) if u.id == stream.uid);
        if applied > 0 && on_page {
            let mut ids: Vec<u64> = stream
                .profile
                .experiences
                .iter()
                .map(|g| g.universe_id)
                .collect();
            ids.extend(stream.profile.favorites.iter().map(|g| g.universe_id));
            if let Some(g) = &stream.profile.playing_game {
                ids.push(g.universe_id);
            }
            self.request_thumbs(ids);
            self.request_user_thumbs([stream.profile.user.headshot.clone()]);
            self.friend_profile = Some(stream.profile.clone());
        }
        if on_page && self.friend_err.is_none() {
            self.friend_err = stream.err.clone();
        }
        if finished {
            self.friend_prefetching.remove(&stream.uid);
            // Only a finished profile goes on the shelf: a half-filled one would be served
            // back as if it were the whole thing.
            self.profile_cache.insert(stream.profile);
        } else {
            // Keep draining while the rest of the sections are in flight.
            self.ctx.request_repaint_after(Duration::from_millis(16));
            self.friend_stream = Some(stream);
        }
    }

    /// Resting on a friend's circle warms their profile after a short dwell. A sweep across
    /// the strip never starts a request, and a profile already on the shelf is not asked for
    /// again.
    pub fn handle_friend_hover(&mut self, hovered: Option<u64>, ctx: &egui::Context) {
        let now = Instant::now();
        // While the page is moving, "hovered" means nothing: every bubble is under the
        // pointer for a frame.
        let hovered = if self.fast_scroll { None } else { hovered };
        if hovered != self.hovered_friend {
            self.hovered_friend = hovered;
            self.friend_hover_start = hovered.map(|_| now);
        }
        let Some(uid) = self.hovered_friend else {
            return;
        };
        if !self.profile_cache.needs_refresh(uid) || self.friend_prefetching.contains(&uid) {
            return;
        }
        let dwelled = self
            .friend_hover_start
            .map(|t| now.duration_since(t) >= crate::profile_cache::HOVER_DWELL)
            .unwrap_or(false);
        if !dwelled {
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }
        let Some(user) = self.friends.iter().find(|f| f.id == uid).cloned() else {
            return;
        };
        self.prefetch_friend_profile(user);
    }

    /// Fetches a profile into the shelf without touching the page.
    fn prefetch_friend_profile(&mut self, user: User) {
        let uid = user.id;
        if self.profile_cache.is_fresh(uid) || !self.friend_prefetching.insert(uid) {
            return;
        }
        let cookie = self.cookie.clone();
        self.spawn(move || Msg::FriendProfile(uid, fetch_friend_profile(user, cookie)));
    }

    pub fn load_avatar_tab(&mut self, tab: AvatarTab, append: bool) {
        let Some(cookie) = self.cookie.clone() else {
            return;
        };
        let Some(uid) = self.me.as_ref().map(|p| p.user.id) else {
            return;
        };
        match tab {
            AvatarTab::Outfits => {
                if self.avatar_outfits_loading {
                    return;
                }
                let page = if append {
                    self.avatar_outfits_page + 1
                } else {
                    1
                };
                self.avatar_outfits_loading = true;
                self.avatar_outfits_err = None;
                self.spawn(move || {
                    Msg::AvatarOutfits(page, fetch_avatar_outfits(uid, page, &cookie))
                });
            }
            t if t.inventory_query().is_some() => {
                if self.avatar_items_loading == Some(t) {
                    return;
                }
                let cursor = if append {
                    let Some(c) = self.avatar_cursors.get(&t).and_then(|c| c.clone()) else {
                        return;
                    };
                    Some(c)
                } else {
                    None
                };
                self.avatar_items_loading = Some(t);
                self.avatar_items_err = None;
                self.spawn(move || {
                    Msg::AvatarInventory(
                        t,
                        append,
                        fetch_avatar_inventory(uid, t, &cookie, cursor.as_deref()),
                    )
                });
            }
            _ => {}
        }
    }

    pub fn ensure_avatar_tab_loaded(&mut self, tab: AvatarTab) {
        match tab {
            AvatarTab::Outfits if self.avatar_outfits.is_none() => self.load_avatar_tab(tab, false),
            t if t.inventory_query().is_some() && !self.avatar_items.contains_key(&t) => {
                self.load_avatar_tab(t, false)
            }
            _ => {}
        }
    }

    pub fn cancel_quick_login(&mut self) {
        if let Some(ql) = self.quick_login.take() {
            ql.cancel.store(true, Ordering::Relaxed);
            if !ql.qr_uri.is_empty() {
                self.ctx.forget_image(&ql.qr_uri);
            }
        }
    }

    pub fn begin_quick_login(&mut self) {
        self.cancel_quick_login();
        if !matches!(self.page, Page::Login) {
            self.back = self.page.clone();
        }
        self.page = Page::Login;
        let cancel = start_quick_login(self.tx.clone(), self.ctx.clone());
        self.quick_login = Some(QuickLoginState {
            code: String::new(),
            qr_uri: String::new(),
            qr_bytes: None,
            status_text: "Requesting Quick Login code...".to_string(),
            error: None,
            cancel,
        });
    }

    pub fn reset_session_caches(&mut self) {
        self.username.clear();
        self.me = None;
        self.me_err = None;
        self.friends.clear();
        self.friends_err = None;
        self.friend_names.clear();
        self.adding_friend = false;
        self.new_friend.clear();
        self.friend_searched.clear();
        self.friend_searching = false;
        self.friend_search_loading_more = false;
        self.friend_search_cursor = None;
        self.friend_search_verified.clear();
        self.friend_search_results = None;
        self.friend_sent.clear();
        self.social_tab = SocialTab::Requests;
        self.social_lists.clear();
        self.social_cursors.clear();
        self.social_loading.clear();
        self.social_loading_more.clear();
        self.social_errs.clear();
        self.social_responding.clear();
        self.known_friend_requests = None;
        self.last_requests_poll = None;
        self.notification_history.clear();
        self.search.clear();
        self.searched.clear();
        self.searching = false;
        self.results = None;
        self.manual_game_open = false;
        self.manual_game_input.clear();
        self.manual_game_loading = false;
        self.manual_game_focus_requested = false;
        self.manual_game_err = None;
        self.active_private_server = None;
        self.pending_discord_launch = None;
        self.sorts = None;
        self.chart_feed.reset();
        self.recent.clear();
        self.favs.clear();
        self.wide.clear();
        self.icon.clear();
        self.requested.clear();
        self.game_video_ids.clear();
        self.video_id_requested.clear();
        self.decoded_videos.clear();
        self.video_lru.clear();
        self.video_decode_requested.clear();
        self.hovered_game_id = None;
        self.hover_start = None;
        self.hover_play_start = None;
        self.active_video_texture = None;
        self.sorts_sync_started = None;
        self.saved_sync_started = None;
        self.auth_sync_started = None;
        self.last_sorts_sync = None;
        self.last_saved_sync = None;
        self.last_auth_sync = None;
        self.home_freshness.reset();
        self.charts_freshness.reset();
        self.game_freshness.reset();
        self.just_launched.clear();
        self.pending_favs.clear();
        self.my_profile = None;
        self.my_profile_loading = false;
        self.my_profile_err = None;
        self.profile_bio_expanded = false;
        self.profile_editing = false;
        self.profile_edit_bio.clear();
        self.profile_saving_bio = false;
        self.profile_save_err = None;
        self.friend_profile = None;
        self.friend_loading = false;
        self.friend_err = None;
        self.friend_stream = None;
        self.hovered_friend = None;
        self.friend_hover_start = None;
        self.friend_prefetching.clear();
        self.profile_cache.clear();
        self.reset_thumb_pipeline();
        self.avatar_state = None;
        self.avatar_palette.clear();
        self.avatar_loading = false;
        self.avatar_pending = 0;
        self.avatar_seq = 0;
        self.avatar_sync = crate::avatar_sync::AvatarSync::default();
        self.avatar_err = None;
        self.avatar_tab = AvatarTab::Wearing;
        self.avatar_search.clear();
        self.avatar_color_target = BodyColorTarget::All;
        self.avatar_items.clear();
        self.avatar_cursors.clear();
        self.avatar_items_loading = None;
        self.avatar_items_err = None;
        self.avatar_outfits = None;
        self.avatar_outfits_page = 1;
        self.avatar_outfits_more = false;
        self.avatar_outfits_loading = false;
        self.avatar_outfits_err = None;
        self.avatar_body_part_filter = BodyPartFilter::All;
        self.avatar_outfit_filter = OutfitFilter::All;
        self.avatar_save_outfit_open = false;
        self.avatar_save_outfit_name.clear();
        self.avatar_outfit_saving = false;
        self.avatar_3d = Avatar3DState::default();
        self.game_tab = GameTab::About;
        self.game_extra = None;
        self.game_media_idx = 0;
        self.game_passes_loading = false;
        self.game_passes_err = None;
        self.game_servers_loading = false;
        self.game_servers_err = None;
        self.server_sort = ServerSort::Default;
        self.server_exclude_full = false;
        self.feed_pool.clear();
        self.feed_sig = 0;
        self.ctx.forget_all_images();
    }

    pub fn record_active_account(&mut self, prof: &Profile) {
        let Some(cookie) = self.cookie.as_deref() else {
            return;
        };
        upsert_stored_account(&mut self.saved_accounts, &prof.user, cookie, now_unix_ms());
        let _ = save_accounts(&self.saved_accounts);
    }

    pub fn switch_account(&mut self, user_id: u64) {
        let Some(pos) = self.saved_accounts.iter().position(|a| a.id == user_id) else {
            return;
        };
        let target_cookie = self.saved_accounts[pos].cookie.clone();
        let target_name = self.saved_accounts[pos].name.clone();
        if self.cookie.as_deref() == Some(target_cookie.as_str())
            && self.me.as_ref().is_some_and(|p| p.user.id == user_id)
        {
            return;
        }
        self.cancel_quick_login();
        self.saved_accounts[pos].last_used_ms = now_unix_ms();
        let _ = save_accounts(&self.saved_accounts);
        if let Err(e) = save_cookie(&target_cookie) {
            self.status = format!("Switched account, but could not save session: {e}");
        } else {
            self.status = format!("Switched to @{target_name}");
        }
        self.reset_session_caches();
        self.cookie = Some(target_cookie);
        if matches!(self.page, Page::Login | Page::Friend(_)) {
            self.page = Page::Home;
        }
        self.back = Page::Home;
        self.sync_sorts(true);
        self.sync_saved(true);
        self.sync_auth_session(true);
        self.sync_discord_presence();
    }

    pub fn remove_saved_account(&mut self, user_id: u64) {
        let is_active = self.me.as_ref().is_some_and(|p| p.user.id == user_id)
            || self
                .saved_accounts
                .iter()
                .find(|a| a.id == user_id)
                .is_some_and(|a| self.cookie.as_deref() == Some(a.cookie.as_str()));
        let removed = remove_stored_account(&mut self.saved_accounts, user_id);
        let _ = save_accounts(&self.saved_accounts);
        if is_active {
            if let Some(next_id) = self.saved_accounts.first().map(|a| a.id) {
                self.switch_account(next_id);
                if let Some(acc) = removed {
                    self.status = format!(
                        "Removed @{} — switched to @{}",
                        acc.name,
                        self.saved_accounts
                            .first()
                            .map(|a| a.name.as_str())
                            .unwrap_or("")
                    );
                }
            } else {
                self.cancel_quick_login();
                self.cookie = None;
                clear_cookie();
                let _ = fs::remove_file(data_dir().join("username.txt"));
                self.reset_session_caches();
                self.page = Page::Login;
                self.back = Page::Login;
                self.status = "Account removed — sign in with Quick Login to continue.".to_string();
                self.sync_discord_presence();
            }
        } else if let Some(acc) = removed {
            self.status = format!("Removed saved account @{}", acc.name);
        }
    }

    pub fn sign_out(&mut self) {
        self.cancel_quick_login();
        let active_id = self.me.as_ref().map(|p| p.user.id);
        if let Some(old_cookie) = self.cookie.take() {
            if let Some(uid) = active_id {
                remove_stored_account(&mut self.saved_accounts, uid);
            } else if let Some(pos) = self
                .saved_accounts
                .iter()
                .position(|a| a.cookie == old_cookie)
            {
                self.saved_accounts.remove(pos);
            }
            let _ = save_accounts(&self.saved_accounts);
            self.spawn(move || {
                let res = post_csrf(
                    "https://auth.roblox.com/v2/logout",
                    serde_json::json!({}),
                    Some(&old_cookie),
                    Some("https://www.roblox.com/"),
                )
                .map(|_| ());
                Msg::ServerLogoutDone(res)
            });
        }
        if let Some(next_id) = self.saved_accounts.first().map(|a| a.id) {
            self.switch_account(next_id);
            return;
        }
        clear_cookie();
        let _ = fs::remove_file(data_dir().join("username.txt"));
        self.reset_session_caches();
        self.page = Page::Login;
        self.back = Page::Login;
        self.status = "Signed out — sign in with Quick Login to continue.".to_string();
        self.sync_discord_presence();
    }

    /// Whether either lane for `id` already has an uploaded texture.
    fn thumb_loaded(&self, id: u64) -> bool {
        if id == 0 {
            return false;
        }
        crate::thumb_pipeline::lane_settled(
            [
                self.wide.get(&id).map(String::as_str),
                self.icon.get(&id).map(String::as_str),
            ],
            |url| self.thumb_has_texture(url),
        )
    }

    /// Shared-cache locks. Only the UI thread writes; a poisoned lock still hands back the
    /// cache rather than taking the launcher down.
    fn thumb_cache_read(
        &self,
    ) -> std::sync::RwLockReadGuard<'_, crate::thumbnail_cache::ThumbCache> {
        self.thumb_cache.read().unwrap_or_else(|e| e.into_inner())
    }

    fn thumb_cache_write(
        &self,
    ) -> std::sync::RwLockWriteGuard<'_, crate::thumbnail_cache::ThumbCache> {
        self.thumb_cache.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Direct residency check. A URL whose replacement alias is loaded is still not resident
    /// under its own name, which is what the request and upload gates must keep seeing.
    fn thumb_has_texture(&self, url: &str) -> bool {
        self.thumb_cache_read().textures.contains_key(url)
    }

    /// Whether `url` can paint right now, either from its own texture or an alias.
    fn thumb_resolved(&self, url: &str) -> bool {
        let cache = self.thumb_cache_read();
        cache.textures.contains_key(url)
            || crate::thumb_alias::find(&cache.textures, &cache.aliases, url).is_some()
    }

    fn record_thumb_alias(&self, fresh: &str, old: &str) {
        let mut cache = self.thumb_cache_write();
        crate::thumb_alias::record(&mut cache.aliases, fresh, old);
    }

    fn record_thumb_media(&self, fresh: &[String], old: &[String]) {
        let mut cache = self.thumb_cache_write();
        crate::thumb_alias::record_media(&mut cache.aliases, fresh, old);
    }

    fn record_thumb_keyed(&self, fresh: &[(u64, String)], old: &[(u64, String)]) {
        let mut cache = self.thumb_cache_write();
        crate::thumb_alias::record_keyed(&mut cache.aliases, fresh, old);
    }

    /// Whether a URL is uploaded, waiting for an upload slot, or being downloaded.
    fn thumb_busy(&self, url: &str) -> bool {
        self.thumb_has_texture(url)
            || self.thumb_downloading.contains(url)
            || self.thumb_pixels.iter().any(|(pending, _)| pending == url)
    }

    /// Whether either lane for `id` is resolved (or on its way), so it costs no request.
    ///
    /// Both lanes count: a card can be painted from its square icon while its wide cover is
    /// missing, and a Home icon row must not re-resolve it on every background refresh.
    fn thumb_settled(&self, id: u64) -> bool {
        if id == 0 {
            return false;
        }
        crate::thumb_pipeline::lane_settled(
            [
                self.wide.get(&id).map(String::as_str),
                self.icon.get(&id).map(String::as_str),
            ],
            |url| self.thumb_busy(url),
        )
    }

    pub fn request_thumbs(&mut self, ids: Vec<u64>) {
        use crate::thumb_pipeline::should_request;
        let now = Instant::now();
        // A picture that failed to download is retried once its window has passed; a picture
        // that is already in RAM is never asked for again.
        let retry_missing = Duration::from_secs(10);
        let mut new = Vec::new();
        let mut queued = HashSet::new();
        for id in ids {
            if id == 0 || !queued.insert(id) {
                continue;
            }
            // Strict load-once. A texture already in RAM - however old, and whichever lane
            // it arrived from - is never re-resolved or re-downloaded by a list refresh, a
            // tab change or a scroll back to its row. Only an id with no texture at all
            // costs a request, and only one whose download is not already on its way.
            let loaded = self.thumb_loaded(id);
            let owned = self.thumb_settled(id);
            if should_request(loaded, owned, self.requested.get(&id).copied(), retry_missing, now)
            {
                self.requested.insert(id, now);
                new.push(id);
            }
        }
        if !new.is_empty() {
            self.spawn(move || fetch_thumbs(new));
        }
    }

    /// Records the cards that want a thumbnail this frame.
    ///
    /// `visible` are the cards inside the viewport, `lookahead` the two rows either side.
    /// Everything not in this frame's set is dropped from the queue first, so an id the
    /// user has already scrolled past never becomes a request.
    pub fn queue_thumbs(&mut self, visible: Vec<u64>, lookahead: Vec<u64>) {
        if visible.is_empty() && lookahead.is_empty() {
            // No grid on screen (a modal, the settings page): nothing is alive, so drop the
            // queue rather than serving cards that are gone.
            if !self.thumb_queue.is_empty() && self.thumb_pixels.is_empty() {
                self.thumb_queue.clear();
            }
            self.thumb_visible_ids.clear();
            return;
        }
        // Remember what is actually on screen (or in the lookahead band) before the settled
        // filter below: `Msg::Thumbs` uses this to download only pictures that are wanted.
        let next_visible: HashSet<u64> = visible.iter().chain(lookahead.iter()).copied().collect();
        let visible_changed = next_visible != self.thumb_visible_ids;
        self.thumb_visible_ids = next_visible.clone();
        if visible_changed {
            // The download workers see the same set: a job for a row that is no longer here
            // is dropped before its request or decode instead of finishing invisibly.
            if let Ok(mut alive) = self.thumb_viewport.lock() {
                *alive = next_visible;
            }
            // A URL can have been resolved while its card was off screen (a Home icon row
            // that only appeared after the wide grid). The old `Msg::Thumbs` pass had no
            // permission to download it, so entering the viewport is the moment to hand
            // every resolved URL for these ids to the download pool.
            self.enqueue_thumb_downloads();
        }
        // Every card still on screen counts as a use of its texture, so the byte-capped LRU
        // evicts a row the user scrolled away from - never one they are looking at.
        let mut used: Vec<String> = Vec::new();
        for id in visible.iter().chain(lookahead.iter()) {
            for url in [self.wide.get(id), self.icon.get(id)].into_iter().flatten() {
                if self.thumb_has_texture(url) {
                    used.push(url.clone());
                }
            }
        }
        for url in used {
            self.thumb_budget.touch_card(&url);
        }
        // Cards whose image is already resolved - in either lane - have nothing to ask for.
        let visible: Vec<u64> = visible
            .into_iter()
            .filter(|id| !self.thumb_settled(*id))
            .collect();
        let lookahead: Vec<u64> = lookahead
            .into_iter()
            .filter(|id| !self.thumb_settled(*id))
            .collect();
        let alive: HashSet<u64> = visible.iter().chain(lookahead.iter()).copied().collect();
        self.thumb_queue.prune(&alive);
        // Visible first and last-in-first-served: the row that just scrolled into view is
        // the next one asked for.
        self.thumb_queue.push_visible(visible);
        self.thumb_queue.push_lookahead(lookahead);
    }

    /// Uploads a few ready textures, takes the next batch, and publishes the owned set.
    /// Called once per frame after drawing.
    pub fn pump_thumbs(&mut self) {
        use crate::thumb_pipeline::UPLOADS_PER_FRAME;
        use crate::ui::widgets;

        // 1. A handful of uploads per frame: a whole batch at once is a visible hitch.
        let mut uploaded = 0;
        while uploaded < UPLOADS_PER_FRAME {
            let Some((url, image)) = self.thumb_pixels.pop_front() else {
                break;
            };
            if self.thumb_has_texture(&url) {
                continue;
            }
            let bytes = crate::ram_budget::texture_bytes(image.width(), image.height());
            let tex = self.ctx.load_texture(
                format!("creblox-thumb:{url}"),
                image,
                egui::TextureOptions::LINEAR,
            );
            // Gallery pictures and pass pictures go in their own lanes, so an overflowing
            // page budget can never push a card thumbnail out of the cache.
            if self.thumb_gallery.contains(&url) {
                self.thumb_budget.insert_gallery(&url);
            } else if self.thumb_passes.contains(&url) {
                self.thumb_budget.insert_pass(&url);
            } else if self.thumb_headshots.contains(&url) {
                self.thumb_budget.insert_headshot(&url);
            } else {
                self.thumb_budget.insert_card(&url, bytes);
            }
            self.thumb_cache_write().textures.insert(url.clone(), tex);
            self.thumb_bytes.insert(url.clone(), bytes);
            uploaded += 1;
        }
        // Faces on the Friends strip are not grid rows: they are re-checked and protected
        // every frame, whatever the game grid below them is doing.
        self.pump_friend_thumbs();
        // The cards the grid is drawing this frame keep their textures: over the byte cap,
        // eviction takes a row the user scrolled past, and only falls back to an on-screen
        // one if those alone exceed 64 MB.
        let keep: HashSet<String> = if self.thumb_budget.card_bytes() > self.thumb_budget.card_cap()
        {
            self.thumb_visible_ids
                .iter()
                .flat_map(|id| [self.wide.get(id), self.icon.get(id)])
                .flatten()
                .cloned()
                .collect()
        } else {
            HashSet::new()
        };
        let mut evicted_shown = false;
        let mut evicted_pass = false;
        for old in self
            .thumb_budget
            .evictions_keeping_with(&keep, &self.friend_thumbs_keep)
        {
            if self.thumb_gallery.remove(&old)
                && self.shown_gallery_url().as_deref() == Some(old.as_str())
            {
                // The picture the hero is showing never stays dropped: ask for it again
                // instead of leaving the page on a placeholder.
                evicted_shown = true;
            }
            if self.thumb_passes.remove(&old) {
                evicted_pass = true;
            }
            self.thumb_headshots.remove(&old);
            // The texture is gone, but the URL stays owned: a known image paints our
            // placeholder while the queue fetches it back, never a grey frame from egui's
            // loader. The fetch gate below only looks at what is actually in RAM or in
            // flight, so the eviction does not block the re-request.
            self.thumb_cache_write().textures.remove(&old);
            self.thumb_bytes.remove(&old);
        }
        debug_assert!(
            self.thumb_budget.card_bytes() <= self.thumb_budget.card_cap(),
            "the card texture lane stayed above its byte cap"
        );
        if evicted_shown {
            self.request_shown_gallery_thumb();
        }
        if evicted_pass {
            // The store may be open on those tiles, so fetch them back rather than leave grey
            // boxes where pass art was.
            let urls: Vec<String> = self
                .game_extra
                .as_ref()
                .map(|ex| ex.passes.iter().map(|p| p.thumb.clone()).collect())
                .unwrap_or_default();
            self.request_pass_thumbs(urls);
        }
        if !self.thumb_pixels.is_empty() {
            // Keep uploading while there is work: the grid fills in over the next frames
            // instead of waiting for the next input event.
            self.ctx.request_repaint();
        }
        // A screen can resolve more URLs than one download batch may take. When that batch
        // finishes, hand the rest of the visible set over instead of waiting for the user to
        // scroll; the check is for an empty pool, not a spare slot, so this is one extra pass
        // per batch rather than one per frame.
        if self.thumb_downloading.is_empty()
            && self.thumb_pixels.len() < crate::thumb_pipeline::MAX_PENDING_IMAGES
            && self.pending_image_bytes() < crate::thumb_pipeline::MAX_PENDING_BYTES
        {
            self.enqueue_thumb_downloads();
        }

        // 2. One batch at a time, pruned to what is still on screen. Ids already resolved
        // (or asked for a moment ago) are dropped rather than re-requested: the queue is
        // refilled every frame by cards that are simply still on screen.
        if !self.thumb_in_flight {
            let now = Instant::now();
            let mut batch: Vec<u64> = Vec::new();
            while batch.len() < crate::thumb_pipeline::MAX_BATCH {
                let take = crate::thumb_pipeline::MAX_BATCH - batch.len();
                let popped = self.thumb_queue.pop_batch(take);
                if popped.is_empty() {
                    break;
                }
                for id in popped {
                    let settled = self.thumb_settled(id);
                    let recent = self
                        .requested
                        .get(&id)
                        .is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_secs(5));
                    if settled || recent {
                        continue;
                    }
                    self.requested.insert(id, now);
                    batch.push(id);
                }
            }
            if !batch.is_empty() {
                self.thumb_in_flight = true;
                self.spawn(move || fetch_thumbs(batch));
            }
        }

        // 3. Publish the URLs the cards must not hand back to egui's loader (which would
        // download the same image again). Textures are already live in the shared cache.
        if std::mem::take(&mut self.thumb_owned_dirty) {
            widgets::publish_thumb_owned(&self.ctx, std::sync::Arc::new(self.thumb_owned.clone()));
        }
        // After the uploads, so a frame that decoded a burst can never end above the cap.
        self.enforce_image_ram_budget();
        // A failed URL is retried after its window. This is also what ends the permanent
        // `Pending` state that a dropped batch used to leave on a card.
        if !self.thumb_failed_at.is_empty() {
            self.enqueue_thumb_downloads();
        }
        // A slow tick while a batch is on the wire: the worker wakes the UI when it finishes,
        // but this keeps a missed wake-up from freezing the pending placeholders.
        if self.thumb_in_flight {
            self.ctx
                .request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Hands every resolved thumbnail URL that we do not already have to the download pool.
    fn enqueue_thumb_downloads(&mut self) {
        use crate::thumb_pipeline::{ICON_TARGET, WIDE_TARGET};
        let mut jobs: Vec<(u64, String, [u32; 2])> = Vec::new();
        // A texture that is already uploaded is never downloaded again, even if its "owned"
        // bookkeeping was dropped somewhere: the picture on screen is what matters. A URL
        // already being fetched is not started twice either.
        let now = Instant::now();
        let wanted = |url: &String, app: &Self| {
            !url.trim().is_empty()
                && !app.thumb_busy(url)
                && crate::thumb_pipeline::failed_retry_ready(
                    app.thumb_failed_at.get(url).copied(),
                    now,
                    crate::thumb_pipeline::FAILED_RETRY,
                )
        };
        // Walk the visible ids, not every resolved URL ever seen: this runs whenever a
        // download slot frees up, so a 20 000-game map must not be scanned per frame.
        for uid in &self.thumb_visible_ids {
            for (url, target) in [
                (self.wide.get(uid), WIDE_TARGET),
                (self.icon.get(uid), ICON_TARGET),
            ]
            .into_iter()
            .filter_map(|(url, target)| url.map(|url| (url, target)))
            {
                if wanted(url, self) {
                    // Ownership survives an eviction so the widget keeps our placeholder
                    // while this URL is fetched again; it must not gate the fetch itself.
                    self.thumb_failed_at.remove(url);
                    self.thumb_owned.insert(url.clone());
                    jobs.push((*uid, url.clone(), target));
                }
            }
        }
        self.spawn_thumb_downloads(jobs);
    }

    /// Sends a download batch, capped at [`crate::thumb_pipeline::MAX_DOWNLOADS_PER_BATCH`].
    ///
    /// The cap is what keeps a 100-id scroll from decoding 200 pictures into one message.
    /// Anything past it is dropped from the "owned" set, so a later frame asks for it again
    /// instead of the batch - and the decoded pixels it would bring - growing without bound.
    fn spawn_thumb_downloads(&mut self, mut jobs: Vec<(u64, String, [u32; 2])>) {
        const CAP: usize = crate::thumb_pipeline::MAX_DOWNLOADS_PER_BATCH;
        if jobs.len() > CAP {
            // Kept owned (so the card stays on our placeholder) but not in flight, so a
            // later frame can ask for it again.
            for (_, url, _) in jobs.split_off(CAP) {
                self.thumb_downloading.remove(&url);
            }
        }
        if jobs.is_empty() {
            return;
        }
        for (_, url, _) in &jobs {
            self.thumb_downloading.insert(url.clone());
        }
        self.thumb_owned_dirty = true;
        // Published now, not at the end of the frame: the card drawing this URL must not
        // hand it back to egui's loader in the meantime.
        crate::ui::widgets::publish_thumb_owned(
            &self.ctx,
            std::sync::Arc::new(self.thumb_owned.clone()),
        );
        let viewport = self.thumb_viewport.clone();
        self.spawn(move || {
            Msg::ThumbPixels(crate::api::download_thumbnails(jobs, viewport))
        });
    }

    /// Decoded pixels waiting for an upload slot, in bytes.
    fn pending_image_bytes(&self) -> usize {
        self.thumb_pixels
            .iter()
            .map(|(_, image)| image.width() * image.height() * 4)
            .sum()
    }

    /// Every rebuildable image cache, in bytes.
    pub fn ram_usage(&self) -> crate::ram_budget::Usage {
        let thumbnail_textures = self
            .thumb_bytes
            .values()
            .copied()
            .sum::<usize>()
            .saturating_add(self.inventory.as_ref().map_or(0, |inv| inv.texture_bytes()));
        let pending_images = self.pending_image_bytes();
        let video_frames = self
            .decoded_videos
            .values()
            .map(|video| {
                crate::ram_budget::texture_bytes(video.width, video.height)
                    .saturating_mul(video.frames.len())
            })
            .sum();
        // The 3D avatar's meshes are a native-side structure; a live scene is budgeted as one
        // fixed block, which is what it costs to keep it around at all.
        let avatar_scene = if self.avatar_3d.model.is_some() {
            32 * 1024 * 1024
        } else {
            0
        };
        crate::ram_budget::Usage {
            thumbnail_textures,
            pending_images,
            video_frames,
            avatar_scene,
            profile: self.profile_cache.bytes(),
        }
    }

    /// Drops rebuildable caches until the tracked total is back under the hard cap.
    ///
    /// This runs from the frame that just decoded something - not only from an idle path -
    /// because a burst of thumbnail batches is exactly when the total crosses the cap. Every
    /// cache dropped here is fetched or decoded again on demand.
    pub fn enforce_image_ram_budget(&mut self) {
        let Some(plan) =
            crate::ram_budget::plan(self.ram_usage(), crate::ram_budget::total_cap_bytes())
        else {
            return;
        };
        if plan.clear_videos {
            self.decoded_videos.clear();
            self.video_lru.clear();
            self.active_video_texture = None;
        }
        if plan.clear_avatar {
            self.avatar_3d = crate::avatar_3d::Avatar3DState::default();
        }
        if plan.clear_profile {
            self.profile_cache.clear();
        }
        if plan.clear_thumbnails {
            self.reset_thumb_pipeline();
            self.thumb_pixels.clear();
            // The Player Inventory has its own texture map; it is part of the same budget.
            if let Some(inv) = self.inventory.as_mut() {
                inv.reset_thumbs();
            }
            self.ctx.forget_all_images();
        }
        crate::auth::log("ram: enforced the image cache budget");
    }

    /// Drops every decoded image and uploaded texture the app can fetch again.
    ///
    /// Called the moment the window is tucked into the menu bar: while it is hidden eframe
    /// may not tick, so nothing would evict these afterwards.
    pub fn flush_image_caches(&mut self) {
        self.reset_thumb_pipeline();
        self.thumb_pixels.clear();
        if let Some(inv) = self.inventory.as_mut() {
            inv.reset_thumbs();
        }
        self.decoded_videos.clear();
        self.video_lru.clear();
        self.video_id_requested.clear();
        self.video_decode_requested.clear();
        self.active_video_texture = None;
        self.avatar_3d = crate::avatar_3d::Avatar3DState::default();
        self.profile_cache.clear();
        self.ctx.forget_all_images();
        debug_assert!(
            self.ram_usage().total() <= crate::ram_budget::TRAY_CAP_BYTES,
            "a tucked-away launcher still holds image caches"
        );
        crate::auth::log("ram: dropped image caches for the menu bar");
    }

    /// Hands the open game's gallery pictures to the same texture pool the cards use.
    ///
    /// Without this the hero would be loaded by egui's own image loader, which has no idea
    /// what the previous image was - so a revalidation that swapped a URL would paint a
    /// placeholder. Owning the textures is what lets [`crate::thumb_alias`] keep the old
    /// handle on screen until the replacement has been decoded and uploaded.
    fn request_gallery_thumbs(&mut self, media: &[String]) {
        let mut urls: Vec<String> = Vec::new();
        for url in media {
            if url.trim().is_empty() {
                continue;
            }
            // Remembered before the texture exists: the upload pump needs to know which lane
            // a picture belongs to.
            self.thumb_gallery.insert(url.clone());
            if !self.thumb_busy(url) {
                self.thumb_owned.insert(url.clone());
                urls.push(url.clone());
            }
        }
        if urls.is_empty() {
            return;
        }
        for url in &urls {
            self.thumb_downloading.insert(url.clone());
        }
        self.thumb_owned_dirty = true;
        // Published before the frame draws: the hero must not fall back to egui's loader,
        // which would download the same picture a second time.
        crate::ui::widgets::publish_thumb_owned(
            &self.ctx,
            std::sync::Arc::new(self.thumb_owned.clone()),
        );
        self.spawn(move || Msg::ThumbPixels(crate::api::download_gallery_images(urls)));
    }

    /// The gallery picture the hero is showing, if any.
    fn shown_gallery_url(&self) -> Option<String> {
        let media = self.game_extra.as_ref()?.media.as_slice();
        crate::thumb_pipeline::shown_media(media, self.game_media_idx).cloned()
    }

    /// Asks for the one gallery picture the hero is showing and nothing else.
    ///
    /// The rest of the gallery is fetched as the user steps to it (`GameMediaStep`/
    /// `GameMediaSelect`), so opening a game costs one picture, not the whole gallery.
    fn request_shown_gallery_thumb(&mut self) {
        if let Some(url) = self.shown_gallery_url() {
            self.request_gallery_thumbs(std::slice::from_ref(&url));
        }
    }

    /// Hands the Game Store's pass pictures to the texture pool the cards use.
    ///
    /// A pass tile is small and square, so it is decoded to `PASS_TARGET` and kept in its own
    /// lane: opening a store never pushes card thumbnails out of the cache, and a picture the
    /// store is already showing keeps painting while the list revalidates.
    fn request_pass_thumbs(&mut self, urls: Vec<String>) {
        let mut jobs: Vec<(String, [u32; 2])> = Vec::new();
        for url in urls {
            let url = url.trim().to_string();
            if url.is_empty() {
                continue;
            }
            // Marked before the texture exists: the upload pump needs to know its lane.
            self.thumb_passes.insert(url.clone());
            if !self.thumb_busy(&url) {
                self.thumb_owned.insert(url.clone());
                jobs.push((url, crate::thumb_pipeline::PASS_TARGET));
            }
        }
        if jobs.is_empty() {
            return;
        }
        for (url, _) in &jobs {
            self.thumb_downloading.insert(url.clone());
        }
        self.thumb_owned_dirty = true;
        crate::ui::widgets::publish_thumb_owned(
            &self.ctx,
            std::sync::Arc::new(self.thumb_owned.clone()),
        );
        self.spawn(move || Msg::ThumbPixels(crate::api::download_pictures(jobs)));
    }

    /// Hands user headshots to the same texture pool the cards use.
    ///
    /// The Friends strip and profile headers paint these through `thumb_styled`, so owning
    /// the textures is what lets a changed avatar keep its old picture until the new one is
    /// uploaded instead of dropping to egui's grey loader. Headshots have their own small
    /// lane, so a long chart scroll cannot evict every face on Home.
    fn request_user_thumbs(&mut self, urls: impl IntoIterator<Item = String>) {
        let mut jobs: Vec<(String, [u32; 2])> = Vec::new();
        for url in urls {
            let url = url.trim().to_string();
            if url.is_empty() {
                continue;
            }
            self.thumb_headshots.insert(url.clone());
            if !self.thumb_busy(&url) {
                self.thumb_owned.insert(url.clone());
                jobs.push((url, crate::thumb_pipeline::HEADSHOT_TARGET));
            }
        }
        if jobs.is_empty() {
            return;
        }
        for (url, _) in &jobs {
            self.thumb_downloading.insert(url.clone());
        }
        self.thumb_owned_dirty = true;
        crate::ui::widgets::publish_thumb_owned(
            &self.ctx,
            std::sync::Arc::new(self.thumb_owned.clone()),
        );
        self.spawn(move || Msg::ThumbPixels(crate::api::download_headshots(jobs)));
    }

    /// Records every face the current page draws for this frame: `(user id, headshot URL)`.
    ///
    /// The Friends strip hands over the bubbles inside its clip plus
    /// [`crate::thumb_pipeline::FRIEND_LOOKAHEAD`] to the right, while a profile page reports
    /// its header and the friend-request list reports its requesters. They are not grid rows,
    /// so nothing else re-queues them: `pump_friend_thumbs` is what keeps a face warm after a
    /// dropped upload or a `Pending` answer.
    pub fn set_friend_thumbs(&mut self, faces: Vec<(u64, String)>) {
        self.friend_thumbs = faces;
        self.friend_thumbs_live = true;
    }

    /// Keeps every face the current page draws warm, independent of the game grid's viewport.
    ///
    /// A card is re-queued by `queue_thumbs` on every frame it is drawn; a friend bubble, a
    /// party member, a profile header or a friend request is not, so one dropped upload,
    /// eviction or `Pending` CDN answer used to leave a grey circle until the next refresh.
    /// Every reported face is re-checked here through
    /// [`crate::thumb_pipeline::headshot_action`], a missing URL is resolved by user id in one
    /// batched call, and a failed download is retried on a clock.
    fn pump_friend_thumbs(&mut self) {
        if !std::mem::take(&mut self.friend_thumbs_live) {
            // No page is drawing faces: stop protecting or asking for them.
            self.friend_thumbs.clear();
            self.friend_thumbs_keep.clear();
            self.friend_thumb_ids_in_flight.clear();
            return;
        }
        let now = Instant::now();
        let mut keep: HashSet<String> = HashSet::new();
        let mut shots: Vec<String> = Vec::new();
        let mut missing: Vec<u64> = Vec::new();
        for (id, url) in &self.friend_thumbs {
            let url = url.trim();
            // Every face the page is showing stays protected while it is on screen, whether
            // it was loaded just now or is still on its way.
            if !url.is_empty() {
                keep.insert(url.to_string());
            }
            let action = crate::thumb_pipeline::headshot_action(
                *id,
                url,
                !url.is_empty() && self.thumb_busy(url),
                self.friend_thumb_ids_in_flight.contains(id),
                if url.is_empty() {
                    None
                } else {
                    self.friend_thumb_tries.get(url).copied()
                },
                self.friend_thumb_id_tries.get(id).copied(),
                now,
            );
            match action {
                crate::thumb_pipeline::HeadshotAction::Idle => {}
                crate::thumb_pipeline::HeadshotAction::FetchUrl => {
                    self.friend_thumb_tries.insert(url.to_string(), now);
                    shots.push(url.to_string());
                }
                crate::thumb_pipeline::HeadshotAction::ResolveId => missing.push(*id),
            }
        }
        self.friend_thumbs_keep = keep;
        if !shots.is_empty() {
            self.request_user_thumbs(shots);
        }
        if !missing.is_empty() {
            for id in &missing {
                self.friend_thumb_ids_in_flight.insert(*id);
                self.friend_thumb_id_tries.insert(*id, now);
            }
            self.spawn(move || Msg::Headshots(crate::api::resolve_headshots(missing)));
        }
    }

    /// Drops every decoded and uploaded thumbnail. Nothing here is on disk, so this is the
    /// whole cache.
    pub fn reset_thumb_pipeline(&mut self) {
        self.thumb_budget.clear();
        {
            let mut cache = self.thumb_cache_write();
            cache.textures.clear();
            cache.aliases.clear();
        }
        self.thumb_bytes.clear();
        self.thumb_gallery.clear();
        self.thumb_passes.clear();
        self.thumb_headshots.clear();
        self.thumb_pixels.clear();
        self.thumb_owned.clear();
        self.thumb_owned_dirty = true;
        self.thumb_failed_at.clear();
        self.thumb_queue.clear();
        self.thumb_visible_ids.clear();
        if let Ok(mut alive) = self.thumb_viewport.lock() {
            alive.clear();
        }
        self.thumb_in_flight = false;
        self.thumb_downloading.clear();
        self.friend_thumbs.clear();
        self.friend_thumbs_keep.clear();
        self.friend_thumb_tries.clear();
        self.friend_thumb_ids_in_flight.clear();
        self.friend_thumb_id_tries.clear();
        crate::ui::widgets::publish_thumb_owned(&self.ctx, std::sync::Arc::new(HashSet::new()));
    }

    pub fn start_search(&mut self) {
        let q = self.search.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.searched = q.clone();
        self.searching = true;
        self.results = None;
        self.page = Page::Search;
        if parse_game_link(&q).is_some() {
            // URLs and numeric Place IDs resolve directly to the game page
            let cookie = self.cookie.clone();
            self.spawn(move || Msg::Lookup(resolve_game_link(&q, cookie.as_deref())));
        } else {
            let sid = new_session_id();
            self.sid = sid.clone();
            self.spawn(move || {
                let r = search_games(&q, &sid);
                Msg::Search(q, r)
            });
        }
    }

    pub fn start_manual_game_lookup(&mut self, intent: ManualGameIntent) {
        if self.manual_game_loading || self.cookie.is_none() {
            return;
        }
        let raw = self.manual_game_input.trim().to_string();
        if parse_game_link(&raw).is_none() {
            self.manual_game_err = Some(
                "Enter a valid Roblox game URL or numeric Place ID (e.g. https://www.roblox.com/games/1818/...)."
                    .to_string(),
            );
            return;
        }
        self.manual_game_loading = true;
        self.manual_game_err = None;
        let cookie = self.cookie.clone();
        self.spawn(move || Msg::ManualGameLookup {
            intent,
            result: resolve_game_link(&raw, cookie.as_deref()),
        });
    }

    pub fn poll(&mut self) -> bool {
        self.react_to_memory_pressure();
        self.flush_avatar_equip();
        let mut had_messages = false;
        while let Ok(msg) = self.rx.try_recv() {
            had_messages = true;
            let logged_in = self.cookie.is_some();
            match msg {
                Msg::GameVisits(v) => {
                    self.game_visits.extend(v);
                }
                Msg::Sorts(r) => {
                    if !logged_in {
                        continue;
                    }
                    self.sorts_sync_started = None;
                    self.last_sorts_sync = Some(Instant::now());
                    match r {
                        Ok(page) => {
                            // Stale-while-revalidate: merge into the catalogue that is on
                            // screen instead of replacing it, so rows, scroll position and
                            // every already-loaded texture survive the refresh.
                            let mut fresh: Vec<Sort> = Vec::new();
                            self.chart_feed.absorb_initial(&mut fresh, page);
                            let have_cards =
                                matches!(&self.sorts, Some(Ok(sorts)) if !sorts.is_empty());
                            if !fresh.is_empty() {
                                let rerank = std::mem::take(&mut self.sorts_rerank_on_merge);
                                let next = match self.sorts.take() {
                                    Some(Ok(mut old)) if !old.is_empty() => {
                                        if rerank {
                                            crate::live_refresh::merge_sorts(&mut old, fresh);
                                        } else {
                                            // Background sync: every card keeps its slot and
                                            // only its counts change, so rows never shuffle.
                                            crate::live_refresh::patch_sorts(&mut old, &fresh);
                                        }
                                        old
                                    }
                                    _ => fresh,
                                };
                                if self.chart >= next.len() {
                                    self.chart = 0;
                                }
                                self.sorts = Some(Ok(next));
                            } else if !have_cards
                                && (self.sorts.is_none() || matches!(self.sorts, Some(Err(_))))
                            {
                                // Nothing was on screen, so an empty catalogue is the truth:
                                // this is the first-ever load, not a refresh over cards.
                                self.sorts = Some(Ok(fresh));
                            }
                            if let Some(Ok(sorts)) = &self.sorts {
                                crate::api::save_sorts_cache(sorts);
                                // Only ids without a thumbnail are fetched again; a game that
                                // already has its texture keeps it.
                                let ids: Vec<u64> = sorts
                                    .iter()
                                    .flat_map(|sort| sort.games.iter().map(|g| g.universe_id))
                                    .collect();
                                self.request_thumbs(ids);
                            }
                            // The ranked grid keeps every card where it is: only the
                            // numbers of games already on it change in place.
                            self.patch_feed_pool();
                            self.charts_freshness.succeed();
                        }
                        Err(e) => {
                            if self.sorts.is_none() || matches!(self.sorts, Some(Err(_))) {
                                self.sorts = Some(Err(e));
                            }
                            self.charts_freshness.fail();
                        }
                    }
                }
                Msg::ChartMore(r) => {
                    self.chart_feed.in_flight = false;
                    if !logged_in {
                        continue;
                    }
                    match r {
                        Ok(page) => {
                            let mut sorts = match &self.sorts {
                                Some(Ok(s)) => s.clone(),
                                _ => Vec::new(),
                            };
                            // Only new `universe_id`s are added, so repeated cards cannot appear.
                            let fresh = self.chart_feed.absorb(&mut sorts, page);
                            if !fresh.is_empty() {
                                crate::api::save_sorts_cache(&sorts);
                                self.sorts = Some(Ok(sorts));
                                self.request_thumbs(fresh);
                            }
                        }
                        Err(e) if e.rate_limited => {
                            self.chart_feed
                                .note_rate_limit(e.retry_after_secs, Instant::now());
                        }
                        Err(e) => self.chart_feed.note_error(e.message),
                    }
                }
                Msg::Search(q, r) => {
                    if !logged_in {
                        continue;
                    }
                    if q == self.searched {
                        self.searching = false;
                        if let Ok(v) = &r {
                            let ids = v.iter().map(|g| g.universe_id).collect();
                            self.request_thumbs(ids);
                        }
                        self.results = Some(r);
                    }
                }
                Msg::Lookup(r) => {
                    if !logged_in {
                        continue;
                    }
                    self.searching = false;
                    match r {
                        Ok(resolved) => {
                            self.back = Page::Home;
                            self.apply_resolved_game_link(resolved, ManualGameIntent::Open);
                        }
                        Err(e) => self.results = Some(Err(e)),
                    }
                }
                Msg::ManualGameLookup { intent, result } => {
                    if !logged_in {
                        continue;
                    }
                    self.manual_game_loading = false;
                    match result {
                        Ok(resolved) => {
                            self.manual_game_open = false;
                            self.manual_game_err = None;
                            self.manual_game_input.clear();
                            self.apply_resolved_game_link(resolved, intent);
                        }
                        Err(e) => self.manual_game_err = Some(e),
                    }
                }
                Msg::Details(Some(full)) => {
                    if !logged_in {
                        continue;
                    }
                    self.game_freshness.succeed();
                    let mut updated_current = false;
                    if let Page::Game(cur) = &mut self.page {
                        if cur.universe_id == full.universe_id {
                            *cur = full;
                            updated_current = true;
                        }
                    }
                    if updated_current {
                        self.sync_discord_presence();
                    }
                }
                Msg::Details(None) => {}
                Msg::GameExtraLoaded(mut ex) => {
                    if !logged_in {
                        continue;
                    }
                    self.game_freshness.succeed();
                    self.game_video_ids
                        .insert(ex.universe_id, ex.preview_video_id.clone());
                    let uid = ex.universe_id;
                    // A revalidation answers with a new CDN signature for the same pictures.
                    // Keep the URLs already uploaded: the hero then paints its current image
                    // with no download and no placeholder frame in between.
                    if let Some(shown) = self.game_extra.as_ref().filter(|e| e.universe_id == uid) {
                        crate::thumb_pipeline::adopt_media(&mut ex.media, &shown.media);
                    }
                    self.game_extra_cache
                        .insert(uid, ((*ex).clone(), Instant::now()));
                    if self.game_extra_cache.len() > 8 {
                        if let Some(oldest) = self
                            .game_extra_cache
                            .iter()
                            .min_by_key(|(_, (_, at))| *at)
                            .map(|(id, _)| *id)
                        {
                            self.game_extra_cache.remove(&oldest);
                        }
                    }
                    // A revalidation usually answers with the same gallery; when a URL does
                    // change, the hero keeps painting the picture it already shows until the
                    // replacement is decoded and uploaded.
                    if let Some(shown) = self.game_extra.as_ref().filter(|e| e.universe_id == uid)
                    {
                        self.record_thumb_media(&ex.media, &shown.media);
                    }
                    if matches!(&self.page, Page::Game(cur) if cur.universe_id == uid) {
                        self.game_extra = Some(*ex);
                        // Only the picture the hero is showing is fetched; the rest wait until
                        // the user steps to them.
                        self.request_shown_gallery_thumb();
                    }
                }
                Msg::GameVideoIdResolved(uid, vid_opt) => {
                    self.video_id_requested.remove(&uid);
                    self.game_video_ids.insert(uid, vid_opt);
                    if let Some(vid) = vid_opt {
                        if !self.decoded_videos.contains_key(&vid)
                            && !self.video_decode_requested.contains(&vid)
                        {
                            self.video_decode_requested.insert(vid);
                            let cookie = self.cookie.clone();
                            self.spawn(move || {
                                let res =
                                    fetch_and_decode_preview_video(vid, 320, cookie.as_deref())
                                        .map(Arc::new);
                                Msg::VideoPreviewLoaded(vid, res)
                            });
                        }
                    }
                }
                Msg::VideoPreviewLoaded(vid, res) => {
                    self.video_decode_requested.remove(&vid);
                    if let Ok(video) = res {
                        if !self.decoded_videos.contains_key(&vid) {
                            let max_videos = crate::telemetry::max_video_cache_for_ram_limit(
                                self.settings.ram_limit_mb,
                            );
                            while self.video_lru.len() >= max_videos {
                                if let Some(old_vid) = self.video_lru.pop() {
                                    self.decoded_videos.remove(&old_vid);
                                }
                            }
                            self.video_lru.insert(0, vid);
                            self.decoded_videos.insert(vid, video);
                        }
                        if self.hover_play_start.is_none() {
                            self.hover_play_start = Some(Instant::now());
                        }
                    }
                }
                Msg::WallpaperPicked(path_opt) => {
                    if let Some(path) = path_opt {
                        self.settings.bg_mode = BgMode::Wallpaper;
                        self.settings.bg_wallpaper = path.clone();
                        crate::auth::save_settings(&self.settings);
                        apply_theme(&self.ctx, &self.settings);
                        self.request_wallpaper_load(path);
                    }
                }
                Msg::WallpaperLoaded(path, res) => {
                    if self.wallpaper_loading.as_deref() == Some(path.as_str()) {
                        self.wallpaper_loading = None;
                    }
                    if path == self.settings.bg_wallpaper {
                        match res {
                            Ok(img) => {
                                let tex = self.ctx.load_texture(
                                    "app_wallpaper",
                                    img,
                                    egui::TextureOptions::LINEAR,
                                );
                                self.wallpaper_tex = Some((path, tex));
                                self.wallpaper_err = None;
                            }
                            Err(e) => {
                                self.wallpaper_tex = None;
                                self.wallpaper_err = Some(e);
                            }
                        }
                    }
                }
                Msg::GamePassesLoaded(uid, r) => {
                    if !logged_in {
                        continue;
                    }
                    if matches!(&self.page, Page::Game(cur) if cur.universe_id == uid) {
                        self.game_passes_loading = false;
                        match r {
                            Ok(mut passes) => {
                                // A revalidation that hands a pass a new picture keeps the
                                // one the store is already showing until the replacement is
                                // decoded and uploaded; a rotated signature keeps the URL
                                // whose texture is already uploaded, costing no download.
                                let old: Vec<(u64, String)> = self
                                    .game_extra
                                    .as_ref()
                                    .map(|ex| {
                                        ex.passes
                                            .iter()
                                            .map(|p| (p.id, p.thumb.clone()))
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                for pass in &mut passes {
                                    if let Some((_, previous)) =
                                        old.iter().find(|(id, _)| *id == pass.id)
                                    {
                                        if crate::thumb_pipeline::same_image(
                                            previous, &pass.thumb,
                                        ) {
                                            pass.thumb = previous.clone();
                                        }
                                    }
                                }
                                let fresh: Vec<(u64, String)> = passes
                                    .iter()
                                    .map(|p| (p.id, p.thumb.clone()))
                                    .collect();
                                self.record_thumb_keyed(&fresh, &old);
                                if let Some(ex) = &mut self.game_extra {
                                    ex.passes = passes;
                                    ex.passes_loaded = true;
                                }
                                // Painted from our own textures from now on, so the store
                                // opens on the pictures it already has, not grey tiles.
                                let urls: Vec<String> = self
                                    .game_extra
                                    .as_ref()
                                    .map(|ex| ex.passes.iter().map(|p| p.thumb.clone()).collect())
                                    .unwrap_or_default();
                                self.request_pass_thumbs(urls);
                                self.game_passes_err = None;
                            }
                            Err(e) => {
                                self.game_passes_err = Some(e);
                            }
                        }
                    }
                }
                Msg::GameServersLoaded(uid, append, r) => {
                    if !logged_in {
                        continue;
                    }
                    if matches!(&self.page, Page::Game(cur) if cur.universe_id == uid) {
                        self.game_servers_loading = false;
                        match r {
                            Ok((mut list, next_cursor)) => {
                                if let Some(ex) = &mut self.game_extra {
                                    if append {
                                        ex.servers.append(&mut list);
                                    } else {
                                        ex.servers = list;
                                    }
                                    ex.servers_cursor = next_cursor;
                                    ex.servers_loaded = true;
                                }
                                self.game_servers_err = None;
                            }
                            Err(e) => {
                                self.game_servers_err = Some(e);
                            }
                        }
                    }
                }
                Msg::GameVoteDone(uid, vote, r) => {
                    if !logged_in {
                        continue;
                    }
                    match r {
                        Ok(()) => {
                            self.status = match vote {
                                Some(true) => "Upvoted experience.".to_string(),
                                Some(false) => "Downvoted experience.".to_string(),
                                None => "Cleared vote.".to_string(),
                            };
                        }
                        Err(e) => {
                            self.status = format!("Could not submit vote: {e}");
                            let cookie = self.cookie.clone();
                            self.spawn(move || {
                                Msg::GameExtraLoaded(Box::new(fetch_game_extra(
                                    uid,
                                    cookie.as_deref(),
                                )))
                            });
                        }
                    }
                }
                Msg::GameFavDone(uid, is_fav, r) => {
                    if !logged_in {
                        continue;
                    }
                    match r {
                        Ok(()) => {
                            if let Some(ex) = &mut self.game_extra {
                                if ex.universe_id == uid {
                                    ex.is_favorited_api = Some(is_fav);
                                }
                            }
                        }
                        Err(e) => {
                            self.status = format!("Saved locally (Roblox favorite sync: {e})");
                        }
                    }
                }
                Msg::SavedSynced(sync) => {
                    if !logged_in {
                        continue;
                    }
                    self.saved_sync_started = None;
                    self.last_saved_sync = Some(Instant::now());
                    self.home_freshness.succeed();
                    let mut thumb_ids = Vec::new();

                    self.just_launched
                        .retain(|(_, t)| t.elapsed() < Duration::from_secs(600));
                    let next_recent = if let Some(remote) = sync.remote_recent {
                        if !remote.is_empty() || self.just_launched.is_empty() {
                            let mut merged = Vec::new();
                            let mut fallback_by_pid: HashMap<u64, Game> = self
                                .recent
                                .iter()
                                .chain(sync.fallback_recent.iter().flatten())
                                .map(|g| (g.place_id, g.clone()))
                                .collect();
                            for (pid, _) in &self.just_launched {
                                if !remote.iter().any(|g| g.place_id == *pid)
                                    && !merged.iter().any(|g: &Game| g.place_id == *pid)
                                {
                                    if let Some(g) = fallback_by_pid.remove(pid) {
                                        merged.push(g);
                                    }
                                }
                            }
                            for g in remote {
                                if !merged.iter().any(|x| x.universe_id == g.universe_id) {
                                    merged.push(g);
                                }
                            }
                            merged.truncate(24);
                            Some(merged)
                        } else {
                            sync.fallback_recent
                        }
                    } else {
                        sync.fallback_recent
                    };
                    if let Some(v) = next_recent {
                        thumb_ids.extend(crate::home_hydrate::thumbnail_ids(&v));
                        let next_ids: Vec<u64> = v
                            .iter()
                            .filter(|g| g.place_id > 0)
                            .map(|g| g.place_id)
                            .collect();
                        if !next_ids.is_empty() || !self.recent.is_empty() {
                            self.recent_ids = next_ids;
                            write_ids("recent.txt", &self.recent_ids);
                        }
                        // Merged, not replaced: a narrower remote list must not empty the row.
                        crate::live_refresh::apply_refresh(&mut self.recent, Some(v));
                    }

                    self.pending_favs
                        .retain(|_, (_, t)| t.elapsed() < Duration::from_secs(15));
                    let next_favs = if let Some(mut remote) = sync.remote_favs {
                        for (uid, (want_fav, _)) in &self.pending_favs {
                            if *want_fav {
                                if !remote.iter().any(|g| g.universe_id == *uid) {
                                    if let Some(existing) =
                                        self.favs.iter().find(|g| g.universe_id == *uid)
                                    {
                                        remote.insert(0, existing.clone());
                                    }
                                }
                            } else {
                                remote.retain(|g| g.universe_id != *uid);
                            }
                        }
                        remote.truncate(24);
                        Some(remote)
                    } else {
                        sync.fallback_favs
                    };
                    if let Some(v) = next_favs {
                        thumb_ids.extend(crate::home_hydrate::thumbnail_ids(&v));
                        let next_ids: Vec<u64> = v
                            .iter()
                            .filter(|g| g.place_id > 0)
                            .map(|g| g.place_id)
                            .collect();
                        self.fav_ids = next_ids;
                        write_ids("favorites.txt", &self.fav_ids);
                        crate::live_refresh::apply_refresh(&mut self.favs, Some(v));
                    }

                    self.request_thumbs(thumb_ids);
                }
                Msg::RecentPlaceResolved(g) => {
                    if !logged_in {
                        continue;
                    }
                    self.recent
                        .retain(|x| x.universe_id != g.universe_id && x.place_id != g.place_id);
                    self.recent.insert(0, g.clone());
                    self.recent.truncate(24);
                    self.request_thumbs(vec![g.universe_id]);
                }
                Msg::Thumbs { wide, icon } => {
                    if !logged_in {
                        continue;
                    }
                    for (uid, url) in wide {
                        if uid == 0 || url.trim().is_empty() {
                            continue;
                        }
                        let cached = self.wide.get(&uid).cloned();
                        // A URL can already be painting an older texture through an alias;
                        // that still counts as loaded, so the next replacement bridges from
                        // the picture on screen rather than falling back to a placeholder.
                        let loaded = cached
                            .as_deref()
                            .is_some_and(|old| self.thumb_resolved(old));
                        match crate::thumb_pipeline::adopt_url(cached.as_deref(), &url, loaded) {
                            // A rotated CDN signature is the same picture: keep the entry the
                            // card already paints, with no request and no placeholder frame.
                            crate::thumb_pipeline::AdoptUrl::Keep => {}
                            crate::thumb_pipeline::AdoptUrl::Alias => {
                                if let Some(old) = cached {
                                    // The card keeps the old texture until the new URL's own
                                    // is uploaded, then swaps in one frame. Touching the old
                                    // entry keeps that bridge from being the first eviction.
                                    self.record_thumb_alias(&url, &old);
                                    self.thumb_budget.touch_card(&old);
                                }
                                self.wide.insert(uid, url);
                            }
                            crate::thumb_pipeline::AdoptUrl::Replace => {
                                self.wide.insert(uid, url);
                            }
                        }
                    }
                    for (uid, url) in icon {
                        if uid == 0 || url.trim().is_empty() {
                            continue;
                        }
                        let cached = self.icon.get(&uid).cloned();
                        let loaded = cached
                            .as_deref()
                            .is_some_and(|old| self.thumb_resolved(old));
                        match crate::thumb_pipeline::adopt_url(cached.as_deref(), &url, loaded) {
                            crate::thumb_pipeline::AdoptUrl::Keep => {}
                            crate::thumb_pipeline::AdoptUrl::Alias => {
                                if let Some(old) = cached {
                                    self.record_thumb_alias(&url, &old);
                                    self.thumb_budget.touch_card(&old);
                                }
                                self.icon.insert(uid, url);
                            }
                            crate::thumb_pipeline::AdoptUrl::Replace => {
                                self.icon.insert(uid, url);
                            }
                        }
                    }
                    self.enqueue_thumb_downloads();
                    self.thumb_in_flight = false;
                    self.sync_discord_presence();
                }
                Msg::ThumbPixels(batch) => {
                    // Anything that did not come back failed to download or decode: forget
                    // that we own it, so the card can ask for it again (and keep its
                    // placeholder in the meantime) instead of waiting forever.
                    let got: HashSet<&str> =
                        batch.iter().map(|(_, url, _)| url.as_str()).collect();
                    // A failed URL stays owned: the card keeps our placeholder instead of
                    // falling into egui's loader, and the retry gate asks for it again.
                    let now = Instant::now();
                    for url in std::mem::take(&mut self.thumb_downloading) {
                        if !got.contains(url.as_str()) {
                            // It is not ours any more: `ThumbState` must be `Failed`, not a
                            // `Pending` that never uploads. The timestamp is the retry gate.
                            self.thumb_failed_at.insert(url.clone(), now);
                            self.thumb_owned.remove(&url);
                            self.thumb_owned_dirty = true;
                        }
                    }
                    if batch.is_empty() {
                        continue;
                    }
                    // Pixels wait for a frame slot; `pump_thumbs` uploads a few per frame.
                    // The queue is capped: anything past it is forgotten (and no longer
                    // "owned"), so a later frame re-requests it instead of the decoder
                    // piling images into RAM with no upload slot in sight.
                    for (id, url, image) in batch {
                        // The user may have flicked past this row while the picture was on
                        // its way: drop the decoded pixels instead of uploading a texture
                        // nobody is looking at.
                        if id != 0 && !self.thumb_visible_ids.contains(&id) {
                            self.requested.remove(&id);
                            continue;
                        }
                        // A face the Friends strip is waiting on goes to the front of the
                        // upload queue: it is tiny, and dropping it behind a screenful of
                        // game art is what left most of the strip on grey circles.
                        let face = self.thumb_headshots.contains(&url);
                        let pending_full = self.thumb_pixels.len()
                            >= crate::thumb_pipeline::MAX_PENDING_IMAGES
                            || self.pending_image_bytes()
                                >= crate::thumb_pipeline::MAX_PENDING_BYTES;
                        if pending_full && !face {
                            // Not queued for upload: keep ownership, drop nothing else, and
                            // let the next fetch pass ask for the picture again.
                            self.thumb_owned_dirty = true;
                            continue;
                        }
                        if face {
                            self.thumb_pixels.push_front((url, image));
                        } else {
                            self.thumb_pixels.push_back((url, image));
                        }
                    }
                    self.ctx.request_repaint();
                }
                Msg::Headshots(rows) => {
                    self.friend_thumb_ids_in_flight.clear();
                    if rows.is_empty() {
                        continue;
                    }
                    let mut shots: Vec<String> = Vec::new();
                    for (id, url) in rows {
                        let old = self
                            .friends
                            .iter()
                            .find(|f| f.id == id)
                            .map(|f| f.headshot.clone())
                            .unwrap_or_default();
                        if old != url
                            && !old.is_empty()
                            && !crate::thumb_pipeline::same_image(&old, &url)
                        {
                            // Keep painting the old face until the new one is uploaded.
                            self.record_thumb_alias(&url, &old);
                        }
                        if let Some(f) = self.friends.iter_mut().find(|f| f.id == id) {
                            f.headshot = url.clone();
                        }
                        shots.push(url);
                    }
                    self.request_user_thumbs(shots);
                    self.ctx.request_repaint();
                }
                Msg::MyProfile(uid, r) => {
                    // A reply from the account you just switched away from must never paint
                    // over the new account's (empty) profile page.
                    if self.me.as_ref().is_none_or(|p| p.user.id != uid) {
                        continue;
                    }
                    self.my_profile_loading = false;
                    match r {
                        Ok(fp) => {
                            let mut ids: Vec<u64> =
                                fp.experiences.iter().map(|g| g.universe_id).collect();
                            ids.extend(fp.favorites.iter().map(|g| g.universe_id));
                            if let Some(g) = &fp.playing_game {
                                ids.push(g.universe_id);
                            }
                            self.request_thumbs(ids);
                            self.profile_cache.insert(fp.clone());
                            self.request_user_thumbs([fp.user.headshot.clone()]);
                            self.my_profile = Some(fp);
                            self.my_profile_err = None;
                        }
                        Err(e) => {
                            self.my_profile = None;
                            self.my_profile_err = Some(e);
                        }
                    }
                }
                Msg::BioSaved(r) => {
                    self.profile_saving_bio = false;
                    match r {
                        Ok(new_bio) => {
                            if let Some(p) = &mut self.my_profile {
                                p.description = new_bio;
                            }
                            self.profile_editing = false;
                            self.profile_save_err = None;
                            self.status = "Bio updated successfully!".to_string();
                        }
                        Err(e) => {
                            self.profile_save_err = Some(e);
                        }
                    }
                }
                Msg::FriendProfile(uid, r) => {
                    if !logged_in {
                        continue;
                    }
                    let on_page = matches!(&self.page, Page::Friend(u) if u.id == uid);
                    match r {
                        Ok(fp) => {
                            // Cache even when another page is open, so a profile fetched
                            // from anywhere is fast the next time it is opened.
                            self.profile_cache.insert(fp.clone());
                            self.friend_prefetching.remove(&uid);
                            if on_page {
                                let mut ids: Vec<u64> =
                                    fp.experiences.iter().map(|g| g.universe_id).collect();
                                ids.extend(fp.favorites.iter().map(|g| g.universe_id));
                                if let Some(g) = &fp.playing_game {
                                    ids.push(g.universe_id);
                                }
                                self.request_thumbs(ids);
                                self.friend_loading = false;
                                self.request_user_thumbs([fp.user.headshot.clone()]);
                                self.friend_profile = Some(fp);
                                self.friend_err = None;
                            }
                        }
                        Err(e) => {
                            if on_page {
                                self.friend_loading = false;
                                self.friend_profile = None;
                                self.friend_err = Some(e);
                            }
                        }
                    }
                }
                Msg::FriendSearchResult(append, r) => {
                    if !logged_in {
                        continue;
                    }
                    self.friend_searching = false;
                    self.friend_search_loading_more = false;
                    match r {
                        Ok(page) => {
                            self.friend_search_cursor = page.next_cursor;
                            self.friend_search_verified.extend(page.verified);
                            if append {
                                if let Some(Ok(existing)) = &mut self.friend_search_results {
                                    let seen: HashSet<u64> =
                                        existing.iter().map(|u| u.id).collect();
                                    for u in page.users {
                                        if !seen.contains(&u.id) {
                                            existing.push(u);
                                        }
                                    }
                                }
                            } else {
                                self.friend_search_results = Some(Ok(page.users));
                            }
                        }
                        Err(e) => {
                            if !append {
                                self.friend_search_results = Some(Err(e));
                                self.friend_search_cursor = None;
                            } else {
                                self.status = format!("Could not load more players: {e}");
                            }
                        }
                    }
                }
                Msg::FriendRequestDone(uid, uname, r) => {
                    if !logged_in {
                        continue;
                    }
                    match r {
                        Ok(()) => {
                            self.friend_sent.insert(uid);
                            self.status = format!("Friend request sent to @{uname}!");
                        }
                        Err(e) => {
                            self.status = format!("Could not add @{uname}: {e}");
                        }
                    }
                }
                Msg::SocialListLoaded { tab, append, res } => {
                    if !logged_in {
                        continue;
                    }
                    self.social_loading.remove(&tab);
                    self.social_loading_more.remove(&tab);
                    match res {
                        Ok((mut users, next_cursor)) => {
                            self.social_errs.remove(&tab);
                            if tab == SocialTab::Friends {
                                // A presence poll re-resolves every headshot and comes back
                                // with a new signature for the same picture. Keeping the URL
                                // already on screen is what stops every avatar in the strip
                                // from dropping to a grey placeholder on each poll.
                                let prev: HashMap<u64, String> = self
                                    .friends
                                    .iter()
                                    .map(|u| (u.id, u.headshot.clone()))
                                    .collect();
                                for u in &mut users {
                                    if let Some(old) = prev.get(&u.id) {
                                        if u.headshot.trim().is_empty() {
                                            u.headshot = old.clone();
                                        } else if old != &u.headshot && !old.is_empty() {
                                            if crate::thumb_pipeline::same_image(
                                                old, &u.headshot,
                                            ) {
                                                u.headshot = old.clone();
                                            } else {
                                                self.record_thumb_alias(&u.headshot, old);
                                            }
                                        }
                                    }
                                }
                                self.friends = users;
                                self.friends_err = None;
                                let shots: Vec<String> =
                                    self.friends.iter().map(|u| u.headshot.clone()).collect();
                                self.request_user_thumbs(shots);
                                if let Some(prof) = &mut self.me {
                                    prof.friends = self.friends.len() as u64;
                                }
                            } else {
                                if !append && tab == SocialTab::Requests {
                                    self.last_requests_poll = Some(Instant::now());
                                    let current_ids: HashSet<u64> =
                                        users.iter().map(|u| u.id).collect();
                                    let viewing_requests = matches!(self.page, Page::AddFriend)
                                        && self.social_tab == SocialTab::Requests;
                                    let account_uid =
                                        self.me.as_ref().map(|p| p.user.id).unwrap_or(0);
                                    let mut notify_single: Option<(u64, String, String, String)> =
                                        None;
                                    let mut notify_group: Option<(usize, String, String)> = None;
                                    let mut changed_seen = false;
                                    {
                                        let seen_set = self
                                            .seen_notifications
                                            .friend_requests_by_user
                                            .entry(account_uid)
                                            .or_default();
                                        let unseen: Vec<&User> = users
                                            .iter()
                                            .filter(|u| !seen_set.contains(&u.id))
                                            .collect();
                                        if !unseen.is_empty() {
                                            if !viewing_requests {
                                                if unseen.len() == 1 {
                                                    let u = unseen[0];
                                                    let disp = if u.display.is_empty() {
                                                        u.name.clone()
                                                    } else {
                                                        u.display.clone()
                                                    };
                                                    notify_single = Some((
                                                        u.id,
                                                        u.name.clone(),
                                                        disp,
                                                        u.headshot.clone(),
                                                    ));
                                                } else {
                                                    let first = unseen[0];
                                                    notify_group = Some((
                                                        unseen.len(),
                                                        first.name.clone(),
                                                        first.headshot.clone(),
                                                    ));
                                                }
                                            }
                                            for u in unseen {
                                                if seen_set.insert(u.id) {
                                                    changed_seen = true;
                                                }
                                            }
                                        }
                                    }
                                    if changed_seen {
                                        save_seen_notifications(&self.seen_notifications);
                                    }
                                    if let Some((uid, uname, disp, headshot)) = notify_single {
                                        self.push_toast(
                                            NotificationSource::RobloxApi,
                                            ToastKind::FriendRequest,
                                            "Friend Request",
                                            format!("{disp} (@{uname}) wants to add you."),
                                            (!headshot.is_empty()).then_some(headshot),
                                            Some((
                                                "Accept".to_string(),
                                                ToastAction::AcceptFriendRequest { uid, uname },
                                            )),
                                            Some(("View".to_string(), ToastAction::OpenRequests)),
                                            8.5,
                                            true,
                                        );
                                    } else if let Some((count, first_name, headshot)) = notify_group
                                    {
                                        self.push_toast(
                                            NotificationSource::RobloxApi,
                                            ToastKind::FriendRequest,
                                            format!("{count} Friend Requests"),
                                            format!(
                                                "@{first_name} and {} more waiting to accept.",
                                                count - 1
                                            ),
                                            (!headshot.is_empty()).then_some(headshot),
                                            Some((
                                                "View Requests".to_string(),
                                                ToastAction::OpenRequests,
                                            )),
                                            None,
                                            8.5,
                                            true,
                                        );
                                    }
                                    self.known_friend_requests = Some(current_ids);
                                }
                                if append {
                                    let entry = self.social_lists.entry(tab).or_default();
                                    let seen: HashSet<u64> = entry.iter().map(|u| u.id).collect();
                                    for u in users {
                                        if !seen.contains(&u.id) {
                                            entry.push(u);
                                        }
                                    }
                                } else {
                                    self.social_lists.insert(tab, users);
                                }
                                self.social_cursors.insert(tab, next_cursor);
                            }
                        }
                        Err(e) => {
                            if !append {
                                self.social_errs.insert(tab, e);
                            } else {
                                self.status = format!("Could not load more {}: {e}", tab.label());
                            }
                        }
                    }
                }
                Msg::FriendRequestResponded {
                    uid,
                    uname,
                    accepted,
                    res,
                } => {
                    if !logged_in {
                        continue;
                    }
                    self.social_responding.remove(&uid);
                    match res {
                        Ok(()) => {
                            if let Some(known) = &mut self.known_friend_requests {
                                known.remove(&uid);
                            }
                            let account_uid = self.me.as_ref().map(|p| p.user.id).unwrap_or(0);
                            if let Some(seen) = self
                                .seen_notifications
                                .friend_requests_by_user
                                .get_mut(&account_uid)
                            {
                                if seen.remove(&uid) {
                                    save_seen_notifications(&self.seen_notifications);
                                }
                            }
                            let mut removed_user = None;
                            if let Some(list) = self.social_lists.get_mut(&SocialTab::Requests) {
                                if let Some(pos) = list.iter().position(|u| u.id == uid) {
                                    removed_user = Some(list.remove(pos));
                                }
                            }
                            if accepted {
                                if let Some(mut u) = removed_user {
                                    if !self.friends.iter().any(|f| f.id == u.id) {
                                        if u.name.is_empty() {
                                            u.name = uname.clone();
                                        }
                                        self.friends.insert(0, u);
                                    }
                                }
                                if let Some(prof) = &mut self.me {
                                    prof.friends = self.friends.len() as u64;
                                }
                                if let Some(fp) = &mut self.my_profile {
                                    fp.friends = self.friends.len() as u64;
                                }
                                self.status = format!("Accepted friend request from @{uname}!");
                            } else {
                                self.status = format!("Declined friend request from @{uname}.");
                            }
                        }
                        Err(e) => {
                            self.status = format!("Could not update request from @{uname}: {e}");
                        }
                    }
                }
                Msg::AvatarLoaded(r) => {
                    if !logged_in {
                        continue;
                    }
                    self.avatar_loading = false;
                    match r {
                        Ok((state, palette)) => {
                            let wearing = state.wearing.clone();
                            self.avatar_state = Some(state);
                            self.avatar_sync.seed(&wearing);
                            // The composite arrives without a map of which item owns which
                            // triangles; ask for the worn items' texture sets up front so the
                            // first unequip is already local.
                            self.refresh_avatar_scene();
                            if !palette.is_empty() {
                                self.avatar_palette = palette;
                            }
                            self.avatar_err = None;
                        }
                        Err(e) => {
                            self.avatar_err = Some(e);
                        }
                    }
                }
                Msg::AvatarInventory(tab, append, r) => {
                    if !logged_in {
                        continue;
                    }
                    if self.avatar_items_loading == Some(tab) {
                        self.avatar_items_loading = None;
                    }
                    match r {
                        Ok((mut items, next_cursor)) => {
                            if append {
                                let entry = self.avatar_items.entry(tab).or_default();
                                entry.append(&mut items);
                            } else {
                                self.avatar_items.insert(tab, items);
                            }
                            self.avatar_cursors.insert(tab, next_cursor);
                            if self.avatar_tab == tab {
                                self.avatar_items_err = None;
                            }
                        }
                        Err(e) => {
                            if self.avatar_tab == tab {
                                self.avatar_items_err = Some(e);
                            }
                        }
                    }
                }
                Msg::AvatarOutfits(page, r) => {
                    if !logged_in {
                        continue;
                    }
                    self.avatar_outfits_loading = false;
                    match r {
                        Ok((mut outfits, has_more)) => {
                            self.avatar_outfits_page = page;
                            self.avatar_outfits_more = has_more;
                            if page > 1 {
                                let list = self.avatar_outfits.get_or_insert_with(Vec::new);
                                list.append(&mut outfits);
                            } else {
                                self.avatar_outfits = Some(outfits);
                            }
                            self.avatar_outfits_err = None;
                        }
                        Err(e) => {
                            self.avatar_outfits_err = Some(e);
                        }
                    }
                }
                Msg::OutfitActionDone(r) => {
                    if !logged_in {
                        continue;
                    }
                    self.avatar_outfit_saving = false;
                    match r {
                        Ok(msg) => {
                            self.status = msg;
                            self.avatar_err = None;
                            self.avatar_save_outfit_open = false;
                            self.avatar_save_outfit_name.clear();
                            self.avatar_outfits = None;
                            self.avatar_outfits_page = 1;
                            self.avatar_outfits_more = false;
                            self.load_avatar_tab(AvatarTab::Outfits, false);
                        }
                        Err(e) => {
                            self.avatar_err = Some(e);
                        }
                    }
                }
                Msg::AvatarApplied(seq, r) => {
                    if !logged_in {
                        continue;
                    }
                    self.avatar_pending = self.avatar_pending.saturating_sub(1);
                    match r {
                        Ok((state, avatar_url, headshot_url, note)) => {
                            if seq == self.avatar_seq {
                                let wearing = state.wearing.clone();
                                self.avatar_state = Some(state);
                                self.avatar_sync.seed(&wearing);
                                self.avatar_err = None;
                                self.refresh_avatar_scene();
                            }
                            if let Some(prof) = &mut self.me {
                                if !avatar_url.is_empty() {
                                    let same = crate::thumb_pipeline::same_image(
                                        &prof.avatar,
                                        &avatar_url,
                                    );
                                    if !prof.avatar.is_empty()
                                        && prof.avatar != avatar_url
                                        && !same
                                    {
                                        self.ctx.forget_image(&prof.avatar);
                                    }
                                    // A rotated CDN signature is the same picture: keep the
                                    // URL whose texture is already uploaded.
                                    if !same {
                                        prof.avatar = avatar_url;
                                    }
                                }
                                if !headshot_url.is_empty() {
                                    let same = crate::thumb_pipeline::same_image(
                                        &prof.user.headshot,
                                        &headshot_url,
                                    );
                                    if !prof.user.headshot.is_empty()
                                        && prof.user.headshot != headshot_url
                                        && !same
                                    {
                                        self.ctx.forget_image(&prof.user.headshot);
                                    }
                                    if !same {
                                        prof.user.headshot = headshot_url;
                                    }
                                }
                            }
                            if seq == self.avatar_seq {
                                self.status = note;
                                self.avatar_3d.loaded_user_id = None;
                                self.avatar_3d.expect_change = true;
                                self.load_avatar_3d();
                            }
                        }
                        Err(e) => {
                            if seq == self.avatar_seq {
                                self.avatar_err = Some(e.clone());
                                self.status = format!("Avatar update failed: {e}");
                                self.load_avatar();
                            }
                        }
                    }
                }
                Msg::AvatarEquipped(revision, r) => {
                    if !logged_in {
                        continue;
                    }
                    match r {
                        Ok((state, avatar_url, headshot_url, note)) => {
                            let newest = self.avatar_sync.settle(revision, &state.wearing);
                            if let Some(prof) = &mut self.me {
                                if !avatar_url.is_empty() {
                                    let same = crate::thumb_pipeline::same_image(
                                        &prof.avatar,
                                        &avatar_url,
                                    );
                                    if !prof.avatar.is_empty()
                                        && prof.avatar != avatar_url
                                        && !same
                                    {
                                        self.ctx.forget_image(&prof.avatar);
                                    }
                                    // A rotated CDN signature is the same picture: keep the
                                    // URL whose texture is already uploaded.
                                    if !same {
                                        prof.avatar = avatar_url;
                                    }
                                }
                                if !headshot_url.is_empty() {
                                    let same = crate::thumb_pipeline::same_image(
                                        &prof.user.headshot,
                                        &headshot_url,
                                    );
                                    if !prof.user.headshot.is_empty()
                                        && prof.user.headshot != headshot_url
                                        && !same
                                    {
                                        self.ctx.forget_image(&prof.user.headshot);
                                    }
                                    if !same {
                                        prof.user.headshot = headshot_url;
                                    }
                                }
                            }
                            if newest {
                                if let Some(st) = &mut self.avatar_state {
                                    st.wearing = state.wearing;
                                }
                                self.avatar_err = None;
                                self.status = note;
                                // The save landed. The viewport has been showing this look
                                // since the click; now ask Roblox to bake the real composite
                                // and swap it in when it arrives.
                                self.refresh_avatar_scene();
                                self.poll_avatar_bake();
                            }
                        }
                        Err(e) => {
                            let rolled_back = self.avatar_sync.fail(
                                revision,
                                format!("Could not save that change: {e}"),
                                Instant::now(),
                            );
                            if rolled_back {
                                let restored = self.avatar_sync.desired.clone();
                                if let Some(st) = &mut self.avatar_state {
                                    st.wearing = restored;
                                }
                                self.avatar_err = None;
                                self.status = "Avatar change reverted.".to_string();
                                // Roll the viewport back with the set: the geometry was only
                                // hidden, so the item reappears without a reload.
                                self.refresh_avatar_scene();
                                let body = self
                                    .avatar_sync
                                    .take_error()
                                    .unwrap_or_else(|| e.clone());
                                self.push_toast(
                                    NotificationSource::RobloxApi,
                                    ToastKind::Error,
                                    "Avatar not updated",
                                    body,
                                    None,
                                    None,
                                    None,
                                    4.5,
                                    true,
                                );
                            }
                        }
                    }
                    // A stale settle re-queued the newer clicks: make sure the flush runs.
                    self.ctx.request_repaint_after(Duration::from_millis(40));
                }
                Msg::Avatar3DLoaded(uid, revision, res) => {
                    self.avatar_3d.loading = false;
                    let run_again = std::mem::take(&mut self.avatar_3d.reload_queued);
                    if self.avatar_sync.is_stale(revision) {
                        // A newer click landed while this render was downloading. Keep the
                        // mesh that is on screen (never blank it) and load the current one.
                        self.avatar_3d.expect_change = true;
                        self.load_avatar_3d();
                        continue;
                    }
                    match res {
                        Ok((model, textures)) => {
                            self.avatar_3d.loaded_user_id = Some(uid);
                            self.avatar_3d.model = Some(model);
                            self.avatar_3d.err = None;
                            // A new composite: find each worn item's groups in it again.
                            self.refresh_material_owners();
                            // Already decoded on the loader thread; queued here so the
                            // whole set is adopted a couple of textures at a time rather
                            // than landing in this one frame.
                            self.avatar_3d.textures.clear();
                            self.avatar_3d.pending_textures = textures;
                        }
                        Err(e) => {
                            self.avatar_3d.err = Some(e);
                        }
                    }
                    if run_again {
                        self.avatar_3d.expect_change = true;
                        self.load_avatar_3d();
                    }
                }
                Msg::AvatarAssetMesh(id, r) => {
                    if !logged_in {
                        continue;
                    }
                    match r {
                        Ok(mesh) => {
                            // Decoded off the UI thread: showing it is a visibility flip on
                            // this very frame.
                            let asset_id = mesh.asset_id;
                            self.avatar_3d.overlays.insert(asset_id, mesh);
                            self.avatar_3d.scene.mesh_ready(asset_id);
                        }
                        Err(_) => {
                            // No mesh of its own (or no preview yet). The item still shows
                            // with the next composite render; it is never asked for again,
                            // so a failing item cannot spin.
                            self.avatar_3d.scene.mesh_unavailable(id);
                        }
                    }
                    self.ctx.request_repaint();
                }
                Msg::AvatarAssetTextures(id, r) => {
                    if !logged_in {
                        continue;
                    }
                    let hashes = r.unwrap_or_default();
                    if !hashes.is_empty() {
                        self.avatar_3d.asset_textures.insert(id, hashes);
                        self.refresh_material_owners();
                        self.ctx.request_repaint();
                    }
                }
                Msg::AuthSession(r) => {
                    if !logged_in {
                        continue;
                    }
                    self.auth_sync_started = None;
                    self.last_auth_sync = Some(Instant::now());
                    match r {
                        Ok((mut profile, mut friends)) => {
                            let profile_id = profile.user.id;
                            self.status.clear();
                            if let Some(prev) = &self.me {
                                if profile.user.headshot.trim().is_empty() {
                                    // A blank reply is not an avatar change: keep the face
                                    // that is already on screen.
                                    profile.user.headshot = prev.user.headshot.clone();
                                } else if prev.user.headshot != profile.user.headshot
                                    && !prev.user.headshot.is_empty()
                                {
                                    if crate::thumb_pipeline::same_image(
                                        &prev.user.headshot,
                                        &profile.user.headshot,
                                    ) {
                                        // The same avatar behind a rotated CDN signature:
                                        // keep the URL whose texture is already uploaded,
                                        // so the profile picture never blinks to grey.
                                        profile.user.headshot = prev.user.headshot.clone();
                                    } else {
                                        // A genuinely new avatar: the old texture keeps
                                        // painting through this alias until the new one is
                                        // uploaded, then swaps on one frame.
                                        self.record_thumb_alias(
                                            &profile.user.headshot,
                                            &prev.user.headshot,
                                        );
                                        self.ctx.forget_image(&prev.user.headshot);
                                    }
                                }
                            }
                            let prev_shots: HashMap<u64, String> = self
                                .friends
                                .iter()
                                .map(|u| (u.id, u.headshot.clone()))
                                .collect();
                            for f in &mut friends {
                                if let Some(old) = prev_shots.get(&f.id) {
                                    if f.headshot.trim().is_empty() {
                                        f.headshot = old.clone();
                                    } else if old != &f.headshot && !old.is_empty() {
                                        if crate::thumb_pipeline::same_image(old, &f.headshot) {
                                            // Same picture, new signature: keep the loaded
                                            // URL so the Friends strip stays bright.
                                            f.headshot = old.clone();
                                        } else {
                                            self.record_thumb_alias(&f.headshot, old);
                                            self.ctx.forget_image(old);
                                        }
                                    }
                                }
                            }
                            self.record_active_account(&profile);
                            self.me = Some(profile);
                            self.me_err = None;
                            crate::api::save_friends_cache(&friends);
                            self.friends = friends;
                            self.friends_err = None;
                            let mut shots: Vec<String> =
                                self.friends.iter().map(|u| u.headshot.clone()).collect();
                            if let Some(me) = &self.me {
                                shots.push(me.user.headshot.clone());
                            }
                            self.request_user_thumbs(shots);
                            self.sync_tray_state();
                            if self.known_friend_requests.is_none()
                                && !self.social_loading.contains(&SocialTab::Requests)
                            {
                                self.last_requests_poll = Some(Instant::now());
                                self.load_social_tab(SocialTab::Requests, false);
                            }
                            if matches!(self.page, Page::Avatar) {
                                self.ensure_avatar_loaded();
                            }
                            if matches!(self.page, Page::Profile) {
                                // Show this account's cached profile straight away while
                                // the fresh copy loads in the background.
                                if let Some(cached) = self.profile_cache.get(profile_id) {
                                    self.my_profile = Some(cached);
                                }
                                self.my_profile_loading = false;
                                self.ensure_my_profile_loaded();
                            }
                        }
                        Err(e) => {
                            if e.contains("Session expired")
                                || e.contains("401")
                                || e.contains("403")
                            {
                                self.sign_out();
                                self.status =
                                    format!("Session expired — please sign in again ({e})");
                            } else if self.me.is_none() {
                                self.me_err = Some(e.clone());
                                self.status = e;
                            }
                        }
                    }
                }
                Msg::QuickLoginCreated { code, qr_bytes } => {
                    if let Some(ql) = &mut self.quick_login {
                        ql.qr_uri = format!("bytes://ql_qr_{code}.png");
                        ql.code = code;
                        ql.qr_bytes = qr_bytes;
                        ql.status_text =
                            "Waiting for you to enter this code in Roblox...".to_string();
                    }
                }
                Msg::QuickLoginStatus {
                    code,
                    status,
                    account,
                } => {
                    if let Some(ql) = &mut self.quick_login {
                        if ql.code == code {
                            ql.status_text = match (status.as_str(), account) {
                                ("UserLinked", Some(acc)) => {
                                    format!("Linked to {acc}! Confirm on your device to finish...")
                                }
                                ("UserLinked", None) => {
                                    "Code linked! Confirm on your device to finish...".to_string()
                                }
                                _ => "Waiting for you to enter this code in Roblox...".to_string(),
                            };
                        }
                    }
                }
                Msg::QuickLoginDone(r) => match r {
                    Ok(cookie) => {
                        self.cancel_quick_login();
                        self.reset_session_caches();
                        if let Err(e) = save_cookie(&cookie) {
                            self.status = format!("Signed in, but could not save session: {e}");
                        } else {
                            self.status = "Signed in! Loading your Roblox profile...".to_string();
                        }
                        self.cookie = Some(cookie);
                        self.page = Page::Home;
                        self.back = Page::Home;
                        self.sync_sorts(true);
                        self.sync_saved(true);
                        self.sync_auth_session(true);
                        self.sync_discord_presence();
                    }
                    Err(e) => {
                        if let Some(ql) = &mut self.quick_login {
                            ql.error = Some(e);
                            ql.status_text.clear();
                        }
                    }
                },
                Msg::ServerLogoutDone(r) => {
                    if self.cookie.is_none() {
                        self.status = match r {
                            Ok(()) => "Signed out — session revoked on Roblox.".to_string(),
                            Err(_) => {
                                "Signed out locally (could not reach Roblox to revoke token)."
                                    .to_string()
                            }
                        };
                    }
                }
                Msg::LaunchResult(r) => {
                    if r.is_err() {
                        self.pending_discord_launch = None;
                        if self.active_roblox_place_id.is_none() {
                            self.active_roblox_started_at = None;
                        }
                        self.sync_discord_presence();
                    }
                    if r.is_ok() {
                        // Start the overlays with the game itself instead of waiting for the
                        // watchdog to notice the session.
                        self.maybe_show_game_overlay();
                    }
                    // A launched game moves the launcher into the menu bar. On macOS that
                    // is not a preference: the window is not where the player is looking,
                    // and the tray, the overlay and the settings stay live behind it.
                    #[cfg(target_os = "macos")]
                    if r.is_ok() {
                        self.tuck_into_menu_bar();
                    }
                    // Windows keeps its own two tray preferences.
                    #[cfg(not(target_os = "macos"))]
                    if r.is_ok() && self.settings.close_launcher_during_game {
                        // Take only the window away: CREBLOX itself keeps running so the
                        // tray icon, the overlays and the settings stay available while the
                        // game is on (and it never looks like CREBLOX "quit").
                        self.tuck_into_menu_bar();
                    } else if r.is_ok() && self.settings.minimize_on_game_launch {
                        self.ctx
                            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    self.status = match r {
                        Ok(s) => s,
                        Err(e) => format!("Launch error: {e}"),
                    };
                }
                Msg::RobloxServerUpdated(info) => {
                    if self.server_info != info {
                        if let Some(i) = &info {
                            let ip = i.ip.clone();
                            if !self.server_locations.contains_key(&ip)
                                && self.server_location_pending.insert(ip.clone())
                            {
                                self.spawn(move || {
                                    let loc = crate::api::lookup_server_location(&ip);
                                    Msg::ServerLocationResolved(ip, loc)
                                });
                            }
                        }
                        self.server_info = info;
                        // Even without a server (Roblox menu, log not written yet) the
                        // overlay helper stays alive while Roblox runs; it hides itself
                        // through `game_active` instead of being torn down here.
                        self.maybe_show_game_overlay();
                        self.sync_tray_state();
                    }
                }
                Msg::ServerLocationResolved(ip, loc) => {
                    self.server_location_pending.remove(&ip);
                    let text = loc.unwrap_or_else(|| "Unknown location".to_string());
                    self.server_locations.insert(ip.clone(), text.clone());
                    if self.server_info.as_ref().is_some_and(|s| s.ip == ip) {
                        self.maybe_show_game_overlay();
                        self.sync_tray_state();
                        self.push_toast(
                            NotificationSource::Creblox,
                            ToastKind::Success,
                            "Connected to server",
                            text,
                            None,
                            None,
                            None,
                            5.0,
                            true,
                        );
                    }
                }
                Msg::RobloxAppClosed => {
                    self.finish_playtime_session();
                    let was_playing = self.active_roblox_place_id.is_some();
                    self.active_roblox_place_id = None;
                    self.active_roblox_started_at = None;
                    self.pending_discord_launch = None;
                    self.sync_discord_presence();
                    self.party_sync_presence();
                    if self.status.contains("Launching")
                        || self.status.contains("Joining")
                        || self.status.contains("Getting launch ticket")
                    {
                        self.status = "Closed Roblox app after session.".to_string();
                    }
                    // The launcher always comes back once Roblox is gone - whether the
                    // window was closed, minimized or just left behind the game.
                    let _ = was_playing;
                    self.return_to_launcher();
                    if logged_in {
                        self.sync_saved(true);
                        self.sync_auth_session(true);
                    }
                }
                Msg::RobloxPriorityFailed { priority, error } => {
                    let line = format!(
                        "Roblox priority was not changed to {}: {error}",
                        priority.label()
                    );
                    self.status = line.clone();
                    self.push_toast(
                        NotificationSource::Creblox,
                        ToastKind::Error,
                        "Roblox priority not changed",
                        line,
                        None,
                        None,
                        None,
                        6.0,
                        true,
                    );
                }
                Msg::ShortcutIconPicked(path) => {
                    if let Some(path) = path {
                        self.extras.shortcut_icon = path;
                        self.extras.status = "Shortcut icon selected.".to_string();
                    }
                }
                Msg::ShortcutFolderPicked(path) => {
                    if let Some(path) = path {
                        self.extras.shortcut_folder = path;
                        self.extras.status = "Shortcut folder selected.".to_string();
                    }
                }
                Msg::ShortcutCreated(result) => match result {
                    Ok(path) => {
                        self.extras.status = format!("Created {}.", path.display());
                        self.push_toast(
                            NotificationSource::Creblox,
                            ToastKind::Success,
                            "Shortcut created",
                            path.display().to_string(),
                            None,
                            None,
                            None,
                            5.0,
                            true,
                        );
                    }
                    Err(error) => {
                        self.extras.status = error.clone();
                        self.push_toast(
                            NotificationSource::Creblox,
                            ToastKind::Error,
                            "Shortcut not created",
                            error,
                            None,
                            None,
                            None,
                            6.0,
                            true,
                        );
                    }
                },
                Msg::ProxyPickedFile(path) => {
                    if let Some(path) = path {
                        self.assets.rule_path = path;
                        self.assets.rule_error = None;
                    }
                }
                Msg::StrapPicked(path) => match path {
                    Some(path) => {
                        self.extras.strap_busy = true;
                        self.extras.strap_error = None;
                        self.extras.strap_plan = None;
                        self.spawn(move || {
                            Msg::StrapScanned(crate::strap_import::scan(
                                std::path::Path::new(&path),
                            ))
                        });
                    }
                    None => self.extras.strap_busy = false,
                },
                Msg::StrapScanned(result) => {
                    self.extras.strap_busy = false;
                    match result {
                        Ok(plan) => {
                            self.extras.strap_plan = Some(plan);
                            self.extras.strap_error = None;
                        }
                        Err(error) => {
                            self.extras.strap_plan = None;
                            self.extras.strap_error = Some(error);
                        }
                    }
                }
                Msg::ProxyStatus(status) => {
                    self.assets.proxy = Some(*status);
                    self.assets.proxy_busy = false;
                    self.assets.proxy_loaded_at = Some(Instant::now());
                    self.flush_pending_proxy_action();
                }
                Msg::ProxyActionDone(label, result) => {
                    self.assets.proxy_busy = false;
                    self.assets.proxy_loaded_at = None;
                    match result {
                        Ok(message) => {
                            self.assets.proxy_error = None;
                            self.assets.proxy_result = Some(message.clone());
                            self.status = message;
                        }
                        Err(error) => {
                            self.assets.proxy_error = Some(error.clone());
                            self.status = format!("Asset proxy: {error}");
                        }
                    }
                    let _ = label;
                    if self.assets.pending_proxy_action.is_some() {
                        self.flush_pending_proxy_action();
                    } else {
                        self.refresh_proxy_status(true);
                    }
                }
                Msg::Diagnostics => {
                    self.assets.proxy_busy = false;
                    self.assets.proxy_loaded_at = None;
                    self.assets.proxy_result = Some(
                        "Diagnostics copied to the clipboard (addresses redacted).".to_string(),
                    );
                }
                Msg::BundleSnapshot(result) => {
                    self.assets.busy = false;
                    match result {
                        Ok(snapshot) => {
                            self.assets.snapshot = Some(snapshot);
                            self.assets.error = None;
                        }
                        Err(error) => self.assets.error = Some(error),
                    }
                }
                Msg::BundleActionDone(action, result) => {
                    self.assets.busy = false;
                    match result {
                        Ok(outcome) => {
                            if let Some(snapshot) = outcome.snapshot {
                                self.assets.snapshot = Some(snapshot);
                            }
                            self.status = outcome.message.clone();
                            if outcome.success
                                && action == crate::roblox_bundle::BundleAction::Restore
                            {
                                // The restore put the original CA files back. Clear the switch so
                                // the next status check cannot silently re-add them.
                                self.settings.proxy_ca_in_bundle = false;
                                crate::auth::save_settings(&self.settings);
                                self.refresh_proxy_status(true);
                            }
                            if outcome.success {
                                self.assets.error = None;
                                self.push_toast(
                                    NotificationSource::Creblox,
                                    ToastKind::Success,
                                    action.label(),
                                    outcome.message,
                                    None,
                                    None,
                                    None,
                                    5.0,
                                    true,
                                );
                            } else {
                                self.assets.error = Some(outcome.message.clone());
                                self.push_toast(
                                    NotificationSource::Creblox,
                                    ToastKind::Error,
                                    action.label(),
                                    outcome.message,
                                    None,
                                    None,
                                    None,
                                    7.0,
                                    true,
                                );
                            }
                        }
                        Err(error) => {
                            self.assets.error = Some(error.clone());
                            self.push_toast(
                                NotificationSource::Creblox,
                                ToastKind::Error,
                                action.label(),
                                error,
                                None,
                                None,
                                None,
                                7.0,
                                true,
                            );
                        }
                    }
                }
                Msg::RobloxProcesses(running) => {
                    if self.roblox_running != running {
                        self.roblox_running = running;
                        crate::auth::log(&format!(
                            "watcher: Roblox processes {}",
                            if running { "present" } else { "gone" }
                        ));
                        self.maybe_show_game_overlay();
                        self.sync_tray_state();
                    }
                    // Roblox going away ends the session: bring the launcher back so the
                    // player never has to find "Open CREBLOX" in the menu bar afterwards.
                    // Only an actual session counts - the watcher reports "no processes"
                    // once at startup too, and that must not undo a start-in-tray choice.
                    if !running
                        && (self.active_roblox_place_id.is_some()
                            || self.lifecycle.hidden_to_tray())
                    {
                        self.return_to_launcher();
                    }
                }
                Msg::RobloxSessionUpdated(place_opt) => {
                    if self.active_roblox_place_id != place_opt {
                        match place_opt {
                            Some(pid) => {
                                let matching_pending = self
                                    .pending_discord_launch
                                    .as_ref()
                                    .is_some_and(|(p, _, _)| *p == pid);
                                if let Some((p, Some(g), _)) = self.pending_discord_launch.take() {
                                    if p == pid {
                                        let icon = self.icon.get(&g.universe_id).cloned();
                                        self.discord_resolved_games.entry(pid).or_insert((g, icon));
                                    }
                                }
                                self.active_roblox_place_id = Some(pid);
                                crate::auth::log(&format!("session: joined place {pid}"));
                                // `Playing` is the moment "in a game" becomes true: tuck the
                                // window away before the player looks for it behind the game.
                                #[cfg(target_os = "macos")]
                                self.tuck_into_menu_bar();
                                // The party sees "Launching" until the log watcher knows the
                                // place; this is the moment the dot turns into "In game".
                                self.party_sync_presence();
                                // Overlays come up for every session, even when the server
                                // IP is never resolved (the old code only started them on a
                                // server update, so they could silently never appear).
                                self.maybe_show_game_overlay();
                                if self.playtime_session.map(|(p, _)| p) != Some(pid) {
                                    self.playtime_session = Some((pid, Instant::now()));
                                }
                                if !matching_pending || self.active_roblox_started_at.is_none() {
                                    self.active_roblox_started_at = Some(now_unix_ms() / 1000);
                                }
                            }
                            None => {
                                // The game session ended (player pressed Leave / closed Roblox).
                                self.finish_playtime_session();
                                self.active_roblox_place_id = None;
                                self.active_roblox_started_at = None;
                                // Keep the overlay helper but hide it: re-joining from the
                                // Roblox menu must not need a process respawn.
                                self.maybe_show_game_overlay();
                                self.return_to_launcher();
                            }
                        }
                        self.sync_discord_presence();
                    }
                }
                Msg::DiscordGameResolved(pid, resolved) => {
                    self.discord_resolving_places.remove(&pid);
                    if let Some((g, icon_url)) = resolved {
                        self.request_thumbs(vec![g.universe_id]);
                        self.discord_resolved_games.insert(pid, (g, icon_url));
                        self.sync_discord_presence();
                    }
                }
                Msg::RobloxKilled(closed) => {
                    self.status = if closed == 0 {
                        "No running Roblox process to close".to_string()
                    } else {
                        format!("Closed {closed} Roblox process(es)")
                    };
                    self.sync_tray_state();
                }
                Msg::ServerHopAvailability => self.sync_tray_state(),
                Msg::MatchmakerDone(result) => {
                    self.matchmaker_running = false;
                    match result {
                        Ok(picked) => {
                            // The join launched a client: keep the watcher's brisk cadence so
                            // the overlay picks the new session up quickly.
                            self.last_roblox_launch_ms
                                .store(now_unix_ms(), Ordering::Relaxed);
                            let line = picked.line();
                            self.status = line.clone();
                            self.push_toast(
                                NotificationSource::Creblox,
                                ToastKind::Success,
                                "Matchmaker",
                                line,
                                None,
                                None,
                                None,
                                6.0,
                                true,
                            );
                        }
                        Err(line) => {
                            // The normal launch was already made, so this is a notice, not an
                            // error the user has to act on.
                            self.status = line.clone();
                            self.push_toast(
                                NotificationSource::Creblox,
                                ToastKind::Success,
                                "Matchmaker",
                                line,
                                None,
                                None,
                                None,
                                7.0,
                                true,
                            );
                        }
                    }
                }
                Msg::ServerHopDone(mode, result) => match result {
                    Ok(outcome) => {
                        // A hop launches a fresh client, so the watcher keeps its brisk
                        // polling cadence for the next few seconds.
                        self.last_roblox_launch_ms
                            .store(now_unix_ms(), Ordering::Relaxed);
                        self.status = outcome.line.clone();
                        crate::auth::log(&format!("hop: {} finished", mode.label()));
                        self.push_toast(
                            NotificationSource::Creblox,
                            ToastKind::Success,
                            "Server Hop",
                            outcome.line.clone(),
                            None,
                            None,
                            None,
                            6.0,
                            true,
                        );
                        // Host and guests hop together: the server just joined is broadcast
                        // to everyone else, who follow with their own client.
                        if self.party_coordinates_launch() {
                            let by = self.me.as_ref().map(|p| p.user.id).unwrap_or(0);
                            let universe_id = crate::server_hop::context()
                                .map(|c| c.universe_id)
                                .unwrap_or(0);
                            self.party.broadcast_launch(crate::party::PartyLaunch {
                                place_id: outcome.place_id,
                                job_id: outcome.job_id.clone(),
                                universe_id,
                                game_name: String::new(),
                                by,
                            });
                            self.party.set_status(
                                crate::party::PartyStatus::InGame,
                                Some(outcome.place_id),
                                Some(outcome.job_id.clone()),
                            );
                        }
                    }
                    Err(e) => {
                        // The old game was left alone (or the launcher came back), so this
                        // is a message, not a state to recover from.
                        self.status = format!("Server Hop failed: {e}");
                        self.push_toast(
                            NotificationSource::Creblox,
                            ToastKind::Error,
                            "Server Hop",
                            e,
                            None,
                            None,
                            None,
                            7.5,
                            true,
                        );
                    }
                },
                Msg::Party(ev) => match ev {
                    crate::party::PartyEvent::Snapshot(snapshot) => {
                        let joined = self
                            .party_state
                            .as_ref()
                            .map(|p| p.code == snapshot.code)
                            .unwrap_or(false);
                        if !joined {
                            self.status = format!("In party {}", snapshot.code);
                        }
                        self.party_error = None;
                        self.party_state = Some(snapshot);
                        // A fresh snapshot is the natural moment to say where we are, and
                        // the only thing that can change a member tile.
                        self.party_sync_presence();
                        self.sync_party_hud();
                        self.sync_discord_presence();
                    }
                    crate::party::PartyEvent::Launch(launch) => self.party_follow_launch(launch),
                    crate::party::PartyEvent::Notice(message) => {
                        self.status = message.clone();
                        self.party_error = Some(message);
                    }
                    crate::party::PartyEvent::Left(reason) => {
                        self.party_state = None;
                        // Leaving drops every tile (and the cached headshots with them).
                        self.sync_party_hud();
                        self.party_presence = None;
                        self.party_full = None;
                        self.party_hop_from = None;
                        self.status = reason;
                    }
                    crate::party::PartyEvent::HopRequest(user) => {
                        self.party_hop_from = self
                            .party_state
                            .as_ref()
                            .and_then(|p| p.members.iter().find(|m| m.user.id == user))
                            .map(|m| m.user.name.clone());
                        self.status =
                            "A member cannot join: the party's server is full".to_string();
                    }
                },
                Msg::PartySlotCheck(seq, launch, state) if seq == self.party_follow_seq => {
                    match state {
                        crate::party_server::SlotState::Room
                        | crate::party_server::SlotState::Unknown => self.party_launch_now(launch),
                        crate::party_server::SlotState::Full { free_slots } => {
                            self.status = state.message();
                            self.party_full = Some((launch, free_slots));
                        }
                    }
                }
                // A launch that has since been replaced: its answer is stale.
                Msg::PartySlotCheck(..) => {}
                Msg::PartyHostLaunch {
                    place_id,
                    universe_id,
                    game_name,
                    result,
                } => match result {
                    Ok(server) => {
                        crate::auth::log(&format!(
                            "party: host launch place {} -> {} ({} free, {} of {})",
                            place_id, server.job_id, server.free_slots, server.playing, server.max_players
                        ));
                        self.party_error = None;
                        self.party_start_launch(crate::party::PartyLaunch {
                            place_id,
                            job_id: server.job_id,
                            universe_id,
                            game_name,
                            by: self.me.as_ref().map(|me| me.user.id).unwrap_or(0),
                        });
                    }
                    Err(error) => {
                        // Nothing was launched: the host keeps the party and can retry.
                        let message = error.message();
                        crate::auth::log(&format!("party: no server for the party: {message}"));
                        self.status = message.clone();
                        self.party_error = Some(message);
                    }
                },
                Msg::TrayAction(ev) => {
                    // A HUD switch click was applied to `settings.json` and to the live HUD by
                    // the tray dispatcher (`apply_hud_action`), which needs no window: the
                    // launcher is hidden for the whole game. This arm only adopts what was
                    // saved, so a replayed copy of a click - the queue is drained when the
                    // window comes back - changes nothing and must not be logged or acted on
                    // a second time. That replay is what printed `tray: ToggleCrosshair`
                    // twice at the moment the launcher unhid.
                    let replay = match &ev {
                        TrayEvent::ToggleServerOverlay
                        | TrayEvent::ToggleStatsOverlay
                        | TrayEvent::ToggleCrosshair
                        | TrayEvent::TogglePartyOverlay => !self.adopt_saved_hud(),
                        _ => false,
                    };
                    if !replay {
                        crate::auth::log(&format!("tray: {ev:?}"));
                    }
                    match ev {
                        TrayEvent::ShowAndFocus => self.restore_from_tray(),
                        TrayEvent::HideToTray => {
                            let ctx = self.ctx.clone();
                            self.hide_to_tray(&ctx, false);
                        }
                        TrayEvent::OpenHome
                        | TrayEvent::OpenProfile
                        | TrayEvent::OpenAvatar
                        | TrayEvent::OpenNotifications
                        | TrayEvent::OpenSettings
                        | TrayEvent::OpenFastFlags => {
                            self.restore_from_tray();
                            if self.cookie.is_some() {
                                self.page = match ev {
                                    TrayEvent::OpenHome => Page::Home,
                                    TrayEvent::OpenProfile => Page::Profile,
                                    TrayEvent::OpenAvatar => Page::Avatar,
                                    TrayEvent::OpenNotifications => Page::Notifications,
                                    _ => Page::Settings,
                                };
                                self.sync_discord_presence();
                            }
                            self.sync_tray_state();
                        }
                        TrayEvent::ToggleServerOverlay
                        | TrayEvent::ToggleStatsOverlay
                        | TrayEvent::ToggleCrosshair
                        | TrayEvent::TogglePartyOverlay => {
                            // `adopt_saved_hud` above already read the value the dispatcher
                            // saved; only the window's own copies need refreshing, and only
                            // for the click itself - never for its replayed copy.
                            if !replay {
                                self.maybe_show_game_overlay();
                                self.sync_tray_state();
                            }
                        }
                        TrayEvent::EditOverlayPosition => {
                            // The overlay process owns the pointer and the launcher owns
                            // settings.json, so the answer comes back as one small file
                            // (polled below) instead of two processes writing one config.
                            self.start_overlay_edit();
                        }
                        TrayEvent::CopyJobId => {
                            if let Some(info) = self.server_info.clone() {
                                if !info.job_id.is_empty() {
                                    self.ctx.copy_text(info.job_id.clone());
                                    self.status = format!("Copied Job ID {}", info.job_id);
                                }
                            }
                        }
                        TrayEvent::ServerHop(mode) => self.hop_to_server(mode),
                        TrayEvent::CloseRoblox => {
                            // Deliberately the same call Settings uses, so the tray cannot
                            // close a different set of processes than the UI would - but off
                            // the UI thread: it shells out to kill per process, and a menu
                            // click must never stall the window while that runs.
                            self.status = "Closing Roblox…".to_string();
                            self.roblox_running = false;
                            self.sync_tray_state();
                            let tx = self.tx.clone();
                            let ctx = self.ctx.clone();
                            std::thread::spawn(move || {
                                let closed = crate::roblox_process::kill_all_roblox_processes();
                                let _ = tx.send(Msg::RobloxKilled(closed));
                                ctx.request_repaint();
                            });
                        }
                        TrayEvent::SwitchAccountSlot(slot) => {
                            // The menu only knows slot indexes; the account list lives here,
                            // so a stale menu can never switch to a deleted account.
                            if let Some(account) = self.saved_accounts.get(slot) {
                                let user_id = account.id;
                                self.switch_account(user_id);
                                self.sync_tray_state();
                            }
                        }
                        TrayEvent::ApplyQualityPreset => {
                            // The same calls the Settings buttons make, so the menu cannot
                            // leave FastFlags in a state the UI does not show.
                            self.fastflags.apply_quality_preset();
                            let _ = save_fastflags(&self.fastflags);
                            let _ = crate::fastflags::sync_saved_fastflags_before_launch();
                            self.status = "Applied the Quality FastFlags preset".to_string();
                            self.sync_tray_state();
                        }
                        TrayEvent::ApplyCompetitivePreset => {
                            self.fastflags.apply_competitive_preset();
                            let _ = save_fastflags(&self.fastflags);
                            let _ = crate::fastflags::sync_saved_fastflags_before_launch();
                            self.status = "Applied the Max FPS FastFlags preset".to_string();
                            self.sync_tray_state();
                        }
                        TrayEvent::ToggleDiscordRpc => {
                            self.settings.discord_rpc_enabled = !self.settings.discord_rpc_enabled;
                            crate::auth::save_settings(&self.settings);
                            self.sync_discord_presence();
                            self.sync_tray_state();
                        }
                        TrayEvent::CheckUpdates => {
                            self.restore_from_tray();
                            self.check_app_updates(true);
                            self.sync_tray_state();
                        }
                        TrayEvent::QuitApp => self.quit_app(),
                    }
                }
                Msg::RobloxBackgroundDetected { pid, is_playing } => {
                    if !is_playing
                        && !self.settings.auto_close_roblox
                        && self.notified_kill_pids.insert(pid)
                        && self
                            .last_autokill_toast
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
                    {
                        self.last_autokill_toast = Some(Instant::now());
                        self.push_toast(
                            NotificationSource::Process,
                            ToastKind::Error,
                            "Roblox Running in Background",
                            format!(
                                "{} (PID {pid}) is open in the background.",
                                crate::platform::player_label()
                            ),
                            None,
                            Some(("Kill Process".to_string(), ToastAction::KillRoblox)),
                            None,
                            7.5,
                            true,
                        );
                    }
                }
                Msg::RobloxBackgroundKilled { pid } => {
                    self.status = format!("Closed background Roblox process (PID {pid}).");
                    if self.notified_kill_pids.insert(pid)
                        && self
                            .last_autokill_toast
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
                    {
                        self.last_autokill_toast = Some(Instant::now());
                        self.push_toast(
                            NotificationSource::Process,
                            ToastKind::Success,
                            "Closed Background Roblox",
                            format!("Terminated lingering Roblox process (PID {pid})."),
                            None,
                            None,
                            None,
                            5.0,
                            true,
                        );
                    }
                }
                Msg::UpdateCheckResult(manual, res) => match res {
                    Ok(Some((ver, upload))) => {
                        self.roblox_update_available = Some((ver.clone(), upload.clone()));
                        if manual {
                            self.status = format!("Roblox update available: v{ver}");
                        }
                        if self.seen_notifications.update_uploads.insert(upload) {
                            save_seen_notifications(&self.seen_notifications);
                            self.push_toast(
                                NotificationSource::RobloxApi,
                                ToastKind::UpdateAvailable,
                                "Roblox Update Available",
                                format!(
                                    "Version {ver} is live and newer than your installed Roblox build."
                                ),
                                None,
                                Some((
                                    "Download Update".to_string(),
                                    ToastAction::OpenUrl(
                                        "https://www.roblox.com/download/client".to_string(),
                                    ),
                                )),
                                None,
                                10.0,
                                true,
                            );
                        }
                    }
                    Ok(None) => {
                        self.roblox_update_available = None;
                        if manual {
                            self.status = "Roblox Player is up to date.".to_string();
                        }
                    }
                    Err(e) => {
                        if manual {
                            self.status = format!("Update check failed: {e}");
                        }
                    }
                },
                Msg::AppUpdateCheckResult(manual, not_modified, res) => {
                    self.app_update_checking = false;
                    self.auto_updater.finish_check();
                    if not_modified {
                        // GitHub confirmed the ETag: the release the card already shows is
                        // still the latest one. Never clear a deferred install here.
                    } else {
                        match res {
                        Ok(Some(release)) => {
                            let ver = release.version.clone();
                            let key = format!("creblox:{}", release.tag_name);
                            let cached =
                                crate::updater::cached_update_zip(&release.version);
                            // A brand-new release can be listed for a few minutes before the
                            // prebuilt asset finishes uploading. Wait for it instead of
                            // downloading the source overlay and starting a local cargo build.
                            // A cached prebuilt app is already the fast path and is never
                            // delayed; a cached source overlay still waits.
                            let waiting = crate::updater::waits_for_prebuilt(&release)
                                && !crate::updater::cached_update_is_prebuilt(&release.version);
                            self.app_update_available = Some(release.clone());
                            // A prebuilt app download is cached beside the source overlay;
                            // either one is an update this build can install.
                            self.app_update_zip = cached;
                            if waiting {
                                self.begin_prebuilt_wait();
                            } else {
                                self.clear_prebuilt_wait();
                                self.app_update_status = Some(format!("Update available: v{ver}"));
                            }
                            // Automatic updates: install at once when the player is in the
                            // lobby, or remember the tag and install when the match ends.
                            let decision = if waiting {
                                crate::auto_update::Decision::Skip
                            } else if self.settings.auto_update {
                                self.auto_updater.on_release(
                                    &release.tag_name,
                                    self.in_active_game(),
                                )
                            } else {
                                crate::auto_update::Decision::Skip
                            };
                            if decision == crate::auto_update::Decision::Defer {
                                self.app_update_status = Some(format!(
                                    "v{ver} will install when your match ends."
                                ));
                            }
                            if decision == crate::auto_update::Decision::Install
                                && !self.in_active_game()
                            {
                                if self.app_update_zip.is_some() {
                                    self.install_app_update();
                                } else if crate::updater::has_update_zip(&release) {
                                    self.start_auto_update_download();
                                }
                            }
                            if !waiting
                                && decision != crate::auto_update::Decision::Defer
                                && self.settings.auto_download_updates
                                && crate::updater::has_update_zip(&release)
                                && self.app_update_zip.is_none()
                            {
                                self.start_app_update_download(false);
                            }
                            if manual && !waiting && !self.app_update_downloading {
                                self.status = format!("Update v{ver} is available!");
                            }
                            if !waiting && self.seen_notifications.update_uploads.insert(key) {
                                save_seen_notifications(&self.seen_notifications);
                                self.push_toast(
                                    NotificationSource::Creblox,
                                    ToastKind::UpdateAvailable,
                                    format!("Update v{ver} Available"),
                                    if release.notes.is_empty() {
                                        "New update ready. Click below to update inside Settings."
                                            .to_string()
                                    } else {
                                        release
                                            .notes
                                            .lines()
                                            .find(|l| !l.trim().is_empty())
                                            .unwrap_or("New update ready.")
                                            .trim()
                                            .chars()
                                            .take(90)
                                            .collect()
                                    },
                                    None,
                                    Some((
                                        "Update in Settings".to_string(),
                                        ToastAction::OpenSettings,
                                    )),
                                    None,
                                    10.0,
                                    true,
                                );
                            }
                        }
                        Ok(None) => {
                            self.app_update_available = None;
                            self.app_update_zip = None;
                            self.clear_prebuilt_wait();
                            if manual {
                                let msg = format!(
                                    "You are on the latest version (v{}).",
                                    env!("CARGO_PKG_VERSION")
                                );
                                self.app_update_status = Some(msg.clone());
                                self.status = msg;
                            } else {
                                self.app_update_status =
                                    Some(format!("Up to date (v{})", env!("CARGO_PKG_VERSION")));
                            }
                        }
                        Err(e) => {
                            self.app_update_error = if manual { Some(e.clone()) } else { None };
                            if manual {
                                self.app_update_status = None;
                                self.status = format!("Update check failed: {e}");
                            }
                        }
                        }
                    }
                }
                Msg::AppUpdateDownloaded(ver, res) => {
                    self.app_update_downloading = false;
                    self.app_update_progress = None;
                    match res {
                        Ok(path) => {
                            let auto = self.auto_update_download;
                            self.auto_update_download = false;
                            self.clear_prebuilt_wait();
                            if matches!(&self.app_update_available, Some(r) if r.version == ver) {
                                self.app_update_zip = Some(path);
                                if auto {
                                    self.status = format!("v{ver} downloaded — installing...");
                                } else {
                                    self.app_update_status =
                                        Some(format!("v{ver} downloaded — ready to install."));
                                    self.status =
                                        format!("v{ver} downloaded — click Install & Restart.");
                                }
                            }
                            if auto {
                                // The installer starts on this same message: no confirmation.
                                if self.auto_updater.download_ready(self.in_active_game())
                                    == crate::auto_update::Decision::Defer
                                {
                                    let tag = self
                                        .app_update_available
                                        .as_ref()
                                        .map(|r| r.tag_name.clone());
                                    if let Some(tag) = tag {
                                        self.auto_updater.defer(&tag);
                                    }
                                    self.app_update_status = Some(format!(
                                        "v{ver} downloaded — installs when your match ends."
                                    ));
                                } else if self.app_update_zip.is_some() {
                                    self.install_app_update();
                                }
                            }
                        }
                        Err(e) => {
                            if self.auto_update_download {
                                self.auto_update_download = false;
                                let tag = self
                                    .app_update_available
                                    .as_ref()
                                    .map(|r| r.tag_name.clone())
                                    .unwrap_or_else(|| ver.clone());
                                self.auto_updater.on_failure(&tag);
                                self.auto_update_failed_note = Some(tag);
                            }
                            self.app_update_error = Some(e.clone());
                            self.app_update_status = None;
                            self.status = format!("Update download failed: {e}");
                        }
                    }
                }
                Msg::AppInstallDone(ver, res, log) => match res {
                    Ok(()) => {
                        self.auto_updater.restarting();
                        self.app_update_status =
                            Some(format!("Restarting CREBLOX v{ver}..."));
                        self.status = "Update installed - restarting CREBLOX...".to_string();
                        self.allow_close_exit = true;
                        self.tray.shutdown();
                        crate::startup_log::close_with_reason(
                            &self.ctx,
                            "app_update_restart",
                        );
                    }
                    Err(e) => {
                        // The automatic loop must not rebuild the same tag every 30 seconds.
                        // A newer tag is a different tag and is still tried normally.
                        if self.settings.auto_update {
                            let tag = self
                                .app_update_available
                                .as_ref()
                                .map(|r| r.tag_name.clone())
                                .unwrap_or_else(|| ver.clone());
                            self.auto_updater.on_failure(&tag);
                            self.auto_update_failed_note = Some(tag);
                        }
                        // Drop the progress state so the card returns to the release with its
                        // error and an Install button, rather than a bar that never finishes.
                        self.app_update_installing = false;
                        self.app_update_install = None;
                        self.app_update_error = Some(e.clone());
                        self.app_update_error_log = if log.is_empty() {
                            vec![e.clone()]
                        } else {
                            log
                        };
                        self.app_update_error_open = false;
                        self.app_update_status = None;
                        self.status = format!("Update failed: {e}");
                    }
                },
                Msg::AppPatchDone(ver, res) => {
                    self.app_update_downloading = false;
                    match res {
                        Ok((hotfix, staged)) => {
                            let mut note = None;
                            if let Some(hf) = hotfix {
                                let mut ff_changed = false;
                                for (k, v) in hf.fastflag_overrides {
                                    self.fastflags.custom_flags.insert(k, v);
                                    ff_changed = true;
                                }
                                if ff_changed {
                                    let _ = save_fastflags(&self.fastflags);
                                    let _ = sync_client_fastflags(
                                        &self.fastflags,
                                        self.settings.target_fps,
                                        &[],
                                    );
                                }
                                if let Some(auto_kill) = hf.auto_close_roblox {
                                    self.settings.auto_close_roblox = auto_kill;
                                    crate::auth::save_settings(&self.settings);
                                    self.auto_close_flag.store(auto_kill, Ordering::Relaxed);
                                }
                                note = hf.status_note;
                            }
                            if let Some(staged_path) = staged {
                                self.app_staged_patch = Some(staged_path);
                            }
                            self.app_patch_applied = Some(ver.clone());
                            let summary = note.unwrap_or_else(|| {
                                if self.app_staged_patch.is_some() {
                                    format!(
                                        "Patch v{ver} applied — no restart needed (finishes on exit)."
                                    )
                                } else {
                                    format!("Patch v{ver} applied live.")
                                }
                            });
                            self.app_update_status = Some(summary.clone());
                            self.status = summary;
                        }
                        Err(e) => {
                            self.app_update_error = Some(e.clone());
                            self.app_update_status = None;
                            self.status = format!("Patch failed: {e}");
                        }
                    }
                }
            }
        }
        if let Some((_, _, started)) = self.pending_discord_launch {
            if started.elapsed() >= Duration::from_secs(20) {
                self.pending_discord_launch = None;
                self.sync_discord_presence();
            }
        }
        self.enforce_image_ram_budget();
        had_messages
    }

    pub fn current_card_preview(&self) -> Option<CardPreview<'_>> {
        let uid = self.hovered_game_id?;
        let vid_opt = self.game_video_ids.get(&uid);
        let is_loading = match vid_opt {
            Some(Some(vid)) => !self.decoded_videos.contains_key(vid),
            None => self.video_id_requested.contains(&uid),
            Some(None) => false,
        };
        let tex = if let Some((active_uid, _, tex)) = &self.active_video_texture {
            if *active_uid == uid { Some(tex) } else { None }
        } else {
            None
        };
        Some(CardPreview {
            universe_id: uid,
            texture: tex,
            is_loading,
        })
    }

    /// Move a couple of the decoded avatar textures into the live set, once per frame.
    pub fn adopt_avatar_textures(&mut self) {
        let take = crate::scroll::adopt_budget(self.avatar_3d.pending_textures.len());
        if take == 0 {
            return;
        }
        self.avatar_3d
            .textures
            .extend(self.avatar_3d.pending_textures.drain(..take));
        if !self.avatar_3d.pending_textures.is_empty() {
            // Keep adopting even if nothing else is asking for frames.
            self.ctx.request_repaint();
        }
    }

    pub fn handle_game_hover(&mut self, hovered: Option<u64>, ctx: &egui::Context) {
        let now = Instant::now();
        // A fling sweeps cards under a resting pointer in a handful of frames, so "hovered"
        // means nothing until the page settles. Acting on it used to start a video-id lookup
        // (a background thread) plus a repaint timer per card that flew past; while the page
        // is moving, nothing counts as hovered and the preview loop stays off.
        let hovered = if self.fast_scroll { None } else { hovered };
        if hovered != self.hovered_game_id {
            self.hovered_game_id = hovered;
            self.hover_start = hovered.map(|_| now);
            self.hover_play_start = None;
            self.active_video_texture = None;
        }

        let Some(uid) = self.hovered_game_id else {
            return;
        };
        if !self.settings.video_previews {
            return;
        }

        // If video is already decoded in memory, start playing immediately!
        let has_cached_video = self
            .game_video_ids
            .get(&uid)
            .and_then(|opt| *opt)
            .map(|vid| self.decoded_videos.contains_key(&vid))
            .unwrap_or(false);

        if !has_cached_video {
            // Long enough that a card the pointer merely crosses on its way somewhere else
            // never starts a download; short enough that resting on a card feels immediate.
            let dwell_passed = self
                .hover_start
                .map(|t| now.duration_since(t).as_millis() >= 130)
                .unwrap_or(false);
            if !dwell_passed {
                ctx.request_repaint_after(Duration::from_millis(40));
                return;
            }
        }

        // 1. Resolve video_id if not yet known
        match self.game_video_ids.get(&uid) {
            None => {
                if !self.video_id_requested.contains(&uid) {
                    self.video_id_requested.insert(uid);
                    self.spawn(move || {
                        let vid = fetch_game_preview_video_id(uid);
                        Msg::GameVideoIdResolved(uid, vid)
                    });
                }
                ctx.request_repaint_after(Duration::from_millis(60));
            }
            Some(None) => {
                // Confirmed no video for this game
            }
            Some(Some(vid)) => {
                let vid = *vid;
                // 2. Fetch and decode if not in decoded_videos
                if let Some(video) = self.decoded_videos.get(&vid) {
                    if self.hover_play_start.is_none() {
                        self.hover_play_start = Some(now);
                    }
                    let elapsed_ms = self
                        .hover_play_start
                        .map(|t| t.elapsed().as_millis() as u64)
                        .unwrap_or(0);
                    if let Some(frame) = video.frame_at(elapsed_ms) {
                        let mut need_new_tex = false;
                        if let Some((cur_uid, cur_ts, tex)) = &mut self.active_video_texture {
                            if *cur_uid == uid {
                                if *cur_ts != frame.timestamp_ms {
                                    tex.set(frame.image.clone(), egui::TextureOptions::LINEAR);
                                    *cur_ts = frame.timestamp_ms;
                                }
                            } else {
                                need_new_tex = true;
                            }
                        } else {
                            need_new_tex = true;
                        }

                        if need_new_tex {
                            let tex_name = format!("preview_video_{vid}");
                            let tex = ctx.load_texture(
                                tex_name,
                                frame.image.clone(),
                                egui::TextureOptions::LINEAR,
                            );
                            self.active_video_texture = Some((uid, frame.timestamp_ms, tex));
                        }

                        // Schedule next frame redraw
                        ctx.request_repaint_after(Duration::from_millis(33));
                    }
                } else if !self.video_decode_requested.contains(&vid) {
                    self.video_decode_requested.insert(vid);
                    let cookie = self.cookie.clone();
                    self.spawn(move || {
                        let res = fetch_and_decode_preview_video(vid, 320, cookie.as_deref())
                            .map(Arc::new);
                        Msg::VideoPreviewLoaded(vid, res)
                    });
                    ctx.request_repaint_after(Duration::from_millis(60));
                } else {
                    ctx.request_repaint_after(Duration::from_millis(60));
                }
            }
        }
    }

    pub fn open_game_details(&mut self, g: Game) {
        if !matches!(self.page, Page::Game(_)) {
            self.back = self.page.clone();
        }
        let uid = g.universe_id;
        let cookie = self.cookie.clone();
        self.request_thumbs(vec![uid]);
        self.game_tab = GameTab::About;
        // Re-opening the game that is already on screen keeps its details (and the cached
        // hero image) drawn while the revalidation runs; only a different game starts empty.
        if self.game_extra.as_ref().is_none_or(|e| e.universe_id != uid) {
            self.game_extra = None;
        }
        self.game_media_idx = 0;
        self.game_passes_loading = false;
        self.game_passes_err = None;
        self.game_servers_loading = false;
        self.game_servers_err = None;
        self.server_sort = ServerSort::Default;
        self.server_exclude_full = false;
        // Reopening a game paints its last details immediately (including the server
        // list) and only revalidates once they are two minutes old.
        let cached = self.game_extra_cache.get(&uid).cloned();
        let fresh = cached
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(120));
        if let Some((ex, _)) = &cached {
            self.game_video_ids.insert(uid, ex.preview_video_id.clone());
            // Painting the cached gallery from our own textures means a later revalidation
            // can swap its pictures without going through egui's placeholder.
            self.game_extra = Some(ex.clone());
            self.request_shown_gallery_thumb();
            let pass_thumbs: Vec<String> =
                ex.passes.iter().map(|p| p.thumb.clone()).collect();
            self.request_pass_thumbs(pass_thumbs);
        }
        self.page = Page::Game(g);
        self.spawn(move || Msg::Details(games_by_universe(&[uid]).into_iter().next()));
        if !fresh {
            self.game_freshness.request();
            let cookie = cookie.clone();
            self.spawn(move || {
                Msg::GameExtraLoaded(Box::new(fetch_game_extra(uid, cookie.as_deref())))
            });
        }
    }

    pub fn load_game_passes(&mut self, universe_id: u64) {
        if self.game_passes_loading {
            return;
        }
        let cookie = self.cookie.clone();
        self.game_passes_loading = true;
        self.game_passes_err = None;
        self.spawn(move || {
            Msg::GamePassesLoaded(
                universe_id,
                fetch_game_passes(universe_id, cookie.as_deref()),
            )
        });
    }

    pub fn load_social_tab(&mut self, tab: SocialTab, append: bool) {
        if self.social_loading.contains(&tab) || self.social_loading_more.contains(&tab) {
            return;
        }
        let cursor = if append {
            let Some(Some(c)) = self.social_cursors.get(&tab).cloned() else {
                return;
            };
            Some(c)
        } else {
            None
        };
        let Some(cookie) = self.cookie.clone() else {
            return;
        };
        let my_id = self.me.as_ref().map(|p| p.user.id).unwrap_or(0);
        if tab != SocialTab::Requests && my_id == 0 {
            return;
        }
        if append {
            self.social_loading_more.insert(tab);
        } else {
            self.social_loading.insert(tab);
            self.social_errs.remove(&tab);
        }
        self.spawn(move || {
            let res = match tab {
                SocialTab::Requests => fetch_friend_requests_api(cursor.as_deref(), &cookie),
                SocialTab::Friends => fetch_user_friends(my_id, Some(&cookie)).map(|u| (u, None)),
                SocialTab::Followers => {
                    fetch_follow_list_api(my_id, false, cursor.as_deref(), Some(&cookie))
                }
                SocialTab::Following => {
                    fetch_follow_list_api(my_id, true, cursor.as_deref(), Some(&cookie))
                }
            };
            Msg::SocialListLoaded { tab, append, res }
        });
    }

    pub fn load_game_servers(&mut self, universe_id: u64, place_id: u64, append: bool) {
        if self.game_servers_loading {
            return;
        }
        let cursor = if append {
            let Some(c) = self
                .game_extra
                .as_ref()
                .filter(|ex| ex.universe_id == universe_id)
                .and_then(|ex| ex.servers_cursor.clone())
            else {
                return;
            };
            Some(c)
        } else {
            None
        };
        let cookie = self.cookie.clone();
        self.game_servers_loading = true;
        self.game_servers_err = None;
        self.spawn(move || {
            Msg::GameServersLoaded(
                universe_id,
                append,
                fetch_game_servers(place_id, cursor.as_deref(), cookie.as_deref()),
            )
        });
    }

    /// Saves the scheduling choice and hands it to the watcher, which applies the exact nice
    /// value to every live Roblox process on its next scan. A refusal is reported, never
    /// replaced with a different value.
    pub fn set_roblox_priority(&mut self, priority: crate::process_priority::ProcessPriority) {
        if self.settings.roblox_priority == priority {
            return;
        }
        self.settings.roblox_priority = priority;
        self.roblox_priority_flag
            .store(priority.index(), Ordering::Relaxed);
        crate::auth::save_settings(&self.settings);
    }

    /// Reads Roblox.app, its version, signature and backups on a worker thread. Safe to call
    /// while a game runs: it only reads, and the profile is never touched.
    /// Reads the proxy card off the UI thread. `force` bypasses the short freshness window
    /// that keeps a repaint from spawning a worker every frame.
    pub fn refresh_proxy_status(&mut self, force: bool) {
        if self.assets.proxy_busy {
            return;
        }
        if !force
            && self
                .assets
                .proxy_loaded_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(1500))
        {
            return;
        }
        self.assets.proxy_busy = true;
        self.assets.proxy_loaded = true;
        self.assets.proxy_error = None;
        let method = crate::netproxy::RoutingMethod::from_key(&self.settings.proxy_method);
        let checks_stale = self
            .assets
            .proxy_checks_at
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(10));
        if checks_stale {
            self.assets.proxy_checks_at = Some(std::time::Instant::now());
        }
        let ca_wanted = self.settings.proxy_ca_in_bundle;
        self.spawn(move || {
            let controller = crate::netproxy::controller();
            controller.tick();
            if let Some(result) = controller.maintain_bundle_ca(ca_wanted) {
                match result {
                    Ok(line) => controller.set_notice(Some(line)),
                    Err(e) => controller.set_notice(Some(format!(
                        "The CA in Roblox.app was not updated: {e}"
                    ))),
                }
            }
            if checks_stale {
                controller.refresh_checks();
            }
            Msg::ProxyStatus(Box::new(controller.status(method)))
        });
    }

    /// Runs one proxy action on a worker thread. The card never waits for `codesign`,
    /// `security` or `networksetup`.
    pub fn proxy_action(&mut self, action: crate::netproxy::Action, label: &'static str) {
        if self.assets.proxy_busy {
            // The click is kept, not dropped: it starts when the check in flight answers.
            self.assets.pending_proxy_action = Some((action, label));
            return;
        }
        self.assets.proxy_busy = true;
        self.assets.proxy_error = None;
        self.assets.proxy_result = None;
        self.spawn(move || Msg::ProxyActionDone(label, crate::netproxy::controller().run(action)));
    }

    /// Starts a click that waited for the status check in flight.
    pub fn flush_pending_proxy_action(&mut self) {
        if self.assets.proxy_busy {
            return;
        }
        if let Some((action, label)) = self.assets.pending_proxy_action.take() {
            self.proxy_action(action, label);
        }
    }

    /// Applies the master switch: enabling starts the listener, disabling stops it and removes
    /// the certificate from the keychain.
    pub fn proxy_apply(&mut self) {
        let (config, _) = crate::netproxy::config_from(&self.settings);
        if self.settings.proxy_enabled {
            if self.assets.proxy.as_ref().is_some_and(|status| status.running) {
                self.proxy_action(
                    crate::netproxy::Action::Reconfigure(config),
                    "proxy settings",
                );
            } else {
                self.proxy_action(crate::netproxy::Action::Enable(config), "proxy on");
            }
        } else {
            self.settings.proxy_ca_in_bundle = false;
            crate::auth::save_settings(&self.settings);
            self.proxy_action(crate::netproxy::Action::Disable, "proxy off");
        }
    }

    pub fn refresh_bundle_state(&mut self) {
        if self.assets.busy {
            return;
        }
        self.assets.busy = true;
        self.assets.loaded = true;
        self.assets.error = None;
        self.spawn(|| Msg::BundleSnapshot(crate::roblox_bundle::snapshot()));
    }

    /// Restores or re-signs the bundle on a worker thread. The caller never waits; the card
    /// shows the result when `Msg::BundleActionDone` arrives.
    pub fn run_bundle_action(&mut self, action: crate::roblox_bundle::BundleAction) {
        if self.assets.busy {
            return;
        }
        self.assets.busy = true;
        self.assets.confirm_restore = false;
        self.assets.error = None;
        let roblox_running = self.roblox_running;
        self.spawn(move || {
            Msg::BundleActionDone(
                action,
                crate::roblox_bundle::perform(action, roblox_running),
            )
        });
    }

    pub fn launch_place_id(&self, place_id: u64) {
        if let Some(cookie) = self.cookie.clone() {
            self.last_roblox_launch_ms
                .store(now_unix_ms(), Ordering::Relaxed);
            self.spawn(move || Msg::LaunchResult(launch_authenticated(place_id, &cookie)));
        }
    }

    /// The Matchmaker decision, performed off the UI thread so the window never waits on the
    /// room list or the launch. `prefs` and `skip` are snapshots: changing a setting while it
    /// runs cannot make it join something the new settings forbid.
    pub fn matchmaker_launch(&mut self, place_id: u64, game_name: String) {
        let Some(cookie) = self.cookie.clone() else {
            return;
        };
        if self.matchmaker_running {
            self.status = "Matchmaker: already looking for a server".to_string();
            return;
        }
        self.matchmaker_running = true;
        self.last_roblox_launch_ms
            .store(now_unix_ms(), Ordering::Relaxed);
        self.status = "Matchmaker: looking for the best server...".to_string();
        let prefs = crate::matchmaker::MatchmakerPrefs {
            max_ping: self.settings.matchmaker_max_ping,
        };
        let skip = self.settings.matchmaker_skip.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            // 1. Pick with no side effects. Nothing is closed and nothing launches until a
            //    target exists, so a failed lookup leaves a running game untouched.
            let choice = crate::matchmaker::choose(prefs, &skip, || {
                crate::api::fetch_public_server_pool(
                    place_id,
                    "Desc",
                    crate::matchmaker::PAGES,
                    Some(&cookie),
                )
            });
            let result = match choice {
                Ok(picked) => {
                    crate::auth::log(&format!(
                        "matchmaker: place {place_id} -> {} ({} of {} players, {} free, ping {:?})",
                        picked.job_id, picked.playing, picked.max_players, picked.free_slots, picked.ping
                    ));
                    // 2. Join it. This is the first step that touches a running client.
                    match crate::roblox_process::launch_authenticated_server(
                        place_id,
                        Some(&picked.job_id),
                        &cookie,
                    ) {
                        Ok(_) => Ok(picked),
                        Err(e) => Err(format!(
                            "Could not join the best server ({e}) - launching {} normally",
                            game_name
                        )),
                    }
                }
                Err(fallback) => {
                    crate::auth::log(&format!("matchmaker: {}", fallback.line()));
                    Err(fallback.line())
                }
            };
            let result = match result {
                Ok(picked) => Ok(picked),
                Err(line) => {
                    // 3. The normal launch, exactly as before the Matchmaker existed. Its own
                    //    error (an expired session, say) is the one the user needs to see, so
                    //    it replaces the fallback line when it fails too.
                    match crate::roblox_process::launch_authenticated(place_id, &cookie) {
                        Ok(_) => Err(line),
                        Err(e) => Err(format!("{line} - but it failed: {e}")),
                    }
                }
            };
            let _ = tx.send(Msg::MatchmakerDone(result));
            ctx.request_repaint();
        });
    }

    pub fn launch_server(&self, place_id: u64, job_id: String) {
        if let Some(cookie) = self.cookie.clone() {
            self.last_roblox_launch_ms
                .store(now_unix_ms(), Ordering::Relaxed);
            self.spawn(move || {
                Msg::LaunchResult(launch_authenticated_server(
                    place_id,
                    Some(&job_id),
                    &cookie,
                ))
            });
        }
    }

    // ----- party -----

    fn party_user(&self) -> Option<crate::party::PartyUser> {
        let me = self.me.as_ref()?;
        Some(crate::party::PartyUser {
            id: me.user.id,
            name: me.user.name.clone(),
            display_name: me.user.display.clone(),
            headshot_url: me.user.headshot.clone(),
        })
    }

    /// Host of a party with somebody else in it: Play coordinates a server for everybody.
    fn party_coordinates_launch(&self) -> bool {
        self.party_state.as_ref().is_some_and(|p| {
            p.members.len() > 1 && self.me.as_ref().is_some_and(|me| p.is_host(me.user.id))
        })
    }

    pub fn party_create(&mut self) {
        let Some(me) = self.party_user() else {
            self.party_error = Some("Sign in to start a party".to_string());
            return;
        };
        self.party_error = None;
        self.status = "Creating a party...".to_string();
        self.party
            .create(me, crate::party::MAX_PARTY_SIZE, self.cookie.clone());
    }

    pub fn party_join(&mut self, raw: String) {
        let Some(me) = self.party_user() else {
            self.party_error = Some("Sign in to join a party".to_string());
            return;
        };
        let Some(invite) = crate::party::parse_invite(&raw) else {
            self.party_error = Some("That invite code does not look right".to_string());
            return;
        };
        self.party_error = None;
        self.status = format!("Joining party {}...", invite.short_code());
        self.party.join(invite, me, self.cookie.clone());
        self.party_join_code.clear();
    }

    /// Fills the party join box with an invite link the launcher was started with. Joining
    /// stays an explicit click, and an unsigned-in user sees the same sign-in hint as a
    /// pasted code.
    /// Start the separate keystroke helper if the setting was left on in a previous session.
    pub fn sync_keystrokes_on_startup(&mut self) {
        if self.settings.keystrokes_enabled {
            if let Err(e) = self.extras.start_keystrokes() {
                self.extras.status = e;
            }
        }
    }

    pub fn apply_startup_invite(&mut self) {
        let Some(raw) = crate::party::take_pending_invite() else {
            return;
        };
        if crate::party::parse_invite(&raw).is_none() {
            crate::auth::log("party: the startup link is not a valid invite");
            return;
        }
        self.party_join_code = raw;
        self.party_invite_open = true;
    }

    pub fn party_leave(&mut self) {
        self.party.leave();
    }

    pub fn party_copy_invite(&mut self) {
        let Some(party) = &self.party_state else {
            return;
        };
        // The full invite carries the host's endpoint and token; the short code is only a
        // label, so never copy that in its place.
        let invite = if party.invite.is_empty() {
            party.code.clone()
        } else {
            party.invite.clone()
        };
        self.ctx
            .copy_text(format!("Join my CREBLOX party: creblox://party/{invite}"));
        self.status = format!("Party invite copied - {}", party.code);
    }

    /// Tell a friend the invite: one click, and the code is ready to paste to them.
    pub fn party_invite_friend(&mut self, user: &crate::types::User) {
        if self.party_state.is_none() {
            self.party_error = Some("Create a party first".to_string());
            return;
        }
        self.party_copy_invite();
        let name = if user.display.is_empty() {
            user.name.clone()
        } else {
            user.display.clone()
        };
        self.status = format!("Invite copied - send it to {name}");
    }

    /// Host launch: find one server with room for the whole party, then tell everybody and
    /// launch locally. Without a party, or as a member, this is a normal launch.
    pub fn party_launch(&mut self, place_id: u64, universe_id: u64, game_name: String) {
        if !self.party_coordinates_launch() {
            self.launch_place_id(place_id);
            return;
        }
        let Some(cookie) = self.cookie.clone() else {
            self.status = "Sign in to launch".to_string();
            return;
        };
        let size = self
            .party_state
            .as_ref()
            .map(|p| p.members.len())
            .unwrap_or(1)
            .max(1);
        self.status = format!("Finding a server for {size}...");
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = crate::api::find_server_for_party(place_id, size, Some(&cookie));
            let _ = tx.send(Msg::PartyHostLaunch {
                place_id,
                universe_id,
                game_name,
                result,
            });
            ctx.request_repaint();
        });
    }

    /// Host path once a server was found: broadcast first, then join it here.
    fn party_start_launch(&mut self, launch: crate::party::PartyLaunch) {
        self.party.broadcast_launch(launch.clone());
        self.party.set_status(
            crate::party::PartyStatus::Launching,
            Some(launch.place_id),
            Some(launch.job_id.clone()),
        );
        self.launch_server(launch.place_id, launch.job_id.clone());
        self.status = format!("Party launch: everyone is joining {}", launch.game_name);
    }

    /// A launch packet from the host: join exactly that server.
    fn party_follow_launch(&mut self, launch: crate::party::PartyLaunch) {
        if self
            .me
            .as_ref()
            .is_some_and(|me| me.user.id == launch.by)
        {
            return;
        }
        if self.cookie.is_none() {
            self.status = "Sign in to join the party launch".to_string();
            return;
        }
        // Auto-follow can name the server this member is already in - after a party worker
        // restart, or when they joined the host manually - and relaunching would kill a
        // healthy client. Dedupe by job id here as well as in the worker.
        if self
            .server_info
            .as_ref()
            .is_some_and(|s| !s.job_id.is_empty() && s.job_id == launch.job_id)
        {
            self.status = "Already in the party's server".to_string();
            return;
        }
        // A late joiner can land on a server that filled up since the host picked it.
        // Roblox would drop them back to the menu with no explanation, so check the room
        // list first and keep the running client when there is no seat.
        self.party_follow_seq += 1;
        let seq = self.party_follow_seq;
        let cookie = self.cookie.clone();
        let target = launch.clone();
        self.spawn(move || {
            let state = crate::api::party_slot_state(
                target.place_id,
                &target.job_id,
                1,
                cookie.as_deref(),
            );
            Msg::PartySlotCheck(seq, target, state)
        });
        self.status = "Checking the party's server for a free slot...".to_string();
    }

    /// Open the client on the server a party launch named, once the slot check passed.
    fn party_launch_now(&mut self, launch: crate::party::PartyLaunch) {
        self.party_full = None;
        self.party_hop_from = None;
        self.party.set_status(
            crate::party::PartyStatus::Launching,
            Some(launch.place_id),
            Some(launch.job_id.clone()),
        );
        self.launch_server(launch.place_id, launch.job_id.clone());
        // A group hop broadcasts the server only, without a game name.
        let game = if launch.game_name.trim().is_empty() {
            "the host's server"
        } else {
            launch.game_name.as_str()
        };
        self.status = format!("Joining the party's server for {game}");
    }

    /// Keep the party's view of this member in step with the Roblox session. Deduplicated:
    /// an unchanged session sends nothing.
    pub fn party_sync_presence(&mut self) {
        if !crate::party::in_party() {
            self.party_presence = None;
            return;
        }
        let place = self.active_roblox_place_id.unwrap_or(0);
        let job = self
            .server_info
            .as_ref()
            .map(|s| s.job_id.clone())
            .filter(|j| !j.is_empty())
            .unwrap_or_default();
        let status = if place > 0 && !job.is_empty() {
            crate::party::PartyStatus::InGame
        } else if place > 0 {
            crate::party::PartyStatus::Launching
        } else {
            crate::party::PartyStatus::Ready
        };
        let next = (status, place, job);
        if self.party_presence.as_ref() != Some(&next) {
            self.party.set_status(status, Some(place), Some(next.2.clone()));
            self.party_presence = Some(next);
        }
    }

    /// Start a Server Hop from the tray menu.
    ///
    /// The lookup, the kill and the relaunch happen on a worker thread (two network round
    /// trips plus process teardown); the UI only reports that a hop is in progress. The
    /// worker refuses before touching the running client when there is no target.
    pub fn hop_to_server(&mut self, mode: crate::server_hop::ServerHopMode) {
        let Some(cookie) = self.cookie.clone() else {
            self.status = "Sign in to hop servers".to_string();
            self.sync_tray_state();
            return;
        };
        if !crate::server_hop::in_game() {
            self.status = "Server Hop needs an active game session".to_string();
            self.sync_tray_state();
            return;
        }
        // The hop answers the slot check: neither notice applies once it is under way.
        self.party_full = None;
        self.party_hop_from = None;
        // A host hops the whole party: only servers with a free slot per member are
        // candidates, and the chosen server is broadcast once the hop succeeds.
        let needed = if self.party_coordinates_launch() {
            self.party_state
                .as_ref()
                .map(|p| p.members.len())
                .unwrap_or(1)
        } else {
            0
        };
        self.status = if needed > 1 {
            format!(
                "Server Hop: {} - finding room for {needed}...",
                mode.label()
            )
        } else {
            format!("Server Hop: {} - looking for a server...", mode.label())
        };
        self.sync_tray_state();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = crate::server_hop::run_hop(mode, &cookie, needed);
            let _ = tx.send(Msg::ServerHopDone(mode, result));
            ctx.request_repaint();
        });
    }

    pub fn launch_private_server(&self, place_id: u64, link_code: String) {
        if let Some(cookie) = self.cookie.clone() {
            self.last_roblox_launch_ms
                .store(now_unix_ms(), Ordering::Relaxed);
            self.spawn(move || {
                Msg::LaunchResult(launch_authenticated_private_server(
                    place_id, &link_code, &cookie,
                ))
            });
        }
    }

    pub fn apply_resolved_game_link(
        &mut self,
        resolved: ResolvedGameLink,
        intent: ManualGameIntent,
    ) {
        self.request_thumbs(vec![resolved.game.universe_id]);
        match intent {
            ManualGameIntent::Open => {
                self.active_private_server = resolved
                    .private_server_code
                    .map(|code| (resolved.game.universe_id, resolved.place_id, code));
                self.open_game_details(resolved.game);
            }
            ManualGameIntent::Favorite => {
                self.add_favorite(&resolved.game);
            }
            ManualGameIntent::Play => {
                self.record_recent_game(resolved.game.clone());
                self.note_discord_game_launch(resolved.place_id, Some(resolved.game.clone()));
                if let Some(code) = resolved.private_server_code {
                    self.status = format!("Joining private server for {}...", resolved.game.name);
                    self.launch_private_server(resolved.place_id, code);
                } else if self.settings.matchmaker_enabled {
                    self.matchmaker_launch(resolved.place_id, resolved.game.name.clone());
                } else {
                    self.status = format!("Launching {}...", resolved.game.name);
                    self.launch_place_id(resolved.place_id);
                }
            }
        }
    }

    pub fn play(&mut self, g: &Game) {
        if self.cookie.is_none() {
            return;
        }
        self.note_discord_game_launch(g.place_id, Some(g.clone()));
        self.record_recent_game(g.clone());
        // Play is the one entry point shared by Home, Charts, Search, Friends, Game Details
        // and the party bar. A host with members picks one server for the whole party; every
        // other case launches exactly as before.
        if self.party_coordinates_launch() {
            self.party_launch(g.place_id, g.universe_id, g.name.clone());
            return;
        }
        if self.settings.matchmaker_enabled {
            self.matchmaker_launch(g.place_id, g.name.clone());
            return;
        }
        self.status = "Getting launch ticket...".to_string();
        self.launch_place_id(g.place_id);
    }

    // ----- pages -----

    pub fn toggle_fav(&mut self, g: &Game) {
        let now_fav = if self.fav_ids.contains(&g.place_id) {
            self.fav_ids.retain(|p| *p != g.place_id);
            self.favs.retain(|x| x.universe_id != g.universe_id);
            self.status = format!("Removed {} from favorites", g.name);
            false
        } else {
            self.fav_ids.push(g.place_id);
            self.favs.retain(|x| x.universe_id != g.universe_id);
            self.favs.insert(0, g.clone());
            self.status = format!("Added {} to favorites", g.name);
            true
        };
        self.pending_favs
            .insert(g.universe_id, (now_fav, Instant::now()));
        if let Some(ex) = &mut self.game_extra {
            if ex.universe_id == g.universe_id {
                ex.is_favorited_api = Some(now_fav);
                ex.favorites = if now_fav {
                    ex.favorites.saturating_add(1)
                } else {
                    ex.favorites.saturating_sub(1)
                };
            }
        }
        write_ids("favorites.txt", &self.fav_ids);
        if let Some(cookie) = self.cookie.clone() {
            let uid = g.universe_id;
            self.spawn(move || {
                Msg::GameFavDone(uid, now_fav, favorite_game_api(uid, now_fav, &cookie))
            });
        }
    }

    pub fn add_favorite(&mut self, g: &Game) {
        if self.fav_ids.contains(&g.place_id) {
            self.status = format!("{} is already in Favorites", g.name);
        } else {
            self.toggle_fav(g);
        }
    }

    pub fn render_manual_game_modal(&mut self, ctx: &egui::Context) {
        if !self.manual_game_open {
            return;
        }
        let screen_rect = ctx.input(|i| i.content_rect());
        if !screen_rect.is_positive() {
            return;
        }
        let mut close_modal =
            ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !self.manual_game_loading;
        let mut trigger_intent: Option<ManualGameIntent> = None;

        egui::Area::new(egui::Id::NULL.with("manual_game_backdrop"))
            .fixed_pos(screen_rect.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen_rect.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(140));
                if resp.clicked() && !self.manual_game_loading {
                    close_modal = true;
                }
            });

        let modal_w = (screen_rect.width() - 48.0).clamp(320.0, 480.0);
        egui::Area::new(egui::Id::NULL.with("manual_game_modal"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let p = pal(ui);
                egui::Frame::new()
                    .fill(p.card_bg)
                    .stroke(egui::Stroke::new(1.2, p.border))
                    .corner_radius(16)
                    .inner_margin(egui::Margin::same(20))
                    .show(ui, |ui| {
                        ui.set_width(modal_w);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Open or Add Game by Link").size(18.0).strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let close_btn = ui.add_enabled(
                                        !self.manual_game_loading,
                                        egui::Button::new(
                                            RichText::new("\u{00D7}").size(16.0).color(p.muted),
                                        )
                                        .frame(false),
                                    );
                                    if close_btn.clicked() {
                                        close_modal = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Paste a Roblox game link, private server link, share link, or Place ID.",
                            )
                            .size(12.5)
                            .color(p.muted),
                        );
                        ui.add_space(12.0);

                        egui::Frame::new()
                            .fill(p.surface_bg)
                            .stroke(egui::Stroke::new(1.2, p.text_border))
                            .corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(12, 9))
                            .show(ui, |ui| {
                                ui.set_width((modal_w - 26.0).max(200.0));
                                let resp = ui.add_enabled(
                                    !self.manual_game_loading,
                                    egui::TextEdit::singleline(&mut self.manual_game_input)
                                        .frame(egui::Frame::NONE)
                                        .hint_text(
                                            "https://www.roblox.com/games/2753915549/... or Place ID",
                                        )
                                        .desired_width(ui.available_width()),
                                );
                                if self.manual_game_focus_requested {
                                    resp.request_focus();
                                    self.manual_game_focus_requested = false;
                                }
                                if resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    && !self.manual_game_loading
                                {
                                    trigger_intent = Some(ManualGameIntent::Open);
                                }
                            });

                        ui.add_space(8.0);
                        let parsed = parse_game_link(&self.manual_game_input);
                        if let Some(info) = &parsed {
                            let summary = if let Some(pid) = info.place_id {
                                if info.private_server_code.is_some() {
                                    format!("Detected Place ID {pid} • Private server link")
                                } else {
                                    format!("Detected Place ID {pid}")
                                }
                            } else {
                                "Detected Roblox share link".to_string()
                            };
                            ui.label(RichText::new(summary).size(12.0).color(crate::theme::text_ink(ui, GREEN)));
                        } else if !self.manual_game_input.trim().is_empty() {
                            ui.label(
                                RichText::new(
                                    "Examples: roblox.com/games/<id>/..., roblox://placeId=<id>, or Place ID",
                                )
                                .size(12.0)
                                .color(p.muted),
                            );
                        }

                        if let Some(err) = &self.manual_game_err {
                            ui.add_space(6.0);
                            ui.add(egui::Label::new(RichText::new(err).size(12.5).color(crate::theme::text_ink(ui, RED))).wrap());
                        }

                        ui.add_space(14.0);
                        let has_private = parsed
                            .as_ref()
                            .is_some_and(|info| info.private_server_code.is_some());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add_enabled_ui(!self.manual_game_loading, |ui| {
                                let play_label = if has_private {
                                    "Join Private Server"
                                } else {
                                    "Play"
                                };
                                let play_btn = egui::Button::image_and_text(
                                    egui::Image::new(egui::include_image!("../assets/icon_play.png"))
                                        .fit_to_exact_size(egui::vec2(14.0, 14.0))
                                        .tint(egui::Color32::WHITE),
                                    RichText::new(play_label)
                                        .size(13.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(GREEN)
                                .corner_radius(10)
                                .min_size(egui::vec2(0.0, 34.0));
                                if ui.add(play_btn).clicked() {
                                    trigger_intent = Some(ManualGameIntent::Play);
                                }

                                let fav_btn = egui::Button::image_and_text(
                                    egui::Image::new(egui::include_image!(
                                        "../assets/icon_bookmark.png"
                                    ))
                                    .fit_to_exact_size(egui::vec2(13.0, 13.0))
                                    .tint(p.muted),
                                    RichText::new("Put in Favorites")
                                        .size(13.0)
                                        .strong()
                                        .color(p.text),
                                )
                                .fill(p.surface_bg)
                                .stroke(egui::Stroke::new(1.0, p.border))
                                .corner_radius(10)
                                .min_size(egui::vec2(0.0, 34.0));
                                if ui.add(fav_btn).clicked() {
                                    trigger_intent = Some(ManualGameIntent::Favorite);
                                }

                                let open_btn = egui::Button::new(
                                    RichText::new("Open Page")
                                        .size(13.0)
                                        .strong()
                                        .color(p.text),
                                )
                                .fill(p.surface_bg)
                                .stroke(egui::Stroke::new(1.0, p.border))
                                .corner_radius(10)
                                .min_size(egui::vec2(0.0, 34.0));
                                if ui.add(open_btn).clicked() {
                                    trigger_intent = Some(ManualGameIntent::Open);
                                }
                            });
                            if self.manual_game_loading {
                                ui.add_space(4.0);
                                ui.spinner();
                            }
                        });
                    });
            });

        if close_modal {
            self.manual_game_open = false;
            self.manual_game_err = None;
        } else if let Some(intent) = trigger_intent {
            self.start_manual_game_lookup(intent);
        }
    }

    pub fn request_wallpaper_load(&mut self, path: String) {
        let trimmed = path.trim().to_string();
        if trimmed.is_empty() {
            self.wallpaper_tex = None;
            self.wallpaper_loading = None;
            self.wallpaper_err = None;
            return;
        }
        self.wallpaper_loading = Some(trimmed.clone());
        self.wallpaper_err = None;
        self.spawn(move || {
            let res = (|| -> Result<egui::ColorImage, String> {
                let bytes = fs::read(&trimmed).map_err(|e| format!("Could not read image: {e}"))?;
                let mut dyn_img = image::load_from_memory(&bytes)
                    .map_err(|e| format!("Unsupported or invalid image: {e}"))?;
                if dyn_img.width() > 1920 || dyn_img.height() > 1080 {
                    dyn_img = dyn_img.resize(1920, 1080, image::imageops::FilterType::Triangle);
                }
                let rgba = dyn_img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                Ok(egui::ColorImage::from_rgba_unmultiplied(
                    size,
                    rgba.as_raw(),
                ))
            })();
            Msg::WallpaperLoaded(trimmed, res)
        });
    }

    #[cfg(windows)]
    pub fn open_wallpaper_picker(&mut self) {
        self.spawn(|| {
            use std::os::windows::process::CommandExt;
            let script = concat!(
                "Add-Type -AssemblyName System.Windows.Forms;",
                "$d = New-Object System.Windows.Forms.OpenFileDialog;",
                "$d.Title = 'Select Background Wallpaper';",
                "$d.Filter = 'Image Files|*.png;*.jpg;*.jpeg;*.webp;*.bmp|All Files|*.*';",
                "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { ",
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
                "Write-Output $d.FileName }"
            );
            let out = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Sta", "-Command", script])
                .creation_flags(0x08000000)
                .output();
            let picked = out.ok().and_then(|o| {
                if !o.status.success() {
                    return None;
                }
                let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            });
            Msg::WallpaperPicked(picked)
        });
    }

    /// Opens the native macOS file panel and returns a POSIX path.
    #[cfg(target_os = "macos")]
    pub fn open_wallpaper_picker(&mut self) {
        self.spawn(|| {
            let script = "POSIX path of (choose file with prompt \"Select Background Wallpaper\" of type {\"public.image\"})";
            let out = std::process::Command::new("/usr/bin/osascript")
                .args(["-e", script])
                .output();
            let picked = out.ok().and_then(|o| {
                if !o.status.success() {
                    return None;
                }
                let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            });
            Msg::WallpaperPicked(picked)
        });
    }

    pub fn apply_runtime_resource_limits(&mut self, manual_trim: bool) {
        crate::telemetry::apply_resource_limits(
            self.settings.ram_limit_mb,
            self.settings.cpu_limit_pct,
        );
        self.enforce_ram_cache_budget(manual_trim);
    }

    pub fn enforce_ram_cache_budget(&mut self, manual_trim: bool) {
        // Byte-accurate tracking of the caches this app owns runs first: the process-wide
        // RSS check below only fires every 12 s and cannot see a burst of decoded pixels.
        self.enforce_image_ram_budget();
        let max_videos =
            crate::telemetry::max_video_cache_for_ram_limit(self.settings.ram_limit_mb);
        if manual_trim {
            self.active_video_texture = None;
            self.decoded_videos.clear();
            self.video_lru.clear();
            self.requested.clear();
            self.reset_thumb_pipeline();
            self.last_ram_trim_check = Some(Instant::now());
            let _ = crate::telemetry::trim_process_memory();
            if let Some(mb) = crate::telemetry::current_process_ram_mb() {
                self.status = format!("Trimmed launcher RAM ({mb:.0} MB in use)");
            } else {
                self.status = "Trimmed launcher RAM caches".to_string();
            }
            return;
        }

        while self.video_lru.len() > max_videos {
            if let Some(old_vid) = self.video_lru.pop() {
                self.decoded_videos.remove(&old_vid);
            }
        }

        {
            // Always keep CREBLOX under a soft memory cap (default 190 MB; the RAM-limit
            // setting overrides it). Heavy caches are dropped first, then loaded images.
            let cap_mb = self.settings.ram_limit_mb.unwrap_or(190);
            static OVER_CAP_LAST_CHECK: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            let now = Instant::now();
            let due = self
                .last_ram_trim_check
                .map(|t| now.saturating_duration_since(t) >= Duration::from_secs(12))
                .unwrap_or(true);
            if due {
                self.last_ram_trim_check = Some(now);
                if crate::telemetry::current_process_ram_mb()
                    .is_some_and(|used| used > cap_mb as f32)
                {
                    let keep = max_videos.min(1);
                    while self.video_lru.len() > keep {
                        if let Some(old_vid) = self.video_lru.pop() {
                            self.decoded_videos.remove(&old_vid);
                        }
                    }
                    let _ = crate::telemetry::trim_process_memory();
                    // Still over the cap on the next check: drop cached images too
                    // (visible ones simply reload).
                    if OVER_CAP_LAST_CHECK.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        self.ctx.forget_all_images();
                        let _ = crate::telemetry::trim_process_memory();
                    }
                } else {
                    OVER_CAP_LAST_CHECK.store(false, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    }

    pub fn note_discord_game_launch(&mut self, place_id: u64, game: Option<Game>) {
        if place_id == 0 {
            return;
        }
        let resolved_game = game.or_else(|| self.find_known_game_by_place(place_id));
        if let Some(ref g) = resolved_game {
            self.request_thumbs(vec![g.universe_id]);
        }
        self.pending_discord_launch = Some((place_id, resolved_game, Instant::now()));
        if self.active_roblox_started_at.is_none() {
            self.active_roblox_started_at = Some(now_unix_ms() / 1000);
        }
        self.sync_discord_presence();
    }

    pub fn sync_discord_presence(&mut self) {
        self.sync_tray_state();
        let cfg = DiscordRpcConfig {
            enabled: self.settings.discord_rpc_enabled,
            show_launcher_idle: self.settings.discord_rpc_show_idle,
            app_id: self.settings.discord_rpc_app_id.clone(),
        };
        if !cfg.enabled {
            self.discord_rpc.sync(cfg, None);
            return;
        }

        let active_place = self.active_roblox_place_id.or_else(|| {
            self.pending_discord_launch
                .as_ref()
                .and_then(|(pid, _, started)| {
                    (started.elapsed() < Duration::from_secs(20)).then_some(*pid)
                })
        });

        if let Some(pid) = active_place {
            let cached = self.discord_resolved_games.get(&pid).cloned();
            let known_game = cached
                .as_ref()
                .map(|(g, _)| g.clone())
                .or_else(|| self.find_known_game_by_place(pid))
                .or_else(|| {
                    self.pending_discord_launch
                        .as_ref()
                        .and_then(|(p, g, _)| (*p == pid).then(|| g.clone()).flatten())
                });

            let icon_url = cached.and_then(|(_, u)| u).or_else(|| {
                known_game
                    .as_ref()
                    .and_then(|g| self.icon.get(&g.universe_id).cloned())
            });

            if (known_game.is_none() || icon_url.is_none())
                && self.discord_resolving_places.insert(pid)
            {
                self.spawn(move || {
                    Msg::DiscordGameResolved(pid, resolve_game_and_icon_by_place(pid))
                });
            }

            let details_fallback = known_game
                .as_ref()
                .map(|g| g.name.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Playing Roblox".to_string());
            let state_fallback = match known_game.as_ref() {
                Some(g) if !g.creator.trim().is_empty() => format!("By {}", g.creator),
                _ if self.active_roblox_place_id.is_none() => "Launching via CREBLOX".to_string(),
                _ => "In-game via CREBLOX".to_string(),
            };
            let start_epoch_secs = self
                .active_roblox_started_at
                .unwrap_or_else(|| now_unix_ms() / 1000);
            let context = PresenceContext {
                game: known_game.as_ref().map(|g| g.name.clone()),
                username: self.me.as_ref().map(|p| p.user.name.clone()),
                display_name: self.me.as_ref().map(|p| p.user.display.clone()),
                place_id: Some(pid),
                players: known_game.as_ref().map(|g| g.playing).filter(|n| *n > 0),
                region: self
                    .server_info
                    .as_ref()
                    .and_then(|server| self.server_locations.get(&server.ip).cloned()),
                ping_ms: None,
                party_size: self.party_state.as_ref().map(|party| party.members.len()),
                party_max: self.party_state.as_ref().map(|party| party.max),
                game_icon: icon_url,
            };
            let options = PresenceOptions::from_settings(&self.settings);
            let activity = render_game_activity(
                &context,
                &options,
                Some(start_epoch_secs),
                &details_fallback,
                &state_fallback,
            );
            self.discord_rpc.sync(cfg, Some(activity));
            return;
        }

        if cfg.show_launcher_idle && self.cookie.is_some() {
            let (state, large_image, large_text) = match &self.page {
                Page::Game(g) => (
                    format!("Viewing {}", g.name),
                    self.icon.get(&g.universe_id).cloned(),
                    Some(g.name.clone()),
                ),
                Page::Home => ("Home".to_string(), None, None),
                Page::Charts => ("Charts".to_string(), None, None),
                Page::Search => ("Searching games".to_string(), None, None),
                Page::Avatar => ("Customizing Avatar".to_string(), None, None),
                Page::Profile | Page::Friend(_) => ("Viewing Profile".to_string(), None, None),
                Page::AddFriend => ("Adding Friends".to_string(), None, None),
                Page::Notifications => ("Notifications".to_string(), None, None),
                Page::Settings => ("Settings".to_string(), None, None),
                Page::Login => ("Signing in".to_string(), None, None),
            };
            let context = PresenceContext {
                game: large_text.clone(),
                username: self.me.as_ref().map(|p| p.user.name.clone()),
                display_name: self.me.as_ref().map(|p| p.user.display.clone()),
                place_id: None,
                players: None,
                region: self
                    .server_info
                    .as_ref()
                    .and_then(|server| self.server_locations.get(&server.ip).cloned()),
                ping_ms: None,
                party_size: self.party_state.as_ref().map(|party| party.members.len()),
                party_max: self.party_state.as_ref().map(|party| party.max),
                game_icon: large_image,
            };
            let options = PresenceOptions::from_settings(&self.settings);
            let activity = render_idle_activity(
                &context,
                &options,
                Some(self.app_started_epoch_secs),
                &state,
            );
            self.discord_rpc.sync(cfg, Some(activity));
        } else {
            self.discord_rpc.sync(cfg, None);
        }
    }

    pub fn tray_state_snapshot(&self) -> TrayState {
        let playing_name = self.active_roblox_place_id.map(|pid| {
            self.discord_resolved_games
                .get(&pid)
                .map(|(g, _)| g.name.clone())
                .or_else(|| self.find_known_game_by_place(pid).map(|g| g.name))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Roblox".to_string())
        });
        let user_tag = self.me.as_ref().map(|p| format!("@{}", p.user.name));
        let status_line = match (&playing_name, &user_tag) {
            (Some(game), Some(user)) => format!("Playing: {game} — {user}"),
            (Some(game), None) => format!("Playing: {game}"),
            (None, Some(user)) => format!("Signed in: {user}"),
            (None, None) => "Not signed in".to_string(),
        };
        let tooltip = match (&playing_name, &user_tag) {
            (Some(game), Some(user)) => format!("CREBLOX ({user}) — Playing {game}"),
            (Some(game), None) => format!("CREBLOX — Playing {game}"),
            (None, Some(user)) => format!("CREBLOX — {user}"),
            (None, None) => "CREBLOX".to_string(),
        };
        let server_line = match (&self.server_info, self.active_roblox_place_id) {
            (Some(info), _) => match self.server_locations.get(&info.ip) {
                Some(loc) => format!("Server: {loc}"),
                None => "Server: locating…".to_string(),
            },
            (None, Some(_)) => "Server: detecting…".to_string(),
            (None, None) => String::new(),
        };
        TrayState {
            // The menu-bar icon must be there while a game runs, even when the tray is
            // disabled otherwise: it is the only way back into CREBLOX mid-game, and the
            // only way out of a menu-bar tuck once the session is over.
            enabled: self.settings.tray_enabled
                || self.active_roblox_place_id.is_some()
                || self.lifecycle.hidden_to_tray(),
            window_visible: self.window_visible,
            status_line,
            tooltip,
            discord_rpc_enabled: self.settings.discord_rpc_enabled,
            signed_in: self.cookie.is_some(),
            server_line,
            job_id: self
                .server_info
                .as_ref()
                .map(|i| i.job_id.clone())
                .unwrap_or_default(),
            // The hop engine owns this decision: true only while a live `Playing` session has
            // both its place and its job, so the submenu cannot be used from the desktop app.
            hop_enabled: crate::server_hop::in_game(),
            // The menu item is only useful while a player process exists; `roblox_running`
            // is already maintained by the process scan that drives the tray state.
            roblox_running: self.roblox_running || self.active_roblox_place_id.is_some(),
            // The menu has four fixed slots (tray_macos::ACCOUNT_SLOTS); the active account
            // is marked so the switcher reads like a radio group.
            accounts: self
                .saved_accounts
                .iter()
                .take(4)
                .map(|account| {
                    let active = self
                        .me
                        .as_ref()
                        .is_some_and(|profile| profile.user.name == account.name);
                    if active {
                        format!("✓ {}", account.name)
                    } else {
                        account.name.clone()
                    }
                })
                .collect(),
            overlay_server: self.settings.overlay_enabled,
            overlay_stats: self.settings.overlay_stats_enabled,
            overlay_crosshair: self.settings.crosshair_enabled,
            overlay_party: self.settings.party_overlay,
            overlay_editing: self.overlay_editing,
        }
    }

    pub fn sync_tray_state(&self) {
        self.tray.sync(self.tray_state_snapshot());
    }

    /// Moves the launcher into the menu bar for a game session.
    ///
    /// Hides the window, drops the Dock icon (menu bar only) and records the state that keeps
    /// every automatic restore away until "Open CREBLOX". The process keeps running: the tray
    /// menu, the overlay helper and the settings stay live.
    pub fn tuck_into_menu_bar(&mut self) {
        // The watcher can report the same session more than once (launch, then `Playing`):
        // the second report must not re-hide a window, or switch policy again.
        if self.lifecycle.hidden_to_tray() {
            return;
        }
        // Without a menu-bar icon there is no way back in, so the window stays instead.
        if !self.tray.available() {
            crate::auth::log("tray: icon unavailable - keeping the window while the game runs");
            return;
        }
        let _ = self
            .lifecycle
            .apply(crate::window_lifecycle::Event::GameStarted);
        // The icon has to be visible *before* the window goes away; the snapshot keeps it up
        // while a game runs even if the user turned tray mode off.
        self.sync_tray_state();
        let ctx = self.ctx.clone();
        self.hide_to_tray(&ctx, false);
        // While the window is hidden eframe may stop ticking, so the decoded images are
        // dropped here rather than waiting for a frame that may never come.
        self.flush_image_caches();
        // Accessory: no Dock icon, no app switcher entry - a menu-bar app for the session.
        #[cfg(target_os = "macos")]
        crate::tray::set_accessory_policy();
    }

    pub fn hide_to_tray(&mut self, ctx: &egui::Context, show_balloon: bool) {
        // Start a fresh hide: a Dock click only reopens after the app has been inactive
        // since this hide, not because it happened to be inactive while still visible.
        self.hidden_seen_inactive = false;
        // Without a *visible* menu-bar/tray icon, hiding the window leaves a running app
        // with no obvious way back in. The tray icon object can exist but be hidden when
        // tray mode is off, so check that too and minimize instead. A game tuck counts as
        // having an icon: `tuck_into_menu_bar` enables it before hiding.
        let tray_reachable = self.tray.available()
            && (self.settings.tray_enabled
                || self.active_roblox_place_id.is_some()
                || crate::window_lifecycle::hidden_to_tray());
        if !tray_reachable {
            crate::auth::log("tray: no visible icon - minimizing instead of hiding");
            self.window_visible = true;
            crate::window_lifecycle::set_hidden_to_tray(false);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            self.sync_tray_state();
            return;
        }
        self.window_visible = false;
        self.hidden_seen_inactive = false;
        // Publish the state the tray thread and the Dock handler read. A manual hide leaves
        // it false: those may still be undone by a click on the app, a game tuck may not.
        crate::window_lifecycle::set_hidden_to_tray(self.lifecycle.hidden_to_tray());
        // macOS: never `Visible(false)`. Ordering the window out stops the event loop, so the
        // "the game ended" and "the Dock was clicked" messages were queued and never read
        // (the log shows `dock: reopen requested` twice with no restore after it). AppKit's
        // `hide:` hides the app while the loop keeps running, so those messages arrive.
        #[cfg(target_os = "macos")]
        crate::tray::hide_launcher_window();
        #[cfg(not(target_os = "macos"))]
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        // A hidden launcher must not hold thumbnails, video frames or the avatar scene.
        self.flush_image_caches();
        self.sync_tray_state();
        if show_balloon && self.settings.tray_enabled {
            self.tray.show_balloon(
                "The launcher is still running",
                crate::platform::tray_help_text(),
            );
        }
    }

    /// Rebuilds the party HUD tiles and hands them to the overlay loop.
    ///
    /// Event driven: only a party snapshot or a change of this player's own server calls this,
    /// and `set_party_tiles` drops an identical set before it reaches the panels file. A member
    /// who disappeared from the party while a match was on stays as a red tile for
    /// `party_hud::GRACE`, which is the "crashed / lost connection" case.
    pub fn sync_party_hud(&mut self) {
        let (place, job) = match self.server_info.as_ref() {
            Some(info) => (info.place_id, info.job_id.clone()),
            None => (0, String::new()),
        };
        // Your own member is part of the strip, so no "skip me" filter is involved.
        let tiles = self
            .party_hud
            .update(self.party_state.as_ref(), place, &job, Instant::now());
        crate::game_overlay::set_party_tiles(tiles);
    }

    /// Opens the on-screen HUD editor.
    ///
    /// The tray item and the Settings button both call this, so both enter the editor the same
    /// way: every card, the crosshair and the custom image start where they are drawn right
    /// now (the overlay reads the saved offsets from the panels file) instead of snapping to
    /// a default until the user presses Reset.
    pub fn start_overlay_edit(&mut self) {
        if self.overlay_editing {
            return;
        }
        self.overlay_editing = true;
        self.status = "Drag the HUD, then Confirm (⏎) — Esc cancels".to_string();
        self.maybe_show_game_overlay();
        self.game_overlay.set_edit(true);
        if !self.game_overlay.is_running() {
            // Never leave the menu in "Editing…" with nothing on screen to edit: that would
            // look like a hang.
            self.overlay_editing = false;
            self.status = "Could not open the HUD editor".to_string();
        }
        self.sync_tray_state();
    }

    /// After leaving a game, put CREBLOX in front (instead of Roblox's own home screen).
    /// Starts (or refreshes) the in-game overlays for the server we are connected to.
    pub fn maybe_show_game_overlay(&mut self) {
        // CREBLOX keeps running (only its window is hidden) while a game is on, so the
        // overlays are always driven from here - also with "close the window while I play".
        // This runs on every watcher tick, so it is also where a changed local server
        // refreshes the party strip (cheap: nothing is published unless a tile changed).
        self.sync_party_hud();
        let flags = crate::fastflags::load_fastflags();
        let mut cfg = crate::game_overlay::OverlayConfig::from_settings(&self.settings, &flags);
        // The position editor needs the overlay on screen whether or not a game is running,
        // so it overrides both of the "nothing to show" exits below.
        cfg.edit = self.overlay_editing;
        if !cfg.any_enabled() {
            self.game_overlay.stop();
            return;
        }
        // Keep the helper while Roblox runs even if the place is not known yet: the tray
        // and settings then edit the overlays live instead of hitting a dead process.
        if !self.overlay_editing && self.active_roblox_place_id.is_none() && !self.roblox_running {
            self.game_overlay.stop();
            return;
        }
        // A join started from CREBLOX counts as an active session for a few minutes even
        // if the player log cannot be read, so overlays still appear for that launch.
        let launched_recently = now_unix_ms()
            .saturating_sub(self.last_roblox_launch_ms.load(Ordering::Relaxed))
            < 180_000;
        cfg.game_active = self.overlay_editing
            || self.active_roblox_place_id.is_some()
            || (self.roblox_running && launched_recently);
        self.game_overlay.start(cfg);
        // Only report a server this window knows. The watcher publishes straight into the
        // overlay too (it runs while the launcher is hidden), and sending a `None` from a
        // stale `server_info` would blank the HUD back to "Server info unavailable".
        if let Some(info) = self.server_info.as_ref() {
            self.game_overlay
                .set_server(Some(crate::game_overlay::ServerData {
                    ip: info.ip.clone(),
                    port: info.port,
                    job_id: info.job_id.clone(),
                    place_id: info.place_id,
                }));
        }
    }

    pub fn render_server_badge(&mut self, ctx: &egui::Context) {
        if !self.settings.show_server_badge || self.active_roblox_place_id.is_none() {
            return;
        }
        let Some(info) = self.server_info.clone() else {
            return;
        };
        let location = self
            .server_locations
            .get(&info.ip)
            .cloned()
            .unwrap_or_else(|| "Locating server...".to_string());
        let dark = self.settings.dark;
        let fill = if dark {
            egui::Color32::from_rgba_unmultiplied(18, 22, 30, 238)
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 242)
        };
        let text = if dark {
            egui::Color32::from_gray(238)
        } else {
            egui::Color32::from_gray(28)
        };
        let muted = if dark {
            egui::Color32::from_gray(150)
        } else {
            egui::Color32::from_gray(105)
        };
        egui::Area::new(egui::Id::NULL.with("server_badge"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -14.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .stroke(egui::Stroke::new(1.0, muted.gamma_multiply(0.35)))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Connected server")
                                .size(11.0)
                                .color(muted),
                        );
                        ui.label(egui::RichText::new(location).strong().color(text));
                        ui.label(
                            egui::RichText::new(&info.ip)
                                .monospace()
                                .size(11.0)
                                .color(muted),
                        );
                        if !info.job_id.is_empty() && ui.small_button("Copy Job ID").clicked() {
                            ui.ctx().copy_text(info.job_id.clone());
                        }
                    });
            });
    }

    /// Adds the finished session to the playtime table. Cheap: one map update and one small
    /// file write per game, never while playing.
    pub fn finish_playtime_session(&mut self) {
        let Some((place, started)) = self.playtime_session.take() else {
            return;
        };
        let secs = started.elapsed().as_secs();
        // Sessions under ten seconds are launches that never got into a game.
        if secs < 10 {
            return;
        }
        let entry = self.playtime.entry(place).or_default();
        entry.seconds = entry.seconds.saturating_add(secs);
        entry.last_played = crate::playtime::now_unix();
        crate::playtime::save(&self.playtime);
    }

    pub fn return_to_launcher(&mut self) {
        // A Server Hop ends one session and starts the next on purpose. The gap between them
        // is exactly what this function reacts to, so it must not raise the launcher over the
        // game that is being joined. The hop window expires on its own if a hop fails.
        if crate::server_hop::hop_in_progress() {
            crate::auth::log("hop: launcher restore suppressed while the hop is in flight");
            return;
        }
        if !self.settings.return_to_launcher_on_leave {
            return;
        }
        // GameEnded is applied here, after the guards, so a suppressed restart leaves the
        // tucked flag set instead of marking the window restored while it stays hidden.
        let action = self.lifecycle.apply(crate::window_lifecycle::Event::GameEnded);
        // A session can also end while the window was minimized or hidden by hand, which
        // leaves `hidden_to_tray` false; bring that window back too. A plain visible window
        // is left exactly where it is.
        if action.is_some() || !self.window_visible {
            self.restore_from_tray();
        }
    }

    pub fn restore_from_tray(&mut self) {
        // The one way out of the menu bar. Clears the tucked state, which is what lets the
        // Dock handler and the visibility watchdog look after the window again.
        let _ = self
            .lifecycle
            .apply(crate::window_lifecycle::Event::OpenLauncher);
        crate::auth::log("window: restoring the launcher");
        self.window_visible = true;
        self.hidden_seen_inactive = false;
        self.pending_start_in_tray_frames = 0;
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Visible(true));
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        // Raise it immediately as well, through AppKit itself. `Visible(true)` can be
        // processed a frame later (or dropped while the app is in the background), and
        // `makeKeyAndOrderFront:` also brings the window in front of a fullscreen Roblox
        // Space. The repeated frames below are kept as a second chance.
        #[cfg(target_os = "macos")]
        crate::tray::show_launcher_window();
        // Raising the window has to happen *after* eframe applied the visibility change,
        // otherwise the window can stay ordered out / behind Roblox. Several frames of
        // re-asserting visibility are cheap and survive a dropped window-server message.
        self.raise_frames = 8;
        self.ctx.request_repaint();
        self.sync_tray_state();
    }

    /// Adopts the HUD switches the tray dispatcher saved, and reports whether that changed
    /// anything this window was showing.
    ///
    /// A click is applied by the tray the moment it happens (`apply_hud_action`), so the
    /// message that reaches the window is a refresh, not a request to toggle. Comparing with
    /// what is already here turns a replayed copy into a no-op: the state it would adopt is
    /// the state this window already has.
    fn adopt_saved_hud(&mut self) -> bool {
        let saved = load_settings();
        let changed = saved.overlay_enabled != self.settings.overlay_enabled
            || saved.overlay_stats_enabled != self.settings.overlay_stats_enabled
            || saved.crosshair_enabled != self.settings.crosshair_enabled
            || saved.party_overlay != self.settings.party_overlay;
        self.settings = saved;
        changed
    }

    pub fn quit_app(&mut self) {
        let _ = self
            .lifecycle
            .apply(crate::window_lifecycle::Event::CloseClicked);
        self.allow_close_exit = true;
        self.tray.shutdown();
        crate::startup_log::close_with_reason(&self.ctx, "user_quit");
        self.ctx.request_repaint();
    }

    /// Marks this frame as having changed something the user can see.
    ///
    /// Repaint requests used to be written at each mutation site, which made a real state
    /// change hard to tell apart from a frame that merely ran. The flag collects them:
    /// `flush_repaint` at the end of the frame turns any number of changes into one request,
    /// and a frame that changed nothing asks for nothing.
    fn mark_dirty(&mut self) {
        self.repaint_dirty.mark();
    }

    /// Requests exactly one repaint if anything changed while this frame was drawn.
    fn flush_repaint(&mut self) {
        if self.repaint_dirty.take() {
            self.ctx.request_repaint();
        }
    }

    pub fn paint_app_background(&self, ctx: &egui::Context) {
        if self.settings.bg_mode == BgMode::ThemeDefault {
            return;
        }
        let screen_rect = ctx.input(|i| i.content_rect());
        if !screen_rect.is_positive() {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::background());
        match self.settings.bg_mode {
            BgMode::ThemeDefault => {}
            BgMode::SolidColor => {
                let [r, g, b] = self.settings.bg_color;
                painter.rect_filled(screen_rect, 0.0, egui::Color32::from_rgb(r, g, b));
            }
            BgMode::Wallpaper => {
                let base = Palette::of(self.settings.dark).bg;
                painter.rect_filled(screen_rect, 0.0, base);
                if let Some((_, tex)) = &self.wallpaper_tex {
                    let img_sz = tex.size_vec2();
                    let uv = if img_sz.x > 0.0 && img_sz.y > 0.0 {
                        let win_aspect = screen_rect.width() / screen_rect.height().max(1.0);
                        let img_aspect = img_sz.x / img_sz.y;
                        if img_aspect > win_aspect {
                            let u_span = (win_aspect / img_aspect).clamp(0.01, 1.0);
                            let u_pad = (1.0 - u_span) * 0.5;
                            egui::Rect::from_min_max(
                                egui::pos2(u_pad, 0.0),
                                egui::pos2(1.0 - u_pad, 1.0),
                            )
                        } else {
                            let v_span = (img_aspect / win_aspect).clamp(0.01, 1.0);
                            let v_pad = (1.0 - v_span) * 0.5;
                            egui::Rect::from_min_max(
                                egui::pos2(0.0, v_pad),
                                egui::pos2(1.0, 1.0 - v_pad),
                            )
                        }
                    } else {
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
                    };
                    painter.image(tex.id(), screen_rect, uv, egui::Color32::WHITE);

                    let alpha = (self.settings.bg_overlay.clamp(0.0, 0.85) * 255.0).round() as u8;
                    if alpha > 0 {
                        let scrim = if self.settings.dark {
                            egui::Color32::from_rgba_unmultiplied(12, 14, 19, alpha)
                        } else {
                            egui::Color32::from_rgba_unmultiplied(248, 250, 252, alpha)
                        };
                        painter.rect_filled(screen_rect, 0.0, scrim);
                    }
                }
            }
        }
    }
}

impl eframe::App for Creblox {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        crate::startup_log::milestone("first_frame");
        // macOS users expect Cmd+Q to really quit, even when the window is set
        // to hide into the menu bar on close.
        #[cfg(target_os = "macos")]
        {
            let quit_shortcut = ui.ctx().input(|i| {
                i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Q)
            });
            if quit_shortcut {
                self.quit_app();
                return;
            }
        }
        // Cmd+K on macOS, Ctrl+K on Windows. It toggles, so the same key closes the palette
        // it opened; Escape is handled inside the palette as well.
        if self.cookie.is_some()
            && ui.ctx().input(|i| i.modifiers.command && i.key_pressed(egui::Key::K))
        {
            self.command_palette_open = !self.command_palette_open;
            if self.command_palette_open {
                self.command_query.clear();
                self.command_selected = 0;
            }
        }
        {
            // Publish "is the window on screen" for the idle animation pacer, but only
            // when it actually changed: this runs on every frame and `insert_temp`
            // allocates each time.
            let visible = self.window_visible;
            let id = egui::Id::NULL.with(crate::telemetry::WINDOW_VISIBLE_KEY);
            let unchanged = ui.ctx().data(|d| d.get_temp::<bool>(id)) == Some(visible);
            if !unchanged {
                ui.ctx().data_mut(|d| d.insert_temp(id, visible));
            }
        }
        // The tray thread forwards menu clicks too; draining the same channel here as
        // well means a click can never be lost because that thread was slow.
        for ev in self.tray.drain_events() {
            let _ = self.tx.send(Msg::TrayAction(ev));
        }
        let polled = self.poll();
        // A message that did not bring the window back (a background fetch finishing while
        // tucked into the menu bar) has nothing to paint. Asking for a frame there would undo
        // the zero-frame idle state for the rest of the game session.
        let tucked = crate::window_lifecycle::hidden_to_tray();
        if polled && (!tucked || self.window_visible) {
            self.mark_dirty();
        }
        self.maybe_auto_update(ui.ctx());
        // How hard is the page being flung? Measured before anything is drawn, then
        // published for the card code, which has no `&mut Creblox` but must skip hover
        // animation, tooltips and preview lookups while cards race past the pointer.
        let (scroll_pts, dt) = ui.ctx().input(|i| {
            (
                i.smooth_scroll_delta.x.abs() + i.smooth_scroll_delta.y.abs(),
                i.stable_dt,
            )
        });
        self.scroll_pace.update(scroll_pts, dt);
        self.fast_scroll = self.scroll_pace.is_fast();
        let fast_scroll_id = crate::ui::widgets::fast_scroll_id();
        if ui.ctx().data(|d| d.get_temp::<bool>(fast_scroll_id)) != Some(self.fast_scroll) {
            ui.ctx()
                .data_mut(|d| d.insert_temp(fast_scroll_id, self.fast_scroll));
        }
        // Adopt at most a couple of the avatar's textures before anything is drawn.
        self.adopt_avatar_textures();
        // There is deliberately no "the game ended, bring the window back" watchdog here:
        // once CREBLOX is tucked into the menu bar only "Open CREBLOX" restores it, so every
        // automatic restore is exactly the behaviour this loop must not have.
        // Remember every inactive moment while CREBLOX is hidden. This used to be sampled
        // only once every three seconds, so a quick click on the Dock/Finder icon could be
        // missed and the window then stayed hidden - which looked like CREBLOX refusing to
        // open. A minimized window is left alone; only a truly hidden window is reopened
        // this way.
        #[cfg(target_os = "macos")]
        if !crate::tray::app_is_active() {
            self.hidden_seen_inactive = true;
        }
        if !self.window_visible {
            let due = self
                .last_window_check
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
            if due {
                self.last_window_check = Some(Instant::now());
                #[cfg(target_os = "macos")]
                {
                    if !crate::window_lifecycle::hidden_to_tray()
                        && crate::tray::app_is_active()
                        && self.hidden_seen_inactive
                    {
                        // Active again after being inactive: a Dock/Finder click on a window
                        // the user hid themselves. A game tuck is never undone this way.
                        self.restore_from_tray();
                    }
                }
            }
        }
        // macOS can drop a Visible(true) while CREBLOX is in the background. The old code
        // then kept `window_visible = true` and never tried again, leaving a running process
        // whose window stayed ordered out: the launcher looked closed, and opening it again
        // only asked that invisible instance to show itself. Check AppKit's real window state
        // and re-apply the restore instead of trusting our own flag.
        #[cfg(target_os = "macos")]
        if self.window_visible
            && self.raise_frames == 0
            && !self.allow_close_exit
            && !crate::window_lifecycle::hidden_to_tray()
            && !ui.ctx().input(|i| i.viewport().close_requested())
        {
            let due = self
                .last_visibility_check
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
            if due {
                self.last_visibility_check = Some(Instant::now());
                if !crate::tray::any_window_visible() {
                    crate::auth::log(
                        "window: AppKit reports no visible window; restoring the launcher",
                    );
                    self.restore_from_tray();
                }
            }
        }
        // If the overlay process died during a game, bring it back: the game is still running
        // and the overlays should be on screen.
        if self.active_roblox_place_id.is_some() || self.roblox_running {
            let due = self
                .last_overlay_check
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5));
            if due {
                self.last_overlay_check = Some(Instant::now());
                if !self.game_overlay.is_running() {
                    self.maybe_show_game_overlay();
                }
            }
        }
        // Position editor: pick up the overlay's answer (Confirm / Esc) and persist it.
        if self.overlay_editing {
            let due = self
                .last_overlay_edit_check
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
            if due {
                self.last_overlay_edit_check = Some(Instant::now());
                if let Some(result) = crate::game_overlay::take_position_result() {
                    self.overlay_editing = false;
                    if result.confirmed {
                        self.settings.overlay_panels = result.panels;
                        // The picture's box, when the editor moved or resized it. It is drawn
                        // from these exact points during live gameplay.
                        if let Some(img) = result.image {
                            self.settings.overlay_image_x = img.x;
                            self.settings.overlay_image_y = img.y;
                            self.settings.overlay_image_w = img.w.max(0) as u16;
                            self.settings.overlay_image_h = img.h.max(0) as u16;
                        }
                        crate::auth::save_settings(&self.settings);
                        self.status = format!(
                            "HUD positions saved ({} panels)",
                            self.settings.overlay_panels.len()
                        );
                    } else {
                        self.status = "HUD position unchanged".to_string();
                    }
                    self.maybe_show_game_overlay();
                    self.sync_tray_state();
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if self.raise_frames > 0 {
            self.raise_frames -= 1;
            // Re-assert visibility every frame: one Visible(true) can be dropped while the
            // app is hidden or minimized, which left a running launcher with no window.
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Visible(true));
            if self.raise_frames == 0 {
                // Make CREBLOX the active app so the window comes forward even when Roblox
                // owns the screen in a fullscreen Space.
                #[cfg(target_os = "macos")]
                crate::tray::activate_app();
            }
            ui.ctx().request_repaint();
        }
        if self.pending_start_in_tray_frames > 0 {
            self.pending_start_in_tray_frames -= 1;
            if self.pending_start_in_tray_frames == 0 {
                self.hide_to_tray(ui.ctx(), false);
            } else {
                ui.ctx().request_repaint();
            }
        }
        // macOS: the red button is a normal quit. Turning it into a tray hide is the "the
        // close button does nothing" complaint, so only the platforms whose tray menu still
        // promises "minimize when clicking Close (X)" keep that interception. Windows does.
        #[cfg(not(target_os = "macos"))]
        if ui.ctx().input(|i| i.viewport().close_requested())
            && !self.allow_close_exit
            && self.settings.tray_enabled
            && self.settings.tray_minimize_on_close
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            let show_tip = !self.tray_minimize_balloon_shown;
            self.tray_minimize_balloon_shown = true;
            self.hide_to_tray(ui.ctx(), show_tip);
        }
        if !self.update_checked {
            self.update_checked = true;
            self.check_updates(false);
        }
        if !self.app_update_checked {
            self.app_update_checked = true;
            if self.settings.auto_check_updates {
                self.check_app_updates(false);
            }
        }
        self.maybe_auto_sync(ui.ctx());
        if matches!(self.page, Page::Settings) {
            let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .filter(|p| !p.as_os_str().is_empty())
                    .collect()
            });
            if let Some(img_path) = dropped.into_iter().find(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| {
                        matches!(
                            e.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "bmp"
                        )
                    })
                    .unwrap_or(false)
            }) {
                let s = img_path.display().to_string();
                self.settings.bg_mode = BgMode::Wallpaper;
                self.settings.bg_wallpaper = s.clone();
                crate::auth::save_settings(&self.settings);
                apply_theme(ui.ctx(), &self.settings);
                self.request_wallpaper_load(s);
            }
        }
        // A menu-bar tuck paints nothing. Skipping the whole egui tree here is what keeps a
        // single watcher message from restarting page animations, skeleton pulses or texture
        // uploads and leaving an invisible launcher drawing frames for the rest of the game.
        if crate::window_lifecycle::hidden_to_tray() && !self.window_visible {
            self.thumb_pixels.clear();
            self.enforce_ram_cache_budget(false);
            return;
        }
        self.paint_app_background(ui.ctx());
        let logged_in = self.cookie.is_some();
        let p = pal(ui);
        let chrome_fill = panel_chrome_fill(ui, &self.settings);
        let central_fill = if self.settings.bg_mode == BgMode::ThemeDefault {
            crate::theme::tokens(ui).canvas
        } else {
            egui::Color32::TRANSPARENT
        };
        let mut acts: Vec<Action> = Vec::new();
        let mut do_search = false;
        let mut toggle_theme = false;
        let mut refresh_auth = false;

        // Left sidebar (only shown when logged in)
        if logged_in {
            let unread_notifs = self.notification_history.iter().filter(|n| !n.read).count();
            egui::Panel::left("nav")
                .resizable(false)
                // Wide enough for "Notifications" at the rail's label size; 78 px clipped the
                // last character of every long item.
                .exact_size(92.0)
                .show_separator_line(self.settings.glass_edition)
                .frame(egui::Frame::new().fill(chrome_fill).inner_margin(4))
                .show(ui, |ui| {
                    ui.add_space(10.0);
                    let page = &self.page;
                    if nav_item(ui, NavIcon::Home, "Home", matches!(page, Page::Home)) {
                        acts.push(Action::Go(Page::Home));
                    }
                    if nav_item(ui, NavIcon::Charts, "Charts", matches!(page, Page::Charts)) {
                        acts.push(Action::Go(Page::Charts));
                    }
                    if nav_item(
                        ui,
                        NavIcon::Profile,
                        "Profile",
                        matches!(page, Page::Profile),
                    ) {
                        acts.push(Action::Go(Page::Profile));
                    }
                    if nav_item(ui, NavIcon::Avatar, "Avatar", matches!(page, Page::Avatar)) {
                        acts.push(Action::Go(Page::Avatar));
                    }
                    if nav_item_badged(
                        ui,
                        NavIcon::Notifications,
                        "Notifications",
                        matches!(page, Page::Notifications),
                        unread_notifs,
                        self.settings.notifications_silent,
                    ) {
                        acts.push(Action::Go(Page::Notifications));
                    }
                    if nav_item(
                        ui,
                        NavIcon::Settings,
                        "Settings",
                        matches!(page, Page::Settings),
                    ) {
                        acts.push(Action::Go(Page::Settings));
                    }
                });
        }

        // Top bar
        egui::Panel::top("top")
            .resizable(false)
            .show_separator_line(self.settings.glass_edition)
            .frame(
                egui::Frame::new()
                    .fill(chrome_fill)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // The OS still shows the app name (window title, Dock, menu bar), but the
                    // launcher window itself stays unbranded.
                    if logged_in {
                        ui.add_space(20.0);
                        let url_btn_reserve = 106.0;
                        // Nothing is drawn to the left of the search box any more, so let
                        // the box give way first instead of pushing the trailing account
                        // controls past the right edge at the minimum window width.
                        let free_w =
                            (ui.available_width() - 200.0 - url_btn_reserve).max(170.0);
                        let search_w = (free_w - 20.0).clamp(150.0, 400.0);
                        let search_pad = ((free_w - search_w) * 0.5).max(8.0);
                        ui.add_space(search_pad);

                        egui::Frame::new()
                            .fill(p.surface_bg)
                            .stroke(egui::Stroke::new(1.2, p.text_border))
                            .corner_radius(18)
                            .inner_margin(egui::Margin::symmetric(14, 6))
                            .show(ui, |ui| {
                                ui.set_width(search_w);
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x = 9.0;
                                    let (search_icon, _) = ui.allocate_exact_size(
                                        egui::vec2(14.0, 14.0),
                                        Sense::hover(),
                                    );
                                    crate::ui::icons::paint(
                                        ui.painter(),
                                        search_icon,
                                        crate::ui::icons::Icon::Search,
                                        p.muted,
                                    );
                                    // Frame padding + magnifier + shortcut chip + gaps.
                                    let edit_w = (search_w - 98.0).max(80.0);
                                    // Fixed height + centred row: the placeholder used to sit
                                    // a pixel or two low next to the magnifier.
                                    let r = ui.add_sized(
                                        egui::vec2(edit_w, 20.0),
                                        egui::TextEdit::singleline(&mut self.search)
                                            .frame(egui::Frame::NONE)
                                            .hint_text("Search games, friends, settings..."),
                                    );
                                    if r.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        do_search = true;
                                    }
                                    if !self.search.is_empty()
                                        && ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new("\u{00D7}")
                                                        .size(12.0)
                                                        .color(p.muted),
                                                )
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                    {
                                        self.search.clear();
                                    }
                                    // A padded keycap instead of a bare 10.5 px glyph run:
                                    // the shortcut reads at a glance without looking squeezed
                                    // against the search field.
                                    let keycap = egui::Frame::new()
                                        .fill(p.surface_bg)
                                        .stroke(egui::Stroke::new(1.0, p.border))
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::symmetric(6, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(if cfg!(target_os = "macos") {
                                                    "\u{2318}K"
                                                } else {
                                                    "Ctrl K"
                                                })
                                                .font(crate::theme::font_tabular(11.0))
                                                .strong()
                                                .color(p.muted),
                                            );
                                        });
                                    let _ = keycap.response.on_hover_text("Open the command palette");
                                });
                            });
                        ui.add_space(8.0);
                        let url_btn = egui::Button::new(
                            RichText::new("+ Game URL")
                                .size(12.5)
                                .strong()
                                .color(p.text),
                        )
                        .fill(p.surface_bg)
                        .stroke(egui::Stroke::new(1.2, p.text_border))
                        .corner_radius(18)
                        .min_size(egui::vec2(0.0, 30.0));
                        if ui
                            .add(url_btn)
                            .on_hover_text(
                                "Manually open, play, or add a Roblox game by URL link or Place ID",
                            )
                            .clicked()
                        {
                            acts.push(Action::OpenManualGame);
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if logged_in {
                            if let Some(prof) = &self.me {
                                let p = pal(ui);
                                let (switch_rect, switch_btn) =
                                    ui.allocate_exact_size(egui::vec2(22.0, 24.0), Sense::click());
                                if switch_btn.hovered() {
                                    ui.painter().rect_filled(switch_rect, 6.0, p.hover_bg);
                                }
                                let c = switch_rect.center();
                                let chev_col = if switch_btn.hovered() {
                                    p.text
                                } else {
                                    p.muted
                                };
                                ui.painter().line_segment(
                                    [egui::pos2(c.x - 4.0, c.y - 1.5), egui::pos2(c.x, c.y + 2.5)],
                                    egui::Stroke::new(1.5, chev_col),
                                );
                                ui.painter().line_segment(
                                    [egui::pos2(c.x, c.y + 2.5), egui::pos2(c.x + 4.0, c.y - 1.5)],
                                    egui::Stroke::new(1.5, chev_col),
                                );
                                let switch_btn = switch_btn.on_hover_text("Accounts & menu");

                                // Avatar, then the name, then the menu chevron: one neat
                                // row with even spacing instead of a name that drifted
                                // left of its picture.
                                let resp = ui
                                    .horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let h = thumb_styled(
                                            ui,
                                            Some(&prof.user.headshot),
                                            egui::vec2(26.0, 26.0),
                                            13,
                                            true,
                                        );
                                        let n = ui
                                            .horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                let l = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&prof.user.name)
                                                            .size(13.5)
                                                            .strong(),
                                                    )
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                );
                                                if prof.user.verified {
                                                    verified_badge_tip(
                                                        ui,
                                                        13.0,
                                                        "Verified Account",
                                                    );
                                                }
                                                l
                                            })
                                            .inner;
                                        (n.clicked() || h.clicked(), n, h)
                                    })
                                    .inner;
                                if resp.0 {
                                    acts.push(Action::Go(Page::Profile));
                                }
                                let active_uid = prof.user.id;
                                let saved_list = &self.saved_accounts;
                                let dark_mode = self.settings.dark;
                                let menu_item = |ui: &mut egui::Ui,
                                                 label: &str,
                                                 col: Option<egui::Color32>|
                                 -> bool {
                                    let w = ui.available_width();
                                    let (rect, r) =
                                        ui.allocate_exact_size(egui::vec2(w, 26.0), Sense::click());
                                    if r.hovered() {
                                        ui.painter().rect_filled(rect, 5.0, p.hover_bg);
                                    }
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 8.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        label,
                                        egui::FontId::proportional(12.5),
                                        crate::theme::text_ink(ui, col.unwrap_or(p.text)),
                                    );
                                    r.clicked()
                                };
                                let mut menu = |ui: &mut egui::Ui| {
                                    ui.set_width(210.0);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    for acc in saved_list.iter() {
                                        let is_cur = acc.id == active_uid;
                                        let (rect, r) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), 38.0),
                                            Sense::click(),
                                        );
                                        if r.hovered() && !is_cur {
                                            ui.painter().rect_filled(rect, 6.0, p.hover_bg);
                                        } else if is_cur {
                                            ui.painter().rect_filled(
                                                rect,
                                                6.0,
                                                p.selected_bg.gamma_multiply(0.55),
                                            );
                                        }
                                        let mut row_ui = ui.new_child(
                                            egui::UiBuilder::new()
                                                .max_rect(rect.shrink2(egui::vec2(6.0, 4.0))),
                                        );
                                        row_ui.horizontal(|ui| {
                                            let _ = thumb_styled(
                                                ui,
                                                Some(&acc.headshot),
                                                egui::vec2(24.0, 24.0),
                                                12,
                                                true,
                                            );
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = -1.0;
                                                ui.label(
                                                    RichText::new(&acc.display).size(12.5).strong(),
                                                );
                                                ui.label(
                                                    RichText::new(format!("@{}", acc.name))
                                                        .size(10.5)
                                                        .color(p.muted),
                                                );
                                            });
                                        });
                                        if is_cur {
                                            ui.painter().circle_filled(
                                                egui::pos2(rect.right() - 12.0, rect.center().y),
                                                3.5,
                                                GREEN,
                                            );
                                        } else if r.clicked() {
                                            acts.push(Action::SwitchAccount(acc.id));
                                            ui.close();
                                        }
                                    }
                                    if menu_item(ui, "+ Add account", Some(p.muted)) {
                                        acts.push(Action::AddAccount);
                                        ui.close();
                                    }
                                    ui.separator();
                                    if menu_item(ui, "Profile", None) {
                                        acts.push(Action::Go(Page::Profile));
                                        ui.close();
                                    }
                                    if menu_item(ui, "Avatar", None) {
                                        acts.push(Action::Go(Page::Avatar));
                                        ui.close();
                                    }
                                    if menu_item(ui, "Settings", None) {
                                        acts.push(Action::Go(Page::Settings));
                                        ui.close();
                                    }
                                    if menu_item(
                                        ui,
                                        if dark_mode { "Light mode" } else { "Dark mode" },
                                        None,
                                    ) {
                                        toggle_theme = true;
                                        ui.close();
                                    }
                                    ui.separator();
                                    if menu_item(ui, "Sign out", Some(RED)) {
                                        acts.push(Action::SignOut);
                                        ui.close();
                                    }
                                };
                                egui::Popup::from_toggle_button_response(&switch_btn)
                                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                    .show(&mut menu);
                                resp.1.context_menu(&mut menu);
                                resp.2.context_menu(&mut menu);

                                ui.add_space(6.0);
                                // Compact active-party chip: the one piece of live state
                                // that should be visible from every page, without opening
                                // Home. Clicking it returns to the party card there.
                                if let Some(party) = &self.party_state {
                                    let count = party.members.len();
                                    let max = party.max.max(count);
                                    let frame = egui::Frame::new()
                                        .fill(p.surface_bg)
                                        .stroke(egui::Stroke::new(1.0, p.border))
                                        .corner_radius(15)
                                        .inner_margin(egui::Margin::symmetric(9, 4))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                let (dot, _) = ui.allocate_exact_size(
                                                    egui::vec2(7.0, 7.0),
                                                    Sense::hover(),
                                                );
                                                ui.painter().circle_filled(
                                                    dot.center(),
                                                    3.5,
                                                    if party.connected { GREEN } else { ORANGE },
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Party {count}/{max}"
                                                    ))
                                                    .font(crate::theme::font_tabular(11.5))
                                                    .color(p.text),
                                                );
                                            });
                                        });
                                    let resp = ui
                                        .interact(
                                            frame.response.rect,
                                            ui.scope_id().with("topbar_party_pill"),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(if party.connected {
                                            "Party connected - open the party card"
                                        } else {
                                            "Party reconnecting - open the party card"
                                        });
                                    if resp.clicked() {
                                        acts.push(Action::Go(Page::Home));
                                    }
                                    ui.add_space(6.0);
                                }
                                let rb_text = match prof.robux {
                                    Some(v) => crate::api::format_commas(v),
                                    None => "--".to_string(),
                                };
                                let rb_gold = if self.settings.dark {
                                    egui::Color32::from_rgb(245, 194, 66)
                                } else {
                                    egui::Color32::from_rgb(184, 126, 8)
                                };
                                let rb_frame = egui::Frame::new()
                                    .fill(p.surface_bg)
                                    .stroke(egui::Stroke::new(1.0, p.border))
                                    .corner_radius(15)
                                    .inner_margin(egui::Margin::symmetric(10, 4))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let (icon_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(15.0, 15.0),
                                                Sense::hover(),
                                            );
                                            draw_robux_icon(
                                                ui.painter(),
                                                icon_rect.center(),
                                                15.0,
                                                rb_gold,
                                            );
                                            ui.label(
                                                RichText::new(&rb_text)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.text),
                                            );
                                        });
                                    });
                                let rb_tip = prof
                                    .robux
                                    .map(|v| {
                                        format!(
                                            "{} Robux available — click to open Transactions",
                                            crate::api::format_commas(v)
                                        )
                                    })
                                    .unwrap_or_else(|| {
                                        "Robux balance unavailable — right-click to refresh"
                                            .to_string()
                                    });
                                let rb_resp = ui
                                    .interact(
                                        rb_frame.response.rect,
                                        ui.scope_id().with("topbar_robux_pill"),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(rb_tip);
                                if rb_resp.clicked() {
                                    acts.push(Action::OpenUrl(
                                        "https://www.roblox.com/transactions".to_string(),
                                    ));
                                }
                                rb_resp.context_menu(|ui| {
                                    if ui.button("Open Transactions").clicked() {
                                        acts.push(Action::OpenUrl(
                                            "https://www.roblox.com/transactions".to_string(),
                                        ));
                                        ui.close();
                                    }
                                    if ui.button("Refresh Balance").clicked() {
                                        refresh_auth = true;
                                        ui.close();
                                    }
                                });
                            }
                        } else {
                            let theme_icon = if self.settings.dark { "Light" } else { "Dark" };
                            let tbtn = egui::Button::new(
                                RichText::new(theme_icon).size(12.0).color(p.muted),
                            )
                            .fill(p.surface_bg)
                            .corner_radius(16);
                            if ui.add(tbtn).on_hover_text("Toggle theme").clicked() {
                                toggle_theme = true;
                            }
                        }
                    });
                });
            });

        // Status bar (only shown when there is an active message)
        if !self.status.is_empty() {
            egui::Panel::bottom("status")
                .resizable(false)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(chrome_fill)
                        .inner_margin(egui::Margin::symmetric(20, 5)),
                )
                .show(ui, |ui| {
                    small_text(ui, &self.status);
                });
        }

        // Page content (central panel always last)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(central_fill)
                    .inner_margin(egui::Margin::symmetric(22, 6)),
            )
            .show(ui, |ui| {
                let mut page_scroll = egui::ScrollArea::vertical()
                    .id_salt("page_scroll")
                    .auto_shrink([false, false]);
                // Clicking the section you are already on takes you back to the top.
                if self.scroll_to_top {
                    page_scroll = page_scroll.vertical_scroll_offset(0.0);
                    self.scroll_to_top = false;
                }
                page_scroll.show(ui, |ui| {
                    if !logged_in {
                        self.page_login(ui, &mut acts);
                    } else {
                        let page_key: (u8, u64) = match &self.page {
                            Page::Home => (0, 0),
                            Page::Charts => (1, self.chart as u64),
                            Page::Search => (2, 0),
                            Page::Game(g) => (3, g.universe_id),
                            Page::Friend(u) => (4, u.id),
                            Page::AddFriend => (5, 0),
                            Page::Profile => (6, 0),
                            Page::Avatar => (7, 0),
                            Page::Notifications => (8, 0),
                            Page::Settings => (9, 0),
                            Page::Login => (10, 0),
                        };
                        let anim_state_id = egui::Id::NULL.with("page_transition_state");
                        let now = ui.input(|i| i.time);
                        let entered_at = ui.ctx().data_mut(|d| {
                            let (prev_k, prev_t) = d
                                .get_temp::<((u8, u64), f64)>(anim_state_id)
                                .unwrap_or((page_key, now));
                            if prev_k != page_key {
                                d.insert_temp(anim_state_id, (page_key, now));
                                now
                            } else {
                                d.insert_temp(anim_state_id, (prev_k, prev_t));
                                prev_t
                            }
                        });
                        // The cross-fade is an animation, so it has to obey the same
                        // setting as every other animation in the app.
                        let raw_t = if self.settings.animations_enabled {
                            ((now - entered_at) as f32 / 0.16).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let ease = 1.0 - (1.0 - raw_t).powi(3);
                        if raw_t < 1.0 {
                            ui.ctx().request_repaint();
                        }
                        if !matches!(self.page, Page::Login) && raw_t < 1.0 {
                            ui.add_space((1.0 - ease) * 6.0);
                            ui.set_opacity(0.45 + 0.55 * ease);
                        }
                        // Take the page out instead of cloning it: the game page carries a
                        // full description, and cloning it every frame was pure churn.
                        let page = std::mem::replace(&mut self.page, Page::Home);
                        match &page {
                            Page::Home => self.page_home(ui, &mut acts),
                            Page::Charts => self.page_charts(ui, &mut acts),
                            Page::Search => self.page_search(ui, &mut acts),
                            Page::Game(g) => self.page_game(ui, g, &mut acts),
                            Page::Friend(u) => self.page_friend(ui, u, &mut acts),
                            Page::AddFriend => self.page_add_friend(ui, &mut acts),
                            Page::Profile => self.page_my_profile(ui, &mut acts),
                            Page::Avatar => self.page_avatar(ui, &mut acts),
                            Page::Notifications => self.page_notifications(ui, &mut acts),
                            Page::Settings => {
                                // Settings changed while a game is running must reach the
                                // live overlay immediately, not only on the next join.
                                // Compare against a snapshot instead of cloning the whole
                                // settings struct (with all its strings) every frame.
                                self.page_settings(ui, &mut acts);
                                if self.settings != self.settings_snapshot {
                                    self.settings_snapshot = self.settings.clone();
                                    self.maybe_show_game_overlay();
                                    self.sync_tray_state();
                                }
                            }
                            Page::Login => self.page_login(ui, &mut acts),
                        }
                        self.page = page;
                    }
                });
            });

        if toggle_theme {
            self.settings.dark = !self.settings.dark;
            crate::auth::save_settings(&self.settings);
            apply_theme(ui.ctx(), &self.settings);
        }
        if refresh_auth {
            self.sync_auth_session(true);
        }
        // The launcher no longer draws the FPS/RAM/CPU dock (those stats live in the
        // in-game overlay), so there is nothing to poll here any more: the RAM budget is
        // simply kept in check.
        self.enforce_ram_cache_budget(false);

        if logged_in {
            self.render_manual_game_modal(ui.ctx());
            self.render_command_palette(ui.ctx(), &mut acts);
        }
        self.render_notifications(ui.ctx(), &mut acts);
        self.render_server_badge(ui.ctx());
        // The inventory modal floats over every page; its clicks join the same action list.
        if self.inventory.is_some() {
            let (mut inv_acts, still_open) = {
                let inv = self.inventory.as_mut().expect("checked above");
                (inv.render(ui.ctx()), inv.open)
            };
            if !still_open {
                self.inventory = None;
            }
            acts.append(&mut inv_acts);
        }

        let hovered_game = acts.iter().find_map(|a| {
            if let Action::HoverGame(uid) = a {
                Some(*uid)
            } else {
                None
            }
        });
        let mut thumb_visible: Vec<u64> = Vec::new();
        let mut thumb_lookahead: Vec<u64> = Vec::new();
        for a in &acts {
            if let Action::ThumbNeeded(id, on_screen) = a {
                if *on_screen {
                    thumb_visible.push(*id);
                } else {
                    thumb_lookahead.push(*id);
                }
            }
        }
        self.queue_thumbs(thumb_visible, thumb_lookahead);
        let hovered_friend = acts.iter().find_map(|a| {
            if let Action::HoverFriend(uid) = a {
                Some(*uid)
            } else {
                None
            }
        });
        self.handle_game_hover(hovered_game, ui.ctx());
        self.handle_friend_hover(hovered_friend, ui.ctx());
        self.poll_friend_stream();
        self.pump_thumbs();

        // Apply clicks after drawing
        let prev_page_disc = std::mem::discriminant(&self.page);
        let prev_page_game_id = match &self.page {
            Page::Game(g) => Some(g.universe_id),
            _ => None,
        };
        for a in acts {
            match a {
                Action::HoverGame(_) | Action::HoverFriend(_) | Action::ThumbNeeded(..) => {}
                Action::StartQuickLogin => self.begin_quick_login(),
                Action::AddAccount => self.begin_quick_login(),
                Action::SwitchAccount(uid) => self.switch_account(uid),
                Action::RemoveAccount(uid) => self.remove_saved_account(uid),
                Action::SignOut => self.sign_out(),
                Action::KillRobloxProcesses => {
                    let killed = kill_all_roblox_processes();
                    if killed > 0 {
                        self.status = format!("Closed {killed} Roblox process(es).");
                    } else {
                        self.status = "No background Roblox processes found.".to_string();
                    }
                }
                Action::OpenUrl(u) => {
                    if let Err(e) = open::that(&u) {
                        self.status = format!("Error: {e}");
                    }
                }
                Action::ViewInventory(uid, name) => {
                    let is_self = self.me.as_ref().is_some_and(|p| p.user.id == uid);
                    self.inventory = Some(crate::ui::page_inventory::InventoryView::new(
                        uid,
                        name,
                        is_self,
                        self.cookie.clone(),
                    ));
                }
                _ if !self.cookie.is_some() => {}
                Action::Go(p) => {
                    if !matches!(p, Page::Login) {
                        self.cancel_quick_login();
                    }
                    if matches!(p, Page::Avatar) {
                        self.ensure_avatar_loaded();
                    }
                    if matches!(p, Page::Profile) {
                        self.ensure_my_profile_loaded();
                    }
                    let reclicking_home =
                        matches!(p, Page::Home) && matches!(self.page, Page::Home);
                    if !reclicking_home && matches!(p, Page::Home | Page::Charts) {
                        if Self::is_stale(
                            &self.last_sorts_sync,
                            &self.sorts_sync_started,
                            Duration::from_secs(12),
                        ) {
                            self.sync_sorts(false);
                        }
                        if Self::is_stale(
                            &self.last_saved_sync,
                            &self.saved_sync_started,
                            Duration::from_secs(12),
                        ) {
                            self.sync_saved(false);
                        }
                        if Self::is_stale(
                            &self.last_auth_sync,
                            &self.auth_sync_started,
                            Duration::from_secs(12),
                        ) {
                            self.sync_auth_session(false);
                        }
                    }
                    self.page = p;
                    // Section click always lands at the first position, whether it switches
                    // page or re-opens the one you are already on.
                    self.scroll_to_top = true;
                    if reclicking_home {
                        self.status = "Refreshing home...".to_string();
                        self.force_refresh_games();
                    }
                }
                Action::RefreshGames => self.force_refresh_games(),
                Action::ChartRetry => {
                    self.chart_feed.clear_error();
                    self.request_chart_more();
                }
                Action::RefreshMyProfile => {
                    self.my_profile = None;
                    self.my_profile_err = None;
                    // "Refresh profile" must bypass the cache TTL and hit the network.
                    if let Some(me) = &self.me {
                        self.profile_cache.remove(me.user.id);
                    }
                    self.ensure_my_profile_loaded();
                }
                Action::SaveBio(bio) => {
                    if let Some(cookie) = self.cookie.clone() {
                        self.profile_saving_bio = true;
                        self.profile_save_err = None;
                        let bio_clone = bio.clone();
                        self.spawn(move || {
                            let res = update_user_description(&cookie, &bio_clone);
                            Msg::BioSaved(res)
                        });
                    }
                }
                Action::SelectAvatarTab(tab) => {
                    self.avatar_tab = tab;
                    self.ensure_avatar_tab_loaded(tab);
                }
                Action::RefreshAvatar => {
                    self.load_avatar();
                    self.avatar_3d.loaded_user_id = None;
                    self.load_avatar_3d();
                    if let Some((uid, cookie)) =
                        self.me.as_ref().map(|p| p.user.id).zip(self.cookie.clone())
                    {
                        self.avatar_seq += 1;
                        self.avatar_pending += 1;
                        let seq = self.avatar_seq;
                        self.spawn(move || {
                            Msg::AvatarApplied(
                                seq,
                                finish_avatar_update(
                                    uid,
                                    &cookie,
                                    "Refreshed avatar preview.".to_string(),
                                ),
                            )
                        });
                    }
                }
                Action::RefreshAvatarTab(tab) => match tab {
                    AvatarTab::Wearing | AvatarTab::Body => self.load_avatar(),
                    AvatarTab::Outfits => {
                        self.avatar_outfits = None;
                        self.avatar_outfits_page = 1;
                        self.avatar_outfits_more = false;
                        self.load_avatar_tab(tab, false);
                    }
                    t => {
                        self.avatar_items.remove(&t);
                        self.avatar_cursors.remove(&t);
                        self.load_avatar_tab(t, false);
                    }
                },
                Action::LoadMoreAvatarTab(tab) => {
                    self.load_avatar_tab(tab, true);
                }
                Action::ToggleWearAsset(item) => {
                    // Zero-latency: the clicked set is the worn set on this very frame. The
                    // network is a debounced background concern (`flush_avatar_equip`).
                    let (equipped, wearing) = {
                        let sync = &mut self.avatar_sync;
                        let equipped = sync.toggle(&item, Instant::now());
                        (equipped, sync.desired.clone())
                    };
                    if let Some(st) = &mut self.avatar_state {
                        st.wearing = wearing;
                    }
                    self.avatar_err = None;
                    // The viewport follows the click on this frame: a worn item is hidden and
                    // an unworn one is shown from memory, its own mesh, or - for an item this
                    // session has never drawn - as soon as that mesh lands.
                    self.refresh_avatar_scene();
                    // Animation items preview immediately on the 3D avatar, on top of the
                    // normal equip sync.
                    if let Some(kind) = crate::avatar_anim::AnimationKind::from_asset(
                        item.asset_type_id,
                        &item.asset_type_name,
                    ) {
                        self.avatar_3d.anim.play(kind);
                        self.ctx.request_repaint();
                    }
                    self.status = if equipped {
                        format!("Equipped {}", item.name)
                    } else {
                        format!("Removed {}", item.name)
                    };
                    // Wake up when the debounce expires, even if nothing else repaints.
                    self.ctx
                        .request_repaint_after(crate::avatar_sync::EQUIP_DEBOUNCE);
                }
                Action::PrefetchWearAsset(id) => {
                    // Hovering a card starts its mesh download, so the click is instant. One
                    // request per item: the scene remembers what is cached, on its way, or
                    // has no mesh at all.
                    if id != 0 && self.avatar_3d.scene.prefetch(id) {
                        self.spawn(move || {
                            Msg::AvatarAssetMesh(id, fetch_asset_overlay(id))
                        });
                    }
                }
                Action::UnequipAccessories => {
                    self.avatar_sync.retain_where(
                        |a| !matches!(a.asset_type_id, 8 | 41..=47),
                        Instant::now(),
                    );
                    let wearing = self.avatar_sync.desired.clone();
                    if let Some(st) = &mut self.avatar_state {
                        st.wearing = wearing;
                    }
                    self.avatar_err = None;
                    self.refresh_avatar_scene();
                    self.status = "Removed hats & accessories.".to_string();
                    self.ctx
                        .request_repaint_after(crate::avatar_sync::EQUIP_DEBOUNCE);
                }
                Action::WearOutfit(outfit) => {
                    if let (Some(uid), Some(cookie)) =
                        (self.me.as_ref().map(|p| p.user.id), self.cookie.clone())
                    {
                        self.avatar_err = None;
                        self.avatar_seq += 1;
                        self.avatar_pending += 1;
                        let seq = self.avatar_seq;
                        self.status = format!("Applying outfit \"{}\"...", outfit.name);
                        self.spawn(move || {
                            Msg::AvatarApplied(seq, apply_wear_outfit(uid, &cookie, &outfit))
                        });
                    }
                }
                Action::SaveOutfit(name) => {
                    if let Some(cookie) = self.cookie.clone() {
                        if !self.avatar_outfit_saving {
                            self.avatar_err = None;
                            self.avatar_outfit_saving = true;
                            self.status = format!("Saving outfit \"{}\"...", name.trim());
                            let state = self.avatar_state.clone();
                            let palette = self.avatar_palette.clone();
                            self.spawn(move || {
                                Msg::OutfitActionDone(create_avatar_outfit(
                                    &cookie, &name, state, &palette,
                                ))
                            });
                        }
                    }
                }
                Action::DeleteOutfit(outfit) => {
                    if let Some(cookie) = self.cookie.clone() {
                        if !self.avatar_outfit_saving {
                            self.avatar_err = None;
                            self.avatar_outfit_saving = true;
                            self.status = format!("Deleting outfit \"{}\"...", outfit.name);
                            self.spawn(move || {
                                Msg::OutfitActionDone(delete_avatar_outfit(&cookie, &outfit))
                            });
                        }
                    }
                }
                Action::SetAvatarType(rig) => {
                    if let (Some(uid), Some(cookie)) =
                        (self.me.as_ref().map(|p| p.user.id), self.cookie.clone())
                    {
                        if let Some(st) = &mut self.avatar_state {
                            st.avatar_type = rig.clone();
                        }
                        self.avatar_err = None;
                        self.avatar_seq += 1;
                        self.avatar_pending += 1;
                        let seq = self.avatar_seq;
                        self.status = format!("Switched rig to {rig} — syncing render...");
                        self.spawn(move || {
                            Msg::AvatarApplied(seq, apply_avatar_type(uid, &cookie, &rig))
                        });
                    }
                }
                Action::SetBodyColorId(color_id) => {
                    if let (Some(uid), Some(cookie)) =
                        (self.me.as_ref().map(|p| p.user.id), self.cookie.clone())
                    {
                        if let Some(st) = &mut self.avatar_state {
                            let mut colors = st.colors;
                            match self.avatar_color_target {
                                BodyColorTarget::All => {
                                    colors = BodyColors {
                                        head: color_id,
                                        torso: color_id,
                                        right_arm: color_id,
                                        left_arm: color_id,
                                        right_leg: color_id,
                                        left_leg: color_id,
                                    };
                                }
                                BodyColorTarget::Head => colors.head = color_id,
                                BodyColorTarget::Torso => colors.torso = color_id,
                                BodyColorTarget::LeftArm => colors.left_arm = color_id,
                                BodyColorTarget::RightArm => colors.right_arm = color_id,
                                BodyColorTarget::LeftLeg => colors.left_leg = color_id,
                                BodyColorTarget::RightLeg => colors.right_leg = color_id,
                            }
                            st.colors = colors;
                            self.avatar_err = None;
                            self.avatar_seq += 1;
                            self.avatar_pending += 1;
                            let seq = self.avatar_seq;
                            self.status = "Updating skin tone...".to_string();
                            self.spawn(move || {
                                Msg::AvatarApplied(seq, apply_body_colors(uid, &cookie, colors))
                            });
                        }
                    }
                }
                Action::ApplyAvatarScales => {
                    if let (Some(st), Some(uid), Some(cookie)) = (
                        self.avatar_state.as_ref(),
                        self.me.as_ref().map(|p| p.user.id),
                        self.cookie.clone(),
                    ) {
                        let scales = st.scales;
                        self.avatar_err = None;
                        self.avatar_seq += 1;
                        self.avatar_pending += 1;
                        let seq = self.avatar_seq;
                        self.status = "Updating avatar scales...".to_string();
                        self.spawn(move || {
                            Msg::AvatarApplied(seq, apply_avatar_scales(uid, &cookie, scales))
                        });
                    }
                }
                Action::ResetAvatarScales => {
                    if let (Some(uid), Some(cookie)) =
                        (self.me.as_ref().map(|p| p.user.id), self.cookie.clone())
                    {
                        let scales = AvatarScales {
                            height: 1.0,
                            width: 1.0,
                            head: 1.0,
                            depth: 1.0,
                            proportion: 0.0,
                            body_type: 0.0,
                        };
                        if let Some(st) = &mut self.avatar_state {
                            st.scales = scales;
                        }
                        self.avatar_err = None;
                        self.avatar_seq += 1;
                        self.avatar_pending += 1;
                        let seq = self.avatar_seq;
                        self.status = "Resetting avatar scales...".to_string();
                        self.spawn(move || {
                            Msg::AvatarApplied(seq, apply_avatar_scales(uid, &cookie, scales))
                        });
                    }
                }
                Action::DismissAvatarErr => {
                    self.avatar_err = None;
                }
                Action::GoChart(i) => {
                    self.chart = i;
                    self.page = Page::Charts;
                    if Self::is_stale(
                        &self.last_sorts_sync,
                        &self.sorts_sync_started,
                        Duration::from_secs(12),
                    ) {
                        self.sync_sorts(false);
                    }
                }
                Action::Open(g) => {
                    if self
                        .active_private_server
                        .as_ref()
                        .is_some_and(|(uid, _, _)| *uid != g.universe_id)
                    {
                        self.active_private_server = None;
                    }
                    self.open_game_details(g);
                }
                Action::SelectGameTab(tab) => {
                    self.game_tab = tab;
                    if let Page::Game(g) = &self.page {
                        let uid = g.universe_id;
                        let pid = g.place_id;
                        let need_passes = tab == GameTab::Store
                            && !self
                                .game_extra
                                .as_ref()
                                .is_some_and(|e| e.universe_id == uid && e.passes_loaded);
                        let need_servers = tab == GameTab::Servers
                            && !self
                                .game_extra
                                .as_ref()
                                .is_some_and(|e| e.universe_id == uid && e.servers_loaded);
                        if need_passes {
                            self.load_game_passes(uid);
                        }
                        if need_servers {
                            self.load_game_servers(uid, pid, false);
                        }
                    }
                }
                Action::GameMediaStep(delta) => {
                    let len = self.game_extra.as_ref().map(|e| e.media.len()).unwrap_or(0);
                    if len > 1 {
                        let n = len as isize;
                        self.game_media_idx = ((self.game_media_idx as isize + delta as isize)
                            .rem_euclid(n)) as usize;
                        self.request_shown_gallery_thumb();
                    }
                }
                Action::GameMediaSelect(idx) => {
                    self.game_media_idx = idx;
                    self.request_shown_gallery_thumb();
                }
                Action::JoinServer(pid, job_id) => {
                    self.status = "Getting launch ticket for server...".to_string();
                    self.record_recent_place_id(pid);
                    self.note_discord_game_launch(pid, None);
                    self.launch_server(pid, job_id);
                }
                Action::VoteGame(uid, vote) => {
                    if let Some(cookie) = self.cookie.clone() {
                        let prev = self
                            .game_extra
                            .as_ref()
                            .filter(|e| e.universe_id == uid)
                            .and_then(|e| e.user_vote);
                        if let Some(ex) = &mut self.game_extra {
                            if ex.universe_id == uid {
                                ex.user_vote = vote;
                            }
                        }
                        if let Page::Game(g) = &mut self.page {
                            if g.universe_id == uid {
                                match (prev, vote) {
                                    (Some(true), Some(false)) => {
                                        g.up = g.up.saturating_sub(1);
                                        g.down = g.down.saturating_add(1);
                                    }
                                    (Some(false), Some(true)) => {
                                        g.down = g.down.saturating_sub(1);
                                        g.up = g.up.saturating_add(1);
                                    }
                                    (None, Some(true)) => g.up = g.up.saturating_add(1),
                                    (None, Some(false)) => g.down = g.down.saturating_add(1),
                                    (Some(true), None) => g.up = g.up.saturating_sub(1),
                                    (Some(false), None) => g.down = g.down.saturating_sub(1),
                                    _ => {}
                                }
                            }
                        }
                        self.spawn(move || {
                            Msg::GameVoteDone(uid, vote, vote_game(uid, vote, &cookie))
                        });
                    }
                }
                Action::RefreshServers(uid, pid) => {
                    // Keep the loaded servers on screen while the new list is fetched:
                    // emptying it collapsed the page and threw the scroll position away.
                    self.load_game_servers(uid, pid, false);
                }
                Action::LoadMoreServers(uid, pid) => {
                    self.load_game_servers(uid, pid, true);
                }
                Action::OpenAddFriend => {
                    if !matches!(self.page, Page::AddFriend) {
                        self.back = self.page.clone();
                    }
                    self.page = Page::AddFriend;
                    if !self.social_lists.contains_key(&SocialTab::Requests)
                        && !self.social_loading.contains(&SocialTab::Requests)
                    {
                        self.load_social_tab(SocialTab::Requests, false);
                    }
                    let tab = self.social_tab;
                    if tab != SocialTab::Requests
                        && tab != SocialTab::Friends
                        && !self.social_lists.contains_key(&tab)
                        && !self.social_loading.contains(&tab)
                    {
                        self.load_social_tab(tab, false);
                    }
                }
                Action::SelectSocialTab(tab) => {
                    self.social_tab = tab;
                    if tab != SocialTab::Friends
                        && !self.social_lists.contains_key(&tab)
                        && !self.social_loading.contains(&tab)
                    {
                        self.load_social_tab(tab, false);
                    }
                }
                Action::RefreshSocialTab(tab) => {
                    self.load_social_tab(tab, false);
                }
                Action::LoadMoreSocialTab(tab) => {
                    self.load_social_tab(tab, true);
                }
                Action::AcceptFriendRequest(uid, uname) => {
                    if self.social_responding.insert(uid) {
                        if let Some(cookie) = self.cookie.clone() {
                            self.status = format!("Accepting @{uname}...");
                            self.spawn(move || Msg::FriendRequestResponded {
                                uid,
                                uname,
                                accepted: true,
                                res: respond_friend_request_api(uid, true, &cookie),
                            });
                        } else {
                            self.social_responding.remove(&uid);
                        }
                    }
                }
                Action::DeclineFriendRequest(uid, uname) => {
                    if self.social_responding.insert(uid) {
                        if let Some(cookie) = self.cookie.clone() {
                            self.status = format!("Declining @{uname}...");
                            self.spawn(move || Msg::FriendRequestResponded {
                                uid,
                                uname,
                                accepted: false,
                                res: respond_friend_request_api(uid, false, &cookie),
                            });
                        } else {
                            self.social_responding.remove(&uid);
                        }
                    }
                }
                Action::SearchUsers(q) => {
                    let q = q.trim().to_string();
                    if !q.is_empty() {
                        let cookie = self.cookie.clone();
                        let sid = self.sid.clone();
                        self.friend_searched = q.clone();
                        self.friend_searching = true;
                        self.friend_search_loading_more = false;
                        self.friend_search_cursor = None;
                        self.friend_search_results = None;
                        self.friend_search_verified.clear();
                        self.spawn(move || {
                            Msg::FriendSearchResult(
                                false,
                                search_users_api(&q, None, &sid, cookie.as_deref()),
                            )
                        });
                    }
                }
                Action::LoadMoreUsers => {
                    if !self.friend_search_loading_more && self.friend_search_cursor.is_some() {
                        let q = self.friend_searched.clone();
                        let cursor = self.friend_search_cursor.clone();
                        let cookie = self.cookie.clone();
                        let sid = self.sid.clone();
                        self.friend_search_loading_more = true;
                        self.spawn(move || {
                            Msg::FriendSearchResult(
                                true,
                                search_users_api(&q, cursor.as_deref(), &sid, cookie.as_deref()),
                            )
                        });
                    }
                }
                Action::SendFriendRequest(uid, uname) => {
                    self.friend_sent.insert(uid);
                    if let Some(cookie) = self.cookie.clone() {
                        self.status = format!("Sending friend request to @{uname}...");
                        self.spawn(move || {
                            Msg::FriendRequestDone(
                                uid,
                                uname,
                                send_friend_request_api(uid, &cookie),
                            )
                        });
                    }
                }
                Action::OpenFriend(user) => {
                    if !matches!(self.page, Page::Friend(_)) {
                        self.back = self.page.clone();
                    }
                    self.open_friend_profile(user);
                }
                Action::Play(g) => {
                    // A bypass belongs to one launch only; an ordinary Play must never
                    // inherit a stale one.
                    crate::netproxy::clear_proxy_bypass();
                    self.play(&g);
                }
                Action::PlayWithoutProxy(g) => {
                    if self.cookie.is_none() {
                        self.status = "Sign in to launch a game".to_string();
                    } else {
                        crate::netproxy::request_proxy_bypass(g.place_id);
                        self.status = format!("Launching {} without the proxy...", g.name);
                        self.play(&g);
                    }
                }
                Action::JoinBestServer(g) => {
                    if self.cookie.is_none() {
                        self.status = "Sign in to join the best server".to_string();
                    } else {
                        self.note_discord_game_launch(g.place_id, Some(g.clone()));
                        self.record_recent_game(g.clone());
                        self.matchmaker_launch(g.place_id, g.name.clone());
                    }
                }
                Action::SkipServer(job_id) => {
                    if crate::matchmaker::add_skip(&mut self.settings.matchmaker_skip, &job_id) {
                        crate::auth::save_settings(&self.settings);
                        self.status = format!(
                            "Matchmaker will skip this server from now on ({} skipped)",
                            self.settings.matchmaker_skip.len()
                        );
                    } else {
                        self.status = "That Job ID is already skipped".to_string();
                    }
                }
                Action::InviteToParty(user) => self.party_invite_friend(&user),
                Action::JoinPlace(pid) => {
                    self.status = "Joining friend...".to_string();
                    self.record_recent_place_id(pid);
                    self.note_discord_game_launch(pid, None);
                    self.launch_place_id(pid);
                }
                Action::JoinPrivateServer(pid, code) => {
                    self.status = "Joining private server...".to_string();
                    let known_game = match &self.page {
                        Page::Game(g) if g.place_id == pid => Some(g.clone()),
                        _ => None,
                    };
                    if let Some(ref g) = known_game {
                        self.record_recent_game(g.clone());
                    } else {
                        self.record_recent_place_id(pid);
                    }
                    self.note_discord_game_launch(pid, known_game);
                    self.launch_private_server(pid, code);
                }
                Action::OpenManualGame => {
                    self.manual_game_open = true;
                    self.manual_game_err = None;
                    self.manual_game_loading = false;
                    self.manual_game_focus_requested = true;
                }
                Action::ToggleFav(g) => self.toggle_fav(&g),
            }
        }
        if do_search && self.cookie.is_some() {
            self.start_search();
        }
        let next_page_game_id = match &self.page {
            Page::Game(g) => Some(g.universe_id),
            _ => None,
        };
        if std::mem::discriminant(&self.page) != prev_page_disc
            || next_page_game_id != prev_page_game_id
        {
            // Switching pages is not a scroll: starting the new page calm means its first
            // cards keep their hover effects instead of inheriting the previous fling.
            self.scroll_pace.reset();
            self.sync_discord_presence();
        }
        // The single repaint point for the frame: everything that changed above lands here,
        // and an idle frame (no input, no messages, no animation) requests nothing.
        self.flush_repaint();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A system proxy must never outlive the process that applied it.
        crate::netproxy::controller().shutdown();
        self.watcher_stop.store(true, Ordering::Relaxed);
        self.auto_close_flag.store(false, Ordering::Relaxed);
        self.tray.shutdown();
        self.discord_rpc.shutdown();
        if self.settings.auto_close_roblox {
            close_tray_roblox_processes();
        }
        if let Some(staged) = self.app_staged_patch.take() {
            launch_quiet_apply_on_exit(&staged);
        }
    }
}

#[cfg(test)]
mod repaint_flag_tests {
    use super::RepaintFlag;

    #[test]
    fn a_frame_asks_for_one_repaint_only_when_it_changed() {
        let mut flag = RepaintFlag::default();
        assert!(!flag.take(), "a clean frame must not ask for another frame");
        flag.mark();
        flag.mark();
        assert!(flag.take(), "a changed frame asks for exactly one frame");
        assert!(!flag.take(), "the request is consumed, not repeated");
    }
}
