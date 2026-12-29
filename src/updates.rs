//! Finds newer versions of Stepoff on GitHub, verifies their checksum, and installs them.
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;
use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/Pekururu/Stepoff/releases/latest";
/// Every release needs the tag `v<version>`, as in `Cargo.toml`, and platform
/// assets attached under these names. Drafts and pre-releases are not offered.
#[cfg(windows)]
const WINDOWS_SETUP: &str = "stepoff-windows-x86_64-setup.exe";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const LINUX_TARBALL: &str = "stepoff-linux-x86_64.tar.gz";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const LINUX_APPIMAGE: &str = "stepoff-linux-x86_64.AppImage";
/// Far more than an installer or archive needs.
const MAX_SETUP: u64 = 200 * 1024 * 1024;
const MAX_RELEASE: u64 = 1024 * 1024;
#[cfg(target_os = "linux")]
const MAX_DESKTOP: u64 = 1024 * 1024;
#[cfg(target_os = "linux")]
const MAX_ICON: u64 = 4 * 1024 * 1024;

/// What GitHub says about a release, as far as it is used here.
#[derive(Clone, Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// `sha256:<hex>`, calculated by GitHub.
    digest: Option<String>,
}

/// How an update will be installed on the current machine.
#[derive(Clone, Debug, PartialEq, Eq)]
enum InstallTarget {
    #[cfg(windows)]
    WindowsInstaller,
    #[cfg(target_os = "linux")]
    LinuxAppImage(PathBuf),
    #[cfg(target_os = "linux")]
    LinuxTarball(PathBuf),
    /// System/read-only install or unsupported architecture: open GitHub instead.
    #[cfg_attr(windows, allow(dead_code))]
    BrowserOnly,
}

impl InstallTarget {
    fn asset_name(&self) -> Option<&'static str> {
        match self {
            #[cfg(windows)]
            Self::WindowsInstaller => Some(WINDOWS_SETUP),
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            Self::LinuxAppImage(_) => Some(LINUX_APPIMAGE),
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            Self::LinuxTarball(_) => Some(LINUX_TARBALL),
            #[cfg(all(target_os = "linux", not(target_arch = "x86_64")))]
            Self::LinuxAppImage(_) | Self::LinuxTarball(_) => None,
            Self::BrowserOnly => None,
        }
    }
}

/// A version newer than this one.
#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    /// The page of the release.
    pub page: String,
    setup: Option<Asset>,
    target: InstallTarget,
}

impl Update {
    /// Whether clicking Update can download and install in-app (as opposed to
    /// opening the GitHub release page in a browser).
    pub fn can_install_in_app(&self) -> bool {
        self.setup.is_some()
    }
}

/// A verified update staged on disk, ready to be applied and launched.
#[derive(Debug)]
pub struct PreparedUpdate {
    kind: PreparedKind,
}

#[derive(Debug)]
enum PreparedKind {
    #[cfg(windows)]
    Installer(PathBuf),
    #[cfg(target_os = "linux")]
    LinuxReplace {
        staged: PathBuf,
        target: PathBuf,
        is_appimage: bool,
        desktop: Option<Vec<u8>>,
        icon: Option<Vec<u8>>,
        applied: bool,
    },
}

impl PreparedUpdate {
    /// Applies the staged update (atomically replacing the binary on Linux) and
    /// launches the installer or updated binary.
    pub fn launch(&mut self) -> Result<(), String> {
        match &mut self.kind {
            #[cfg(windows)]
            PreparedKind::Installer(setup) => {
                std::process::Command::new(&*setup)
                    .spawn()
                    .map_err(|error| error.to_string())?;
                Ok(())
            }
            #[cfg(target_os = "linux")]
            PreparedKind::LinuxReplace {
                staged,
                target,
                is_appimage,
                desktop,
                icon,
                applied,
            } => {
                fs::rename(&*staged, &*target).map_err(|error| error.to_string())?;
                *applied = true;
                if !*is_appimage && is_standard_user_bin(target) {
                    refresh_desktop_files(target, desktop.as_deref(), icon.as_deref());
                }
                let mut command = std::process::Command::new(&*target);
                if *is_appimage {
                    // Let the replacement AppImage create a fresh mount without
                    // inheriting environment variables from the old AppImage.
                    for var in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
                        command.env_remove(var);
                    }
                }
                command.spawn().map_err(|error| error.to_string())?;
                Ok(())
            }
        }
    }
}

impl Drop for PreparedUpdate {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        if let PreparedKind::LinuxReplace {
            staged,
            applied: false,
            ..
        } = &self.kind
        {
            let _ = fs::remove_file(staged);
        }
    }
}

/// Where to ask for the latest release. Development builds and tests do not ask
/// GitHub; `STEPOFF_UPDATES` can give them another address.
pub fn address() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("STEPOFF_UPDATES").ok()
    } else {
        Some(LATEST.into())
    }
}

/// The latest release, if it is newer than this version and usable on this machine.
pub fn find(address: &str) -> Result<Option<Update>, String> {
    let release = fetch(address, MAX_RELEASE, Duration::from_secs(20))?;
    let release = serde_json::from_slice(&release).map_err(|error| error.to_string())?;
    Ok(newer(
        release,
        env!("CARGO_PKG_VERSION"),
        detect_install_target(),
    ))
}

fn detect_install_target() -> InstallTarget {
    #[cfg(windows)]
    {
        InstallTarget::WindowsInstaller
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|val| !val.is_empty()) {
            let raw = PathBuf::from(appimage);
            let path = fs::canonicalize(&raw).unwrap_or(raw);
            return if parent_writable(&path) {
                InstallTarget::LinuxAppImage(path)
            } else {
                InstallTarget::BrowserOnly
            };
        }
        let target = if cfg!(debug_assertions) {
            std::env::var_os("STEPOFF_UPDATE_TARGET")
                .filter(|val| !val.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::current_exe().ok())
        } else {
            std::env::current_exe().ok()
        };
        if let Some(path) = target
            && parent_writable(&path)
        {
            return InstallTarget::LinuxTarball(path);
        }
        InstallTarget::BrowserOnly
    }
    #[cfg(not(any(windows, all(target_os = "linux", target_arch = "x86_64"))))]
    {
        InstallTarget::BrowserOnly
    }
}

#[cfg(target_os = "linux")]
fn parent_writable(path: &Path) -> bool {
    use rustix::fs::{Access, access};

    let Some(parent) = path.parent() else {
        return false;
    };
    access(parent, Access::WRITE_OK | Access::EXEC_OK).is_ok()
}

fn newer(release: Release, current: &str, target: InstallTarget) -> Option<Update> {
    let version = release.tag_name.trim_start_matches('v').to_owned();
    let expected = target.asset_name();
    let setup = expected.and_then(|name| release.assets.into_iter().find(|a| a.name == name));
    // When self-updating in-app, wait until the platform asset has finished uploading.
    let usable = expected.is_none() || setup.is_some();
    (usable && version_number(&version) > version_number(current)).then_some(Update {
        version,
        page: release.html_url,
        setup,
        target,
    })
}

pub fn version_number(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// Downloads and verifies the update, staging it on disk so [`PreparedUpdate::launch`]
/// can apply and start it cleanly. Nothing is written until the GitHub SHA-256 digest matches.
pub fn download(update: &Update, folder: &Path) -> Result<PreparedUpdate, String> {
    let setup = update
        .setup
        .as_ref()
        .ok_or("the release has no installer")?;
    let expected = setup
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .ok_or("GitHub gave no checksum for the installer")?;
    let contents = fetch(
        &setup.browser_download_url,
        MAX_SETUP,
        Duration::from_secs(15 * 60),
    )?;
    if !format!("{:x}", Sha256::digest(&contents)).eq_ignore_ascii_case(expected) {
        return Err("the installer was damaged on the way, try again".into());
    }
    stage_update(&update.target, &contents, folder)
}

fn stage_update(
    target: &InstallTarget,
    contents: &[u8],
    #[cfg_attr(not(windows), allow(unused_variables))] folder: &Path,
) -> Result<PreparedUpdate, String> {
    match target {
        #[cfg(windows)]
        InstallTarget::WindowsInstaller => {
            fs::create_dir_all(folder).map_err(|error| error.to_string())?;
            let path = folder.join(WINDOWS_SETUP);
            fs::write(&path, contents).map_err(|error| error.to_string())?;
            Ok(PreparedUpdate {
                kind: PreparedKind::Installer(path),
            })
        }
        #[cfg(target_os = "linux")]
        InstallTarget::LinuxAppImage(path) => {
            let staged = stage_executable(path, contents)?;
            Ok(PreparedUpdate {
                kind: PreparedKind::LinuxReplace {
                    staged,
                    target: path.clone(),
                    is_appimage: true,
                    desktop: None,
                    icon: None,
                    applied: false,
                },
            })
        }
        #[cfg(target_os = "linux")]
        InstallTarget::LinuxTarball(path) => {
            let extracted = extract_tarball(contents)?;
            let staged = stage_executable(path, &extracted.binary)?;
            Ok(PreparedUpdate {
                kind: PreparedKind::LinuxReplace {
                    staged,
                    target: path.clone(),
                    is_appimage: false,
                    desktop: extracted.desktop,
                    icon: extracted.icon,
                    applied: false,
                },
            })
        }
        InstallTarget::BrowserOnly => {
            Err("in-app updates are not available for this install".into())
        }
    }
}

#[cfg(target_os = "linux")]
struct TarballFiles {
    binary: Vec<u8>,
    desktop: Option<Vec<u8>>,
    icon: Option<Vec<u8>>,
}

#[cfg(target_os = "linux")]
fn extract_tarball(archive_bytes: &[u8]) -> Result<TarballFiles, String> {
    let decoder = flate2::read::GzDecoder::new(archive_bytes);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| format!("the release archive could not be opened: {error}"))?;

    let mut binary = None;
    let mut desktop = None;
    let mut icon = None;

    for entry in entries {
        let mut entry =
            entry.map_err(|error| format!("the release archive is damaged: {error}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Ok(path) = entry.path() else {
            continue;
        };
        let parts: Vec<String> = path
            .components()
            .filter_map(|component| match component {
                std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        let slice: Vec<&str> = parts.iter().map(String::as_str).collect();
        match slice.as_slice() {
            ["stepoff-linux-x86_64", "stepoff"] | ["stepoff"] => {
                binary = Some(read_limited(&mut entry, MAX_SETUP)?);
            }
            ["stepoff-linux-x86_64", "stepoff.desktop"] | ["stepoff.desktop"] => {
                desktop = Some(read_limited(&mut entry, MAX_DESKTOP)?);
            }
            ["stepoff-linux-x86_64", "stepoff.png"] | ["stepoff.png"] => {
                icon = Some(read_limited(&mut entry, MAX_ICON)?);
            }
            _ => {}
        }
    }

    let binary = binary
        .filter(|bytes| !bytes.is_empty())
        .ok_or("the release archive has no stepoff binary")?;
    Ok(TarballFiles {
        binary,
        desktop,
        icon,
    })
}

#[cfg(target_os = "linux")]
fn read_limited(reader: &mut impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|error| error.to_string())?;
    if buf.len() as u64 > limit {
        return Err("the extracted file is larger than expected".into());
    }
    Ok(buf)
}

/// Writes `bytes` to a unique executable temp file in the same directory as `target`
/// so the final `rename` is guaranteed atomic and on the same filesystem.
#[cfg(target_os = "linux")]
fn stage_executable(target: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::{
        io::Write,
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicU64, Ordering},
    };

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let parent = target
        .parent()
        .ok_or("cannot determine install directory")?;
    let pid = std::process::id();
    let mut attempt = 0u32;
    let (staged, mut file) = loop {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".stepoff-update-{pid}-{seq}.tmp"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && attempt < 32 => {
                attempt += 1;
            }
            Err(error) => return Err(error.to_string()),
        }
    };

    let write_result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(error) = write_result {
        let _ = fs::remove_file(&staged);
        return Err(error.to_string());
    }
    Ok(staged)
}

#[cfg(target_os = "linux")]
fn is_standard_user_bin(target: &Path) -> bool {
    let Some(parent) = target.parent() else {
        return false;
    };
    let bin_dir = std::env::var_os("XDG_BIN_HOME")
        .filter(|val| !val.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|val| !val.is_empty())
                .map(|home| PathBuf::from(home).join(".local/bin"))
        });
    let Some(bin_dir) = bin_dir else {
        return false;
    };
    match (fs::canonicalize(parent), fs::canonicalize(&bin_dir)) {
        (Ok(left), Ok(right)) => left == right,
        _ => parent == bin_dir,
    }
}

/// Best-effort refresh of the user's `.desktop` entry and icon after a tarball update.
#[cfg(target_os = "linux")]
fn refresh_desktop_files(target: &Path, desktop: Option<&[u8]>, icon: Option<&[u8]>) {
    use std::os::unix::fs::PermissionsExt;

    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .filter(|val| !val.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|val| !val.is_empty())
                .map(|home| PathBuf::from(home).join(".local/share"))
        });
    let Some(data_dir) = data_dir else {
        return;
    };

    if let Some(icon_bytes) = icon {
        let icon_dir = data_dir.join("icons/hicolor/256x256/apps");
        if fs::create_dir_all(&icon_dir).is_ok() {
            let icon_path = icon_dir.join("stepoff.png");
            if fs::write(&icon_path, icon_bytes).is_ok() {
                let _ = fs::set_permissions(&icon_path, fs::Permissions::from_mode(0o644));
            }
        }
    }

    if let Some(desktop_bytes) = desktop
        && let Ok(text) = std::str::from_utf8(desktop_bytes)
    {
        let app_dir = data_dir.join("applications");
        if fs::create_dir_all(&app_dir).is_ok() {
            let exec_path = target.display().to_string();
            let exec_line = if exec_path.chars().any(char::is_whitespace) {
                format!("Exec=\"{exec_path}\"")
            } else {
                format!("Exec={exec_path}")
            };
            let mut rendered = String::with_capacity(text.len() + exec_line.len());
            for line in text.split_inclusive('\n') {
                if line.trim_end_matches(['\r', '\n']) == "Exec=stepoff" {
                    rendered.push_str(&exec_line);
                    if line.ends_with('\n') {
                        rendered.push('\n');
                    }
                } else {
                    rendered.push_str(line);
                }
            }
            let desktop_path = app_dir.join("stepoff.desktop");
            if fs::write(&desktop_path, rendered).is_ok() {
                let _ = fs::set_permissions(&desktop_path, fs::Permissions::from_mode(0o644));
            }
        }
    }
}

fn fetch(address: &str, limit: u64, timeout: Duration) -> Result<Vec<u8>, String> {
    let response = reqwest::blocking::Client::builder()
        .user_agent(concat!("Stepoff/", env!("CARGO_PKG_VERSION")))
        .https_only(!cfg!(debug_assertions))
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()
        .and_then(|client| client.get(address).send())
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| error.without_url().to_string())?;
    let mut contents = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut contents)
        .map_err(|error| error.to_string())?;
    if contents.len() as u64 > limit {
        return Err("the download is larger than expected".into());
    }
    Ok(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, asset: &str) -> Release {
        serde_json::from_value(serde_json::json!({
            "tag_name": tag,
            "html_url": "https://example.test/release",
            "assets": [{ "name": asset, "browser_download_url": "https://example.test/setup" }],
        }))
        .unwrap()
    }

    fn platform_target_and_asset() -> (InstallTarget, &'static str) {
        #[cfg(windows)]
        {
            (InstallTarget::WindowsInstaller, WINDOWS_SETUP)
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            (
                InstallTarget::LinuxTarball(PathBuf::from("/tmp/stepoff")),
                LINUX_TARBALL,
            )
        }
        #[cfg(not(any(windows, all(target_os = "linux", target_arch = "x86_64"))))]
        {
            (InstallTarget::BrowserOnly, "source.zip")
        }
    }

    #[test]
    fn offers_only_newer_versions() {
        let (target, asset) = platform_target_and_asset();
        let version =
            |tag| newer(release(tag, asset), "0.9.1", target.clone()).map(|update| update.version);
        assert_eq!(version("v0.10.0").as_deref(), Some("0.10.0"));
        assert_eq!(version("0.9.2").as_deref(), Some("0.9.2"));
        for tag in ["v0.9.1", "v0.9.0", "nightly"] {
            assert_eq!(version(tag), None, "{tag}");
        }
        // In-app updates wait until the matching platform asset has been uploaded.
        let without = newer(release("v1.0.0", "source.zip"), "0.9.1", target.clone());
        assert_eq!(without.is_none(), target.asset_name().is_some());
        // Read-only/browser fallback offers the release page without needing an asset.
        let browser = newer(
            release("v1.0.0", "source.zip"),
            "0.9.1",
            InstallTarget::BrowserOnly,
        )
        .unwrap();
        assert!(!browser.can_install_in_app());
    }

    #[test]
    fn needs_a_checksum() {
        let (target, asset) = platform_target_and_asset();
        if target.asset_name().is_none() {
            return;
        }
        let update = newer(release("v1.0.0", asset), "0.9.1", target).unwrap();
        assert!(update.can_install_in_app());
        let temp = tempfile::tempdir().unwrap();
        let error = download(&update, temp.path()).unwrap_err();
        assert!(error.contains("no checksum"), "{error}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn extracts_and_stages_linux_tarball_and_cleans_up_on_drop() {
        use std::io::Write;

        let mut tar_bytes = Vec::new();
        {
            let encoder =
                flate2::write::GzEncoder::new(&mut tar_bytes, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            for (name, data) in [
                (
                    "stepoff-linux-x86_64/stepoff",
                    b"#!/bin/sh\nexit 0\n".as_slice(),
                ),
                (
                    "stepoff-linux-x86_64/stepoff.desktop",
                    b"[Desktop Entry]\nExec=stepoff\n".as_slice(),
                ),
                ("stepoff-linux-x86_64/stepoff.png", b"png-bytes".as_slice()),
            ] {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o755);
                header.set_cksum();
                builder.append_data(&mut header, name, data).unwrap();
            }
            let encoder = builder.into_inner().unwrap();
            encoder.finish().unwrap().flush().unwrap();
        }

        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("stepoff");
        fs::write(&target, b"old-binary").unwrap();

        let prepared = stage_update(
            &InstallTarget::LinuxTarball(target.clone()),
            &tar_bytes,
            temp.path(),
        )
        .unwrap();
        let staged_path = match &prepared.kind {
            PreparedKind::LinuxReplace {
                staged,
                desktop,
                icon,
                ..
            } => {
                assert!(desktop.is_some());
                assert_eq!(icon.as_deref(), Some(b"png-bytes".as_slice()));
                staged.clone()
            }
        };
        assert!(staged_path.exists());
        // Existing binary is untouched until launch().
        assert_eq!(fs::read(&target).unwrap(), b"old-binary");
        // Dropping an unlaunched PreparedUpdate removes the temp file cleanly.
        drop(prepared);
        assert!(!staged_path.exists());
        assert_eq!(fs::read(&target).unwrap(), b"old-binary");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stages_and_replaces_linux_appimage() {
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("ran.txt");
        let appimage = temp.path().join("stepoff.AppImage");
        fs::write(&appimage, b"old-appimage").unwrap();
        let script = format!("#!/bin/sh\nprintf ok > \"{}\"\n", marker.display());

        let mut prepared = stage_update(
            &InstallTarget::LinuxAppImage(appimage.clone()),
            script.as_bytes(),
            temp.path(),
        )
        .unwrap();
        prepared.launch().unwrap();
        assert_eq!(fs::read(&appimage).unwrap(), script.as_bytes());
        let begun = std::time::Instant::now();
        while !marker.exists() {
            assert!(
                begun.elapsed().as_secs() < 5,
                "replacement script did not run"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(fs::read_to_string(&marker).unwrap(), "ok");
    }
}
