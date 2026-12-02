//! Which hosts are decrypted, how an asset is recognised, and the replace/strip rules.
//!
//! Everything here is plain `std`, so the VM tests exercise the real matcher, the real file
//! validation and the real JSON persistence without a network or a Mac.
//!
//! Only Roblox's asset and telemetry hosts are ever decrypted. Every other `CONNECT` is
//! tunnelled byte for byte, and a host whose TLS handshake this build cannot complete is
//! tunnelled too instead of being retried or downgraded.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The loopback port. Deliberately not Fleasion's 58443: both products can run at once.
pub const DEFAULT_PORT: u16 = 58_444;
pub const RULES_FILE: &str = "asset-rules.json";
pub const RULES_VERSION: u32 = 1;
/// Enough for a full game's worth of overrides; the list is scanned per asset request.
pub const MAX_RULES: usize = 200;
/// A replacement larger than this is refused: it is decoded by the game, not by us.
pub const MAX_REPLACEMENT_BYTES: u64 = 8 * 1024 * 1024;
/// Roblox itself refuses textures beyond this, and decoding one costs memory on an 8 GB Mac.
pub const MAX_REPLACEMENT_EDGE: u32 = 4096;

/// Roblox asset delivery, including the CDN hosts textures and decals are fetched from.
///
/// `fts.rbxcdn.com` is already inside the `rbxcdn.com` entry below, which covers every subdomain;
/// it is listed so the host that serves the bulk of a session's assets is visible by name.
pub const ASSET_HOSTS: &[&str] = &[
    "assetdelivery.roblox.com",
    "assetgame.roblox.com",
    "contentdelivery.roblox.com",
    "data.roblox.com",
    "rbxcdn.com",
    "fts.rbxcdn.com",
];

/// Hosts Roblox needs to sign in, show its home page and start a join. They are **never**
/// decrypted: a startup request that fails through the proxy sends the client to the home page
/// instead of the game. Interception applies only to the asset and telemetry lists below.
pub const STARTUP_HOSTS: &[&str] = &[
    "auth.roblox.com",
    "login.roblox.com",
    "www.roblox.com",
    "web.roblox.com",
    "apis.roblox.com",
    "accountsettings.roblox.com",
    "clientsettings.roblox.com",
    "clientsettingscdn.roblox.com",
    "games.roblox.com",
    "users.roblox.com",
    "avatar.roblox.com",
    "economy.roblox.com",
    "inventory.roblox.com",
    "catalog.roblox.com",
    "thumbnails.roblox.com",
    "thumbnailscdn.roblox.com",
    "friends.roblox.com",
    "chat.roblox.com",
    "groups.roblox.com",
    "notifications.roblox.com",
    "trades.roblox.com",
    "presence.roblox.com",
    "badges.roblox.com",
    "locale.roblox.com",
    "translation.roblox.com",
    "gameinternationalization.roblox.com",
];

/// The join API. It is tunnelled, never decrypted, and the proxy counts it so diagnostics can
/// show that a launch actually reached the listener.
pub const GAMEJOIN_HOST: &str = "gamejoin.roblox.com";

/// Roblox telemetry. Blocked only while the telemetry switch is on.
pub const TELEMETRY_HOSTS: &[&str] = &[
    "ecsv2.roblox.com",
    "telemetry.roblox.com",
    "metrics.roblox.com",
    "monitoring.roblox.com",
    "tracing.roblox.com",
    "events.roblox.com",
];

/// Whether this host is a Roblox asset or CDN host.
pub fn is_asset_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    ASSET_HOSTS.iter().any(|entry| {
        let entry = entry.trim_start_matches('.');
        host == entry || host.ends_with(&format!(".{entry}"))
    })
}

/// Whether this host receives Roblox telemetry.
pub fn is_telemetry_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    TELEMETRY_HOSTS.iter().any(|entry| {
        let entry = entry.trim_start_matches('.');
        host == entry || host.ends_with(&format!(".{entry}"))
    })
}

/// Whether this host must stay a blind tunnel whatever else is enabled.
pub fn is_startup_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    STARTUP_HOSTS.iter().any(|entry| {
        host == *entry || host.ends_with(&format!(".{entry}"))
    })
}

/// The only hosts the proxy decrypts. Startup hosts are excluded even when a telemetry or asset
/// list would otherwise match: signing in and joining must behave like a normal launch.
pub fn intercepts(host: &str) -> bool {
    !is_startup_host(host) && (is_asset_host(host) || is_telemetry_host(host))
}

/// The kinds a Roblox asset request can carry, for the capture list and the strip rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    #[default]
    Other,
    Texture,
    Decal,
    Mesh,
    Animation,
    Audio,
}

impl AssetKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Other => "other",
            Self::Texture => "texture",
            Self::Decal => "decal",
            Self::Mesh => "mesh",
            Self::Animation => "animation",
            Self::Audio => "audio",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Other => "Other",
            Self::Texture => "Texture",
            Self::Decal => "Decal",
            Self::Mesh => "Mesh",
            Self::Animation => "Animation",
            Self::Audio => "Audio",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "texture" => Self::Texture,
            "decal" => Self::Decal,
            "mesh" => Self::Mesh,
            "animation" => Self::Animation,
            "audio" => Self::Audio,
            _ => Self::Other,
        }
    }
}

/// Reads the asset id from a Roblox asset URL.
///
/// Covers `?id=`, `?assetId=`, `?hash=` style queries and the `/v1/asset/<id>` path, which is
/// what asset delivery and the CDN use.
pub fn asset_id(target: &str) -> Option<u64> {
    let without_scheme = target.split("://").nth(1).unwrap_or(target);
    let path_and_query = without_scheme
        .find('/')
        .map(|i| &without_scheme[i..])
        .unwrap_or(without_scheme);
    let (path, query) = match path_and_query.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path_and_query, None),
    };
    if let Some(query) = query {
        for pair in query.split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let key = key.to_ascii_lowercase();
            if matches!(key.as_str(), "id" | "assetid" | "asset_id" | "assetversionid") {
                if let Ok(id) = value.parse::<u64>() {
                    if id > 0 {
                        return Some(id);
                    }
                }
            }
        }
    }
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if let Some(last) = segments.last() {
        if let Ok(id) = last.parse::<u64>() {
            return Some(id);
        }
    }
    if let Some(second_last) = segments.iter().rev().nth(1) {
        if let Ok(id) = second_last.parse::<u64>() {
            return Some(id);
        }
    }
    None
}

/// The kind of an asset, from its URL and content type.
pub fn kind_of(target: &str, content_type: &str) -> AssetKind {
    let lower = target.to_ascii_lowercase();
    let ctype = content_type.to_ascii_lowercase();
    if ctype.starts_with("image/") {
        let decal = lower.contains("/decals/") || lower.contains("decals?") || lower.contains("/decal/");
        return if decal {
            AssetKind::Decal
        } else {
            AssetKind::Texture
        };
    }
    if ctype.contains("audio") || lower.contains("/sounds/") || lower.contains("sound") {
        return AssetKind::Audio;
    }
    if lower.contains("meshes") || lower.contains("mesh") {
        return AssetKind::Mesh;
    }
    if lower.contains("animations") || lower.contains("animation") {
        return AssetKind::Animation;
    }
    AssetKind::Other
}

/// What a rule does to a matching asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Serve the user's own file instead of the asset.
    Replace { path: PathBuf },
    /// Serve an empty stub so the asset disappears. The category decides what an empty stub
    /// is: a transparent 1x1 PNG for a texture or decal, an empty answer for a mesh, animation
    /// or sound, which have no valid zero form.
    Strip { category: AssetKind },
}

/// One user rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub asset_id: u64,
    pub action: Action,
    pub enabled: bool,
    pub note: String,
}

impl Rule {
    pub fn action_key(&self) -> &'static str {
        match self.action {
            Action::Replace { .. } => "replace",
            Action::Strip { .. } => "strip",
        }
    }

    pub fn summary(&self) -> String {
        match &self.action {
            Action::Replace { path } => format!(
                "Replace with {}",
                path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string())
            ),
            Action::Strip { category } => format!("Strip as {}", category.label()),
        }
    }
}

/// The persisted rule list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredFile {
    version: u32,
    rules: Vec<StoredRule>,
}

#[derive(Serialize, Deserialize)]
struct StoredRule {
    asset_id: u64,
    action: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    category: String,
    enabled: bool,
    #[serde(default)]
    note: String,
}

impl StoredRule {
    fn into_rule(self) -> Option<Rule> {
        let action = match self.action.as_str() {
            "replace" if !self.path.trim().is_empty() => Action::Replace {
                path: PathBuf::from(self.path),
            },
            "strip" => Action::Strip {
                category: AssetKind::from_key(&self.category),
            },
            _ => return None,
        };
        if self.asset_id == 0 {
            return None;
        }
        Some(Rule {
            asset_id: self.asset_id,
            action,
            enabled: self.enabled,
            note: self.note,
        })
    }
}

fn rules_path(dir: &Path) -> PathBuf {
    dir.join(RULES_FILE)
}

impl RuleSet {
    pub fn load(dir: &Path) -> Self {
        let Ok(text) = fs::read_to_string(rules_path(dir)) else {
            return Self::default();
        };
        let parsed: StoredFile = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                return Self {
                    rules: Vec::new(),
                    error: Some(format!("{RULES_FILE} could not be read: {e}")),
                };
            }
        };
        let mut rules: Vec<Rule> = Vec::new();
        for stored in parsed.rules {
            let Some(rule) = stored.into_rule() else {
                continue;
            };
            if rules.iter().any(|r| r.asset_id == rule.asset_id) {
                continue;
            }
            rules.push(rule);
            if rules.len() >= MAX_RULES {
                break;
            }
        }
        Self { rules, error: None }
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let stored = StoredFile {
            version: RULES_VERSION,
            rules: self
                .rules
                .iter()
                .map(|r| StoredRule {
                    asset_id: r.asset_id,
                    action: r.action_key().to_string(),
                    path: match &r.action {
                        Action::Replace { path } => path.display().to_string(),
                        Action::Strip { .. } => String::new(),
                    },
                    category: match &r.action {
                        Action::Strip { category } => category.key().to_string(),
                        Action::Replace { .. } => String::new(),
                    },
                    enabled: r.enabled,
                    note: r.note.clone(),
                })
                .collect(),
        };
        let text = serde_json::to_string_pretty(&stored).map_err(|e| format!("rules: {e}"))?;
        fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        let path = rules_path(dir);
        let tmp = path.with_extension("tmp");
        let _ = fs::remove_file(&tmp);
        let mut file =
            fs::File::create(&tmp).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        file.sync_all().ok();
        fs::rename(&tmp, &path)
            .map_err(|e| format!("could not move {} into place: {e}", path.display()))
    }

    pub fn rule_for(&self, asset_id: u64) -> Option<&Rule> {
        self.rules
            .iter()
            .find(|r| r.enabled && r.asset_id == asset_id)
    }

    /// Adds or replaces the rule for one asset id. Returns an error instead of silently
    /// dropping the oldest rule when the list is full.
    pub fn upsert(&mut self, rule: Rule) -> Result<(), String> {
        if let Some(existing) = self.rules.iter_mut().find(|r| r.asset_id == rule.asset_id) {
            *existing = rule;
            return Ok(());
        }
        if self.rules.len() >= MAX_RULES {
            return Err(format!("the rule list is full ({MAX_RULES})"));
        }
        self.rules.push(rule);
        Ok(())
    }

    pub fn remove(&mut self, asset_id: u64) -> bool {
        let before = self.rules.len();
        self.rules.retain(|r| r.asset_id != asset_id);
        self.rules.len() != before
    }

    pub fn set_all_enabled(&mut self, enabled: bool) {
        for rule in &mut self.rules {
            rule.enabled = enabled;
        }
    }

    /// Turns one rule on or off. Returns whether the id was in the list.
    pub fn set_enabled(&mut self, asset_id: u64, enabled: bool) -> bool {
        let mut found = false;
        for rule in &mut self.rules {
            if rule.asset_id == asset_id {
                rule.enabled = enabled;
                found = true;
            }
        }
        found
    }

    pub fn enabled_count(&self) -> usize {
        self.rules.iter().filter(|r| r.enabled).count()
    }
}

/// A checked replacement file: format, size and dimensions are validated before a rule exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedFile {
    pub path: PathBuf,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub content_type: &'static str,
}

/// Validates a user's replacement file.
///
/// Only PNG, JPEG and WebP are accepted, because those are the formats Roblox displays and the
/// formats this build can read dimensions from without a decoder for every format.
pub fn check_replacement(path: &Path) -> Result<CheckedFile, String> {
    let meta = fs::metadata(path).map_err(|e| format!("could not read the file: {e}"))?;
    if !meta.is_file() {
        return Err("that is not a file".to_string());
    }
    if meta.len() == 0 {
        return Err("the file is empty".to_string());
    }
    if meta.len() > MAX_REPLACEMENT_BYTES {
        return Err(format!(
            "the file is larger than {} MB",
            MAX_REPLACEMENT_BYTES / (1024 * 1024)
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("could not read the file: {e}"))?;
    let info = image_info(&bytes)
        .ok_or_else(|| "the file is not a PNG, JPEG or WebP image".to_string())?;
    if info.0 == 0 || info.1 == 0 {
        return Err("the image has no pixels".to_string());
    }
    if info.0 > MAX_REPLACEMENT_EDGE || info.1 > MAX_REPLACEMENT_EDGE {
        return Err(format!("the image is larger than {MAX_REPLACEMENT_EDGE} px"));
    }
    Ok(CheckedFile {
        path: path.to_path_buf(),
        bytes: meta.len(),
        width: info.0,
        height: info.1,
        content_type: info.2,
    })
}

/// Width, height and content type of an image, from its first bytes.
pub fn image_info(bytes: &[u8]) -> Option<(u32, u32, &'static str)> {
    if bytes.len() > 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some((w, h, "image/png"));
    }
    if bytes.len() > 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        return jpeg_info(bytes).map(|(w, h)| (w, h, "image/jpeg"));
    }
    if bytes.len() > 30 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        let chunk = &bytes[12..16];
        if chunk == b"VP8X" {
            let w = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
            let h = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
            return Some((w, h, "image/webp"));
        }
        if chunk == b"VP8 " {
            let w = u16::from_le_bytes([bytes[26], bytes[27]]) as u32 & 0x3FFF;
            let h = u16::from_le_bytes([bytes[28], bytes[29]]) as u32 & 0x3FFF;
            return Some((w, h, "image/webp"));
        }
    }
    None
}

/// Walks the JPEG segments to the first SOFn frame header.
fn jpeg_info(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof && i + 9 < bytes.len() {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return Some((w, h));
        }
        if len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// A 1x1 transparent PNG: the valid empty texture and decal stub.
pub const EMPTY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0B, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0x60, 0x00, 0x02, 0x00,
    0x00, 0x05, 0x00, 0x01, 0xE9, 0xFA, 0xDC, 0xD8, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
    0xAE, 0x42, 0x60, 0x82,
];
