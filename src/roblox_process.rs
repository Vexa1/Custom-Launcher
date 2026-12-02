use crate::api::{enc, post_csrf};
#[cfg(windows)]
use crate::auth::data_dir;
use crate::auth::load_settings;
use crate::log_tail::TailFollower;
use crate::settings::Settings;
use crate::types::Msg;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    CloseHandle, FALSE, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, TRUE, WPARAM,
};
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    TerminateProcess,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};
#[cfg(windows)]
use windows_sys::core::BOOL;
#[cfg(windows)]
use winreg::RegKey;
#[cfg(windows)]
use winreg::enums::*;

#[cfg(windows)]
pub const CMD_KEY: &str = r"Software\Classes\roblox-player\shell\open\command";

/// Locate the installed Roblox Player executable.
#[cfg(windows)]
pub fn find_player() -> Option<PathBuf> {
    // Roblox installs per user (%LOCALAPPDATA%) and, on shared machines, machine-wide
    // (Program Files (x86), or Program Files on a 32-bit install). Both layouts are plain
    // `Versions\version-*` folders; the newest player wins across all of them.
    let mut roots: Vec<PathBuf> = Vec::new();
    for var in ["LOCALAPPDATA", "ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(base) = env::var(var) {
            roots.push(PathBuf::from(base).join("Roblox").join("Versions"));
        }
    }
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for base in roots {
        for entry in fs::read_dir(base).ok().into_iter().flatten().flatten() {
            let exe = entry.path().join("RobloxPlayerBeta.exe");
            if let Some(time) = fs::metadata(&exe).ok().and_then(|m| m.modified().ok()) {
                if best.as_ref().is_none_or(|(t, _)| time > *t) {
                    best = Some((time, exe));
                }
            }
        }
    }
    best.map(|(_, path)| path)
}

/// macOS installs Roblox as a single app bundle. Check the usual locations,
/// then look inside `~/Library/Application Support/Roblox/Versions` in case a
/// versioned layout is present.
#[cfg(target_os = "macos")]
pub fn find_player() -> Option<PathBuf> {
    let home = PathBuf::from(env::var("HOME").ok()?);
    let candidates = [
        PathBuf::from("/Applications/Roblox.app"),
        home.join("Applications").join("Roblox.app"),
    ];
    for app in candidates {
        let player = app.join("Contents").join("MacOS").join("RobloxPlayer");
        if player.is_file() {
            return Some(player);
        }
    }
    let versions = home
        .join("Library")
        .join("Application Support")
        .join("Roblox")
        .join("Versions");
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(versions).ok()?.flatten() {
        let player = entry
            .path()
            .join("RobloxPlayer.app")
            .join("Contents")
            .join("MacOS")
            .join("RobloxPlayer");
        if let Some(time) = fs::metadata(&player).ok().and_then(|m| m.modified().ok()) {
            if best.as_ref().is_none_or(|(t, _)| time > *t) {
                best = Some((time, player));
            }
        }
    }
    best.map(|(_, path)| path)
}

/// Directory that holds `ClientSettings/ClientAppSettings.json`.
///
/// Windows uses the active version folder; macOS reads FastFlags from
/// `~/Library/Preferences/com.roblox.Roblox` instead, so there is no version
/// directory to resolve there.
pub fn version_dir_for_player(player: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = player;
        None
    }
    #[cfg(not(target_os = "macos"))]
    {
        player.parent().map(Path::to_path_buf)
    }
}

pub fn apply_fps_setting(target_fps: Option<u32>) -> Result<(), String> {
    let cfg = crate::fastflags::load_fastflags();
    crate::fastflags::sync_client_fastflags(&cfg, target_fps, &[])
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(windows)]
#[repr(C)]
struct NtUnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[cfg(windows)]
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        process_handle: HANDLE,
        process_information_class: u32,
        process_information: *mut std::ffi::c_void,
        process_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

#[cfg(windows)]
fn read_process_cmdline(handle: HANDLE) -> String {
    let mut qwords = vec![0u64; 512];
    let mut ret_len: u32 = 0;
    let mut status = unsafe {
        NtQueryInformationProcess(
            handle,
            60,
            qwords.as_mut_ptr() as *mut std::ffi::c_void,
            (qwords.len() * 8) as u32,
            &mut ret_len,
        )
    };
    if status < 0 && ret_len > (qwords.len() * 8) as u32 && ret_len <= 131_072 {
        qwords.resize((ret_len as usize).div_ceil(8), 0);
        status = unsafe {
            NtQueryInformationProcess(
                handle,
                60,
                qwords.as_mut_ptr() as *mut std::ffi::c_void,
                (qwords.len() * 8) as u32,
                &mut ret_len,
            )
        };
    }
    if status < 0 || qwords.len() * 8 < std::mem::size_of::<NtUnicodeString>() {
        return String::new();
    }
    unsafe {
        let us = &*(qwords.as_ptr() as *const NtUnicodeString);
        let start = qwords.as_ptr() as usize;
        let end = start + qwords.len() * 8;
        let buf_addr = us.buffer as usize;
        let byte_len = us.length as usize;
        if us.buffer.is_null()
            || byte_len == 0
            || byte_len % 2 != 0
            || buf_addr < start
            || buf_addr.saturating_add(byte_len) > end
        {
            return String::new();
        }
        let slice = std::slice::from_raw_parts(us.buffer, byte_len / 2);
        String::from_utf16_lossy(slice)
    }
}

#[cfg(windows)]
fn filetime_to_unix_ms(ft: FILETIME) -> u64 {
    let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    ticks.saturating_sub(116_444_736_000_000_000) / 10_000
}

#[cfg(windows)]
fn read_process_start_ms(handle: HANDLE) -> u64 {
    let mut created = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut zero = created;
    let ok = unsafe { GetProcessTimes(handle, &mut created, &mut zero, &mut zero, &mut zero) };
    if ok != 0 {
        filetime_to_unix_ms(created)
    } else {
        0
    }
}

pub fn parse_crash_handler_attachment(cmd: &str) -> Option<(u32, PathBuf)> {
    let lower = cmd.to_ascii_lowercase();
    let pid_tag = "--annotation=pid=";
    let pid_pos = lower.find(pid_tag)? + pid_tag.len();
    let pid_digits: String = cmd[pid_pos..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let pid = pid_digits.parse::<u32>().ok()?;

    let att_tag = "--attachment=";
    let att_start = lower.find(att_tag)? + att_tag.len();
    let eq_rel = cmd[att_start..].find('=')?;
    let path_start = att_start + eq_rel + 1;
    let rest = &cmd[path_start..];
    let rest_lower = &lower[path_start..];
    let log_end = rest_lower.find(".log")? + 4;
    let raw = rest[..log_end].trim_matches('"');
    if raw.is_empty() {
        None
    } else {
        Some((pid, PathBuf::from(raw)))
    }
}

#[derive(Clone)]
pub struct RbxProc {
    pub pid: u32,
    pub start_ms: u64,
    pub cmdline: String,
}

#[cfg(windows)]
fn scan_roblox_processes() -> (Vec<RbxProc>, HashMap<u32, PathBuf>) {
    let mut players = Vec::new();
    let mut crash_logs = HashMap::new();
    let self_pid = std::process::id();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return (players, crash_logs);
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    if unsafe { Process32FirstW(snap, &mut entry) } != FALSE {
        loop {
            let pid = entry.th32ProcessID;
            if pid != 0 && pid != self_pid {
                let nul = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..nul]);
                let is_player = exe.eq_ignore_ascii_case("RobloxPlayerBeta.exe");
                let is_crash = exe.eq_ignore_ascii_case("RobloxCrashHandler.exe");
                if is_player || is_crash {
                    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
                    if !h.is_null() {
                        let cmdline = read_process_cmdline(h);
                        let start_ms = if is_player {
                            read_process_start_ms(h)
                        } else {
                            0
                        };
                        unsafe { CloseHandle(h) };
                        if is_player {
                            players.push(RbxProc {
                                pid,
                                start_ms,
                                cmdline,
                            });
                        } else if let Some((target_pid, log_path)) =
                            parse_crash_handler_attachment(&cmdline)
                        {
                            crash_logs.insert(target_pid, log_path);
                        }
                    } else if is_player {
                        players.push(RbxProc {
                            pid,
                            start_ms: 0,
                            cmdline: String::new(),
                        });
                    }
                }
            }
            if unsafe { Process32NextW(snap, &mut entry) } == FALSE {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    (players, crash_logs)
}

#[cfg(windows)]
struct CloseWinCtx {
    pid: u32,
    posted: bool,
}

#[cfg(windows)]
unsafe extern "system" fn enum_close_pid_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let ctx = &mut *(lparam as *mut CloseWinCtx);
        let mut win_pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut win_pid);
        if win_pid == ctx.pid && PostMessageW(hwnd, WM_CLOSE, 0 as WPARAM, 0) != FALSE {
            ctx.posted = true;
        }
    }
    TRUE
}

#[cfg(windows)]
pub fn terminate_roblox_process(pid: u32) -> bool {
    let h = unsafe { OpenProcess(PROCESS_TERMINATE, FALSE, pid) };
    if !h.is_null() {
        let ok = unsafe { TerminateProcess(h, 0) } != FALSE;
        unsafe { CloseHandle(h) };
        if ok {
            return true;
        }
    }
    let mut ctx = CloseWinCtx { pid, posted: false };
    unsafe {
        EnumWindows(Some(enum_close_pid_window), (&raw mut ctx) as LPARAM);
    }
    ctx.posted
}

/// macOS process enumeration using libproc (equivalent of the Toolhelp scan).
#[cfg(target_os = "macos")]
const PROC_ALL_PIDS: u32 = 1;

#[cfg(target_os = "macos")]
fn mac_cmdline(pid: u32) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
    let mut size: libc::size_t = 0;
    unsafe {
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return None;
        }
    }
    if size == 0 || size > 1 << 20 {
        return None;
    }
    let mut buf = vec![0u8; size];
    let mut got = size;
    unsafe {
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut got,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return None;
        }
    }
    buf.truncate(got);
    if buf.len() < 4 {
        return None;
    }
    let argc = i32::from_ne_bytes(buf[0..4].try_into().ok()?) as usize;
    let rest = &buf[4..];
    let exec_end = rest.iter().position(|&b| b == 0)?;
    let mut i = exec_end;
    while i < rest.len() && rest[i] == 0 {
        i += 1;
    }
    let mut args = Vec::new();
    for _ in 0..argc.saturating_sub(1) {
        if i >= rest.len() {
            break;
        }
        let Some(end) = rest[i..].iter().position(|&b| b == 0) else {
            break;
        };
        args.push(String::from_utf8_lossy(&rest[i..i + end]).to_string());
        i += end + 1;
    }
    Some(args.join(" "))
}

#[cfg(target_os = "macos")]
fn mac_process_start_ms(pid: u32) -> u64 {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    if n <= 0 {
        return 0;
    }
    info.pbi_start_tvsec
        .saturating_mul(1000)
        .saturating_add(info.pbi_start_tvusec / 1000)
}

#[cfg(target_os = "macos")]
fn scan_roblox_processes() -> (Vec<RbxProc>, HashMap<u32, PathBuf>) {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let mut players = Vec::new();
    let mut crash_logs = HashMap::new();
    let self_pid = std::process::id();

    let mut pids: Vec<libc::pid_t> = vec![0; 1024];
    loop {
        let bytes = pids.len() * std::mem::size_of::<libc::pid_t>();
        let n = unsafe {
            libc::proc_listpids(
                PROC_ALL_PIDS,
                0,
                pids.as_mut_ptr().cast(),
                bytes as libc::c_int,
            )
        };
        if n <= 0 {
            return (players, crash_logs);
        }
        let count = n as usize / std::mem::size_of::<libc::pid_t>();
        if count < pids.len() {
            pids.truncate(count);
            break;
        }
        pids.resize(pids.len() * 2, 0);
    }

    let mut buf = [0u8; 4096];
    for pid in pids {
        if pid <= 0 || pid as u32 == self_pid {
            continue;
        }
        let len = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if len <= 0 {
            continue;
        }
        // Cheap pre-filter on the file name; only allocate for Roblox processes.
        let raw = &buf[..len as usize];
        let base = raw.rsplit(|&b| b == b'/').next().unwrap_or(raw);
        if !base.starts_with(b"Roblox") {
            continue;
        }
        let path = PathBuf::from(OsString::from_vec(raw.to_vec()));
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_player = name == "RobloxPlayer" || name == "RobloxPlayerBeta";
        let is_crash = name == "RobloxCrashHandler";
        if !(is_player || is_crash) {
            continue;
        }
        let cmdline = mac_cmdline(pid as u32).unwrap_or_default();
        if is_player {
            players.push(RbxProc {
                pid: pid as u32,
                start_ms: mac_process_start_ms(pid as u32),
                cmdline,
            });
        } else if let Some((target_pid, log_path)) = parse_crash_handler_attachment(&cmdline) {
            crash_logs.insert(target_pid, log_path);
        }
    }
    (players, crash_logs)
}

/// Cheap liveness check for a PID remembered by a watchdog.
///
/// `kill(pid, 0)` creates no process and allocates nothing; `EPERM` still means the process
/// exists but belongs to someone else, which is enough to keep probing its window.
#[cfg(unix)]
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// The Windows overlay does not need the idle skip; keep the same API there.
#[cfg(not(unix))]
pub fn pid_alive(_pid: u32) -> bool {
    true
}

#[cfg(target_os = "macos")]
pub fn terminate_roblox_process(pid: u32) -> bool {
    // SIGKILL (not SIGTERM): Roblox ignores / delays polite quit requests, which left its
    // Dock dot and menu-bar icon behind. A hard kill ends the process immediately.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) == 0 }
}

/// Force-kills every process that lives inside `Roblox.app` (game, crash handler,
/// installer helpers) so no Dock dot / menu-bar icon is left behind.
/// With `helpers_only` the game executables themselves are spared.
#[cfg(target_os = "macos")]
pub fn force_kill_roblox_bundle(helpers_only: bool) -> usize {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let self_pid = std::process::id();
    let mut pids: Vec<libc::pid_t> = vec![0; 4096];
    let bytes = pids.len() * std::mem::size_of::<libc::pid_t>();
    let n = unsafe {
        libc::proc_listpids(
            PROC_ALL_PIDS,
            0,
            pids.as_mut_ptr().cast(),
            bytes as libc::c_int,
        )
    };
    if n <= 0 {
        return 0;
    }
    pids.truncate(n as usize / std::mem::size_of::<libc::pid_t>());

    let mut buf = [0u8; 4096];
    let mut killed = 0;
    for pid in pids {
        if pid <= 0 || pid as u32 == self_pid {
            continue;
        }
        let len = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if len <= 0 {
            continue;
        }
        let path = PathBuf::from(OsString::from_vec(buf[..len as usize].to_vec()));
        let text = path.to_string_lossy();
        if !text.contains("/Roblox.app/") && !text.contains("/RobloxPlayerInstaller.app/") {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if helpers_only && (name == "RobloxPlayer" || name == "RobloxPlayerBeta") {
            continue;
        }
        if unsafe { libc::kill(pid, libc::SIGKILL) } == 0 {
            killed += 1;
        }
    }
    killed
}

pub use crate::game_log::{
    LogFile, LogSessionState, ServerInfo, extract_active_place_id_from_log,
    extract_server_info_from_log, inspect_player_log_text, is_player_log_name, pick_player_log,
};

/// True when a running Roblox player has a *join banner* in its log.
///
/// The client only writes one when a game is really joined, so the banner is proof of a
/// session on its own. The overlay process uses this instead of trusting the launcher's
/// `game_active` flag: that flag needs the place id to parse, and a log whose lifecycle
/// markers are not recognised left it false for the whole session - which is why the HUD
/// could never appear at all, however healthy the rest of the pipeline was.
pub fn session_banner_active() -> bool {
    // Shares the scan the caller just made (the overlay polls both together).
    let (procs, crash_logs) = enumerate_roblox_processes_cached();
    if procs.is_empty() {
        return false;
    }
    let logs_dir = roblox_logs_dir();
    for p in &procs {
        let Some(path) = find_player_log_for_proc(p, &crash_logs, logs_dir.as_deref()) else {
            continue;
        };
        let (state, _, _, server) = inspect_player_log_full(&path);
        // A play state is a session even when no server address could be parsed. The join
        // banner is in the log, but the only network line of that session can carry the
        // private UDMUX relay, and `extract_server_info_from_log` drops private addresses -
        // requiring a public IP hid the HUD for the whole session.
        if matches!(state, LogSessionState::Playing) {
            return true;
        }
        // No banner, no session: sitting in the Roblox menu must not show the HUD.
        if server.is_none() {
            continue;
        }
        if !matches!(
            state,
            LogSessionState::AppAfterPlay | LogSessionState::AppOnly | LogSessionState::TrayOnly
        ) {
            return true;
        }
    }
    false
}
pub fn inspect_player_log_session(path: &Path) -> (LogSessionState, bool, Option<u64>) {
    let (state, handoff, place, _) = inspect_player_log_full(path);
    (state, handoff, place)
}

type FullLogInspection = (LogSessionState, bool, Option<u64>, Option<ServerInfo>);

/// One log's inspection state. The follower keeps the byte offset and the parsed lifecycle
/// state, so an append costs only the new bytes instead of another 512 KB scan.
struct LogCacheEntry {
    len: u64,
    mtime: Option<SystemTime>,
    follower: TailFollower,
    result: FullLogInspection,
}

/// Last inspection per log file, valid while the file's size and mtime are unchanged.
/// While a game runs the log is polled constantly but rarely changes, so an unchanged file
/// costs one `stat` and a changed one costs only its appended bytes.
fn log_inspection_cache() -> &'static Mutex<HashMap<PathBuf, LogCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, LogCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn inspect_player_log_full(path: &Path) -> FullLogInspection {
    let meta = fs::metadata(path).ok();
    let stamp = meta.as_ref().map(|m| (m.len(), m.modified().ok()));
    if let Some((len, mtime)) = stamp {
        if let Ok(mut cache) = log_inspection_cache().lock() {
            if let Some(entry) = cache.get_mut(path) {
                if entry.len == len && entry.mtime == mtime {
                    return entry.result.clone();
                }
                // A rewrite of the same length is not an append: drop the old state and
                // seed the file again rather than keeping markers from the previous bytes.
                if entry.len == len {
                    entry.follower.reset();
                }
                if entry.follower.refresh(path, len).is_ok() {
                    let snapshot = entry.follower.snapshot(len);
                    let result = (
                        snapshot.state,
                        snapshot.is_handoff,
                        snapshot.place_id,
                        snapshot.server,
                    );
                    entry.len = len;
                    entry.mtime = mtime;
                    entry.result = result.clone();
                    return result;
                }
            } else {
                let mut follower = TailFollower::new();
                if follower.refresh(path, len).is_ok() {
                    let snapshot = follower.snapshot(len);
                    let result = (
                        snapshot.state,
                        snapshot.is_handoff,
                        snapshot.place_id,
                        snapshot.server,
                    );
                    if cache.len() > 16 {
                        cache.clear();
                    }
                    cache.insert(
                        path.to_path_buf(),
                        LogCacheEntry {
                            len,
                            mtime,
                            follower,
                            result: result.clone(),
                        },
                    );
                    return result;
                }
            }
        }
    }
    // Unreadable or racing file: fall back to the old bounded read rather than reporting a
    // false "no session" from a half-observed cache.
    let result = inspect_player_log_full_uncached(path);
    if let Some((len, mtime)) = stamp {
        if let Ok(mut cache) = log_inspection_cache().lock() {
            let mut follower = TailFollower::new();
            if follower.refresh(path, len).is_ok() {
                if cache.len() > 16 {
                    cache.clear();
                }
                cache.insert(
                    path.to_path_buf(),
                    LogCacheEntry {
                        len,
                        mtime,
                        follower,
                        result: result.clone(),
                    },
                );
            }
        }
    }
    result
}

fn inspect_player_log_full_uncached(path: &Path) -> FullLogInspection {
    let Ok(mut f) = fs::File::open(path) else {
        return (LogSessionState::Unknown, false, None, None);
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    const MAX_TAIL: u64 = 512 * 1024;
    if len > MAX_TAIL {
        let _ = f.seek(SeekFrom::Start(len - MAX_TAIL));
    }
    let mut buf = Vec::with_capacity(len.min(MAX_TAIL) as usize);
    if f.read_to_end(&mut buf).is_err() {
        return (LogSessionState::Unknown, false, None, None);
    }
    let text = String::from_utf8_lossy(&buf);
    let (mut state, is_handoff) = inspect_player_log_text(&text, len);
    // In a long session every lifecycle marker can scroll out of the 512 KB tail, which
    // made the state look Unknown and ended the session while the game was still open.
    // The join banner at the head of the log proves the client is in a game.
    let mut head_info = None;
    if state == LogSessionState::Unknown {
        head_info = inspect_player_log_head(path);
        if head_info.as_ref().is_some_and(|(place, _)| place.is_some()) {
            state = LogSessionState::Playing;
        }
    }
    // Parse the join banner / connection line regardless of the lifecycle state. The banner
    // is only written when a game is actually joined, so it is trustworthy on its own; gating
    // it on `Playing` meant a log whose FSM markers were not recognised (the normal case for
    // some macOS client builds) left the server panel and the ping empty for the whole
    // session, even though the address was sitting right there in the file.
    let left_game = matches!(
        state,
        LogSessionState::AppAfterPlay | LogSessionState::AppOnly | LogSessionState::TrayOnly
    );
    let (mut place_id, mut server) = if left_game {
        (None, None)
    } else {
        (
            extract_active_place_id_from_log(&text),
            extract_server_info_from_log(&text),
        )
    };
    // The join banner sits at the *start* of the session, while only the tail of the log
    // is read above. In a long session it scrolls out of that window, which left the
    // overlay stuck on "Detecting server..." and the ping empty for the whole game.
    // Fall back to the head of the file, where the join was written.
    if !left_game && (place_id.is_none() || server.is_none()) {
        let head = head_info.take().or_else(|| inspect_player_log_head(path));
        if let Some((head_place, head_server)) = head {
            if place_id.is_none() {
                place_id = head_place;
            }
            if server.is_none() {
                server = head_server;
            }
        }
    }
    (state, is_handoff, place_id, server)
}

/// Parses the first chunk of a player log (max 256 KB), where the join banner lives.
fn inspect_player_log_head(path: &Path) -> Option<(Option<u64>, Option<ServerInfo>)> {
    let mut f = fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(256 * 1024);
    if f.by_ref().take(256 * 1024).read_to_end(&mut buf).is_err() {
        return None;
    }
    let text = String::from_utf8_lossy(&buf);
    Some((
        extract_active_place_id_from_log(&text),
        extract_server_info_from_log(&text),
    ))
}

pub fn inspect_player_log(path: &Path) -> (LogSessionState, bool) {
    let (state, is_handoff, _) = inspect_player_log_session(path);
    (state, is_handoff)
}

#[cfg(windows)]
pub fn roblox_logs_dir() -> Option<PathBuf> {
    Some(
        PathBuf::from(env::var("LOCALAPPDATA").ok()?)
            .join("Roblox")
            .join("logs"),
    )
}

#[cfg(target_os = "macos")]
pub fn roblox_logs_dir() -> Option<PathBuf> {
    Some(
        PathBuf::from(env::var("HOME").ok()?)
            .join("Library")
            .join("Logs")
            .join("Roblox"),
    )
}

/// One listing of a Roblox logs directory, shared by every process for a second.
///
/// The watcher asks for a log once per Roblox process on every 300 ms tick, and the
/// directory holds every session's log, so the listing and its `stat` calls used to be
/// repeated work that only changed when a new session wrote a file. A stale listing costs
/// at most a tick of delay in finding a brand-new log.
fn player_logs_in(dir: &Path) -> Arc<Vec<LogFile>> {
    type Cache = Option<(PathBuf, Instant, Arc<Vec<LogFile>>)>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    const TTL: Duration = Duration::from_millis(1_000);
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((cached_dir, at, files)) = guard.as_ref() {
            if cached_dir == dir && at.elapsed() < TTL {
                return Arc::clone(files);
            }
        }
    }
    let files = Arc::new(scan_log_dir(dir));
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((dir.to_path_buf(), Instant::now(), Arc::clone(&files)));
    }
    files
}

fn scan_log_dir(dir: &Path) -> Vec<LogFile> {
    let macos = cfg!(target_os = "macos");
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        // Cheap name filter first: only a handful of entries get a `stat`.
        if !is_player_log_name(&name.to_string_lossy(), macos) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        files.push(LogFile {
            path: entry.path(),
            created_ms: unix_ms(meta.created().ok()),
            modified_ms: unix_ms(meta.modified().ok()),
        });
    }
    files
}

fn unix_ms(t: Option<SystemTime>) -> u64 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

pub fn find_player_log_for_proc(
    proc: &RbxProc,
    crash_logs: &HashMap<u32, PathBuf>,
    logs_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(p) = crash_logs.get(&proc.pid) {
        if p.exists() {
            return Some(p.clone());
        }
    }
    let files = player_logs_in(logs_dir?);
    pick_player_log(files.as_slice(), proc.start_ms).map(|p| p.to_path_buf())
}

pub fn close_tray_roblox_processes() -> usize {
    let (procs, crash_logs) = enumerate_roblox_processes();
    let logs_dir = roblox_logs_dir();
    let mut closed = 0;
    for p in procs {
        let lower = p.cmdline.to_ascii_lowercase();
        let is_tray_cmd = lower.contains("--launch-to-tray");
        let is_tray_log = if !is_tray_cmd && lower.is_empty() {
            find_player_log_for_proc(&p, &crash_logs, logs_dir.as_deref())
                .is_some_and(|log| inspect_player_log(&log).0 == LogSessionState::TrayOnly)
        } else {
            false
        };
        if (is_tray_cmd || is_tray_log) && terminate_roblox_process(p.pid) {
            closed += 1;
        }
    }
    closed
}

/// A cheap existence check for the proxy watchdog: one `pgrep`, no log parsing.
///
/// Used only while a system-proxy route is applied, to decide whether Roblox actually started.
pub fn roblox_running_quick() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/pgrep")
            .args(["-x", "RobloxPlayer"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn kill_all_roblox_processes() -> usize {
    kill_all_roblox_processes_reason("closed on request (menu bar or Settings)")
}

/// Closes every Roblox process and records why, so a launch that ends early is explainable
/// from log.txt without a ticket or an address.
pub fn kill_all_roblox_processes_reason(reason: &str) -> usize {
    let (procs, _) = enumerate_roblox_processes();
    let mut closed = 0;
    for p in procs {
        if terminate_roblox_process(p.pid) {
            closed += 1;
        }
    }
    #[cfg(target_os = "macos")]
    {
        closed += force_kill_roblox_bundle(false);
    }
    crate::auth::log(&format!(
        "close: {reason} — {closed} Roblox process(es) stopped"
    ));
    crate::netproxy::record_launch_close(reason, "manual");
    closed
}

pub fn start_roblox_watcher(
    tx: Sender<Msg>,
    ctx: egui::Context,
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    last_launch_ms: Arc<AtomicU64>,
    priority: Arc<AtomicU8>,
) {
    thread::spawn(move || {
        // Multi-instance mode never terminates Roblox processes: a second account's copy
        // looks exactly like the background process the cleanup sweep would close.
        let multi_instance = load_settings().multi_instance;
        let mut seen_app_since: HashMap<u32, Instant> = HashMap::new();
        // Wall-clock age for processes whose start time could not be read from libproc.
        let mut first_seen: HashMap<u32, Instant> = HashMap::new();
        // Processes the log has already shown inside a game at least once. Once a game
        // ended, the app/home screen that follows is safe to close immediately.
        let mut ever_playing: HashSet<u32> = HashSet::new();
        let mut recently_closed: HashMap<u32, Instant> = HashMap::new();
        let mut reported_pids: HashSet<u32> = HashSet::new();
        let mut notified_kill_pids: HashSet<u32> = HashSet::new();
        // Processes the close guards have already explained in log.txt, so the reason is
        // written once instead of every poll.
        let mut guarded_pids: HashSet<u32> = HashSet::new();
        let mut last_sent_session: Option<Option<u64>> = None;
        let mut last_sent_server: Option<Option<ServerInfo>> = None;
        // Whether any Roblox process exists at all. The overlay window uses this so it can
        // stay alive (and keep receiving tray/settings changes) even before the player log
        // tells us which place was joined.
        let mut last_sent_procs: Option<bool> = None;
        // The priority the user picked, and which processes already have it (or refused it).
        // Both are keyed by pid and pruned when the copy exits, so a relaunch is asked again.
        let mut priority_set: HashMap<u32, crate::process_priority::ProcessPriority> =
            HashMap::new();
        let mut priority_refused: HashMap<u32, crate::process_priority::ProcessPriority> =
            HashMap::new();
        while !stop.load(Ordering::Relaxed) {
            let auto_close = enabled.load(Ordering::Relaxed) && !multi_instance;
            if !auto_close {
                seen_app_since.clear();
            }
            let (procs, crash_logs) = enumerate_roblox_processes();
            if procs.is_empty() {
                seen_app_since.clear();
                first_seen.clear();
                ever_playing.clear();
                reported_pids.clear();
                notified_kill_pids.clear();
                guarded_pids.clear();
                priority_set.clear();
                priority_refused.clear();
                recently_closed.retain(|_, t| t.elapsed() < Duration::from_secs(10));
                if last_sent_session != Some(None) {
                    last_sent_session = Some(None);
                    let _ = tx.send(Msg::RobloxSessionUpdated(None));
                    ctx.request_repaint();
                }
                if last_sent_server != Some(None) {
                    last_sent_server = Some(None);
                    let _ = tx.send(Msg::RobloxServerUpdated(None));
                    ctx.request_repaint();
                }
                if last_sent_procs != Some(false) {
                    last_sent_procs = Some(false);
                    let _ = tx.send(Msg::RobloxProcesses(false));
                    crate::netproxy::roblox_running(false);
                    ctx.request_repaint();
                }
                // Nothing is running: poll once a second to keep idle CPU low. A launch
                // made from CREBLOX itself (or a session that just ended) keeps the brisk
                // cadence, so the overlay still appears within a fraction of a second.
                let launch_age_ms =
                    now_unix_ms().saturating_sub(last_launch_ms.load(Ordering::Relaxed));
                let idle = launch_age_ms > 20_000;
                thread::sleep(Duration::from_millis(if idle { 1_000 } else { 300 }));
                continue;
            }

            let now_ms = now_unix_ms();
            let active_pids: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
            // Ask for the user's exact priority on every Roblox process. This runs once per
            // pid per chosen value, and again if the choice changes while a game is running.
            // A refusal is reported once and the process keeps its previous priority; it is
            // never replaced with a quieter setting.
            let desired_priority = crate::process_priority::ProcessPriority::from_index(
                priority.load(Ordering::Relaxed),
            );
            priority_set.retain(|pid, _| active_pids.contains(pid));
            priority_refused.retain(|pid, _| active_pids.contains(pid));
            for p in &procs {
                if priority_set.get(&p.pid) == Some(&desired_priority)
                    || priority_refused.get(&p.pid) == Some(&desired_priority)
                {
                    continue;
                }
                match crate::process_priority::apply(p.pid, desired_priority) {
                    Ok(()) => {
                        priority_set.insert(p.pid, desired_priority);
                        priority_refused.remove(&p.pid);
                        crate::auth::log(&format!(
                            "priority: Roblox pid {} -> {} (nice {})",
                            p.pid,
                            desired_priority.label(),
                            desired_priority.nice()
                        ));
                    }
                    Err(error) => {
                        priority_refused.insert(p.pid, desired_priority);
                        crate::auth::log(&format!(
                            "priority: Roblox pid {} -> {} failed: {error}",
                            p.pid,
                            desired_priority.label()
                        ));
                        let _ = tx.send(Msg::RobloxPriorityFailed {
                            priority: desired_priority,
                            error,
                        });
                        ctx.request_repaint();
                    }
                }
            }
            let launch_age_ms = now_ms.saturating_sub(last_launch_ms.load(Ordering::Relaxed));
            // Never close anything during the first 60 s of a proxied launch: Roblox may still
            // be showing its home screen while the handoff settles, and killing that is what
            // makes the launch look like a crash.
            let proxy_launch_grace = crate::netproxy::proxied_launch_age_ms()
                .is_some_and(|age| age < 60_000);
            seen_app_since.retain(|pid, _| active_pids.contains(pid));
            first_seen.retain(|pid, _| active_pids.contains(pid));
            ever_playing.retain(|pid| active_pids.contains(pid));
            reported_pids.retain(|pid| active_pids.contains(pid));
            notified_kill_pids.retain(|pid| active_pids.contains(pid));
            guarded_pids.retain(|pid| active_pids.contains(pid));
            recently_closed.retain(|pid, t| {
                active_pids.contains(pid) && t.elapsed() < Duration::from_secs(10)
            });

            let logs_dir = roblox_logs_dir();
            let mut active_playing_place: Option<u64> = None;
            let mut active_server: Option<ServerInfo> = None;
            // The server of a session that is actually `Playing`, which is what a hop may
            // leave. `active_server` is broader on purpose (the overlay wants an address
            // even in an unrecognised state), so the two are tracked separately.
            let mut active_playing_server: Option<ServerInfo> = None;
            let mut closed_any = false;
            for p in procs {
                if recently_closed.contains_key(&p.pid) {
                    continue;
                }
                let lower = p.cmdline.to_ascii_lowercase();
                let first_seen_at = *first_seen.entry(p.pid).or_insert_with(Instant::now);
                let proc_age_ms = if p.start_ms > 0 {
                    now_ms.saturating_sub(p.start_ms)
                } else {
                    u64::try_from(first_seen_at.elapsed().as_millis()).unwrap_or(u64::MAX)
                };

                // Always close lingering background tray process when auto_close is enabled
                if auto_close && lower.contains("--launch-to-tray") {
                    if terminate_roblox_process(p.pid) {
                        crate::auth::log(&format!(
                            "close: Roblox pid {} — background tray process (--launch-to-tray)",
                            p.pid
                        ));
                        crate::netproxy::record_launch_close(
                            "background tray process (--launch-to-tray)",
                            "TrayOnly",
                        );
                        recently_closed.insert(p.pid, Instant::now());
                        if notified_kill_pids.insert(p.pid) {
                            let _ = tx.send(Msg::RobloxBackgroundKilled { pid: p.pid });
                            ctx.request_repaint();
                        }
                    }
                    continue;
                }

                let full_session = find_player_log_for_proc(&p, &crash_logs, logs_dir.as_deref())
                    .map(|log| inspect_player_log_full(&log));
                let log_session = full_session
                    .as_ref()
                    .map(|(st, handoff, pid, _)| (*st, *handoff, *pid));
                let log_state = log_session.map(|(st, handoff, _)| (st, handoff));

                let explicit_app = !lower.is_empty()
                    && (lower.contains("--app") || lower.contains("launchmode:app"))
                    && !lower.contains("launchmode:play")
                    && !lower.contains("placelauncher");
                // A process launched for a game (site Play button, private server, deep link)
                // is protected while the game may still be starting: Roblox can spend a
                // while on the app/home screen before the first join marker reaches the
                // log, and killing it there would look like a crash. That protection must
                // not last for the whole process lifetime - it used to, so a game-launched
                // Roblox was never auto-closed after the player left the game.
                let launched_game = lower.contains("launchmode:play")
                    || lower.contains("placelauncher")
                    || lower.contains("roblox-player:");
                let is_playing = matches!(log_state, Some((LogSessionState::Playing, _)));
                if is_playing {
                    ever_playing.insert(p.pid);
                    active_playing_server = full_session.as_ref().and_then(|f| f.3.clone());
                    crate::netproxy::record_launch_in_game();
                }
                let launch_may_be_starting = launched_game
                    && proc_age_ms < 90_000
                    && !ever_playing.contains(&p.pid)
                    && !matches!(log_state, Some((LogSessionState::AppAfterPlay, _)));
                // A CREBLOX Play is a game launch even when its URI travelled through
                // LaunchServices and is not visible in argv. Until the log reaches a game (or
                // explicitly returns to the app after one), this session is unresolved and its
                // Roblox process is never closed.
                let creblox_launch_recent = launch_age_ms < 600_000;
                let game_launch_intent = launched_game || creblox_launch_recent;
                let unresolved_session = game_launch_intent
                    && !ever_playing.contains(&p.pid)
                    && !matches!(log_state, Some((LogSessionState::AppAfterPlay, _)));

                // Adopt the parsed address whenever the log does not show the player
                // having left. `Unknown` used to mean "no server at all", which is exactly
                // why the panel and the ping stayed empty on logs whose lifecycle markers
                // are not recognised.
                let left_game = matches!(
                    log_state,
                    Some((
                        LogSessionState::AppAfterPlay
                            | LogSessionState::AppOnly
                            | LogSessionState::TrayOnly,
                        _
                    ))
                );
                if left_game {
                    active_server = None;
                } else if let Some(server) = full_session.as_ref().and_then(|f| f.3.clone()) {
                    active_server = Some(server);
                }
                if is_playing {
                    let parsed_pid = log_session.and_then(|(_, _, pid)| pid);
                    active_playing_place = Some(match (active_playing_place, parsed_pid) {
                        (_, Some(pid)) if pid > 0 => pid,
                        (Some(prev), _) => prev,
                        _ => 0,
                    });
                }

                let mut close_reason = "unidentified Roblox app window (--app)";
                let should_close = if auto_close && !proxy_launch_grace && !unresolved_session {
                    match log_state {
                        Some((LogSessionState::AppAfterPlay, _)) => {
                            // Roblox wrote `returnToLuaApp` / `Entered app session.`: the game
                            // is over, so this process is safe to close no matter how it was
                            // started.
                            close_reason = "the player log says the game ended (AppAfterPlay)";
                            let first = seen_app_since.entry(p.pid).or_insert_with(Instant::now);
                            first.elapsed() >= Duration::from_millis(700)
                        }
                        Some((LogSessionState::TrayOnly, _)) => {
                            close_reason = "a background tray process was still running (TrayOnly)";
                            proc_age_ms >= 2_000
                        }
                        Some((LogSessionState::AppOnly, false)) => {
                            if launch_may_be_starting {
                                seen_app_since.remove(&p.pid);
                                false
                            } else if launch_age_ms >= 15_000 || explicit_app || launched_game {
                                close_reason = "the Roblox app window was left idle (AppOnly)";
                                let first =
                                    seen_app_since.entry(p.pid).or_insert_with(Instant::now);
                                first.elapsed() >= Duration::from_millis(2_500)
                            } else {
                                seen_app_since.remove(&p.pid);
                                false
                            }
                        }
                        Some((LogSessionState::Playing, _)) => {
                            seen_app_since.remove(&p.pid);
                            false
                        }
                        _ => {
                            // Unknown log state: only close a process we can positively
                            // identify as the Roblox app window (`--app` / `launchmode:app`).
                            // A game that just launched, or one whose log we cannot read,
                            // looks exactly like this — killing it presents as a crash.
                            if explicit_app && proc_age_ms >= 5_000 {
                                let first =
                                    seen_app_since.entry(p.pid).or_insert_with(Instant::now);
                                first.elapsed() >= Duration::from_millis(3_000)
                            } else {
                                false
                            }
                        }
                    }
                } else {
                    if auto_close
                        && (proxy_launch_grace || unresolved_session)
                        && guarded_pids.insert(p.pid)
                    {
                        crate::auth::log(&format!(
                            "close: keeping Roblox pid {} — {} (state {:?})",
                            p.pid,
                            if proxy_launch_grace {
                                "first 60 s of a proxy launch"
                            } else {
                                "session not resolved yet (no in-game state, no AppAfterPlay)"
                            },
                            log_state.map(|(state, _)| state)
                        ));
                    }
                    false
                };

                if should_close {
                    closed_any = true;
                    seen_app_since.remove(&p.pid);
                    reported_pids.remove(&p.pid);
                    crate::auth::log(&format!(
                        "close: Roblox pid {} — {close_reason} — state {:?}",
                        p.pid,
                        log_state.map(|(state, _)| state)
                    ));
                    crate::netproxy::record_launch_close(
                        close_reason,
                        &format!("{:?}", log_state.map(|(state, _)| state)),
                    );
                    if terminate_roblox_process(p.pid) {
                        recently_closed.insert(p.pid, Instant::now());
                        if notified_kill_pids.insert(p.pid) {
                            let _ = tx.send(Msg::RobloxBackgroundKilled { pid: p.pid });
                            let _ = tx.send(Msg::RobloxAppClosed);
                            crate::netproxy::roblox_running(false);
                            ctx.request_repaint();
                        }
                    }
                } else if !auto_close && !is_playing && reported_pids.insert(p.pid) {
                    let _ = tx.send(Msg::RobloxBackgroundDetected {
                        pid: p.pid,
                        is_playing,
                    });
                    ctx.request_repaint();
                }
            }
            // After closing a finished session, sweep leftover Roblox helper processes so the
            // Dock dot / menu-bar icon disappear. Never while a game is running or just launched.
            #[cfg(target_os = "macos")]
            {
                if closed_any && active_playing_place.is_none() && launch_age_ms >= 15_000 {
                    // Helpers only: a game process must never be swept up here.
                    let _ = force_kill_roblox_bundle(true);
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = closed_any;
            // Publish the session to the hop engine. Only a live `Playing` session with both
            // the place and the job known can be hopped; leaving the game clears it, which
            // is what grays the tray submenu out again.
            let hop_context = active_playing_server
                .filter(|s| s.place_id > 0 && !s.job_id.is_empty())
                .map(|s| crate::server_hop::HopContext {
                    place_id: s.place_id,
                    job_id: s.job_id,
                    universe_id: s.universe_id,
                });
            if crate::server_hop::set_context(hop_context) {
                let _ = tx.send(Msg::ServerHopAvailability);
                ctx.request_repaint();
            }
            if last_sent_server.as_ref() != Some(&active_server) {
                // One line per change. With no server this is the only place that separates
                // "the player log was read and had no address in it" from "CREBLOX never
                // found the log", which is otherwise invisible from log.txt.
                match &active_server {
                    Some(s) => crate::auth::log(&format!(
                        // No address: this line ends up in bug reports.
                        "watcher: server place {} (playing place {:?})",
                        s.place_id, active_playing_place
                    )),
                    None => crate::auth::log(&format!(
                        "watcher: no server in the player log (playing place {:?})",
                        active_playing_place
                    )),
                }
                last_sent_server = Some(active_server.clone());
                // Straight into the running overlay's state, not only into a window message:
                // the launcher is hidden for the whole game, so its event loop is not reading
                // messages and the HUD kept the snapshot it opened with (the "Server info
                // unavailable" / "-- ms" that never cleared).
                crate::game_overlay::set_live_server(active_server.as_ref().map(|s| {
                    crate::game_overlay::ServerData {
                        ip: s.ip.clone(),
                        port: s.port,
                        job_id: s.job_id.clone(),
                        place_id: s.place_id,
                    }
                }));
                let _ = tx.send(Msg::RobloxServerUpdated(active_server));
                ctx.request_repaint();
            }
            if last_sent_procs != Some(true) {
                last_sent_procs = Some(true);
                let _ = tx.send(Msg::RobloxProcesses(true));
                crate::netproxy::roblox_running(true);
                ctx.request_repaint();
            }
            if last_sent_session != Some(active_playing_place) {
                last_sent_session = Some(active_playing_place);
                let _ = tx.send(Msg::RobloxSessionUpdated(active_playing_place));
                ctx.request_repaint();
            }
            // A live game is the one time this watcher is the only work left: CREBLOX is in
            // the menu bar and the HUD is idle. One scan a second still notices the process
            // exit promptly without paying the launch/auto-close cadence for a whole session.
            let in_game = active_playing_place.is_some();
            thread::sleep(Duration::from_millis(if in_game {
                1_000
            } else if auto_close {
                300
            } else {
                500
            }));
        }
    });
}

pub fn launch_from_uri(uri: &str, preclean_tray: bool) -> Result<(), String> {
    let settings = load_settings();
    let _ = apply_fps_setting(settings.target_fps);
    if preclean_tray
        && settings.auto_close_roblox
        && !settings.multi_instance
        && close_tray_roblox_processes() > 0
    {
        thread::sleep(Duration::from_millis(100));
    }
    let player =
        find_player().ok_or("Roblox is not installed. Install it once from roblox.com first.")?;
    spawn_player(&player, uri, settings.multi_instance, &settings).map_err(|e| e.to_string())?;
    Ok(())
}

/// The place id inside a `roblox-player:` URI. The launcher URL is percent-encoded, so both
/// `placeId%3D` and a plain `placeId=` are accepted. The URI itself is never stored or logged:
/// it carries the authentication ticket.
pub fn place_id_from_uri(uri: &str) -> u64 {
    let lower = uri.to_ascii_lowercase();
    for needle in ["placeid%3d", "placeid="] {
        let mut from = 0;
        while let Some(offset) = lower[from..].find(needle) {
            let start = from + offset + needle.len();
            let digits: String = lower[start..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(place_id) = digits.parse::<u64>() {
                if place_id > 0 {
                    return place_id;
                }
            }
            from = start;
        }
    }
    0
}

/// Whether this macOS `open` understands `--env`. Catalina and later do; older builds do not,
/// and must get the environment through `launchctl` instead of a direct binary spawn.
#[cfg(target_os = "macos")]
fn open_supports_env() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        Command::new("/usr/bin/open")
            .arg("-h")
            .output()
            .map(|output| {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                text.contains("--env")
            })
            .unwrap_or(false)
    })
}

#[cfg(target_os = "macos")]
fn launchctl_get(key: &str) -> Option<String> {
    let output = Command::new("/bin/launchctl")
        .args(["getenv", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

#[cfg(target_os = "macos")]
fn set_launchctl_env(env: &[(String, String)]) -> Vec<(String, Option<String>)> {
    let mut saved = Vec::with_capacity(env.len());
    for (key, value) in env {
        saved.push((key.clone(), launchctl_get(key)));
        let _ = Command::new("/bin/launchctl")
            .args(["setenv", key, value])
            .status();
    }
    saved
}

#[cfg(target_os = "macos")]
fn restore_launchctl_env(saved: &[(String, Option<String>)]) {
    for (key, old) in saved {
        match old {
            Some(value) => {
                let _ = Command::new("/bin/launchctl")
                    .args(["setenv", key, value])
                    .status();
            }
            None => {
                let _ = Command::new("/bin/launchctl")
                    .args(["unsetenv", key])
                    .status();
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn spawn_player(
    player: &Path,
    uri: &str,
    multi_instance: bool,
    settings: &Settings,
) -> std::io::Result<()> {
    // A game launch is a LaunchServices handoff of the roblox-player: URL. Starting the player
    // binary directly with the URL as argv loses that handoff: Roblox opens its home page and
    // never joins. The direct spawn is gone; the proxy environment is added around `open`
    // instead (`open --env`, or `launchctl setenv` on a macOS whose `open` has no `--env`).
    let place_id = place_id_from_uri(uri);
    let bypass = crate::netproxy::take_proxy_bypass(place_id);
    let routing = if bypass {
        crate::netproxy::LaunchRouting::default()
    } else {
        crate::netproxy::prepare_launch(settings)
    };
    let proxied = routing.proxied;
    let discovered = player
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf);
    let app = discovered.unwrap_or_else(|| PathBuf::from("/Applications/Roblox.app"));

    let open_with_env = |env: &[(String, String)]| -> bool {
        let mut cmd = Command::new("/usr/bin/open");
        if multi_instance {
            cmd.arg("-n");
        }
        for (key, value) in env {
            cmd.arg("--env").arg(format!("{key}={value}"));
        }
        if app.exists() {
            cmd.arg("-a").arg(&app);
        }
        cmd.arg(uri).status().map(|s| s.success()).unwrap_or(false)
    };
    let open_plain = || -> bool {
        let mut cmd = Command::new("/usr/bin/open");
        if multi_instance {
            cmd.arg("-n");
        }
        if app.exists() {
            cmd.arg("-a").arg(&app);
        }
        cmd.arg(uri).status().map(|s| s.success()).unwrap_or(false)
    };

    let mut method = if bypass {
        "open -a, proxy bypassed for this launch".to_string()
    } else if !proxied {
        "open -a, proxy off".to_string()
    } else if routing.env.is_empty() {
        if routing.method == crate::netproxy::RoutingMethod::HostsRedirect {
            // Roblox starts with no proxy variable; the hosts block is what leads it here.
            "open -a, hosts redirect".to_string()
        } else {
            "open -a, system proxy".to_string()
        }
    } else if open_supports_env() {
        "open --env -a".to_string()
    } else {
        "launchctl setenv + open -a".to_string()
    };

    let started = if proxied && !routing.env.is_empty() && open_supports_env() {
        open_with_env(&routing.env)
    } else if proxied && !routing.env.is_empty() {
        let saved = set_launchctl_env(&routing.env);
        let ok = open_plain();
        // `open` returns once LaunchServices has handed the URL over; the player process can
        // start a moment later, so keep the session values until it has had time to inherit
        // them, then put the previous values back.
        thread::sleep(Duration::from_millis(2_000));
        restore_launchctl_env(&saved);
        ok
    } else {
        open_plain()
    };

    if !started {
        // The bundle path failed: try the registered roblox-player handler. Still a URI, so the
        // join is intact; without the proxy if the environment could not be applied.
        crate::auth::log("launch: open -a did not accept the game URI; trying the registered handler");
        let ok = if proxied && !routing.env.is_empty() && open_supports_env() {
            open_with_env(&routing.env)
        } else {
            open_plain()
        };
        if !ok {
            crate::netproxy::roblox_running(false);
            crate::auth::log("launch: Roblox did not accept the game URI; nothing was started");
            return Err(std::io::Error::other(
                "Roblox did not accept the game link. Open Roblox once, then press Play again.",
            ));
        }
        method = "open URI, registered handler".to_string();
    }

    crate::auth::log(&format!(
        "launch: place {place_id} via {method} (routing {:?}, proxy {})",
        routing.method,
        if proxied { "on" } else { "off" }
    ));
    crate::netproxy::record_launch(&method, place_id, proxied);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn spawn_player(
    player: &Path,
    uri: &str,
    _multi_instance: bool,
    settings: &Settings,
) -> std::io::Result<()> {
    // Windows already allows a new player process per spawn; Roblox's own singleton check is
    // inside the client, so there is nothing else to do here. The proxy variables are inherited
    // by the child when the asset proxy is on.
    let place_id = place_id_from_uri(uri);
    let bypass = crate::netproxy::take_proxy_bypass(place_id);
    let routing = if bypass {
        crate::netproxy::LaunchRouting::default()
    } else {
        crate::netproxy::prepare_launch(settings)
    };
    let proxied = routing.proxied;
    let mut cmd = Command::new(player);
    cmd.arg(uri)
        .envs(routing.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    cmd.spawn()?;
    let method = if bypass {
        "direct spawn, proxy bypassed for this launch"
    } else if proxied {
        "direct spawn with proxy environment"
    } else {
        "direct spawn, proxy off"
    };
    crate::auth::log(&format!("launch: place {place_id} via {method}"));
    crate::netproxy::record_launch(method, place_id, proxied);
    Ok(())
}

pub fn build_place_launcher_url(
    place_id: u64,
    job_id: Option<&str>,
    private_server_code: Option<&str>,
) -> String {
    if let Some(code) = private_server_code.map(str::trim).filter(|s| !s.is_empty()) {
        return format!(
            "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestPrivateGame&browserTrackerId=0&placeId={place_id}&linkCode={}&isPlayTogetherGame=false",
            enc(code)
        );
    }
    if let Some(jid) = job_id.map(str::trim).filter(|s| !s.is_empty()) {
        return format!(
            "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestGameJob&browserTrackerId=0&placeId={place_id}&gameId={jid}&isPlayTogetherGame=false"
        );
    }
    format!(
        "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestGame&browserTrackerId=0&placeId={place_id}&isPlayTogetherGame=false"
    )
}

pub fn launch_authenticated(place_id: u64, cookie: &str) -> Result<String, String> {
    launch_authenticated_target(place_id, None, None, cookie)
}

pub fn launch_authenticated_server(
    place_id: u64,
    job_id: Option<&str>,
    cookie: &str,
) -> Result<String, String> {
    launch_authenticated_target(place_id, job_id, None, cookie)
}

pub fn launch_authenticated_private_server(
    place_id: u64,
    link_code: &str,
    cookie: &str,
) -> Result<String, String> {
    launch_authenticated_target(place_id, None, Some(link_code), cookie)
}

fn launch_authenticated_target(
    place_id: u64,
    job_id: Option<&str>,
    private_server_code: Option<&str>,
    cookie: &str,
) -> Result<String, String> {
    let resp = post_csrf(
        "https://auth.roblox.com/v1/authentication-ticket",
        serde_json::json!({}),
        Some(cookie),
        Some("https://www.roblox.com/"),
    )?;
    let ticket = resp
        .header("rbx-authentication-ticket")
        .ok_or_else(|| "Session expired — please sign in again".to_string())?;
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let launcher_url = build_place_launcher_url(place_id, job_id, private_server_code);
    let uri = format!(
        "roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{ms}+placelauncherurl:{}+robloxLocale:en_us+gameLocale:en_us",
        enc(&launcher_url)
    );
    let _ = crate::fastflags::sync_saved_fastflags_before_launch();
    launch_from_uri(&uri, true)?;
    Ok(
        if private_server_code.is_some_and(|s| !s.trim().is_empty()) {
            "Joining private server...".to_string()
        } else if job_id.is_some_and(|s| !s.trim().is_empty()) {
            "Joining selected server...".to_string()
        } else {
            "Launching Roblox (signed in)...".to_string()
        },
    )
}

#[cfg(windows)]
pub fn handler_status() -> String {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey_with_flags(CMD_KEY, KEY_READ) else {
        return "Not registered (Roblox not installed)".to_string();
    };
    let Ok(current) = key.get_value::<String, _>("") else {
        return "Unknown".to_string();
    };
    if let Ok(me) = env::current_exe() {
        let mine = format!("\"{}\" \"%1\"", me.display());
        if current.eq_ignore_ascii_case(&mine) {
            return "creblox (this app)".to_string();
        }
    }
    if current.to_ascii_lowercase().contains("creblox") {
        "creblox (another path)".to_string()
    } else {
        "Default Roblox launcher".to_string()
    }
}

#[cfg(windows)]
pub fn register() -> Result<String, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(CMD_KEY, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("Roblox handler not found: {e}"))?;
    let current: String = key.get_value("").map_err(|e| e.to_string())?;
    let me = env::current_exe().map_err(|e| e.to_string())?;
    let mine = format!("\"{}\" \"%1\"", me.display());
    if current == mine {
        return Ok("Already registered".to_string());
    }
    fs::write(data_dir().join("original_command.txt"), &current).map_err(|e| e.to_string())?;
    key.set_value("", &mine).map_err(|e| e.to_string())?;
    Ok("The launcher now opens Roblox links".to_string())
}

/// Registers `creblox:` for this user so `creblox://party/<code>` links open the launcher.
///
/// Everything lives under `HKCU\Software\Classes`, which needs no administrator rights and
/// no UAC prompt; running it again just rewrites the same two values.
#[cfg(windows)]
pub fn register_invite_protocol() -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let me = env::current_exe().map_err(|e| e.to_string())?;
    let command = format!("\"{}\" \"%1\"", me.display());
    let (key, _) = hkcu
        .create_subkey(r"Software\Classes\creblox")
        .map_err(|e| e.to_string())?;
    key.set_value("", &"URL:CREBLOX party invite".to_string())
        .map_err(|e| e.to_string())?;
    key.set_value("URL Protocol", &String::new())
        .map_err(|e| e.to_string())?;
    let (cmd, _) = hkcu
        .create_subkey(r"Software\Classes\creblox\shell\open\command")
        .map_err(|e| e.to_string())?;
    if cmd.get_value::<String, _>("").ok().as_deref() != Some(command.as_str()) {
        cmd.set_value("", &command).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn restore() -> Result<String, String> {
    let original = fs::read_to_string(data_dir().join("original_command.txt"))
        .map_err(|_| "No backup found".to_string())?;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(CMD_KEY, KEY_WRITE)
        .map_err(|e| e.to_string())?;
    key.set_value("", &original).map_err(|e| e.to_string())?;
    Ok("Original Roblox launcher restored".to_string())
}

// macOS registers the `roblox-player` URL scheme through the application
// bundle's Info.plist and LaunchServices, so there is no registry equivalent
// to rewrite. These keep the same API for the settings screen.
#[cfg(target_os = "macos")]
pub fn handler_status() -> String {
    if find_player().is_none() {
        return "Not installed (install Roblox first)".to_string();
    }
    crate::uri_handoff::mac_handler_status()
}

#[cfg(target_os = "macos")]
pub fn register() -> Result<String, String> {
    crate::uri_handoff::mac_register()
}

#[cfg(target_os = "macos")]
pub fn restore() -> Result<String, String> {
    crate::uri_handoff::mac_restore()
}

type ProcScan = (Vec<RbxProc>, HashMap<u32, PathBuf>);

/// Every Roblox process, plus the crash handlers that point at a log.
pub fn enumerate_roblox_processes() -> ProcScan {
    let scan = scan_roblox_processes();
    // Publish it: the overlay and the launcher window often ask right after the watcher, and
    // a scan is the most expensive thing this module does.
    if let Ok(mut cache) = scan_cache().lock() {
        *cache = Some((Instant::now(), scan.clone()));
    }
    scan
}

fn scan_cache() -> &'static Mutex<Option<(Instant, ProcScan)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, ProcScan)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Same as [`enumerate_roblox_processes`] but reuses a scan younger than a second.
///
/// The watcher stores every scan it makes, so a UI caller (the overlay polls four times a
/// second on macOS, where a scan calls `proc_pidpath` for every pid on the machine) usually
/// gets the watcher's answer instead of paying for a second full scan.
pub fn enumerate_roblox_processes_cached() -> ProcScan {
    const TTL: Duration = Duration::from_millis(1_000);
    if let Ok(guard) = scan_cache().lock() {
        if let Some((at, scan)) = guard.as_ref() {
            if at.elapsed() < TTL {
                return scan.clone();
            }
        }
    }
    enumerate_roblox_processes()
}
