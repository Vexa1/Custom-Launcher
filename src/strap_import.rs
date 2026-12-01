//! Import Bloxstrap or Fishstrap settings from a copied data folder or JSON file.
//!
//! Bloxstrap and Fishstrap keep their FastFlags in
//! `Modifications/ClientSettings/ClientAppSettings.json` and their toggles in `Settings.json`.
//! This module only reads those files. It never writes them and never writes into Roblox.app;
//! the imported values are merged into CREBLOX's own config, and the macOS sync used here stops
//! at the user preferences file.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A settings file larger than this is not a launcher config; refuse it instead of buffering it.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// A practical ceiling for a hand-maintained flag file.
pub const MAX_FLAGS: usize = 4096;

/// Bloxstrap/Fishstrap settings that have no CREBLOX equivalent and are deliberately not
/// imported. Listing them in the preview is better than silently ignoring them.
const SKIPPED_SETTINGS: [&str; 15] = [
    "AllowCookieAccess",
    "BootstrapperIcon",
    "BootstrapperStyle",
    "Channel",
    "CleanerOptions",
    "CustomIntegrations",
    "DistributorType",
    "Locale",
    "RobloxDomain",
    "RobloxIcon",
    "RobloxTheme",
    "RobloxTitle",
    "SelectedCustomTheme",
    "Theme",
    "WebEnvironment",
];

#[derive(Clone, Debug, Default)]
pub struct StrapPlan {
    pub source: String,
    pub settings_path: Option<PathBuf>,
    pub flags_path: Option<PathBuf>,
    /// Flags that stay custom flags in CREBLOX.
    pub flags: BTreeMap<String, Value>,
    pub target_fps: Option<u32>,
    pub show_fps: Option<bool>,
    pub msaa: Option<u8>,
    pub quality_level: Option<u8>,
    pub discord_rpc: Option<bool>,
    /// Flag values that were not scalar (nested objects/arrays) and cannot be applied.
    pub skipped_values: usize,
    pub skipped_settings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeCounts {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
}

impl StrapPlan {
    pub fn settings_count(&self) -> usize {
        [
            self.target_fps.is_some(),
            self.show_fps.is_some(),
            self.msaa.is_some(),
            self.quality_level.is_some(),
            self.discord_rpc.is_some(),
        ]
        .into_iter()
        .filter(|set| *set)
        .count()
    }

    /// The flag keys that became native settings. Passing these to the sync removes any stale
    /// custom copy so the native control is the only owner.
    pub fn mapped_keys(&self) -> Vec<&'static str> {
        let mut keys = Vec::new();
        if self.target_fps.is_some() {
            keys.push("DFIntTaskSchedulerTargetFps");
        }
        if self.show_fps.is_some() {
            keys.push("FFlagDebugDisplayFPS");
        }
        if self.msaa.is_some() {
            keys.push("FIntDebugForceMSAASamples");
        }
        if self.quality_level.is_some() {
            keys.push("DFIntDebugFRMQualityLevelOverride");
        }
        keys
    }

    pub fn merge_counts(&self, current: &BTreeMap<String, Value>) -> MergeCounts {
        let mut counts = MergeCounts::default();
        for (key, value) in &self.flags {
            match current.get(key) {
                None => counts.added += 1,
                Some(existing) if existing == value => counts.unchanged += 1,
                Some(_) => counts.updated += 1,
            }
        }
        counts
    }

}

fn source_label(path: &Path) -> String {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.contains("fishstrap") {
        "Fishstrap".to_string()
    } else if lower.contains("bloxstrap") {
        "Bloxstrap".to_string()
    } else {
        "Bloxstrap/Fishstrap".to_string()
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "{} is larger than 8 MB; refusing to read it.",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not valid JSON: {e}", path.display()))
}

fn flag_file_candidates(root: &Path) -> [PathBuf; 3] {
    [
        root.join("Modifications")
            .join("ClientSettings")
            .join("ClientAppSettings.json"),
        root.join("ClientSettings").join("ClientAppSettings.json"),
        root.join("ClientAppSettings.json"),
    ]
}

fn locate(path: &Path) -> Result<(Option<PathBuf>, Option<PathBuf>, String), String> {
    let source = source_label(path);
    if path.is_dir() {
        let settings = ["Settings.json", "settings.json"]
            .into_iter()
            .map(|name| path.join(name))
            .find(|candidate| candidate.is_file());
        let flags = flag_file_candidates(path)
            .into_iter()
            .find(|candidate| candidate.is_file());
        if settings.is_none() && flags.is_none() {
            return Err(format!(
                "No Settings.json or ClientAppSettings.json in {}. Choose the Bloxstrap or Fishstrap data folder.",
                path.display()
            ));
        }
        return Ok((settings, flags, source));
    }
    if path.is_file() {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name == "settings.json" {
            let root = path.parent().unwrap_or_else(|| Path::new(""));
            let flags = flag_file_candidates(root)
                .into_iter()
                .find(|candidate| candidate.is_file());
            return Ok((Some(path.to_path_buf()), flags, source));
        }
        if name == "clientappsettings.json" {
            let settings = path
                .ancestors()
                .skip(1)
                .take(4)
                .map(|dir| dir.join("Settings.json"))
                .find(|candidate| candidate.is_file());
            return Ok((settings, Some(path.to_path_buf()), source));
        }
        return Err(
            "Choose Settings.json, ClientAppSettings.json, or the Bloxstrap/Fishstrap folder."
                .to_string(),
        );
    }
    Err(format!("{} does not exist.", path.display()))
}

fn parse_flags(values: &Map<String, Value>, plan: &mut StrapPlan) -> Result<(), String> {
    for (raw_key, value) in values {
        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }
        if !(value.is_boolean() || value.is_number() || value.is_string() || value.is_null()) {
            plan.skipped_values += 1;
            continue;
        }
        if plan.flags.len() >= MAX_FLAGS {
            return Err(format!(
                "That folder has more than {MAX_FLAGS} FastFlags; narrow it down first."
            ));
        }
        if key == "DFIntTaskSchedulerTargetFps" {
            if let Some(n) = value.as_u64() {
                if (1..=1000).contains(&n) {
                    plan.target_fps = Some(n as u32);
                    continue;
                }
            }
        } else if key == "FFlagDebugDisplayFPS" {
            if let Some(show) = value.as_bool() {
                plan.show_fps = Some(show);
                continue;
            }
        } else if key == "FIntDebugForceMSAASamples" {
            if let Some(n) = value.as_u64() {
                if matches!(n, 1 | 2 | 4 | 8) {
                    plan.msaa = Some(n as u8);
                    continue;
                }
            }
        } else if key == "DFIntDebugFRMQualityLevelOverride" {
            if let Some(n) = value.as_u64() {
                if (1..=21).contains(&n) {
                    plan.quality_level = Some(n as u8);
                    continue;
                }
            }
        }
        plan.flags.insert(key.to_string(), value.clone());
    }
    Ok(())
}

/// Reads a Bloxstrap/Fishstrap data folder, `Settings.json`, or `ClientAppSettings.json`.
pub fn scan(path: &Path) -> Result<StrapPlan, String> {
    let (settings_path, flags_path, source) = locate(path)?;
    let mut plan = StrapPlan {
        source,
        settings_path: settings_path.clone(),
        flags_path: flags_path.clone(),
        ..Default::default()
    };
    let mut values: Map<String, Value> = Map::new();

    if let Some(file) = settings_path.as_deref() {
        let value = read_json(file)?;
        let obj = value.as_object().ok_or_else(|| {
            format!("{} is not a JSON object.", file.display())
        })?;
        if let Some(Value::Bool(enabled)) = obj.get("UseDiscordRichPresence") {
            plan.discord_rpc = Some(*enabled);
        }
        for key in SKIPPED_SETTINGS {
            if obj.contains_key(key) {
                plan.skipped_settings.push(key.to_string());
            }
        }
        // A few exported configs inline the flags instead of using the Modifications folder.
        for key in ["FastFlags", "ClientSettings"] {
            if let Some(Value::Object(embedded)) = obj.get(key) {
                for (name, value) in embedded {
                    values.insert(name.clone(), value.clone());
                }
            }
        }
    }

    if let Some(file) = flags_path.as_deref() {
        let value = read_json(file)?;
        let obj = value.as_object().ok_or_else(|| {
            format!("{} is not a JSON object.", file.display())
        })?;
        for (name, value) in obj {
            values.insert(name.clone(), value.clone());
        }
    }

    if values.is_empty() && plan.discord_rpc.is_none() {
        return Err(
            "No FastFlags or supported settings were found in that Bloxstrap/Fishstrap folder."
                .to_string(),
        );
    }
    parse_flags(&values, &mut plan)?;
    plan.skipped_settings.sort();
    plan.skipped_settings.dedup();
    Ok(plan)
}

#[cfg(target_os = "macos")]
pub fn pick_folder() -> Option<String> {
    pick_path("POSIX path of (choose folder with prompt \"Choose the Bloxstrap or Fishstrap data folder\")")
}

#[cfg(not(target_os = "macos"))]
pub fn pick_folder() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
pub fn pick_file() -> Option<String> {
    pick_path("POSIX path of (choose file with prompt \"Choose Settings.json or ClientAppSettings.json\" of type {\"public.json\"})")
}

#[cfg(not(target_os = "macos"))]
pub fn pick_file() -> Option<String> {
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

    fn plan_with(values: Value) -> StrapPlan {
        let mut plan = StrapPlan::default();
        parse_flags(values.as_object().unwrap(), &mut plan).unwrap();
        plan
    }

    #[test]
    fn mapped_keys_leave_the_custom_map() {
        let plan = plan_with(serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDebugDisplayFPS": true,
            "FIntDebugForceMSAASamples": 4,
            "DFIntDebugFRMQualityLevelOverride": 10,
            "FFlagKeepMe": true
        }));
        assert_eq!(plan.target_fps, Some(240));
        assert_eq!(plan.show_fps, Some(true));
        assert_eq!(plan.msaa, Some(4));
        assert_eq!(plan.quality_level, Some(10));
        assert_eq!(plan.flags.len(), 1);
        assert!(plan.flags.contains_key("FFlagKeepMe"));
        assert_eq!(plan.mapped_keys().len(), 4);
    }

    #[test]
    fn invalid_mapped_values_stay_custom_flags() {
        let plan = plan_with(serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 0,
            "FIntDebugForceMSAASamples": 3,
            "DFIntDebugFRMQualityLevelOverride": 99,
            "FFlagDebugDisplayFPS": "yes"
        }));
        assert!(plan.target_fps.is_none());
        assert!(plan.msaa.is_none());
        assert!(plan.quality_level.is_none());
        assert_eq!(plan.flags.len(), 4);
    }

    #[test]
    fn nested_values_are_counted_not_imported() {
        let plan = plan_with(serde_json::json!({
            "FFlagGood": true,
            "Nested": {"nope": 1},
            "List": [1, 2]
        }));
        assert_eq!(plan.flags.len(), 1);
        assert_eq!(plan.skipped_values, 2);
    }

    #[test]
    fn merge_counts_distinguish_added_updated_and_unchanged() {
        let plan = plan_with(serde_json::json!({
            "A": true,
            "B": 2,
            "C": "three"
        }));
        let mut current = BTreeMap::new();
        current.insert("B".to_string(), Value::from(1));
        current.insert("C".to_string(), Value::String("three".to_string()));
        let counts = plan.merge_counts(&current);
        assert_eq!(counts.added, 1);
        assert_eq!(counts.updated, 1);
        assert_eq!(counts.unchanged, 1);
    }

    #[test]
    fn mapped_keys_are_removed_before_the_merge() {
        let plan = plan_with(serde_json::json!({
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagKeepMe": true
        }));
        let mut current = BTreeMap::new();
        current.insert("DFIntTaskSchedulerTargetFps".to_string(), Value::from(60));
        current.insert("FFlagOutdated".to_string(), Value::Bool(true));
        for key in plan.mapped_keys() {
            current.remove(key);
        }
        for (key, value) in &plan.flags {
            current.insert(key.clone(), value.clone());
        }
        assert!(current.get("DFIntTaskSchedulerTargetFps").is_none());
        assert_eq!(current.get("FFlagKeepMe"), Some(&Value::Bool(true)));
        assert_eq!(current.get("FFlagOutdated"), Some(&Value::Bool(true)));
    }
}
