//! Backup, restore and re-sign service for the installed Roblox app bundle.
//!
//! Every future write into `Roblox.app` goes through this module: before a file is changed its
//! original is copied under the CREBLOX data folder and recorded in a per-version manifest, so
//! one click can put the bundle back and re-sign it. This module never applies a content edit
//! itself; an override feature calls [`BackupStore::backup`] first, writes, then [`resign`].
//!
//! The rules from `memory.md` §11 are enforced here:
//!
//! 1. Nothing runs unless a feature calls it (there is no background writer).
//! 2. Each changed file is copied to
//!    `~/Library/Application Support/CREBLOX/roblox-backup/<roblox-version>/files/…` and listed
//!    in `manifest.json` with its SHA-256 and size.
//! 3. [`BackupStore::restore`] writes only files named by the manifest, never anything else.
//! 4. [`resign`] clears quarantine and ad-hoc signs the bundle; every failure is returned.
//! 5. [`BackupStore::prune_stale`] drops backup sets that belong to a Roblox version that is no
//!    longer installed; [`snapshot`] calls it on every refresh.
//! 6. All paths are relative to the bundle and validated: no absolute paths, no `..`, no
//!    symlinks. Account data is never touched.
//! 7. Callers run this from a worker thread; nothing blocks the UI.
//!
//! The file/JSON logic is plain `std` so `vm-tests` exercises it on Linux. Only [`detect`],
//! [`resign`] and [`signature_status`] shell out to macOS tools.

use std::fs;
use std::path::{Component, Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Folder under the CREBLOX data directory that holds every backup set.
pub const BACKUP_DIR_NAME: &str = "roblox-backup";
pub const MANIFEST_NAME: &str = "manifest.json";
pub const MANIFEST_VERSION: u32 = 1;

/// The Roblox app that is installed right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleLocation {
    pub app: PathBuf,
    pub version: String,
}

/// One file that a bundle edit has to be able to put back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    /// Path relative to the `.app` root, using `/` separators.
    pub path: String,
    /// SHA-256 of the original file before any edit.
    pub sha256: String,
    pub bytes: u64,
    /// Unix seconds; kept so a later version of the UI can explain when it was taken.
    pub backed_up_at: u64,
}

/// `roblox-backup/<version>/manifest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub manifest_version: u32,
    pub roblox_version: String,
    /// Informational only; restore uses the app path the caller passes, never this string.
    pub bundle_path: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub files: Vec<ManifestEntry>,
}

impl Manifest {
    fn new(version: &str, bundle: &Path) -> Self {
        let now = now_secs();
        Self {
            manifest_version: MANIFEST_VERSION,
            roblox_version: version.to_string(),
            bundle_path: bundle.display().to_string(),
            created_at: now,
            updated_at: now,
            files: Vec::new(),
        }
    }
}

/// The backup set that belongs to the installed Roblox version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupSummary {
    pub files: usize,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupStatus {
    pub current: Option<BackupSummary>,
    /// Backup sets for Roblox versions that are no longer installed.
    pub stale_versions: Vec<String>,
    /// Total bytes every manifest lists, including sets that are about to be pruned.
    pub total_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SignatureState {
    Valid,
    Invalid,
    /// No `codesign` to ask, or it could not run.
    #[default]
    Unknown,
}

impl SignatureState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Valid => "Signed",
            Self::Invalid => "Signature invalid",
            Self::Unknown => "Not checked",
        }
    }
}

/// Result of re-signing the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResignReport {
    pub quarantine_cleared: bool,
    pub signature: SignatureState,
}

/// One entry that could not be verified or restored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedFile {
    pub path: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupReport {
    pub backed_up: Vec<String>,
    pub already_backed_up: Vec<String>,
    pub failed: Vec<FailedFile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerifyReport {
    pub checked: usize,
    /// Files in the bundle still hash to the backed-up original.
    pub unchanged: usize,
    /// Files in the bundle differ from the original (an edit is applied).
    pub modified: usize,
    /// The saved copy is missing or does not match its manifest hash. That set cannot restore.
    pub damaged: Vec<FailedFile>,
    /// The file no longer exists in the bundle.
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreReport {
    pub restored: usize,
    pub unchanged: usize,
    pub failed: Vec<FailedFile>,
}

/// Everything the Assets card shows, produced off the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleSnapshot {
    pub location: BundleLocation,
    pub backup: BackupStatus,
    pub backup_root: PathBuf,
    pub signature: SignatureState,
    pub verify: Option<VerifyReport>,
    /// Stale backup sets removed by this refresh, by version.
    pub stale_removed: Vec<String>,
    /// Why stale sets could not be removed, if that failed.
    pub prune_error: Option<String>,
}

/// The action the user picked in the Assets card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundleAction {
    Refresh,
    Restore,
    Resign,
}

impl BundleAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Refresh => "Bundle check",
            Self::Restore => "Bundle restore",
            Self::Resign => "Roblox re-sign",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleOutcome {
    pub success: bool,
    pub message: String,
    /// `None` only when the refresh after the action itself failed.
    pub snapshot: Option<BundleSnapshot>,
}

/// Reads the installed bundle once and prunes backups for Roblox versions that are gone.
pub fn snapshot() -> Result<BundleSnapshot, String> {
    let location = detect()?;
    let store = BackupStore::user();
    build_snapshot(location, &store)
}

fn build_snapshot(
    location: BundleLocation,
    store: &BackupStore,
) -> Result<BundleSnapshot, String> {
    let (stale_removed, prune_error) = match store.prune_stale(&location.version) {
        Ok(removed) => (removed, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    let backup = store.status(Some(&location.version));
    let verify = if backup.current.is_some() {
        store.verify(&location.app, &location.version).ok()
    } else {
        None
    };
    let signature = signature_status(&location.app).unwrap_or(SignatureState::Unknown);
    Ok(BundleSnapshot {
        location,
        backup,
        backup_root: store.root().to_path_buf(),
        signature,
        verify,
        stale_removed,
        prune_error,
    })
}

/// Runs one action, then refreshes the snapshot so the card reflects the new state.
pub fn perform(action: BundleAction, roblox_running: bool) -> Result<BundleOutcome, String> {
    if roblox_running && action != BundleAction::Refresh {
        return Err("Quit Roblox before restoring or re-signing its app bundle.".to_string());
    }
    let location = detect()?;
    let store = BackupStore::user();
    let mut success = true;
    let mut message = String::new();

    match action {
        BundleAction::Refresh => {}
        BundleAction::Restore => {
            if store.load_manifest(&location.version)?.is_none() {
                return Err(format!(
                    "There are no backups for Roblox {} yet.",
                    location.version
                ));
            }
            let report = store.restore(&location.app, &location.version)?;
            let total = report.restored + report.unchanged + report.failed.len();
            if report.failed.is_empty() {
                message = format!(
                    "Restored {} of {} backed-up file(s); {} already matched.",
                    report.restored, total, report.unchanged
                );
            } else {
                success = false;
                let first = &report.failed[0];
                message = format!(
                    "Restored {} of {} files; {} failed ({}: {}).",
                    report.restored,
                    total,
                    report.failed.len(),
                    first.path,
                    first.error
                );
            }
            match resign(&location.app) {
                Ok(signed) => message.push_str(&format!(
                    " Re-signed Roblox.app ({}).",
                    signed.signature.label().to_lowercase()
                )),
                Err(error) => {
                    success = false;
                    message.push_str(&format!(" Re-signing failed: {error}"));
                }
            }
        }
        BundleAction::Resign => match resign(&location.app) {
            Ok(signed) => {
                message = format!(
                    "Re-signed Roblox.app; signature is {} and quarantine was {}.",
                    signed.signature.label().to_lowercase(),
                    if signed.quarantine_cleared {
                        "cleared"
                    } else {
                        "left alone"
                    }
                );
            }
            Err(error) => return Err(error),
        },
    }

    let snapshot = build_snapshot(location, &store).ok();
    Ok(BundleOutcome {
        success,
        message,
        snapshot,
    })
}

/// Finds the installed Roblox app and its version. macOS only: Windows has no bundle to edit.
#[cfg(target_os = "macos")]
pub fn detect() -> Result<BundleLocation, String> {
    let player = crate::roblox_process::find_player().ok_or_else(|| {
        "Roblox was not found. Install it once from roblox.com first.".to_string()
    })?;
    let app = app_bundle_for_player(&player).ok_or_else(|| {
        format!(
            "The Roblox install at {} is not inside an app bundle.",
            player.display()
        )
    })?;
    // A version is the key a backup set is stored under, not a reason to refuse a CA edit.
    // Roblox ships a binary Info.plist, so XML-only parsing used to fail here on real Macs and
    // the whole CA step stopped before its first backup. The version now falls back to a stable
    // key that is never pruned; the edit can still be undone from it.
    let version = version_from_info_plist(&app)
        .or_else(|| version_from_path(&app))
        .filter(|version| !version.eq_ignore_ascii_case("unknown"))
        .unwrap_or_else(|| UNVERSIONED.to_string());
    Ok(BundleLocation { app, version })
}

#[cfg(not(target_os = "macos"))]
pub fn detect() -> Result<BundleLocation, String> {
    Err("Roblox bundle tools are macOS only: Windows has no app bundle to back up.".to_string())
}

/// The enclosing `.app` of a player binary.
pub fn app_bundle_for_player(player: &Path) -> Option<PathBuf> {
    player.ancestors().find_map(|ancestor| {
        ancestor
            .extension()
            .and_then(|ext| ext.to_str())
            .filter(|ext| ext.eq_ignore_ascii_case("app"))
            .map(|_| ancestor.to_path_buf())
    })
}

#[cfg(target_os = "macos")]
fn version_from_info_plist(app: &Path) -> Option<String> {
    let path = app.join("Contents").join("Info.plist");
    let bytes = fs::read(&path).ok()?;
    let is_binary = bytes.starts_with(b"bplist");
    let mut version = None;
    if !is_binary {
        version = std::str::from_utf8(&bytes)
            .ok()
            .and_then(parse_bundle_version);
    }
    // Roblox's plist is binary in the shipping app; plutil reads both formats.
    if version.is_none() {
        version = plutil_version(&path, "CFBundleShortVersionString")
            .or_else(|| plutil_version(&path, "CFBundleVersion"));
    }
    if version.is_none() {
        version = version_from_plist_bytes(&bytes);
    }
    version.filter(|value| !value.trim().is_empty())
}

#[cfg(target_os = "macos")]
fn plutil_version(plist: &Path, key: &str) -> Option<String> {
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(plist)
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

/// Reads a version from plist bytes: XML directly, binary by finding a dotted number close to
/// the version key. Testable on every host; macOS prefers `plutil` for binary plists.
pub fn version_from_plist_bytes(bytes: &[u8]) -> Option<String> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        if let Some(version) = parse_bundle_version(text) {
            return Some(version);
        }
    }
    for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
        let Some(position) = bytes
            .windows(key.len())
            .position(|window| window == key.as_bytes())
        else {
            continue;
        };
        if let Some(version) = first_version_token(&bytes[position + key.len()..]) {
            return Some(version);
        }
    }
    None
}

/// The first `1.2.3`-shaped token in a binary plist's object table.
fn first_version_token(bytes: &[u8]) -> Option<String> {
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let mut dots = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte.is_ascii_digit() {
                index += 1;
            } else if byte == b'.' {
                dots += 1;
                index += 1;
            } else {
                break;
            }
            if index - start > 32 {
                break;
            }
        }
        if dots >= 2 && index - start <= 32 {
            let token = std::str::from_utf8(&bytes[start..index])
                .ok()?
                .trim_end_matches('.');
            if token.matches('.').count() >= 2 {
                return Some(token.to_string());
            }
        }
        index += 1;
    }
    None
}

/// Reads `CFBundleShortVersionString`, then `CFBundleVersion`, from an XML plist. A binary plist
/// simply yields `None` and the caller falls back to the version folder in the path.
pub fn parse_bundle_version(plist: &str) -> Option<String> {
    for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
        let needle = format!("<key>{key}</key>");
        let Some(position) = plist.find(&needle) else {
            continue;
        };
        let rest = &plist[position + needle.len()..];
        let Some(start) = rest.find("<string>") else {
            continue;
        };
        let after = &rest[start + "<string>".len()..];
        let Some(end) = after.find("</string>") else {
            continue;
        };
        let value = after[..end].trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

/// A versioned install keeps its number in a path component (`Versions/0.660.0.6600672/…`).
#[cfg(target_os = "macos")]
fn version_from_path(app: &Path) -> Option<String> {
    app.ancestors()
        .filter_map(|ancestor| ancestor.file_name().and_then(|name| name.to_str()))
        .find(|name| {
            name.chars().next().is_some_and(|c| c.is_ascii_digit())
                && name.contains('.')
                && !name.contains(' ')
        })
        .map(str::to_string)
}

/// Stable backup key used when the installed Roblox version cannot be read.
pub const UNVERSIONED: &str = "unversioned";

/// The only files a CA edit is allowed to touch, relative to `Roblox.app`.
pub const CA_BUNDLE_FILES: &[&str] = &[
    "Contents/Resources/ssl/cacert.pem",
    "Contents/MacOS/RobloxPlayerInstaller.app/Contents/Resources/ssl/cacert.pem",
];
/// The block appended to Roblox's own CA file. The markers make it removable without guessing.
pub const CA_BLOCK_BEGIN: &str = "# CREBLOX Asset Proxy CA - do not edit this block";
pub const CA_BLOCK_END: &str = "# end CREBLOX Asset Proxy CA";

/// One CA file in the bundle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaFileStatus {
    pub path: String,
    pub present: bool,
    pub backed_up: bool,
    /// Certificates in the file, read fresh. Zero when the file could not be read.
    pub certs: usize,
    pub bytes: u64,
    /// The CREBLOX root certificate itself, marker or not.
    pub root_present: bool,
    /// Why the file could not be read, with the OS reason (and errno where there is one).
    pub read_error: Option<String>,
}

/// What the Settings card shows about the CA inside Roblox.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaBundleStatus {
    pub app: Option<PathBuf>,
    pub version: Option<String>,
    pub files: Vec<CaFileStatus>,
    pub error: Option<String>,
}

impl CaBundleStatus {
    /// Every CA file carries *this machine's* root, not merely a CREBLOX marker: a block left by
    /// an older root says nothing about the certificate the proxy serves now.
    pub fn installed(&self) -> bool {
        !self.files.is_empty() && self.files.iter().all(|f| f.root_present)
    }

    pub fn any_present(&self) -> bool {
        self.files.iter().any(|f| f.present)
    }

    pub fn label(&self) -> String {
        if self.files.is_empty() {
            return "not checked".to_string();
        }
        let present = self.files.iter().filter(|f| f.root_present).count();
        if present == self.files.len() {
            format!("yes ({present}/{})", self.files.len())
        } else if present == 0 {
            format!("no (0/{})", self.files.len())
        } else {
            format!("partly ({present}/{})", self.files.len())
        }
    }
}

/// What happened to one CA file, including the read-back that proves the marker stuck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaFileResult {
    #[default]
    NotTried,
    Added,
    AlreadyPresent,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaFileOutcome {
    /// Path relative to `Roblox.app`.
    pub path: String,
    pub result: CaFileResult,
    /// Exact detail: the errno and path on failure, the read-back on success.
    pub detail: String,
    /// Read back from disk after the write: the CREBLOX marker and root are both there.
    pub verified: bool,
    pub backed_up: bool,
    pub certs: usize,
    pub root_present: bool,
}

/// Result of adding the CA to Roblox's own CA files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaApplyReport {
    pub added: usize,
    pub already: usize,
    pub files: Vec<CaFileOutcome>,
    pub resign: Option<ResignReport>,
    pub resign_error: Option<String>,
}

impl CaApplyReport {
    pub fn failures(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.result == CaFileResult::Failed)
            .count()
    }

    /// Every file was checked on disk, every one carries the root, and re-signing worked (or was
    /// not needed because both files already had the block).
    pub fn ok(&self) -> bool {
        !self.files.is_empty()
            && self.failures() == 0
            && self.files.iter().all(|file| file.verified)
            && self.resign_error.is_none()
            && (self.added == 0 || self.resign.is_some())
    }
}

/// One CA step's outcome, kept so Settings and Copy diagnostics can always say what happened.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaStepRecord {
    pub at: u64,
    pub action: String,
    pub ok: bool,
    pub message: String,
}

impl CaStepRecord {
    pub fn new(action: &str, result: &Result<String, String>) -> Self {
        Self {
            at: now_secs(),
            action: action.to_string(),
            ok: result.is_ok(),
            message: match result {
                Ok(message) => message.clone(),
                Err(error) => error.clone(),
            },
        }
    }

    /// One line for the diagnostic report: newlines in a step's detail become ` | `.
    pub fn line(&self) -> String {
        format!(
            "{} — {} — {} — {}",
            self.at,
            self.action,
            if self.ok { "ok" } else { "FAILED" },
            self.message.replace('\n', " | ")
        )
    }
}

/// A friendly name for one of [`CA_BUNDLE_FILES`].
pub fn ca_file_label(relative: &str) -> &'static str {
    if relative.contains("RobloxPlayerInstaller") {
        "installer CA file"
    } else {
        "player CA file"
    }
}

/// An OS error with its errno, so a refusal in the UI names a real reason.
fn io_reason(error: &std::io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!("{error} (errno {code})"),
        None => error.to_string(),
    }
}

/// Result of removing it again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaRemoveReport {
    pub restored: usize,
    pub stripped: usize,
    pub resign: Option<ResignReport>,
}

/// Whether Roblox's CA file already carries the CREBLOX block.
pub fn ca_block_present(text: &str) -> bool {
    text.contains(CA_BLOCK_BEGIN) && text.contains(CA_BLOCK_END)
}

/// How many PEM certificates a bundle holds.
pub fn count_certificates(text: &str) -> usize {
    text.matches("-----BEGIN CERTIFICATE-----").count()
}

/// The base64 body of the first certificate in a PEM document, without whitespace.
fn pem_body(pem: &str) -> Option<String> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let start = pem.find(BEGIN)? + BEGIN.len();
    let rest = &pem[start..];
    let end = rest.find(END)?;
    let body: String = rest[..end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if body.is_empty() {
        None
    } else {
        Some(body)
    }
}

/// Whether `text` holds the CREBLOX root certificate itself, whatever marker surrounds it.
pub fn ca_root_in_text(ca_pem: &str, text: &str) -> bool {
    let Some(body) = pem_body(ca_pem) else {
        return false;
    };
    text.split("-----BEGIN CERTIFICATE-----")
        .skip(1)
        .any(|block| {
            let end = block
                .find("-----END CERTIFICATE-----")
                .unwrap_or(block.len());
            block[..end]
                .chars()
                .filter(|c| !c.is_whitespace())
                .eq(body.chars())
        })
}

/// Removes a CREBLOX block, returning the original text and whether anything was removed.
pub fn strip_ca_block(text: &str) -> (String, bool) {
    let Some(start) = text.find(CA_BLOCK_BEGIN) else {
        return (text.to_string(), false);
    };
    let Some(offset) = text[start..].find(CA_BLOCK_END) else {
        return (text.to_string(), false);
    };
    let end = start + offset + CA_BLOCK_END.len();
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    while out.ends_with('\n') || out.ends_with('\r') {
        out.pop();
    }
    out.push('\n');
    out.push_str(text[end..].trim_start_matches(['\r', '\n']));
    (out, true)
}

/// The exact bytes appended to a Roblox CA file.
fn ca_block(ca_pem: &str) -> String {
    let pem = ca_pem.trim();
    format!("\n{CA_BLOCK_BEGIN}\n{pem}\n{CA_BLOCK_END}\n")
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    let temp = path.with_extension("creblox-ca-tmp");
    fs::write(&temp, text).map_err(|error| {
        let _ = fs::remove_file(&temp);
        format!("Could not write {}: {}", temp.display(), io_reason(&error))
    })?;
    if let Err(first) = fs::rename(&temp, path) {
        // Windows refuses to rename onto an existing file; macOS replaces atomically.
        fs::remove_file(path).ok();
        fs::rename(&temp, path).map_err(|error| {
            format!(
                "Could not replace {}: {} (first attempt: {})",
                path.display(),
                io_reason(&error),
                io_reason(&first)
            )
        })?;
    }
    Ok(())
}

/// Reads both CA files without changing anything.
pub fn ca_bundle_status(
    app: &Path,
    version: Option<&str>,
    store: &BackupStore,
    ca_pem: &str,
) -> CaBundleStatus {
    let mut status = CaBundleStatus {
        app: Some(app.to_path_buf()),
        version: version.map(str::to_string),
        ..CaBundleStatus::default()
    };
    let manifest = version.and_then(|v| store.load_manifest(v).ok().flatten());
    for relative in CA_BUNDLE_FILES {
        let backed_up = manifest
            .as_ref()
            .is_some_and(|m| m.files.iter().any(|f| f.path == *relative));
        let path = app.join(relative);
        let mut file = CaFileStatus {
            path: (*relative).to_string(),
            backed_up,
            ..CaFileStatus::default()
        };
        match fs::read_to_string(&path) {
            Ok(text) => {
                file.present = ca_block_present(&text);
                file.certs = count_certificates(&text);
                file.bytes = text.len() as u64;
                file.root_present = ca_root_in_text(ca_pem, &text);
            }
            Err(error) => file.read_error = Some(io_reason(&error)),
        }
        status.files.push(file);
    }
    status
}

/// Applies the CA to one file, backing it up first and reading it back afterwards.
fn apply_ca_to_file(
    store: &BackupStore,
    app: &Path,
    version: &str,
    relative: &str,
    ca_pem: &str,
) -> CaFileOutcome {
    let path = app.join(relative);
    let mut outcome = CaFileOutcome {
        path: relative.to_string(),
        ..CaFileOutcome::default()
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            outcome.result = CaFileResult::Failed;
            outcome.detail = format!(
                "could not read {}: {}",
                path.display(),
                io_reason(&error)
            );
            return outcome;
        }
    };
    outcome.certs = count_certificates(&text);
    outcome.root_present = ca_root_in_text(ca_pem, &text);
    if outcome.root_present {
        let marked = ca_block_present(&text);
        outcome.result = CaFileResult::AlreadyPresent;
        outcome.verified = marked;
        outcome.detail = if marked {
            format!(
                "already had the CREBLOX root ({} certificates)",
                outcome.certs
            )
        } else {
            format!(
                "contains the CREBLOX root without its marker block; left untouched ({} certificates)",
                outcome.certs
            )
        };
        return outcome;
    }
    // A marker block without the current root was left by an older CREBLOX: 0.5.110 and earlier
    // issued a root whose leaf repeated the authority's subject, so the root was replaced.
    // Leaving that block alone would keep Roblox trusting a certificate this machine no longer
    // holds the key for, and every intercepted handshake would be reset. The pristine file was
    // backed up before the block was first added, and `backup` keeps the oldest copy.
    let replacing = ca_block_present(&text);
    let text = if replacing {
        strip_ca_block(&text).0
    } else {
        text
    };

    // Back the pristine file up before the first byte changes.
    let backup = match store.backup(app, version, &[relative.to_string()]) {
        Ok(report) => report,
        Err(error) => {
            outcome.result = CaFileResult::Failed;
            outcome.detail = format!(
                "could not back up {} before changing it: {error}",
                path.display()
            );
            return outcome;
        }
    };
    if let Some(failed) = backup.failed.first() {
        outcome.result = CaFileResult::Failed;
        outcome.detail = format!(
            "could not back up {} before changing it: {}",
            failed.path, failed.error
        );
        return outcome;
    }
    outcome.backed_up = true;

    let mut next = text;
    if !next.ends_with('\n') {
        next.push('\n');
    }
    next.push_str(&ca_block(ca_pem));
    if let Err(error) = write_text(&path, &next) {
        outcome.result = CaFileResult::Failed;
        outcome.detail = error;
        return outcome;
    }

    // Read the file back: the marker and the root have to be there before this counts as added.
    match fs::read_to_string(&path) {
        Ok(now) => {
            outcome.certs = count_certificates(&now);
            outcome.root_present = ca_root_in_text(ca_pem, &now);
            outcome.verified = ca_block_present(&now) && outcome.root_present;
            if outcome.verified {
                outcome.result = CaFileResult::Added;
                outcome.detail = if replacing {
                    format!(
                        "replaced the block from an older root and verified: CREBLOX marker present, {} certificates",
                        outcome.certs
                    )
                } else {
                    format!(
                        "added and verified: CREBLOX marker present, {} certificates",
                        outcome.certs
                    )
                };
            } else {
                outcome.result = CaFileResult::Failed;
                outcome.detail = format!(
                    "wrote {}, but the read-back has the marker: {} and the CREBLOX root: {}",
                    path.display(),
                    ca_block_present(&now),
                    outcome.root_present
                );
            }
        }
        Err(error) => {
            outcome.result = CaFileResult::Failed;
            outcome.detail = format!(
                "wrote {}, but reading it back failed: {}",
                path.display(),
                io_reason(&error)
            );
        }
    }
    outcome
}

/// Appends the CREBLOX root to both of Roblox's own CA files.
///
/// Each file is backed up before it is touched, a file that already carries the root is left
/// alone, and only the two paths in [`CA_BUNDLE_FILES`] are ever written. Every file gets its own
/// outcome, so one unreadable file is reported by path without hiding the other. The bundle is
/// re-signed by the caller-supplied `resign` so this can be tested without macOS.
pub fn install_ca_in_bundle(
    store: &BackupStore,
    app: &Path,
    version: &str,
    ca_pem: &str,
    roblox_running: bool,
    resign: impl FnOnce(&Path) -> Result<ResignReport, String>,
) -> Result<CaApplyReport, String> {
    if roblox_running {
        return Err(
            "Roblox is running (a RobloxPlayer process was found). Quit Roblox, then add the CA \
             again."
                .to_string(),
        );
    }
    if !app.is_dir() {
        return Err(format!("Roblox.app was not found at {}.", app.display()));
    }
    if pem_body(ca_pem).is_none() {
        return Err(format!(
            "The CREBLOX CA is not a PEM certificate ({} bytes read).",
            ca_pem.len()
        ));
    }
    let mut report = CaApplyReport::default();
    for relative in CA_BUNDLE_FILES {
        let outcome = apply_ca_to_file(store, app, version, relative, ca_pem);
        match outcome.result {
            CaFileResult::Added => report.added += 1,
            CaFileResult::AlreadyPresent => report.already += 1,
            _ => {}
        }
        report.files.push(outcome);
    }
    if report.added > 0 {
        match resign(app) {
            Ok(signed) => report.resign = Some(signed),
            Err(error) => report.resign_error = Some(error),
        }
    }
    Ok(report)
}

/// Puts the original CA files back from the backup set, verifies their hashes, then re-signs.
///
/// A file with no backup entry (an older edit, a manually copied CA) falls back to removing the
/// CREBLOX block itself. The result is checked before returning: if either file still carries the
/// block, this is an error so the UI can say the CA is still in ROBLOX.
pub fn remove_ca_from_bundle(
    store: &BackupStore,
    app: &Path,
    version: &str,
    roblox_running: bool,
    resign: impl FnOnce(&Path) -> Result<ResignReport, String>,
) -> Result<CaRemoveReport, String> {
    if roblox_running {
        return Err("Quit Roblox before restoring the CA files inside its app bundle.".to_string());
    }
    if !app.is_dir() {
        return Err(format!("Roblox.app was not found at {}.", app.display()));
    }
    let manifest = store.load_manifest(version)?;
    let files_root = store.version_dir(version)?.join("files");
    let mut report = CaRemoveReport::default();
    for relative in CA_BUNDLE_FILES {
        let target = app.join(relative);
        let entry = manifest
            .as_ref()
            .and_then(|m| m.files.iter().find(|f| f.path == *relative).cloned());
        if let Some(entry) = entry {
            let saved = files_root.join(relative);
            match hash_file(&saved) {
                Ok(hash) if hash == entry.sha256 => {}
                Ok(_) => {
                    return Err(format!(
                        "The saved copy of {} does not match the manifest; it was not used.",
                        relative
                    ));
                }
                Err(error) => {
                    return Err(format!("Could not read the saved copy of {relative}: {error}"));
                }
            }
            fs::copy(&saved, &target)
                .map_err(|error| format!("Could not restore {}: {error}", target.display()))?;
            match hash_file(&target) {
                Ok(hash) if hash == entry.sha256 => report.restored += 1,
                _ => {
                    return Err(format!(
                        "The restored {} does not match the original hash.",
                        relative
                    ));
                }
            }
        } else {
            let Ok(text) = fs::read_to_string(&target) else {
                continue;
            };
            let (cleaned, removed) = strip_ca_block(&text);
            if removed {
                write_text(&target, &cleaned)?;
                report.stripped += 1;
            }
        }
    }
    for relative in CA_BUNDLE_FILES {
        if fs::read_to_string(app.join(relative))
            .map(|text| ca_block_present(&text))
            .unwrap_or(false)
        {
            return Err(format!(
                "The CREBLOX CA is still in {relative}. Quit Roblox and try again, or use Restore backups in Roblox bundle safety."
            ));
        }
    }
    report.resign = Some(resign(app)?);
    Ok(report)
}

/// Where backup sets live. The user store is under the CREBLOX data folder; tests use any root.
#[derive(Clone, Debug)]
pub struct BackupStore {
    root: PathBuf,
}

impl BackupStore {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn user() -> Self {
        Self::at(crate::auth::data_dir().join(BACKUP_DIR_NAME))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn version_dir(&self, version: &str) -> Result<PathBuf, String> {
        Ok(self.root.join(version_dir_name(version)?))
    }

    fn files_dir(&self, version: &str) -> Result<PathBuf, String> {
        Ok(self.version_dir(version)?.join("files"))
    }

    pub fn manifest_path(&self, version: &str) -> Result<PathBuf, String> {
        Ok(self.version_dir(version)?.join(MANIFEST_NAME))
    }

    pub fn load_manifest(&self, version: &str) -> Result<Option<Manifest>, String> {
        let path = self.manifest_path(version)?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(format!(
                    "Could not read the backup manifest at {}: {error}",
                    path.display()
                ));
            }
        };
        let manifest: Manifest = serde_json::from_str(&text)
            .map_err(|error| format!("The backup manifest at {} is not valid: {error}", path.display()))?;
        if manifest.manifest_version != MANIFEST_VERSION {
            return Err(format!(
                "The backup manifest at {} was written by another version ({}).",
                path.display(),
                manifest.manifest_version
            ));
        }
        Ok(Some(manifest))
    }

    fn save_manifest(&self, manifest: &Manifest) -> Result<(), String> {
        let dir = self.version_dir(&manifest.roblox_version)?;
        fs::create_dir_all(&dir)
            .map_err(|error| format!("Could not create {}: {error}", dir.display()))?;
        let target = dir.join(MANIFEST_NAME);
        let temp = dir.join("manifest.json.tmp");
        let text = serde_json::to_string_pretty(manifest)
            .map_err(|error| format!("Could not encode the backup manifest: {error}"))?;
        fs::write(&temp, text)
            .map_err(|error| format!("Could not write {}: {error}", temp.display()))?;
        if let Err(rename_error) = fs::rename(&temp, &target) {
            // Windows refuses to rename onto an existing file; replacing it is still atomic
            // enough for a manifest that is only read by our own workers.
            fs::remove_file(&target).ok();
            fs::rename(&temp, &target).map_err(|error| {
                format!(
                    "Could not save the backup manifest {}: {error} (first attempt: {rename_error})",
                    target.display()
                )
            })?;
        }
        Ok(())
    }

    /// Copies each original out of the bundle before an edit. An existing entry is never
    /// overwritten: the saved copy must stay the pristine file, even when a later release
    /// applies a different edit to the same path.
    pub fn backup(
        &self,
        app: &Path,
        version: &str,
        rel_paths: &[String],
    ) -> Result<BackupReport, String> {
        if !app.is_dir() {
            return Err(format!("Roblox.app was not found at {}.", app.display()));
        }
        let mut report = BackupReport::default();
        if rel_paths.is_empty() {
            return Ok(report);
        }
        let mut manifest = match self.load_manifest(version)? {
            Some(manifest) => manifest,
            None => Manifest::new(version, app),
        };
        if manifest.roblox_version != version {
            return Err(format!(
                "The backup set is for Roblox {}, not {}.",
                manifest.roblox_version, version
            ));
        }
        let files_root = self.files_dir(version)?;
        fs::create_dir_all(&files_root)
            .map_err(|error| format!("Could not create {}: {error}", files_root.display()))?;
        let mut changed = false;

        for raw in rel_paths {
            let relative = match safe_relative(raw) {
                Ok(relative) => relative,
                Err(error) => {
                    report.failed.push(FailedFile {
                        path: raw.clone(),
                        error,
                    });
                    continue;
                }
            };
            let key = key_for(&relative);
            if let Some(existing) = manifest.files.iter().find(|entry| entry.path == key) {
                let saved = files_root.join(&relative);
                match hash_file(&saved) {
                    Ok(hash) if hash == existing.sha256 => {
                        report.already_backed_up.push(key);
                    }
                    Ok(_) => report.failed.push(FailedFile {
                        path: key,
                        error: "the saved copy no longer matches the manifest; restore it before editing again".to_string(),
                    }),
                    Err(error) => report.failed.push(FailedFile {
                        path: key,
                        error: format!("the saved copy is unusable: {error}"),
                    }),
                }
                continue;
            }

            let source = match joined_inside(app, &relative) {
                Ok(source) => source,
                Err(error) => {
                    report.failed.push(FailedFile { path: key, error });
                    continue;
                }
            };
            if is_symlink(&source) {
                report.failed.push(FailedFile {
                    path: key,
                    error: "is a symlink; only real files inside the bundle are backed up"
                        .to_string(),
                });
                continue;
            }
            if !source.is_file() {
                report.failed.push(FailedFile {
                    path: key,
                    error: "does not exist in Roblox.app".to_string(),
                });
                continue;
            }
            let hash = match hash_file(&source) {
                Ok(hash) => hash,
                Err(error) => {
                    report.failed.push(FailedFile { path: key, error });
                    continue;
                }
            };
            let bytes = match fs::metadata(&source) {
                Ok(metadata) => metadata.len(),
                Err(error) => {
                    report.failed.push(FailedFile {
                        path: key,
                        error: format!("could not read its size: {error}"),
                    });
                    continue;
                }
            };
            let saved = files_root.join(&relative);
            if let Some(parent) = saved.parent() {
                if let Err(error) = fs::create_dir_all(parent) {
                    report.failed.push(FailedFile {
                        path: key,
                        error: format!("could not create {}: {error}", parent.display()),
                    });
                    continue;
                }
            }
            if is_symlink(&saved) {
                report.failed.push(FailedFile {
                    path: key,
                    error: "the backup destination is a symlink; refusing to write through it"
                        .to_string(),
                });
                continue;
            }
            if let Err(error) = fs::copy(&source, &saved) {
                fs::remove_file(&saved).ok();
                report.failed.push(FailedFile {
                    path: key,
                    error: format!("could not copy it to the backup folder: {error}"),
                });
                continue;
            }
            let copied = hash_file(&saved).unwrap_or_default();
            if copied != hash {
                fs::remove_file(&saved).ok();
                report.failed.push(FailedFile {
                    path: key,
                    error: "the copied backup does not match the original; it was discarded"
                        .to_string(),
                });
                continue;
            }
            manifest.files.push(ManifestEntry {
                path: key.clone(),
                sha256: hash,
                bytes,
                backed_up_at: now_secs(),
            });
            manifest.updated_at = now_secs();
            changed = true;
            report.backed_up.push(key);
        }

        if changed {
            self.save_manifest(&manifest)?;
        }
        Ok(report)
    }

    pub fn status(&self, current_version: Option<&str>) -> BackupStatus {
        let current_name = current_version.and_then(|version| version_dir_name(version).ok());
        let mut status = BackupStatus::default();
        let Ok(entries) = fs::read_dir(&self.root) else {
            return status;
        };
        let mut stale = Vec::new();
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let manifest = read_manifest_from_dir(&entry.path());
            if let Some(manifest) = &manifest {
                status.total_bytes = status
                    .total_bytes
                    .saturating_add(manifest.files.iter().map(|file| file.bytes).sum::<u64>());
            }
            if Some(&name) == current_name.as_ref() {
                if let Some(manifest) = manifest {
                    status.current = Some(BackupSummary {
                        files: manifest.files.len(),
                        bytes: manifest.files.iter().map(|file| file.bytes).sum(),
                    });
                }
            } else if manifest.is_some() && current_name.is_some() {
                // Only a real backup set is offered for deletion. A folder someone put here
                // by hand is left alone and not shown as a stale Roblox version.
                stale.push(name);
            }
        }
        stale.sort();
        status.stale_versions = stale;
        status
    }

    /// Drops backup sets for versions that are not installed any more. Only direct child
    /// directories of the backup root are touched, and only after their version differs.
    pub fn prune_stale(&self, current_version: &str) -> Result<Vec<String>, String> {
        if current_version.eq_ignore_ascii_case(UNVERSIONED) {
            // With no known version there is no stale set to judge; deleting anything could
            // throw away the only copy of an original CA file.
            return Ok(Vec::new());
        }
        let current = version_dir_name(current_version)?;
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                return Err(format!(
                    "Could not read the backup folder {}: {error}",
                    self.root.display()
                ));
            }
        };
        let mut removed = Vec::new();
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if name == current {
                continue;
            }
            // Delete only directories this service wrote: a manifest must exist and name this
            // same version. Anything else in the folder is left untouched.
            let Some(manifest) = read_manifest_from_dir(&entry.path()) else {
                continue;
            };
            if version_dir_name(&manifest.roblox_version).ok().as_deref() != Some(name.as_str()) {
                continue;
            }
            match fs::remove_dir_all(entry.path()) {
                Ok(()) => removed.push(name),
                Err(error) => {
                    return Err(format!(
                        "Could not remove the stale backup set {}: {error}",
                        entry.path().display()
                    ));
                }
            }
        }
        removed.sort();
        Ok(removed)
    }

    pub fn verify(&self, app: &Path, version: &str) -> Result<VerifyReport, String> {
        let Some(manifest) = self.load_manifest(version)? else {
            return Err(format!("There are no backups for Roblox {version}."));
        };
        if manifest.roblox_version != version {
            return Err(format!(
                "The backup set is for Roblox {}, not {}.",
                manifest.roblox_version, version
            ));
        }
        let files_root = self.files_dir(version)?;
        let mut report = VerifyReport::default();
        for entry in &manifest.files {
            report.checked += 1;
            let relative = match safe_relative(&entry.path) {
                Ok(relative) => relative,
                Err(error) => {
                    report.damaged.push(FailedFile {
                        path: entry.path.clone(),
                        error,
                    });
                    continue;
                }
            };
            match hash_file(&files_root.join(&relative)) {
                Ok(hash) if hash == entry.sha256 => {}
                Ok(_) => {
                    report.damaged.push(FailedFile {
                        path: entry.path.clone(),
                        error: "the saved copy does not match the manifest".to_string(),
                    });
                    continue;
                }
                Err(error) => {
                    report.damaged.push(FailedFile {
                        path: entry.path.clone(),
                        error,
                    });
                    continue;
                }
            }
            let in_bundle = app.join(&relative);
            if !in_bundle.is_file() {
                report.missing.push(entry.path.clone());
            } else if hash_file(&in_bundle).ok().as_deref() == Some(entry.sha256.as_str()) {
                report.unchanged += 1;
            } else {
                report.modified += 1;
            }
        }
        Ok(report)
    }

    /// Writes only what the manifest lists, checking every saved copy first. A bad copy is
    /// reported and skipped; the rest still restore. The caller re-signs afterwards.
    pub fn restore(&self, app: &Path, version: &str) -> Result<RestoreReport, String> {
        let Some(manifest) = self.load_manifest(version)? else {
            return Err(format!("There are no backups for Roblox {version}."));
        };
        if manifest.roblox_version != version {
            return Err(format!(
                "The backup set is for Roblox {}, not {}.",
                manifest.roblox_version, version
            ));
        }
        if !app.is_dir() {
            return Err(format!("Roblox.app was not found at {}.", app.display()));
        }
        let files_root = self.files_dir(version)?;
        let mut report = RestoreReport::default();
        for entry in &manifest.files {
            let relative = match safe_relative(&entry.path) {
                Ok(relative) => relative,
                Err(error) => {
                    report.failed.push(FailedFile {
                        path: entry.path.clone(),
                        error,
                    });
                    continue;
                }
            };
            let saved = files_root.join(&relative);
            match hash_file(&saved) {
                Ok(hash) if hash == entry.sha256 => {}
                Ok(_) => {
                    report.failed.push(FailedFile {
                        path: entry.path.clone(),
                        error: "the saved copy does not match the manifest".to_string(),
                    });
                    continue;
                }
                Err(error) => {
                    report.failed.push(FailedFile {
                        path: entry.path.clone(),
                        error,
                    });
                    continue;
                }
            }
            let target = match joined_inside(app, &relative) {
                Ok(target) => target,
                Err(error) => {
                    report.failed.push(FailedFile {
                        path: entry.path.clone(),
                        error,
                    });
                    continue;
                }
            };
            if is_symlink(&target) {
                report.failed.push(FailedFile {
                    path: entry.path.clone(),
                    error: "the file in the bundle is a symlink; refusing to write through it"
                        .to_string(),
                });
                continue;
            }
            if hash_file(&target).ok().as_deref() == Some(entry.sha256.as_str()) {
                report.unchanged += 1;
                continue;
            }
            if let Some(parent) = target.parent() {
                if let Err(error) = fs::create_dir_all(parent) {
                    report.failed.push(FailedFile {
                        path: entry.path.clone(),
                        error: format!("could not create {}: {error}", parent.display()),
                    });
                    continue;
                }
            }
            if let Err(error) = fs::copy(&saved, &target) {
                report.failed.push(FailedFile {
                    path: entry.path.clone(),
                    error: format!("could not copy it back: {error}"),
                });
                continue;
            }
            if hash_file(&target).ok().as_deref() != Some(entry.sha256.as_str()) {
                report.failed.push(FailedFile {
                    path: entry.path.clone(),
                    error: "the restored file does not match the manifest hash".to_string(),
                });
                continue;
            }
            report.restored += 1;
        }
        Ok(report)
    }
}

/// Clears quarantine, ad-hoc signs the bundle and says whether the signature now verifies.
#[cfg(target_os = "macos")]
pub fn resign(app: &Path) -> Result<ResignReport, String> {
    if !app.is_dir() {
        return Err(format!("Roblox.app was not found at {}.", app.display()));
    }
    let quarantine_cleared = clear_quarantine(app)?;
    let output = Command::new("/usr/bin/codesign")
        .args(["--force", "--deep", "-s", "-"])
        .arg(app)
        .output()
        .map_err(|error| format!("Could not run codesign: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "codesign --force --deep -s - failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let signature = signature_status(app)?;
    Ok(ResignReport {
        quarantine_cleared,
        signature,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn resign(_app: &Path) -> Result<ResignReport, String> {
    Err("Re-signing a Roblox app bundle is macOS only.".to_string())
}

#[cfg(target_os = "macos")]
fn clear_quarantine(app: &Path) -> Result<bool, String> {
    let output = Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(app)
        .output()
        .map_err(|error| format!("Could not run xattr: {error}"))?;
    if output.status.success() {
        return Ok(true);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    // Nothing to clear is a success: `xattr` says so when no file carries the attribute.
    if stderr.contains("No such xattr") {
        return Ok(true);
    }
    Err(format!(
        "Clearing com.apple.quarantine failed: {}",
        stderr.trim()
    ))
}

#[cfg(target_os = "macos")]
pub fn signature_status(app: &Path) -> Result<SignatureState, String> {
    let output = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .output()
        .map_err(|error| format!("Could not run codesign: {error}"))?;
    Ok(if output.status.success() {
        SignatureState::Valid
    } else {
        SignatureState::Invalid
    })
}

#[cfg(not(target_os = "macos"))]
pub fn signature_status(_app: &Path) -> Result<SignatureState, String> {
    Err("Checking a Roblox app signature is macOS only.".to_string())
}

/// The manifest key for a path: `/` separators, no leading `./`.
fn key_for(relative: &Path) -> String {
    relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Rejects absolute paths, `..`, drive prefixes and empty components. A backup path comes from
/// a manifest that a user could edit, so it is validated before every read or write.
pub fn safe_relative(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("the path is empty".to_string());
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err("absolute paths are not allowed".to_string());
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) if !part.is_empty() => out.push(part),
            _ => return Err("only a relative path inside Roblox.app is allowed".to_string()),
        }
    }
    if out.as_os_str().is_empty() {
        return Err("the path is empty".to_string());
    }
    Ok(out)
}

fn joined_inside(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let joined = root.join(relative);
    if !joined.starts_with(root) {
        return Err("the path leaves Roblox.app".to_string());
    }
    Ok(joined)
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

/// A version used as a folder name. Roblox versions are dotted numbers; anything else is
/// mapped to a safe name instead of being refused.
fn version_dir_name(version: &str) -> Result<String, String> {
    let trimmed = version.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unknown") {
        return Err(
            "The installed Roblox version is unknown; refresh after Roblox finishes updating."
                .to_string(),
        );
    }
    let name: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.starts_with('.') {
        return Err("The Roblox version cannot be used as a backup folder name.".to_string());
    }
    Ok(name)
}

fn read_manifest_from_dir(dir: &Path) -> Option<Manifest> {
    let text = fs::read_to_string(dir.join(MANIFEST_NAME)).ok()?;
    let manifest: Manifest = serde_json::from_str(&text).ok()?;
    (manifest.manifest_version == MANIFEST_VERSION).then_some(manifest)
}

fn hash_file(path: &Path) -> Result<String, String> {
    use std::io::Read;

    let mut file = fs::File::open(path)
        .map_err(|error| format!("could not open {}: {error}", path.display()))?;
    let mut hasher = crate::sha256::Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finish_hex())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_are_validated() {
        assert_eq!(safe_relative("Contents/Resources/a.txt").unwrap(), PathBuf::from("Contents/Resources/a.txt"));
        assert!(safe_relative("").is_err());
        assert!(safe_relative("/Applications/Roblox.app/Contents/Info.plist").is_err());
        assert!(safe_relative("../outside.txt").is_err());
        assert!(safe_relative("Contents/../../outside.txt").is_err());
        assert_eq!(key_for(Path::new("Contents/Resources/a.txt")), "Contents/Resources/a.txt");
    }

    #[test]
    fn finds_the_app_bundle_around_a_player_binary() {
        let player = Path::new("/Applications/Roblox.app/Contents/MacOS/RobloxPlayer");
        assert_eq!(
            app_bundle_for_player(player).as_deref(),
            Some(Path::new("/Applications/Roblox.app"))
        );
        assert!(app_bundle_for_player(Path::new("/Applications/creblox")).is_none());
    }

    #[test]
    fn reads_the_version_from_an_xml_plist() {
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.roblox.Roblox</string>
<key>CFBundleShortVersionString</key><string>0.660.0.6600672</string>
<key>CFBundleVersion</key><string>660</string>
</dict></plist>"#;
        assert_eq!(
            parse_bundle_version(plist).as_deref(),
            Some("0.660.0.6600672")
        );
        assert!(parse_bundle_version("<plist><dict></dict></plist>").is_none());
    }

    #[test]
    fn version_folders_are_safe_names() {
        assert_eq!(version_dir_name("0.660.0.6600672").unwrap(), "0.660.0.6600672");
        assert!(version_dir_name("unknown").is_err());
        assert!(version_dir_name("").is_err());
        assert!(version_dir_name("..").is_err());
        assert_eq!(version_dir_name("0.1/beta").unwrap(), "0.1_beta");
    }
}
