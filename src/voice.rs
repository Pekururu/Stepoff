use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::model::{
    PluginInstallResult, ProcessLaunchResult, RuntimeComponentResult, RuntimeSetupResult,
    VoiceStatus,
};

const APP_ID: &str = "107410";

const TS_VERSION: &str = "3.6.2";
const TS_URL: &str =
    "https://files.teamspeak-services.com/releases/client/3.6.2/TeamSpeak3-Client-win64-3.6.2.exe";
const MAX_INSTALLER_BYTES: u64 = 250 * 1024 * 1024;
const SILENT_INSTALL_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const GAMEPAD_PLUGIN_DLL: &str = "gamepad_joystick_win64.dll";
/// A setup run stops at the first failure, so what ACRE2 needs goes first.
const RUNTIMES: [(&str, &str); 6] = [
    ("mfc140", "VC140 MFC runtime"),
    ("d3dcompiler_43", "D3D Compiler 43"),
    ("d3dx10_43", "Direct3D 10 helper"),
    ("d3dx11_43", "Direct3D 11 helper"),
    ("xact_x64", "XACT 64-bit audio"),
    ("xaudio29", "XAudio 2.9"),
];

pub fn status() -> VoiceStatus {
    let prefix = crate::steam::discover_arma().map(|item| item.prefix_directory);
    let prefix_initialized = prefix
        .as_ref()
        .is_some_and(|path| path.join("pfx/drive_c").is_dir());
    let teamspeak_executable = prefix.as_deref().and_then(teamspeak_exe);
    let launch_backend = crate::protontricks::detect_launch();
    let winetricks_backend = crate::protontricks::detect_winetricks();
    let gamepad_plugin_present = prefix
        .as_deref()
        .is_some_and(|path| !gamepad_plugin_paths(path).is_empty());
    let voice_plugins = prefix
        .as_deref()
        .filter(|_| prefix_initialized)
        .map(|path| {
            let addons = crate::sources::catalog().unwrap_or_default();
            crate::voice_plugins::detect_in_dir(
                &crate::voice_plugins::ts3_plugins_dir(path),
                &addons,
            )
        })
        .unwrap_or_default();
    VoiceStatus {
        prefix_initialized,
        protontricks_available: winetricks_backend.is_some(),
        protontricks_launch_available: launch_backend.is_some(),
        protontricks_backend: launch_backend.map(|backend| backend.label().to_owned()),
        pipewire_available: crate::process::host_command("wpctl")
            .arg("status")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success()),
        audio_input: pipewire_device("@DEFAULT_AUDIO_SOURCE@"),
        audio_output: pipewire_device("@DEFAULT_AUDIO_SINK@"),
        teamspeak_installed: teamspeak_executable.is_some(),
        teamspeak_executable: display(teamspeak_executable),
        teamspeak_running: teamspeak_running(),
        gamepad_plugin_present,
        dark_theme_installed: crate::ts3_theme::is_installed(),
        voice_plugins,
    }
}

pub fn teamspeak_running() -> bool {
    crate::voice_plugins::teamspeak_running()
}

pub async fn prepare_runtime() -> Result<RuntimeSetupResult, String> {
    let prefix = initialized_prefix()?;
    let backup = tokio::task::spawn_blocking({
        let prefix = prefix.clone();
        move || backup_prefix(&prefix, "before-voice-runtime")
    })
    .await
    .map_err(|error| error.to_string())??;
    let log = log_path("voice-runtime.log")?;
    let log_for_task = log.clone();
    let components = tokio::task::spawn_blocking(move || install_runtimes(&log_for_task))
        .await
        .map_err(|error| error.to_string())??;
    let success = components.iter().all(|item| item.success);
    Ok(RuntimeSetupResult {
        backup_archive: path_string(backup),
        log_file: path_string(log),
        components,
        success,
    })
}

fn install_runtimes(log_path: &Path) -> Result<Vec<RuntimeComponentResult>, String> {
    let mut log = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(log_path)
        .map_err(|error| error.to_string())?;
    writeln!(log, "Stepoff voice runtime setup — {}", timestamp()?)
        .map_err(|error| error.to_string())?;
    let mut results = Vec::new();
    for (id, label) in RUNTIMES {
        writeln!(log, "\n===== {id} =====").map_err(|error| error.to_string())?;
        let output = crate::protontricks::winetricks_command(APP_ID, id)?
            .output()
            .map_err(|error| error.to_string())?;
        log.write_all(&output.stdout)
            .and_then(|_| log.write_all(&output.stderr))
            .map_err(|error| error.to_string())?;
        let detail = if output.status.success() {
            "Installed successfully".to_owned()
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            stderr
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Protontricks failed without a diagnostic message")
                .trim()
                .to_owned()
        };
        let success = output.status.success();
        results.push(RuntimeComponentResult {
            id: id.into(),
            label: label.into(),
            success,
            detail,
        });
        if !success {
            break;
        }
    }
    log.sync_all().map_err(|error| error.to_string())?;
    Ok(results)
}

/// NSIS silent install arguments for TeamSpeak 3. Overwolf is strictly opt-in
/// via `/Overwolf`, so passing only `/S` installs TeamSpeak without Overwolf.
fn silent_installer_args() -> &'static [&'static str] {
    &["/S"]
}

/// Silently installs TeamSpeak 3.6.2 into Arma's Proton prefix without
/// Overwolf, verifies no Overwolf artifacts were created, and disables the
/// Gamepad and Joystick Hotkey Support plugin that crashes under Proton.
pub async fn install_teamspeak() -> Result<String, String> {
    let prefix = initialized_prefix()?;
    if crate::protontricks::detect_launch().is_none() {
        return Err(
            "protontricks is not installed (install via your package manager or Flatpak)".into(),
        );
    }
    if teamspeak_running() {
        return Err("Close TeamSpeak 3 before reinstalling it.".into());
    }
    tokio::task::spawn_blocking({
        let prefix = prefix.clone();
        move || backup_prefix(&prefix, "before-teamspeak")
    })
    .await
    .map_err(|error| error.to_string())??;

    let cached_installer = download_installer().await?;
    let staged_installer = stage_installer_in_prefix(&prefix, &cached_installer)?;
    let log = log_path("teamspeak-installer.log")?;
    let stdout = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|error| error.to_string())?;
    let stderr = stdout.try_clone().map_err(|error| error.to_string())?;

    let mut command = crate::protontricks::launch_command(APP_ID, &staged_installer, &[])?;
    command
        .args(silent_installer_args())
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(&staged_installer);
            return Err(error.to_string());
        }
    };

    let started = Instant::now();
    let wait_result = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if started.elapsed() >= SILENT_INSTALL_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!(
                        "TeamSpeak silent installer timed out after 5 minutes. Log: {}",
                        log.display()
                    ));
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => break Err(error.to_string()),
        }
    };
    let _ = fs::remove_file(&staged_installer);
    let status = wait_result?;

    if !status.success() {
        return Err(format!(
            "TeamSpeak installer exited with {status}. Log: {}",
            log.display()
        ));
    }

    if teamspeak_exe(&prefix).is_none() {
        return Err(format!(
            "TeamSpeak executable was not found after installation. Log: {}",
            log.display()
        ));
    }

    let overwolf = overwolf_artifacts(&prefix);
    if !overwolf.is_empty() {
        return Err(format!(
            "Unexpected Overwolf files detected at {}. Remove them or restore your prefix backup.",
            overwolf[0].display()
        ));
    }

    let disabled = disable_gamepad_plugin(&prefix)?;
    if disabled > 0 {
        Ok("TeamSpeak 3.6.2 installed without Overwolf (controller crash fix applied)".into())
    } else {
        Ok("TeamSpeak 3.6.2 installed without Overwolf".into())
    }
}

/// Disables TeamSpeak's built-in Gamepad & Joystick Hotkey plugin so connected
/// controllers or flight sticks do not crash TeamSpeak inside Proton.
pub fn fix_gamepad_plugin() -> Result<String, String> {
    let prefix = initialized_prefix()?;
    if teamspeak_running() {
        return Err("Close TeamSpeak 3 first so the plugin can be disabled.".into());
    }
    let count = disable_gamepad_plugin(&prefix)?;
    if count > 0 {
        Ok("Disabled Gamepad and Joystick Hotkey Support plugin".into())
    } else {
        Ok("Controller crash fix is already applied".into())
    }
}

pub fn disable_gamepad_plugin(prefix: &Path) -> Result<usize, String> {
    let mut disabled = 0;
    for path in gamepad_plugin_paths(prefix) {
        let target = path.with_extension("dll.disabled");
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&path, &target).map_err(|error| {
            format!(
                "could not disable {}: {error}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )
        })?;
        disabled += 1;
    }
    Ok(disabled)
}

fn gamepad_plugin_paths(prefix: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(exe) = teamspeak_exe(prefix)
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("plugins").join(GAMEPAD_PLUGIN_DLL));
    }
    candidates.push(crate::voice_plugins::ts3_plugins_dir(prefix).join(GAMEPAD_PLUGIN_DLL));
    candidates
        .into_iter()
        .filter(|path| path.is_file())
        .collect()
}

fn overwolf_artifacts(prefix: &Path) -> Vec<PathBuf> {
    [
        "pfx/drive_c/Program Files (x86)/Overwolf",
        "pfx/drive_c/Program Files/Overwolf",
        "pfx/drive_c/users/steamuser/AppData/Local/Overwolf",
    ]
    .into_iter()
    .map(|relative| prefix.join(relative))
    .filter(|path| path.exists())
    .collect()
}

fn stage_installer_in_prefix(prefix: &Path, cached: &Path) -> Result<PathBuf, String> {
    let temp_dir = prefix.join("pfx/drive_c/users/steamuser/Temp");
    fs::create_dir_all(&temp_dir).map_err(|error| error.to_string())?;
    let file_name = cached
        .file_name()
        .ok_or_else(|| "invalid TeamSpeak installer path".to_owned())?;
    let staged = temp_dir.join(file_name);
    fs::copy(cached, &staged).map_err(|error| format!("could not stage installer: {error}"))?;
    Ok(staged)
}

pub fn launch_teamspeak() -> Result<ProcessLaunchResult, String> {
    launch_teamspeak_with_url(None)
}

pub fn launch_teamspeak_with_url(url: Option<&str>) -> Result<ProcessLaunchResult, String> {
    let prefix = initialized_prefix()?;
    let executable = teamspeak_exe(&prefix)
        .ok_or_else(|| "Windows TeamSpeak 3.6.2 is not installed in Arma's prefix".to_owned())?;
    let log = log_path("teamspeak-launch.log")?;
    let stdout = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|error| error.to_string())?;
    let stderr = stdout.try_clone().map_err(|error| error.to_string())?;
    let mut cmd = crate::protontricks::launch_command(APP_ID, &executable, &[])?;
    if let Some(ts_url) = url.filter(|u| !u.trim().is_empty()) {
        cmd.arg(ts_url.trim());
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|error| error.to_string())?;
    let process_id = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(ProcessLaunchResult {
        process_id,
        log_file: path_string(log),
    })
}

/// Starts TeamSpeak in Arma's prefix if it is installed and not already running.
/// Returns `Ok(true)` if TeamSpeak was started, `Ok(false)` if not installed or
/// already running.
pub fn launch_if_installed_and_stopped() -> Result<bool, String> {
    let Ok(prefix) = initialized_prefix() else {
        return Ok(false);
    };
    if teamspeak_exe(&prefix).is_none() || teamspeak_running() {
        return Ok(false);
    }
    launch_teamspeak()?;
    Ok(true)
}

pub fn install_dark_theme(look: &crate::look::Look) -> Result<PluginInstallResult, String> {
    let ts3_dir = crate::ts3_theme::install(look)?;
    Ok(PluginInstallResult {
        destination: path_string(ts3_dir.join("styles/Stepoff.qss")),
        backup: None,
    })
}

pub fn remove_dark_theme() -> Result<PluginInstallResult, String> {
    let ts3_dir = crate::ts3_theme::ts3_config_dir()
        .ok_or_else(|| "TeamSpeak 3 config folder not found".to_owned())?;
    crate::ts3_theme::remove()?;
    Ok(PluginInstallResult {
        destination: path_string(ts3_dir.join("styles/Stepoff.qss")),
        backup: None,
    })
}

pub(crate) fn initialized_prefix() -> Result<PathBuf, String> {
    crate::steam::discover_arma()
        .map(|item| item.prefix_directory)
        .filter(|path| path.join("pfx/drive_c").is_dir())
        .ok_or_else(|| "Arma's Proton prefix is not initialized".to_owned())
}

fn teamspeak_exe(prefix: &Path) -> Option<PathBuf> {
    [
        "pfx/drive_c/Program Files/TeamSpeak 3 Client/ts3client_win64.exe",
        "pfx/drive_c/Program Files (x86)/TeamSpeak 3 Client/ts3client_win64.exe",
    ]
    .into_iter()
    .map(|path| prefix.join(path))
    .find(|path| path.is_file())
}

fn backup_prefix(prefix: &Path, label: &str) -> Result<PathBuf, String> {
    let compatdata = prefix
        .parent()
        .ok_or_else(|| "invalid prefix location".to_owned())?;
    let root = compatdata.join(".stepoff-backups");
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let archive = root.join(format!("107410-pfx-{label}-{}.tar.zst", timestamp()?));
    let status = crate::process::host_command("tar")
        .args(["--zstd", "-C"])
        .arg(prefix)
        .arg("-cf")
        .arg(&archive)
        .arg("pfx")
        .status()
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err(format!(
            "prefix backup failed with {status}; no changes were made"
        ));
    }
    Ok(archive)
}

async fn download_installer() -> Result<PathBuf, String> {
    let cache = user_home()?.join(".cache/stepoff");
    fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
    let installer = cache.join(format!("TeamSpeak3-Client-win64-{TS_VERSION}.exe"));
    if valid_pe_installer(&installer) {
        return Ok(installer);
    }
    let part = installer.with_extension("exe.part");
    let mut response = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| error.to_string())?
        .get(TS_URL)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.to_string())?;
    if response
        .content_length()
        .is_some_and(|size| size > MAX_INSTALLER_BYTES)
    {
        return Err("TeamSpeak installer exceeds the safe download size".into());
    }
    let mut file = fs::File::create(&part).map_err(|error| error.to_string())?;
    let mut total = 0_u64;
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        total += chunk.len() as u64;
        if total > MAX_INSTALLER_BYTES {
            let _ = fs::remove_file(&part);
            return Err("TeamSpeak installer exceeds the safe download size".into());
        }
        file.write_all(&chunk).map_err(|error| error.to_string())?;
    }
    file.sync_all().map_err(|error| error.to_string())?;
    fs::rename(&part, &installer).map_err(|error| error.to_string())?;
    if !valid_pe_installer(&installer) {
        let _ = fs::remove_file(&installer);
        return Err("downloaded TeamSpeak installer is not a valid Windows executable".into());
    }
    Ok(installer)
}

fn valid_pe_installer(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0_u8; 2];
    use std::io::Read;
    file.read_exact(&mut magic).is_ok()
        && magic == *b"MZ"
        && file
            .metadata()
            .is_ok_and(|metadata| metadata.len() > 1024 * 1024)
}

fn pipewire_device(target: &str) -> Option<String> {
    let output = crate::process::host_command("wpctl")
        .args(["inspect", target])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| {
            let value = line.trim().strip_prefix("* node.description = ")?;
            Some(value.trim_matches('"').to_owned())
        })
}

fn log_path(name: &str) -> Result<PathBuf, String> {
    let directory = user_home()?.join(".local/state/stepoff/logs");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory.join(name))
}

fn user_home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_owned())
}
fn timestamp() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|error| error.to_string())
}
fn display(path: Option<PathBuf>) -> Option<String> {
    path.map(path_string)
}
fn path_string(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_installer_omits_overwolf() {
        let args = silent_installer_args();
        assert!(args.contains(&"/S"));
        assert!(!args.iter().any(|arg| arg.eq_ignore_ascii_case("/overwolf")));
    }

    #[test]
    fn disables_gamepad_plugin_in_install_and_appdata_folders() {
        let temp = tempfile::tempdir().unwrap();
        let prefix = temp.path();
        let install_dir = prefix.join("pfx/drive_c/Program Files/TeamSpeak 3 Client");
        let install_plugin = install_dir.join("plugins").join(GAMEPAD_PLUGIN_DLL);
        let appdata_plugin = crate::voice_plugins::ts3_plugins_dir(prefix).join(GAMEPAD_PLUGIN_DLL);
        fs::create_dir_all(install_plugin.parent().unwrap()).unwrap();
        fs::create_dir_all(appdata_plugin.parent().unwrap()).unwrap();
        fs::write(install_dir.join("ts3client_win64.exe"), b"MZ").unwrap();
        fs::write(&install_plugin, b"dll").unwrap();
        fs::write(&appdata_plugin, b"dll").unwrap();

        assert_eq!(gamepad_plugin_paths(prefix).len(), 2);
        assert_eq!(disable_gamepad_plugin(prefix).unwrap(), 2);
        assert!(gamepad_plugin_paths(prefix).is_empty());
        assert!(install_plugin.with_extension("dll.disabled").is_file());
        assert!(appdata_plugin.with_extension("dll.disabled").is_file());
    }

    #[test]
    fn detects_unexpected_overwolf_directories() {
        let temp = tempfile::tempdir().unwrap();
        let prefix = temp.path();
        assert!(overwolf_artifacts(prefix).is_empty());
        let overwolf = prefix.join("pfx/drive_c/Program Files (x86)/Overwolf");
        fs::create_dir_all(&overwolf).unwrap();
        assert_eq!(overwolf_artifacts(prefix), vec![overwolf]);
    }
}
