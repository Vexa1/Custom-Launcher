//! Small string catalog and locale selector.
//!
//! This is deliberately a framework, not a machine-translated copy of every sentence: the
//! settings rail and the Extras headings are translated, and every other key falls back to
//! English. Adding a language means adding rows here, never changing navigation or settings
//! behaviour. The locale is a BCP-47-ish tag stored in settings; unknown tags fall back to `en`.

pub const LOCALES: [(&str, &str); 5] = [
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("pt-BR", "Português (Brasil)"),
];

const SECTION_KEYS: [&str; 11] = [
    "nav.accounts",
    "nav.appearance",
    "nav.performance",
    "nav.overlay",
    "nav.fastflags",
    "nav.tray",
    "nav.discord",
    "nav.updates",
    "nav.logs",
    "nav.extras",
    "nav.assets",
];

/// Canonical tag for a stored value. `es-MX` and `es` both select Spanish, for example.
pub fn normalize(tag: &str) -> &'static str {
    let lower = tag.trim().to_ascii_lowercase();
    if lower.starts_with("es") {
        "es"
    } else if lower.starts_with("fr") {
        "fr"
    } else if lower.starts_with("de") {
        "de"
    } else if lower.starts_with("pt") {
        "pt-BR"
    } else {
        "en"
    }
}

pub fn section(locale: &str, index: usize) -> &'static str {
    SECTION_KEYS
        .get(index)
        .map(|key| t(locale, key))
        .unwrap_or("")
}

/// Look up a key, falling back to English and then to the key itself.
pub fn t(locale: &str, key: &str) -> &'static str {
    let locale = normalize(locale);
    match (locale, key) {
        ("es", "settings.title") => "Configuración",
        ("es", "nav.accounts") => "Cuentas",
        ("es", "nav.appearance") => "Apariencia",
        ("es", "nav.performance") => "Rendimiento",
        ("es", "nav.assets") => "Recursos",
        ("es", "nav.overlay") => "Superposición",
        ("es", "nav.tray") => "Bandeja",
        ("es", "nav.updates") => "Actualizaciones",
        ("es", "nav.logs") => "Registros",
        ("es", "extras.keystrokes") => "Superposición de teclas",
        ("es", "extras.profiles") => "Perfiles de FastFlags",
        ("es", "extras.themes") => "Paquetes de temas",
        ("es", "extras.crashes") => "Informes de fallos",
        ("fr", "settings.title") => "Paramètres",
        ("fr", "nav.accounts") => "Comptes",
        ("fr", "nav.appearance") => "Apparence",
        ("fr", "nav.performance") => "Performances",
        ("fr", "nav.overlay") => "Superposition",
        ("fr", "nav.tray") => "Barre de menus",
        ("fr", "nav.updates") => "Mises à jour",
        ("fr", "nav.logs") => "Journaux",
        ("fr", "extras.keystrokes") => "Superposition des touches",
        ("fr", "extras.profiles") => "Profils FastFlags",
        ("fr", "extras.themes") => "Thèmes",
        ("fr", "extras.crashes") => "Rapports de plantage",
        ("de", "settings.title") => "Einstellungen",
        ("de", "nav.accounts") => "Konten",
        ("de", "nav.appearance") => "Aussehen",
        ("de", "nav.performance") => "Leistung",
        ("de", "nav.overlay") => "Overlay",
        ("de", "nav.tray") => "Infobereich",
        ("de", "nav.updates") => "Updates",
        ("de", "nav.logs") => "Protokolle",
        ("de", "extras.keystrokes") => "Tastenanzeige",
        ("de", "extras.profiles") => "FastFlag-Profile",
        ("de", "extras.themes") => "Design-Pakete",
        ("de", "extras.crashes") => "Absturzberichte",
        ("pt-BR", "settings.title") => "Configurações",
        ("pt-BR", "nav.accounts") => "Contas",
        ("pt-BR", "nav.appearance") => "Aparência",
        ("pt-BR", "nav.performance") => "Desempenho",
        ("pt-BR", "nav.overlay") => "Sobreposição",
        ("pt-BR", "nav.tray") => "Bandeja",
        ("pt-BR", "nav.updates") => "Atualizações",
        ("pt-BR", "nav.logs") => "Registros",
        ("pt-BR", "extras.keystrokes") => "Sobreposição de teclas",
        ("pt-BR", "extras.profiles") => "Perfis de FastFlags",
        ("pt-BR", "extras.themes") => "Pacotes de temas",
        ("pt-BR", "extras.crashes") => "Relatórios de falha",
        _ => english(key),
    }
}

fn english(key: &str) -> &'static str {
    match key {
        "settings.title" => "Settings",
        "nav.accounts" => "Accounts",
        "nav.appearance" => "Appearance",
        "nav.performance" => "Performance",
        "nav.overlay" => "Overlay",
        "nav.fastflags" => "FastFlags",
        "nav.tray" => "Tray",
        "nav.discord" => "Discord",
        "nav.updates" => "Updates",
        "nav.logs" => "Logs",
        "nav.extras" => "Extras",
        "nav.assets" => "Assets",
        "extras.keystrokes" => "Keystroke overlay",
        "extras.profiles" => "FastFlag profiles",
        "extras.themes" => "Theme packs",
        "extras.crashes" => "Crash reports",
        "extras.news" => "News",
        _ => "Unknown text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_and_falls_back() {
        assert_eq!(normalize("es-MX"), "es");
        assert_eq!(t("de", "settings.title"), "Einstellungen");
        assert_eq!(t("en", "settings.title"), "Settings");
        assert_eq!(t("xx", "settings.title"), "Settings");
        assert_eq!(section("fr", 1), "Apparence");
    }
}
