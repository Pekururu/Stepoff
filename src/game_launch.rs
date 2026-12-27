use std::collections::HashSet;
use std::fs::{self, OpenOptions};
#[cfg(target_os = "linux")]
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use crate::model::{LaunchAddonInput, LaunchAddonKind, ProcessLaunchResult};

pub const GAME: &str = "arma3_x64.exe";
const BATTLEYE: &str = "arma3battleye.exe";

fn uses_battleye(settings: &crate::launcher_options::LauncherSettings) -> bool {
    cfg!(windows) && settings.battleye
}

pub fn ready() -> Result<crate::steam::ArmaInstallation, String> {
    let installation = crate::steam::discover_arma()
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
    if !command_exists("protontricks-launch") {
        return Err("protontricks-launch is not installed".into());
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

pub fn launch(
    addons: Vec<LaunchAddonInput>,
    selected_server_id: Option<String>,
    player_profile: Option<String>,
    on_step: impl Fn(LaunchStep),
) -> Result<ProcessLaunchResult, String> {
    on_step(LaunchStep::Mods);
    let settings = crate::launcher_options::load()?;
    let installation = ready()?;
    let battleye = uses_battleye(&settings);
    let executable = installation
        .game_directory
        .join(if battleye { BATTLEYE } else { GAME });
    if battleye && !executable.is_file() {
        return Err(format!(
            "{BATTLEYE} was not found. Verify Arma's files in Steam, or pick the version without BattlEye."
        ));
    }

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

    let arguments = launch_arguments(
        &settings,
        &ordered,
        selected_server_id.as_deref(),
        player_profile.as_deref(),
        false,
    )?;
    crate::display_mode::apply(&settings, &installation)?;
    on_step(LaunchStep::Steam);
    #[cfg(target_os = "linux")]
    ensure_steam_running()?;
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
        let mut command = crate::process::host_command("protontricks-launch");
        command.args(["--appid", "107410"]).arg(&executable);
        command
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
    // BattlEye's starter hands over to the game and may be done by now.
    if let Some(status) = child.try_wait().map_err(|error| error.to_string())?
        && !(battleye && status.success())
    {
        return Err(format!(
            "Arma exited during startup with {status}. See {}",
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
    player_profile: Option<&str>,
    hide_password: bool,
) -> Result<Vec<String>, String> {
    let mut arguments = crate::launcher_options::arguments(settings);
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
    if let Some(server_id) = selected_server_id {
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
    let args = launch_arguments(
        &view.settings,
        &ordered,
        selection.selected_server_id.as_deref(),
        selection.player_profile.as_deref(),
        true,
    )?;
    let mut executable = view.environment.executable.clone();
    if uses_battleye(&view.settings) {
        executable = executable.map(|path| {
            let path = std::path::Path::new(&path).with_file_name(BATTLEYE);
            path.to_string_lossy().into_owned()
        });
    }
    Ok(crate::launcher_options::format_command(
        executable.as_deref(),
        &args,
    ))
}

#[cfg(target_os = "linux")]
fn launch_mod_path(path: &std::path::Path) -> String {
    wine_path(path)
}

#[cfg(windows)]
fn launch_mod_path(path: &std::path::Path) -> String {
    let path = path.to_string_lossy();
    if let Some(network) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{network}")
    } else {
        path.trim_start_matches(r"\\?\").to_owned()
    }
}

#[cfg(target_os = "linux")]
fn ensure_steam_running() -> Result<(), String> {
    if process_running("steam") {
        return Ok(());
    }
    crate::process::host_command("steam")
        .arg("-silent")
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
    use std::os::windows::process::CommandExt;

    std::process::Command::new("tasklist.exe")
        .args(["/NH", "/FO", "CSV", "/FI", &format!("IMAGENAME eq {name}")])
        .creation_flags(0x0800_0000)
        .output()
        .is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .to_ascii_lowercase()
                .contains(&format!("\"{}\"", name.to_ascii_lowercase()))
        })
}
#[cfg(target_os = "linux")]
fn command_exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|path| path.join(name).is_file()))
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
        let arguments = launch_arguments(&settings, &[], None, None, false).unwrap();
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
            }],
            ..Default::default()
        };
        let ordered = vec!["@alpha".into(), "@bravo".into()];
        let preview = launch_arguments(
            &settings,
            &ordered,
            Some("training"),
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
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::wine_path;
    use std::path::Path;
    #[test]
    fn translates_linux_paths_for_proton() {
        assert_eq!(
            wine_path(Path::new("/mnt/Games/Arma 3/@CBA_A3")),
            "Z:\\mnt\\Games\\Arma 3\\@CBA_A3"
        );
    }
}
