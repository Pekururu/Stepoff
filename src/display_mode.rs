//! Fullscreen and borderless. Arma 3 has a startup parameter for a window only;
//! the other modes are `displayMode` in its `Arma3.cfg`.
use std::{
    fs,
    path::{Path, PathBuf},
};

use regex::bytes::{NoExpand, Regex};

use crate::{launcher_options::LauncherSettings, steam::ArmaInstallation};

/// Writes the chosen mode where Arma reads it at startup. Without a choice, the
/// one made in the game stays.
pub fn apply(settings: &LauncherSettings, installation: &ArmaInstallation) -> Result<(), String> {
    let mode = match (settings.fullscreen, settings.borderless) {
        (true, _) => 0,
        (_, true) => 2,
        _ => return Ok(()),
    };
    // Arma writes the file on its first start; there is nothing to change before.
    let Some(path) = config_files(settings, installation)
        .into_iter()
        .find(|path| path.is_file())
    else {
        return Ok(());
    };
    set(&path, mode).map_err(|error| {
        format!(
            "Could not set the display mode in {}: {error}",
            path.display()
        )
    })
}

fn set(path: &Path, mode: u8) -> std::io::Result<()> {
    let old = fs::read(path)?;
    let new = with_mode(&old, mode);
    if new == old {
        return Ok(());
    }
    crate::persistence::atomic_write(path, &new)
}

fn with_mode(config: &[u8], mode: u8) -> Vec<u8> {
    let line = Regex::new(r"(?mi)^[ \t]*displayMode[ \t]*=[^;\r\n]*;").expect("valid regex");
    let value = format!("displayMode={mode};");
    if line.is_match(config) {
        return line
            .replace(config, NoExpand(value.as_bytes()))
            .into_owned();
    }
    [value.as_bytes(), b"\r\n", config].concat()
}

/// Where the file can be, most likely first.
fn config_files(settings: &LauncherSettings, installation: &ArmaInstallation) -> Vec<PathBuf> {
    let chosen = settings.extra_arguments.iter().find_map(|argument| {
        let (name, value) = argument.split_once('=')?;
        name.eq_ignore_ascii_case("-cfg")
            .then(|| PathBuf::from(value))
    });
    if let Some(path) = chosen {
        return vec![path];
    }
    documents(installation)
        .into_iter()
        .map(|folder| folder.join("Arma 3").join("Arma3.cfg"))
        .collect()
}

#[cfg(windows)]
pub(crate) fn documents(_: &ArmaInstallation) -> Vec<PathBuf> {
    documents_windows()
}

#[cfg(windows)]
pub(crate) fn documents_windows() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if path.as_os_str().is_empty() {
            return;
        }
        let key = path.to_string_lossy().to_ascii_lowercase();
        if !folders
            .iter()
            .any(|existing: &PathBuf| existing.to_string_lossy().to_ascii_lowercase() == key)
        {
            folders.push(path);
        }
    };

    // Authoritative Windows Known Folder (handles OneDrive Known Folder Move,
    // custom Documents locations, and non-ASCII usernames without spawning reg.exe).
    if let Some(known) = windows_known_documents() {
        push_unique(known);
    }
    // Also check OneDrive environment roots in case profiles exist there or
    // OneDrive redirection was toggled after Arma 3 was first launched.
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(root) = std::env::var_os(var) {
            push_unique(Path::new(&root).join("Documents"));
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        push_unique(Path::new(&home).join("Documents"));
    }
    folders
}

#[cfg(windows)]
fn windows_known_documents() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // FOLDERID_Documents: {FDD39AD0-238F-46AF-ADB4-6C85480369C7}
    const FOLDERID_DOCUMENTS: Guid = Guid {
        data1: 0xFDD3_9AD0,
        data2: 0x238F,
        data3: 0x46AF,
        data4: [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7],
    };

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderPath(
            rfid: *const Guid,
            dw_flags: u32,
            h_token: *mut core::ffi::c_void,
            ppsz_path: *mut *mut u16,
        ) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(pv: *mut core::ffi::c_void);
    }

    let mut raw: *mut u16 = std::ptr::null_mut();
    // SAFETY: FOLDERID_DOCUMENTS is a valid static GUID, null token queries
    // the current user, and `raw` is freed via CoTaskMemFree whenever non-null.
    let hr =
        unsafe { SHGetKnownFolderPath(&FOLDERID_DOCUMENTS, 0, std::ptr::null_mut(), &mut raw) };
    if raw.is_null() {
        return None;
    }
    let path = if hr >= 0 {
        let mut len = 0usize;
        // SAFETY: SHGetKnownFolderPath returns a NUL-terminated UTF-16 string.
        unsafe {
            while *raw.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(raw, len);
            Some(PathBuf::from(OsString::from_wide(slice)))
        }
    } else {
        None
    };
    // SAFETY: `raw` was allocated by SHGetKnownFolderPath with CoTaskMemAlloc.
    unsafe { CoTaskMemFree(raw.cast()) };
    path
}

#[cfg(not(windows))]
pub(crate) fn documents(installation: &ArmaInstallation) -> Vec<PathBuf> {
    let user = installation
        .prefix_directory
        .join("pfx/drive_c/users/steamuser");
    ["Documents", "My Documents"]
        .map(|name| user.join(name))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_the_display_mode() {
        let old = b"steamLanguage=\"English\";\r\ndisplayMode=0;\r\nwinX=0;\r\nname=\"\xe9\";\r\n";
        let new = b"steamLanguage=\"English\";\r\ndisplayMode=2;\r\nwinX=0;\r\nname=\"\xe9\";\r\n";
        assert_eq!(with_mode(old, 2), new);
        assert_eq!(with_mode(new, 0), old);
        assert_eq!(
            with_mode(b"winX=0;\r\n", 2),
            b"displayMode=2;\r\nwinX=0;\r\n"
        );
    }

    #[test]
    fn writes_only_what_was_chosen() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("own.cfg");
        fs::write(&path, "displayMode=1;\r\n").unwrap();
        let installation = ArmaInstallation {
            game_directory: temp.path().into(),
            manifest_path: temp.path().into(),
            workshop_directory: temp.path().into(),
            prefix_directory: temp.path().into(),
        };
        let mut settings = LauncherSettings {
            extra_arguments: vec![format!("-cfg={}", path.display())],
            ..LauncherSettings::default()
        };
        for (mode, expected) in [("none", 1), ("borderless", 2), ("fullscreen", 0)] {
            settings.borderless = mode == "borderless";
            settings.fullscreen = mode == "fullscreen";
            apply(&settings, &installation).unwrap();
            let text = fs::read_to_string(&path).unwrap();
            assert_eq!(text, format!("displayMode={expected};\r\n"), "{mode}");
        }
        fs::remove_file(&path).unwrap();
        apply(&settings, &installation).unwrap();
        assert!(!path.exists(), "before Arma's first start");
    }
}
