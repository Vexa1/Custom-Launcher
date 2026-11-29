//! Choosing which download in a release's notes or assets belongs to this platform, and the
//! SHA-256 printed for it.
//!
//! Kept free of egui, HTTP and macOS so `vm-tests` compiles this exact file and runs it on any
//! host, including the Linux VM where the GUI crate does not build.

/// Any 64-hex token: that is how the notes print checksums.
pub fn find_sha256(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_ascii_hexdigit())
        .find(|token| token.len() == 64)
        .map(|token| token.to_ascii_lowercase())
}

/// The SHA-256 printed for the archive at `url`.
///
/// The notes print a download's file name, its size and its checksum in one bullet, and where
/// the link wraps onto the next line the checksum ends up above it. Anchoring on the link alone
/// therefore paired the update zip with the *next* archive's checksum, and every update failed
/// verification. So the archive's file name is tried first, then the link's own line, then the
/// lines around it - never a body-wide search, because a release lists several downloads and
/// only this one's checksum may be used.
pub fn find_sha256_near(text: &str, url: &str) -> Option<String> {
    let file = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or("");
    if !file.is_empty() {
        if let Some(sum) = bullet_sha256(text, file) {
            return Some(sum);
        }
    }
    let start = text.find(url)?;
    let line_start = text[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    // The link's own line plus the two after it: a checksum printed under the link still
    // belongs to it, and the window is too small to reach another download's bullet.
    let mut end = start;
    for _ in 0..3 {
        match text[end..].find('\n') {
            Some(i) => end += i + 1,
            None => {
                end = text.len();
                break;
            }
        }
    }
    find_sha256(&text[line_start..end])
}

/// The checksum in the bullet that names `file`: its line, the line above it when the checksum
/// was printed first, and at most three lines after it. Stops at a blank line or a new bullet.
fn bullet_sha256(text: &str, file: &str) -> Option<String> {
    for (at, _) in text.match_indices(file) {
        // The line that names the archive starts its bullet, so it holds the size and, in the
        // notes we write, the checksum: no line above it is ever read, because that is another
        // download's link and checksum.
        let start = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let mut end = at;
        let mut lines = 0;
        while lines < 4 {
            match text[end..].find('\n') {
                Some(i) => {
                    let line = &text[end..end + i];
                    if lines > 0 && (line.trim().is_empty() || line.trim_start().starts_with("- "))
                    {
                        break;
                    }
                    end += i + 1;
                    lines += 1;
                }
                None => {
                    end = text.len();
                    break;
                }
            }
        }
        if let Some(sum) = find_sha256(&text[start..end]) {
            return Some(sum);
        }
    }
    None
}

/// The checksum the updater should verify the zip at `zip_url` against.
///
/// `from_asset` says the zip came from a release asset rather than a link written into the
/// notes. An asset is only ever checked against the hash printed for its own URL: the notes list
/// several downloads, and a body-wide search would hand the Windows build the macOS overlay's
/// checksum and reject a good update. A hand-written body link keeps the older fallback, because
/// its hash may be printed anywhere in the notes.
pub fn zip_checksum(notes: &str, zip_url: &str, from_asset: bool) -> Option<String> {
    let near = find_sha256_near(notes, zip_url);
    if from_asset {
        near
    } else {
        near.or_else(|| find_sha256(notes))
    }
}

/// A macOS source overlay: the small `...-update.zip`, not the full project zip.
pub fn is_macos_update_zip(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip")
        && lower.contains("update")
        && !lower.contains("full")
        && is_macos_zip(name)
}

/// The one file name a release must use for its prebuilt Intel macOS app.
pub fn macos_app_zip_name(version: &str) -> String {
    format!("CREBLOX-{version}-macos-x64.zip")
}

/// How long a newly published release is given to attach its prebuilt macOS app before a Mac
/// stops waiting and falls back to compiling the source overlay.
pub const MACOS_PREBUILT_WAIT_SECS: u64 = 10 * 60;

/// Parse GitHub's `published_at` / `created_at` timestamp (`YYYY-MM-DDTHH:MM:SSZ`) into Unix
/// seconds. GitHub always sends UTC with a trailing `Z` for release timestamps.
pub fn github_timestamp_epoch(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    let bytes = raw.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return None;
    }

    let year: i64 = raw.get(0..4)?.parse().ok()?;
    let month: i64 = raw.get(5..7)?.parse().ok()?;
    let day: i64 = raw.get(8..10)?.parse().ok()?;
    let hour: i64 = raw.get(11..13)?.parse().ok()?;
    let minute: i64 = raw.get(14..16)?.parse().ok()?;
    let second: i64 = raw.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }

    // Days since 1970-01-01, from Howard Hinnant's civil-date algorithm. Kept here instead of
    // pulling a date crate in for one timestamp comparison.
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    if days < 0 {
        return None;
    }
    Some(days as u64 * 86_400 + hour as u64 * 3_600 + minute as u64 * 60 + second as u64)
}

/// Whether a macOS release without a prebuilt app is still inside the grace period after it was
/// published. A fresh release can be visible for a few minutes while CI is still uploading its
/// app; during that window a Mac must wait instead of compiling the source overlay. Once the
/// window passes, an old release without the asset falls back as before.
pub fn waits_for_macos_prebuilt(
    app_url: Option<&str>,
    published_at: Option<&str>,
    now_epoch: u64,
) -> bool {
    if app_url.is_some_and(|url| !url.trim().is_empty()) {
        return false;
    }
    published_at
        .and_then(github_timestamp_epoch)
        .is_some_and(|published| now_epoch.saturating_sub(published) < MACOS_PREBUILT_WAIT_SECS)
}

/// A prebuilt macOS app archive (`CREBLOX-<version>-macos-x64.zip`): the CI-built `.app` bundle,
/// installed in seconds with no Rust build on the user's Mac.
///
/// It shares the `creblox`/`macos` words with the source overlay, so it is its own kind: the
/// overlay installer would look for a `Cargo.toml` inside it and fail.
pub fn is_macos_app_zip(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip")
        && !lower.contains("windows")
        && lower.contains("macos")
        && lower.contains("x64")
}

/// Whether `name` is exactly the prebuilt macOS app for `version`.
pub fn is_macos_app_zip_for(name: &str, version: &str) -> bool {
    name.eq_ignore_ascii_case(&macos_app_zip_name(version))
}

/// A macOS *source* release archive: `CREBLOX-<version>-update.zip` (or the full project zip),
/// never the Windows build and never the prebuilt app.
///
/// `CREBLOX-<version>-windows-x64.zip` also contains "creblox", so the Windows build is excluded
/// by name and by the `.zip` requirement, or a Mac would try to install an archive it cannot run.
pub fn is_macos_zip(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip")
        && !lower.contains("windows")
        && (lower.contains("creblox") || lower.contains("macos"))
        && !is_macos_app_zip(name)
}

/// A Windows release archive: a CREBLOX zip that names the platform and the architecture.
///
/// Deliberately stricter than "contains windows": the Windows installer swaps an exe out of
/// whatever it downloads, so a helper zip that happened to carry the word must never qualify.
pub fn is_windows_zip(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("creblox-")
        && lower.ends_with(".zip")
        && lower.contains("windows")
        && lower.contains("x64")
}

/// The one file name a release must use for its Windows build.
pub fn windows_zip_name(version: &str) -> String {
    format!("CREBLOX-{version}-windows-x64.zip")
}

/// Whether `name` is exactly the Windows build for `version`.
///
/// This is what the release parser asks for, which is why the version is compared and not just
/// the shape: an archive built for another version (or another product) is not this update, and
/// the installer only ever swaps a file it is sure about. A release that renames the asset fails
/// here instead of installing something unexpected.
pub fn is_windows_zip_for(name: &str, version: &str) -> bool {
    name.eq_ignore_ascii_case(&windows_zip_name(version))
}

/// One release asset as GitHub lists it: file name, download URL and size in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZipAsset<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub size: u64,
}

/// The release asset this platform may install, scanning in the order GitHub lists them.
///
/// The Windows job attaches `CREBLOX-<version>-windows-x64.zip` next to the macOS archives, and
/// clients that shipped before that change install the first zip asset they see. So the foreign
/// build is skipped here, not merely ordered last: a Mac that took the Windows zip would try to
/// swap in an .exe, and a Windows client that took the macOS overlay would unzip a source tree
/// instead of a launcher. `None` means this release has no build for this platform, so the caller
/// falls back to a zip link written into the notes.
///
/// With `version` the Windows match is the exact `CREBLOX-<version>-windows-x64.zip` name from
/// the release; without it the structurally stricter [`is_windows_zip`] rule applies.
pub fn pick_zip_asset<'a>(
    assets: &[ZipAsset<'a>],
    windows: bool,
    version: Option<&str>,
) -> Option<ZipAsset<'a>> {
    if !windows {
        // Prefer the overlay even when the full project zip is listed first: the overlay is
        // the archive the in-app update was designed around, and GitHub returns assets
        // alphabetically, which puts `-full.zip` ahead of `-update.zip`.
        return assets
            .iter()
            .copied()
            .find(|asset| is_macos_update_zip(asset.name))
            .or_else(|| assets.iter().copied().find(|asset| is_macos_zip(asset.name)));
    }
    assets.iter().copied().find(|asset| match version {
        Some(version) => is_windows_zip_for(asset.name, version),
        None => is_windows_zip(asset.name),
    })
}

/// The prebuilt macOS app asset for this release, if the workflow attached one.
///
/// macOS installs this before the source overlay: it is a finished `.app`, so the update is a
/// download and an extract instead of a multi-minute compiler run on the user's Mac.
pub fn pick_macos_app_asset<'a>(
    assets: &[ZipAsset<'a>],
    version: Option<&str>,
) -> Option<ZipAsset<'a>> {
    assets.iter().copied().find(|asset| match version {
        Some(version) => is_macos_app_zip_for(asset.name, version),
        None => is_macos_app_zip(asset.name),
    })
}

/// The zip link in a release body that this platform can install.
///
/// macOS publishes the small update overlay next to the full project zip and wants the overlay,
/// so an in-app update downloads ~347 KB instead of ~677 KB. Windows wants its own x64 build.
/// A link for the other platform is skipped and never used as a fallback: there is no archive in
/// a body that both systems could install, so falling back would only download a broken update.
pub fn pick_zip_url(text: &str, windows: bool) -> Option<String> {
    let mut macos_other: Option<String> = None;
    for token in text.split_whitespace() {
        let Some(start) = token.find("https://") else {
            continue;
        };
        let candidate =
            token[start..].trim_end_matches([')', ']', '}', '>', '.', ',', ';', '`', '"', '\'']);
        let lower = candidate.to_ascii_lowercase();
        let path = lower.split(['?', '#']).next().unwrap_or("");
        let file = path.rsplit('/').next().unwrap_or(path);
        if windows {
            if is_windows_zip(file) {
                return Some(candidate.to_string());
            }
        } else if is_macos_zip(file) {
            if file.contains("update") && !file.contains("full") {
                return Some(candidate.to_string());
            }
            if macos_other.is_none() {
                macos_other = Some(candidate.to_string());
            }
        }
    }
    if windows {
        None
    } else {
        macos_other
    }
}

/// The prebuilt macOS app link in a release body, if the notes list one.
pub fn pick_macos_app_url(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let Some(start) = token.find("https://") else {
            continue;
        };
        let candidate =
            token[start..].trim_end_matches([')', ']', '}', '>', '.', ',', ';', '`', '"', '\'']);
        let lower = candidate.to_ascii_lowercase();
        let path = lower.split(['?', '#']).next().unwrap_or("");
        let file = path.rsplit('/').next().unwrap_or(path);
        if is_macos_app_zip(file) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// The body-listed archive for this platform and the SHA-256 its download must match, exactly as
/// the release parser applies them. `None` means the notes have no archive this platform can
/// install, which is how a tag without a Windows build reads as "no update".
pub fn notes_zip(notes: &str, windows: bool) -> Option<(String, Option<String>)> {
    let url = pick_zip_url(notes, windows)?;
    let sum = zip_checksum(notes, &url, false);
    Some((url, sum))
}

/// The body-listed prebuilt macOS app and the SHA-256 its download must match.
pub fn macos_app_zip(notes: &str) -> Option<(String, Option<String>)> {
    let url = pick_macos_app_url(notes)?;
    let sum = zip_checksum(notes, &url, false);
    Some((url, sum))
}

