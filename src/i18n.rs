//! Lightweight localization support for Stepoff with built-in languages and
//! optional user-provided TOML translation packs in `<config>/languages/`.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageOption {
    pub code: String,
    pub label: String,
    pub custom_path: Option<PathBuf>,
}

static ACTIVE_CODE: OnceLock<RwLock<String>> = OnceLock::new();
static CUSTOM_STRINGS: OnceLock<RwLock<BTreeMap<String, String>>> = OnceLock::new();

fn active_lock() -> &'static RwLock<String> {
    ACTIVE_CODE.get_or_init(|| RwLock::new("en".into()))
}

fn custom_lock() -> &'static RwLock<BTreeMap<String, String>> {
    CUSTOM_STRINGS.get_or_init(|| RwLock::new(BTreeMap::new()))
}

pub fn languages_dir() -> Result<PathBuf, String> {
    crate::persistence::config_path("languages")
}

/// Lists built-in languages plus any `<name>.toml` files placed in `<config>/languages/`.
pub fn available_languages() -> Vec<LanguageOption> {
    let mut list = vec![
        LanguageOption {
            code: "en".into(),
            label: "English (Default)".into(),
            custom_path: None,
        },
        LanguageOption {
            code: "nl".into(),
            label: "Nederlands (Dutch)".into(),
            custom_path: None,
        },
        LanguageOption {
            code: "de".into(),
            label: "Deutsch (German)".into(),
            custom_path: None,
        },
    ];
    if let Ok(dir) = languages_dir()
        && let Ok(entries) = fs::read_dir(dir)
    {
        let mut custom = Vec::new();
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "toml")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && !stem.is_empty()
                && !list.iter().any(|lang| lang.code.eq_ignore_ascii_case(stem))
            {
                let label = read_custom_name(&path).unwrap_or_else(|| format!("{stem} (Custom)"));
                custom.push(LanguageOption {
                    code: stem.to_owned(),
                    label,
                    custom_path: Some(path),
                });
            }
        }
        custom.sort_by_key(|a| a.label.to_lowercase());
        list.extend(custom);
    }
    list
}

fn read_custom_name(path: &PathBuf) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let map: BTreeMap<String, String> = toml::from_str(&raw).ok()?;
    map.get("_language_name").cloned()
}

pub fn set_language(code: &str) {
    let normalized = if code.trim().is_empty() {
        "en"
    } else {
        code.trim()
    };
    if let Ok(mut guard) = active_lock().write() {
        *guard = normalized.to_owned();
    }
    let mut loaded = BTreeMap::new();
    if let Ok(dir) = languages_dir() {
        let custom = dir.join(format!("{normalized}.toml"));
        if let Ok(raw) = fs::read_to_string(custom)
            && let Ok(map) = toml::from_str::<BTreeMap<String, String>>(&raw)
        {
            loaded = map;
        }
    }
    if let Ok(mut guard) = custom_lock().write() {
        *guard = loaded;
    }
}

pub fn current_code() -> String {
    active_lock()
        .read()
        .map(|guard| guard.clone())
        .unwrap_or_else(|_| "en".into())
}

pub fn label_for(code: &str) -> String {
    available_languages()
        .into_iter()
        .find(|lang| lang.code.eq_ignore_ascii_case(code))
        .map(|lang| lang.label)
        .unwrap_or_else(|| "English (Default)".into())
}

/// Translates a UI string key using custom overrides, then the active built-in
/// language, falling back to `english`.
pub fn tr<'a>(english: &'a str) -> std::borrow::Cow<'a, str> {
    if let Ok(custom) = custom_lock().read()
        && let Some(translated) = custom.get(english)
        && !translated.is_empty()
    {
        return std::borrow::Cow::Owned(translated.clone());
    }
    let code = current_code();
    let mapped = match code.as_str() {
        "nl" => dutch(english),
        "de" => german(english),
        _ => None,
    };
    match mapped {
        Some(value) => std::borrow::Cow::Borrowed(value),
        None => std::borrow::Cow::Borrowed(english),
    }
}

/// Writes an English translation template to `<config>/languages/template.toml`
/// for community translators.
pub fn export_template() -> Result<PathBuf, String> {
    let dir = languages_dir()?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join("template.toml");
    let mut map = BTreeMap::new();
    map.insert(
        "_language_name".to_owned(),
        "My Language (Custom)".to_owned(),
    );
    for &key in TRANSLATABLE_KEYS {
        map.insert(key.to_owned(), key.to_owned());
    }
    let rendered = toml::to_string_pretty(&map).map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(&path, rendered.as_bytes())
        .map_err(|error| error.to_string())?;
    Ok(path)
}

const TRANSLATABLE_KEYS: &[&str] = &[
    "Addons",
    "Addon Options",
    "Launcher Options",
    "Online",
    "External Apps",
    "Repositories",
    "Start Game",
    "Settings",
    "General",
    "Look & Feel",
    "Language",
    "Save",
    "Cancel",
    "Display language",
    "Close Stepoff on launch",
    "Auto-check repos on startup",
    "Check for Stepoff updates",
    "Start TeamSpeak with Arma",
    "Include MP missions",
    "Store passwords in OS keyring",
];

fn dutch(key: &str) -> Option<&'static str> {
    Some(match key {
        "Addons" => "Addons",
        "Addon Options" => "Addon-opties",
        "Launcher Options" => "Launcher-opties",
        "Online" => "Online",
        "External Apps" => "Externe apps",
        "Repositories" => "Repositories",
        "Start Game" => "Start spel",
        "Settings" => "Instellingen",
        "General" => "Algemeen",
        "Look & Feel" => "Uiterlijk",
        "Language" => "Taal",
        "Save" => "Opslaan",
        "Cancel" => "Annuleren",
        "Display language" => "Weergavetaal",
        "Close Stepoff on launch" => "Stepoff sluiten na starten",
        "Auto-check repos on startup" => "Repos controleren bij opstarten",
        "Check for Stepoff updates" => "Controleren op Stepoff-updates",
        "Start TeamSpeak with Arma" => "TeamSpeak starten met Arma",
        "Include MP missions" => "MP-missies tonen",
        "Store passwords in OS keyring" => "Wachtwoorden opslaan in systeemkluis",
        _ => return None,
    })
}

fn german(key: &str) -> Option<&'static str> {
    Some(match key {
        "Addons" => "Addons",
        "Addon Options" => "Addon-Optionen",
        "Launcher Options" => "Launcher-Optionen",
        "Online" => "Online",
        "External Apps" => "Externe Apps",
        "Repositories" => "Repositories",
        "Start Game" => "Spiel starten",
        "Settings" => "Einstellungen",
        "General" => "Allgemein",
        "Look & Feel" => "Aussehen",
        "Language" => "Sprache",
        "Save" => "Speichern",
        "Cancel" => "Abbrechen",
        "Display language" => "Anzeigesprache",
        "Close Stepoff on launch" => "Stepoff beim Start schließen",
        "Auto-check repos on startup" => "Repos beim Start prüfen",
        "Check for Stepoff updates" => "Nach Stepoff-Updates suchen",
        "Start TeamSpeak with Arma" => "TeamSpeak mit Arma starten",
        "Include MP missions" => "MP-Missionen einbeziehen",
        "Store passwords in OS keyring" => "Passwörter im System-Schlüsselbund speichern",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_builtin_languages_and_falls_back_to_english() {
        set_language("nl");
        assert_eq!(tr("Settings"), "Instellingen");
        assert_eq!(tr("Untranslated string"), "Untranslated string");

        set_language("de");
        assert_eq!(tr("Settings"), "Einstellungen");

        set_language("en");
        assert_eq!(tr("Settings"), "Settings");
    }
}
