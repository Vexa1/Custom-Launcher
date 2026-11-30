//! Named FastFlag profiles.
//!
//! A profile is a saved set of custom flags, not a second copy of the built-in toggles: the
//! built-ins already have one persisted representation in `fastflags.json`, and duplicating
//! them here would let the two copies disagree. Applying a profile replaces the custom map and
//! leaves the built-in renderer/lighting/quality choices alone.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const FILE_NAME: &str = "fastflag-profiles.json";
const MAX_NAME: usize = 64;
const MAX_PROFILES: usize = 100;

pub type FlagMap = BTreeMap<String, Value>;
pub type Profiles = BTreeMap<String, FlagMap>;

fn store_path() -> std::path::PathBuf {
    crate::auth::data_dir().join(FILE_NAME)
}

fn validate_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the profile a name first.".to_string());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!(
            "Profile names are limited to {MAX_NAME} characters."
        ));
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("Profile names cannot contain control characters.".to_string());
    }
    Ok(name.to_string())
}

/// Read the profile file. A missing, unreadable or malformed file is an empty store: a broken
/// profile file must never stop FastFlags from loading.
pub fn load_from(path: &Path) -> Profiles {
    let Ok(text) = fs::read_to_string(path) else {
        return Profiles::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Profiles::new();
    };
    let Some(profiles) = value.get("profiles").and_then(Value::as_object) else {
        return Profiles::new();
    };
    let mut out = Profiles::new();
    for (name, flags) in profiles {
        if out.len() >= MAX_PROFILES || validate_name(name).is_err() {
            continue;
        }
        let Some(flags) = flags.as_object() else {
            continue;
        };
        out.insert(
            name.clone(),
            flags.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        );
    }
    out
}

pub fn load_profiles() -> Profiles {
    load_from(&store_path())
}

/// Write the store with `name` replaced by `flags`.
pub fn save_to(path: &Path, name: &str, flags: &FlagMap) -> Result<String, String> {
    let name = validate_name(name)?;
    let mut profiles = load_from(path);
    if !profiles.contains_key(&name) && profiles.len() >= MAX_PROFILES {
        return Err(format!("Keep at most {MAX_PROFILES} profiles."));
    }
    profiles.insert(name.clone(), flags.clone());
    write_profiles(path, &profiles)?;
    Ok(name)
}

pub fn save_profile(name: &str, flags: &FlagMap) -> Result<String, String> {
    save_to(&store_path(), name, flags)
}

pub fn delete_from(path: &Path, name: &str) -> Result<(), String> {
    let name = validate_name(name)?;
    let mut profiles = load_from(path);
    if profiles.remove(&name).is_none() {
        return Err(format!("No profile named {name}."));
    }
    write_profiles(path, &profiles)
}

pub fn delete_profile(name: &str) -> Result<(), String> {
    delete_from(&store_path(), name)
}

fn write_profiles(path: &Path, profiles: &Profiles) -> Result<(), String> {
    let object: Map<String, Value> = profiles
        .iter()
        .map(|(name, flags)| {
            let flags: Map<String, Value> =
                flags.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            (name.clone(), Value::Object(flags))
        })
        .collect();
    let text = serde_json::to_string_pretty(&serde_json::json!({
        "schema": 1,
        "profiles": Value::Object(object),
    }))
    .map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, text).map_err(|e| e.to_string())
}

/// Case-insensitive key/value search. An empty query returns every flag.
pub fn filter<'a>(flags: &'a FlagMap, query: &str) -> Vec<(&'a String, &'a Value)> {
    let query = query.trim().to_ascii_lowercase();
    flags
        .iter()
        .filter(|(key, value)| {
            query.is_empty()
                || key.to_ascii_lowercase().contains(&query)
                || value.to_string().to_ascii_lowercase().contains(&query)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("creblox-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn round_trips_and_searches_profiles() {
        let path = temp("ffprofile");
        let _ = fs::remove_file(&path);
        let mut flags = FlagMap::new();
        flags.insert("FFlagExample".into(), json!(true));
        flags.insert("FIntQuality".into(), json!(7));
        assert_eq!(
            save_to(&path, " Competitive ", &flags).unwrap(),
            "Competitive"
        );
        let loaded = load_from(&path);
        assert_eq!(loaded.get("Competitive"), Some(&flags));
        assert_eq!(filter(&flags, "example").len(), 1);
        assert_eq!(filter(&flags, "7").len(), 1);
        assert_eq!(filter(&flags, "").len(), 2);
        delete_from(&path, "Competitive").unwrap();
        assert!(load_from(&path).is_empty());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn rejects_empty_and_control_names() {
        let path = temp("ffprofile-bad");
        assert!(save_to(&path, "   ", &FlagMap::new()).is_err());
        assert!(save_to(&path, "bad\nname", &FlagMap::new()).is_err());
        let _ = fs::remove_file(&path);
    }
}
