//! Bloxstrap/Fishstrap import: folder and file detection, the FastFlag-to-setting mapping,
//! merge counts, and the refusals. All files are local temp copies; no launcher is run.

use creblox_vm_tests::strap_import::scan;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "creblox-strap-{tag}-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_bloxstrap(root: &std::path::Path) {
    fs::create_dir_all(root.join("Modifications/ClientSettings")).unwrap();
    fs::write(
        root.join("Settings.json"),
        json!({
            "UseDiscordRichPresence": false,
            "Theme": "Dark",
            "Locale": "nil",
            "Channel": "Live"
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        root.join("Modifications/ClientSettings/ClientAppSettings.json"),
        json!({
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDebugDisplayFPS": true,
            "FIntDebugForceMSAASamples": 4,
            "DFIntDebugFRMQualityLevelOverride": 10,
            "FFlagKeepMe": true,
            "Nested": {"x": 1}
        })
        .to_string(),
    )
    .unwrap();
}

#[test]
fn reads_a_bloxstrap_folder() {
    let dir = temp_dir("bloxstrap");
    let root = dir.join("Bloxstrap");
    write_bloxstrap(&root);
    let plan = scan(&root).unwrap();
    assert_eq!(plan.source, "Bloxstrap");
    assert_eq!(plan.flags.len(), 1);
    assert_eq!(plan.flags.get("FFlagKeepMe"), Some(&Value::Bool(true)));
    assert_eq!(plan.target_fps, Some(240));
    assert_eq!(plan.show_fps, Some(true));
    assert_eq!(plan.msaa, Some(4));
    assert_eq!(plan.quality_level, Some(10));
    assert_eq!(plan.discord_rpc, Some(false));
    assert_eq!(plan.skipped_values, 1);
    assert_eq!(
        plan.skipped_settings,
        vec!["Channel".to_string(), "Locale".to_string(), "Theme".to_string()]
    );
    assert_eq!(plan.settings_count(), 5);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reads_a_fishstrap_folder_without_settings() {
    let dir = temp_dir("fishstrap");
    fs::create_dir_all(dir.join("ClientSettings")).unwrap();
    fs::write(
        dir.join("ClientSettings/ClientAppSettings.json"),
        json!({"FFlagOnlyFlags": true}).to_string(),
    )
    .unwrap();
    let plan = scan(&dir).unwrap();
    assert_eq!(plan.source, "Fishstrap");
    assert_eq!(plan.flags.len(), 1);
    assert_eq!(plan.discord_rpc, None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_settings_file_finds_its_sibling_flags() {
    let dir = temp_dir("settings-file");
    let root = dir.join("Bloxstrap");
    write_bloxstrap(&root);
    let plan = scan(&root.join("Settings.json")).unwrap();
    assert_eq!(plan.flags.len(), 1);
    assert!(plan.flags_path.is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_flags_file_finds_settings_up_the_tree() {
    let dir = temp_dir("flags-file");
    let root = dir.join("Bloxstrap");
    write_bloxstrap(&root);
    let flags = root.join("Modifications/ClientSettings/ClientAppSettings.json");
    let plan = scan(&flags).unwrap();
    assert_eq!(plan.discord_rpc, Some(false));
    assert!(plan.settings_path.is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn merge_moves_mapped_keys_out_of_the_custom_map() {
    let dir = temp_dir("merge");
    let root = dir.join("Bloxstrap");
    write_bloxstrap(&root);
    let plan = scan(&root).unwrap();

    let mut current = BTreeMap::new();
    current.insert("FFlagKeepMe".to_string(), Value::Bool(false));
    current.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::from(60));
    let counts = plan.merge_counts(&current);
    assert_eq!(counts.updated, 1);
    assert_eq!(counts.added, 0);

    for key in plan.mapped_keys() {
        current.remove(key);
    }
    for (key, value) in &plan.flags {
        current.insert(key.clone(), value.clone());
    }
    assert_eq!(current.get("FFlagKeepMe"), Some(&Value::Bool(true)));
    assert!(current.get("DFIntTaskSchedulerTargetFps").is_none());
    assert_eq!(plan.target_fps, Some(240));
    assert_eq!(plan.show_fps, Some(true));
    assert_eq!(plan.msaa, Some(4));
    assert_eq!(plan.quality_level, Some(10));
    assert_eq!(plan.discord_rpc, Some(false));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn bad_sources_are_rejected_with_a_reason() {
    let dir = temp_dir("bad");
    let empty = dir.join("Empty");
    fs::create_dir_all(&empty).unwrap();
    assert!(scan(&empty).unwrap_err().contains("No Settings.json"));

    let bad = dir.join("Bad");
    fs::create_dir_all(&bad).unwrap();
    fs::write(bad.join("Settings.json"), "{not json").unwrap();
    assert!(scan(&bad).unwrap_err().contains("not valid JSON"));

    let unsupported = dir.join("Settings.json");
    fs::write(&unsupported, json!({"Theme": "Dark"}).to_string()).unwrap();
    assert!(scan(&unsupported).unwrap_err().contains("No FastFlags"));

    let text = dir.join("notes.txt");
    fs::write(&text, "hello").unwrap();
    assert!(scan(&text).unwrap_err().contains("Choose Settings.json"));
    let _ = fs::remove_dir_all(&dir);
}
