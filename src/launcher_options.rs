use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::model::{LauncherEnvironment, LauncherOptionsView};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SavedServer {
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Optional `ts3server://...` URI to auto-connect TeamSpeak 3 when joining.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teamspeak_url: Option<String>,
    /// Server-side or optional mods ignored for this server's compatibility checks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored_mods: Vec<String>,
}

impl SavedServer {
    /// Adds `mod_name` to this server's ignore list if not already present.
    pub fn ignore_mod(&mut self, mod_name: &str) -> bool {
        let trimmed = mod_name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let key = crate::server_query::normalize_mod_name(trimmed);
        let exists = self.ignored_mods.iter().any(|existing| {
            existing.eq_ignore_ascii_case(trimmed)
                || (!key.is_empty() && crate::server_query::normalize_mod_name(existing) == key)
        });
        if exists {
            return false;
        }
        self.ignored_mods.push(trimmed.to_owned());
        true
    }

    /// Removes `mod_name` from this server's ignore list if present.
    pub fn unignore_mod(&mut self, mod_name: &str) -> bool {
        let trimmed = mod_name.trim();
        let key = crate::server_query::normalize_mod_name(trimmed);
        let before = self.ignored_mods.len();
        self.ignored_mods.retain(|existing| {
            !existing.eq_ignore_ascii_case(trimmed)
                && (key.is_empty() || crate::server_query::normalize_mod_name(existing) != key)
        });
        self.ignored_mods.len() != before
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LauncherSettings {
    pub profile: Option<String>,
    /// Chosen by hand. `None` uses the installation Steam reports.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_directory: Option<String>,
    /// Windows only: Proton's BattlEye needs Steam itself to start the game.
    pub battleye: bool,
    pub no_launcher: bool,
    pub no_splash: bool,
    pub skip_intro: bool,
    pub no_pause: bool,
    pub show_script_errors: bool,
    pub world_empty: bool,
    pub file_patching: bool,
    pub check_signatures: bool,
    pub enable_ht: bool,
    pub huge_pages: bool,
    pub cpu_count: Option<u8>,
    pub ex_threads: Option<u8>,
    pub max_memory: Option<u32>,
    pub max_vram: Option<u32>,
    pub malloc: Option<String>,
    /// At most one of these three; see `keep_one_display_mode`. The first two are not
    /// startup parameters but go through `display_mode`.
    pub fullscreen: bool,
    pub borderless: bool,
    pub windowed: bool,
    pub no_logs: bool,
    pub headless_client: bool,
    pub close_on_launch: bool,
    pub check_repositories_on_start: bool,
    /// Ask GitHub for a newer Stepoff on every start.
    pub check_for_updates: bool,
    /// Linux only: automatically launch TeamSpeak 3 in Arma's prefix on Start Game.
    pub launch_teamspeak_with_arma: bool,
    /// Scan `mpmissions` in addition to `missions` for the Launch Target Eden picker.
    pub include_mp_missions: bool,
    /// Automatically add `-showScriptErrors` and `-filePatching` when launching
    /// a local Eden Editor mission (never added when joining online servers).
    pub auto_dev_flags_for_eden: bool,
    /// Store server and repository passwords in the OS keyring when available.
    pub use_keyring: bool,
    /// Send a desktop notification when a repository sync finishes.
    pub notify_on_sync_complete: bool,
    /// Optional repository download speed cap in KB/s (`None` or `0` = unlimited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_download_kbps: Option<u32>,
    /// Optional maximum concurrent repository downloads (`1..=16`, `None` = 16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_parallel_downloads: Option<u8>,
    /// Display language code (e.g. `"en"`, `"nl"`, `"de"`, or a custom TOML file stem).
    pub language: String,
    pub player_profiles: Vec<String>,
    pub servers: Vec<SavedServer>,
    pub selected_server_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_port: Option<u16>,
    pub extra_arguments: Vec<String>,
    /// Recently used Additional Parameters strings (newest first, max 8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_extra_arguments: Vec<String>,
    /// User-pinned Additional Parameters snippets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_extra_arguments: Vec<String>,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            profile: None,
            game_directory: None,
            battleye: false,
            no_launcher: true,
            no_splash: true,
            skip_intro: true,
            no_pause: false,
            show_script_errors: false,
            world_empty: false,
            file_patching: false,
            check_signatures: false,
            enable_ht: false,
            huge_pages: false,
            cpu_count: None,
            ex_threads: None,
            max_memory: None,
            max_vram: None,
            malloc: None,
            fullscreen: false,
            borderless: false,
            windowed: false,
            no_logs: false,
            headless_client: false,
            close_on_launch: false,
            check_repositories_on_start: false,
            check_for_updates: true,
            launch_teamspeak_with_arma: false,
            include_mp_missions: true,
            auto_dev_flags_for_eden: false,
            use_keyring: true,
            notify_on_sync_complete: true,
            max_download_kbps: None,
            max_parallel_downloads: None,
            language: "en".into(),
            player_profiles: Vec::new(),
            servers: Vec::new(),
            selected_server_id: None,
            server_address: None,
            server_port: None,
            extra_arguments: Vec::new(),
            recent_extra_arguments: Vec::new(),
            pinned_extra_arguments: Vec::new(),
        }
    }
}

impl LauncherSettings {
    /// Makes the display modes exclude each other after one was ticked.
    pub fn keep_one_display_mode(&mut self, before: &Self) {
        let fullscreen = self.fullscreen && !before.fullscreen;
        let borderless = self.borderless && !before.borderless;
        let windowed = self.windowed && !before.windowed;
        if fullscreen || borderless || windowed {
            self.fullscreen = fullscreen;
            self.borderless = borderless;
            self.windowed = windowed;
        }
    }

    /// These settings with the startup options of `other`. The game folder,
    /// servers, known players and Stepoff's own behaviour are kept.
    pub fn with_startup_options(&self, other: &Self) -> Self {
        let own = self.clone();
        Self {
            profile: own.profile,
            game_directory: own.game_directory,
            close_on_launch: own.close_on_launch,
            check_repositories_on_start: own.check_repositories_on_start,
            check_for_updates: own.check_for_updates,
            launch_teamspeak_with_arma: own.launch_teamspeak_with_arma,
            include_mp_missions: own.include_mp_missions,
            auto_dev_flags_for_eden: own.auto_dev_flags_for_eden,
            use_keyring: own.use_keyring,
            notify_on_sync_complete: own.notify_on_sync_complete,
            max_download_kbps: own.max_download_kbps,
            max_parallel_downloads: own.max_parallel_downloads,
            language: own.language,
            player_profiles: own.player_profiles,
            servers: own.servers,
            selected_server_id: own.selected_server_id,
            server_address: own.server_address,
            server_port: own.server_port,
            recent_extra_arguments: own.recent_extra_arguments,
            pinned_extra_arguments: own.pinned_extra_arguments,
            ..other.clone()
        }
    }

    /// Records a non-empty Additional Parameters snippet into recent history (max 8).
    pub fn record_extra_arguments(&mut self, value: &str) {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_extra_arguments.retain(|item| item != trimmed);
        self.recent_extra_arguments.insert(0, trimmed.to_owned());
        self.recent_extra_arguments.truncate(8);
    }

    /// Pins or unpins an Additional Parameters snippet.
    pub fn toggle_pin_extra_arguments(&mut self, value: &str) {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(pos) = self
            .pinned_extra_arguments
            .iter()
            .position(|item| item == trimmed)
        {
            self.pinned_extra_arguments.remove(pos);
        } else {
            self.pinned_extra_arguments.insert(0, trimmed.to_owned());
        }
    }

    /// Removes a snippet from both recent and pinned lists.
    pub fn remove_extra_arguments_entry(&mut self, value: &str) {
        self.recent_extra_arguments.retain(|item| item != value);
        self.pinned_extra_arguments.retain(|item| item != value);
    }
}

pub fn view() -> Result<LauncherOptionsView, String> {
    build_view(load()?, crate::steam::discover_arma().as_ref())
}

pub fn preview(settings: LauncherSettings) -> Result<LauncherOptionsView, String> {
    build_view(settings, crate::steam::discover_arma().as_ref())
}

pub fn preview_with(
    settings: LauncherSettings,
    installation: Option<&crate::steam::ArmaInstallation>,
) -> Result<LauncherOptionsView, String> {
    build_view(settings, installation)
}

pub fn save(settings: LauncherSettings) -> Result<LauncherOptionsView, String> {
    validate(&settings)?;
    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    let persisted = protect_server_passwords(&settings);
    crate::persistence::save(&path, &persisted)?;
    build_view(settings, crate::steam::discover_arma().as_ref())
}

/// Checks settings without saving them.
pub fn check(settings: &LauncherSettings) -> Result<(), String> {
    validate(settings)
}

/// Saves without rebuilding the view, which walks the user's documents.
pub fn store(settings: &LauncherSettings) -> Result<(), String> {
    validate(settings)?;
    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    let persisted = protect_server_passwords(settings);
    crate::persistence::save(&path, &persisted)
}

pub fn reset() -> Result<LauncherOptionsView, String> {
    save(LauncherSettings::default())
}

pub(crate) fn load() -> Result<LauncherSettings, String> {
    let mut settings: LauncherSettings = crate::persistence::load(&config_path()?)?;
    for server in &mut settings.servers {
        if let Some(stored) = server.password.as_deref() {
            server.password = crate::secrets::resolve_password(stored);
        }
    }
    if settings.player_profiles.is_empty()
        && let Some(profile) = settings.profile.take()
    {
        settings.player_profiles.push(profile);
    }
    if settings.servers.is_empty()
        && let Some(address) = settings.server_address.take()
    {
        settings.servers.push(SavedServer {
            id: "imported-server".into(),
            name: "Saved server".into(),
            address,
            port: settings.server_port.take().unwrap_or(2302),
            password: None,
            teamspeak_url: None,
            ignored_mods: Vec::new(),
        });
        settings.selected_server_id = Some("imported-server".into());
    }
    validate(&settings)?;
    Ok(settings)
}

fn build_view(
    settings: LauncherSettings,
    installation: Option<&crate::steam::ArmaInstallation>,
) -> Result<LauncherOptionsView, String> {
    validate(&settings)?;
    let executable = installation
        .map(|item| item.game_directory.join("arma3_x64.exe"))
        .filter(|path| path.is_file());
    let profiles = discover_all_profiles(&settings, installation);
    let environment = LauncherEnvironment {
        game_directory: installation.map(|item| path_string(&item.game_directory)),
        executable: executable.as_ref().map(|path| path_string(path)),
        #[cfg(windows)]
        prefix_directory: None,
        #[cfg(target_os = "linux")]
        prefix_directory: installation.map(|item| path_string(&item.prefix_directory)),
        #[cfg(windows)]
        selected_proton: None,
        #[cfg(target_os = "linux")]
        selected_proton: crate::steam::selected_proton(),
        profiles,
    };
    let arguments = arguments(&settings);
    let command_preview = format_command(environment.executable.as_deref(), &arguments);
    Ok(LauncherOptionsView {
        settings,
        environment,
        arguments,
        command_preview,
    })
}

pub(crate) fn format_command(executable: Option<&str>, arguments: &[String]) -> String {
    let executable = executable.unwrap_or("<arma3_x64.exe>");
    #[cfg(windows)]
    let command_prefix = vec!["&".into(), shell_preview(executable)];
    #[cfg(target_os = "linux")]
    let command_prefix = {
        let mut prefix = crate::protontricks::preview_prefix("107410");
        prefix.push(shell_preview(executable));
        prefix
    };
    command_prefix
        .into_iter()
        .chain(arguments.iter().map(|argument| shell_preview(argument)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Allocators shipped in the game's `Dll` folder, as `-malloc=` expects them.
pub fn allocators(game_directory: &str) -> Vec<String> {
    let mut names = std::fs::read_dir(Path::new(game_directory).join("Dll"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".dll")?;
            (stem.contains("malloc") && stem.ends_with("_x64")).then(|| stem.to_owned())
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

pub(crate) fn arguments(settings: &LauncherSettings) -> Vec<String> {
    let mut args = Vec::new();
    for (enabled, flag) in [
        (settings.no_launcher, "-noLauncher"),
        (settings.no_splash, "-noSplash"),
        (settings.skip_intro, "-skipIntro"),
        (settings.no_pause, "-noPause"),
        (settings.show_script_errors, "-showScriptErrors"),
        (settings.file_patching, "-filePatching"),
        (settings.check_signatures, "-checkSignatures"),
        (settings.enable_ht, "-enableHT"),
        (settings.huge_pages, "-hugePages"),
        (settings.windowed, "-window"),
        (settings.no_logs, "-noLogs"),
        (settings.headless_client, "-client"),
    ] {
        if enabled {
            args.push(flag.into());
        }
    }
    if settings.world_empty {
        args.push("-world=empty".into());
    }
    if let Some(value) = settings.cpu_count {
        args.push(format!("-cpuCount={value}"));
    }
    if let Some(value) = settings.ex_threads {
        args.push(format!("-exThreads={value}"));
    }
    if let Some(value) = settings.max_memory {
        args.push(format!("-maxMem={value}"));
    }
    if let Some(value) = settings.max_vram {
        args.push(format!("-maxVRAM={value}"));
    }
    if let Some(value) = &settings.malloc {
        args.push(format!("-malloc={value}"));
    }
    args.extend(settings.extra_arguments.iter().cloned());
    args
}

/// Splits on spaces, keeping `"quoted parts"` together. Nothing here reaches a
/// shell: every argument is handed to the game separately.
pub(crate) fn split_arguments(value: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for character in value.chars() {
        match character {
            '"' => quoted = !quoted,
            character if character.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    arguments.push(std::mem::take(&mut current));
                }
            }
            character => current.push(character),
        }
    }
    if !current.is_empty() {
        arguments.push(current);
    }
    arguments
}

fn validate(settings: &LauncherSettings) -> Result<(), String> {
    if settings
        .game_directory
        .as_ref()
        .is_some_and(|path| !Path::new(path).is_absolute())
    {
        return Err("the Arma 3 folder must be a full path".into());
    }
    if settings.cpu_count == Some(0) {
        return Err("CPU count must be greater than zero".into());
    }
    if settings.ex_threads.is_some_and(|value| value > 7) {
        return Err("Extra threads must be between 0 and 7".into());
    }
    if settings.max_memory.is_some_and(|value| value < 512) {
        return Err("Maximum memory must be at least 512 MB".into());
    }
    if settings.max_vram.is_some_and(|value| value < 128) {
        return Err("Maximum video memory must be at least 128 MB".into());
    }
    if settings
        .max_parallel_downloads
        .is_some_and(|value| !(1..=16).contains(&value))
    {
        return Err("Parallel downloads must be between 1 and 16".into());
    }
    if settings.malloc.as_ref().is_some_and(|value| {
        value.is_empty()
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    }) {
        return Err("invalid memory allocator name".into());
    }
    if let Some(profile) = &settings.profile {
        validate_profile(profile)?;
    }
    let mut profile_names = std::collections::HashSet::new();
    for profile in &settings.player_profiles {
        validate_profile(profile)?;
        if !profile_names.insert(profile.to_ascii_lowercase()) {
            return Err("player profile names must be unique".into());
        }
    }
    let mut server_ids = std::collections::HashSet::new();
    for server in &settings.servers {
        if server.id.is_empty()
            || server.id.len() > 64
            || !server
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || !server_ids.insert(server.id.as_str())
        {
            return Err("saved servers must have unique valid IDs".into());
        }
        if server.name.trim().is_empty()
            || server.name.trim() != server.name
            || server.name.chars().count() > 80
            || server.name.chars().any(char::is_control)
        {
            return Err("server name must contain 1 to 80 characters".into());
        }
        if server.address.trim().is_empty()
            || server.address.len() > 253
            || server.address.contains(['\0', ' ', ';', '/', '\\'])
        {
            return Err(format!("invalid address for server {}", server.name));
        }
        if server.port == 0 {
            return Err(format!("invalid port for server {}", server.name));
        }
        if server.password.as_ref().is_some_and(|password| {
            password.is_empty() || password.len() > 128 || password.chars().any(char::is_control)
        }) {
            return Err(format!("invalid password for server {}", server.name));
        }
        if let Some(ts) = server.teamspeak_url.as_deref() {
            normalize_teamspeak_url(ts)?;
        }
        for ignored in &server.ignored_mods {
            if ignored.trim().is_empty()
                || ignored.chars().count() > 128
                || ignored.chars().any(char::is_control)
            {
                return Err(format!(
                    "invalid ignored mod name for server {}",
                    server.name
                ));
            }
        }
    }
    if settings
        .selected_server_id
        .as_ref()
        .is_some_and(|id| !server_ids.contains(id.as_str()))
    {
        return Err("selected server no longer exists".into());
    }
    for argument in &settings.extra_arguments {
        let value = argument.trim();
        let lower = value.to_ascii_lowercase();
        if value.is_empty()
            || value.len() > 512
            || value.contains(['\0', '\n', '\r'])
            || lower == "-mod"
            || lower.starts_with("-mod=")
            || lower == "-usebe"
            || lower.contains("battleye")
        {
            return Err(format!("unsafe or invalid custom argument: {value}"));
        }
    }
    Ok(())
}

pub fn normalize_teamspeak_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("TeamSpeak address is empty".into());
    }
    if trimmed.len() > 512
        || trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err("TeamSpeak address contains invalid characters".into());
    }
    let normalized = if trimmed.contains("://") {
        if !trimmed
            .get(..12)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ts3server://"))
        {
            return Err("TeamSpeak link must start with ts3server://".into());
        }
        trimmed.to_owned()
    } else {
        format!("ts3server://{trimmed}")
    };
    let parsed = url::Url::parse(&normalized)
        .map_err(|_| "TeamSpeak address is not a valid ts3server:// URL".to_owned())?;
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err("TeamSpeak address has no host".into());
    }
    Ok(normalized)
}

pub(crate) fn validate_profile(profile: &str) -> Result<(), String> {
    let trimmed = profile.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed != profile
        || profile.chars().count() > 64
        || profile.chars().any(char::is_control)
        || profile.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', ';'])
        || matches!(trimmed, "." | "..")
        || trimmed.ends_with('.')
        || lower.ends_with(".vars")
        || lower.ends_with(".3den")
    {
        return Err("player name contains characters Arma cannot use".into());
    }
    Ok(())
}

/// Discovers Arma 3 player profiles across all candidate `Documents` locations
/// (including Windows 11 OneDrive/redirected `Documents` and Proton user folders)
/// as well as any custom `-profiles=<dir>` path in Additional Parameters.
fn discover_all_profiles(
    settings: &LauncherSettings,
    installation: Option<&crate::steam::ArmaInstallation>,
) -> Vec<String> {
    let mut documents = Vec::new();
    #[cfg(windows)]
    {
        let _ = installation;
        documents.extend(crate::display_mode::documents_windows());
    }
    #[cfg(target_os = "linux")]
    if let Some(item) = installation {
        let users_dir = item.prefix_directory.join("pfx/drive_c/users");
        if let Ok(entries) = std::fs::read_dir(&users_dir) {
            for entry in entries.filter_map(Result::ok) {
                if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                let user_dir = entry.path();
                for docs in ["Documents", "My Documents"] {
                    documents.push(user_dir.join(docs));
                }
            }
        }
    }

    let custom_dirs: Vec<PathBuf> = settings
        .extra_arguments
        .iter()
        .filter_map(|arg| {
            let (flag, value) = arg.split_once('=')?;
            flag.eq_ignore_ascii_case("-profiles")
                .then(|| value.trim().trim_matches('"'))
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        })
        .collect();

    discover_profiles_in(&documents, &custom_dirs)
}

fn discover_profiles_in(
    documents_dirs: &[PathBuf],
    custom_profile_dirs: &[PathBuf],
) -> Vec<String> {
    let mut profiles = Vec::new();
    for docs in documents_dirs {
        profiles.extend(discover_profiles(docs));
    }
    for custom in custom_profile_dirs {
        if custom.is_dir() {
            profiles.extend(scan_profile_root(custom));
        }
    }
    dedup_profiles(profiles)
}

/// Walks only Arma 3's profile folders under a `Documents` directory so large
/// user document trees or OneDrive folders are never crawled.
fn discover_profiles(documents_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(documents_dir) else {
        return Vec::new();
    };
    let mut profiles = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.eq_ignore_ascii_case("Arma 3")
            || name.eq_ignore_ascii_case("Arma 3 - Other Profiles")
        {
            profiles.extend(scan_profile_root(&entry.path()));
        }
    }
    dedup_profiles(profiles)
}

fn scan_profile_root(dir: &Path) -> Vec<String> {
    WalkDir::new(dir)
        .max_depth(3)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| profile_name(entry.path()))
        .collect()
}

fn dedup_profiles(mut profiles: Vec<String>) -> Vec<String> {
    profiles.sort_by(|left, right| {
        left.to_ascii_lowercase()
            .cmp(&right.to_ascii_lowercase())
            .then_with(|| left.cmp(right))
    });
    let mut seen = std::collections::HashSet::new();
    profiles.retain(|item| seen.insert(item.to_ascii_lowercase()));
    profiles
}

fn profile_name(path: &Path) -> Option<String> {
    let file_name = path.file_name()?.to_str()?;
    let suffix = ".Arma3Profile";
    let cut = file_name.len().checked_sub(suffix.len())?;
    let encoded = file_name.get(..cut)?;
    if encoded.is_empty() || !file_name.get(cut..)?.eq_ignore_ascii_case(suffix) {
        return None;
    }
    let lower = encoded.to_ascii_lowercase();
    if lower.ends_with(".vars") || lower.ends_with(".3den") {
        return None;
    }
    decode_profile_name(encoded)
}

pub(crate) fn decode_profile_name(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (
                (bytes[index + 1] as char).to_digit(16),
                (bytes[index + 2] as char).to_digit(16),
            )
        {
            decoded.push((high * 16 + low) as u8);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded)
        .ok()
        .filter(|name| !name.is_empty())
}

fn config_path() -> Result<PathBuf, String> {
    crate::persistence::config_path("launcher.toml")
}

fn protect_server_passwords(settings: &LauncherSettings) -> LauncherSettings {
    let mut copy = settings.clone();
    for server in &mut copy.servers {
        let key = crate::secrets::server_key(&server.id);
        match server.password.as_deref() {
            Some(plain) if !plain.is_empty() => {
                server.password = Some(crate::secrets::protect_password(
                    &key,
                    plain,
                    settings.use_keyring,
                ));
            }
            _ => {
                let _ = crate::secrets::delete(&key);
            }
        }
    }
    copy
}
fn path_string(path: &Path) -> String {
    #[cfg(windows)]
    {
        crate::game_launch::clean_windows_path(&path.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        path.to_string_lossy().into_owned()
    }
}
#[cfg(windows)]
fn shell_preview(value: &str) -> String {
    format!("'{}'", value.replace(char::from(39), "''"))
}

#[cfg(target_os = "linux")]
fn shell_preview(value: &str) -> String {
    if value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-_=./:".contains(&byte))
    {
        value.into()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::{LauncherSettings, SavedServer, arguments, profile_name, validate};
    use std::path::Path;
    #[test]
    fn settings_written_before_display_mode_was_removed_still_load() {
        // displayMode was dropped in 0.3.2. Files on disk still carry it, and
        // losing this tolerance would take the user's servers and profiles with it.
        let existing = r#"
displayMode = "borderless_window"
noLauncher = true
playerProfiles = ["Rifleman"]

[[servers]]
id = "1f0a0c1e-0000-4000-8000-000000000000"
name = "Unit server"
address = "play.example.org"
port = 2302
"#;
        let settings: LauncherSettings =
            toml::from_str(existing).expect("settings from an earlier version must still parse");
        assert!(settings.no_launcher);
        assert_eq!(settings.player_profiles, vec!["Rifleman".to_string()]);
        assert_eq!(settings.servers.len(), 1);
        assert!(!arguments(&settings).contains(&"-window".into()));
    }

    #[test]
    fn launch_arguments_leave_the_game_window_settings_alone() {
        let settings = LauncherSettings::default();
        let args = arguments(&settings);
        assert!(!args.contains(&"-window".into()));
        assert!(args.contains(&"-noSplash".into()));
    }
    #[test]
    fn rejects_mod_and_battleye_overrides() {
        for value in ["-mod=@x", "-useBE", "-BattlEye"] {
            let settings = LauncherSettings {
                extra_arguments: vec![value.into()],
                ..Default::default()
            };
            assert!(validate(&settings).is_err());
        }
    }
    #[test]
    fn hides_companion_profile_files_and_decodes_names() {
        assert_eq!(
            profile_name(Path::new("Test%20Player.Arma3Profile")).as_deref(),
            Some("Test Player")
        );
        assert_eq!(
            profile_name(Path::new("100%Ready.Arma3Profile")).as_deref(),
            Some("100%Ready")
        );
        assert!(profile_name(Path::new("steamuser.vars.Arma3Profile")).is_none());
        assert!(profile_name(Path::new("steamuser.3den.Arma3Profile")).is_none());
    }

    #[test]
    fn discovers_profiles_across_redirected_documents_and_custom_profiles_dir() {
        let temp = tempfile::tempdir().unwrap();
        let empty_docs = temp.path().join("Documents");
        let onedrive_docs = temp.path().join("OneDrive/Documents");
        let custom_dir = temp.path().join("CustomProfiles");

        // Standard Documents has only a differently-cased duplicate of `arman`;
        // the real profiles live in redirected OneDrive Documents (Windows 11
        // Known Folder Move) and a custom `-profiles=` folder.
        let dup = empty_docs.join("Arma 3 - Other Profiles/Arman/Arman.Arma3Profile");
        std::fs::create_dir_all(dup.parent().unwrap()).unwrap();
        std::fs::write(dup, "").unwrap();
        for rel in [
            "Arma 3/maxwa.Arma3Profile",
            "Arma 3/maxwa.vars.Arma3Profile",
            "arma 3 - other profiles/arman/arman.Arma3Profile",
            "arma 3 - other profiles/Max%20W/Max%20W.Arma3Profile",
        ] {
            let full = onedrive_docs.join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, "").unwrap();
        }
        let custom_profile = custom_dir.join("Users/zeus/zeus.Arma3Profile");
        std::fs::create_dir_all(custom_profile.parent().unwrap()).unwrap();
        std::fs::write(custom_profile, "").unwrap();

        let found = super::discover_profiles_in(&[empty_docs, onedrive_docs], &[custom_dir]);
        assert_eq!(found, vec!["Arman", "Max W", "maxwa", "zeus"]);
    }
    #[test]
    fn rejects_names_that_collide_with_companion_files() {
        let settings = LauncherSettings {
            profile: Some("Player.vars".into()),
            ..Default::default()
        };
        assert!(validate(&settings).is_err());
    }
    #[test]
    fn saved_server_does_not_become_a_persistent_launch_argument() {
        let settings = LauncherSettings {
            servers: vec![SavedServer {
                id: "unit".into(),
                name: "Unit server".into(),
                address: "play.example.org".into(),
                port: 2302,
                password: None,
                teamspeak_url: None,
                ignored_mods: Vec::new(),
            }],
            selected_server_id: Some("unit".into()),
            ..Default::default()
        };
        let args = arguments(&settings);
        assert!(!args.iter().any(|arg| arg.starts_with("-connect=")));
    }

    #[test]
    fn saved_server_ignored_mods_dedup_persist_and_validate() {
        let mut server = SavedServer {
            id: "lowtac".into(),
            name: "Lowtac".into(),
            address: "games.example.org".into(),
            port: 2302,
            password: None,
            teamspeak_url: None,
            ignored_mods: Vec::new(),
        };
        assert!(server.ignore_mod("OCAP"));
        assert!(!server.ignore_mod("ocap"));
        assert!(!server.ignore_mod("@OCAP"));
        assert!(server.ignore_mod("Deformer"));
        assert_eq!(server.ignored_mods, vec!["OCAP", "Deformer"]);

        let settings = LauncherSettings {
            servers: vec![server.clone()],
            ..Default::default()
        };
        validate(&settings).unwrap();
        let encoded = toml::to_string_pretty(&settings).unwrap();
        assert!(encoded.contains("ignoredMods"));
        let decoded: LauncherSettings = toml::from_str(&encoded).unwrap();
        assert_eq!(decoded.servers[0].ignored_mods, vec!["OCAP", "Deformer"]);

        assert!(server.unignore_mod("@ocap"));
        assert_eq!(server.ignored_mods, vec!["Deformer"]);

        // Control characters in ignoredMods are rejected.
        let mut bad = settings;
        bad.servers[0].ignored_mods.push("bad\nmod".into());
        assert!(validate(&bad).is_err());
    }
}
