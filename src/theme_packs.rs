//! Shareable theme packs.
//!
//! A pack stores the appearance subset of `Settings` — colours, background mode, glass, corner
//! roundness — and nothing else. Applying one cannot silently change accounts, performance,
//! FastFlags or overlay behaviour, and packs are plain JSON so they can be copied between
//! machines without shipping a binary.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

const FILE_NAME: &str = "theme-packs.json";
const MAX_NAME: usize = 64;
const MAX_PACKS: usize = 100;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemePack {
    pub dark: bool,
    /// `theme`, `solid` or `wallpaper`.
    pub bg_mode: String,
    pub bg_color: [u8; 3],
    #[serde(default)]
    pub bg_wallpaper: String,
    pub bg_overlay: f32,
    /// `auto`, `white`, `green` or `dark`.
    pub text_mode: String,
    pub borders_color: Option<[u8; 3]>,
    pub profile_color: Option<[u8; 3]>,
    pub friends_color: Option<[u8; 3]>,
    pub games_border_color: Option<[u8; 3]>,
    pub text_border_color: Option<[u8; 3]>,
    pub glass_edition: bool,
    pub glass_opacity: f32,
    pub glass_highlight: f32,
    pub corner_roundness: u8,
}

fn bg_mode_name(mode: crate::settings::BgMode) -> &'static str {
    match mode {
        crate::settings::BgMode::ThemeDefault => "theme",
        crate::settings::BgMode::SolidColor => "solid",
        crate::settings::BgMode::Wallpaper => "wallpaper",
    }
}

fn bg_mode_from(name: &str) -> crate::settings::BgMode {
    match name {
        "solid" => crate::settings::BgMode::SolidColor,
        "wallpaper" => crate::settings::BgMode::Wallpaper,
        _ => crate::settings::BgMode::ThemeDefault,
    }
}

fn text_mode_name(mode: crate::settings::TextColorMode) -> &'static str {
    match mode {
        crate::settings::TextColorMode::Auto => "auto",
        crate::settings::TextColorMode::White => "white",
        crate::settings::TextColorMode::Green => "green",
        crate::settings::TextColorMode::Dark => "dark",
    }
}

fn text_mode_from(name: &str) -> crate::settings::TextColorMode {
    match name {
        "white" => crate::settings::TextColorMode::White,
        "green" => crate::settings::TextColorMode::Green,
        "dark" => crate::settings::TextColorMode::Dark,
        _ => crate::settings::TextColorMode::Auto,
    }
}

impl ThemePack {
    pub fn from_settings(settings: &crate::settings::Settings) -> Self {
        Self {
            dark: settings.dark,
            bg_mode: bg_mode_name(settings.bg_mode).to_string(),
            bg_color: settings.bg_color,
            bg_wallpaper: settings.bg_wallpaper.clone(),
            bg_overlay: settings.bg_overlay,
            text_mode: text_mode_name(settings.text_mode).to_string(),
            borders_color: settings.borders_color,
            profile_color: settings.profile_color,
            friends_color: settings.friends_color,
            games_border_color: settings.games_border_color,
            text_border_color: settings.text_border_color,
            glass_edition: settings.glass_edition,
            glass_opacity: settings.glass_opacity,
            glass_highlight: settings.glass_highlight,
            corner_roundness: settings.corner_roundness,
        }
    }

    /// Apply only appearance fields. Everything else in `settings` is left untouched.
    pub fn apply_to(&self, settings: &mut crate::settings::Settings) {
        settings.dark = self.dark;
        settings.bg_mode = bg_mode_from(&self.bg_mode);
        settings.bg_color = self.bg_color;
        settings.bg_wallpaper = self.bg_wallpaper.clone();
        settings.bg_overlay = self.bg_overlay.clamp(0.0, 1.0);
        settings.text_mode = text_mode_from(&self.text_mode);
        settings.borders_color = self.borders_color;
        settings.profile_color = self.profile_color;
        settings.friends_color = self.friends_color;
        settings.games_border_color = self.games_border_color;
        settings.text_border_color = self.text_border_color;
        settings.glass_edition = self.glass_edition;
        settings.glass_opacity = self.glass_opacity.clamp(0.0, 1.0);
        settings.glass_highlight = self.glass_highlight.clamp(0.0, 1.0);
        settings.corner_roundness = self.corner_roundness.min(24);
    }
}

pub fn load_from(path: &Path) -> Vec<(String, ThemePack)> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let Some(packs) = value.get("packs").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut out: Vec<(String, ThemePack)> = packs
        .iter()
        .filter(|(name, _)| !name.trim().is_empty() && name.chars().count() <= MAX_NAME)
        .filter_map(|(name, pack)| {
            serde_json::from_value::<ThemePack>(pack.clone())
                .ok()
                .map(|pack| (name.clone(), pack))
        })
        .take(MAX_PACKS)
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn load_packs() -> Vec<(String, ThemePack)> {
    load_from(&crate::auth::data_dir().join(FILE_NAME))
}

pub fn save_to(path: &Path, name: &str, pack: &ThemePack) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the theme a name first.".to_string());
    }
    if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(format!("Theme names are limited to {MAX_NAME} clean characters."));
    }
    let mut packs = load_from(path);
    if !packs.iter().any(|(n, _)| n == name) && packs.len() >= MAX_PACKS {
        return Err(format!("Keep at most {MAX_PACKS} themes."));
    }
    packs.retain(|(n, _)| n != name);
    packs.push((name.to_string(), pack.clone()));
    write_packs(path, &packs)?;
    Ok(name.to_string())
}

pub fn save_current(name: &str, settings: &crate::settings::Settings) -> Result<String, String> {
    save_to(
        &crate::auth::data_dir().join(FILE_NAME),
        name,
        &ThemePack::from_settings(settings),
    )
}

pub fn delete_from(path: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    let mut packs = load_from(path);
    if !packs.iter().any(|(n, _)| n == name) {
        return Err(format!("No theme named {name}."));
    }
    packs.retain(|(n, _)| n != name);
    write_packs(path, &packs)
}

pub fn delete_pack(name: &str) -> Result<(), String> {
    delete_from(&crate::auth::data_dir().join(FILE_NAME), name)
}

fn write_packs(path: &Path, packs: &[(String, ThemePack)]) -> Result<(), String> {
    let object: serde_json::Map<String, serde_json::Value> = packs
        .iter()
        .map(|(name, pack)| {
            (
                name.clone(),
                serde_json::to_value(pack).unwrap_or(serde_json::Value::Null),
            )
        })
        .collect();
    let text = serde_json::to_string_pretty(&serde_json::json!({
        "schema": 1,
        "packs": object,
    }))
    .map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_round_trips_and_only_touches_appearance() {
        let mut settings = crate::settings::Settings::default();
        settings.dark = true;
        settings.bg_color = [1, 2, 3];
        settings.target_fps = Some(144);
        let pack = ThemePack::from_settings(&settings);
        let json = serde_json::to_string(&pack).unwrap();
        let decoded: ThemePack = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, pack);

        let mut target = crate::settings::Settings::default();
        target.target_fps = Some(60);
        decoded.apply_to(&mut target);
        assert_eq!(target.dark, true);
        assert_eq!(target.bg_color, [1, 2, 3]);
        assert_eq!(target.target_fps, Some(60));
    }
}
