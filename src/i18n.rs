//! Localization support for Stepoff with all 16 major Arma 3 community
//! languages plus optional user-provided TOML translation packs in
//! `<config>/languages/`.

mod langs_eu;
mod langs_global;

use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageOption {
    pub code: String,
    /// Native display name shown on the flag card (e.g. `Nederlands`, `简体中文`).
    pub native_name: String,
    /// English name shown as subtitle / tooltip (e.g. `Dutch`, `Chinese (Simplified)`).
    pub english_name: String,
    pub custom_path: Option<PathBuf>,
}

impl LanguageOption {
    pub fn label(&self) -> String {
        if self.code == "en" {
            "English (Default)".into()
        } else if self.native_name == self.english_name {
            self.native_name.clone()
        } else {
            format!("{} ({})", self.native_name, self.english_name)
        }
    }
}

static ACTIVE_CODE: OnceLock<RwLock<String>> = OnceLock::new();
static CUSTOM_STRINGS: OnceLock<RwLock<BTreeMap<String, String>>> = OnceLock::new();
/// Fast-path flag: true when English is active and no custom overrides exist.
static FAST_ENGLISH: AtomicBool = AtomicBool::new(true);

fn active_lock() -> &'static RwLock<String> {
    ACTIVE_CODE.get_or_init(|| RwLock::new("en".into()))
}

fn custom_lock() -> &'static RwLock<BTreeMap<String, String>> {
    CUSTOM_STRINGS.get_or_init(|| RwLock::new(BTreeMap::new()))
}

pub fn languages_dir() -> Result<PathBuf, String> {
    crate::persistence::config_path("languages")
}

/// Returns true if `code` uses a CJK script (Chinese, Japanese, Korean).
pub fn is_cjk(code: &str) -> bool {
    matches!(code, "zh-CN" | "zh-TW" | "ja" | "ko")
}

/// Lists all 16 built-in languages plus any `<name>.toml` files placed in
/// `<config>/languages/`.
pub fn available_languages() -> Vec<LanguageOption> {
    let builtin: &[(&str, &str, &str)] = &[
        ("en", "English", "Default"),
        ("nl", "Nederlands", "Dutch"),
        ("de", "Deutsch", "German"),
        ("fr", "Français", "French"),
        ("es", "Español", "Spanish"),
        ("pl", "Polski", "Polish"),
        ("ru", "Русский", "Russian"),
        ("cs", "Čeština", "Czech"),
        ("pt-BR", "Português", "Brazilian"),
        ("it", "Italiano", "Italian"),
        ("tr", "Türkçe", "Turkish"),
        ("uk", "Українська", "Ukrainian"),
        ("zh-CN", "简体中文", "Chinese (Simp.)"),
        ("zh-TW", "繁體中文", "Chinese (Trad.)"),
        ("ja", "日本語", "Japanese"),
        ("ko", "한국어", "Korean"),
    ];
    let mut list: Vec<LanguageOption> = builtin
        .iter()
        .map(|&(code, native, english)| LanguageOption {
            code: code.into(),
            native_name: native.into(),
            english_name: english.into(),
            custom_path: None,
        })
        .collect();

    if let Ok(dir) = languages_dir()
        && let Ok(entries) = fs::read_dir(dir)
    {
        let mut custom = Vec::new();
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "toml")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && !stem.is_empty()
                && !stem.eq_ignore_ascii_case("template")
                && !list.iter().any(|lang| lang.code.eq_ignore_ascii_case(stem))
            {
                let native = read_custom_name(&path).unwrap_or_else(|| stem.to_owned());
                custom.push(LanguageOption {
                    code: stem.to_owned(),
                    native_name: native,
                    english_name: "Custom".into(),
                    custom_path: Some(path),
                });
            }
        }
        custom.sort_by_key(|a| a.native_name.to_lowercase());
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
    let is_fast_en = normalized.eq_ignore_ascii_case("en") && loaded.is_empty();
    if let Ok(mut guard) = custom_lock().write() {
        *guard = loaded;
    }
    FAST_ENGLISH.store(is_fast_en, Ordering::Release);
}

pub fn current_code() -> String {
    active_lock()
        .read()
        .map(|guard| guard.clone())
        .unwrap_or_else(|_| "en".into())
}

/// Translates a UI string key using custom overrides, then the active built-in
/// language, falling back to `english`. Zero-cost when English is active.
pub fn tr<'a>(english: &'a str) -> Cow<'a, str> {
    if FAST_ENGLISH.load(Ordering::Acquire) || english.is_empty() {
        return Cow::Borrowed(english);
    }
    if let Ok(custom) = custom_lock().read()
        && let Some(translated) = custom.get(english)
        && !translated.is_empty()
    {
        return Cow::Owned(translated.clone());
    }
    let code = current_code();
    let mapped = langs_eu::lookup(&code, english).or_else(|| langs_global::lookup(&code, english));
    match mapped {
        Some(value) => Cow::Borrowed(value),
        None => Cow::Borrowed(english),
    }
}

/// Writes an English translation template to `<config>/languages/template.toml`
/// for community translators.
pub fn export_template() -> Result<PathBuf, String> {
    let dir = languages_dir()?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join("template.toml");
    let mut map = BTreeMap::new();
    map.insert("_language_name".to_owned(), "My Language".to_owned());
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
    "Tools",
    "Settings",
    "Help",
    "Start Game",
    "Starting…",
    "Checking…",
    "Launcher Profile",
    "Launch Target",
    "Game Version",
    "Main menu",
    "Manage profiles…",
    "No conflicts",
    "Missing CBA_A3 dependency",
    "Open Arma 3 folder",
    "Open settings folder",
    "Rescan addons",
    "Import from Arma3Sync",
    "RPT Log Viewer",
    "Custom External Apps",
    "Import Steam Collection…",
    "Export Unit Bundle (.stepoff)…",
    "Import Unit Bundle (.stepoff)…",
    "Backup Config…",
    "Restore Config…",
    "Save",
    "Cancel",
    "Close",
    "Hide",
    "Add",
    "Edit",
    "Delete",
    "Remove",
    "Browse",
    "Launch",
    "Launch Anyway",
    "Use",
    "In use",
    "Refresh",
    "Reset",
    "Skip",
    "Import",
    "Export",
    "Open folder",
    "Open in Steam",
    "Steam Client",
    "Available Addons",
    "Addon Groups",
    "Tree View",
    "List View",
    "New Group",
    "Modsets",
    "Import HTML",
    "Export HTML",
    "Name",
    "Source",
    "Size",
    "Status",
    "Local",
    "Synced",
    "Update",
    "Not checked",
    "Not in repo",
    "Active",
    "ADDON SEARCH DIRECTORIES",
    "ADDON PRIORITY ORDER",
    "Add Folder",
    "Use Steam Workshop",
    "Move Up",
    "Move Down",
    "Move to Top",
    "EXECUTABLE & STARTUP PARAMETERS",
    "PERFORMANCE & COMMAND LINE",
    "Arma 3 Executable Location",
    "Use Steam's",
    "RUN PARAMETERS",
    "Fullscreen",
    "Borderless Window",
    "Windowed Mode",
    "No Splash Screen",
    "Skip Intro",
    "Default World Empty",
    "Enable Hyper-Threading",
    "Use Huge Pages",
    "Show Script Errors",
    "No Pause",
    "No Logs",
    "Check Signatures",
    "Additional Parameters",
    "Command Preview",
    "Copy",
    "Changes are saved automatically and used at the next launch.",
    "Changes apply when you click Save.",
    "Favorite Servers",
    "Refresh Ping",
    "Add Server",
    "Direct Connect",
    "Connect & Launch",
    "Set as Target",
    "Active Target",
    "Copy Address",
    "Check Mods",
    "Match Mods",
    "Match Server Mods",
    "Join TS3",
    "SERVER NAME",
    "IP ADDRESS",
    "PORT",
    "STATUS",
    "PING",
    "PLAYERS",
    "ACCESS",
    "LAUNCH TARGET",
    "Offline",
    "OFFLINE",
    "CHECKING…",
    "Open",
    "Pass",
    "NO SERVER SELECTED",
    "No servers yet",
    "All Repositories",
    "Check All",
    "Add Repo",
    "Limits",
    "Check for Updates",
    "View Changes",
    "SYNC ACTIVITY & QUEUE",
    "WORKING",
    "QUEUED",
    "ERROR",
    "UPDATE AVAILABLE",
    "SYNCED",
    "NOT CHECKED",
    "Pause",
    "Resume",
    "Stop",
    "Check Again",
    "RPT Logs",
    "Custom Apps",
    "Support Bundle",
    "Install TeamSpeak",
    "Start TeamSpeak",
    "TeamSpeak Running",
    "Reinstall",
    "Start TeamSpeak with Arma",
    "Arma 3 RPT Log Viewer",
    "All Lines",
    "Errors & Warnings",
    "Copy Tail",
    "Open RPT Folder",
    "Clean Old RPTs (keep 3)",
    "General",
    "Look & Feel",
    "Language",
    "Display language",
    "Custom translation packs",
    "Export template",
    "Open languages folder",
    "Close Stepoff on launch",
    "Auto-check repos on startup",
    "Check for Stepoff updates",
    "Include MP missions",
    "Store passwords in OS keyring",
    "Notify when repo sync finishes",
    "Report an issue",
    "Launcher profiles",
    "New Profile",
    "Import Steam Workshop Collection",
    "Collection URL or ID",
    "Fetching…",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_all_16_builtin_languages_and_falls_back_to_english() {
        for (code, expected_settings) in [
            ("nl", "Instellingen"),
            ("de", "Einstellungen"),
            ("fr", "Paramètres"),
            ("es", "Ajustes"),
            ("pl", "Ustawienia"),
            ("ru", "Настройки"),
            ("cs", "Nastavení"),
            ("pt-BR", "Configurações"),
            ("it", "Impostazioni"),
            ("tr", "Ayarlar"),
            ("uk", "Налаштування"),
            ("zh-CN", "设置"),
            ("zh-TW", "設定"),
            ("ja", "設定"),
            ("ko", "설정"),
        ] {
            set_language(code);
            assert_eq!(tr("Settings"), expected_settings, "language {code}");
            assert_eq!(tr("Untranslated string"), "Untranslated string");
        }
        set_language("en");
        assert_eq!(tr("Settings"), "Settings");
    }
}
