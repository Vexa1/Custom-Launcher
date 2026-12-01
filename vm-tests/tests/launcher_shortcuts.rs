//! Launcher shortcuts: the pure builders that decide names, destinations, plists and scripts.
//! Creating the bundle itself runs `sips`/`iconutil`, so it is only compiled on macOS.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};
use creblox_vm_tests::launcher_shortcuts::{
    ShortcutFormat, ShortcutTarget, bundle_id, default_name, enclosing_app, info_plist,
    launch_command, sanitize_name, script_body, shell_quote, unique_destination, validate_folder,
};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "creblox-launcher-test-{tag}-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn destination_never_overwrites() {
    let dir = temp_dir("unique");
    fs::write(dir.join("Game.app"), b"existing").unwrap();
    let second = unique_destination(&dir, "Game", ShortcutFormat::App);
    assert_eq!(second, dir.join("Game 2.app"));
    let command = unique_destination(&dir, "Game", ShortcutFormat::Command);
    assert_eq!(command, dir.join("Game.command"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn folder_inside_an_app_bundle_is_refused() {
    let dir = temp_dir("bundle");
    let inside = dir.join("Roblox.app").join("Contents").join("Resources");
    fs::create_dir_all(&inside).unwrap();
    let error = validate_folder(&inside).unwrap_err();
    assert!(error.contains("app bundles"), "{error}");
    fs::create_dir_all(dir.join("Shortcuts")).unwrap();
    assert!(validate_folder(&dir.join("Shortcuts")).is_ok());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn script_runs_exactly_one_quoted_command() {
    let body = script_body("/usr/bin/open -a '/Applications/CREBLOX.app'");
    assert!(body.starts_with("#!/bin/sh\n"));
    assert!(body.contains("exec /usr/bin/open -a '/Applications/CREBLOX.app'\n"));
    assert_eq!(shell_quote("Sam's Game.app"), "'Sam'\\''s Game.app'");
}

#[test]
fn plist_carries_the_custom_name_and_icon() {
    let plist = info_plist("My Game", "com.creblox.shortcut.123", "launcher");
    assert!(plist.contains("<string>My Game</string>"));
    assert!(plist.contains("<string>com.creblox.shortcut.123</string>"));
    assert!(plist.contains("<string>icon.icns</string>"));
    assert!(plist.contains("<string>10.15</string>"));
}

#[test]
fn every_target_resolves_to_a_command() {
    assert_eq!(
        launch_command(ShortcutTarget::Roblox, 0, None, None).unwrap(),
        "/usr/bin/open -a 'Roblox'"
    );
    assert_eq!(
        launch_command(ShortcutTarget::Creblox, 0, None, None).unwrap(),
        "/usr/bin/open -a 'CREBLOX'"
    );
    assert_eq!(
        launch_command(ShortcutTarget::Game, 1818, None, None).unwrap(),
        "/usr/bin/open 'roblox://experiences/start?placeId=1818'"
    );
    assert!(launch_command(ShortcutTarget::Game, 0, None, None).is_err());
}

#[test]
fn names_are_safe_for_finder() {
    assert_eq!(sanitize_name("  My Game  ", "CREBLOX").unwrap(), "My Game");
    assert_eq!(sanitize_name("", "Roblox").unwrap(), "Roblox");
    assert!(sanitize_name("a/b", "x").is_err());
    assert!(sanitize_name("a:b", "x").is_err());
    assert!(sanitize_name("..", "x").is_err());
}

#[test]
fn app_bundles_and_ids_are_stable() {
    let dir = temp_dir("app");
    let icon = dir.join("icon.png");
    fs::write(&icon, b"not an image").unwrap();
    assert_eq!(
        enclosing_app(&dir.join("CREBLOX.app").join("Contents").join("MacOS").join("creblox")),
        Some(dir.join("CREBLOX.app"))
    );
    assert_eq!(
        bundle_id("CREBLOX", ShortcutTarget::Creblox, 0),
        bundle_id("CREBLOX", ShortcutTarget::Creblox, 0)
    );
    assert_ne!(
        bundle_id("Game", ShortcutTarget::Game, 1),
        bundle_id("Game", ShortcutTarget::Game, 2)
    );
    assert_eq!(default_name(ShortcutTarget::Game, 1818), "Roblox game 1818");
    let _ = fs::remove_dir_all(&dir);
}
