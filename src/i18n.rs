//! Localization support for Stepoff with built-in languages (`en`, `nl`, `de`, `fr`)
//! and optional user-provided TOML translation packs in `<config>/languages/`.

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
    pub label: String,
    pub custom_path: Option<PathBuf>,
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
        LanguageOption {
            code: "fr".into(),
            label: "Français (French)".into(),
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
                && !stem.eq_ignore_ascii_case("template")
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

pub fn label_for(code: &str) -> String {
    available_languages()
        .into_iter()
        .find(|lang| lang.code.eq_ignore_ascii_case(code))
        .map(|lang| lang.label)
        .unwrap_or_else(|| "English (Default)".into())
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
    let mapped = match code.as_str() {
        "nl" => dutch(english),
        "de" => german(english),
        "fr" => french(english),
        _ => None,
    };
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
    // Navigation & top bar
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
    // Tools menu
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
    // Common buttons & dialogs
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
    // Addons screen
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
    "Workshop",
    "Local",
    "Synced",
    "Update",
    "Not checked",
    "Not in repo",
    "Active",
    // Addon Options screen
    "ADDON SEARCH DIRECTORIES",
    "ADDON PRIORITY ORDER",
    "Add Folder",
    "Use Steam Workshop",
    "Move Up",
    "Move Down",
    "Move to Top",
    // Launcher Options screen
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
    "File Patching",
    "No Logs",
    "Check Signatures",
    "Headless Client",
    "Additional Parameters",
    "Command Preview",
    "Copy",
    "Changes are saved automatically and used at the next launch.",
    // Online screen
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
    "Online",
    "Offline",
    "OFFLINE",
    "CHECKING…",
    "Open",
    "Pass",
    "NO SERVER SELECTED",
    "No servers yet",
    "Add a server to select it in the launch bar.",
    // Repositories screen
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
    "Verify all files",
    "Content to sync",
    "All addons",
    "Change download folder",
    "No repositories yet",
    // External Apps & RPT
    "TEAMSPEAK 3",
    "Check Again",
    "RPT Logs",
    "Custom Apps",
    "Support Bundle",
    "Install TeamSpeak",
    "Start TeamSpeak",
    "TeamSpeak Running",
    "Reinstall",
    "Fix Crash Plugin",
    "Start TeamSpeak with Arma",
    "Arma 3 RPT Log Viewer",
    "All Lines",
    "Errors & Warnings",
    "Copy Tail",
    "Open RPT Folder",
    "Clean Old RPTs (keep 3)",
    "ADD EXTERNAL APP",
    "Add App",
    "With Arma",
    "Launch automatically when starting Arma 3",
    // Settings modal
    "General",
    "Look & Feel",
    "Language",
    "Display language",
    "Custom translation packs",
    "Export template",
    "Open languages folder",
    "Close Stepoff on launch",
    "Exit Stepoff automatically after Arma 3 starts.",
    "Auto-check repos on startup",
    "Check configured repositories for addon updates when Stepoff opens.",
    "Check for Stepoff updates",
    "Look for new Stepoff releases on startup.",
    "Launch TeamSpeak 3 alongside Arma 3 when starting the game.",
    "Include MP missions",
    "Also scan mpmissions for the Launch Target Eden Editor picker.",
    "Store passwords in OS keyring",
    "Use Windows Credential Manager or Linux Secret Service when available (falls back to local config otherwise).",
    "Notify when repo sync finishes",
    "Send a desktop notification when a background repository download completes.",
    // Launch target popup
    "Include multiplayer missions (mpmissions)",
    "Auto-enable dev flags for Eden (-showScriptErrors, -filePatching)",
    "Open selected mission folder",
    // Profiles & Collections
    "Launcher profiles",
    "New Profile",
    "Import Steam Workshop Collection",
    "Collection URL or ID",
    "Fetching…",
];

fn dutch(key: &str) -> Option<&'static str> {
    Some(match key {
        // Navigation & top bar
        "Addons" => "Addons",
        "Addon Options" => "Addon-opties",
        "Launcher Options" => "Launcher-opties",
        "Online" => "Online",
        "External Apps" => "Externe apps",
        "Repositories" => "Repositories",
        "Tools" => "Hulpmiddelen",
        "Settings" => "Instellingen",
        "Help" => "Help",
        "Start Game" => "Start spel",
        "Starting…" => "Starten…",
        "Checking…" => "Controleren…",
        "Launcher Profile" => "Launcherprofiel",
        "Launch Target" => "Startdoel",
        "Game Version" => "Spelversie",
        "Main menu" => "Hoofdmenu",
        "Manage profiles…" => "Profielen beheren…",
        "No conflicts" => "Geen conflicten",
        "Missing CBA_A3 dependency" => "CBA_A3-afhankelijkheid ontbreekt",
        // Tools menu
        "Open Arma 3 folder" => "Arma 3-map openen",
        "Open settings folder" => "Instellingenmap openen",
        "Rescan addons" => "Addons opnieuw scannen",
        "Import from Arma3Sync" => "Importeren uit Arma3Sync",
        "RPT Log Viewer" => "RPT-logweergave",
        "Custom External Apps" => "Eigen externe apps",
        "Import Steam Collection…" => "Steam-collectie importeren…",
        "Export Unit Bundle (.stepoff)…" => "Unit-bundel exporteren (.stepoff)…",
        "Import Unit Bundle (.stepoff)…" => "Unit-bundel importeren (.stepoff)…",
        "Backup Config…" => "Configuratie back-uppen…",
        "Restore Config…" => "Configuratie herstellen…",
        // Common buttons & dialogs
        "Save" => "Opslaan",
        "Cancel" => "Annuleren",
        "Close" => "Sluiten",
        "Hide" => "Verbergen",
        "Add" => "Toevoegen",
        "Edit" => "Bewerken",
        "Delete" => "Verwijderen",
        "Remove" => "Verwijderen",
        "Browse" => "Bladeren",
        "Launch" => "Starten",
        "Launch Anyway" => "Toch starten",
        "Use" => "Gebruiken",
        "In use" => "In gebruik",
        "Refresh" => "Vernieuwen",
        "Reset" => "Herstellen",
        "Skip" => "Overslaan",
        "Import" => "Importeren",
        "Export" => "Exporteren",
        "Open folder" => "Map openen",
        "Open in Steam" => "Openen in Steam",
        "Steam Client" => "Steam-client",
        // Addons screen
        "Available Addons" => "Beschikbare addons",
        "Addon Groups" => "Addongroepen",
        "Tree View" => "Boomweergave",
        "List View" => "Lijstweergave",
        "New Group" => "Nieuwe groep",
        "Modsets" => "Modsets",
        "Import HTML" => "HTML importeren",
        "Export HTML" => "HTML exporteren",
        "Name" => "Naam",
        "Source" => "Bron",
        "Size" => "Grootte",
        "Status" => "Status",
        "Workshop" => "Workshop",
        "Local" => "Lokaal",
        "Synced" => "Gesynchroniseerd",
        "Update" => "Update",
        "Not checked" => "Niet gecontroleerd",
        "Not in repo" => "Niet in repo",
        "Active" => "Actief",
        // Addon Options screen
        "ADDON SEARCH DIRECTORIES" => "ADDON-ZOEKMAPPEN",
        "ADDON PRIORITY ORDER" => "ADDON-LAADVOLGORDE",
        "Add Folder" => "Map toevoegen",
        "Use Steam Workshop" => "Steam Workshop gebruiken",
        "Move Up" => "Omhoog",
        "Move Down" => "Omlaag",
        "Move to Top" => "Naar boven",
        // Launcher Options screen
        "EXECUTABLE & STARTUP PARAMETERS" => "PROGRAMMA & STARTPARAMETERS",
        "PERFORMANCE & COMMAND LINE" => "PRESTATIES & OPDRACHTREGEL",
        "Arma 3 Executable Location" => "Locatie van Arma 3-programma",
        "Use Steam's" => "Steam gebruiken",
        "RUN PARAMETERS" => "STARTPARAMETERS",
        "Fullscreen" => "Volledig scherm",
        "Borderless Window" => "Randloos venster",
        "Windowed Mode" => "Venstermodus",
        "No Splash Screen" => "Geen laadscherm",
        "Skip Intro" => "Intro overslaan",
        "Default World Empty" => "Lege standaardwereld",
        "Enable Hyper-Threading" => "Hyper-Threading inschakelen",
        "Use Huge Pages" => "Huge Pages gebruiken",
        "Show Script Errors" => "Scriptfouten tonen",
        "No Pause" => "Niet pauzeren",
        "File Patching" => "File Patching",
        "No Logs" => "Geen logbestanden",
        "Check Signatures" => "Handtekeningen controleren",
        "Headless Client" => "Headless Client",
        "Additional Parameters" => "Extra parameters",
        "Command Preview" => "Opdrachtvoorbeeld",
        "Copy" => "Kopiëren",
        "Changes are saved automatically and used at the next launch." => {
            "Wijzigingen worden automatisch opgeslagen en bij de volgende start gebruikt."
        }
        // Online screen
        "Favorite Servers" => "Favoriete servers",
        "Refresh Ping" => "Ping vernieuwen",
        "Add Server" => "Server toevoegen",
        "Direct Connect" => "Direct verbinden",
        "Connect & Launch" => "Verbinden & starten",
        "Set as Target" => "Als doel instellen",
        "Active Target" => "Actief doel",
        "Copy Address" => "Adres kopiëren",
        "Check Mods" => "Mods controleren",
        "Match Mods" => "Mods matchen",
        "Match Server Mods" => "Servermods matchen",
        "Join TS3" => "TS3 openen",
        "SERVER NAME" => "SERVERNAAM",
        "IP ADDRESS" => "IP-ADRES",
        "PORT" => "POORT",
        "STATUS" => "STATUS",
        "PING" => "PING",
        "PLAYERS" => "SPELERS",
        "ACCESS" => "TOEGANG",
        "LAUNCH TARGET" => "STARTDOEL",
        "Offline" => "Offline",
        "OFFLINE" => "OFFLINE",
        "CHECKING…" => "CONTROLEREN…",
        "Open" => "Open",
        "Pass" => "Wachtwoord",
        "NO SERVER SELECTED" => "GEEN SERVER GESELECTEERD",
        "No servers yet" => "Nog geen servers",
        "Add a server to select it in the launch bar." => {
            "Voeg een server toe om deze in de startbalk te kiezen."
        }
        // Repositories screen
        "All Repositories" => "Alle repositories",
        "Check All" => "Alles controleren",
        "Add Repo" => "Repo toevoegen",
        "Limits" => "Limieten",
        "Check for Updates" => "Controleren op updates",
        "View Changes" => "Wijzigingen bekijken",
        "SYNC ACTIVITY & QUEUE" => "SYNCHRONISATIE & WACHTRIJ",
        "WORKING" => "BEZIG",
        "QUEUED" => "IN WACHTRIJ",
        "ERROR" => "FOUT",
        "UPDATE AVAILABLE" => "UPDATE BESCHIKBAAR",
        "SYNCED" => "GESYNCHRONISEERD",
        "NOT CHECKED" => "NIET GECONTROLEERD",
        "Pause" => "Pauzeren",
        "Resume" => "Hervatten",
        "Stop" => "Stoppen",
        "Verify all files" => "Alle bestanden verifiëren",
        "Content to sync" => "Te synchroniseren inhoud",
        "All addons" => "Alle addons",
        "Change download folder" => "Downloadmap wijzigen",
        "No repositories yet" => "Nog geen repositories",
        // External Apps & RPT
        "TEAMSPEAK 3" => "TEAMSPEAK 3",
        "Check Again" => "Opnieuw controleren",
        "RPT Logs" => "RPT-logs",
        "Custom Apps" => "Eigen apps",
        "Support Bundle" => "Supportbundel",
        "Install TeamSpeak" => "TeamSpeak installeren",
        "Start TeamSpeak" => "TeamSpeak starten",
        "TeamSpeak Running" => "TeamSpeak actief",
        "Reinstall" => "Herinstalleren",
        "Fix Crash Plugin" => "Crash-plugin oplossen",
        "Start TeamSpeak with Arma" => "TeamSpeak starten met Arma",
        "Arma 3 RPT Log Viewer" => "Arma 3 RPT-logweergave",
        "All Lines" => "Alle regels",
        "Errors & Warnings" => "Fouten & waarschuwingen",
        "Copy Tail" => "Einde kopiëren",
        "Open RPT Folder" => "RPT-map openen",
        "Clean Old RPTs (keep 3)" => "Oude RPT's opruimen (bewaar 3)",
        "ADD EXTERNAL APP" => "EXTERNE APP TOEVOEGEN",
        "Add App" => "App toevoegen",
        "With Arma" => "Met Arma",
        "Launch automatically when starting Arma 3" => {
            "Automatisch starten bij het starten van Arma 3"
        }
        // Settings modal
        "General" => "Algemeen",
        "Look & Feel" => "Uiterlijk",
        "Language" => "Taal",
        "Display language" => "Weergavetaal",
        "Custom translation packs" => "Eigen vertaalpakketten",
        "Export template" => "Sjabloon exporteren",
        "Open languages folder" => "Talenmap openen",
        "Close Stepoff on launch" => "Stepoff sluiten na starten",
        "Exit Stepoff automatically after Arma 3 starts." => {
            "Sluit Stepoff automatisch nadat Arma 3 is gestart."
        }
        "Auto-check repos on startup" => "Repos controleren bij opstarten",
        "Check configured repositories for addon updates when Stepoff opens." => {
            "Controleer ingestelde repositories op addon-updates zodra Stepoff opent."
        }
        "Check for Stepoff updates" => "Controleren op Stepoff-updates",
        "Look for new Stepoff releases on startup." => {
            "Zoek bij het opstarten naar nieuwe versies van Stepoff."
        }
        "Launch TeamSpeak 3 alongside Arma 3 when starting the game." => {
            "Start TeamSpeak 3 automatisch mee zodra je Arma 3 start."
        }
        "Include MP missions" => "MP-missies tonen",
        "Also scan mpmissions for the Launch Target Eden Editor picker." => {
            "Scan ook mpmissions voor de Eden Editor-missiekiezer."
        }
        "Store passwords in OS keyring" => "Wachtwoorden opslaan in systeemkluis",
        "Use Windows Credential Manager or Linux Secret Service when available (falls back to local config otherwise)." => {
            "Gebruik Windows Credential Manager of Linux Secret Service indien beschikbaar (valt anders terug op lokale config)."
        }
        "Notify when repo sync finishes" => "Melding zodra repo-sync klaar is",
        "Send a desktop notification when a background repository download completes." => {
            "Stuur een bureaubladmelding wanneer een achtergronddownload klaar is."
        }
        // Launch target popup
        "Include multiplayer missions (mpmissions)" => "Multiplayer-missies tonen (mpmissions)",
        "Auto-enable dev flags for Eden (-showScriptErrors, -filePatching)" => {
            "Dev-flags automatisch aanzetten voor Eden (-showScriptErrors, -filePatching)"
        }
        "Open selected mission folder" => "Geselecteerde missiemap openen",
        // Profiles & Collections
        "Launcher profiles" => "Launcherprofielen",
        "New Profile" => "Nieuw profiel",
        "Import Steam Workshop Collection" => "Steam Workshop-collectie importeren",
        "Collection URL or ID" => "Collectie-URL of ID",
        "Fetching…" => "Ophalen…",
        _ => return None,
    })
}

fn german(key: &str) -> Option<&'static str> {
    Some(match key {
        // Navigation & top bar
        "Addons" => "Addons",
        "Addon Options" => "Addon-Optionen",
        "Launcher Options" => "Launcher-Optionen",
        "Online" => "Online",
        "External Apps" => "Externe Apps",
        "Repositories" => "Repositories",
        "Tools" => "Werkzeuge",
        "Settings" => "Einstellungen",
        "Help" => "Hilfe",
        "Start Game" => "Spiel starten",
        "Starting…" => "Startet…",
        "Checking…" => "Prüfe…",
        "Launcher Profile" => "Launcher-Profil",
        "Launch Target" => "Startziel",
        "Game Version" => "Spielversion",
        "Main menu" => "Hauptmenü",
        "Manage profiles…" => "Profile verwalten…",
        "No conflicts" => "Keine Konflikte",
        "Missing CBA_A3 dependency" => "CBA_A3-Abhängigkeit fehlt",
        // Tools menu
        "Open Arma 3 folder" => "Arma 3-Ordner öffnen",
        "Open settings folder" => "Einstellungsordner öffnen",
        "Rescan addons" => "Addons neu scannen",
        "Import from Arma3Sync" => "Aus Arma3Sync importieren",
        "RPT Log Viewer" => "RPT-Protokollanzeige",
        "Custom External Apps" => "Eigene externe Apps",
        "Import Steam Collection…" => "Steam-Kollektion importieren…",
        "Export Unit Bundle (.stepoff)…" => "Unit-Paket exportieren (.stepoff)…",
        "Import Unit Bundle (.stepoff)…" => "Unit-Paket importieren (.stepoff)…",
        "Backup Config…" => "Konfiguration sichern…",
        "Restore Config…" => "Konfiguration wiederherstellen…",
        // Common buttons & dialogs
        "Save" => "Speichern",
        "Cancel" => "Abbrechen",
        "Close" => "Schließen",
        "Hide" => "Ausblenden",
        "Add" => "Hinzufügen",
        "Edit" => "Bearbeiten",
        "Delete" => "Löschen",
        "Remove" => "Entfernen",
        "Browse" => "Durchsuchen",
        "Launch" => "Starten",
        "Launch Anyway" => "Trotzdem starten",
        "Use" => "Aktivieren",
        "In use" => "Aktiv",
        "Refresh" => "Aktualisieren",
        "Reset" => "Zurücksetzen",
        "Skip" => "Überspringen",
        "Import" => "Importieren",
        "Export" => "Exportieren",
        "Open folder" => "Ordner öffnen",
        "Open in Steam" => "In Steam öffnen",
        "Steam Client" => "Steam-Client",
        // Addons screen
        "Available Addons" => "Verfügbare Addons",
        "Addon Groups" => "Addon-Gruppen",
        "Tree View" => "Baumansicht",
        "List View" => "Listenansicht",
        "New Group" => "Neue Gruppe",
        "Modsets" => "Modsets",
        "Import HTML" => "HTML importieren",
        "Export HTML" => "HTML exportieren",
        "Name" => "Name",
        "Source" => "Quelle",
        "Size" => "Größe",
        "Status" => "Status",
        "Workshop" => "Workshop",
        "Local" => "Lokal",
        "Synced" => "Synchronisiert",
        "Update" => "Update",
        "Not checked" => "Nicht geprüft",
        "Not in repo" => "Nicht im Repo",
        "Active" => "Aktiv",
        // Addon Options screen
        "ADDON SEARCH DIRECTORIES" => "ADDON-SUCHVERZEICHNISSE",
        "ADDON PRIORITY ORDER" => "ADDON-LADEREIHENFOLGE",
        "Add Folder" => "Ordner hinzufügen",
        "Use Steam Workshop" => "Steam Workshop verwenden",
        "Move Up" => "Nach oben",
        "Move Down" => "Nach unten",
        "Move to Top" => "Ganz nach oben",
        // Launcher Options screen
        "EXECUTABLE & STARTUP PARAMETERS" => "PROGRAMM & STARTPARAMETER",
        "PERFORMANCE & COMMAND LINE" => "LEISTUNG & BEFEHLSZEILE",
        "Arma 3 Executable Location" => "Pfad zur Arma 3-Datei",
        "Use Steam's" => "Steam nutzen",
        "RUN PARAMETERS" => "STARTPARAMETER",
        "Fullscreen" => "Vollbild",
        "Borderless Window" => "Rahmenloses Fenster",
        "Windowed Mode" => "Fenstermodus",
        "No Splash Screen" => "Kein Startbildschirm",
        "Skip Intro" => "Intro überspringen",
        "Default World Empty" => "Leere Standardwelt",
        "Enable Hyper-Threading" => "Hyper-Threading aktivieren",
        "Use Huge Pages" => "Huge Pages verwenden",
        "Show Script Errors" => "Skriptfehler anzeigen",
        "No Pause" => "Nicht pausieren",
        "File Patching" => "File Patching",
        "No Logs" => "Keine Logs",
        "Check Signatures" => "Signaturen prüfen",
        "Headless Client" => "Headless Client",
        "Additional Parameters" => "Zusätzliche Parameter",
        "Command Preview" => "Befehlsvorschau",
        "Copy" => "Kopieren",
        "Changes are saved automatically and used at the next launch." => {
            "Änderungen werden automatisch gespeichert und beim nächsten Start verwendet."
        }
        // Online screen
        "Favorite Servers" => "Favoriten-Server",
        "Refresh Ping" => "Ping aktualisieren",
        "Add Server" => "Server hinzufügen",
        "Direct Connect" => "Direkt verbinden",
        "Connect & Launch" => "Verbinden & starten",
        "Set as Target" => "Als Ziel setzen",
        "Active Target" => "Aktives Ziel",
        "Copy Address" => "Adresse kopieren",
        "Check Mods" => "Mods prüfen",
        "Match Mods" => "Mods angleichen",
        "Match Server Mods" => "Server-Mods angleichen",
        "Join TS3" => "TS3 beitreten",
        "SERVER NAME" => "SERVERNAME",
        "IP ADDRESS" => "IP-ADRESSE",
        "PORT" => "PORT",
        "STATUS" => "STATUS",
        "PING" => "PING",
        "PLAYERS" => "SPIELER",
        "ACCESS" => "ZUGANG",
        "LAUNCH TARGET" => "STARTZIEL",
        "Offline" => "Offline",
        "OFFLINE" => "OFFLINE",
        "CHECKING…" => "PRÜFE…",
        "Open" => "Offen",
        "Pass" => "Passwort",
        "NO SERVER SELECTED" => "KEIN SERVER AUSGEWÄHLT",
        "No servers yet" => "Noch keine Server",
        "Add a server to select it in the launch bar." => {
            "Füge einen Server hinzu, um ihn in der Startleiste auszuwählen."
        }
        // Repositories screen
        "All Repositories" => "Alle Repositories",
        "Check All" => "Alle prüfen",
        "Add Repo" => "Repo hinzufügen",
        "Limits" => "Limits",
        "Check for Updates" => "Auf Updates prüfen",
        "View Changes" => "Änderungen ansehen",
        "SYNC ACTIVITY & QUEUE" => "SYNCHRONISATION & WARTESCHLANGE",
        "WORKING" => "ARBEITET",
        "QUEUED" => "WARTEND",
        "ERROR" => "FEHLER",
        "UPDATE AVAILABLE" => "UPDATE VERFÜGBAR",
        "SYNCED" => "SYNCHRONISIERT",
        "NOT CHECKED" => "NICHT GEPRÜFT",
        "Pause" => "Pause",
        "Resume" => "Fortsetzen",
        "Stop" => "Stoppen",
        "Verify all files" => "Alle Dateien prüfen",
        "Content to sync" => "Zu synchronisierender Inhalt",
        "All addons" => "Alle Addons",
        "Change download folder" => "Download-Ordner ändern",
        "No repositories yet" => "Noch keine Repositories",
        // External Apps & RPT
        "TEAMSPEAK 3" => "TEAMSPEAK 3",
        "Check Again" => "Erneut prüfen",
        "RPT Logs" => "RPT-Logs",
        "Custom Apps" => "Eigene Apps",
        "Support Bundle" => "Support-Paket",
        "Install TeamSpeak" => "TeamSpeak installieren",
        "Start TeamSpeak" => "TeamSpeak starten",
        "TeamSpeak Running" => "TeamSpeak läuft",
        "Reinstall" => "Neu installieren",
        "Fix Crash Plugin" => "Crash-Plugin beheben",
        "Start TeamSpeak with Arma" => "TeamSpeak mit Arma starten",
        "Arma 3 RPT Log Viewer" => "Arma 3 RPT-Protokollanzeige",
        "All Lines" => "Alle Zeilen",
        "Errors & Warnings" => "Fehler & Warnungen",
        "Copy Tail" => "Ende kopieren",
        "Open RPT Folder" => "RPT-Ordner öffnen",
        "Clean Old RPTs (keep 3)" => "Alte RPTs bereinigen (3 behalten)",
        "ADD EXTERNAL APP" => "EXTERNE APP HINZUFÜGEN",
        "Add App" => "App hinzufügen",
        "With Arma" => "Mit Arma",
        "Launch automatically when starting Arma 3" => {
            "Automatisch beim Start von Arma 3 ausführen"
        }
        // Settings modal
        "General" => "Allgemein",
        "Look & Feel" => "Aussehen",
        "Language" => "Sprache",
        "Display language" => "Anzeigesprache",
        "Custom translation packs" => "Eigene Sprachpakete",
        "Export template" => "Vorlage exportieren",
        "Open languages folder" => "Sprachordner öffnen",
        "Close Stepoff on launch" => "Stepoff beim Start schließen",
        "Exit Stepoff automatically after Arma 3 starts." => {
            "Beendet Stepoff automatisch nach dem Start von Arma 3."
        }
        "Auto-check repos on startup" => "Repos beim Start prüfen",
        "Check configured repositories for addon updates when Stepoff opens." => {
            "Prüft konfigurierte Repositories beim Öffnen auf Addon-Updates."
        }
        "Check for Stepoff updates" => "Nach Stepoff-Updates suchen",
        "Look for new Stepoff releases on startup." => {
            "Sucht beim Start nach neuen Versionen von Stepoff."
        }
        "Launch TeamSpeak 3 alongside Arma 3 when starting the game." => {
            "Startet TeamSpeak 3 automatisch zusammen mit Arma 3."
        }
        "Include MP missions" => "MP-Missionen einbeziehen",
        "Also scan mpmissions for the Launch Target Eden Editor picker." => {
            "Durchsucht auch mpmissions für die Eden-Editor-Auswahl."
        }
        "Store passwords in OS keyring" => "Passwörter im System-Schlüsselbund speichern",
        "Use Windows Credential Manager or Linux Secret Service when available (falls back to local config otherwise)." => {
            "Nutzt Windows-Anmeldeinformationsverwaltung oder Linux Secret Service (sonst lokale Konfiguration)."
        }
        "Notify when repo sync finishes" => "Benachrichtigen, wenn Repo-Sync fertig ist",
        "Send a desktop notification when a background repository download completes." => {
            "Sendet eine Desktop-Benachrichtigung, sobald ein Download abgeschlossen ist."
        }
        // Launch target popup
        "Include multiplayer missions (mpmissions)" => {
            "Multiplayer-Missionen anzeigen (mpmissions)"
        }
        "Auto-enable dev flags for Eden (-showScriptErrors, -filePatching)" => {
            "Dev-Flags für Eden automatisch aktivieren (-showScriptErrors, -filePatching)"
        }
        "Open selected mission folder" => "Ausgewählten Missionsordner öffnen",
        // Profiles & Collections
        "Launcher profiles" => "Launcher-Profile",
        "New Profile" => "Neues Profil",
        "Import Steam Workshop Collection" => "Steam Workshop-Kollektion importieren",
        "Collection URL or ID" => "Kollektions-URL oder ID",
        "Fetching…" => "Lade…",
        _ => return None,
    })
}

fn french(key: &str) -> Option<&'static str> {
    Some(match key {
        "Addons" => "Addons",
        "Addon Options" => "Options d'addons",
        "Launcher Options" => "Options du lanceur",
        "Online" => "En ligne",
        "External Apps" => "Apps externes",
        "Repositories" => "Dépôts",
        "Tools" => "Outils",
        "Settings" => "Paramètres",
        "Help" => "Aide",
        "Start Game" => "Lancer le jeu",
        "Starting…" => "Lancement…",
        "Checking…" => "Vérification…",
        "Launcher Profile" => "Profil du lanceur",
        "Launch Target" => "Cible de lancement",
        "Game Version" => "Version du jeu",
        "Main menu" => "Menu principal",
        "Manage profiles…" => "Gérer les profils…",
        "No conflicts" => "Aucun conflit",
        "Missing CBA_A3 dependency" => "Dépendance CBA_A3 manquante",
        "Open Arma 3 folder" => "Ouvrir le dossier Arma 3",
        "Open settings folder" => "Ouvrir le dossier de config",
        "Rescan addons" => "Rescanner les addons",
        "Import from Arma3Sync" => "Importer depuis Arma3Sync",
        "RPT Log Viewer" => "Visionneuse RPT",
        "Custom External Apps" => "Apps externes personnalisées",
        "Import Steam Collection…" => "Importer une collection Steam…",
        "Export Unit Bundle (.stepoff)…" => "Exporter un pack unité (.stepoff)…",
        "Import Unit Bundle (.stepoff)…" => "Importer un pack unité (.stepoff)…",
        "Backup Config…" => "Sauvegarder la config…",
        "Restore Config…" => "Restaurer la config…",
        "Save" => "Enregistrer",
        "Cancel" => "Annuler",
        "Close" => "Fermer",
        "Hide" => "Masquer",
        "Add" => "Ajouter",
        "Edit" => "Modifier",
        "Delete" => "Supprimer",
        "Remove" => "Retirer",
        "Browse" => "Parcourir",
        "Launch" => "Lancer",
        "Launch Anyway" => "Lancer quand même",
        "Use" => "Utiliser",
        "In use" => "Actif",
        "Refresh" => "Actualiser",
        "Reset" => "Réinitialiser",
        "Skip" => "Passer",
        "Import" => "Importer",
        "Export" => "Exporter",
        "Open folder" => "Ouvrir le dossier",
        "Open in Steam" => "Ouvrir dans Steam",
        "Steam Client" => "Client Steam",
        "Available Addons" => "Addons disponibles",
        "Addon Groups" => "Groupes d'addons",
        "Tree View" => "Arborescence",
        "List View" => "Liste",
        "New Group" => "Nouveau groupe",
        "Modsets" => "Modsets",
        "Import HTML" => "Importer HTML",
        "Export HTML" => "Exporter HTML",
        "Name" => "Nom",
        "Source" => "Source",
        "Size" => "Taille",
        "Status" => "Statut",
        "Local" => "Local",
        "Synced" => "Synchronisé",
        "Update" => "Mise à jour",
        "Not checked" => "Non vérifié",
        "Not in repo" => "Hors dépôt",
        "Active" => "Actif",
        "ADDON SEARCH DIRECTORIES" => "DOSSIERS DE RECHERCHE D'ADDONS",
        "ADDON PRIORITY ORDER" => "ORDRE DE CHARGEMENT DES ADDONS",
        "Add Folder" => "Ajouter dossier",
        "Use Steam Workshop" => "Utiliser Steam Workshop",
        "Move Up" => "Monter",
        "Move Down" => "Descendre",
        "Move to Top" => "En haut",
        "EXECUTABLE & STARTUP PARAMETERS" => "EXÉCUTABLE & PARAMÈTRES DE LANCEMENT",
        "PERFORMANCE & COMMAND LINE" => "PERFORMANCES & LIGNE DE COMMANDE",
        "Arma 3 Executable Location" => "Emplacement d'Arma 3",
        "Use Steam's" => "Utiliser Steam",
        "RUN PARAMETERS" => "PARAMÈTRES D'EXÉCUTION",
        "Fullscreen" => "Plein écran",
        "Borderless Window" => "Fenêtre sans bordure",
        "Windowed Mode" => "Mode fenêtré",
        "No Splash Screen" => "Sans écran d'accueil",
        "Skip Intro" => "Passer l'intro",
        "Default World Empty" => "Monde vide par défaut",
        "Enable Hyper-Threading" => "Activer Hyper-Threading",
        "Use Huge Pages" => "Utiliser Huge Pages",
        "Show Script Errors" => "Afficher erreurs de script",
        "No Pause" => "Pas de pause",
        "No Logs" => "Sans journaux",
        "Check Signatures" => "Vérifier les signatures",
        "Additional Parameters" => "Paramètres supplémentaires",
        "Command Preview" => "Aperçu de la commande",
        "Copy" => "Copier",
        "Changes are saved automatically and used at the next launch." => {
            "Les modifications sont enregistrées automatiquement pour le prochain lancement."
        }
        "Favorite Servers" => "Serveurs favoris",
        "Refresh Ping" => "Actualiser le ping",
        "Add Server" => "Ajouter serveur",
        "Direct Connect" => "Connexion directe",
        "Connect & Launch" => "Connecter & lancer",
        "Set as Target" => "Définir cible",
        "Active Target" => "Cible active",
        "Copy Address" => "Copier l'adresse",
        "Check Mods" => "Vérifier mods",
        "Match Mods" => "Aligner mods",
        "Match Server Mods" => "Aligner sur le serveur",
        "Join TS3" => "Rejoindre TS3",
        "SERVER NAME" => "NOM DU SERVEUR",
        "IP ADDRESS" => "ADRESSE IP",
        "PORT" => "PORT",
        "STATUS" => "STATUT",
        "PING" => "PING",
        "PLAYERS" => "JOUEURS",
        "ACCESS" => "ACCÈS",
        "LAUNCH TARGET" => "CIBLE",
        "Offline" => "Hors ligne",
        "OFFLINE" => "HORS LIGNE",
        "CHECKING…" => "VÉRIFICATION…",
        "Open" => "Ouvert",
        "Pass" => "Mot de passe",
        "NO SERVER SELECTED" => "AUCUN SERVEUR SÉLECTIONNÉ",
        "No servers yet" => "Aucun serveur",
        "Add a server to select it in the launch bar." => {
            "Ajoutez un serveur pour le choisir dans la barre de lancement."
        }
        "All Repositories" => "Tous les dépôts",
        "Check All" => "Tout vérifier",
        "Add Repo" => "Ajouter dépôt",
        "Limits" => "Limites",
        "Check for Updates" => "Vérifier les mises à jour",
        "View Changes" => "Voir les changements",
        "SYNC ACTIVITY & QUEUE" => "ACTIVITÉ & FILE DE SYNCHRO",
        "WORKING" => "EN COURS",
        "QUEUED" => "EN ATTENTE",
        "ERROR" => "ERREUR",
        "UPDATE AVAILABLE" => "MISE À JOUR DISPONIBLE",
        "SYNCED" => "SYNCHRONISÉ",
        "NOT CHECKED" => "NON VÉRIFIÉ",
        "Pause" => "Pause",
        "Resume" => "Reprendre",
        "Stop" => "Arrêter",
        "Verify all files" => "Vérifier tous les fichiers",
        "Content to sync" => "Contenu à synchroniser",
        "All addons" => "Tous les addons",
        "Change download folder" => "Changer le dossier de téléchargement",
        "No repositories yet" => "Aucun dépôt configuré",
        "Check Again" => "Vérifier à nouveau",
        "RPT Logs" => "Journaux RPT",
        "Custom Apps" => "Apps perso",
        "Support Bundle" => "Archive support",
        "Install TeamSpeak" => "Installer TeamSpeak",
        "Start TeamSpeak" => "Démarrer TeamSpeak",
        "TeamSpeak Running" => "TeamSpeak actif",
        "Reinstall" => "Réinstaller",
        "Fix Crash Plugin" => "Corriger plugin crash",
        "Start TeamSpeak with Arma" => "Lancer TeamSpeak avec Arma",
        "Arma 3 RPT Log Viewer" => "Visionneuse RPT Arma 3",
        "All Lines" => "Toutes les lignes",
        "Errors & Warnings" => "Erreurs & avertissements",
        "Copy Tail" => "Copier la fin",
        "Open RPT Folder" => "Ouvrir dossier RPT",
        "Clean Old RPTs (keep 3)" => "Nettoyer anciens RPT (garder 3)",
        "ADD EXTERNAL APP" => "AJOUTER UNE APP EXTERNE",
        "Add App" => "Ajouter l'app",
        "With Arma" => "Avec Arma",
        "Launch automatically when starting Arma 3" => {
            "Lancer automatiquement au démarrage d'Arma 3"
        }
        "General" => "Général",
        "Look & Feel" => "Apparence",
        "Language" => "Langue",
        "Display language" => "Langue d'affichage",
        "Custom translation packs" => "Packs de traduction personnalisés",
        "Export template" => "Exporter le modèle",
        "Open languages folder" => "Ouvrir dossier des langues",
        "Close Stepoff on launch" => "Fermer Stepoff au lancement",
        "Exit Stepoff automatically after Arma 3 starts." => {
            "Ferme automatiquement Stepoff après le démarrage d'Arma 3."
        }
        "Auto-check repos on startup" => "Vérifier les dépôts au démarrage",
        "Check configured repositories for addon updates when Stepoff opens." => {
            "Vérifie les mises à jour d'addons dans les dépôts à l'ouverture."
        }
        "Check for Stepoff updates" => "Vérifier les mises à jour Stepoff",
        "Look for new Stepoff releases on startup." => {
            "Recherche les nouvelles versions de Stepoff au démarrage."
        }
        "Launch TeamSpeak 3 alongside Arma 3 when starting the game." => {
            "Démarre TeamSpeak 3 automatiquement avec Arma 3."
        }
        "Include MP missions" => "Inclure missions MP",
        "Also scan mpmissions for the Launch Target Eden Editor picker." => {
            "Analyse aussi mpmissions pour le sélecteur Eden Editor."
        }
        "Store passwords in OS keyring" => "Stocker les mots de passe dans le trousseau",
        "Use Windows Credential Manager or Linux Secret Service when available (falls back to local config otherwise)." => {
            "Utilise le trousseau Windows ou Linux Secret Service si disponible."
        }
        "Notify when repo sync finishes" => "Notifier en fin de synchronisation",
        "Send a desktop notification when a background repository download completes." => {
            "Envoie une notification bureau lorsqu'une synchronisation se termine."
        }
        "Include multiplayer missions (mpmissions)" => "Inclure missions multijoueur (mpmissions)",
        "Auto-enable dev flags for Eden (-showScriptErrors, -filePatching)" => {
            "Activer auto les options dev pour Eden (-showScriptErrors, -filePatching)"
        }
        "Open selected mission folder" => "Ouvrir le dossier de la mission",
        "Launcher profiles" => "Profils du lanceur",
        "New Profile" => "Nouveau profil",
        "Import Steam Workshop Collection" => "Importer une collection Steam Workshop",
        "Collection URL or ID" => "URL ou ID de la collection",
        "Fetching…" => "Récupération…",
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
        assert_eq!(tr("Start Game"), "Start spel");
        assert_eq!(tr("Untranslated string"), "Untranslated string");

        set_language("de");
        assert_eq!(tr("Settings"), "Einstellungen");
        assert_eq!(tr("Start Game"), "Spiel starten");

        set_language("fr");
        assert_eq!(tr("Settings"), "Paramètres");
        assert_eq!(tr("Start Game"), "Lancer le jeu");

        set_language("en");
        assert_eq!(tr("Settings"), "Settings");
    }
}
