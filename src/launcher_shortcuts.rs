//! Named launcher shortcuts for CREBLOX, Roblox and one game.
//!
//! A shortcut is a normal file in a folder the user picks: either a `.app` bundle (custom name
//! and icon) or a plain `.command` script. Nothing inside `Roblox.app`, `CREBLOX.app` or any
//! other bundle is ever written to; the destination check refuses those folders outright.

// The builders below are used by the macOS packager and by the VM tests. On Windows the
// feature is a stub, so they have no product caller there and would read as dead code.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ShortcutTarget {
    #[default]
    Creblox,
    Roblox,
    Game,
}

impl ShortcutTarget {
    pub const ALL: [ShortcutTarget; 3] = [Self::Creblox, Self::Roblox, Self::Game];

    pub fn label(self) -> &'static str {
        match self {
            Self::Creblox => "CREBLOX",
            Self::Roblox => "Roblox",
            Self::Game => "Game",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Creblox => "creblox",
            Self::Roblox => "roblox",
            Self::Game => "game",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ShortcutFormat {
    /// A `.app` bundle: custom name and icon, opens like any other app.
    #[default]
    App,
    /// A plain executable shell script.
    Command,
}

impl ShortcutFormat {
    pub const ALL: [ShortcutFormat; 2] = [Self::App, Self::Command];

    pub fn label(self) -> &'static str {
        match self {
            Self::App => ".app",
            Self::Command => ".command",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Command => "command",
        }
    }
}

/// Everything a shortcut needs. Built on the UI thread from a snapshot, then handed to a
/// worker because converting an icon runs `sips` and `iconutil`.
#[derive(Clone, Debug)]
pub struct ShortcutRequest {
    pub target: ShortcutTarget,
    pub format: ShortcutFormat,
    pub name: String,
    pub place_id: u64,
    pub icon: Option<PathBuf>,
    pub folder: PathBuf,
    /// The `CREBLOX.app` bundle, when the launcher was started from one.
    pub creblox_bundle: Option<PathBuf>,
    /// The installed `Roblox.app` bundle, when one was found.
    pub roblox_bundle: Option<PathBuf>,
}

pub fn default_name(target: ShortcutTarget, place_id: u64) -> String {
    match target {
        ShortcutTarget::Creblox => "CREBLOX".to_string(),
        ShortcutTarget::Roblox => "Roblox".to_string(),
        ShortcutTarget::Game if place_id > 0 => format!("Roblox game {place_id}"),
        ShortcutTarget::Game => "Roblox game".to_string(),
    }
}

/// The folder shortcuts go to before the user changes it: Desktop when it exists, else home.
pub fn default_folder() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let desktop = home.join("Desktop");
    if desktop.is_dir() {
        desktop
    } else {
        home
    }
}

/// Trims and validates a display name. Finder treats `:` as `/`, and control characters make
/// a bundle or script awkward to open, so both are refused instead of rewritten silently.
pub fn sanitize_name(input: &str, fallback: &str) -> Result<String, String> {
    let trimmed = input.trim();
    let candidate = if trimmed.is_empty() { fallback } else { trimmed };
    let candidate = candidate.trim().trim_end_matches([' ', '.']);
    if candidate.is_empty() || candidate == "." || candidate == ".." {
        return Err("Enter a name for the shortcut.".to_string());
    }
    if candidate.chars().any(|c| {
        c == '/' || c == ':' || c.is_control()
    }) {
        return Err("Shortcut names cannot contain / or : or control characters.".to_string());
    }
    let name: String = candidate.chars().take(64).collect();
    let name = name.trim_end_matches([' ', '.']).to_string();
    if name.is_empty() {
        return Err("Enter a name for the shortcut.".to_string());
    }
    Ok(name)
}

/// POSIX single-quote quoting. Used for every path and URL that reaches a generated script.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Walks up from a binary inside an app bundle to the `.app` itself.
pub fn enclosing_app(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|part| part.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("app")))
        .map(Path::to_path_buf)
}

/// Stable, unique-enough bundle identifier. The name and target make it readable in logs;
/// the hash keeps two shortcuts with the same name from sharing an identity.
pub fn bundle_id(name: &str, target: ShortcutTarget, place_id: u64) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(name.as_bytes());
    feed(b"|");
    feed(target.key().as_bytes());
    feed(b"|");
    feed(place_id.to_string().as_bytes());
    format!("com.creblox.shortcut.{hash:016x}")
}

fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn info_plist(name: &str, bundle_id: &str, executable: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleDisplayName</key><string>{name}</string>
    <key>CFBundleExecutable</key><string>{executable}</string>
    <key>CFBundleIconFile</key><string>icon.icns</string>
    <key>CFBundleIdentifier</key><string>{bundle_id}</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>{name}</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>LSMinimumSystemVersion</key><string>10.15</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#,
        name = xml_escape(name),
        bundle_id = xml_escape(bundle_id),
        executable = xml_escape(executable),
    )
}

/// The shell command a shortcut runs. Each target is resolved as late as possible: an app
/// bundle when one is known, otherwise the app's registered name.
pub fn launch_command(
    target: ShortcutTarget,
    place_id: u64,
    creblox_bundle: Option<&Path>,
    roblox_bundle: Option<&Path>,
) -> Result<String, String> {
    match target {
        ShortcutTarget::Creblox => Ok(match creblox_bundle {
            Some(bundle) => format!("/usr/bin/open -a {}", shell_quote(&bundle.to_string_lossy())),
            None => "/usr/bin/open -a 'CREBLOX'".to_string(),
        }),
        ShortcutTarget::Roblox => Ok(match roblox_bundle {
            Some(bundle) => format!("/usr/bin/open -a {}", shell_quote(&bundle.to_string_lossy())),
            None => "/usr/bin/open -a 'Roblox'".to_string(),
        }),
        ShortcutTarget::Game => {
            if place_id == 0 {
                return Err("Enter a place ID for a game shortcut.".to_string());
            }
            Ok(format!(
                "/usr/bin/open {}",
                shell_quote(&format!(
                    "roblox://experiences/start?placeId={place_id}"
                ))
            ))
        }
    }
}

pub fn script_body(command: &str) -> String {
    format!("#!/bin/sh\n# Created by CREBLOX.\nexec {command}\n")
}

/// Refuses a destination inside any app bundle, so no signed bundle (Roblox included) is
/// ever touched. The folder itself must already exist.
pub fn validate_folder(folder: &Path) -> Result<(), String> {
    let canonical = folder.canonicalize().map_err(|_| {
        format!(
            "The folder {} does not exist. Choose an existing folder.",
            folder.display()
        )
    })?;
    if !canonical.is_dir() {
        return Err(format!("{} is not a folder.", canonical.display()));
    }
    for part in canonical.components() {
        if part
            .as_os_str()
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(".app")
        {
            return Err(
                "Choose a folder outside app bundles; shortcuts never change an app's files."
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// `Name.app`, or `Name 2.app` when that already exists. Never overwrites.
pub fn unique_destination(folder: &Path, name: &str, format: ShortcutFormat) -> PathBuf {
    let extension = format.extension();
    let mut candidate = folder.join(format!("{name}.{extension}"));
    let mut n = 2u32;
    while candidate.exists() && n < 1000 {
        candidate = folder.join(format!("{name} {n}.{extension}"));
        n += 1;
    }
    candidate
}

#[cfg(target_os = "macos")]
fn install_icon(icon: &Path, resources: &Path) -> Result<(), String> {
    let destination = resources.join("icon.icns");
    let extension = icon
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension == "icns" {
        std::fs::copy(icon, &destination)
            .map_err(|e| format!("Could not copy the icon: {e}"))?;
        return Ok(());
    }

    let tmp = std::env::temp_dir().join(format!(
        "creblox-shortcut-icon-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let iconset = tmp.join("icon.iconset");
    std::fs::create_dir_all(&iconset).map_err(|e| format!("Could not prepare the icon: {e}"))?;

    // The exact names and pixel sizes `iconutil` expects for a 1024px icns.
    let sizes = [
        (16u32, "icon_16x16.png"),
        (32, "icon_16x16@2x.png"),
        (32, "icon_32x32.png"),
        (64, "icon_32x32@2x.png"),
        (128, "icon_128x128.png"),
        (256, "icon_128x128@2x.png"),
        (256, "icon_256x256.png"),
        (512, "icon_256x256@2x.png"),
        (512, "icon_512x512.png"),
        (1024, "icon_512x512@2x.png"),
    ];
    for (px, file) in sizes {
        let output = iconset.join(file);
        let status = std::process::Command::new("/usr/bin/sips")
            .arg("-z")
            .arg(px.to_string())
            .arg(px.to_string())
            .arg(icon)
            .arg("--out")
            .arg(&output)
            .output()
            .map_err(|e| format!("Could not run sips: {e}"))?;
        if !status.status.success() {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err("That image could not be converted into an app icon.".to_string());
        }
    }
    let status = std::process::Command::new("/usr/bin/iconutil")
        .args(["-c", "icns"])
        .arg(&iconset)
        .arg("-o")
        .arg(&destination)
        .output()
        .map_err(|e| format!("Could not run iconutil: {e}"))?;
    let _ = std::fs::remove_dir_all(&tmp);
    if !status.status.success() {
        return Err("That image could not be converted into an app icon.".to_string());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn create_app(request: &ShortcutRequest, name: &str, destination: &Path, command: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let contents = destination.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    std::fs::create_dir_all(&macos).map_err(|e| format!("Could not create the shortcut: {e}"))?;
    std::fs::create_dir_all(&resources)
        .map_err(|e| format!("Could not create the shortcut: {e}"))?;

    let plist = info_plist(name, &bundle_id(name, request.target, request.place_id), "launcher");
    std::fs::write(contents.join("Info.plist"), plist)
        .map_err(|e| format!("Could not write Info.plist: {e}"))?;

    let launcher = macos.join("launcher");
    std::fs::write(&launcher, script_body(command))
        .map_err(|e| format!("Could not write the launcher: {e}"))?;
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("Could not make the launcher executable: {e}"))?;

    if let Some(icon) = request.icon.as_deref() {
        install_icon(icon, &resources)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn create_command_file(destination: &Path, command: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::write(destination, script_body(command))
        .map_err(|e| format!("Could not write the shortcut: {e}"))?;
    std::fs::set_permissions(destination, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("Could not make the shortcut executable: {e}"))?;
    Ok(())
}

/// Creates the shortcut and returns its path. A failure removes a half-written bundle.
#[cfg(target_os = "macos")]
pub fn create(request: &ShortcutRequest) -> Result<PathBuf, String> {
    let fallback = default_name(request.target, request.place_id);
    let name = sanitize_name(&request.name, &fallback)?;
    validate_folder(&request.folder)?;
    if request.target == ShortcutTarget::Game && request.place_id == 0 {
        return Err("Enter a place ID for a game shortcut.".to_string());
    }
    if let Some(icon) = request.icon.as_deref() {
        if !icon.is_file() {
            return Err(format!("The icon {} could not be read.", icon.display()));
        }
    }
    let command = launch_command(
        request.target,
        request.place_id,
        request.creblox_bundle.as_deref(),
        request.roblox_bundle.as_deref(),
    )?;
    let destination = unique_destination(&request.folder, &name, request.format);

    let result = match request.format {
        ShortcutFormat::App => create_app(request, &name, &destination, &command),
        ShortcutFormat::Command => create_command_file(&destination, &command),
    };
    match result {
        Ok(()) => Ok(destination),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&destination);
            let _ = std::fs::remove_file(&destination);
            Err(error)
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn create(_request: &ShortcutRequest) -> Result<PathBuf, String> {
    Err("Launcher shortcuts are available on macOS only.".to_string())
}

/// Native icon picker, run on a worker thread.
#[cfg(target_os = "macos")]
pub fn pick_icon() -> Option<String> {
    pick_path(
        "POSIX path of (choose file with prompt \"Choose an icon for the shortcut\" of type {\"public.image\", \"com.apple.icns\"})",
    )
}

#[cfg(not(target_os = "macos"))]
pub fn pick_icon() -> Option<String> {
    None
}

/// Native folder picker, run on a worker thread.
#[cfg(target_os = "macos")]
pub fn pick_folder() -> Option<String> {
    pick_path("POSIX path of (choose folder with prompt \"Choose where to save the shortcut\")")
}

#[cfg(not(target_os = "macos"))]
pub fn pick_folder() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn pick_path(script: &str) -> Option<String> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() { None } else { Some(path) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_reject_path_characters() {
        assert_eq!(sanitize_name("  My Game  ", "CREBLOX").unwrap(), "My Game");
        assert_eq!(sanitize_name("", "Roblox").unwrap(), "Roblox");
        assert!(sanitize_name("a/b", "x").is_err());
        assert!(sanitize_name("a:b", "x").is_err());
        assert!(sanitize_name(".", "x").is_err());
        assert!(sanitize_name(&"x".repeat(100), "x").unwrap().len() == 64);
    }

    #[test]
    fn shell_quoting_handles_spaces_and_quotes() {
        assert_eq!(shell_quote("/Applications/CREBLOX.app"), "'/Applications/CREBLOX.app'");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn finds_the_enclosing_app_bundle() {
        let app = enclosing_app(Path::new("/Applications/CREBLOX.app/Contents/MacOS/creblox"));
        assert_eq!(app.as_deref(), Some(Path::new("/Applications/CREBLOX.app")));
        assert!(enclosing_app(Path::new("/Applications/creblox")).is_none());
    }

    #[test]
    fn every_target_gets_a_real_command() {
        let creblox = launch_command(
            ShortcutTarget::Creblox,
            0,
            Some(Path::new("/Applications/CREBLOX.app")),
            None,
        )
        .unwrap();
        assert_eq!(creblox, "/usr/bin/open -a '/Applications/CREBLOX.app'");
        let game = launch_command(ShortcutTarget::Game, 1818, None, None).unwrap();
        assert_eq!(
            game,
            "/usr/bin/open 'roblox://experiences/start?placeId=1818'"
        );
        assert!(launch_command(ShortcutTarget::Game, 0, None, None).is_err());
    }

    #[test]
    fn plist_escapes_the_display_name() {
        let plist = info_plist("A&B <launcher>", "com.creblox.shortcut.abc", "launcher");
        assert!(plist.contains("A&amp;B &lt;launcher&gt;"));
        assert!(plist.contains("<string>10.15</string>"));
        assert!(plist.contains("<string>APPL</string>"));
        assert!(plist.contains("<string>launcher</string>"));
    }

    #[test]
    fn bundle_ids_differ_by_target() {
        let a = bundle_id("Game", ShortcutTarget::Creblox, 0);
        let b = bundle_id("Game", ShortcutTarget::Game, 1818);
        assert!(a.starts_with("com.creblox.shortcut."));
        assert_ne!(a, b);
    }
}
