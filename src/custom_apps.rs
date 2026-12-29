//! User-defined external applications (OpenTrack, TrackIR, OBS, scripts, etc.)
//! with optional automatic launch alongside Arma 3.

use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomApp {
    pub id: String,
    pub name: String,
    pub executable: String,
    #[serde(default)]
    pub arguments: String,
    #[serde(default)]
    pub launch_with_arma: bool,
}

#[derive(Default, Deserialize, Serialize)]
struct CustomAppsConfig {
    #[serde(default)]
    apps: Vec<CustomApp>,
}

pub fn list() -> Result<Vec<CustomApp>, String> {
    Ok(load()?.apps)
}

pub fn add(
    name: String,
    executable: String,
    arguments: String,
    launch_with_arma: bool,
) -> Result<Vec<CustomApp>, String> {
    let name = name.trim().to_owned();
    let executable = executable.trim().to_owned();
    let arguments = arguments.trim().to_owned();
    validate_entry(&name, &executable)?;

    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    let mut config = load()?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    config.apps.push(CustomApp {
        id: format!("app-{stamp:x}"),
        name,
        executable,
        arguments,
        launch_with_arma,
    });
    save(&config)?;
    Ok(config.apps)
}

pub fn set_launch_with_arma(id: &str, enabled: bool) -> Result<Vec<CustomApp>, String> {
    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    let mut config = load()?;
    let app = config
        .apps
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or_else(|| "external app not found".to_owned())?;
    app.launch_with_arma = enabled;
    save(&config)?;
    Ok(config.apps)
}

pub fn remove(id: &str) -> Result<Vec<CustomApp>, String> {
    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    let mut config = load()?;
    let before = config.apps.len();
    config.apps.retain(|item| item.id != id);
    if config.apps.len() == before {
        return Err("external app not found".into());
    }
    save(&config)?;
    Ok(config.apps)
}

pub fn launch(app: &CustomApp) -> Result<(), String> {
    validate_entry(&app.name, &app.executable)?;
    let exe = Path::new(&app.executable);
    if !exe.exists() {
        return Err(format!("{} was not found", app.executable));
    }
    let args = crate::launcher_options::split_arguments(&app.arguments);
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(parent) = exe.parent().filter(|p| p.is_dir()) {
        cmd.current_dir(parent);
    }
    let mut child = cmd
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", app.name))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Launches every configured custom app with `launch_with_arma == true`.
/// Returns any `(app_name, error)` failures.
pub fn launch_auto_apps() -> Vec<(String, String)> {
    let Ok(apps) = list() else {
        return Vec::new();
    };
    let mut failures = Vec::new();
    for app in apps.into_iter().filter(|a| a.launch_with_arma) {
        if let Err(error) = launch(&app) {
            failures.push((app.name, error));
        }
    }
    failures
}

fn validate_entry(name: &str, executable: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("App name must be 1 to 80 characters".into());
    }
    if executable.is_empty() || executable.contains(['\0', '\n', '\r']) {
        return Err("Choose a valid executable path".into());
    }
    if !Path::new(executable).is_absolute() {
        return Err("Executable path must be a full absolute path".into());
    }
    Ok(())
}

fn config_path() -> Result<PathBuf, String> {
    crate::persistence::config_path("external-apps.toml")
}

fn load() -> Result<CustomAppsConfig, String> {
    crate::persistence::load(&config_path()?)
}

fn save(config: &CustomAppsConfig) -> Result<(), String> {
    crate::persistence::save(&config_path()?, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_name_and_absolute_executable() {
        assert!(validate_entry("", "/usr/bin/true").is_err());
        assert!(validate_entry("TrackIR", "relative/path.exe").is_err());
        #[cfg(unix)]
        assert!(validate_entry("OpenTrack", "/usr/bin/opentrack").is_ok());
        #[cfg(windows)]
        assert!(validate_entry("OpenTrack", r"C:\Program Files\opentrack\opentrack.exe").is_ok());
    }
}
