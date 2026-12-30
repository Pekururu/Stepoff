//! Cross-platform detection, live TeamSpeak 3 process checks, and safe
//! one-click installation of Arma 3 TeamSpeak 3 radio plugins (TFAR, ACRE2,
//! and TRE) on both Windows and Linux (Proton prefix).

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use sha2::{Digest, Sha256};

use crate::{
    model::{DetectedVoicePlugin, VoiceModKind, VoicePluginState},
    sources::DiscoveredAddon,
};

const MAX_PLUGIN_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PLUGIN_ARCHIVE_FILES: usize = 2_000;

const TS3_EXECUTABLES: [&str; 2] = ["ts3client_win64.exe", "ts3client_win32.exe"];

const KNOWN_RADIO_DLLS: [(&str, VoiceModKind); 3] = [
    ("task_force_radio_win64.dll", VoiceModKind::Tfar),
    ("acre2_win64.dll", VoiceModKind::Acre2),
    ("tre_win64.dll", VoiceModKind::Tre),
];

#[derive(Clone, Debug)]
enum Payload {
    /// A `.ts3_plugin` ZIP archive (e.g. `task_force_radio.ts3_plugin`).
    Archive {
        path: PathBuf,
        dll_name: String,
        dll_entry: String,
    },
    /// One or more `.dll` files in a mod subfolder (e.g. `@ACRE2/plugin/acre2_win64.dll`).
    LooseDll {
        primary: PathBuf,
        dll_name: String,
        companions: Vec<PathBuf>,
    },
}

#[derive(Clone, Debug)]
pub struct PluginInstallOutcome {
    pub kind: VoiceModKind,
    pub mod_name: String,
    pub other_installed: Vec<VoiceModKind>,
}

/// TeamSpeak 3 user plugins directory inside a Linux Proton prefix.
#[cfg(target_os = "linux")]
pub fn ts3_plugins_dir(prefix: &Path) -> PathBuf {
    prefix.join("pfx/drive_c/users/steamuser/AppData/Roaming/TS3Client/plugins")
}

/// Platform-appropriate TeamSpeak 3 user plugins directory (`TS3Client/plugins`).
pub fn current_plugins_dir() -> Option<PathBuf> {
    Some(crate::ts3_theme::ts3_config_dir()?.join("plugins"))
}

/// Returns `true` if a live TeamSpeak 3 client process is currently running.
///
/// On Linux this checks `/proc/<pid>/status` (ignoring zombie/dead processes)
/// and matches only the executable basename in `argv[0]`, so wrapper tools such
/// as `protontricks-launch` or shells mentioning `ts3client_win64.exe` as an
/// argument never cause false positives.
pub fn teamspeak_running() -> bool {
    #[cfg(target_os = "linux")]
    {
        fs::read_dir("/proc")
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|entry| {
                let name = entry.file_name();
                if !name
                    .to_string_lossy()
                    .bytes()
                    .all(|byte| byte.is_ascii_digit())
                {
                    return false;
                }
                let proc_dir = entry.path();
                // Check `cmdline` first so we only open `/proc/<pid>/status` on
                // matching processes instead of every process on the system.
                let Ok(cmdline) = fs::read(proc_dir.join("cmdline")) else {
                    return false;
                };
                if !matches_argv0(&cmdline, &TS3_EXECUTABLES) {
                    return false;
                }
                let Ok(status) = fs::read_to_string(proc_dir.join("status")) else {
                    return false;
                };
                matches_live_proc(&status, &cmdline, &TS3_EXECUTABLES)
            })
    }
    #[cfg(windows)]
    {
        crate::game_launch::any_process_running(&TS3_EXECUTABLES)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        false
    }
}

#[cfg(any(target_os = "linux", test))]
fn matches_argv0(cmdline: &[u8], expected: &[&str]) -> bool {
    let Some(argv0) = cmdline.split(|&byte| byte == 0).next() else {
        return false;
    };
    if argv0.is_empty() {
        return false;
    }
    let argv0 = String::from_utf8_lossy(argv0);
    let exe = argv0.rsplit(['/', '\\']).next().unwrap_or("");
    expected
        .iter()
        .any(|wanted| exe.eq_ignore_ascii_case(wanted))
}

#[cfg(any(target_os = "linux", test))]
fn matches_live_proc(status: &str, cmdline: &[u8], expected: &[&str]) -> bool {
    let is_live = status
        .lines()
        .find_map(|line| line.strip_prefix("State:"))
        .and_then(|rest| rest.trim_start().chars().next())
        .is_some_and(|state| !matches!(state, 'Z' | 'X'));
    is_live && matches_argv0(cmdline, expected)
}

/// Locates the native Windows TeamSpeak 3 executable when installed: in the
/// default folders, or else wherever the registry says it is.
#[cfg(windows)]
pub fn windows_teamspeak_exe() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .find_map(|root| {
            let folder = root.join("TeamSpeak 3 Client");
            TS3_EXECUTABLES
                .iter()
                .map(|exe| folder.join(exe))
                .find(|path| path.is_file())
        })
        .or_else(|| {
            registry_values()
                .iter()
                .find_map(|value| teamspeak_exe_from(value))
        })
}

/// The TeamSpeak 3 executable a registry value points to. The value is the
/// install folder, or a program in it, maybe in quotes and with arguments.
#[cfg(any(windows, test))]
fn teamspeak_exe_from(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .unwrap_or(value);
    let lower = value.to_ascii_lowercase();
    let named = TS3_EXECUTABLES.iter().find_map(|exe| {
        let end = lower.find(exe)? + exe.len();
        Some(PathBuf::from(&value[..end]))
    });
    let path = Path::new(value);
    named
        .into_iter()
        .chain(
            [Some(path), path.parent()]
                .into_iter()
                .flatten()
                .flat_map(|folder| TS3_EXECUTABLES.iter().map(|exe| folder.join(exe))),
        )
        .find(|path| path.is_absolute() && path.is_file())
}

/// Registry values that can tell where TeamSpeak 3 is: what its installer wrote,
/// and the program that opens `ts3server://` links.
#[cfg(windows)]
fn registry_values() -> Vec<String> {
    const CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const INSTALL: &str = r"SOFTWARE\TeamSpeak 3 Client";
    const UNINSTALL: &str =
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TeamSpeak 3 Client";
    const LINKS: &str = r"SOFTWARE\Classes\ts3server\shell\open\command";

    let mut values = Vec::new();
    for root in [LOCAL_MACHINE, CURRENT_USER] {
        for (key, name) in [
            (INSTALL, ""),
            (UNINSTALL, "InstallLocation"),
            (UNINSTALL, "DisplayIcon"),
            (UNINSTALL, "UninstallString"),
            (LINKS, ""),
        ] {
            for wow64_32 in [false, true] {
                values.extend(registry_string(root, key, name, wow64_32));
            }
        }
    }
    values
}

/// Reads a text value; an empty `name` is the key's default value. Asks Windows
/// directly because `reg.exe` garbles folder names outside the console codepage.
#[cfg(windows)]
fn registry_string(root: isize, key: &str, name: &str, wow64_32: bool) -> Option<String> {
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const RRF_SUBKEY_WOW6464KEY: u32 = 0x0001_0000;
    const RRF_SUBKEY_WOW6432KEY: u32 = 0x0002_0000;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            hkey: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut core::ffi::c_void,
            size: *mut u32,
        ) -> i32;
    }

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(key), wide(name));
    let view = if wow64_32 {
        RRF_SUBKEY_WOW6432KEY
    } else {
        RRF_SUBKEY_WOW6464KEY
    };
    let mut buffer = vec![0_u16; 2048];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: both names end in NUL, and `size` is the size of `buffer` in bytes.
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | view,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let end = buffer.iter().position(|&unit| unit == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&buffer[..end]))
}

/// Launches TeamSpeak 3 on Windows directly, or inside Arma's Proton prefix on Linux.
pub fn launch_teamspeak_cross_platform() -> Result<(), String> {
    launch_teamspeak_with_url(None)
}

/// Launches TeamSpeak 3 (or hands off a `ts3server://` connect URI to an already
/// running TeamSpeak 3 instance) on both Windows and Linux.
pub fn launch_teamspeak_with_url(url: Option<&str>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        crate::voice::launch_teamspeak_with_url(url).map(|_| ())
    }
    #[cfg(windows)]
    {
        let exe = windows_teamspeak_exe().ok_or_else(|| "TeamSpeak 3 was not found.".to_owned())?;
        let mut command = std::process::Command::new(&exe);
        if let Some(ts_url) = url.filter(|u| !u.trim().is_empty()) {
            command.arg(ts_url.trim());
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("could not start TeamSpeak 3: {error}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = url;
        Err("TeamSpeak launching is not supported on this platform".into())
    }
}

/// Starts TeamSpeak 3 if it is installed and not already running, or connects
/// it to `url` when a `ts3server://` address is provided.
pub fn launch_if_installed_and_stopped_with_url(url: Option<&str>) -> Result<bool, String> {
    let has_url = url.is_some_and(|u| !u.trim().is_empty());
    if has_url {
        #[cfg(target_os = "linux")]
        {
            if !crate::voice::status().teamspeak_installed {
                return Ok(false);
            }
            crate::voice::launch_teamspeak_with_url(url)?;
            return Ok(true);
        }
        #[cfg(windows)]
        {
            if windows_teamspeak_exe().is_none() {
                return Ok(false);
            }
            launch_teamspeak_with_url(url)?;
            return Ok(true);
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            return Ok(false);
        }
    }
    launch_if_installed_and_stopped()
}

/// Starts TeamSpeak 3 if it is installed and not already running.
pub fn launch_if_installed_and_stopped() -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        crate::voice::launch_if_installed_and_stopped()
    }
    #[cfg(windows)]
    {
        if windows_teamspeak_exe().is_none() || teamspeak_running() {
            return Ok(false);
        }
        launch_teamspeak_cross_platform()?;
        Ok(true)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Ok(false)
    }
}

/// Scans discovered Arma 3 addons for TFAR, ACRE2, and TRE payloads against
/// the platform's active TeamSpeak 3 plugins directory.
pub fn detect_current(addons: &[DiscoveredAddon]) -> Vec<DetectedVoicePlugin> {
    let Some(plugins_dir) = current_plugins_dir() else {
        return Vec::new();
    };
    detect_in_dir(&plugins_dir, addons)
}

/// Scans discovered Arma 3 addons for TFAR, ACRE2, and TRE payloads and checks
/// whether each plugin is installed and up to date in `plugins_dir`.
pub fn detect_in_dir(plugins_dir: &Path, addons: &[DiscoveredAddon]) -> Vec<DetectedVoicePlugin> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();

    for addon in addons {
        let mod_path = Path::new(&addon.path);
        let Some((kind, payload)) = detect_mod_payload(mod_path) else {
            continue;
        };
        if !seen.insert((kind, addon.path.clone())) {
            continue;
        }
        let (source_file, plugin_dll) = match &payload {
            Payload::Archive { path, dll_name, .. } => {
                (path.to_string_lossy().into_owned(), dll_name.clone())
            }
            Payload::LooseDll {
                primary, dll_name, ..
            } => (primary.to_string_lossy().into_owned(), dll_name.clone()),
        };
        let state = payload_state(&payload, plugins_dir);
        let mod_name = if addon.folder.starts_with('@') {
            addon.folder.clone()
        } else {
            addon.name.clone()
        };
        found.push(DetectedVoicePlugin {
            kind,
            mod_name,
            mod_path: addon.path.clone(),
            source_file,
            plugin_dll,
            state,
        });
    }

    found.sort_by(|left, right| {
        left.kind.cmp(&right.kind).then_with(|| {
            left.mod_name
                .to_lowercase()
                .cmp(&right.mod_name.to_lowercase())
        })
    });
    found
}

/// Returns which radio mod kinds are present in the active `modline`.
pub fn active_voice_mods(modline: &[String], addons: &[DiscoveredAddon]) -> Vec<VoiceModKind> {
    let mut kinds = Vec::new();
    for id in modline {
        let Some(addon) = addons.iter().find(|addon| addon.id == *id) else {
            continue;
        };
        if let Some((kind, _)) = detect_mod_payload(Path::new(&addon.path))
            && !kinds.contains(&kind)
        {
            kinds.push(kind);
        }
    }
    kinds
}

/// Returns detected radio mods in the active `modline` whose TeamSpeak plugin
/// is missing or out of date.
pub fn active_plugin_issues(
    modline: &[String],
    addons: &[DiscoveredAddon],
) -> Vec<DetectedVoicePlugin> {
    let active_addons: Vec<DiscoveredAddon> = modline
        .iter()
        .filter_map(|id| addons.iter().find(|addon| addon.id == *id).cloned())
        .collect();
    detect_current(&active_addons)
        .into_iter()
        .filter(|plugin| !matches!(plugin.state, VoicePluginState::UpToDate))
        .collect()
}

/// Installs or updates the TeamSpeak 3 plugin from `mod_path` into TeamSpeak's
/// `plugins` folder (native AppData on Windows, Arma's Proton prefix on Linux).
pub fn install_from_mod(mod_path: &Path) -> Result<PluginInstallOutcome, String> {
    let plugins_dir = current_plugins_dir().ok_or_else(|| {
        if cfg!(windows) {
            "TeamSpeak 3 AppData folder could not be found.".to_owned()
        } else {
            "Arma's Proton prefix is not initialized.".to_owned()
        }
    })?;
    if teamspeak_running() {
        return Err("Close TeamSpeak 3 first so the plugin files can be updated.".into());
    }
    install_from_mod_into_dir(mod_path, &plugins_dir)
}

fn install_from_mod_into_dir(
    mod_path: &Path,
    plugins_dir: &Path,
) -> Result<PluginInstallOutcome, String> {
    let (kind, payload) = detect_mod_payload(mod_path).ok_or_else(|| {
        format!(
            "No TFAR, ACRE2, or TRE TeamSpeak plugin found in {}",
            mod_path.display()
        )
    })?;
    fs::create_dir_all(plugins_dir).map_err(|error| error.to_string())?;

    let expected_dll = match &payload {
        Payload::Archive { path, dll_name, .. } => {
            extract_ts3_plugin(path, plugins_dir)?;
            dll_name.clone()
        }
        Payload::LooseDll {
            primary,
            dll_name,
            companions,
        } => {
            copy_atomic(primary, &plugins_dir.join(dll_name))?;
            for companion in companions {
                if let Some(name) = companion.file_name() {
                    copy_atomic(companion, &plugins_dir.join(name))?;
                }
            }
            dll_name.clone()
        }
    };

    if !plugins_dir.join(&expected_dll).is_file() {
        return Err(format!(
            "Plugin archive did not produce expected {expected_dll}"
        ));
    }

    let other_installed = KNOWN_RADIO_DLLS
        .iter()
        .filter(|(dll, other_kind)| *other_kind != kind && plugins_dir.join(dll).is_file())
        .map(|(_, other_kind)| *other_kind)
        .collect();

    let mod_name = mod_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| kind.label().to_owned());

    Ok(PluginInstallOutcome {
        kind,
        mod_name,
        other_installed,
    })
}

fn detect_mod_payload(mod_root: &Path) -> Option<(VoiceModKind, Payload)> {
    if !mod_root.is_dir() {
        return None;
    }

    // 1. Check .ts3_plugin archives first (TFAR standard distribution, or TRE archives).
    for dir in search_dirs(mod_root, &["teamspeak", "plugin", "plugins"]) {
        if let Some(found) = find_ts3_plugin_archive(&dir) {
            return Some(found);
        }
    }

    // 2. Check loose 64-bit plugin DLLs (ACRE2, TRE, or unpacked TFAR).
    for dir in search_dirs(mod_root, &["plugin", "plugins", "teamspeak"]) {
        for (dll_name, kind) in KNOWN_RADIO_DLLS {
            if let Some(primary) = find_file_case_insensitive(&dir, dll_name) {
                let companions = companion_dlls(&dir, &primary, kind);
                return Some((
                    kind,
                    Payload::LooseDll {
                        primary,
                        dll_name: dll_name.to_owned(),
                        companions,
                    },
                ));
            }
        }
    }

    None
}

fn search_dirs(mod_root: &Path, subdirs: &[&str]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(entries) = fs::read_dir(mod_root) {
        let children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect();
        for wanted in subdirs {
            for child in &children {
                if child
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
                {
                    dirs.push(child.clone());
                }
            }
        }
    }
    dirs.push(mod_root.to_path_buf());
    dirs
}

fn find_ts3_plugin_archive(dir: &Path) -> Option<(VoiceModKind, Payload)> {
    let mut archives: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("ts3_plugin"))
        })
        .collect();
    archives.sort();
    for archive in archives {
        if let Some((kind, dll_name, dll_entry)) = inspect_ts3_plugin_archive(&archive) {
            return Some((
                kind,
                Payload::Archive {
                    path: archive,
                    dll_name,
                    dll_entry,
                },
            ));
        }
    }
    None
}

fn inspect_ts3_plugin_archive(path: &Path) -> Option<(VoiceModKind, String, String)> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).ok()?;
        let normalized = entry.name().replace('\\', "/");
        let Some(relative) = strip_plugins_prefix(&normalized) else {
            continue;
        };
        let file_name = Path::new(relative).file_name()?.to_str()?;
        for (known_dll, kind) in KNOWN_RADIO_DLLS {
            if file_name.eq_ignore_ascii_case(known_dll) {
                return Some((kind, known_dll.to_owned(), entry.name().to_owned()));
            }
        }
    }
    None
}

fn find_file_case_insensitive(dir: &Path, expected: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|entry| {
            let is_file = entry.file_type().ok()?.is_file();
            let matches = entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(expected);
            (is_file && matches).then(|| entry.path())
        })
}

fn companion_dlls(dir: &Path, primary: &Path, kind: VoiceModKind) -> Vec<PathBuf> {
    let prefix = match kind {
        VoiceModKind::Tfar => "task_force_radio",
        VoiceModKind::Acre2 => "acre2",
        VoiceModKind::Tre => "tre",
    };
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path != primary
                && path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.to_ascii_lowercase().starts_with(prefix))
        })
        .collect()
}

fn payload_state(payload: &Payload, plugins_dir: &Path) -> VoicePluginState {
    let (dll_name, source_hash) = match payload {
        Payload::Archive {
            path,
            dll_name,
            dll_entry,
        } => (dll_name.as_str(), hash_zip_entry(path, dll_entry)),
        Payload::LooseDll {
            primary, dll_name, ..
        } => (dll_name.as_str(), hash_file(primary)),
    };
    let installed_path = plugins_dir.join(dll_name);
    if !installed_path.is_file() {
        return VoicePluginState::NotInstalled;
    }
    match (source_hash, hash_file(&installed_path)) {
        (Some(source), Some(installed)) if source == installed => VoicePluginState::UpToDate,
        _ => VoicePluginState::UpdateAvailable,
    }
}

fn hash_file(path: &Path) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    hash_reader(&mut file).ok()
}

fn hash_zip_entry(archive_path: &Path, entry_name: &str) -> Option<[u8; 32]> {
    let file = File::open(archive_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut entry = archive.by_name(entry_name).ok()?;
    hash_reader(&mut entry).ok()
}

fn hash_reader(reader: &mut impl Read) -> io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

fn extract_ts3_plugin(archive_path: &Path, plugins_dir: &Path) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|error| error.to_string())?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("invalid .ts3_plugin archive: {error}"))?;
    if archive.len() > MAX_PLUGIN_ARCHIVE_FILES {
        return Err("plugin archive contains too many files".into());
    }

    let mut total_bytes = 0_u64;
    let mut extracted_any = false;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("could not read plugin archive entry: {error}"))?;
        let normalized = entry.name().replace('\\', "/");
        let Some(relative) = strip_plugins_prefix(&normalized) else {
            continue;
        };
        if relative.is_empty() {
            continue;
        }
        let safe_rel = validate_relative_path(relative)?;
        let destination = plugins_dir.join(&safe_rel);
        if entry.is_dir() {
            fs::create_dir_all(&destination).map_err(|error| error.to_string())?;
            continue;
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut data = Vec::new();
        let remaining = MAX_PLUGIN_ARCHIVE_BYTES.saturating_sub(total_bytes);
        (&mut entry)
            .take(remaining.saturating_add(1))
            .read_to_end(&mut data)
            .map_err(|error| error.to_string())?;
        total_bytes = total_bytes.saturating_add(data.len() as u64);
        if total_bytes > MAX_PLUGIN_ARCHIVE_BYTES {
            return Err("plugin archive exceeds safe extraction size".into());
        }
        crate::persistence::atomic_write(&destination, &data)
            .map_err(|error| format!("could not write {}: {error}", destination.display()))?;
        extracted_any = true;
    }

    if !extracted_any {
        return Err("plugin archive contained no files under plugins/".into());
    }
    Ok(())
}

fn strip_plugins_prefix(normalized: &str) -> Option<&str> {
    let trimmed = normalized.trim_start_matches("./");
    let head = trimmed.get(..8)?;
    if head.eq_ignore_ascii_case("plugins/") {
        Some(&trimmed[8..])
    } else {
        None
    }
}

fn validate_relative_path(relative: &str) -> Result<PathBuf, String> {
    if relative.contains(':') || relative.starts_with('/') {
        return Err(format!("unsafe plugin archive path: {relative}"));
    }
    let mut clean = PathBuf::new();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(segment) => clean.push(segment),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("unsafe plugin archive path: {relative}"));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(format!("empty plugin archive path: {relative}"));
    }
    Ok(clean)
}

fn copy_atomic(source: &Path, destination: &Path) -> Result<(), String> {
    let data = fs::read(source).map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(destination, &data)
        .map_err(|error| format!("could not write {}: {error}", destination.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::SourceKind;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    fn addon(path: &Path, folder: &str) -> DiscoveredAddon {
        DiscoveredAddon {
            id: format!("path:{}", path.display()),
            name: folder.to_owned(),
            folder: folder.to_owned(),
            subfolder: String::new(),
            path: path.to_string_lossy().into_owned(),
            source_kind: SourceKind::Custom,
            source_id: "custom".into(),
            workshop_id: None,
            is_repository: false,
        }
    }

    #[test]
    fn matches_only_live_teamspeak_argv0_and_ignores_wrappers_and_zombies() {
        let running = "Name:\tts3client_win64\nState:\tS (sleeping)\n";
        let zombie = "Name:\tts3client_win64\nState:\tZ (zombie)\n";
        assert!(matches_live_proc(
            running,
            b"C:\\Program Files\\TeamSpeak 3 Client\\ts3client_win64.exe\0",
            &TS3_EXECUTABLES
        ));
        assert!(!matches_live_proc(
            zombie,
            b"C:\\Program Files\\TeamSpeak 3 Client\\ts3client_win64.exe\0",
            &TS3_EXECUTABLES
        ));
        assert!(!matches_live_proc(
            running,
            b"protontricks-launch\0--appid\x00107410\0/pfx/ts3client_win64.exe\0",
            &TS3_EXECUTABLES
        ));
        assert!(!matches_live_proc(
            running,
            b"bash\0-c\0grep ts3client_win64.exe\0",
            &TS3_EXECUTABLES
        ));
    }

    #[test]
    fn detects_and_installs_tfar_acre2_and_tre_plugins() {
        let temp = tempfile::tempdir().unwrap();
        let plugins_dir = temp.path().join("TS3Client/plugins");
        fs::create_dir_all(&plugins_dir).unwrap();

        let tfar_dir = temp.path().join("mods/@Unit_TFAR");
        fs::create_dir_all(tfar_dir.join("TeamSpeak")).unwrap();
        write_zip(
            &tfar_dir.join("TeamSpeak/task_force_radio.ts3_plugin"),
            &[
                ("package.ini", b"Name = TFAR\n"),
                ("plugins/task_force_radio_win64.dll", b"tfar-v1"),
                ("plugins/radio-sounds/click.wav", b"wav-data"),
            ],
        );

        let acre_dir = temp.path().join("mods/@ACRE2");
        fs::create_dir_all(acre_dir.join("plugin")).unwrap();
        fs::write(acre_dir.join("plugin/acre2_win64.dll"), b"acre-v1").unwrap();
        fs::write(acre_dir.join("plugin/acre2_win32.dll"), b"acre-32").unwrap();

        let tre_dir = temp.path().join("mods/@TRE");
        fs::create_dir_all(tre_dir.join("plugin")).unwrap();
        fs::write(tre_dir.join("plugin/tre_win64.dll"), b"tre-v1").unwrap();

        let catalog = vec![
            addon(&tfar_dir, "@Unit_TFAR"),
            addon(&acre_dir, "@ACRE2"),
            addon(&tre_dir, "@TRE"),
        ];

        let detected = detect_in_dir(&plugins_dir, &catalog);
        assert_eq!(detected.len(), 3);
        assert_eq!(detected[0].kind, VoiceModKind::Tfar);
        assert_eq!(detected[1].kind, VoiceModKind::Acre2);
        assert_eq!(detected[2].kind, VoiceModKind::Tre);
        assert!(
            detected
                .iter()
                .all(|plugin| plugin.state == VoicePluginState::NotInstalled)
        );

        let tfar_outcome = install_from_mod_into_dir(&tfar_dir, &plugins_dir).unwrap();
        assert_eq!(tfar_outcome.kind, VoiceModKind::Tfar);
        assert!(tfar_outcome.other_installed.is_empty());
        assert_eq!(
            fs::read(plugins_dir.join("radio-sounds/click.wav")).unwrap(),
            b"wav-data"
        );
        let detected = detect_in_dir(&plugins_dir, &catalog);
        assert_eq!(detected[0].state, VoicePluginState::UpToDate);

        write_zip(
            &tfar_dir.join("TeamSpeak/task_force_radio.ts3_plugin"),
            &[("plugins/task_force_radio_win64.dll", b"tfar-v2")],
        );
        let detected = detect_in_dir(&plugins_dir, &catalog);
        assert_eq!(detected[0].state, VoicePluginState::UpdateAvailable);

        let acre_outcome = install_from_mod_into_dir(&acre_dir, &plugins_dir).unwrap();
        assert_eq!(acre_outcome.other_installed, vec![VoiceModKind::Tfar]);
        assert!(plugins_dir.join("acre2_win32.dll").is_file());

        let tre_outcome = install_from_mod_into_dir(&tre_dir, &plugins_dir).unwrap();
        assert_eq!(tre_outcome.kind, VoiceModKind::Tre);
        assert_eq!(tre_outcome.other_installed.len(), 2);
    }

    #[test]
    fn finds_teamspeak_from_registry_values() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Spiele, Täm Speak");
        fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("ts3client_win64.exe");
        let (dir, program) = (folder.display(), exe.display());
        assert_eq!(teamspeak_exe_from(&dir.to_string()), None);

        fs::write(&exe, b"MZ").unwrap();
        for value in [
            format!("{dir}"),
            format!("\"{dir}\""),
            format!("{program}"),
            format!("{program},0"),
            format!("{program} %1"),
            format!("\"{program}\" \"%1\""),
            format!("\"{}\"", folder.join("uninstall.exe").display()),
        ] {
            assert_eq!(teamspeak_exe_from(&value), Some(exe.clone()), "{value}");
        }
        for value in ["", "ts3client_win64.exe", "\"\""] {
            assert_eq!(teamspeak_exe_from(value), None, "{value}");
        }
    }

    /// Writes to the registry of the current user, so it only runs on request.
    #[cfg(windows)]
    #[test]
    #[ignore = "writes to the registry"]
    fn finds_teamspeak_outside_the_default_folders() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Jeux été");
        fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("ts3client_win64.exe");
        fs::write(&exe, b"MZ").unwrap();
        assert_eq!(windows_teamspeak_exe(), None);
        for (key, value) in [
            (
                r"HKCU\Software\TeamSpeak 3 Client",
                folder.display().to_string(),
            ),
            (
                r"HKCU\Software\Classes\ts3server\shell\open\command",
                format!("\"{}\" \"%1\"", exe.display()),
            ),
        ] {
            let reg = |args: &[&str]| {
                assert!(
                    std::process::Command::new("reg.exe")
                        .args(args)
                        .status()
                        .unwrap()
                        .success()
                );
            };
            reg(&["add", key, "/ve", "/d", &value, "/f"]);
            let found = windows_teamspeak_exe();
            reg(&["delete", key, "/f"]);
            assert_eq!(found, Some(exe.clone()), "{key}");
        }
    }

    #[test]
    fn rejects_zip_slip_entries_in_ts3_plugin_archives() {
        let temp = tempfile::tempdir().unwrap();
        let plugins_dir = temp.path().join("plugins");
        fs::create_dir_all(&plugins_dir).unwrap();
        let bad_zip = temp.path().join("evil.ts3_plugin");
        write_zip(&bad_zip, &[("plugins/../escaped.dll", b"evil")]);
        let error = extract_ts3_plugin(&bad_zip, &plugins_dir).unwrap_err();
        assert!(error.contains("unsafe"), "{error}");
        assert!(!temp.path().join("escaped.dll").exists());
    }
}
