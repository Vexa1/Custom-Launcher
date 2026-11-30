use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, RichText, Sense};
use serde_json::Value;

use crate::auth::load_settings;
use crate::theme::{apply_theme, install_fonts, theme_accent};

pub const CREBLOX_REPO: &str = "Vexa1/Custom-Launcher";
pub const CREBLOX_RELEASES_URL: &str = "https://github.com/Vexa1/Custom-Launcher/releases";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Which archive this build may install is fixed at compile time, so a macOS binary has no code
/// path that accepts `CREBLOX-<version>-windows-x64.zip` and a Windows binary none that accepts
/// the macOS overlay. Non-Apple/Windows hosts only compile the module for `vm-tests`-style reads.
#[cfg(target_os = "macos")]
const WINDOWS_BUILD: bool = false;
#[cfg(windows)]
const WINDOWS_BUILD: bool = true;
#[cfg(not(any(target_os = "macos", windows)))]
const WINDOWS_BUILD: bool = false;
#[cfg(target_os = "macos")]
const UPDATE_TOKEN_SERVICE: &str = "CREBLOX Update Token";

/// Optional fine-grained GitHub token (Contents: Read) for the private repository.
/// It is kept in the macOS Keychain, never in settings.json.
#[cfg(target_os = "macos")]
pub fn github_update_token() -> Option<String> {
    let out = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", UPDATE_TOKEN_SERVICE, "-w"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if token.is_empty() { None } else { Some(token) }
}

#[cfg(not(target_os = "macos"))]
pub fn github_update_token() -> Option<String> {
    None
}

pub fn has_github_update_token() -> bool {
    github_update_token().is_some()
}

#[cfg(target_os = "macos")]
pub fn save_github_update_token(token: &str) -> Result<(), String> {
    let out = Command::new("/usr/bin/security")
        .args([
            "add-generic-password",
            "-s",
            UPDATE_TOKEN_SERVICE,
            "-a",
            "creblox",
            "-w",
            token,
            "-U",
        ])
        .output()
        .map_err(|e| format!("Could not reach the macOS Keychain: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err("Could not save the GitHub token in the macOS Keychain.".to_string())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn save_github_update_token(_token: &str) -> Result<(), String> {
    Err("GitHub update tokens are only supported on macOS.".to_string())
}

#[cfg(target_os = "macos")]
pub fn clear_github_update_token() -> Result<(), String> {
    let out = Command::new("/usr/bin/security")
        .args([
            "delete-generic-password",
            "-s",
            UPDATE_TOKEN_SERVICE,
            "-a",
            "creblox",
        ])
        .output()
        .map_err(|e| format!("Could not reach the macOS Keychain: {e}"))?;
    // Deleting an item that is already gone is fine.
    if out.status.success() || String::from_utf8_lossy(&out.stderr).contains("could not be found") {
        Ok(())
    } else {
        Err("Could not remove the GitHub token from the macOS Keychain.".to_string())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clear_github_update_token() -> Result<(), String> {
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateKind {
    Patch,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrebloxRelease {
    pub version: String,
    pub tag_name: String,
    pub kind: UpdateKind,
    pub title: String,
    pub notes: String,
    pub html_url: String,
    /// GitHub's `published_at` (or `created_at` when it is absent), kept as the raw RFC 3339
    /// timestamp so the updater can tell a just-published release from an old one.
    pub published_at: Option<String>,
    pub exe_url: Option<String>,
    pub exe_name: Option<String>,
    pub exe_size: u64,
    /// macOS source-update zip, taken from a release asset or the release body.
    pub zip_url: Option<String>,
    pub zip_name: Option<String>,
    pub zip_size: u64,
    pub zip_sha256: Option<String>,
    /// True when the zip came from a release asset rather than a link written into the notes.
    /// An asset always carries a checksum, so an asset without one is refused rather than
    /// installed unverified.
    pub zip_from_asset: bool,
    /// Prebuilt Intel macOS app (`CREBLOX-<version>-macos-x64.zip`): a finished `.app` that
    /// installs in seconds. `zip_url` stays the source overlay, the fallback for a release whose
    /// CI build has not attached its app yet.
    pub app_url: Option<String>,
    pub app_name: Option<String>,
    pub app_size: u64,
    pub app_sha256: Option<String>,
    pub app_from_asset: bool,
    pub hotfix_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveHotfix {
    pub fastflag_overrides: HashMap<String, Value>,
    pub auto_close_roblox: Option<bool>,
    pub status_note: Option<String>,
}

#[derive(Clone, Debug)]
pub struct UpdaterArgs {
    pub target_exe: PathBuf,
    pub from_ver: String,
    pub to_ver: String,
    pub exe_url: String,
    pub exe_size: u64,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or("").trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    match (parse_semver(remote), parse_semver(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

pub fn classify_update_kind(remote: &str, current: &str, title: &str, notes: &str) -> UpdateKind {
    let lower_meta = format!("{title}\n{notes}").to_ascii_lowercase();
    if lower_meta.contains("[full]") || lower_meta.contains("[restart]") {
        return UpdateKind::Full;
    }
    if lower_meta.contains("[patch]") || lower_meta.contains("[hotfix]") {
        return UpdateKind::Patch;
    }
    match (parse_semver(remote), parse_semver(current)) {
        (Some((rmaj, rmin, rpat)), Some((cmaj, cmin, cpat))) => {
            if rmaj == cmaj && rmin == cmin && rpat > cpat {
                UpdateKind::Patch
            } else {
                UpdateKind::Full
            }
        }
        _ => UpdateKind::Full,
    }
}

pub fn parse_github_release_update(v: &Value, current_version: &str) -> Option<CrebloxRelease> {
    if v["draft"].as_bool().unwrap_or(false) {
        return None;
    }
    let tag_name = v["tag_name"].as_str()?.trim().to_string();
    if !is_newer_version(&tag_name, current_version) {
        return None;
    }
    let normalized_ver = parse_semver(&tag_name)
        .map(|(a, b, c)| format!("{a}.{b}.{c}"))
        .unwrap_or_else(|| tag_name.trim_start_matches(['v', 'V']).to_string());
    let title = v["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&tag_name)
        .to_string();
    let notes = v["body"].as_str().map(str::trim).unwrap_or("").to_string();
    let html_url = v["html_url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(CREBLOX_RELEASES_URL)
        .to_string();
    let kind = classify_update_kind(&tag_name, current_version, &title, &notes);
    let published_at = v["published_at"]
        .as_str()
        .or_else(|| v["created_at"].as_str())
        .map(str::to_string);

    let mut chosen_exe: Option<(String, String, u64, bool)> = None;
    let mut zip_assets: Vec<crate::release_links::ZipAsset> = Vec::new();
    let mut hotfix_url: Option<String> = None;
    if let Some(assets) = v["assets"].as_array() {
        for a in assets {
            let Some(name) = a["name"].as_str() else {
                continue;
            };
            let Some(url) = a["browser_download_url"].as_str() else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if lower == "hotfix.json" || lower.ends_with(".hotfix.json") {
                hotfix_url = Some(url.to_string());
                continue;
            }
            if lower.ends_with(".zip") {
                zip_assets.push(crate::release_links::ZipAsset {
                    name,
                    url,
                    size: a["size"].as_u64().unwrap_or(0),
                });
                continue;
            }
            // macOS builds are distributed as an app bundle / zip from the
            // Releases page, not as a bare Windows .exe, so only Windows looks
            // for an in-place binary asset here.
            if cfg!(target_os = "macos") {
                continue;
            }
            if !lower.ends_with(".exe") {
                continue;
            }
            let preferred = lower.contains("creblox");
            let size = a["size"].as_u64().unwrap_or(0);
            let replace = match &chosen_exe {
                None => true,
                Some((_, _, _, was_pref)) => !was_pref && preferred,
            };
            if replace {
                chosen_exe = Some((url.to_string(), name.to_string(), size, preferred));
            }
        }
    }

    let (exe_url, exe_name, exe_size) = match chosen_exe {
        Some((u, n, sz, _)) => (Some(u), Some(n), sz),
        None => (None, None, 0),
    };
    // Which archive belongs to this platform is `release_links`' rule, so the VM tests cover it
    // instead of it living in the JSON parser. Assets come first; the notes are the documented
    // fallback for the macOS overlay. A foreign build is ignored, never used as a fallback.
    let chosen_zip =
        crate::release_links::pick_zip_asset(&zip_assets, WINDOWS_BUILD, Some(&normalized_ver));
    let (zip_url, zip_name, zip_size, zip_sha256, zip_from_asset) = match chosen_zip {
        Some(asset) => (
            Some(asset.url.to_string()),
            Some(asset.name.to_string()),
            asset.size,
            crate::release_links::zip_checksum(&notes, asset.url, true),
            true,
        ),
        None => match crate::release_links::notes_zip(&notes, WINDOWS_BUILD) {
            Some((url, sha256)) => {
                let name = file_name_from_url(&url);
                (Some(url), Some(name), 0, sha256, false)
            }
            None => (None, None, 0, None, false),
        },
    };
    // The prebuilt app is macOS' fast path. It is kept beside `zip_url`, never in place of it:
    // a release without the asset must still update from the source overlay.
    let (app_url, app_name, app_size, app_sha256, app_from_asset) = if WINDOWS_BUILD {
        (None, None, 0, None, false)
    } else {
        match crate::release_links::pick_macos_app_asset(&zip_assets, Some(&normalized_ver)) {
            Some(asset) => (
                Some(asset.url.to_string()),
                Some(asset.name.to_string()),
                asset.size,
                crate::release_links::zip_checksum(&notes, asset.url, true),
                true,
            ),
            None => match crate::release_links::macos_app_zip(&notes) {
                Some((url, sha256)) => {
                    let name = file_name_from_url(&url);
                    (Some(url), Some(name), 0, sha256, false)
                }
                None => (None, None, 0, None, false),
            },
        }
    };

    // A Windows tag with neither a zip nor an .exe has nothing this machine can install: report
    // it as no update instead of offering a download that cannot work. macOS always keeps the
    // overlay link, so its older releases stay updatable.
    #[cfg(windows)]
    if zip_url.is_none() && exe_url.is_none() {
        return None;
    }

    Some(CrebloxRelease {
        version: normalized_ver,
        tag_name,
        kind,
        title,
        notes,
        html_url,
        published_at,
        exe_url,
        exe_name,
        exe_size,
        zip_url,
        zip_name,
        zip_size,
        zip_sha256,
        zip_from_asset,
        app_url,
        app_name,
        app_size,
        app_sha256,
        app_from_asset,
        hotfix_url,
    })
}

/// The file name at the end of a download URL, without a query string or fragment.
fn file_name_from_url(url: &str) -> String {
    url.rsplit('/')
        .next()
        .unwrap_or("creblox-update.zip")
        .split(['?', '#'])
        .next()
        .unwrap_or("creblox-update.zip")
        .to_string()
}

/// The answer to one latest-release check. `not_modified` is GitHub's 304: the ETag still
/// matches, so the release the launcher already knows about is still the latest one.
#[derive(Clone, Debug, Default)]
pub struct UpdateCheck {
    pub release: Option<CrebloxRelease>,
    pub not_modified: bool,
    pub etag: Option<String>,
}

/// Checks the latest release, sending `If-None-Match` when a previous ETag is known.
/// A 304 is a successful, empty answer: near-zero bandwidth and no rate-limit spend.
pub fn check_creblox_update(
    token: Option<&str>,
    etag: Option<&str>,
) -> Result<UpdateCheck, String> {
    if CREBLOX_REPO.is_empty() {
        return Ok(UpdateCheck::default());
    }
    let url = format!("https://api.github.com/repos/{CREBLOX_REPO}/releases/latest");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(12))
        .build();
    let mut req = agent
        .get(&url)
        .set("User-Agent", concat!("creblox/", env!("CARGO_PKG_VERSION")))
        .set("Accept", "application/vnd.github+json");
    if let Some(token) = token {
        req = req.set("Authorization", &format!("Bearer {token}"));
    }
    if let Some(etag) = etag {
        req = req.set("If-None-Match", etag);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(304, _)) => {
            return Ok(UpdateCheck {
                release: None,
                not_modified: true,
                etag: etag.map(str::to_string),
            });
        }
        Err(ureq::Error::Status(404, _)) => {
            return Err(if token.is_none() {
                "The update repository is private. Add a read-only GitHub token in Settings → Launcher Updates.".to_string()
            } else {
                "This GitHub token cannot see the update repository, or it has no releases."
                    .to_string()
            });
        }
        Err(ureq::Error::Status(401, _)) => {
            return Err(
                "GitHub rejected the update token. Replace it in Settings → Launcher Updates."
                    .to_string(),
            );
        }
        Err(ureq::Error::Status(403, _)) => {
            return Err("GitHub blocked or rate-limited the update check. Add a GitHub token in Settings → Launcher Updates, or try again later.".to_string());
        }
        Err(ureq::Error::Status(code, _)) => {
            return Err(format!("GitHub returned HTTP {code}"));
        }
        Err(e) => return Err(format!("Could not reach update server: {e}")),
    };
    let new_etag = resp
        .header("etag")
        .map(str::to_string)
        .or_else(|| etag.map(str::to_string));
    let text = resp.into_string().map_err(|e| e.to_string())?;
    let json: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(UpdateCheck {
        release: parse_github_release_update(&json, env!("CARGO_PKG_VERSION")),
        not_modified: false,
        etag: new_etag,
    })
}

pub fn parse_live_hotfix_str(text: &str) -> Result<LiveHotfix, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("Invalid hotfix JSON: {e}"))?;
    let mut fastflag_overrides = HashMap::new();
    if let Some(obj) = v["fastflags"].as_object() {
        for (k, val) in obj {
            fastflag_overrides.insert(k.clone(), val.clone());
        }
    }
    let auto_close_roblox = v["auto_close_roblox"].as_bool();
    let status_note = v["note"]
        .as_str()
        .or_else(|| v["message"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok(LiveHotfix {
        fastflag_overrides,
        auto_close_roblox,
        status_note,
    })
}

pub fn download_hotfix(url: &str) -> Result<LiveHotfix, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(12))
        .build();
    let resp = agent
        .get(url)
        .set("User-Agent", concat!("creblox/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Failed fetching hotfix: {e}"))?;
    let text = resp.into_string().map_err(|e| e.to_string())?;
    parse_live_hotfix_str(&text)
}

pub fn updates_dir() -> PathBuf {
    crate::auth::data_dir().join("updates")
}

pub fn downloaded_update_path(version: &str) -> PathBuf {
    updates_dir().join(format!("CREBLOX-{version}-update.zip"))
}

/// Where the prebuilt macOS app archive is cached.
pub fn downloaded_macos_app_path(version: &str) -> PathBuf {
    updates_dir().join(crate::release_links::macos_app_zip_name(version))
}

/// Whether the cached update for `version` is the prebuilt macOS app rather than the source
/// overlay. A prebuilt app is the fast path and is never delayed by the wait guard.
pub fn cached_update_is_prebuilt(version: &str) -> bool {
    downloaded_macos_app_path(version).is_file()
}

/// The update already downloaded for `version`: the prebuilt app when it is the one that was
/// fetched, otherwise the source overlay.
pub fn cached_update_zip(version: &str) -> Option<PathBuf> {
    let app = downloaded_macos_app_path(version);
    if app.is_file() {
        return Some(app);
    }
    let source = downloaded_update_path(version);
    source.is_file().then_some(source)
}

/// The file name the update card shows for this platform's download.
pub fn update_download_name(release: &CrebloxRelease) -> Option<&str> {
    if cfg!(target_os = "macos") && release.app_url.is_some() {
        release.app_name.as_deref()
    } else {
        release.zip_name.as_deref()
    }
}

/// Whether this platform has an installable archive: the prebuilt macOS app or the source
/// overlay. A release may carry the app alone, so gating the download on `zip_url` would hide an
/// update that this Mac can install.
pub fn has_update_zip(release: &CrebloxRelease) -> bool {
    release.zip_url.is_some() || (cfg!(target_os = "macos") && release.app_url.is_some())
}

/// The exact status shown while a new macOS release has not attached its prebuilt app yet.
pub const PREBUILT_WAIT_STATUS: &str = "Waiting for prebuilt macOS binary...";

/// Whether this Mac should wait for the release's prebuilt app instead of downloading the source
/// overlay. Only a release published in the last ten minutes gets the grace period; an older
/// release still falls back so a broken CI job cannot strand updates forever. Windows (and a
/// host build on Linux) never waits for the macOS asset.
pub fn waits_for_prebuilt(release: &CrebloxRelease) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    crate::release_links::waits_for_macos_prebuilt(
        release.app_url.as_deref(),
        release.published_at.as_deref(),
        now,
    )
}

/// The size the update card shows and the progress bar starts from.
pub fn update_download_size(release: &CrebloxRelease) -> u64 {
    if cfg!(target_os = "macos") && release.app_url.is_some() {
        release.app_size
    } else {
        release.zip_size
    }
}

/// One archive to download, already resolved to this platform's install order.
struct UpdateArchive {
    url: String,
    name: String,
    size: u64,
    sha256: Option<String>,
    from_asset: bool,
    dest: PathBuf,
}

/// This platform's archive: on macOS the prebuilt app first, then the source overlay. Windows
/// keeps its own x64 zip from the release link.
fn update_archive(release: &CrebloxRelease) -> Result<UpdateArchive, String> {
    if cfg!(target_os = "macos") {
        if let Some(url) = release.app_url.as_deref() {
            return Ok(UpdateArchive {
                url: url.to_string(),
                name: release
                    .app_name
                    .clone()
                    .unwrap_or_else(|| crate::release_links::macos_app_zip_name(&release.version)),
                size: release.app_size,
                sha256: release.app_sha256.clone(),
                from_asset: release.app_from_asset,
                dest: downloaded_macos_app_path(&release.version),
            });
        }
    }
    let url = release
        .zip_url
        .clone()
        .ok_or_else(|| "This release has no update zip link.".to_string())?;
    Ok(UpdateArchive {
        name: release
            .zip_name
            .clone()
            .unwrap_or_else(|| file_name_from_url(&url)),
        url,
        size: release.zip_size,
        sha256: release.zip_sha256.clone(),
        from_asset: release.zip_from_asset,
        dest: downloaded_update_path(&release.version),
    })
}

/// SHA-256 of the downloaded archive, computed in Rust.
///
/// This used to run `/usr/bin/shasum` and fall back to `shasum` on the PATH. Neither exists on a
/// stock Windows install, so the Windows update could only ever fail here - and shelling out put
/// the integrity check behind a tool the user's machine may not have.
fn sha256_of(path: &Path) -> Result<String, String> {
    crate::sha256::file_hex(path)
}

/// Downloads this platform's update zip (a release asset, or the body link on macOS), checks
/// that it really is a zip, and verifies its SHA-256 before the caller may install it.
/// An asset must carry a checksum; a hand-written body link may omit one.
pub fn download_update_zip(
    release: &CrebloxRelease,
    downloaded: &AtomicU64,
    total: &AtomicU64,
    ctx: &egui::Context,
) -> Result<PathBuf, String> {
    let archive = update_archive(release)?;
    fs::create_dir_all(updates_dir())
        .map_err(|e| format!("Could not create the update folder: {e}"))?;
    let dest = archive.dest.clone();
    let part = dest.with_extension("zip.part");
    let _ = fs::remove_file(&part);

    downloaded.store(0, Ordering::Relaxed);
    total.store(archive.size, Ordering::Relaxed);
    ctx.request_repaint();

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(120))
        .build();
    let resp = agent
        .get(&archive.url)
        .set("User-Agent", concat!("creblox/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Update download failed: {e}"))?;

    if let Some(len) = resp
        .header("content-length")
        .and_then(|s| s.parse::<u64>().ok())
    {
        if len > 0 {
            total.store(len, Ordering::Relaxed);
        }
    }

    let mut file =
        fs::File::create(&part).map_err(|e| format!("Could not write the update file: {e}"))?;
    let mut reader = resp.into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut written: u64 = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(&part);
            format!("Update download interrupted: {e}")
        })?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(&part);
            format!("Could not save the update file: {e}")
        })?;
        written += n as u64;
        downloaded.store(written, Ordering::Relaxed);
        ctx.request_repaint();
    }
    file.flush()
        .map_err(|e| format!("Could not finish the update download: {e}"))?;
    drop(file);

    let mut magic = [0u8; 4];
    let valid_zip = fs::File::open(&part)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && &magic[..2] == b"PK";
    if !valid_zip {
        let _ = fs::remove_file(&part);
        return Err("Downloaded file is not a valid update zip.".to_string());
    }
    if archive.size > 0 && written != archive.size {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "The update download stopped early ({written} of {} bytes).",
            archive.size
        ));
    }
    // An asset is published by our own workflow, which always prints its checksum: no
    // checksum means the notes were edited wrong, and an unverified exe must never replace a
    // working install.
    if archive.from_asset && archive.sha256.is_none() {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "This release publishes no SHA-256 for {}, so CREBLOX will not install it. Get it from the Releases page instead.",
            archive.name
        ));
    }
    if let Some(expected) = &archive.sha256 {
        let actual = sha256_of(&part)?;
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&part);
            return Err("Update zip failed SHA-256 verification.".to_string());
        }
    }
    fs::rename(&part, &dest).map_err(|e| format!("Could not store the update file: {e}"))?;
    Ok(dest)
}

#[cfg(target_os = "macos")]
pub fn source_folder() -> Option<PathBuf> {
    let raw = fs::read_to_string(crate::auth::data_dir().join("source-folder")).ok()?;
    let path = PathBuf::from(raw.trim());
    if path.join("Cargo.toml").is_file() && path.join("scripts/update-macos.sh").is_file() {
        Some(path)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn is_update_root(path: &Path) -> bool {
    path.join("Cargo.toml").is_file() && path.join("scripts/update-macos.sh").is_file()
}

#[cfg(target_os = "macos")]
fn find_update_root(dir: &Path, depth: u8) -> Option<PathBuf> {
    if is_update_root(dir) {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_update_root(&path, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn extract_update_zip(zip: &Path, dest: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let out = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(zip)
        .arg(dest)
        .output();
    #[cfg(not(target_os = "macos"))]
    let out = Command::new("unzip")
        .args(["-q", "-o"])
        .arg(zip)
        .arg("-d")
        .arg(dest)
        .output();

    let out = out.map_err(|e| format!("Could not extract the update zip: {e}"))?;
    if !out.status.success() {
        let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if detail.is_empty() {
            "Could not extract the update zip.".to_string()
        } else {
            format!("Could not extract the update zip: {detail}")
        });
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// Stages the silent in-app update reports to the window. The UI draws the bar and the
/// streamed log from this, so updating never opens a Terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStage {
    Extracting,
    Installing,
    Restarting,
}

impl UpdateStage {
    pub fn label(self) -> &'static str {
        match self {
            UpdateStage::Extracting => "Extracting...",
            UpdateStage::Installing => "Installing...",
            UpdateStage::Restarting => "Restarting CREBLOX...",
        }
    }
}

/// Shared between the update thread and the UI; every field is an `Arc`, so cloning is cheap.
#[derive(Clone)]
pub struct UpdateProgress {
    stage: Arc<Mutex<UpdateStage>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Default for UpdateProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateProgress {
    pub fn new() -> Self {
        Self {
            stage: Arc::new(Mutex::new(UpdateStage::Extracting)),
            log: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn stage(&self) -> UpdateStage {
        self.stage
            .lock()
            .map(|stage| *stage)
            .unwrap_or(UpdateStage::Extracting)
    }

    pub fn set_stage(&self, stage: UpdateStage, ctx: &egui::Context) {
        if let Ok(mut slot) = self.stage.lock() {
            *slot = stage;
        }
        ctx.request_repaint();
    }

    /// The lines shown in the collapsible Details box.
    pub fn log(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.log)
    }

    fn push(&self, line: impl AsRef<str>, ctx: &egui::Context) {
        let line = line.as_ref().trim_end().to_string();
        if line.is_empty() {
            return;
        }
        if let Ok(mut lines) = self.log.lock() {
            if lines.len() >= 400 {
                lines.remove(0);
            }
            lines.push(line.clone());
        }
        if let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(crate::auth::data_dir().join("update.log"))
        {
            let _ = writeln!(file, "{line}");
        }
        ctx.request_repaint();
    }
}

/// Starts the freshly swapped build. `--updated` tells it to skip the "focus the copy that is
/// already running" check, because that copy is this process, still on its way out.
#[cfg(windows)]
fn spawn_updated_exe(exe: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    Command::new(exe)
        .arg("--updated")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("The update was installed but CREBLOX could not reopen: {e}"))
}

/// Windows self-update: unzip, sanity-check, swap, reopen. The swap is the same retrying
/// rename the .exe asset path uses, so a running launcher is replaced in place with no
/// helper process, no script and no admin prompt.
#[cfg(windows)]
fn install_windows_exe_update(
    zip: &Path,
    progress: &UpdateProgress,
    ctx: &egui::Context,
) -> Result<(), String> {
    progress.set_stage(UpdateStage::Extracting, ctx);
    let staging = updates_dir().join("exe-staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("Could not create the update folder: {e}"))?;
    progress.push("Extracting the new creblox.exe.".to_string(), ctx);
    let staged = match crate::zip_update::extract_launcher(zip, &staging) {
        Ok(path) => path,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    if let Err(e) = crate::zip_update::verify_launcher(&staged) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    progress.set_stage(UpdateStage::Installing, ctx);
    let current = std::env::current_exe()
        .map_err(|e| format!("Could not locate the running CREBLOX: {e}"))?;
    progress.push(format!("Replacing {}.", current.display()), ctx);
    swap_binary_with_retries(&current, &staged)?;
    let _ = fs::remove_dir_all(&staging);

    progress.set_stage(UpdateStage::Restarting, ctx);
    progress.push(
        "The new build is in place; reopening CREBLOX.".to_string(),
        ctx,
    );
    spawn_updated_exe(&current)
}

/// Applies a downloaded release. macOS rebuilds the bundle from the source overlay; Windows
/// ships one exe and swaps it in place.
pub fn install_update_in_app(
    zip: &Path,
    version: &str,
    progress: &UpdateProgress,
    ctx: &egui::Context,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _ = version;
        install_windows_exe_update(zip, progress, ctx)
    }
    #[cfg(target_os = "macos")]
    {
        install_macos_update_in_app(zip, version, progress, ctx)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (zip, version, progress, ctx);
        Err("The silent self-update is supported on macOS and Windows.".to_string())
    }
}

/// macOS installs the prebuilt app when the release attached one, and otherwise falls back to
/// compiling the source overlay. The archive's own name decides, because that is what the
/// download step chose and cached.
#[cfg(target_os = "macos")]
fn install_macos_update_in_app(
    zip: &Path,
    version: &str,
    progress: &UpdateProgress,
    ctx: &egui::Context,
) -> Result<(), String> {
    if is_prebuilt_app_zip(zip) {
        install_macos_prebuilt_in_app(zip, version, progress, ctx)
    } else {
        install_macos_source_in_app(zip, version, progress, ctx)
    }
}

/// Whether a download is the prebuilt `.app` rather than the source overlay.
#[cfg(target_os = "macos")]
fn is_prebuilt_app_zip(zip: &Path) -> bool {
    zip.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(crate::release_links::is_macos_app_zip)
}

/// Installs a CI-built `CREBLOX.app`: extract, make the bundle launchable, swap it in and
/// reopen. No cargo, no source folder, no compiler - this is the path that turns an update into
/// a few seconds instead of a several-minute build on the user's Mac.
#[cfg(target_os = "macos")]
fn install_macos_prebuilt_in_app(
    zip: &Path,
    version: &str,
    progress: &UpdateProgress,
    ctx: &egui::Context,
) -> Result<(), String> {
    progress.set_stage(UpdateStage::Extracting, ctx);
    let staging = updates_dir().join(format!("app-{version}"));
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|e| format!("Could not clear the old update files: {e}"))?;
    }
    fs::create_dir_all(&staging)
        .map_err(|e| format!("Could not create the update staging folder: {e}"))?;
    progress.push(
        format!("Extracting the prebuilt CREBLOX {version} app."),
        ctx,
    );
    extract_update_zip(zip, &staging)?;
    let app = find_app_bundle(&staging, 2)
        .ok_or_else(|| "The prebuilt update does not contain CREBLOX.app.".to_string())?;

    progress.set_stage(UpdateStage::Installing, ctx);
    progress.push(
        "Fixing permissions and clearing quarantine on the new app.",
        ctx,
    );
    make_app_launchable(&app)?;

    progress.set_stage(UpdateStage::Restarting, ctx);
    progress.push(
        "The new build is ready; replacing CREBLOX and reopening it.",
        ctx,
    );
    spawn_relaunch_waiter(std::process::id(), &app)
}

/// The `CREBLOX.app` in an extracted update, located by its launcher rather than by folder
/// name: `ditto` keeps the folder the archive carried, which is not part of the contract.
#[cfg(target_os = "macos")]
fn find_app_bundle(dir: &Path, depth: u8) -> Option<PathBuf> {
    if dir.extension().is_some_and(|ext| ext == "app")
        && dir.join("Contents/MacOS/creblox").is_file()
    {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_app_bundle(&path, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// A zip built by `ditto` carries its own mode bits, but an archive from another tool may not:
/// the launcher must be executable, and the bundle must be free of the quarantine flag before
/// `open` will start it. Re-signing ad-hoc afterwards is what `build-macos-app.sh` does too.
#[cfg(target_os = "macos")]
fn make_app_launchable(app: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let macos_dir = app.join("Contents/MacOS");
    let entries = fs::read_dir(&macos_dir)
        .map_err(|e| format!("The new app has no Contents/MacOS folder: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let mut permissions = fs::metadata(&path)
                .map_err(|e| format!("Could not read {}: {e}", path.display()))?
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&path, permissions)
                .map_err(|e| format!("Could not make {} executable: {e}", path.display()))?;
        }
    }
    let _ = Command::new("/usr/bin/xattr")
        .args(["-cr"])
        .arg(app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("/usr/bin/codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

/// The source fallback: extract the overlay, copy it over the user's folder, build and swap.
/// Replaces the old "open Terminal and run a generated script" installer: extract, copy,
/// build and a detached swap-and-reopen all happen with piped stdio, on the caller's thread.
#[cfg(target_os = "macos")]
fn install_macos_source_in_app(
    zip: &Path,
    version: &str,
    progress: &UpdateProgress,
    ctx: &egui::Context,
) -> Result<(), String> {
    let source = source_folder().ok_or_else(|| {
        "Could not find the app source folder. Use Download in Browser / Releases once."
            .to_string()
    })?;
    preflight(&source)?;

    progress.set_stage(UpdateStage::Extracting, ctx);
    let staging = updates_dir().join(format!("extract-{version}"));
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|e| format!("Could not clear the old update files: {e}"))?;
    }
    fs::create_dir_all(&staging)
        .map_err(|e| format!("Could not create the update staging folder: {e}"))?;
    progress.push(format!("Extracting CREBLOX {version}."), ctx);
    extract_update_zip(zip, &staging)?;
    let root = find_update_root(&staging, 2)
        .ok_or_else(|| "The update zip does not contain an app source folder.".to_string())?;

    progress.set_stage(UpdateStage::Installing, ctx);
    progress.push(format!("Copying the update into {}.", source.display()), ctx);
    copy_tree(&root, &source)?;
    apply_removals(&source, progress, ctx);

    progress.push("Building CREBLOX. This is the slow part...", ctx);
    let cargo = cargo_binary().ok_or_else(|| {
        "cargo was not found, so CREBLOX cannot be rebuilt. Install Rust from https://rustup.rs and update again.".to_string()
    })?;
    let status = run_streamed(
        Path::new("/bin/bash"),
        &["scripts/build-macos-app.sh"],
        &source,
        progress,
        ctx,
        &[("NO_INSTALL", "1")],
        Some(&cargo),
    )?;
    if !status.success() {
        return Err(format!(
            "The build failed (exit {}). Open the error log for the output.",
            status.code().unwrap_or(-1)
        ));
    }

    let built = source.join("dist/CREBLOX.app");
    if !built.is_dir() {
        return Err("The build finished but dist/CREBLOX.app is missing.".to_string());
    }

    progress.set_stage(UpdateStage::Restarting, ctx);
    progress.push(
        "The new build is ready; replacing CREBLOX and reopening it.",
        ctx,
    );
    spawn_relaunch_waiter(std::process::id(), &built)
}

/// Fails before touching anything, with a sentence the window can show.
#[cfg(target_os = "macos")]
fn preflight(source: &Path) -> Result<(), String> {
    for needed in ["Cargo.toml", "scripts/build-macos-app.sh"] {
        if !source.join(needed).is_file() {
            return Err(format!(
                "The CREBLOX source folder is missing {needed}. Install from the full archive once, then update again."
            ));
        }
    }
    let probe = source.join(".creblox-write-test");
    if let Err(e) = fs::write(&probe, b"ok") {
        return Err(format!(
            "The CREBLOX source folder is not writable ({}): {e}",
            source.display()
        ));
    }
    let _ = fs::remove_file(&probe);
    let cargo = cargo_binary().ok_or_else(|| {
        "cargo was not found, so CREBLOX cannot be rebuilt. Install Rust from https://rustup.rs and update again.".to_string()
    })?;
    let probe = Command::new(&cargo)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cargo will not run: {e}"))?;
    if !probe.status.success() {
        return Err(
            "cargo is installed but will not run (no default toolchain). Run: rustup default stable"
                .to_string(),
        );
    }
    Ok(())
}

/// A GUI-launched app has a minimal PATH, so cargo is looked up where it is installed.
#[cfg(target_os = "macos")]
fn cargo_binary() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join(".cargo/bin/cargo"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/cargo"));
    candidates.push(PathBuf::from("/usr/local/bin/cargo"));
    if let Some(path) = candidates.into_iter().find(|path| path.is_file()) {
        return Some(path);
    }
    let out = Command::new("/bin/sh")
        .args(["-c", "command -v cargo"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Copies a staged tree over the source folder; deletions are the removal list's job.
#[cfg(target_os = "macos")]
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("Could not create {}: {e}", to.display()))?;
    let entries = fs::read_dir(from).map_err(|e| format!("Could not read {}: {e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name == ".DS_Store" {
            continue;
        }
        let src = entry.path();
        let dst = to.join(&name);
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| format!("Could not copy {}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// `creblox-update-remove.txt` lists paths this version no longer ships.
#[cfg(target_os = "macos")]
fn apply_removals(source: &Path, progress: &UpdateProgress, ctx: &egui::Context) {
    let Ok(list) = fs::read_to_string(source.join("creblox-update-remove.txt")) else {
        return;
    };
    for line in list.lines() {
        let rel = line.trim();
        if rel.is_empty() || rel.starts_with('#') {
            continue;
        }
        let target = source.join(rel);
        if !target.exists() {
            continue;
        }
        let removed = if target.is_dir() {
            fs::remove_dir_all(&target)
        } else {
            fs::remove_file(&target)
        };
        if removed.is_ok() {
            progress.push(format!("Removed {rel}."), ctx);
        }
    }
}

/// Runs a command with no controlling terminal, streaming both pipes into the Details log.
#[cfg(target_os = "macos")]
fn run_streamed(
    program: &Path,
    args: &[&str],
    dir: &Path,
    progress: &UpdateProgress,
    ctx: &egui::Context,
    env: &[(&str, &str)],
    cargo: Option<&Path>,
) -> Result<std::process::ExitStatus, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env {
        cmd.env(key, value);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let mut path = format!(
        "{home}/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    );
    if let Some(bin) = cargo.and_then(|cargo| cargo.parent()) {
        path = format!("{}:{path}", bin.display());
    }
    cmd.env("PATH", path);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", program.display()))?;
    let mut readers = Vec::new();
    if let Some(pipe) = child.stdout.take() {
        readers.push(stream_reader(pipe, progress, ctx));
    }
    if let Some(pipe) = child.stderr.take() {
        readers.push(stream_reader(pipe, progress, ctx));
    }
    let status = child
        .wait()
        .map_err(|e| format!("The installer stopped unexpectedly: {e}"))?;
    for reader in readers {
        let _ = reader.join();
    }
    Ok(status)
}

/// One pipe, one thread: stdout and stderr are read in parallel so neither buffer can fill
/// and stall the build while the other is being drained.
#[cfg(target_os = "macos")]
fn stream_reader(
    pipe: impl std::io::Read + Send + 'static,
    progress: &UpdateProgress,
    ctx: &egui::Context,
) -> thread::JoinHandle<()> {
    let progress = progress.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(pipe).lines() {
            match line {
                Ok(line) => progress.push(line, &ctx),
                Err(_) => break,
            }
        }
    })
}

/// Install target, matching `scripts/build-macos-app.sh`.
#[cfg(target_os = "macos")]
fn install_destination() -> PathBuf {
    let system = PathBuf::from("/Applications");
    if system.is_dir() && is_writable(&system) {
        system.join("CREBLOX.app")
    } else {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join("Applications/CREBLOX.app")
    }
}

#[cfg(target_os = "macos")]
fn is_writable(dir: &Path) -> bool {
    let probe = dir.join(".creblox-write-test");
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Waits for this process to exit, swaps the bundle and reopens it. Detached, every standard
/// stream on /dev/null: nothing pops up, and nothing keeps the closing window alive.
#[cfg(target_os = "macos")]
fn spawn_relaunch_waiter(old_pid: u32, built: &Path) -> Result<(), String> {
    let dest_path = install_destination();
    let staged_path = dest_path.with_extension("app.new");
    let built = shell_quote(built);
    let dest = shell_quote(&dest_path);
    let staged = shell_quote(&staged_path);
    // Staged swap: the new bundle is copied in full before the old one is removed, and any
    // failure stops the script, so a bad copy can never leave the user without an app.
    let script = format!(
        "set -e\n\
         while /bin/kill -0 {old_pid} 2>/dev/null; do sleep 0.4; done\n\
         /bin/mkdir -p \"$(/usr/bin/dirname {dest})\"\n\
         /bin/rm -rf {staged}\n\
         /usr/bin/ditto {built} {staged}\n\
         /bin/rm -rf {dest}\n\
         /bin/mv {staged} {dest}\n\
         /usr/bin/open -n {dest}\n"
    );
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not schedule the restart: {e}"))
}

fn companion_path(exe: &Path, suffix: &str) -> Result<PathBuf, String> {
    let dir = exe
        .parent()
        .ok_or_else(|| "Could not determine application folder.".to_string())?;
    let fname = exe
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Could not determine executable name.".to_string())?;
    Ok(dir.join(format!("{fname}{suffix}")))
}

fn platform_missing_binary_msg() -> String {
    if cfg!(target_os = "macos") {
        "This release has no macOS download attached. Use Open Release to update.".to_string()
    } else {
        "This release has no Windows .exe download attached.".to_string()
    }
}

/// Relaunch the freshly installed build. On macOS, reopen the enclosing .app
/// bundle so the Dock icon and menu bar keep working.
fn spawn_relaunch(target: &Path) -> std::io::Result<std::process::Child> {
    #[cfg(target_os = "macos")]
    {
        if let Some(bundle) = target
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
        {
            return Command::new("/usr/bin/open").arg("-a").arg(bundle).spawn();
        }
    }
    Command::new(target).spawn()
}

fn temp_updater_path() -> PathBuf {
    let name = if cfg!(windows) {
        "creblox_updater.exe"
    } else {
        "creblox_updater"
    };
    std::env::temp_dir().join(name)
}

pub fn cleanup_old_binary() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    for suffix in [".old", ".new"] {
        if let Ok(path) = companion_path(&exe, suffix) {
            if path.exists() && fs::remove_file(&path).is_err() {
                let path_bg = path.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(550));
                    let _ = fs::remove_file(path_bg);
                });
            }
        }
    }
    let tmp_updater = temp_updater_path();
    if exe != tmp_updater && tmp_updater.exists() && fs::remove_file(&tmp_updater).is_err() {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(700));
            let _ = fs::remove_file(tmp_updater);
        });
    }
}

fn stream_download_exe(
    exe_url: &str,
    dest_path: &Path,
    expected_size: u64,
    downloaded: &AtomicU64,
    total: &AtomicU64,
    cancelled: Option<&AtomicBool>,
    ctx: &egui::Context,
) -> Result<(), String> {
    downloaded.store(0, Ordering::Relaxed);
    total.store(expected_size, Ordering::Relaxed);
    ctx.request_repaint();

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .build();
    let resp = agent
        .get(exe_url)
        .set("User-Agent", concat!("creblox/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;

    if let Some(len) = resp
        .header("content-length")
        .and_then(|s| s.parse::<u64>().ok())
    {
        if len > 0 {
            total.store(len, Ordering::Relaxed);
        }
    }

    let mut file = fs::File::create(dest_path).map_err(|e| {
        format!(
            "Cannot write to {} ({e}). Move the app to a writable folder or update manually.",
            dest_path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "app folder".to_string())
        )
    })?;

    let mut reader = resp.into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut bytes_written: u64 = 0;
    let mut header = [0u8; 2];
    let mut header_len = 0usize;

    loop {
        if cancelled.is_some_and(|c| c.load(Ordering::Relaxed)) {
            drop(file);
            let _ = fs::remove_file(dest_path);
            return Err("Update cancelled.".to_string());
        }
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(dest_path);
            format!("Download interrupted: {e}")
        })?;
        if n == 0 {
            break;
        }
        if header_len < 2 {
            let take = (2 - header_len).min(n);
            header[header_len..header_len + take].copy_from_slice(&buf[..take]);
            header_len += take;
        }
        file.write_all(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(dest_path);
            format!("Failed writing update file: {e}")
        })?;
        bytes_written += n as u64;
        downloaded.store(bytes_written, Ordering::Relaxed);
        ctx.request_repaint();
    }
    file.flush().map_err(|e| {
        let _ = fs::remove_file(dest_path);
        format!("Failed flushing update file: {e}")
    })?;
    drop(file);

    let looks_like_binary = if cfg!(windows) {
        bytes_written >= 64 * 1024 && header == *b"MZ"
    } else {
        bytes_written >= 64 * 1024
    };
    if !looks_like_binary {
        let _ = fs::remove_file(dest_path);
        return Err("Downloaded file is not a valid executable.".to_string());
    }
    Ok(())
}

fn swap_binary_with_retries(target_exe: &Path, staged_exe: &Path) -> Result<(), String> {
    let backup_path = companion_path(target_exe, ".old")?;
    if backup_path.exists() {
        let _ = fs::remove_file(&backup_path);
    }

    let mut last_err = None;
    let mut moved_old = false;
    for _ in 0..45 {
        if !target_exe.exists() {
            moved_old = false;
            last_err = None;
            break;
        }
        match fs::rename(target_exe, &backup_path) {
            Ok(()) => {
                moved_old = true;
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                thread::sleep(Duration::from_millis(140));
            }
        }
    }
    if let Some(e) = last_err {
        return Err(format!("Could not prepare executable swap: {e}"));
    }

    if let Err(e) = fs::rename(staged_exe, target_exe) {
        // The staging folder lives under %LOCALAPPDATA%; an install on another drive cannot be
        // renamed into place across volumes, so fall back to a copy before giving up.
        if fs::copy(staged_exe, target_exe).is_ok() {
            let _ = fs::remove_file(staged_exe);
            return Ok(());
        }
        if moved_old {
            let _ = fs::rename(&backup_path, target_exe);
        }
        return Err(format!("Could not install updated executable: {e}"));
    }
    Ok(())
}

pub fn apply_small_patch_without_restart(
    release: &CrebloxRelease,
    downloaded: &AtomicU64,
    total: &AtomicU64,
    ctx: &egui::Context,
) -> Result<(Option<LiveHotfix>, Option<PathBuf>), String> {
    let hotfix = match &release.hotfix_url {
        Some(url) => Some(download_hotfix(url)?),
        None => None,
    };
    let staged = if let Some(exe_url) = &release.exe_url {
        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Could not locate current executable: {e}"))?;
        let staged_path = companion_path(&current_exe, ".staged")?;
        stream_download_exe(
            exe_url,
            &staged_path,
            release.exe_size,
            downloaded,
            total,
            None,
            ctx,
        )?;
        Some(staged_path)
    } else {
        None
    };
    if hotfix.is_none() && staged.is_none() {
        return Err("This patch release has no downloadable patch or hotfix attached.".to_string());
    }
    Ok((hotfix, staged))
}

pub fn launch_updater_process(release: &CrebloxRelease) -> Result<(), String> {
    let exe_url = release
        .exe_url
        .as_deref()
        .ok_or_else(|| platform_missing_binary_msg())?;
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Could not locate current executable: {e}"))?;
    let helper_exe = temp_updater_path();
    fs::copy(&current_exe, &helper_exe)
        .map_err(|e| format!("Could not start updater helper: {e}"))?;

    Command::new(&helper_exe)
        .arg("--updater")
        .arg(&current_exe)
        .arg(env!("CARGO_PKG_VERSION"))
        .arg(&release.version)
        .arg(exe_url)
        .arg(release.exe_size.to_string())
        .spawn()
        .map_err(|e| format!("Could not launch updater window: {e}"))?;
    Ok(())
}

pub fn launch_quiet_apply_on_exit(staged_exe: &Path) {
    if !staged_exe.exists() {
        return;
    }
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    let helper_exe = temp_updater_path();
    if fs::copy(&current_exe, &helper_exe).is_err() {
        return;
    }
    let mut cmd = Command::new(&helper_exe);
    cmd.arg("--quiet-apply").arg(&current_exe).arg(staged_exe);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.spawn();
}

pub fn try_parse_updater_cli(args: &[String]) -> Option<UpdaterArgs> {
    if args.get(1).map(|s| s.as_str()) != Some("--updater") || args.len() < 7 {
        return None;
    }
    Some(UpdaterArgs {
        target_exe: PathBuf::from(&args[2]),
        from_ver: args[3].clone(),
        to_ver: args[4].clone(),
        exe_url: args[5].clone(),
        exe_size: args[6].parse::<u64>().unwrap_or(0),
    })
}

pub fn try_run_quiet_apply_cli(args: &[String]) -> bool {
    if args.get(1).map(|s| s.as_str()) != Some("--quiet-apply") || args.len() < 4 {
        return false;
    }
    let target_exe = PathBuf::from(&args[2]);
    let staged_exe = PathBuf::from(&args[3]);
    if staged_exe.exists() {
        if swap_binary_with_retries(&target_exe, &staged_exe).is_err() {
            let _ = fs::remove_file(&staged_exe);
        }
    }
    true
}

#[derive(Clone, Debug)]
enum UpdaterPhase {
    Downloading,
    Installing,
    Launching,
    Failed(String),
}

struct UpdaterShared {
    phase: UpdaterPhase,
}

struct CREBLOXUpdaterApp {
    args: UpdaterArgs,
    downloaded: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    shared: Arc<Mutex<UpdaterShared>>,
    smooth_progress: f32,
    started_at: Instant,
    worker_started: bool,
}

impl CREBLOXUpdaterApp {
    fn new(args: UpdaterArgs) -> Self {
        let total = args.exe_size;
        Self {
            args,
            downloaded: Arc::new(AtomicU64::new(0)),
            total: Arc::new(AtomicU64::new(total)),
            cancelled: Arc::new(AtomicBool::new(false)),
            shared: Arc::new(Mutex::new(UpdaterShared {
                phase: UpdaterPhase::Downloading,
            })),
            smooth_progress: 0.0,
            started_at: Instant::now(),
            worker_started: false,
        }
    }

    fn start_worker(&mut self, ctx: &egui::Context) {
        self.worker_started = true;
        self.cancelled.store(false, Ordering::Relaxed);
        self.downloaded.store(0, Ordering::Relaxed);
        self.total.store(self.args.exe_size, Ordering::Relaxed);
        if let Ok(mut guard) = self.shared.lock() {
            guard.phase = UpdaterPhase::Downloading;
        }

        let args = self.args.clone();
        let downloaded = Arc::clone(&self.downloaded);
        let total = Arc::clone(&self.total);
        let cancelled = Arc::clone(&self.cancelled);
        let shared = Arc::clone(&self.shared);
        let ctx_bg = ctx.clone();

        thread::spawn(move || {
            let staging = match companion_path(&args.target_exe, ".new") {
                Ok(p) => p,
                Err(e) => {
                    if let Ok(mut g) = shared.lock() {
                        g.phase = UpdaterPhase::Failed(e);
                    }
                    ctx_bg.request_repaint();
                    return;
                }
            };

            if let Err(e) = stream_download_exe(
                &args.exe_url,
                &staging,
                args.exe_size,
                &downloaded,
                &total,
                Some(&cancelled),
                &ctx_bg,
            ) {
                if let Ok(mut g) = shared.lock() {
                    g.phase = UpdaterPhase::Failed(e);
                }
                ctx_bg.request_repaint();
                return;
            }

            if let Ok(mut g) = shared.lock() {
                g.phase = UpdaterPhase::Installing;
            }
            ctx_bg.request_repaint();

            if let Err(e) = swap_binary_with_retries(&args.target_exe, &staging) {
                let _ = fs::remove_file(&staging);
                if let Ok(mut g) = shared.lock() {
                    g.phase = UpdaterPhase::Failed(e);
                }
                ctx_bg.request_repaint();
                return;
            }

            if let Ok(mut g) = shared.lock() {
                g.phase = UpdaterPhase::Launching;
            }
            ctx_bg.request_repaint();
            thread::sleep(Duration::from_millis(420));

            if let Err(e) = spawn_relaunch(&args.target_exe) {
                if let Ok(mut g) = shared.lock() {
                    g.phase =
                        UpdaterPhase::Failed(format!("Update installed, but relaunch failed: {e}"));
                }
                ctx_bg.request_repaint();
                return;
            }

            crate::startup_log::close_with_reason(&ctx_bg, "updater_finished");
        });
    }
}

const UPDATER_BG_BLACK_LIGHT: Color32 = Color32::from_rgb(27, 30, 36);
const UPDATER_BORDER_COLOR: Color32 = Color32::from_rgb(52, 57, 68);
const UPDATER_TRACK_COLOR: Color32 = Color32::from_rgb(44, 49, 59);
const UPDATER_TEXT_COLOR: Color32 = Color32::from_rgb(242, 244, 248);
const UPDATER_MUTED_COLOR: Color32 = Color32::from_rgb(164, 171, 184);

impl eframe::App for CREBLOXUpdaterApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [
            UPDATER_BG_BLACK_LIGHT.r() as f32 / 255.0,
            UPDATER_BG_BLACK_LIGHT.g() as f32 / 255.0,
            UPDATER_BG_BLACK_LIGHT.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.worker_started {
            self.start_worker(ui.ctx());
        }

        let settings = load_settings();
        let accent = theme_accent(&settings);
        let phase = self
            .shared
            .lock()
            .map(|g| g.phase.clone())
            .unwrap_or(UpdaterPhase::Downloading);

        let screen = ui.ctx().input(|i| i.viewport_rect());
        let dt = ui.ctx().input(|i| i.unstable_dt).min(0.05);
        let t = self.started_at.elapsed().as_secs_f32();

        let target_frac = match &phase {
            UpdaterPhase::Downloading => {
                let done = self.downloaded.load(Ordering::Relaxed);
                let total = self.total.load(Ordering::Relaxed);
                if total > 0 {
                    (done as f32 / total as f32).clamp(0.03, 0.90)
                } else {
                    0.22
                }
            }
            UpdaterPhase::Installing => 0.95,
            UpdaterPhase::Launching => 1.0,
            UpdaterPhase::Failed(_) => self.smooth_progress,
        };
        self.smooth_progress += (target_frac - self.smooth_progress) * (dt * 9.0).clamp(0.0, 1.0);

        let painter = ui.painter();
        painter.rect_filled(screen, CornerRadius::ZERO, UPDATER_BG_BLACK_LIGHT);
        painter.rect_stroke(
            screen.shrink(0.5),
            CornerRadius::ZERO,
            egui::Stroke::new(1.0, UPDATER_BORDER_COLOR),
            egui::StrokeKind::Inside,
        );

        let drag_resp = ui.interact(screen, ui.scope_id().with("updater_drag"), Sense::drag());
        if drag_resp.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(22, 16)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_btn = ui.add(
                            egui::Button::new(
                                RichText::new("\u{00D7}")
                                    .size(15.0)
                                    .color(UPDATER_MUTED_COLOR),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(egui::Stroke::NONE),
                        );
                        if close_btn
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.cancelled.store(true, Ordering::Relaxed);
                            crate::startup_log::close_with_reason(ui.ctx(), "updater_cancel");
                        }
                    });
                });

                ui.vertical_centered(|ui| {
                    let (logo_wrap, _) =
                        ui.allocate_exact_size(egui::vec2(58.0, 58.0), Sense::hover());
                    let pulse = 0.5 + 0.5 * (t * 2.4).sin();
                    let halo_alpha = (18.0 + pulse * 18.0) as u8;
                    ui.painter().circle_filled(
                        logo_wrap.center(),
                        28.0,
                        Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            halo_alpha,
                        ),
                    );
                    let logo_rect =
                        egui::Rect::from_center_size(logo_wrap.center(), egui::vec2(44.0, 44.0));
                    egui::Image::new(egui::include_image!("../assets/logo.png"))
                        .corner_radius(10)
                        .paint_at(ui, logo_rect);

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Updating launcher")
                            .size(18.0)
                            .strong()
                            .color(UPDATER_TEXT_COLOR),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(format!(
                            "v{}  ->  v{}",
                            self.args.from_ver, self.args.to_ver
                        ))
                        .size(12.5)
                        .color(UPDATER_MUTED_COLOR),
                    );

                    ui.add_space(18.0);

                    match &phase {
                        UpdaterPhase::Failed(err) => {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(err)
                                        .size(11.5)
                                        .color(Color32::from_rgb(248, 113, 113)),
                                )
                                .wrap(),
                            );
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                if ui.button("Retry").clicked() {
                                    self.start_worker(ui.ctx());
                                }
                                if ui.button("Close").clicked() {
                                    crate::startup_log::close_with_reason(
                                        ui.ctx(),
                                        "updater_close",
                                    );
                                }
                            });
                        }
                        _ => {
                            let (bar_rect, _) =
                                ui.allocate_exact_size(egui::vec2(296.0, 7.0), Sense::hover());
                            ui.painter().rect_filled(
                                bar_rect,
                                CornerRadius::same(4),
                                UPDATER_TRACK_COLOR,
                            );
                            let fill_w = (bar_rect.width() * self.smooth_progress).max(8.0);
                            let fill_rect = egui::Rect::from_min_size(
                                bar_rect.min,
                                egui::vec2(fill_w.min(bar_rect.width()), bar_rect.height()),
                            );
                            ui.painter()
                                .rect_filled(fill_rect, CornerRadius::same(4), accent);

                            ui.add_space(10.0);
                            let status_txt = match phase {
                                UpdaterPhase::Downloading => {
                                    let done = self.downloaded.load(Ordering::Relaxed);
                                    let total = self.total.load(Ordering::Relaxed);
                                    if total > 0 {
                                        let pct = ((done as f64 / total as f64) * 100.0).min(100.0);
                                        format!(
                                            "Downloading update · {:.1} / {:.1} MB ({:.0}%)",
                                            done as f64 / (1024.0 * 1024.0),
                                            total as f64 / (1024.0 * 1024.0),
                                            pct
                                        )
                                    } else {
                                        "Downloading update...".to_string()
                                    }
                                }
                                UpdaterPhase::Installing => "Installing update...".to_string(),
                                UpdaterPhase::Launching => "Starting launcher...".to_string(),
                                UpdaterPhase::Failed(_) => String::new(),
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(status_txt)
                                        .size(12.0)
                                        .color(UPDATER_MUTED_COLOR),
                                )
                                .wrap(),
                            );
                        }
                    }
                });
            });

        if !matches!(phase, UpdaterPhase::Failed(_)) {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }
}

pub fn run_updater_window(args: UpdaterArgs) -> eframe::Result<()> {
    let settings = load_settings();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([404.0, 290.0])
        .with_decorations(false)
        .with_transparent(false)
        .with_resizable(false);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Updating CREBLOX",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            install_fonts(&cc.egui_ctx);
            apply_theme(&cc.egui_ctx, &settings);
            Ok(Box::new(CREBLOXUpdaterApp::new(args)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_work() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("0.2.5-beta.1"), Some((0, 2, 5)));
        assert_eq!(parse_semver("1.4"), Some((1, 4, 0)));
        assert_eq!(parse_semver(""), None);

        assert!(is_newer_version("v0.1.1", "0.1.0"));
        assert!(is_newer_version("v0.2.0", "0.1.9"));
        assert!(is_newer_version("1.0.0", "0.99.99"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("v0.0.9", "0.1.0"));

        assert_eq!(
            classify_update_kind("v0.1.1", "0.1.0", "Bug fixes", "Fixed crash"),
            UpdateKind::Patch
        );
        assert_eq!(
            classify_update_kind("v0.2.0", "0.1.0", "New UI", "Redesigned cards"),
            UpdateKind::Full
        );
        assert_eq!(
            classify_update_kind("v0.1.1", "0.1.0", "Update [full]", "Major change"),
            UpdateKind::Full
        );
    }

    #[test]
    fn parses_github_release_and_picks_exe_and_hotfix() {
        let json = serde_json::json!({
            "tag_name": "v0.1.2",
            "name": "Small Bugfix Patch",
            "body": "- Fixed friend sync\n- Live FastFlag hotfix",
            "draft": false,
            "html_url": "https://github.com/gothssmy-design/creblox/releases/tag/v0.1.2",
            "assets": [
                {
                    "name": "hotfix.json",
                    "size": 512,
                    "browser_download_url": "https://example.com/hotfix.json"
                },
                {
                    "name": "creblox.exe",
                    "size": 8500000,
                    "browser_download_url": "https://example.com/creblox.exe"
                }
            ]
        });
        let rel = parse_github_release_update(&json, "0.1.0").expect("should detect newer release");
        assert_eq!(rel.version, "0.1.2");
        assert_eq!(rel.kind, UpdateKind::Patch);
        assert_eq!(rel.exe_name.as_deref(), Some("creblox.exe"));
        assert_eq!(
            rel.exe_url.as_deref(),
            Some("https://example.com/creblox.exe")
        );
        assert_eq!(
            rel.hotfix_url.as_deref(),
            Some("https://example.com/hotfix.json")
        );
        assert_eq!(rel.exe_size, 8_500_000);
        assert!(parse_github_release_update(&json, "0.1.2").is_none());
    }

    #[test]
    fn reads_zip_and_sha_from_release_body() {
        let json = serde_json::json!({
            "tag_name": "v0.4.14-update",
            "name": "CREBLOX 0.4.14 Update",
            "body": "Update zip:\nhttps://files.catbox.moe/abc123.zip\n\nSHA-256: `0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef`",
            "draft": false,
            "assets": []
        });
        // A macOS overlay written into the notes is not a Windows archive, so on a Windows
        // build this release offers no update at all instead of a zip the installer cannot
        // use. The parsing below is the macOS half of that rule.
        if WINDOWS_BUILD {
            assert!(parse_github_release_update(&json, "0.4.13").is_none());
            return;
        }
        let rel = parse_github_release_update(&json, "0.4.13").expect("newer release");
        assert_eq!(
            rel.zip_url.as_deref(),
            Some("https://files.catbox.moe/abc123.zip")
        );
        assert_eq!(rel.zip_name.as_deref(), Some("abc123.zip"));
        assert_eq!(
            rel.zip_sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
    }

    #[test]
    fn parses_live_hotfix_payload() {
        let raw = r#"{
            "fastflags": {"DFIntTaskSchedulerTargetFps": 240, "FFlagDebugDisableTelemetry": true},
            "auto_close_roblox": true,
            "note": "Applied FPS & telemetry patch live."
        }"#;
        let hf = parse_live_hotfix_str(raw).expect("hotfix json should parse");
        assert_eq!(hf.fastflag_overrides.len(), 2);
        assert_eq!(hf.auto_close_roblox, Some(true));
        assert_eq!(
            hf.status_note.as_deref(),
            Some("Applied FPS & telemetry patch live.")
        );
    }

    #[test]
    fn streams_download_validates_pe_and_swaps_target_exe() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();

        let mut fake_pe = vec![0x90u8; 80 * 1024];
        fake_pe[0] = b'M';
        fake_pe[1] = b'Z';
        fake_pe[2..6].copy_from_slice(b"V011");

        let server_payload = fake_pe.clone();
        let server = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req = [0u8; 1024];
                let _ = stream.read(&mut req);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    server_payload.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&server_payload);
            }
        });

        let dir = std::env::temp_dir().join(format!("creblox_updater_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let target_exe = dir.join("creblox.exe");
        let staged_exe = dir.join("creblox.exe.new");
        fs::write(&target_exe, b"OLD_VERSION_BYTES").unwrap();

        let dl = AtomicU64::new(0);
        let total = AtomicU64::new(0);
        let ctx = egui::Context::default();
        let url = format!("http://{addr}/creblox.exe");
        stream_download_exe(
            &url,
            &staged_exe,
            fake_pe.len() as u64,
            &dl,
            &total,
            None,
            &ctx,
        )
        .expect("stream download should succeed");

        assert_eq!(dl.load(Ordering::Relaxed), fake_pe.len() as u64);
        assert_eq!(total.load(Ordering::Relaxed), fake_pe.len() as u64);

        swap_binary_with_retries(&target_exe, &staged_exe).expect("binary swap should succeed");
        let swapped = fs::read(&target_exe).unwrap();
        assert_eq!(swapped.len(), fake_pe.len());
        assert_eq!(&swapped[0..6], b"MZV011");
        let backup = fs::read(dir.join("creblox.exe.old")).unwrap();
        assert_eq!(backup, b"OLD_VERSION_BYTES");

        let _ = server.join();
        let _ = fs::remove_dir_all(&dir);
    }
}
