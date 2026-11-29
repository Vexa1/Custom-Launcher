use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};

use crate::settings::Settings;

pub const DEFAULT_DISCORD_APP_ID: &str = "1005469189907173486";
/// Public badge used as the small Discord asset. The repository is public, so Discord's
/// image proxy can fetch it without a token or a runtime asset upload.
pub const CREBLOX_BADGE_URL: &str =
    "https://raw.githubusercontent.com/Vexa1/Custom-Launcher/main/assets/logo.png";
#[cfg(any(windows, target_os = "macos"))]
const MAX_IPC_FRAME_BYTES: usize = 1024 * 1024;
const MISSING: char = '\u{1f}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscordRpcConfig {
    pub enabled: bool,
    pub show_launcher_idle: bool,
    pub app_id: String,
}

impl Default for DiscordRpcConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_launcher_idle: true,
            app_id: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscordButton {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscordActivity {
    pub details: String,
    pub state: String,
    pub start_epoch_secs: u64,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
    /// At most two; Discord shows the first button, then the second when present.
    pub buttons: Vec<DiscordButton>,
}

/// Values a template can use. Every field is optional: an unknown value leaves a hole that the
/// cleaner removes together with its separator and unit instead of printing `{region}` or
/// `· ms` in Discord.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresenceContext {
    pub game: Option<String>,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub place_id: Option<u64>,
    pub players: Option<u64>,
    pub region: Option<String>,
    pub ping_ms: Option<u32>,
    pub party_size: Option<usize>,
    pub party_max: Option<usize>,
    pub game_icon: Option<String>,
}

impl PresenceContext {
    /// Sample values for the Settings live preview. They are deliberately not read from the
    /// network, the Roblox log or the party socket: opening Settings costs no requests.
    pub fn sample() -> Self {
        Self {
            game: Some("Murder Mystery 2".to_string()),
            username: Some("maya".to_string()),
            display_name: Some("Maya".to_string()),
            place_id: Some(142823291),
            players: Some(12),
            region: Some("Sydney, AU".to_string()),
            ping_ms: Some(32),
            party_size: Some(3),
            party_max: Some(8),
            game_icon: None,
        }
    }

    fn token(&self, name: &str) -> Option<String> {
        let text = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        match name {
            "game" => text(&self.game),
            "username" => text(&self.username),
            "display_name" => text(&self.display_name),
            "place_id" => self.place_id.filter(|id| *id > 0).map(|id| id.to_string()),
            "players" => self.players.filter(|n| *n > 0).map(|n| n.to_string()),
            "region" => text(&self.region),
            "ping" => self.ping_ms.filter(|n| *n > 0).map(|n| n.to_string()),
            "party_size" => self.party_size.map(|n| n.to_string()),
            "party_max" => self.party_max.filter(|n| *n > 0).map(|n| n.to_string()),
            _ => None,
        }
    }
}

/// The user-facing customization, copied once per presence update. Keeping this independent
/// of `Settings` makes the renderer testable in the Linux VM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresenceOptions {
    pub details: String,
    pub state: String,
    pub idle_text: String,
    pub show_elapsed: bool,
    pub show_game_icon: bool,
    pub show_badge: bool,
    pub badge_text: String,
    pub show_game_button: bool,
    pub game_button_label: String,
    pub show_second_button: bool,
    pub second_button_label: String,
    pub second_button_url: String,
}

impl Default for PresenceOptions {
    fn default() -> Self {
        let d = Settings::default();
        Self::from_settings(&d)
    }
}

impl PresenceOptions {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            details: s.discord_rpc_details.clone(),
            state: s.discord_rpc_state.clone(),
            idle_text: s.discord_rpc_idle_text.clone(),
            show_elapsed: s.discord_rpc_show_elapsed,
            show_game_icon: s.discord_rpc_show_game_icon,
            show_badge: s.discord_rpc_show_badge,
            badge_text: s.discord_rpc_badge_text.clone(),
            show_game_button: s.discord_rpc_show_game_button,
            game_button_label: s.discord_rpc_game_button_label.clone(),
            show_second_button: s.discord_rpc_show_second_button,
            second_button_label: s.discord_rpc_second_button_label.clone(),
            second_button_url: s.discord_rpc_second_button_url.clone(),
        }
    }
}

/// Renders a details/state/badge template. Missing tokens disappear with their separator, and
/// a template whose only token had no value falls back to the caller's sentence instead of
/// leaving a fragment like `In` or `· ms`.
pub fn render_template(template: &str, context: &PresenceContext, fallback: &str) -> String {
    sanitize_rpc_text(&render_plain(template, context, fallback), fallback)
}

fn render_plain(template: &str, context: &PresenceContext, fallback: &str) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut had_token = false;
    let mut resolved = false;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(end) = after.find('}') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let name = &after[1..end];
        had_token = true;
        if let Some(value) = context.token(name) {
            out.push_str(&value);
            resolved = true;
        } else {
            out.push(MISSING);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    if had_token && !resolved {
        return fallback.to_string();
    }
    clean_rendered(&out)
}

fn clean_rendered(raw: &str) -> String {
    let mut text = raw.to_string();
    // A missing `{ping}` in "{ping} ms" must not leave the unit behind. The same applies to
    // the other numeric tokens when a user writes their unit directly after the token.
    for unit in ["ms", "players", "player", "MB"] {
        text = text.replace(&format!("{MISSING}{unit}"), &MISSING.to_string());
        text = text.replace(&format!("{MISSING} {unit}"), &MISSING.to_string());
    }
    // A separator next to a missing value has nothing left to separate. Drop it before the
    // sentinel becomes a space, so `{region} · {ping}` with only ping never reads `· 32`.
    for separator in ["·", "|", "—", "–"] {
        for pattern in [
            format!("{separator} {MISSING}"),
            format!("{MISSING} {separator}"),
            format!("{separator}{MISSING}"),
            format!("{MISSING}{separator}"),
        ] {
            text = text.replace(&pattern, &MISSING.to_string());
        }
    }
    text = text.replace(MISSING, " ");
    let mut out = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for separator in ["·", "|", "—", "–"] {
        let doubled = format!("{separator} {separator}");
        while out.contains(&doubled) {
            out = out.replace(&doubled, separator);
        }
    }
    out = out
        .trim_matches(|c: char| {
            c.is_whitespace() || matches!(c, '·' | '|' | '-' | '–' | '—' | ',' | ':' | '/')
        })
        .to_string();
    out
}

fn render_url(template: &str, context: &PresenceContext) -> String {
    render_plain(template, context, "")
}

fn game_page_url(place_id: u64) -> String {
    format!("https://www.roblox.com/games/{place_id}")
}

fn valid_button_url(url: &str) -> bool {
    let url = url.trim();
    (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= 512
}

/// Builds the game presence from the current templates and display toggles.
pub fn render_game_activity(
    context: &PresenceContext,
    options: &PresenceOptions,
    start_epoch_secs: Option<u64>,
    fallback_details: &str,
    fallback_state: &str,
) -> DiscordActivity {
    let details = render_template(&options.details, context, fallback_details);
    let state = render_template(&options.state, context, fallback_state);
    make_activity(details, state, start_epoch_secs, context, options, true)
}

/// The launcher's idle card. It has no Roblox game button because there is no active server.
pub fn render_idle_activity(
    context: &PresenceContext,
    options: &PresenceOptions,
    start_epoch_secs: Option<u64>,
    page_state: &str,
) -> DiscordActivity {
    let details = render_template(&options.idle_text, context, "Browsing CREBLOX");
    let state = sanitize_rpc_text(page_state, "In Launcher");
    make_activity(details, state, start_epoch_secs, context, options, false)
}

fn make_activity(
    details: String,
    state: String,
    start_epoch_secs: Option<u64>,
    context: &PresenceContext,
    options: &PresenceOptions,
    allow_buttons: bool,
) -> DiscordActivity {
    let large_image = options
        .show_game_icon
        .then(|| context.game_icon.clone())
        .flatten()
        .filter(|image| !image.trim().is_empty());
    let large_text = large_image.as_ref().and(context.game.clone());
    let small_image = options.show_badge.then(|| CREBLOX_BADGE_URL.to_string());
    let small_text = options.show_badge.then(|| {
        render_template(&options.badge_text, context, "CREBLOX Launcher")
    });

    let mut buttons = Vec::new();
    if allow_buttons && options.show_game_button {
        if let Some(place_id) = context.place_id.filter(|id| *id > 0) {
            buttons.push(DiscordButton {
                label: sanitize_rpc_text(&options.game_button_label, "View Game"),
                url: game_page_url(place_id),
            });
        }
    }
    if allow_buttons && options.show_second_button && buttons.len() < 2 {
        let rendered = render_url(&options.second_button_url, context);
        let url = if rendered.trim().is_empty() {
            context
                .place_id
                .filter(|id| *id > 0)
                .map(game_page_url)
                .unwrap_or_default()
        } else {
            rendered
        };
        if valid_button_url(&url) {
            buttons.push(DiscordButton {
                label: sanitize_rpc_text(&options.second_button_label, "Party Invite"),
                url,
            });
        }
    }

    DiscordActivity {
        details: sanitize_rpc_text(&details, "CREBLOX"),
        state: sanitize_rpc_text(&state, "Active"),
        start_epoch_secs: if options.show_elapsed {
            start_epoch_secs.unwrap_or(0)
        } else {
            0
        },
        large_image,
        large_text,
        small_image,
        small_text,
        buttons,
    }
}

/// Equality gate for the IPC worker. A config change that leaves the rendered activity alone
/// does not produce another SET_ACTIVITY frame; a reconnect calls `reset` and publishes once.
#[derive(Clone, Debug, Default)]
pub struct ActivityGate {
    last: Option<(String, Option<DiscordActivity>)>,
}

impl ActivityGate {
    pub fn should_send(&mut self, app_id: &str, activity: Option<&DiscordActivity>) -> bool {
        let key = (app_id.to_string(), activity.cloned());
        if self.last.as_ref() == Some(&key) {
            return false;
        }
        self.last = Some(key);
        true
    }

    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiscordRpcStatus {
    pub connected: bool,
    pub status_text: String,
}

enum RpcCmd {
    Sync {
        config: DiscordRpcConfig,
        activity: Option<DiscordActivity>,
    },
    Shutdown,
}

pub fn resolve_app_id(custom: &str) -> &str {
    let trimmed = custom.trim();
    if trimmed.len() >= 15 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        trimmed
    } else {
        DEFAULT_DISCORD_APP_ID
    }
}

pub fn sanitize_rpc_text(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    let chosen = if trimmed.chars().count() >= 2 {
        trimmed
    } else {
        fallback
    };
    let mut out = String::new();
    for ch in chosen.chars().take(120) {
        out.push(ch);
    }
    out
}

pub fn encode_ipc_frame(opcode: u32, payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut buf = Vec::with_capacity(8 + bytes.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
    buf
}

pub fn decode_ipc_frame_header(header: [u8; 8]) -> (u32, usize) {
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    (opcode, len)
}

pub fn build_set_activity_payload(
    pid: u32,
    activity: Option<&DiscordActivity>,
    nonce: u64,
) -> String {
    let activity_val = match activity {
        Some(a) => {
            let mut obj = serde_json::Map::new();
            obj.insert(
                "details".to_string(),
                Value::String(sanitize_rpc_text(&a.details, "CREBLOX")),
            );
            obj.insert(
                "state".to_string(),
                Value::String(sanitize_rpc_text(&a.state, "Active")),
            );
            if a.start_epoch_secs > 0 {
                obj.insert(
                    "timestamps".to_string(),
                    json!({ "start": a.start_epoch_secs }),
                );
            }

            let mut assets = serde_json::Map::new();
            if let Some(img) = a
                .large_image
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                assets.insert("large_image".to_string(), Value::String(img.to_string()));
            }
            if let Some(txt) = a
                .large_text
                .as_deref()
                .map(str::trim)
                .filter(|s| s.chars().count() >= 2)
            {
                assets.insert(
                    "large_text".to_string(),
                    Value::String(sanitize_rpc_text(txt, "Roblox")),
                );
            }
            if let Some(img) = a
                .small_image
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                assets.insert("small_image".to_string(), Value::String(img.to_string()));
            }
            if let Some(txt) = a
                .small_text
                .as_deref()
                .map(str::trim)
                .filter(|s| s.chars().count() >= 2)
            {
                assets.insert(
                    "small_text".to_string(),
                    Value::String(sanitize_rpc_text(txt, "CREBLOX")),
                );
            }
            if !assets.is_empty() {
                obj.insert("assets".to_string(), Value::Object(assets));
            }

            let mut buttons = Vec::new();
            for button in a.buttons.iter().take(2) {
                let lbl = button.label.trim();
                let u = button.url.trim();
                if lbl.chars().count() >= 2
                    && (u.starts_with("https://") || u.starts_with("http://"))
                    && u.len() <= 512
                {
                    let mut short_lbl = String::new();
                    for ch in lbl.chars().take(32) {
                        short_lbl.push(ch);
                    }
                    buttons.push(json!({ "label": short_lbl, "url": u }));
                }
            }
            if !buttons.is_empty() {
                obj.insert("buttons".to_string(), Value::Array(buttons));
            }

            Value::Object(obj)
        }
        None => Value::Null,
    };

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": activity_val
        },
        "nonce": format!("rbx-{nonce}")
    })
    .to_string()
}

pub struct DiscordRpcClient {
    tx: Sender<RpcCmd>,
    status: Arc<Mutex<DiscordRpcStatus>>,
    last_sent: Mutex<Option<(DiscordRpcConfig, Option<DiscordActivity>)>>,
    stopped: AtomicBool,
}

impl DiscordRpcClient {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(DiscordRpcStatus {
            connected: false,
            status_text: "Waiting for Discord".to_string(),
        }));
        let status_bg = Arc::clone(&status);
        thread::Builder::new()
            .name("discord-rpc".to_string())
            .spawn(move || rpc_worker_loop(rx, status_bg))
            .ok();

        Self {
            tx,
            status,
            last_sent: Mutex::new(None),
            stopped: AtomicBool::new(false),
        }
    }

    pub fn sync(&self, config: DiscordRpcConfig, activity: Option<DiscordActivity>) {
        if self.stopped.load(Ordering::Relaxed) {
            return;
        }
        let payload = (config, activity);
        let connected = self.status.lock().map(|s| s.connected).unwrap_or(false);
        if let Ok(mut guard) = self.last_sent.lock() {
            // While connected, an identical request is already on Discord. While waiting for
            // Discord, let the same request through again: that is how an event-driven client
            // retries a launch that happened before the desktop app started.
            if guard.as_ref() == Some(&payload) && (connected || !payload.0.enabled) {
                return;
            }
            *guard = Some(payload.clone());
        }
        let _ = self.tx.send(RpcCmd::Sync {
            config: payload.0,
            activity: payload.1,
        });
    }

    pub fn status(&self) -> DiscordRpcStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn shutdown(&self) {
        if !self.stopped.swap(true, Ordering::Relaxed) {
            let _ = self.tx.send(RpcCmd::Shutdown);
        }
    }
}

impl Drop for DiscordRpcClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn set_status(status: &Arc<Mutex<DiscordRpcStatus>>, connected: bool, text: impl Into<String>) {
    if let Ok(mut s) = status.lock() {
        s.connected = connected;
        s.status_text = text.into();
    }
}

#[cfg(windows)]
mod ipc {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};

    use super::{MAX_IPC_FRAME_BYTES, decode_ipc_frame_header, encode_ipc_frame};

    pub struct PipeConn {
        file: File,
        pub app_id: String,
    }

    pub fn connect(app_id: &str) -> Result<PipeConn, String> {
        let mut last_err = "Discord desktop app not detected".to_string();
        for idx in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{idx}");
            match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(mut file) => {
                    let handshake = serde_json::json!({
                        "v": 1,
                        "client_id": app_id
                    })
                    .to_string();
                    let frame = encode_ipc_frame(0, &handshake);
                    if let Err(e) = file.write_all(&frame).and_then(|_| file.flush()) {
                        last_err = e.to_string();
                        continue;
                    }
                    match read_frame(&mut file) {
                        Ok((_op, body)) => {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                                if v["evt"].as_str() == Some("ERROR") {
                                    last_err = v["data"]["message"]
                                        .as_str()
                                        .unwrap_or("Discord rejected application ID")
                                        .to_string();
                                    continue;
                                }
                            }
                            return Ok(PipeConn {
                                file,
                                app_id: app_id.to_string(),
                            });
                        }
                        Err(e) => {
                            last_err = e;
                        }
                    }
                }
                Err(e) => {
                    last_err = e.to_string();
                }
            }
        }
        Err(last_err)
    }

    pub fn send_frame(conn: &mut PipeConn, payload: &str) -> Result<(), String> {
        let frame = encode_ipc_frame(1, payload);
        conn.file
            .write_all(&frame)
            .and_then(|_| conn.file.flush())
            .map_err(|e| e.to_string())?;
        let _ = read_frame(&mut conn.file)?;
        Ok(())
    }

    fn read_frame(file: &mut File) -> Result<(u32, String), String> {
        let mut hdr = [0u8; 8];
        file.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        let (op, len) = decode_ipc_frame_header(hdr);
        if len > MAX_IPC_FRAME_BYTES {
            return Err("Discord IPC frame exceeded size limit".to_string());
        }
        let mut buf = vec![0u8; len];
        file.read_exact(&mut buf).map_err(|e| e.to_string())?;
        Ok((op, String::from_utf8_lossy(&buf).into_owned()))
    }
}

/// macOS/Linux Discord desktop exposes `discord-ipc-N` as a Unix domain
/// socket inside `$TMPDIR` (Linux: `$XDG_RUNTIME_DIR`), not a named pipe.
#[cfg(target_os = "macos")]
mod ipc {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::time::Duration;

    use super::{MAX_IPC_FRAME_BYTES, decode_ipc_frame_header, encode_ipc_frame};

    pub struct PipeConn {
        stream: UnixStream,
        pub app_id: String,
    }

    fn socket_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Ok(tmp) = std::env::var("TMPDIR") {
            dirs.push(PathBuf::from(tmp));
        }
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
            dirs.push(PathBuf::from(xdg));
        }
        dirs.push(PathBuf::from("/tmp"));
        dirs
    }

    pub fn connect(app_id: &str) -> Result<PipeConn, String> {
        let mut last_err = "Discord desktop app not detected".to_string();
        for dir in socket_dirs() {
            for idx in 0..10 {
                let path = dir.join(format!("discord-ipc-{idx}"));
                if !path.exists() {
                    continue;
                }
                match UnixStream::connect(&path) {
                    Ok(mut stream) => {
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let handshake =
                            serde_json::json!({ "v": 1, "client_id": app_id }).to_string();
                        let frame = encode_ipc_frame(0, &handshake);
                        if let Err(e) = stream.write_all(&frame).and_then(|_| stream.flush()) {
                            last_err = e.to_string();
                            continue;
                        }
                        match read_frame(&mut stream) {
                            Ok((_op, body)) => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                                    if v["evt"].as_str() == Some("ERROR") {
                                        last_err = v["data"]["message"]
                                            .as_str()
                                            .unwrap_or("Discord rejected application ID")
                                            .to_string();
                                        continue;
                                    }
                                }
                                return Ok(PipeConn {
                                    stream,
                                    app_id: app_id.to_string(),
                                });
                            }
                            Err(e) => {
                                last_err = e;
                            }
                        }
                    }
                    Err(e) => {
                        last_err = e.to_string();
                    }
                }
            }
        }
        Err(last_err)
    }

    pub fn send_frame(conn: &mut PipeConn, payload: &str) -> Result<(), String> {
        let frame = encode_ipc_frame(1, payload);
        conn.stream
            .write_all(&frame)
            .and_then(|_| conn.stream.flush())
            .map_err(|e| e.to_string())?;
        let _ = read_frame(&mut conn.stream)?;
        Ok(())
    }

    fn read_frame(stream: &mut UnixStream) -> Result<(u32, String), String> {
        let mut hdr = [0u8; 8];
        stream.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        let (op, len) = decode_ipc_frame_header(hdr);
        if len > MAX_IPC_FRAME_BYTES {
            return Err("Discord IPC frame exceeded size limit".to_string());
        }
        let mut buf = vec![0u8; len];
        stream.read_exact(&mut buf).map_err(|e| e.to_string())?;
        Ok((op, String::from_utf8_lossy(&buf).into_owned()))
    }
}

#[cfg(all(not(windows), not(target_os = "macos")))]
mod ipc {
    pub struct PipeConn {
        pub app_id: String,
    }

    pub fn connect(_app_id: &str) -> Result<PipeConn, String> {
        Err("Discord IPC is not available on this platform".to_string())
    }

    pub fn send_frame(_conn: &mut PipeConn, _payload: &str) -> Result<(), String> {
        Err("Discord IPC is not available on this platform".to_string())
    }
}

fn rpc_worker_loop(rx: mpsc::Receiver<RpcCmd>, status: Arc<Mutex<DiscordRpcStatus>>) {
    let pid = std::process::id();
    let mut cfg = DiscordRpcConfig::default();
    let mut desired: Option<DiscordActivity> = None;
    let mut conn: Option<ipc::PipeConn> = None;
    let mut dirty = false;
    let mut nonce: u64 = 1;
    let mut gate = ActivityGate::default();

    // Blocks completely between events. There is deliberately no retry timeout: a closed
    // Discord costs zero wakeups, and the next settings/game event is what reconnects.
    while let Ok(msg) = rx.recv() {
        let mut shutdown = false;
        match msg {
            RpcCmd::Sync { config, activity } => {
                cfg = config;
                desired = activity;
                dirty = true;
            }
            RpcCmd::Shutdown => shutdown = true,
        }

        // Drain any burst of newer updates so we always publish the latest state.
        while let Ok(next) = rx.try_recv() {
            match next {
                RpcCmd::Sync { config, activity } => {
                    cfg = config;
                    desired = activity;
                    dirty = true;
                }
                RpcCmd::Shutdown => shutdown = true,
            }
        }

        if shutdown {
            if let Some(c) = &mut conn {
                nonce = nonce.wrapping_add(1);
                let clear_json = build_set_activity_payload(pid, None, nonce);
                let _ = ipc::send_frame(c, &clear_json);
            }
            set_status(&status, false, "Disabled");
            break;
        }

        if !cfg.enabled {
            if let Some(c) = &mut conn {
                nonce = nonce.wrapping_add(1);
                let clear_json = build_set_activity_payload(pid, None, nonce);
                let _ = ipc::send_frame(c, &clear_json);
            }
            conn = None;
            dirty = false;
            gate.reset();
            set_status(&status, false, "Disabled");
            continue;
        }

        let target_app_id = resolve_app_id(&cfg.app_id).to_string();
        if conn.as_ref().is_some_and(|c| c.app_id != target_app_id) {
            conn = None;
            dirty = true;
            gate.reset();
        }

        if conn.is_none() {
            match ipc::connect(&target_app_id) {
                Ok(new_conn) => {
                    conn = Some(new_conn);
                    dirty = true;
                    gate.reset();
                    set_status(&status, true, "Connected to Discord");
                }
                Err(_) => {
                    set_status(&status, false, "Waiting for Discord desktop app");
                    continue;
                }
            }
        }

        if dirty {
            // The client-side equality check already suppressed identical requests while
            // connected; this second gate also catches a config-only change and guarantees one
            // SET_ACTIVITY frame per distinct rendered activity.
            if !gate.should_send(&target_app_id, desired.as_ref()) {
                dirty = false;
                continue;
            }
            if let Some(c) = &mut conn {
                nonce = nonce.wrapping_add(1);
                let payload = build_set_activity_payload(pid, desired.as_ref(), nonce);
                match ipc::send_frame(c, &payload) {
                    Ok(()) => {
                        dirty = false;
                        if let Some(act) = &desired {
                            set_status(&status, true, format!("Connected • {}", act.details));
                        } else {
                            set_status(&status, true, "Connected (idle hidden)");
                        }
                    }
                    Err(_) => {
                        conn = None;
                        gate.reset();
                        set_status(&status, false, "Reconnecting to Discord...");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_ipc_frame_headers() {
        let frame = encode_ipc_frame(1, "{\"ok\":true}");
        let hdr: [u8; 8] = frame[..8].try_into().unwrap();
        assert_eq!(decode_ipc_frame_header(hdr), (1, 11));
        assert_eq!(&frame[8..], b"{\"ok\":true}");
    }

    #[test]
    fn resolves_default_or_custom_discord_app_id() {
        assert_eq!(resolve_app_id(""), DEFAULT_DISCORD_APP_ID);
        assert_eq!(resolve_app_id("not-an-id"), DEFAULT_DISCORD_APP_ID);
        assert_eq!(resolve_app_id("12345"), DEFAULT_DISCORD_APP_ID);
        assert_eq!(resolve_app_id(" 123456789012345678 "), "123456789012345678");
    }

    #[test]
    fn builds_valid_set_activity_and_clear_payloads() {
        let act = DiscordActivity {
            details: "Blox Fruits".to_string(),
            state: "By Gamer Robot".to_string(),
            start_epoch_secs: 1_700_000_000,
            large_image: Some("https://tr.rbxcdn.com/example.png".to_string()),
            large_text: Some("Blox Fruits".to_string()),
            small_image: None,
            small_text: None,
            buttons: vec![DiscordButton {
                label: "Open on Roblox".to_string(),
                url: "https://www.roblox.com/games/2753915549".to_string(),
            }],
        };
        let raw = build_set_activity_payload(42, Some(&act), 7);
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["cmd"], "SET_ACTIVITY");
        assert_eq!(v["args"]["pid"], 42);
        assert_eq!(v["args"]["activity"]["details"], "Blox Fruits");
        assert_eq!(v["args"]["activity"]["timestamps"]["start"], 1_700_000_000);
        assert_eq!(
            v["args"]["activity"]["assets"]["large_image"],
            "https://tr.rbxcdn.com/example.png"
        );
        assert_eq!(
            v["args"]["activity"]["buttons"][0]["url"],
            "https://www.roblox.com/games/2753915549"
        );

        let cleared = build_set_activity_payload(42, None, 8);
        let vc: Value = serde_json::from_str(&cleared).unwrap();
        assert!(vc["args"]["activity"].is_null());
    }
}
