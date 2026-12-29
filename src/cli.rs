//! Command-line argument parsing (`--profile`, `--launch`, `--sync-all`,
//! `--import`, `--version`, `--help`) and per-profile desktop shortcut creation.

use std::{ffi::OsString, path::PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupRequest {
    pub profile: Option<String>,
    pub auto_launch: bool,
    pub sync_all: bool,
    pub open_file: Option<PathBuf>,
    pub print_version: bool,
    pub print_help: bool,
}

pub fn parse<I>(args: I) -> StartupRequest
where
    I: IntoIterator<Item = OsString>,
{
    let mut req = StartupRequest::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "-V" | "--version" => req.print_version = true,
            "-h" | "--help" => req.print_help = true,
            "--launch" => req.auto_launch = true,
            "--sync-all" => req.sync_all = true,
            "--profile" => {
                if let Some(name) = iter.next() {
                    let s = name.to_string_lossy().trim().to_owned();
                    if !s.is_empty() {
                        req.profile = Some(s);
                    }
                }
            }
            "--import" => {
                if let Some(path) = iter.next() {
                    req.open_file = Some(PathBuf::from(path));
                }
            }
            other if other.starts_with("--profile=") => {
                let s = other.trim_start_matches("--profile=").trim();
                if !s.is_empty() {
                    req.profile = Some(s.to_owned());
                }
            }
            other if other.starts_with("--import=") => {
                let s = other.trim_start_matches("--import=").trim();
                if !s.is_empty() {
                    req.open_file = Some(PathBuf::from(s));
                }
            }
            other if !other.starts_with('-') && req.open_file.is_none() => {
                let path = PathBuf::from(&arg);
                if path.is_file() {
                    req.open_file = Some(path);
                }
            }
            _ => {}
        }
    }
    req
}

pub fn help_text() -> String {
    format!(
        "Stepoff {}\n\
         Arma 3 launcher, Arma3Sync and Swifty client.\n\n\
         USAGE:\n\
         \x20 stepoff [OPTIONS] [PRESET_OR_BUNDLE_FILE]\n\n\
         OPTIONS:\n\
         \x20 --profile <NAME>   Switch to the named launcher profile on startup\n\
         \x20 --launch           Launch Arma 3 automatically once ready\n\
         \x20 --sync-all         Check all configured repositories on startup\n\
         \x20 --import <FILE>    Import an Arma 3 HTML preset or .stepoff unit bundle\n\
         \x20 -V, --version      Print version and exit\n\
         \x20 -h, --help         Print help and exit\n",
        env!("CARGO_PKG_VERSION")
    )
}

/// Creates a desktop shortcut (and Linux application entry) that launches
/// Stepoff directly into `profile_name` and starts Arma 3.
pub fn create_profile_shortcut(profile_name: &str) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    create_profile_shortcut_with_exe(profile_name, &exe)
}

#[cfg(target_os = "linux")]
fn create_profile_shortcut_with_exe(
    profile_name: &str,
    exe: &std::path::Path,
) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_owned())?;
    let slug: String = profile_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let escaped_exe = exe.display().to_string().replace('"', "\\\"");
    let escaped_profile = profile_name.replace('"', "\\\"");
    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Stepoff ({profile_name})\n\
         Comment=Launch Arma 3 with Stepoff profile {profile_name}\n\
         Exec=\"{escaped_exe}\" --profile \"{escaped_profile}\" --launch\n\
         Icon=stepoff\n\
         Categories=Game;\n\
         Terminal=false\n"
    );

    let apps_dir = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))
        .join("applications");
    std::fs::create_dir_all(&apps_dir).map_err(|error| error.to_string())?;
    let app_desktop = apps_dir.join(format!("stepoff-profile-{slug}.desktop"));
    std::fs::write(&app_desktop, &entry).map_err(|error| error.to_string())?;
    let _ = std::fs::set_permissions(&app_desktop, std::fs::Permissions::from_mode(0o755));

    let desktop_dir = home.join("Desktop");
    if desktop_dir.is_dir() {
        let safe_name = profile_name.replace(['/', '\\', ':'], "_");
        let desktop_file = desktop_dir.join(format!("Stepoff - {safe_name}.desktop"));
        std::fs::write(&desktop_file, &entry).map_err(|error| error.to_string())?;
        let _ = std::fs::set_permissions(&desktop_file, std::fs::Permissions::from_mode(0o755));
        return Ok(desktop_file);
    }
    Ok(app_desktop)
}

#[cfg(windows)]
fn create_profile_shortcut_with_exe(
    profile_name: &str,
    exe: &std::path::Path,
) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let user_profile = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| "USERPROFILE is not set".to_owned())?;
    let desktop = user_profile.join("Desktop");
    let safe_name = profile_name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    let lnk = desktop.join(format!("Stepoff - {safe_name}.lnk"));
    let ps_escape = |s: &str| s.replace('\'', "''");
    let args = format!("--profile \"{}\" --launch", profile_name.replace('"', ""));
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $sc = $ws.CreateShortcut('{}'); \
         $sc.TargetPath = '{}'; \
         $sc.Arguments = '{}'; \
         $sc.WorkingDirectory = '{}'; \
         $sc.Save()",
        ps_escape(&lnk.to_string_lossy()),
        ps_escape(&exe.to_string_lossy()),
        ps_escape(&args),
        ps_escape(&exe.parent().unwrap_or(exe).to_string_lossy()),
    );
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err("Failed to create Windows desktop shortcut".into());
    }
    Ok(lnk)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn create_profile_shortcut_with_exe(
    _profile_name: &str,
    _exe: &std::path::Path,
) -> Result<PathBuf, String> {
    Err("Desktop shortcuts are not supported on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_profile_launch_sync_and_version_flags() {
        let req = parse(
            ["--profile", "Friday Op", "--launch", "--sync-all"]
                .into_iter()
                .map(OsString::from),
        );
        assert_eq!(req.profile.as_deref(), Some("Friday Op"));
        assert!(req.auto_launch);
        assert!(req.sync_all);
        assert!(!req.print_version);

        let eq = parse(
            ["--profile=Zeus", "--import=/tmp/preset.html", "-V"]
                .into_iter()
                .map(OsString::from),
        );
        assert_eq!(eq.profile.as_deref(), Some("Zeus"));
        assert_eq!(eq.open_file, Some(PathBuf::from("/tmp/preset.html")));
        assert!(eq.print_version);
    }
}
