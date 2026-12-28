//! Unified Protontricks discovery and invocation for native packages and Flatpak.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Command,
};

pub const FLATPAK_APP_ID: &str = "com.github.Matoking.protontricks";
pub const FLATPAK_STEAM_ID: &str = "com.valvesoftware.Steam";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Native,
    Flatpak,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Native",
            Self::Flatpak => "Flatpak",
        }
    }
}

/// Detects the backend used to launch Windows executables inside a Proton prefix.
pub fn detect_launch() -> Option<Backend> {
    if command_exists("protontricks-launch") {
        Some(Backend::Native)
    } else if flatpak_installed(FLATPAK_APP_ID) {
        Some(Backend::Flatpak)
    } else {
        None
    }
}

/// Detects the backend used to run Winetricks verbs inside a Proton prefix.
pub fn detect_winetricks() -> Option<Backend> {
    if command_exists("protontricks") {
        Some(Backend::Native)
    } else if flatpak_installed(FLATPAK_APP_ID) {
        Some(Backend::Flatpak)
    } else {
        None
    }
}

pub fn command_exists(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// Checks whether `flatpak` is on `PATH` and `app_id` is installed in user or
/// system Flatpak storage. Probing reads metadata directories only and never
/// spawns a subprocess.
pub fn flatpak_installed(app_id: &str) -> bool {
    if !command_exists("flatpak") {
        return false;
    }
    flatpak_install_roots().into_iter().any(|root| {
        let app_dir = root.join("app").join(app_id);
        app_dir.join("current").exists() || app_dir.is_dir()
    })
}

fn flatpak_install_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(user_dir) = std::env::var_os("FLATPAK_USER_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    {
        roots.push(user_dir);
    } else if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        roots.push(home.join(".local/share/flatpak"));
    }
    if let Some(system_dir) = std::env::var_os("FLATPAK_SYSTEM_DIR") {
        if !system_dir.is_empty() {
            roots.push(PathBuf::from(system_dir));
        }
    } else {
        roots.push(PathBuf::from("/var/lib/flatpak"));
    }
    roots
}

/// Builds a command to run a single Winetricks verb inside `app_id`'s prefix.
pub fn winetricks_command(app_id: &str, verb: &str) -> Result<Command, String> {
    let backend = detect_winetricks().ok_or_else(|| {
        "protontricks is not installed (install via your package manager or Flatpak)".to_owned()
    })?;
    Ok(winetricks_command_for(backend, app_id, verb))
}

fn winetricks_command_for(backend: Backend, app_id: &str, verb: &str) -> Command {
    match backend {
        Backend::Native => {
            let mut command = crate::process::host_command("protontricks");
            // Everything after APP_ID is passed through to Winetricks. In
            // particular, `-q` is a Winetricks option, not a Protontricks option.
            command.args([app_id, "-q", verb]);
            command
        }
        Backend::Flatpak => {
            let mut command = crate::process::host_command("flatpak");
            command.args(["run", FLATPAK_APP_ID, app_id, "-q", verb]);
            command
        }
    }
}

/// Builds a command to launch a Windows executable inside `app_id`'s Proton
/// prefix. For Flatpak Protontricks, `extra_ro_paths` are forwarded as
/// read-only `--filesystem` grants so custom mod directories on secondary
/// drives remain accessible inside the sandbox.
pub fn launch_command(
    app_id: &str,
    executable: &Path,
    extra_ro_paths: &[&Path],
) -> Result<Command, String> {
    let backend = detect_launch().ok_or_else(|| {
        "protontricks is not installed (install via your package manager or Flatpak)".to_owned()
    })?;
    Ok(launch_command_for(
        backend,
        app_id,
        executable,
        extra_ro_paths,
    ))
}

fn launch_command_for(
    backend: Backend,
    app_id: &str,
    executable: &Path,
    extra_ro_paths: &[&Path],
) -> Command {
    match backend {
        Backend::Native => {
            let mut command = crate::process::host_command("protontricks-launch");
            command.args(["--appid", app_id]).arg(executable);
            command
        }
        Backend::Flatpak => {
            let mut command = crate::process::host_command("flatpak");
            command.arg("run");
            let mut seen = HashSet::new();
            for path in extra_ro_paths {
                let value = path.to_string_lossy();
                if !value.is_empty() && seen.insert(value.into_owned()) {
                    command.arg(format!("--filesystem={}:ro", path.display()));
                }
            }
            command
                .args([
                    "--command=protontricks-launch",
                    FLATPAK_APP_ID,
                    "--appid",
                    app_id,
                ])
                .arg(executable);
            command
        }
    }
}

/// Command prefix shown in Launcher Options' CLI preview.
pub fn preview_prefix(app_id: &str) -> Vec<String> {
    match detect_launch() {
        Some(Backend::Flatpak) => vec![
            "flatpak".into(),
            "run".into(),
            "--command=protontricks-launch".into(),
            FLATPAK_APP_ID.into(),
            "--appid".into(),
            app_id.into(),
        ],
        Some(Backend::Native) | None => vec![
            "protontricks-launch".into(),
            "--appid".into(),
            app_id.into(),
        ],
    }
}

/// Returns `true` when `path` sits outside the user's home directory (for
/// example `/run/media/...` on Steam Deck or a secondary drive under `/mnt/...`),
/// where Flatpak Protontricks may require an explicit `flatpak override`.
pub fn is_external_mount(path: &Path) -> bool {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return false;
    };
    !path.starts_with(&home)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(command: &Command) -> Vec<String> {
        std::iter::once(command.get_program().to_string_lossy().into_owned())
            .chain(
                command
                    .get_args()
                    .map(|arg| arg.to_string_lossy().into_owned()),
            )
            .collect()
    }

    #[test]
    fn builds_native_and_flatpak_winetricks_commands() {
        assert_eq!(
            args(&winetricks_command_for(
                Backend::Native,
                "107410",
                "d3dcompiler_43"
            )),
            ["protontricks", "107410", "-q", "d3dcompiler_43"]
        );
        assert_eq!(
            args(&winetricks_command_for(
                Backend::Flatpak,
                "107410",
                "mfc140"
            )),
            ["flatpak", "run", FLATPAK_APP_ID, "107410", "-q", "mfc140"]
        );
    }

    #[test]
    fn builds_native_and_flatpak_launch_commands_with_deduped_grants() {
        let exe = Path::new("/games/arma3_x64.exe");
        assert_eq!(
            args(&launch_command_for(Backend::Native, "107410", exe, &[])),
            [
                "protontricks-launch",
                "--appid",
                "107410",
                "/games/arma3_x64.exe"
            ]
        );
        let mod_a = Path::new("/mnt/mods");
        let mod_b = Path::new("/run/media/deck/mods");
        assert_eq!(
            args(&launch_command_for(
                Backend::Flatpak,
                "107410",
                exe,
                &[mod_a, mod_a, mod_b]
            )),
            [
                "flatpak",
                "run",
                "--filesystem=/mnt/mods:ro",
                "--filesystem=/run/media/deck/mods:ro",
                "--command=protontricks-launch",
                FLATPAK_APP_ID,
                "--appid",
                "107410",
                "/games/arma3_x64.exe"
            ]
        );
    }
}
