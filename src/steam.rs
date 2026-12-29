use regex::Regex;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

const ARMA_APP_ID: &str = "107410";

static COMPAT_ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""(\d+)"\s*\{([^{}]*)\}"#).expect("valid compatibility-tool regex")
});
static LIBRARY_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""path"\s+"([^"]+)""#).expect("valid Steam path regex"));
static INSTALL_DIR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""installdir"\s+"([^"]*)""#).expect("valid installdir regex"));
static NAME_FIELD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""name"\s+"([^"]*)""#).expect("valid name regex"));

#[derive(Clone, Debug)]
pub struct ArmaInstallation {
    pub manifest_path: PathBuf,
    pub game_directory: PathBuf,
    pub workshop_directory: PathBuf,
    pub prefix_directory: PathBuf,
}

/// The folder chosen in Launcher Options, else the one Steam reports.
pub fn discover_arma() -> Option<ArmaInstallation> {
    let chosen = crate::launcher_options::load()
        .ok()
        .and_then(|settings| settings.game_directory);
    match chosen {
        Some(folder) => Some(chosen_installation(folder.into(), steam_installation)),
        None => steam_installation(),
    }
}

/// A chosen folder inside a Steam library uses that library's Workshop and
/// Proton prefix; a copy elsewhere borrows those of Steam's installation.
fn chosen_installation(
    game_directory: PathBuf,
    steam: impl FnOnce() -> Option<ArmaInstallation>,
) -> ArmaInstallation {
    let game_directory = normalize_path(game_directory);
    let steamapps_common = Path::new("steamapps").join("common");
    let library = game_directory
        .parent()
        .filter(|common| common.ends_with(&steamapps_common))
        .and_then(|common| common.ancestors().nth(2))
        .map(Path::to_path_buf);
    match (library, steam()) {
        (None, Some(steam)) => ArmaInstallation {
            game_directory,
            ..steam
        },
        (library, _) => in_library(&library.unwrap_or_default(), game_directory),
    }
}

fn in_library(library: &Path, game_directory: PathBuf) -> ArmaInstallation {
    let library = normalize_path(library.to_path_buf());
    let steamapps = library.join("steamapps");
    ArmaInstallation {
        manifest_path: steamapps.join(format!("appmanifest_{ARMA_APP_ID}.acf")),
        workshop_directory: steamapps.join("workshop").join("content").join(ARMA_APP_ID),
        prefix_directory: steamapps.join("compatdata").join(ARMA_APP_ID),
        game_directory: normalize_path(game_directory),
    }
}

fn steam_installation() -> Option<ArmaInstallation> {
    steam_libraries().into_iter().find_map(|library| {
        let manifest_path = library
            .join("steamapps")
            .join(format!("appmanifest_{ARMA_APP_ID}.acf"));
        let manifest = fs::read_to_string(&manifest_path).ok()?;
        let install_dir = capture_value(&manifest, "installdir").unwrap_or_else(|| "Arma 3".into());
        let game_directory = library.join("steamapps").join("common").join(install_dir);
        game_directory
            .is_dir()
            .then(|| in_library(&library, game_directory))
    })
}

/// Arma 3's own compatibility tool, else Steam's default for all titles.
pub fn selected_proton() -> Option<String> {
    steam_libraries().into_iter().find_map(|root| {
        let contents = fs::read_to_string(root.join("config").join("config.vdf")).ok()?;
        compatibility_tool(&contents)
    })
}

fn compatibility_tool(contents: &str) -> Option<String> {
    let start = contents.find("\"CompatToolMapping\"")?;
    let open = start + contents[start..].find('{')?;
    let mut depth = 0;
    let close = contents[open..]
        .char_indices()
        .find_map(|(index, character)| {
            match character {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(open + index)
        })?;
    let tools = COMPAT_ENTRY_RE
        .captures_iter(&contents[open + 1..close])
        .filter_map(|capture| {
            let name = capture_value(&capture[2], "name").filter(|name| !name.is_empty())?;
            Some((capture[1].to_owned(), name))
        })
        .collect::<Vec<_>>();
    let tool = |app: &str| tools.iter().find(|(id, _)| id == app).map(|(_, name)| name);
    tool(ARMA_APP_ID)
        .cloned()
        .or_else(|| tool("0").map(|name| format!("{name} (Steam default)")))
}

#[cfg(target_os = "linux")]
pub fn flatpak_steam_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    [
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.steam/root"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_dir())
}

#[cfg(target_os = "linux")]
pub fn is_flatpak_installation(installation: &ArmaInstallation) -> bool {
    let flatpak_marker = ".var/app/com.valvesoftware.Steam";
    installation
        .prefix_directory
        .to_string_lossy()
        .contains(flatpak_marker)
        || installation
            .game_directory
            .to_string_lossy()
            .contains(flatpak_marker)
}

fn steam_libraries() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = Vec::new();
    let mut push_unique = |candidate: PathBuf, list: &mut Vec<PathBuf>| {
        if !candidate.is_dir() {
            return;
        }
        let key = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
        if !seen.contains(&key) {
            seen.push(key);
            list.push(candidate);
        }
    };
    #[cfg(windows)]
    for root in windows_steam_roots() {
        push_unique(root, &mut roots);
    }
    #[cfg(not(windows))]
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for candidate in [
            home.join(".local/share/Steam"),
            home.join(".steam/steam"),
            home.join(".steam/root"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            home.join(".var/app/com.valvesoftware.Steam/.steam/steam"),
            home.join(".var/app/com.valvesoftware.Steam/.steam/root"),
        ] {
            push_unique(candidate, &mut roots);
        }
    }

    let mut libraries = roots.clone();
    for root in roots {
        let folders = root.join("steamapps").join("libraryfolders.vdf");
        let Ok(contents) = fs::read_to_string(folders) else {
            continue;
        };
        for capture in LIBRARY_PATH_RE.captures_iter(&contents) {
            let path = normalize_path(PathBuf::from(capture[1].replace(r"\\", r"\")));
            push_unique(path, &mut libraries);
        }
    }
    libraries
}

#[cfg(windows)]
fn normalize_path(path: PathBuf) -> PathBuf {
    PathBuf::from(normalize_windows_separators(&path.to_string_lossy()))
}

#[cfg(not(windows))]
fn normalize_path(path: PathBuf) -> PathBuf {
    path
}

#[cfg(any(windows, test))]
fn normalize_windows_separators(path: &str) -> String {
    path.replace('/', r"\")
}

fn capture_value(contents: &str, key: &str) -> Option<String> {
    let captures = match key {
        "installdir" => INSTALL_DIR_RE.captures(contents),
        "name" => NAME_FIELD_RE.captures(contents),
        _ => Regex::new(&format!(r#""{}"\s+"([^"]*)""#, regex::escape(key)))
            .ok()?
            .captures(contents),
    };
    captures.map(|capture| capture[1].to_owned())
}

#[cfg(windows)]
fn windows_steam_roots() -> Vec<PathBuf> {
    use std::{os::windows::process::CommandExt, process::Command};

    let registry = Command::new("reg.exe")
        .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
        .creation_flags(0x0800_0000)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .find_map(|line| {
                    line.split_once("REG_SZ")
                        .map(|(_, path)| normalize_path(PathBuf::from(path.trim())))
                })
        });
    let mut roots = Vec::new();
    for path in registry.into_iter().chain(
        ["ProgramFiles(x86)", "ProgramFiles"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|path| PathBuf::from(path).join("Steam")),
    ) {
        if path.is_absolute() && path.is_dir() && !roots.contains(&path) {
            roots.push(path);
        }
    }
    roots
}

#[cfg(windows)]
pub fn windows_steam_executable() -> Option<PathBuf> {
    windows_steam_roots()
        .into_iter()
        .map(|root| root.join("steam.exe"))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_folder_finds_its_own_library_or_borrows_steams() {
        let steam = || Some(in_library(Path::new("/steam"), "/steam/game".into()));
        let inside = chosen_installation("/games/steamapps/common/Arma 3".into(), steam);
        assert_eq!(
            inside.prefix_directory,
            Path::new("/games/steamapps/compatdata/107410")
        );
        let outside = chosen_installation("/copies/Arma 3".into(), steam);
        assert_eq!(outside.game_directory, Path::new("/copies/Arma 3"));
        assert_eq!(
            outside.workshop_directory,
            Path::new("/steam/steamapps/workshop/content/107410")
        );
    }

    #[test]
    fn captures_vdf_string_values() {
        assert_eq!(
            capture_value(r#""installdir" "Arma 3""#, "installdir").as_deref(),
            Some("Arma 3")
        );
    }

    #[test]
    fn normalizes_mixed_windows_separators() {
        assert_eq!(
            normalize_windows_separators(
                r"d:/program files/steam\steamapps/common\Arma 3\arma3_x64.exe"
            ),
            r"d:\program files\steam\steamapps\common\Arma 3\arma3_x64.exe"
        );
    }

    const MAPPING: &str = r#"
        "CompatToolMapping"
        {
            "0"
            {
                "name"		"GE-Proton11-7-x86_64"
                "config"		""
                "priority"		"75"
            }
            "107410"
            {
                "name"		"proton_9"
                "config"		""
                "priority"		"250"
            }
        }
        "apps" { "107410" { "name" "unrelated" } }
    "#;

    #[test]
    fn prefers_the_arma_compatibility_tool() {
        assert_eq!(compatibility_tool(MAPPING).as_deref(), Some("proton_9"));
    }

    #[test]
    fn falls_back_to_the_steam_default() {
        let default_only = MAPPING.replace("\"107410\"\n", "\"440\"\n");
        assert_eq!(
            compatibility_tool(&default_only).as_deref(),
            Some("GE-Proton11-7-x86_64 (Steam default)")
        );
    }

    #[test]
    fn ignores_matches_outside_the_mapping() {
        let unset = MAPPING
            .replace("\"107410\"\n", "\"440\"\n")
            .replace("GE-Proton11-7-x86_64", "");
        assert_eq!(compatibility_tool(&unset), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detects_flatpak_steam_installations() {
        let flatpak = in_library(
            Path::new("/home/deck/.var/app/com.valvesoftware.Steam/.local/share/Steam"),
            PathBuf::from(
                "/home/deck/.var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common/Arma 3",
            ),
        );
        assert!(is_flatpak_installation(&flatpak));
        let native = in_library(
            Path::new("/home/user/.local/share/Steam"),
            PathBuf::from("/home/user/.local/share/Steam/steamapps/common/Arma 3"),
        );
        assert!(!is_flatpak_installation(&native));
    }
}
