//! Discovers local Eden Editor missions (`mission.sqm`) in the active Arma 3
//! player profile's `missions` (and optionally `mpmissions`) folders.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::{launcher_options::decode_profile_name, steam::ArmaInstallation};

/// Maximum nesting depth inside `missions/` or `mpmissions/` (allows folders
/// organizing scenarios in Eden without crawling deep trees).
const MAX_DEPTH: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalMission {
    /// Mission name without the `.Terrain` folder suffix (e.g. `Op_Dawn`).
    pub name: String,
    /// Terrain/world suffix from the folder name if present (e.g. `Altis`, `VR`).
    pub terrain: Option<String>,
    /// Parent subfolder inside `missions`/`mpmissions` if nested.
    pub folder: Option<String>,
    /// `true` when discovered under `mpmissions`.
    pub multiplayer: bool,
    /// Path to `mission.sqm` on the host filesystem.
    pub path: PathBuf,
    /// Last modification timestamp of `mission.sqm` for recency sorting.
    pub modified: Option<SystemTime>,
}

impl LocalMission {
    /// Label used inside menus and command palette.
    pub fn menu_label(&self) -> String {
        let mut label = match &self.folder {
            Some(folder) => format!("{folder}/{}", self.name),
            None => self.name.clone(),
        };
        if let Some(terrain) = &self.terrain {
            label.push_str(&format!("  ·  {terrain}"));
        }
        if self.multiplayer {
            label.push_str("  (MP)");
        }
        label
    }

    /// Compact label used in the bottom bar and launch dialog.
    pub fn target_label(&self) -> String {
        let mut label = format!("Eden  ·  {}", self.name);
        match (&self.terrain, self.multiplayer) {
            (Some(terrain), true) => label.push_str(&format!(" ({terrain}, MP)")),
            (Some(terrain), false) => label.push_str(&format!(" ({terrain})")),
            (None, true) => label.push_str(" (MP)"),
            (None, false) => {}
        }
        label
    }

    pub fn path_string(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

/// Discovers local missions for `player_profile` (or the default profile when `None`),
/// sorted by most recently modified `mission.sqm` first.
pub fn discover(
    installation: Option<&ArmaInstallation>,
    player_profile: Option<&str>,
    include_mp: bool,
) -> Vec<LocalMission> {
    let documents = documents_for(installation);
    discover_in_documents(&documents, player_profile, include_mp)
}

fn documents_for(installation: Option<&ArmaInstallation>) -> Vec<PathBuf> {
    if let Some(installation) = installation {
        return crate::display_mode::documents(installation);
    }
    #[cfg(windows)]
    {
        crate::display_mode::documents_windows()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

pub fn discover_in_documents(
    documents: &[PathBuf],
    player_profile: Option<&str>,
    include_mp: bool,
) -> Vec<LocalMission> {
    let profile_dirs = profile_directories(documents, player_profile);
    let mut missions = Vec::new();
    let mut seen = HashSet::new();

    for profile_dir in profile_dirs {
        let kinds: &[(&str, bool)] = if include_mp {
            &[("missions", false), ("mpmissions", true)]
        } else {
            &[("missions", false)]
        };
        for &(folder_name, multiplayer) in kinds {
            let Some(root) = child_dir_case_insensitive(&profile_dir, folder_name) else {
                continue;
            };
            collect_missions(&root, &root, 0, multiplayer, &mut seen, &mut missions);
        }
    }

    missions.sort_by(|left, right| {
        right
            .modified
            .cmp(&left.modified)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.path.cmp(&right.path))
    });
    missions
}

/// Fallback label when a saved `mission.sqm` path is not currently in the
/// discovered list (for instance while scanning or after toggling `mpmissions`).
pub fn label_from_path(path: &Path) -> String {
    let parent = path.parent();
    let folder_name = parent
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let (name, terrain) = split_mission_folder(&folder_name);
    let multiplayer = parent
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|dir| dir.to_string_lossy().eq_ignore_ascii_case("mpmissions"));
    LocalMission {
        name,
        terrain,
        folder: None,
        multiplayer,
        path: path.to_path_buf(),
        modified: None,
    }
    .target_label()
}

fn profile_directories(documents: &[PathBuf], player_profile: Option<&str>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |dirs: &mut Vec<PathBuf>, dir: PathBuf| {
        if dir.is_dir() {
            let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if seen.insert(key) {
                dirs.push(dir);
            }
        }
    };

    if let Some(profile) = player_profile.filter(|name| !name.is_empty()) {
        for docs in documents {
            if let Some(other_root) = child_dir_case_insensitive(docs, "Arma 3 - Other Profiles")
                && let Ok(entries) = fs::read_dir(&other_root)
            {
                for entry in entries.filter_map(Result::ok) {
                    if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        continue;
                    }
                    let raw = entry.file_name();
                    let raw_str = raw.to_string_lossy();
                    let decoded = decode_profile_name(&raw_str);
                    if raw_str.eq_ignore_ascii_case(profile)
                        || decoded
                            .as_deref()
                            .is_some_and(|name| name.eq_ignore_ascii_case(profile))
                    {
                        push(&mut dirs, entry.path());
                    }
                }
            }
        }
        // If no dedicated folder existed under `Arma 3 - Other Profiles`, this
        // profile is likely the user's default profile living directly in `Arma 3`.
        if dirs.is_empty() {
            for docs in documents {
                if let Some(default_dir) = child_dir_case_insensitive(docs, "Arma 3") {
                    push(&mut dirs, default_dir);
                }
            }
        }
    } else {
        for docs in documents {
            if let Some(default_dir) = child_dir_case_insensitive(docs, "Arma 3") {
                push(&mut dirs, default_dir);
            }
        }
    }
    dirs
}

fn collect_missions(
    root: &Path,
    dir: &Path,
    depth: usize,
    multiplayer: bool,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<LocalMission>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    let mut sqm_path = None;
    for entry in entries.filter_map(Result::ok) {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        if file_type.is_file() && name.to_string_lossy().eq_ignore_ascii_case("mission.sqm") {
            sqm_path = Some(entry.path());
        } else if file_type.is_dir() && depth < MAX_DEPTH {
            subdirs.push(entry.path());
        }
    }

    if depth > 0
        && let Some(sqm) = sqm_path
    {
        let canonical = fs::canonicalize(&sqm).unwrap_or_else(|_| sqm.clone());
        if seen.insert(canonical.clone()) {
            let folder_name = dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (name, terrain) = split_mission_folder(&folder_name);
            let folder = dir
                .strip_prefix(root)
                .ok()
                .and_then(Path::parent)
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| parent.to_string_lossy().replace('\\', "/"));
            let modified = fs::metadata(&sqm)
                .ok()
                .and_then(|meta| meta.modified().ok());
            out.push(LocalMission {
                name,
                terrain,
                folder,
                multiplayer,
                path: canonical,
                modified,
            });
        }
        // Do not recurse inside a mission directory itself.
        return;
    }

    for subdir in subdirs {
        collect_missions(root, &subdir, depth + 1, multiplayer, seen, out);
    }
}

fn split_mission_folder(folder: &str) -> (String, Option<String>) {
    match folder.rsplit_once('.') {
        Some((name, terrain)) if !name.is_empty() && !terrain.is_empty() => {
            (name.to_owned(), Some(terrain.to_owned()))
        }
        _ => (folder.to_owned(), None),
    }
}

fn child_dir_case_insensitive(parent: &Path, expected: &str) -> Option<PathBuf> {
    let direct = parent.join(expected);
    if direct.is_dir() {
        return Some(direct);
    }
    fs::read_dir(parent)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|entry| {
            let is_dir = entry.file_type().ok()?.is_dir();
            let matches = entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(expected);
            (is_dir && matches).then(|| entry.path())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn discovers_missions_and_mpmissions_sorted_by_recency() {
        let temp = tempfile::tempdir().unwrap();
        let docs = temp.path().join("Documents");
        let older = docs.join("Arma 3/missions/Op_Old.Stratis/mission.sqm");
        let nested = docs.join("Arma 3/missions/Campaign/v1.2_Dawn.Altis/mission.sqm");
        let mp = docs.join("Arma 3/mpmissions/Coop_Night.VR/mission.sqm");
        let empty = docs.join("Arma 3/missions/NotAMission.Altis");

        for path in [&older, &nested, &mp] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "version=54;").unwrap();
        }
        fs::create_dir_all(&empty).unwrap();

        // Give `mp` a strictly newer mtime so recency ordering is deterministic.
        let now = SystemTime::now();
        let set_mtime = |path: &Path, offset_secs: u64| {
            let file = fs::OpenOptions::new().write(true).open(path).unwrap();
            file.set_modified(now - Duration::from_secs(offset_secs))
                .unwrap();
        };
        set_mtime(&older, 300);
        set_mtime(&nested, 120);
        set_mtime(&mp, 10);

        let sp_only = discover_in_documents(std::slice::from_ref(&docs), None, false);
        assert_eq!(sp_only.len(), 2);
        assert_eq!(sp_only[0].name, "v1.2_Dawn");
        assert_eq!(sp_only[0].terrain.as_deref(), Some("Altis"));
        assert_eq!(sp_only[0].folder.as_deref(), Some("Campaign"));
        assert_eq!(sp_only[1].name, "Op_Old");
        assert_eq!(sp_only[1].terrain.as_deref(), Some("Stratis"));

        let with_mp = discover_in_documents(std::slice::from_ref(&docs), None, true);
        assert_eq!(with_mp.len(), 3);
        assert_eq!(with_mp[0].name, "Coop_Night");
        assert!(with_mp[0].multiplayer);
        assert_eq!(with_mp[0].menu_label(), "Coop_Night  ·  VR  (MP)");
        assert_eq!(with_mp[0].target_label(), "Eden  ·  Coop_Night (VR, MP)");
    }

    #[test]
    fn resolves_percent_encoded_named_profile_and_falls_back_to_default() {
        let temp = tempfile::tempdir().unwrap();
        let docs = temp.path().join("Documents");
        let named =
            docs.join("Arma 3 - Other Profiles/Test%20Pilot/missions/Training.VR/mission.sqm");
        let default = docs.join("Arma 3/missions/Default_Op.Altis/mission.sqm");
        for path in [&named, &default] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "version=54;").unwrap();
        }

        let for_named =
            discover_in_documents(std::slice::from_ref(&docs), Some("Test Pilot"), true);
        assert_eq!(for_named.len(), 1);
        assert_eq!(for_named[0].name, "Training");

        let for_default_name =
            discover_in_documents(std::slice::from_ref(&docs), Some("MainUser"), true);
        assert_eq!(for_default_name.len(), 1);
        assert_eq!(for_default_name[0].name, "Default_Op");
    }
}
