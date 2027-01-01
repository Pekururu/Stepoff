use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

use crate::model::{
    DiagnosticCheck, DiagnosticLog, DiagnosticPath, DiagnosticReport, DiagnosticStatus,
    PrefixBackup, SupportBundle,
};

pub fn report() -> DiagnosticReport {
    let installation = crate::steam::discover_arma();
    let voice = crate::voice::status();
    let mut checks = Vec::new();
    let executable = installation
        .as_ref()
        .map(|item| item.game_directory.join("arma3_x64.exe"));
    checks.push(simple_check(
        "arma",
        "Arma 3",
        executable.as_ref().is_some_and(|path| path.is_file()),
        "Game executable found",
        if installation.is_some() {
            "arma3_x64.exe is missing"
        } else {
            "Arma 3 could not be found"
        },
        executable
            .as_ref()
            .map(|path| display(path))
            .unwrap_or_default(),
    ));
    let prefix_ready = installation
        .as_ref()
        .is_some_and(|item| item.prefix_directory.join("pfx/drive_c").is_dir());
    checks.push(simple_check(
        "prefix",
        "Compatibility environment",
        prefix_ready,
        "Ready",
        "Launch Arma once to finish setup",
        installation
            .as_ref()
            .map(|item| display(&item.prefix_directory))
            .unwrap_or_default(),
    ));
    checks.push(protontricks_check());
    if crate::protontricks::detect_launch() == Some(crate::protontricks::Backend::Flatpak)
        && let Some(item) = installation.as_ref()
        && crate::protontricks::is_external_mount(&item.prefix_directory)
    {
        let mount = item
            .prefix_directory
            .ancestors()
            .nth(2)
            .unwrap_or(&item.prefix_directory);
        checks.push(DiagnosticCheck {
            id: "flatpak-storage".into(),
            label: "Flatpak storage access".into(),
            status: DiagnosticStatus::Warning,
            summary: "External drive detected".into(),
            detail: format!(
                "If launching fails on a secondary drive or SD card, run: flatpak override --user --filesystem={} {}",
                mount.display(),
                crate::protontricks::FLATPAK_APP_ID
            ),
        });
    }
    checks.push(vulkan_check());
    checks.push(simple_check(
        "audio",
        "Audio",
        voice.pipewire_available,
        "PipeWire is ready",
        "PipeWire is unavailable",
        format!(
            "Input: {} · Output: {}",
            voice.audio_input.as_deref().unwrap_or("unknown"),
            voice.audio_output.as_deref().unwrap_or("unknown")
        ),
    ));
    checks.push(DiagnosticCheck {
        id: "proton".into(),
        label: "Proton version".into(),
        status: if crate::steam::selected_proton().is_some() {
            DiagnosticStatus::Pass
        } else {
            DiagnosticStatus::Warning
        },
        summary: crate::steam::selected_proton().unwrap_or_else(|| "Not set in Steam".into()),
        detail: "Steam controls the compatibility tool used for Arma 3. Set one under Arma 3 → Properties → Compatibility, or as Steam's default under Settings → Compatibility.".into(),
    });
    let sources = crate::sources::list().unwrap_or_default();
    let usable_sources = sources
        .iter()
        .filter(|source| {
            source.enabled && matches!(source.status, crate::sources::SourceStatus::Ready)
        })
        .count();
    checks.push(DiagnosticCheck {
        id: "sources".into(),
        label: "Addon sources".into(),
        status: if usable_sources > 0 {
            DiagnosticStatus::Pass
        } else {
            DiagnosticStatus::Warning
        },
        summary: format!("{usable_sources} ready"),
        detail: format!("{} configured addon search directories", sources.len()),
    });
    checks.push(DiagnosticCheck {
        id: "voice".into(),
        label: "TeamSpeak 3".into(),
        status: if voice.teamspeak_installed {
            DiagnosticStatus::Pass
        } else {
            DiagnosticStatus::Warning
        },
        summary: if voice.teamspeak_installed {
            "Installed".into()
        } else {
            "Not installed".into()
        },
        detail: voice
            .teamspeak_executable
            .unwrap_or_else(|| "TFAR, ACRE2, and TRE need it in Arma's prefix.".into()),
    });
    if let Some(item) = installation.as_ref() {
        checks.push(space_check(&item.game_directory));
    }

    DiagnosticReport {
        paths: paths(installation.as_ref()),
        logs: logs(installation.as_ref()),
        backups: backups(installation.as_ref()),
        checks,
    }
}

pub fn collect_support_bundle() -> Result<SupportBundle, String> {
    let stamp = timestamp()?;
    let state = state_dir()?;
    fs::create_dir_all(&state).map_err(|error| error.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix("support-")
        .tempdir_in(&state)
        .map_err(|error| error.to_string())?;
    let stage_path = staging.path();
    let downloads = user_home()?.join("Downloads");
    let output_dir = if downloads.is_dir() {
        downloads
    } else {
        state.clone()
    };
    let name = stage_path
        .file_name()
        .ok_or_else(|| "invalid support staging path".to_owned())?;
    let archive = output_dir.join(format!(
        "stepoff-{stamp}-{}.tar.zst",
        name.to_string_lossy()
    ));
    let pending =
        tempfile::NamedTempFile::new_in(&output_dir).map_err(|error| error.to_string())?;
    let report = report();
    let mut settings = crate::launcher_options::load().ok();
    write(
        &stage_path.join("diagnostics.json"),
        serde_json::to_vec_pretty(&report)
            .map_err(|error| error.to_string())?
            .as_slice(),
    )?;
    let mut included = 1;
    for log in &report.logs {
        let source = Path::new(&log.path);
        if source.is_file() {
            let bytes = fs::read(source).map_err(|error| error.to_string())?;
            if let Ok(text) = std::str::from_utf8(&bytes)
                && !text.contains('\0')
            {
                let passwords = settings
                    .iter()
                    .flat_map(|settings| &settings.servers)
                    .filter_map(|server| server.password.as_deref())
                    .filter(|password| !password.is_empty());
                let redacted = redact_support_log(text, passwords);
                write(&stage_path.join(safe_name(&log.name)), redacted.as_bytes())?;
                included += 1;
            }
        }
    }
    if let Some(settings) = &mut settings {
        for server in &mut settings.servers {
            server.password = server.password.as_ref().map(|_| "<redacted>".into());
        }
        let output = toml::to_string_pretty(settings).map_err(|error| error.to_string())?;
        write(
            &stage_path.join("launcher-settings.toml"),
            output.as_bytes(),
        )?;
        included += 1;
    }
    if let Ok(groups) = crate::addon_groups::list() {
        let output =
            toml::to_string_pretty(&std::collections::BTreeMap::from([("groups", groups)]))
                .map_err(|error| error.to_string())?;
        write(&stage_path.join("addon-groups.toml"), output.as_bytes())?;
        included += 1;
    }
    let status = crate::process::host_command("tar")
        .args(["--zstd", "-C"])
        .arg(&state)
        .arg("-cf")
        .arg(pending.path())
        .arg(name)
        .status()
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err(format!("support archive creation failed with {status}"));
    }
    pending
        .persist_noclobber(&archive)
        .map_err(|error| error.to_string())?;
    Ok(SupportBundle {
        archive: display(&archive),
        included_files: included,
    })
}

fn redact_support_log<'a>(log: &str, passwords: impl Iterator<Item = &'a str>) -> String {
    static CREDENTIAL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)-password\b|(?:https?|ftp)://[^/\s@]+@")
            .expect("valid support log redaction pattern")
    });
    let passwords: Vec<_> = passwords.collect();
    let mut redacted = String::new();
    for line in log.split_inclusive('\n') {
        if CREDENTIAL.is_match(line) || passwords.iter().any(|password| line.contains(password)) {
            redacted.push_str("<redacted credential-bearing log line>\n");
        } else {
            redacted.push_str(line);
        }
    }
    redacted
}

fn paths(installation: Option<&crate::steam::ArmaInstallation>) -> Vec<DiagnosticPath> {
    let mut result = Vec::new();
    if let Some(item) = installation {
        result.push(path_item(
            "game",
            "Arma installation",
            item.game_directory.clone(),
        ));
        result.push(path_item(
            "prefix",
            "Compatibility files",
            item.prefix_directory.clone(),
        ));
        let profiles = item
            .prefix_directory
            .join("pfx/drive_c/users/steamuser/Documents/Arma 3");
        result.push(path_item("profiles", "Arma profiles", profiles));
    }
    if let Ok(path) = state_dir() {
        result.push(path_item("logs", "Launcher logs", path.join("logs")));
    }
    result
}

fn logs(installation: Option<&crate::steam::ArmaInstallation>) -> Vec<DiagnosticLog> {
    let mut files = Vec::new();
    if let Ok(directory) = state_dir().map(|path| path.join("logs"))
        && let Ok(entries) = fs::read_dir(directory)
    {
        files.extend(
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_file()),
        );
    }
    if let Some(item) = installation
        && let Some(rpt) = newest_rpt(&item.prefix_directory)
    {
        files.push(rpt);
    }
    let mut result = files
        .into_iter()
        .filter_map(|path| {
            let metadata = fs::metadata(&path).ok()?;
            Some(DiagnosticLog {
                name: path.file_name()?.to_string_lossy().into_owned(),
                path: display(&path),
                modified: modified(&metadata),
                size: metadata.len(),
            })
        })
        .collect::<Vec<_>>();
    result.sort_by_key(|item| std::cmp::Reverse(item.modified));
    result.truncate(12);
    result
}

fn backups(installation: Option<&crate::steam::ArmaInstallation>) -> Vec<PrefixBackup> {
    let Some(item) = installation else {
        return Vec::new();
    };
    let Some(parent) = item.prefix_directory.parent() else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for directory in [
        parent.join(".stepoff-backups"),
        parent.join(".armasync-backups"),
        parent.join(".lowtac-linux-backups"),
    ] {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for path in entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
        {
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            let Some(name) = path.file_name() else {
                continue;
            };
            result.push(PrefixBackup {
                name: name.to_string_lossy().into_owned(),
                path: display(&path),
                size: metadata.len(),
                modified: modified(&metadata),
            });
        }
    }
    result.sort_by_key(|item| std::cmp::Reverse(item.modified));
    result
}

fn newest_rpt(prefix: &Path) -> Option<PathBuf> {
    WalkDir::new(prefix.join("pfx/drive_c/users"))
        .max_depth(8)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rpt"))
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.into_path())))
        .max_by_key(|(time, _)| *time)
        .map(|(_, path)| path)
}

fn vulkan_check() -> DiagnosticCheck {
    match crate::process::host_command("vulkaninfo")
        .arg("--summary")
        .output()
    {
        Ok(output) if output.status.success() => {
            let detail = String::from_utf8_lossy(&output.stdout)
                .lines()
                .find(|line| line.trim_start().starts_with("deviceName"))
                .unwrap_or("Vulkan initialized")
                .trim()
                .to_owned();
            DiagnosticCheck {
                id: "vulkan".into(),
                label: "Graphics renderer".into(),
                status: DiagnosticStatus::Pass,
                summary: "Vulkan ready".into(),
                detail,
            }
        }
        Ok(output) => DiagnosticCheck {
            id: "vulkan".into(),
            label: "Graphics renderer".into(),
            status: DiagnosticStatus::Fail,
            summary: "Vulkan failed".into(),
            detail: String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or("vulkaninfo failed")
                .into(),
        },
        // Without vulkan-tools, fall back to the installed Vulkan drivers.
        Err(_) => {
            let drivers = vulkan_drivers(&installed_vulkan_manifests());
            if drivers.is_empty() {
                DiagnosticCheck {
                    id: "vulkan".into(),
                    label: "Graphics renderer".into(),
                    status: DiagnosticStatus::Fail,
                    summary: "No Vulkan driver found".into(),
                    detail: "Install your graphics card's Vulkan driver: vulkan-radeon or vulkan-intel from Mesa, or the NVIDIA driver.".into(),
                }
            } else {
                DiagnosticCheck {
                    id: "vulkan".into(),
                    label: "Graphics renderer".into(),
                    status: DiagnosticStatus::Pass,
                    summary: format!("Vulkan driver installed: {}", drivers.join(", ")),
                    detail: "Install vulkan-tools for a full check.".into(),
                }
            }
        }
    }
}

/// File names of the Vulkan driver manifests the loader would find.
fn installed_vulkan_manifests() -> Vec<String> {
    let mut directories = vec![PathBuf::from("/etc/vulkan/icd.d")];
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")));
    directories.extend(data_home);
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    directories.extend(data_dirs.split(':').map(PathBuf::from));
    directories
        .iter()
        .map(|directory| {
            if directory.ends_with("icd.d") {
                directory.clone()
            } else {
                directory.join("vulkan/icd.d")
            }
        })
        .filter_map(|directory| std::fs::read_dir(directory).ok())
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".json"))
        .collect()
}

/// Names the hardware vendors behind driver manifests. Software renderers
/// can't run Arma, so they don't count.
fn vulkan_drivers(manifests: &[String]) -> Vec<&'static str> {
    let mut drivers = Vec::new();
    for manifest in manifests {
        let vendor = match manifest.split(['_', '.']).next().unwrap_or("") {
            "nvidia" => "NVIDIA",
            "radeon" | "amd" => "AMD",
            "intel" => "Intel",
            "nouveau" => "NVIDIA (Nouveau)",
            "asahi" => "Apple",
            _ => continue,
        };
        if !drivers.contains(&vendor) {
            drivers.push(vendor);
        }
    }
    drivers
}

fn space_check(path: &Path) -> DiagnosticCheck {
    match fs2::available_space(path) {
        Ok(value) => DiagnosticCheck {
            id: "space".into(),
            label: "Free storage".into(),
            status: if value > 20 * 1024 * 1024 * 1024 {
                DiagnosticStatus::Pass
            } else {
                DiagnosticStatus::Warning
            },
            summary: format!("{} available", bytes(value)),
            detail: display(path),
        },
        Err(error) => DiagnosticCheck {
            id: "space".into(),
            label: "Free storage".into(),
            status: DiagnosticStatus::Warning,
            summary: "Could not check".into(),
            detail: error.to_string(),
        },
    }
}

fn protontricks_check() -> DiagnosticCheck {
    match crate::protontricks::detect_launch() {
        Some(crate::protontricks::Backend::Native) => {
            let found = std::env::var_os("PATH").and_then(|paths| {
                std::env::split_paths(&paths)
                    .map(|path| path.join("protontricks-launch"))
                    .find(|path| path.is_file())
            });
            DiagnosticCheck {
                id: "protontricks-launch".into(),
                label: "Launch tool".into(),
                status: DiagnosticStatus::Pass,
                summary: "Installed".into(),
                detail: found
                    .as_ref()
                    .map(|path| display(path))
                    .unwrap_or_else(|| "protontricks-launch".into()),
            }
        }
        Some(crate::protontricks::Backend::Flatpak) => DiagnosticCheck {
            id: "protontricks-launch".into(),
            label: "Launch tool".into(),
            status: DiagnosticStatus::Pass,
            summary: "Installed (Flatpak)".into(),
            detail: format!(
                "flatpak run --command=protontricks-launch {}",
                crate::protontricks::FLATPAK_APP_ID
            ),
        },
        None => DiagnosticCheck {
            id: "protontricks-launch".into(),
            label: "Launch tool".into(),
            status: DiagnosticStatus::Fail,
            summary: "Not installed".into(),
            detail: String::new(),
        },
    }
}
fn simple_check(
    id: &str,
    label: &str,
    passed: bool,
    yes: &str,
    no: &str,
    detail: String,
) -> DiagnosticCheck {
    DiagnosticCheck {
        id: id.into(),
        label: label.into(),
        status: if passed {
            DiagnosticStatus::Pass
        } else {
            DiagnosticStatus::Fail
        },
        summary: if passed { yes.into() } else { no.into() },
        detail,
    }
}
fn path_item(id: &str, label: &str, path: PathBuf) -> DiagnosticPath {
    DiagnosticPath {
        id: id.into(),
        label: label.into(),
        available: path.is_dir(),
        path: display(&path),
    }
}
fn modified(metadata: &fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}
fn safe_name(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || ".-_".contains(character) {
                character
            } else {
                '_'
            }
        })
        .collect()
}
fn bytes(value: u64) -> String {
    if value >= 1024_u64.pow(3) {
        format!("{:.1} GB", value as f64 / 1024_f64.powi(3))
    } else {
        format!("{:.0} MB", value as f64 / 1024_f64.powi(2))
    }
}
fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut file = fs::File::create(path).map_err(|error| error.to_string())?;
    file.write_all(data)
        .and_then(|_| file.sync_all())
        .map_err(|error| error.to_string())
}
fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
fn user_home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_owned())
}
fn state_dir() -> Result<PathBuf, String> {
    Ok(user_home()?.join(".local/state/stepoff"))
}
fn timestamp() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|error| error.to_string())
}

/// A host tool the launcher shells out to, checked by PATH lookup only —
/// nothing is executed, so probing is safe at startup.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostDependency {
    pub id: String,
    pub label: String,
    pub purpose: String,
    pub installed: bool,
    pub hint: String,
}

pub fn host_dependencies() -> Vec<HostDependency> {
    fn on_path(program: &str) -> bool {
        std::env::var_os("PATH")
            .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
            .unwrap_or(false)
    }
    fn dep(id: &str, label: &str, purpose: &str, installed: bool, hint: &str) -> HostDependency {
        HostDependency {
            id: id.into(),
            label: label.into(),
            purpose: purpose.into(),
            installed,
            hint: hint.into(),
        }
    }
    vec![
        dep(
            "steam",
            "Steam",
            "installing and launching Arma 3 with Proton",
            on_path("steam")
                || crate::protontricks::flatpak_installed(crate::protontricks::FLATPAK_STEAM_ID)
                || crate::steam::discover_arma().is_some(),
            "Install Steam from your distribution's repositories or via Flathub.",
        ),
        dep(
            "protontricks",
            "protontricks",
            "starting Arma and TeamSpeak",
            crate::protontricks::detect_launch().is_some()
                && crate::protontricks::detect_winetricks().is_some(),
            "Arch/CachyOS: `sudo pacman -S protontricks`. Fedora: `sudo dnf install protontricks`. Steam Deck: install Protontricks from Discover. Ubuntu/Debian: run `sudo apt install flatpak`, then `sudo flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo`, then `flatpak install flathub com.github.Matoking.protontricks`.",
        ),
        dep(
            "wireplumber",
            "WirePlumber",
            "audio device detection",
            on_path("wpctl"),
            "Install the wireplumber package.",
        ),
        dep(
            "pipewire-pulse",
            "PipeWire PulseAudio bridge",
            "TeamSpeak audio under Proton",
            on_path("pipewire-pulse"),
            "Install the pipewire-pulse package.",
        ),
        dep(
            "zstd",
            "zstd",
            "restore points and support bundles",
            on_path("zstd") && on_path("tar"),
            "Install the zstd package.",
        ),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn support_log_redacts_known_and_historical_credential_lines() {
        let log = concat!(
            "Arma 3 startup\n",
            "Command line: -connect=example.invalid -PASSWORD=\"old secret\"\r\n",
            "Transfer failed at ftp://user:other-secret@example.invalid/file\n",
            "Error using current secret\n",
            "Network initialized"
        );
        let redacted = super::redact_support_log(log, ["current secret"].into_iter());
        assert_eq!(
            redacted,
            concat!(
                "Arma 3 startup\n",
                "<redacted credential-bearing log line>\n",
                "<redacted credential-bearing log line>\n",
                "<redacted credential-bearing log line>\n",
                "Network initialized"
            )
        );
    }

    use super::*;

    #[test]
    fn names_hardware_vulkan_drivers_once() {
        let manifests = [
            "nvidia_icd.json",
            "radeon_icd.x86_64.json",
            "radeon_icd.i686.json",
            "lvp_icd.x86_64.json",
        ]
        .map(String::from);
        assert_eq!(vulkan_drivers(&manifests), ["NVIDIA", "AMD"]);
    }

    #[test]
    fn software_rendering_alone_is_not_a_driver() {
        assert!(vulkan_drivers(&["lvp_icd.x86_64.json".into()]).is_empty());
    }
}
