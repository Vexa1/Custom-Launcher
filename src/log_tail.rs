//! Incremental reader for the active Roblox Player log.
//!
//! The watcher looks at the log several times a second. Re-reading and re-parsing the last
//! 512 KB on every append was the largest avoidable piece of background work: the client
//! writes a handful of lines at a time, and almost all of that text had already been seen.
//!
//! [`TailFollower`] remembers the byte offset and the lifecycle/server state parsed so far.
//! A refresh reads only `offset..len`, feeds those bytes to [`LogScanner`], and updates the
//! state one complete line at a time. On the first look it seeds from the head (where a join
//! banner lives) and the tail (where the session's latest markers live), then never reads
//! those bytes again.
//!
//! The scanner is deliberately independent of egui, processes and the platform, so
//! `vm-tests` can prove that only appended bytes are parsed and that the old lines still
//! contribute their server/place state.

use crate::game_log::{
    extract_active_place_id_from_log, extract_server_info_from_log, join_banner_parts,
    line_names_server, loopback_addr_from_network_line, public_addr_from_network_line,
    universe_id_from_line, LogSessionState, ServerInfo,
};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The head chunk retained on the first read: join banners are written at the start of a
/// session and can be far behind the live tail.
const HEAD_BYTES: u64 = 256 * 1024;
/// The live tail retained on the first read: the lifecycle markers and latest server lines.
const TAIL_BYTES: u64 = 512 * 1024;

/// One parsed view of a player log, using the same rules as the full-log parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSnapshot {
    pub state: LogSessionState,
    pub is_handoff: bool,
    pub place_id: Option<u64>,
    pub server: Option<ServerInfo>,
}

/// State accumulated from complete log lines.
///
/// Only sequence numbers are kept for ordering; no line text is retained, so a long session
/// costs a fixed handful of bytes regardless of how much the log has grown.
#[derive(Debug, Default)]
pub struct LogScanner {
    pending: Vec<u8>,
    sequence: u64,
    lines_scanned: u64,
    last_play: u64,
    last_app: u64,
    joined: u64,
    left: u64,
    has_play_marker: bool,
    has_handoff: bool,
    has_tray_mode: bool,
    has_user_open: bool,
    join_job: String,
    join_place: Option<u64>,
    place_marker: Option<u64>,
    universe_id: u64,
    udmux_addr: Option<(String, u16)>,
    banner_addr: Option<(String, u16)>,
    network_addr: Option<(String, u16)>,
    loopback_addr: Option<(String, u16)>,
}

impl LogScanner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of complete lines parsed since this scanner was created (or last reset).
    /// The incremental test uses this to prove old lines are not parsed again.
    #[allow(dead_code)]
    pub fn lines_scanned(&self) -> u64 {
        self.lines_scanned
    }

    /// Feeds newly appended bytes. A trailing partial line is kept until its newline arrives,
    /// so a write that lands mid-line is parsed once, whole, on the next append.
    pub fn feed(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(bytes);
        let mut start = 0;
        while let Some(rel) = buf[start..].iter().position(|b| *b == b'\n') {
            let end = start + rel;
            let line = String::from_utf8_lossy(&buf[start..end]);
            self.scan_line(line.trim_end_matches('\r'));
            start = end + 1;
        }
        // Keep only the partial line. Copying it releases the large read buffer instead of
        // retaining its capacity for the rest of the session.
        self.pending = buf[start..].to_vec();
    }

    /// Drops a partial line at a segment boundary (the head/tail seed has a gap between them).
    pub fn discard_partial(&mut self) {
        self.pending.clear();
    }

    fn scan_line(&mut self, line: &str) {
        self.lines_scanned += 1;
        self.sequence += 1;
        let sequence = self.sequence;
        let lower = line.to_ascii_lowercase();

        if line.contains("waitForNewPlayerProcess") {
            self.has_handoff = true;
        }
        if line.contains("AppState/TrayMode") {
            self.has_tray_mode = true;
        }
        if line.contains("User open main window") {
            self.has_user_open = true;
        }
        if lower.contains("universeid") {
            let universe = universe_id_from_line(line);
            if universe != 0 {
                self.universe_id = universe;
            }
        }

        const PLAY_MARKERS: [&str; 5] = [
            "[FLog::SessionTransitionFSM] Entered play session.",
            "[FLog::SingleSurfaceApp] setStage: (stage:UGCGame)",
            "[FLog::SingleSurfaceApp] launchUGCGame:",
            "[FLog::SessionTransitionFSM] Teleported.",
            "Joining game ",
        ];
        if PLAY_MARKERS.iter().any(|marker| line.contains(marker)) {
            self.last_play = sequence;
            self.has_play_marker = true;
        }

        const APP_MARKERS: [&str; 3] = [
            "[FLog::SessionTransitionFSM] Entered app session.",
            "[FLog::SingleSurfaceApp] setStage: (stage:LuaApp)",
            "[FLog::SingleSurfaceApp] returnToLuaApp: (stage:UGCGame)",
        ];
        if APP_MARKERS.iter().any(|marker| line.contains(marker)) {
            self.last_app = sequence;
        }
        if line.contains("returnToLuaApp: (stage:UGCGame)") {
            self.has_play_marker = true;
        }
        if line.contains("returnToLuaApp") || line.contains("Entered app session.") {
            self.left = sequence;
        }

        if line.contains("Joining game ") {
            self.joined = sequence;
            self.join_job.clear();
            self.join_place = None;
            self.udmux_addr = None;
            self.banner_addr = None;
            self.network_addr = None;
            self.loopback_addr = None;
            if let Some((job, place)) = join_banner_parts(line) {
                self.join_job = job;
                self.join_place = (place > 0).then_some(place);
            }
            // A direct-connect banner can name a public or loopback server on its own.
            if let Some(info) = extract_server_info_from_log(line) {
                if !info.ip.is_empty() {
                    let addr = Some((info.ip, info.port));
                    if lower.contains("udmux") {
                        self.udmux_addr = addr;
                    } else {
                        self.banner_addr = addr;
                    }
                }
                if info.universe_id != 0 {
                    self.universe_id = info.universe_id;
                }
            }
        }

        if line_names_server(line) {
            if let Some(addr) = public_addr_from_network_line(line) {
                if lower.contains("udmux") {
                    self.udmux_addr = Some(addr.clone());
                }
                self.network_addr = Some(addr);
            }
            if let Some(addr) = loopback_addr_from_network_line(line) {
                self.loopback_addr = Some(addr);
            }
        }

        if lower.contains("placeid") {
            if let Some(place) = extract_active_place_id_from_log(line) {
                self.place_marker = Some(place);
            }
        }

    }

    /// The current view. Mirrors `inspect_player_log_text` plus the server extraction rules.
    pub fn snapshot(&self, total_len: u64) -> LogSnapshot {
        let joined_recently = self.joined > 0 && (self.left == 0 || self.joined > self.left);
        let state = if joined_recently {
            LogSessionState::Playing
        } else {
            let has_play =
                self.last_play > 0 || self.has_play_marker || total_len > 32_768;
            if self.last_app > 0 && self.last_app > self.last_play {
                if has_play {
                    LogSessionState::AppAfterPlay
                } else {
                    LogSessionState::AppOnly
                }
            } else if self.last_play > 0 {
                LogSessionState::Playing
            } else if self.has_tray_mode && !self.has_user_open {
                LogSessionState::TrayOnly
            } else {
                LogSessionState::Unknown
            }
        };

        let left_game = matches!(
            state,
            LogSessionState::AppAfterPlay | LogSessionState::AppOnly | LogSessionState::TrayOnly
        );
        if left_game {
            return LogSnapshot {
                state,
                is_handoff: self.has_handoff,
                place_id: None,
                server: None,
            };
        }

        let place_id = self
            .join_place
            .or(self.place_marker)
            .filter(|id| *id > 0);
        let address = self
            .udmux_addr
            .clone()
            .or_else(|| self.banner_addr.clone())
            .or_else(|| self.network_addr.clone())
            .or_else(|| self.loopback_addr.clone());
        let server = if self.joined > 0 {
            address.map(|(ip, port)| ServerInfo {
                ip,
                port,
                job_id: self.join_job.clone(),
                place_id: self.join_place.unwrap_or(0),
                universe_id: self.universe_id,
            })
        } else {
            // Without a banner the address still identifies the server; there is just no
            // job/place to report (the full parser behaves the same way).
            self.network_addr
                .clone()
                .map(|(ip, port)| ServerInfo {
                    ip,
                    port,
                    job_id: String::new(),
                    place_id: 0,
                    universe_id: self.universe_id,
                })
        };

        LogSnapshot {
            state,
            is_handoff: self.has_handoff,
            place_id,
            server,
        }
    }
}

/// Reads a player log once from the head/tail, then only the bytes appended since the last
/// refresh.
#[derive(Debug, Default)]
pub struct TailFollower {
    scanner: LogScanner,
    offset: u64,
    seeded: bool,
    last_read_bytes: u64,
}

impl TailFollower {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    #[allow(dead_code)]
    pub fn scanner(&self) -> &LogScanner {
        &self.scanner
    }

    /// Bytes copied from the file by the most recent refresh. After the first seed this is
    /// exactly the appended length, never the old tail.
    #[allow(dead_code)]
    pub fn last_read_bytes(&self) -> u64 {
        self.last_read_bytes
    }

    #[allow(dead_code)]
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Brings the scanner up to `len`. A shorter file is a new/truncated log and is re-seeded.
    pub fn refresh(&mut self, path: &Path, len: u64) -> std::io::Result<()> {
        self.last_read_bytes = 0;
        if !self.seeded || len < self.offset {
            self.reseed(path, len)?;
            return Ok(());
        }
        if len == self.offset {
            return Ok(());
        }
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::with_capacity((len - self.offset).min(TAIL_BYTES) as usize);
        file.by_ref()
            .take(len - self.offset)
            .read_to_end(&mut bytes)?;
        self.last_read_bytes = bytes.len() as u64;
                    self.scanner.feed(&bytes);
            self.offset += bytes.len() as u64;
        Ok(())
    }

    fn reseed(&mut self, path: &Path, len: u64) -> std::io::Result<()> {
        self.scanner = LogScanner::new();
        self.offset = 0;
        self.seeded = false;
        self.last_read_bytes = 0;
        let mut file = File::open(path)?;
        if len <= TAIL_BYTES {
            let bytes = read_range(&mut file, 0, len)?;
            self.last_read_bytes += bytes.len() as u64;
            self.scanner.feed(&bytes);
        } else {
            let head_end = HEAD_BYTES.min(len);
            let head = read_range(&mut file, 0, head_end)?;
            self.last_read_bytes += head.len() as u64;
            self.scanner.feed(&head);
            self.scanner.discard_partial();
            let tail_start = (len - TAIL_BYTES).max(head_end);
            let tail = read_range(&mut file, tail_start, len)?;
            self.last_read_bytes += tail.len() as u64;
            self.scanner.feed(&tail);
        }
        self.offset = len;
        self.seeded = true;
        Ok(())
    }

    pub fn snapshot(&self, total_len: u64) -> LogSnapshot {
        self.scanner.snapshot(total_len)
    }
}

fn read_range(file: &mut File, start: u64, end: u64) -> std::io::Result<Vec<u8>> {
    if end <= start {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((end - start) as usize);
    file.by_ref().take(end - start).read_to_end(&mut bytes)?;
    Ok(bytes)
}
