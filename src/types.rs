use crate::avatar_3d;
use crate::video_preview;
use eframe::egui::{self, Color32};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub use crate::settings::{BgMode, Settings, TextColorMode};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    pub universe_id: u64,
    pub place_id: u64,
    pub name: String,
    pub creator: String,
    pub creator_verified: bool,
    pub playing: u64,
    pub up: u64,
    pub down: u64,
    pub description: String,
    /// Card labels, formatted once when the game is parsed (`chart_feed::fill_labels`) so a
    /// drawn row never formats numbers: `players_text` is "1.2K" and `rating_text` is "87%".
    pub players_text: String,
    pub rating_text: String,
}

impl Game {
    pub fn rating(&self) -> String {
        let total = self.up + self.down;
        if total == 0 {
            "--".to_string()
        } else {
            format!("{}%", self.up * 100 / total)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Sort {
    pub title: String,
    pub games: Vec<Game>,
}

#[derive(Clone, Debug)]
pub struct ResolvedGameLink {
    pub game: Game,
    pub place_id: u64,
    pub private_server_code: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ManualGameIntent {
    Open,
    Favorite,
    Play,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameTab {
    About,
    Store,
    Servers,
}

impl GameTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::About => "About",
            Self::Store => "Store",
            Self::Servers => "Servers",
        }
    }
}

#[derive(Clone, Debug)]
pub struct GamePassItem {
    pub id: u64,
    pub name: String,
    pub description: String,
    pub price: Option<u64>,
    pub is_for_sale: bool,
    pub is_owned: bool,
    pub thumb: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ServerSort {
    #[default]
    Default,
    LowestPing,
    FewestPlayers,
    MostPlayers,
    HighestFps,
}

impl ServerSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::LowestPing => "Lowest Ping",
            Self::FewestPlayers => "Fewest Players",
            Self::MostPlayers => "Most Players",
            Self::HighestFps => "Highest FPS",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ServerItem {
    pub id: String,
    pub playing: u64,
    pub max_players: u64,
    pub ping: Option<u64>,
    pub fps: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct GameExtra {
    pub universe_id: u64,
    pub verified_creator: bool,
    pub favorites: u64,
    pub visits: u64,
    pub max_players: u64,
    pub created: String,
    pub updated: String,
    pub genre: String,
    pub subgenre: String,
    pub maturity_short: String,
    pub maturity_detail: String,
    pub voice_chat: Option<bool>,
    pub camera: Option<bool>,
    pub is_favorited_api: Option<bool>,
    pub can_vote: bool,
    pub user_vote: Option<bool>,
    pub media: Vec<String>,
    pub preview_video_id: Option<u64>,
    pub passes: Vec<GamePassItem>,
    pub passes_loaded: bool,
    pub servers: Vec<ServerItem>,
    pub servers_cursor: Option<String>,
    pub servers_loaded: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct User {
    pub id: u64,
    pub name: String,
    pub display: String,
    pub headshot: String,
    pub presence: u8,
    pub location: String,
    pub place_id: Option<u64>,
    pub verified: bool,
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub user: User,
    pub friends: u64,
    pub avatar: String,
    pub robux: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct AvatarAsset {
    pub id: u64,
    pub name: String,
    pub asset_type_id: u64,
    pub asset_type_name: String,
    pub thumb: String,
    pub meta: Option<Value>,
    pub creator_name: String,
    pub creator_verified: bool,
    pub price: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvatarScales {
    pub height: f32,
    pub width: f32,
    pub head: f32,
    pub depth: f32,
    pub proportion: f32,
    pub body_type: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyColors {
    pub head: u64,
    pub torso: u64,
    pub right_arm: u64,
    pub left_arm: u64,
    pub right_leg: u64,
    pub left_leg: u64,
}

#[derive(Clone, Debug)]
pub struct OutfitItem {
    pub id: u64,
    pub name: String,
    pub thumb: String,
    pub is_editable: bool,
}

#[derive(Clone, Debug)]
pub struct PaletteColor {
    pub id: u64,
    pub name: String,
    pub color: Color32,
}

#[derive(Clone, Debug)]
pub struct AvatarState {
    pub avatar_type: String,
    pub scales: AvatarScales,
    pub colors: BodyColors,
    pub wearing: Vec<AvatarAsset>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AvatarTab {
    Wearing,
    Outfits,
    Accessories,
    Hair,
    Shirts,
    Pants,
    TShirts,
    Layered,
    Faces,
    BodyParts,
    Animations,
    Body,
}

impl AvatarTab {
    pub const ALL: [Self; 12] = [
        Self::Wearing,
        Self::Outfits,
        Self::Accessories,
        Self::Hair,
        Self::Shirts,
        Self::Pants,
        Self::TShirts,
        Self::Layered,
        Self::Faces,
        Self::BodyParts,
        Self::Animations,
        Self::Body,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Wearing => "Wearing",
            Self::Outfits => "Outfits",
            Self::Accessories => "Accessories",
            Self::Hair => "Hair",
            Self::Shirts => "Shirts",
            Self::Pants => "Pants",
            Self::TShirts => "T-Shirts",
            Self::Layered => "Layered",
            Self::Faces => "Faces & Heads",
            Self::BodyParts => "Body Parts",
            Self::Animations => "Animations",
            Self::Body => "Body & Skin",
        }
    }

    pub fn inventory_query(self) -> Option<&'static str> {
        match self {
            Self::Accessories => Some(
                "Hat,FaceAccessory,NeckAccessory,ShoulderAccessory,FrontAccessory,BackAccessory,WaistAccessory",
            ),
            Self::Hair => Some("HairAccessory"),
            Self::Shirts => Some("Shirt"),
            Self::Pants => Some("Pants"),
            Self::TShirts => Some("TShirt"),
            Self::Layered => Some(
                "ShirtAccessory,TShirtAccessory,PantsAccessory,JacketAccessory,SweaterAccessory,ShortsAccessory,LeftShoeAccessory,RightShoeAccessory,DressSkirtAccessory",
            ),
            Self::Faces => Some("Face,DynamicHead"),
            Self::BodyParts => Some("Head,DynamicHead,Torso,LeftArm,RightArm,LeftLeg,RightLeg"),
            Self::Animations => Some(
                "IdleAnimation,WalkAnimation,RunAnimation,JumpAnimation,FallAnimation,ClimbAnimation,SwimAnimation",
            ),
            Self::Wearing | Self::Outfits | Self::Body => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPartFilter {
    All,
    Head,
    Torso,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

impl BodyPartFilter {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Head,
        Self::Torso,
        Self::LeftArm,
        Self::RightArm,
        Self::LeftLeg,
        Self::RightLeg,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Head => "Heads",
            Self::Torso => "Torsos",
            Self::LeftArm => "L Arms",
            Self::RightArm => "R Arms",
            Self::LeftLeg => "L Legs",
            Self::RightLeg => "R Legs",
        }
    }

    pub fn matches(self, asset: &AvatarAsset) -> bool {
        let tid = asset.asset_type_id;
        let tname = asset.asset_type_name.as_str();
        match self {
            Self::All => true,
            Self::Head => matches!(tid, 17 | 79) || tname == "Head" || tname == "DynamicHead",
            Self::Torso => tid == 27 || tname == "Torso",
            Self::LeftArm => tid == 29 || tname == "LeftArm" || tname == "Left Arm",
            Self::RightArm => tid == 28 || tname == "RightArm" || tname == "Right Arm",
            Self::LeftLeg => tid == 30 || tname == "LeftLeg" || tname == "Left Leg",
            Self::RightLeg => tid == 31 || tname == "RightLeg" || tname == "Right Leg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutfitFilter {
    All,
    Saved,
    Characters,
}

impl OutfitFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Saved, Self::Characters];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Saved => "Saved",
            Self::Characters => "Characters",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyColorTarget {
    All,
    Head,
    Torso,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

impl BodyColorTarget {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Head,
        Self::Torso,
        Self::LeftArm,
        Self::RightArm,
        Self::LeftLeg,
        Self::RightLeg,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Head => "Head",
            Self::Torso => "Torso",
            Self::LeftArm => "L Arm",
            Self::RightArm => "R Arm",
            Self::LeftLeg => "L Leg",
            Self::RightLeg => "R Leg",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct OmniHome {
    pub continue_refs: Option<Vec<crate::home_hydrate::OmniGameRef>>,
    pub topics: Vec<(String, Vec<u64>)>,
}

#[derive(Clone, Debug, Default)]
pub struct SavedSyncData {
    pub remote_recent: Option<Vec<Game>>,
    pub fallback_recent: Option<Vec<Game>>,
    pub remote_favs: Option<Vec<Game>>,
    pub fallback_favs: Option<Vec<Game>>,
}

#[derive(Clone, Debug, Default)]
pub struct UserSearchPage {
    pub users: Vec<User>,
    pub verified: HashSet<u64>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PlayerBadge {
    pub id: u64,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub awarded_date: String,
}

/// Which sections of a [`FriendProfile`] have arrived from Roblox. A profile opened from
/// memory is a seeded header with every flag false; the page draws a skeleton for any
/// section that has not landed yet, instead of claiming the user has no badges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileSections {
    pub info: bool,
    pub friends: bool,
    pub followers: bool,
    pub following: bool,
    pub avatar: bool,
    pub wearing: bool,
    pub badges: bool,
    pub creations: bool,
    pub favorites: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FriendProfile {
    pub user: User,
    pub description: String,
    pub created: String,
    pub verified: bool,
    pub friends: u64,
    pub followers: u64,
    pub following: u64,
    pub avatar: String,
    pub playing_game: Option<Game>,
    pub experiences: Vec<Game>,
    pub favorites: Vec<Game>,
    pub badges: Vec<PlayerBadge>,
    pub currently_wearing: Vec<AvatarAsset>,
    /// What has actually been fetched, so the page can skeleton the rest.
    pub sections: ProfileSections,
}

#[derive(Clone, Copy)]
pub struct CardPreview<'a> {
    pub universe_id: u64,
    pub texture: Option<&'a egui::TextureHandle>,
    pub is_loading: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavIcon {
    Home,
    Charts,
    Profile,
    Avatar,
    Notifications,
    Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Home,
    Charts,
    Search,
    Game(Game),
    Friend(User),
    AddFriend,
    Profile,
    Avatar,
    Notifications,
    Settings,
    Login,
}

pub struct QuickLoginState {
    pub code: String,
    pub qr_uri: String,
    pub qr_bytes: Option<Vec<u8>>,
    pub status_text: String,
    pub error: Option<String>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum SocialTab {
    #[default]
    Requests,
    Friends,
    Followers,
    Following,
}

impl SocialTab {
    pub const ALL: [SocialTab; 4] = [
        SocialTab::Requests,
        SocialTab::Friends,
        SocialTab::Followers,
        SocialTab::Following,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SocialTab::Requests => "Requests",
            SocialTab::Friends => "Friends",
            SocialTab::Followers => "Followers",
            SocialTab::Following => "Following",
        }
    }
}

/// How the friends tab is ordered when you open it from the plus button.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FriendsSort {
    /// People you can play with right now first, then by name.
    #[default]
    RecentlyActive,
    /// Online / in-game friends first, offline after them.
    OnlineFirst,
    NameAsc,
    NameDesc,
}

impl FriendsSort {
    pub const ALL: [FriendsSort; 4] = [
        FriendsSort::RecentlyActive,
        FriendsSort::OnlineFirst,
        FriendsSort::NameAsc,
        FriendsSort::NameDesc,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::RecentlyActive => "Recently active",
            Self::OnlineFirst => "Online first",
            Self::NameAsc => "Name (A\u{2013}Z)",
            Self::NameDesc => "Name (Z\u{2013}A)",
        }
    }
}

/// Server browser region selector. Roblox's public server list does not publish a
/// datacenter, so the regions are latency bands: each one shows the best ping the loaded
/// servers actually report, which is what tells you whether a server is close to you.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ServerRegion {
    #[default]
    Any,
    Nearby,
    Regional,
    LongDistance,
}

impl ServerRegion {
    pub const ALL: [ServerRegion; 4] = [
        ServerRegion::Any,
        ServerRegion::Nearby,
        ServerRegion::Regional,
        ServerRegion::LongDistance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "Any region",
            Self::Nearby => "Close to me (\u{2264}60 ms)",
            Self::Regional => "Same region (\u{2264}120 ms)",
            Self::LongDistance => "Long distance (\u{2264}250 ms)",
        }
    }

    /// Ping ceiling that stands for the region, or `None` for "anywhere".
    pub fn cap_ms(self) -> Option<u32> {
        match self {
            Self::Any => None,
            Self::Nearby => Some(60),
            Self::Regional => Some(120),
            Self::LongDistance => Some(250),
        }
    }

    pub fn from_cap(cap: Option<u32>) -> Self {
        match cap {
            None | Some(0) => Self::Any,
            Some(c) if c <= 60 => Self::Nearby,
            Some(c) if c <= 120 => Self::Regional,
            _ => Self::LongDistance,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    FriendRequest,
    UpdateAvailable,
    Success,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotificationSource {
    RobloxApi,
    Creblox,
    Process,
}

impl NotificationSource {
    pub fn label(self) -> &'static str {
        match self {
            NotificationSource::RobloxApi => "Roblox API",
            NotificationSource::Creblox => "Launcher",
            NotificationSource::Process => "Process",
        }
    }
}

#[derive(Clone, Debug)]
pub enum ToastAction {
    AcceptFriendRequest { uid: u64, uname: String },
    OpenRequests,
    OpenSettings,
    OpenUrl(String),
    KillRoblox,
}

#[derive(Clone, Debug)]
pub struct NotificationItem {
    pub id: u64,
    pub source: NotificationSource,
    pub kind: ToastKind,
    pub title: String,
    pub body: String,
    pub avatar: Option<String>,
    pub primary_action: Option<(String, ToastAction)>,
    pub secondary_action: Option<(String, ToastAction)>,
    pub created_secs: f64,
    pub read: bool,
}

#[derive(Clone, Debug)]
pub struct ToastNotification {
    pub id: u64,
    pub kind: ToastKind,
    pub title: String,
    pub body: String,
    pub avatar: Option<String>,
    pub primary_action: Option<(String, ToastAction)>,
    pub secondary_action: Option<(String, ToastAction)>,
    pub created_at: f64,
    pub duration: f64,
    pub paused_at: Option<f64>,
    pub dismissed_at: Option<f64>,
}

pub enum Action {
    Go(Page),
    GoChart(usize),
    RefreshGames,
    /// The charts footer's "Retry" link after a failed or rate-limited page.
    ChartRetry,
    HoverGame(u64),
    /// The pointer rests on a friend's circle: warm their profile before the click.
    HoverFriend(u64),
    /// This card needs its thumbnail. `true` while it is inside the viewport, `false` while
    /// it is only in the lookahead band; the app queues on-screen cards ahead of the rest.
    ThumbNeeded(u64, bool),
    Open(Game),
    OpenFriend(User),
    /// Open the Player Inventory Viewer for this user (`user id`, display name).
    ViewInventory(u64, String),
    /// Copy the party invite and point the user at this friend.
    InviteToParty(User),
    OpenAddFriend,
    SearchUsers(String),
    LoadMoreUsers,
    SendFriendRequest(u64, String),
    SelectSocialTab(SocialTab),
    RefreshSocialTab(SocialTab),
    LoadMoreSocialTab(SocialTab),
    AcceptFriendRequest(u64, String),
    DeclineFriendRequest(u64, String),
    Play(Game),
    /// "Launch without proxy": exactly one launch with direct routing, even while the proxy
    /// is on. The bypass is keyed to this place and expires, so nothing else is affected.
    PlayWithoutProxy(Game),
    /// "Join best server": run the Matchmaker for this place regardless of the Play mode.
    JoinBestServer(Game),
    /// Add this Job ID to the Matchmaker's skip list (used from a server row and the game's
    /// own session, so the server you are on is never picked as "best").
    SkipServer(String),
    JoinPlace(u64),
    JoinPrivateServer(u64, String),
    OpenManualGame,
    ToggleFav(Game),
    SelectGameTab(GameTab),
    GameMediaStep(i32),
    GameMediaSelect(usize),
    JoinServer(u64, String),
    VoteGame(u64, Option<bool>),
    RefreshServers(u64, u64),
    LoadMoreServers(u64, u64),
    SelectAvatarTab(AvatarTab),
    RefreshAvatar,
    RefreshAvatarTab(AvatarTab),
    LoadMoreAvatarTab(AvatarTab),
    ToggleWearAsset(AvatarAsset),
    /// The pointer is resting on this item: fetch its 3D mesh now, so clicking it does not
    /// have to wait for the download.
    PrefetchWearAsset(u64),
    UnequipAccessories,
    WearOutfit(OutfitItem),
    SaveOutfit(String),
    DeleteOutfit(OutfitItem),
    SetAvatarType(String),
    SetBodyColorId(u64),
    ApplyAvatarScales,
    ResetAvatarScales,
    DismissAvatarErr,
    RefreshMyProfile,
    SaveBio(String),
    OpenUrl(String),
    StartQuickLogin,
    AddAccount,
    SwitchAccount(u64),
    RemoveAccount(u64),
    SignOut,
    KillRobloxProcesses,
}

pub enum Msg {
    Sorts(Result<crate::chart_feed::SortsPage, String>),
    /// One more cursor page of the charts feed.
    ChartMore(Result<crate::chart_feed::SortsPage, crate::chart_feed::ChartError>),
    /// Visit counts for a batch of universes, used by the games feed filter.
    GameVisits(HashMap<u64, u64>),
    Search(String, Result<Vec<Game>, String>),
    Lookup(Result<ResolvedGameLink, String>),
    ManualGameLookup {
        intent: ManualGameIntent,
        result: Result<ResolvedGameLink, String>,
    },
    Details(Option<Game>),
    SavedSynced(SavedSyncData),
    RecentPlaceResolved(Game),
    Thumbs {
        wide: HashMap<u64, String>,
        icon: HashMap<u64, String>,
    },
    MyProfile(u64, Result<FriendProfile, String>),
    /// Decoded, card-sized thumbnails from the download pool: `(imageUrl, pixels)`. Pixels
    /// are uploaded a few per frame, never all at once.
    ThumbPixels(Vec<(u64, String, egui::ColorImage)>),
    /// Headshots resolved by user id for the Friends strip: `(user id, image URL)`. A
    /// freshly rendered avatar answers `Pending` on the first call and is retried there.
    Headshots(Vec<(u64, String)>),
    BioSaved(Result<String, String>),
    FriendProfile(u64, Result<FriendProfile, String>),
    FriendSearchResult(bool, Result<UserSearchPage, String>),
    FriendRequestDone(u64, String, Result<(), String>),
    SocialListLoaded {
        tab: SocialTab,
        append: bool,
        res: Result<(Vec<User>, Option<String>), String>,
    },
    FriendRequestResponded {
        uid: u64,
        uname: String,
        accepted: bool,
        res: Result<(), String>,
    },
    GameExtraLoaded(Box<GameExtra>),
    GamePassesLoaded(u64, Result<Vec<GamePassItem>, String>),
    GameServersLoaded(u64, bool, Result<(Vec<ServerItem>, Option<String>), String>),
    GameVoteDone(u64, Option<bool>, Result<(), String>),
    GameFavDone(u64, bool, Result<(), String>),
    AvatarLoaded(Result<(AvatarState, Vec<PaletteColor>), String>),
    AvatarInventory(
        AvatarTab,
        bool,
        Result<(Vec<AvatarAsset>, Option<String>), String>,
    ),
    AvatarOutfits(u32, Result<(Vec<OutfitItem>, bool), String>),
    OutfitActionDone(Result<String, String>),
    AvatarApplied(u64, Result<(AvatarState, String, String, String), String>),
    /// A debounced equip sync finished. The revision gates it: a response for an older set
    /// must never overwrite newer clicks.
    AvatarEquipped(u64, Result<(AvatarState, String, String, String), String>),
    Avatar3DLoaded(
        u64,
        /// Avatar revision the fetch started at: an out-of-date render is discarded.
        u64,
        Result<(avatar_3d::Avatar3DModel, Vec<avatar_3d::LoadedTexture>), String>,
    ),
    /// One item's own 3D mesh arrived (or never will), fetched on its own instead of waiting
    /// for the whole avatar to be re-rendered by Roblox.
    AvatarAssetMesh(u64, Result<avatar_3d::OverlayMesh, String>),
    /// The texture hashes of one worn item's render, used to find that item's triangles in
    /// the avatar composite.
    AvatarAssetTextures(u64, Result<Vec<String>, String>),
    AuthSession(Result<(Profile, Vec<User>), String>),
    QuickLoginCreated {
        code: String,
        qr_bytes: Option<Vec<u8>>,
    },
    QuickLoginStatus {
        code: String,
        status: String,
        account: Option<String>,
    },
    QuickLoginDone(Result<String, String>),
    ServerLogoutDone(Result<(), String>),
    LaunchResult(Result<String, String>),
    RobloxAppClosed,
    /// Any Roblox process exists (game, menu app or helpers). Sent only on change so the
    /// overlay window can stay alive while Roblox runs even when the log has not told us
    /// which place is being played yet.
    RobloxProcesses(bool),
    /// The OS refused the exact scheduling priority requested for a Roblox process. The
    /// process keeps whatever priority it had; the user is told instead of a quieter value
    /// being applied without a word.
    RobloxPriorityFailed {
        priority: crate::process_priority::ProcessPriority,
        error: String,
    },
    /// A shortcut icon was picked in the native dialog (None when it was cancelled).
    ShortcutIconPicked(Option<String>),
    /// A shortcut destination folder was picked in the native dialog.
    ShortcutFolderPicked(Option<String>),
    /// A launcher shortcut was written to the chosen folder, or why it was not.
    ShortcutCreated(Result<std::path::PathBuf, String>),
    /// A Bloxstrap/Fishstrap folder or JSON file was picked in the native dialog.
    StrapPicked(Option<String>),
    /// A replacement image was picked in the native dialog.
    ProxyPickedFile(Option<String>),
    /// The picked Bloxstrap/Fishstrap source was read and mapped, or why it was not.
    StrapScanned(Result<crate::strap_import::StrapPlan, String>),
    /// The Roblox bundle safety service was read: location, backups, signature and integrity.
    BundleSnapshot(Result<crate::roblox_bundle::BundleSnapshot, String>),
    /// A bundle action (restore or re-sign) finished on the worker thread.
    BundleActionDone(
        crate::roblox_bundle::BundleAction,
        Result<crate::roblox_bundle::BundleOutcome, String>,
    ),
    /// The asset proxy card was read: listener, certificate and counters.
    ProxyStatus(Box<crate::netproxy::Status>),
    /// A proxy button finished on the worker thread. The label names what was done.
    ProxyActionDone(&'static str, Result<String, String>),
    /// Copy diagnostics finished on a worker thread; the text is already on the clipboard.
    Diagnostics,
    RobloxSessionUpdated(Option<u64>),
    RobloxServerUpdated(Option<crate::roblox_process::ServerInfo>),
    ServerLocationResolved(String, Option<String>),
    DiscordGameResolved(u64, Option<(Game, Option<String>)>),
    TrayAction(crate::tray::TrayEvent),
    /// Party room state, a synchronised launch, or a party notice.
    Party(crate::party::PartyEvent),
    /// The host's capacity lookup finished: the chosen server, or why there is none.
    PartyHostLaunch {
        place_id: u64,
        universe_id: u64,
        game_name: String,
        result: Result<crate::api::PartyServer, crate::api::PartyServerError>,
    },
    /// The late-joiner slot check for a party launch finished: the server to join, and
    /// whether it still has a seat.
    PartySlotCheck(
        u64,
        crate::party::PartyLaunch,
        crate::party_server::SlotState,
    ),
    /// Result of an off-thread "Close Roblox": how many processes were killed.
    RobloxKilled(usize),
    /// A tray Server Hop finished: the server it joined and the line to show, or why nothing
    /// was done. The target is returned so a party host can broadcast it to its members.
    ServerHopDone(
        crate::server_hop::ServerHopMode,
        Result<crate::server_hop::HopOutcome, String>,
    ),
    /// The active session context changed, so the tray submenu enablement did too.
    ServerHopAvailability,
    /// A Matchmaker launch finished: the server it joined, or why it fell back. `Ok` carries
    /// the status line from the launch; `Err` carries the line explaining the fallback and
    /// the game that was launched normally.
    MatchmakerDone(Result<crate::matchmaker::Candidate, String>),
    RobloxBackgroundDetected {
        pid: u32,
        is_playing: bool,
    },
    RobloxBackgroundKilled {
        pid: u32,
    },
    GameVideoIdResolved(u64, Option<u64>),
    VideoPreviewLoaded(u64, Result<Arc<video_preview::DecodedPreviewVideo>, String>),
    WallpaperPicked(Option<String>),
    WallpaperLoaded(String, Result<egui::ColorImage, String>),
    UpdateCheckResult(bool, Result<Option<(String, String)>, String>),
    AppUpdateCheckResult(
        bool,
        bool,
        Result<Option<crate::updater::CrebloxRelease>, String>,
    ),
    AppUpdateDownloaded(String, Result<std::path::PathBuf, String>),
    AppInstallDone(String, Result<(), String>, Vec<String>),
    AppPatchDone(
        String,
        Result<
            (
                Option<crate::updater::LiveHotfix>,
                Option<std::path::PathBuf>,
            ),
            String,
        >,
    ),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_asset(id: u64, type_id: u64, type_name: &str) -> AvatarAsset {
        AvatarAsset {
            id,
            name: type_name.to_string(),
            asset_type_id: type_id,
            asset_type_name: type_name.to_string(),
            thumb: String::new(),
            meta: None,
            creator_name: String::new(),
            creator_verified: false,
            price: None,
        }
    }

    #[test]
    fn body_parts_tab_and_filters_match_expected_slots() {
        let q = AvatarTab::BodyParts.inventory_query().unwrap();
        for token in [
            "Head", "Torso", "LeftArm", "RightArm", "LeftLeg", "RightLeg",
        ] {
            assert!(q.contains(token), "missing {token} in query {q}");
        }

        let head = mk_asset(1, 17, "Head");
        let torso = mk_asset(2, 27, "Torso");
        let r_arm = mk_asset(3, 28, "Right Arm");
        let l_leg = mk_asset(4, 30, "LeftLeg");

        assert!(BodyPartFilter::All.matches(&torso));
        assert!(BodyPartFilter::Head.matches(&head));
        assert!(!BodyPartFilter::Head.matches(&torso));
        assert!(BodyPartFilter::Torso.matches(&torso));
        assert!(BodyPartFilter::RightArm.matches(&r_arm));
        assert!(BodyPartFilter::LeftLeg.matches(&l_leg));
        assert!(!BodyPartFilter::LeftArm.matches(&r_arm));
    }
}
