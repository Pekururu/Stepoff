use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::model::{LaunchAddonInput, LaunchAddonKind, ProcessLaunchResult};

pub const GAME: &str = "arma3_x64.exe";
#[cfg(windows)]
const BATTLEYE: &str = "arma3battleye.exe";

#[cfg(windows)]
fn uses_battleye(settings: &crate::launcher_options::LauncherSettings) -> bool {
    settings.battleye
}

pub fn ready() -> Result<crate::steam::ArmaInstallation, String> {
    ready_for(crate::steam::discover_arma().as_ref())
}

pub fn ready_for(
    installation: Option<&crate::steam::ArmaInstallation>,
) -> Result<crate::steam::ArmaInstallation, String> {
    let installation = installation
        .cloned()
        .ok_or_else(|| "Arma 3 was not found. Choose its folder in Launcher Options.".to_owned())?;
    if !installation.game_directory.join(GAME).is_file() {
        return Err(format!(
            "{GAME} was not found in {}",
            installation.game_directory.display()
        ));
    }
    #[cfg(target_os = "linux")]
    if !installation.prefix_directory.join("pfx/drive_c").is_dir() {
        return Err("Launch Arma once before using the launcher".into());
    }
    #[cfg(target_os = "linux")]
    if crate::protontricks::detect_launch().is_none() {
        return Err("protontricks is not installed".into());
    }
    Ok(installation)
}

/// What `launch` is working on, in this order.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum LaunchStep {
    Mods,
    Steam,
    Game,
}

/// An ad-hoc server target for Quick Direct Connect without saving a favorite.
#[derive(Clone, Debug)]
pub struct DirectConnect {
    pub address: String,
    pub port: u16,
    pub password: Option<String>,
}

pub fn launch(
    addons: Vec<LaunchAddonInput>,
    selected_server_id: Option<String>,
    selected_mission: Option<String>,
    player_profile: Option<String>,
    on_step: impl Fn(LaunchStep),
) -> Result<ProcessLaunchResult, String> {
    launch_with_direct(
        addons,
        selected_server_id,
        None,
        selected_mission,
        player_profile,
        on_step,
    )
}

pub fn launch_with_direct(
    addons: Vec<LaunchAddonInput>,
    selected_server_id: Option<String>,
    direct_connect: Option<DirectConnect>,
    selected_mission: Option<String>,
    player_profile: Option<String>,
    on_step: impl Fn(LaunchStep),
) -> Result<ProcessLaunchResult, String> {
    on_step(LaunchStep::Mods);
    let settings = crate::launcher_options::load()?;
    let installation = ready()?;
    #[cfg(windows)]
    let battleye = uses_battleye(&settings);
    #[cfg(windows)]
    let executable = installation
        .game_directory
        .join(if battleye { BATTLEYE } else { GAME });
    #[cfg(windows)]
    if battleye && !executable.is_file() {
        return Err(format!(
            "{BATTLEYE} was not found. Verify Arma's files in Steam, or pick the version without BattlEye."
        ));
    }
    #[cfg(not(windows))]
    let executable = installation.game_directory.join(GAME);

    let allowed_mods: HashSet<PathBuf> = crate::sources::catalog()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|addon| fs::canonicalize(addon.path).ok())
        .collect();
    let allowed_dlcs: HashSet<String> = crate::dlc::detect()
        .dlcs
        .into_iter()
        .filter(|dlc| matches!(dlc.status, crate::dlc::DlcStatus::Installed))
        .map(|dlc| dlc.handle)
        .collect();
    let mut ordered = Vec::new();
    #[cfg(target_os = "linux")]
    let mut mod_paths = Vec::new();
    for addon in addons {
        match addon.kind {
            LaunchAddonKind::Mod => {
                let requested = fs::canonicalize(&addon.value)
                    .map_err(|_| format!("addon folder is missing: {}", addon.value))?;
                if !allowed_mods.contains(&requested) {
                    return Err(format!(
                        "addon is no longer in an enabled source: {}",
                        addon.value
                    ));
                }
                #[cfg(target_os = "linux")]
                mod_paths.push(requested.clone());
                ordered.push(launch_mod_path(&requested));
            }
            LaunchAddonKind::Dlc => {
                if !allowed_dlcs.contains(&addon.value) {
                    return Err(format!("DLC is unavailable: {}", addon.value));
                }
                ordered.push(addon.value);
            }
        }
    }

    let mission_arg = if selected_server_id.is_none()
        && direct_connect.is_none()
        && let Some(mission) = selected_mission.as_deref()
    {
        let canonical = validate_mission_file(Path::new(mission))?;
        #[cfg(target_os = "linux")]
        if !canonical.starts_with(installation.prefix_directory.join("pfx/drive_c"))
            && let Some(parent) = canonical.parent()
        {
            mod_paths.push(parent.to_path_buf());
        }
        Some(launch_mission_path(
            &canonical,
            Some(&installation.prefix_directory),
        ))
    } else {
        None
    };

    let arguments = launch_arguments_full(
        &settings,
        &ordered,
        selected_server_id.as_deref(),
        direct_connect.as_ref(),
        mission_arg.as_deref(),
        player_profile.as_deref(),
        false,
    )?;
    crate::display_mode::apply(&settings, &installation)?;
    on_step(LaunchStep::Steam);
    #[cfg(target_os = "linux")]
    ensure_steam_running(&installation)?;
    #[cfg(windows)]
    // Starting Steam again while it runs would bring up its window.
    if !process_running("steam.exe")
        && let Some(steam) = crate::steam::windows_steam_executable()
    {
        std::process::Command::new(steam)
            .arg("-silent")
            .spawn()
            .map_err(|error| format!("could not start Steam: {error}"))?;
    }
    let log_dir = log_directory()?;
    fs::create_dir_all(&log_dir).map_err(|error| error.to_string())?;
    let log = log_dir.join("arma-launch.log");
    let stdout = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|error| error.to_string())?;
    let stderr = stdout.try_clone().map_err(|error| error.to_string())?;
    // Proton as Steam sets it up for Arma, without Steam's launch options.
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut ro_paths: Vec<&Path> = mod_paths.iter().map(PathBuf::as_path).collect();
        ro_paths.push(&installation.game_directory);
        crate::protontricks::launch_command("107410", &executable, &ro_paths)?
    };
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new(&executable);
        command.env("SteamAppId", "107410");
        command
    };
    on_step(LaunchStep::Game);
    let mut child = command
        .args(arguments)
        .current_dir(&installation.game_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|error| error.to_string())?;
    std::thread::sleep(Duration::from_millis(1500));
    #[cfg(windows)]
    let handoff_ok = |status: std::process::ExitStatus| battleye && status.success();
    #[cfg(not(windows))]
    let handoff_ok = |_status: std::process::ExitStatus| false;
    // BattlEye's starter hands over to the game and may be done by now.
    if let Some(status) = child.try_wait().map_err(|error| error.to_string())?
        && !handoff_ok(status)
    {
        let rpt_hint = crate::rpt::list(Some(&installation))
            .first()
            .map(|rpt| format!(" · Latest RPT: {}", rpt.name))
            .unwrap_or_default();
        return Err(format!(
            "Arma exited during startup with {status}. See {}{rpt_hint}",
            log.display()
        ));
    }
    let process_id = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(ProcessLaunchResult {
        process_id,
        log_file: log.to_string_lossy().into_owned(),
    })
}

pub fn log_directory() -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    return Ok(user_home()?.join(".local/state/stepoff/logs"));
    #[cfg(windows)]
    crate::persistence::config_path("logs")
}

fn launch_arguments(
    settings: &crate::launcher_options::LauncherSettings,
    ordered: &[String],
    selected_server_id: Option<&str>,
    selected_mission: Option<&str>,
    player_profile: Option<&str>,
    hide_password: bool,
) -> Result<Vec<String>, String> {
    launch_arguments_full(
        settings,
        ordered,
        selected_server_id,
        None,
        selected_mission,
        player_profile,
        hide_password,
    )
}

fn launch_arguments_full(
    settings: &crate::launcher_options::LauncherSettings,
    ordered: &[String],
    selected_server_id: Option<&str>,
    direct_connect: Option<&DirectConnect>,
    selected_mission: Option<&str>,
    player_profile: Option<&str>,
    hide_password: bool,
) -> Result<Vec<String>, String> {
    let mut arguments = crate::launcher_options::arguments(settings);
    #[cfg(windows)]
    if uses_battleye(settings) {
        // Update BattlEye, then start the game with everything that follows.
        arguments.splice(0..0, ["2".into(), "1".into()]);
    }
    if let Some(profile) = player_profile.filter(|value| !value.is_empty()) {
        crate::launcher_options::validate_profile(profile)?;
        if !settings
            .player_profiles
            .iter()
            .any(|saved| saved == profile)
        {
            return Err("the selected player profile is not saved in Configuration".into());
        }
        arguments.push(format!("-name={profile}"));
    }
    if let Some(direct) = direct_connect {
        let addr = direct.address.trim();
        if addr.is_empty() || addr.contains(['\0', ' ', ';', '/', '\\']) || direct.port == 0 {
            return Err("invalid direct connect address or port".into());
        }
        arguments.push(format!("-connect={addr}"));
        arguments.push(format!("-port={}", direct.port));
        if let Some(password) = direct.password.as_deref().filter(|p| !p.is_empty()) {
            arguments.push(format!(
                "-password={}",
                if hide_password {
                    "••••"
                } else {
                    password
                }
            ));
        }
    } else if let Some(server_id) = selected_server_id {
        let server = settings
            .servers
            .iter()
            .find(|server| server.id == server_id)
            .ok_or_else(|| "the selected server no longer exists".to_owned())?;
        arguments.push(format!("-connect={}", server.address));
        arguments.push(format!("-port={}", server.port));
        if let Some(password) = server.password.as_deref() {
            arguments.push(format!(
                "-password={}",
                if hide_password {
                    "••••"
                } else {
                    password
                }
            ));
        }
    }
    if !ordered.is_empty() {
        arguments.push(format!("-mod={}", ordered.join(";")));
    }
    // Arma 3 opens a local mission directly in the Eden Editor when its
    // `mission.sqm` path is passed as a positional startup argument.
    if selected_server_id.is_none()
        && direct_connect.is_none()
        && let Some(mission) = selected_mission.filter(|value| !value.is_empty())
    {
        if settings.auto_dev_flags_for_eden {
            for flag in ["-showScriptErrors", "-filePatching"] {
                if !arguments.iter().any(|arg| arg.eq_ignore_ascii_case(flag)) {
                    arguments.push(flag.into());
                }
            }
        }
        arguments.push(mission.to_owned());
    }
    Ok(arguments)
}

pub fn command_preview(
    view: &crate::model::LauncherOptionsView,
    addons: &[LaunchAddonInput],
    selection: &crate::launch_selection::LaunchSelection,
) -> Result<String, String> {
    let ordered = addons
        .iter()
        .map(|addon| match addon.kind {
            LaunchAddonKind::Mod => launch_mod_path(std::path::Path::new(&addon.value)),
            LaunchAddonKind::Dlc => addon.value.clone(),
        })
        .collect::<Vec<_>>();
    let prefix = view.environment.prefix_directory.as_deref().map(Path::new);
    let mission_arg = if selection.selected_server_id.is_none() {
        selection
            .selected_mission
            .as_deref()
            .map(|path| launch_mission_path(Path::new(path), prefix))
    } else {
        None
    };
    let args = launch_arguments(
        &view.settings,
        &ordered,
        selection.selected_server_id.as_deref(),
        mission_arg.as_deref(),
        selection.player_profile.as_deref(),
        true,
    )?;
    #[cfg(windows)]
    let mut executable = view
        .environment
        .executable
        .as_deref()
        .map(clean_windows_path);
    #[cfg(not(windows))]
    let executable = view.environment.executable.clone();
    #[cfg(windows)]
    if uses_battleye(&view.settings) {
        executable = executable.map(|path| {
            let path = std::path::Path::new(&path).with_file_name(BATTLEYE);
            clean_windows_path(&path.to_string_lossy())
        });
    }
    Ok(crate::launcher_options::format_command(
        executable.as_deref(),
        &args,
    ))
}

fn validate_mission_file(path: &Path) -> Result<PathBuf, String> {
    let canonical = fs::canonicalize(path)
        .map_err(|_| format!("mission file is missing: {}", path.display()))?;
    if !canonical.is_file()
        || !canonical
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("mission.sqm"))
    {
        return Err(format!(
            "selected launch target is not a mission.sqm file: {}",
            path.display()
        ));
    }
    Ok(canonical)
}

#[cfg(target_os = "linux")]
fn launch_mission_path(path: &Path, prefix_directory: Option<&Path>) -> String {
    if let Some(prefix) = prefix_directory {
        let drive_c = prefix.join("pfx/drive_c");
        if let Ok(relative) = path.strip_prefix(&drive_c) {
            return format!("C:\\{}", relative.to_string_lossy().replace('/', "\\"));
        }
    }
    wine_path(path)
}

#[cfg(windows)]
fn launch_mission_path(path: &Path, _prefix_directory: Option<&Path>) -> String {
    clean_windows_path(&path.to_string_lossy())
}

#[cfg(target_os = "linux")]
fn launch_mod_path(path: &std::path::Path) -> String {
    wine_path(path)
}

#[cfg(windows)]
fn launch_mod_path(path: &std::path::Path) -> String {
    clean_windows_path(&path.to_string_lossy())
}

#[cfg(any(windows, test))]
pub(crate) fn clean_windows_path(path: &str) -> String {
    let normalized = path.replace('/', r"\");
    if let Some(rest) = normalized.strip_prefix(r"\\?\") {
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
            format!(r"\\{}", &rest[4..])
        } else {
            rest.to_owned()
        }
    } else {
        normalized
    }
}

#[cfg(target_os = "linux")]
fn ensure_steam_running(installation: &crate::steam::ArmaInstallation) -> Result<(), String> {
    if process_running("steam") {
        return Ok(());
    }
    let prefer_flatpak = crate::steam::is_flatpak_installation(installation)
        && crate::protontricks::flatpak_installed(crate::protontricks::FLATPAK_STEAM_ID);
    let mut command = if prefer_flatpak
        || (!crate::protontricks::command_exists("steam")
            && crate::protontricks::flatpak_installed(crate::protontricks::FLATPAK_STEAM_ID))
    {
        let mut command = crate::process::host_command("flatpak");
        command.args(["run", crate::protontricks::FLATPAK_STEAM_ID, "-silent"]);
        command
    } else {
        let mut command = crate::process::host_command("steam");
        command.arg("-silent");
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("could not start Steam: {error}"))?;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(500));
        if process_running("steam") {
            return Ok(());
        }
    }
    Err("Steam did not become ready within 10 seconds".into())
}
#[cfg(target_os = "linux")]
pub(crate) fn process_running(name: &str) -> bool {
    fs::read_dir("/proc")
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                && fs::read(entry.path().join("comm"))
                    .ok()
                    .is_some_and(|data| {
                        String::from_utf8_lossy(&data)
                            .trim()
                            .eq_ignore_ascii_case(name)
                    })
        })
}
#[cfg(windows)]
pub(crate) fn process_running(name: &str) -> bool {
    any_process_running(&[name])
}

#[cfg(windows)]
pub(crate) fn any_process_running(names: &[&str]) -> bool {
    use std::ffi::c_void;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: *mut c_void = (-1isize) as *mut c_void;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    // SAFETY: Standard Win32 Toolhelp32 snapshot iteration; `dw_size` is initialized
    // to `size_of::<ProcessEntry32W>()` and the snapshot handle is always closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        let mut found = false;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let len = entry
                    .sz_exe_file
                    .iter()
                    .position(|&unit| unit == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let exe = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
                if names.iter().any(|wanted| exe.eq_ignore_ascii_case(wanted)) {
                    found = true;
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}
#[cfg(target_os = "linux")]
fn wine_path(path: &Path) -> String {
    format!("Z:{}", path.to_string_lossy().replace('/', "\\"))
}
#[cfg(target_os = "linux")]
fn user_home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_owned())
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn finds_running_processes_by_name() {
        let own = std::env::current_exe().unwrap();
        assert!(process_running(own.file_name().unwrap().to_str().unwrap()));
        assert!(!process_running("stepoff-not-running.exe"));
    }
    use crate::launcher_options::{LauncherSettings, SavedServer};

    #[test]
    fn battleye_arguments_come_first_and_only_on_windows() {
        let settings = LauncherSettings {
            battleye: true,
            ..Default::default()
        };
        let arguments = launch_arguments(&settings, &[], None, None, None, false).unwrap();
        assert_eq!(
            arguments.starts_with(&["2".into(), "1".into()]),
            cfg!(windows)
        );
        assert!(arguments.contains(&"-noSplash".into()));
    }

    #[test]
    fn preview_preserves_selection_and_masks_server_password() {
        let settings = LauncherSettings {
            player_profiles: vec!["Test Pilot".into()],
            servers: vec![SavedServer {
                id: "training".into(),
                name: "Training".into(),
                address: "example.invalid".into(),
                port: 2302,
                password: Some("fixture-secret".into()),
                teamspeak_url: None,
                ignored_mods: Vec::new(),
            }],
            ..Default::default()
        };
        let ordered = vec!["@alpha".into(), "@bravo".into()];
        let preview = launch_arguments(
            &settings,
            &ordered,
            Some("training"),
            None,
            Some("Test Pilot"),
            true,
        )
        .unwrap();
        assert!(preview.iter().any(|arg| arg == "-name=Test Pilot"));
        assert!(preview.iter().any(|arg| arg == "-connect=example.invalid"));
        assert!(preview.iter().any(|arg| arg == "-mod=@alpha;@bravo"));
        assert!(preview.iter().any(|arg| arg == "-password=••••"));
        assert!(!preview.iter().any(|arg| arg.contains("fixture-secret")));
    }

    #[test]
    fn mission_target_appends_mission_sqm_when_no_server_is_selected() {
        let settings = LauncherSettings::default();
        let ordered = vec!["@alpha".into()];
        let args = launch_arguments(
            &settings,
            &ordered,
            None,
            Some(r"C:\Users\Pilot\Documents\Arma 3\missions\Op.Altis\mission.sqm"),
            None,
            true,
        )
        .unwrap();
        assert_eq!(
            args.last().map(String::as_str),
            Some(r"C:\Users\Pilot\Documents\Arma 3\missions\Op.Altis\mission.sqm")
        );
        assert!(!args.iter().any(|arg| arg.starts_with("-connect=")));

        let dev_settings = LauncherSettings {
            auto_dev_flags_for_eden: true,
            ..Default::default()
        };
        let eden_args = launch_arguments(
            &dev_settings,
            &ordered,
            None,
            Some(r"C:\Users\Pilot\Documents\Arma 3\missions\Op.Altis\mission.sqm"),
            None,
            true,
        )
        .unwrap();
        assert!(eden_args.contains(&"-showScriptErrors".into()));
        assert!(eden_args.contains(&"-filePatching".into()));
    }

    #[test]
    fn cleans_windows_paths_with_mixed_slashes_and_bang_folders() {
        assert_eq!(
            clean_windows_path(r"d:/program files/steam\steamapps/common\Arma 3\arma3_x64.exe"),
            r"d:\program files\steam\steamapps\common\Arma 3\arma3_x64.exe"
        );
        assert_eq!(
            clean_windows_path(r"\\?\D:\!something\@ace"),
            r"D:\!something\@ace"
        );
        assert_eq!(
            clean_windows_path(r"\\?\UNC\server/share\!LT_MODS\@mod"),
            r"\\server\share\!LT_MODS\@mod"
        );
        assert_eq!(
            clean_windows_path(r"\\?\unc\server/share\!something\@ace"),
            r"\\server\share\!something\@ace"
        );
    }

    #[test]
    fn command_preview_preserves_bang_folder_slashes() {
        let view = crate::model::LauncherOptionsView {
            settings: LauncherSettings::default(),
            environment: crate::model::LauncherEnvironment {
                game_directory: Some("/games/Arma 3".into()),
                executable: Some("/games/Arma 3/arma3_x64.exe".into()),
                prefix_directory: None,
                selected_proton: None,
                profiles: Vec::new(),
            },
            arguments: Vec::new(),
            command_preview: String::new(),
        };
        let addons = [LaunchAddonInput {
            kind: LaunchAddonKind::Mod,
            value: "/mods/!something/@ace".into(),
        }];
        let preview = command_preview(
            &view,
            &addons,
            &crate::launch_selection::LaunchSelection::default(),
        )
        .unwrap();
        assert!(
            preview.contains(r"\!something\@ace"),
            "unexpected command preview: {preview}"
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{launch_mission_path, wine_path};
    use std::path::Path;
    #[test]
    fn translates_linux_paths_for_proton() {
        assert_eq!(
            wine_path(Path::new("/mnt/Games/Arma 3/@CBA_A3")),
            "Z:\\mnt\\Games\\Arma 3\\@CBA_A3"
        );
        let prefix = Path::new("/steam/steamapps/compatdata/107410");
        assert_eq!(
            launch_mission_path(
                Path::new(
                    "/steam/steamapps/compatdata/107410/pfx/drive_c/users/steamuser/Documents/Arma 3/missions/Op.Altis/mission.sqm"
                ),
                Some(prefix)
            ),
            r"C:\users\steamuser\Documents\Arma 3\missions\Op.Altis\mission.sqm"
        );
        assert_eq!(
            launch_mission_path(
                Path::new("/home/user/missions/Op.Altis/mission.sqm"),
                Some(prefix)
            ),
            r"Z:\home\user\missions\Op.Altis\mission.sqm"
        );
    }
}
