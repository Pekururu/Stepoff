use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{SystemTime, UNIX_EPOCH},
};

static META_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?im)^\s*name\s*=\s*"([^"]+)"\s*;"#).expect("valid name regex"));
static PUBLISHED_ID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^\s*publishedid\s*=\s*(\d+)\s*;").expect("valid publishedid regex")
});
static MOD_VERSION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?im)^\s*version\s*=\s*"([^"]+)"\s*;"#).expect("valid version regex")
});

/// How far below a source addons are looked for.
const MAX_DEPTH: usize = 8;
/// Keeps a whole drive as a source from taking forever.
const MAX_FOLDERS: usize = 20_000;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Game,
    Workshop,
    Custom,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct StoredSource {
    id: String,
    name: String,
    path: String,
    kind: SourceKind,
    enabled: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct SourcesConfig {
    /// A new installation: add the Workshop folder once it exists.
    #[serde(default)]
    connect_workshop: bool,
    #[serde(default)]
    sources: Vec<StoredSource>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceStatus {
    Ready,
    Disabled,
    Missing,
    Unreadable,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonSource {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: SourceKind,
    pub enabled: bool,
    pub status: SourceStatus,
    pub addon_count: usize,
    pub managed_by_repository: bool,
    /// Another source whose subfolder this is, by name. That one has the addons.
    pub part_of: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredAddon {
    pub id: String,
    pub name: String,
    pub folder: String,
    /// Folders between the source and the addon, empty right inside the source.
    pub subfolder: String,
    pub path: String,
    pub source_kind: SourceKind,
    pub source_id: String,
    pub workshop_id: Option<u64>,
    pub is_repository: bool,
}

pub fn list() -> Result<Vec<AddonSource>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    let changed = remove_legacy_automatic_sources(&mut config.sources);
    if changed {
        save(&config)?;
    }
    let repositories = crate::repository_store::list()?;
    let sources = effective_sources(config.sources, &repositories);
    Ok(sources
        .iter()
        .map(|source| inspect(source, &sources))
        .collect())
}

pub fn add(path: &str) -> Result<Vec<AddonSource>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let requested = Path::new(path);
    if !requested.is_absolute() {
        return Err("addon search directory must be an absolute path".into());
    }
    let canonical = fs::canonicalize(requested)
        .map_err(|error| format!("could not open addon search directory: {error}"))?;
    if !canonical.is_dir() {
        return Err("selected addon search path is not a directory".into());
    }

    let mut config = load()?;
    remove_legacy_automatic_sources(&mut config.sources);
    upsert_source(&mut config.sources, &canonical)?;
    save(&config)?;
    drop(_config_lock);
    list()
}

fn upsert_source(sources: &mut Vec<StoredSource>, canonical: &Path) -> Result<(), String> {
    if let Some(existing) = sources
        .iter_mut()
        .find(|source| same_path(Path::new(&source.path), canonical))
    {
        if !existing.enabled {
            existing.enabled = true;
            return Ok(());
        }
        return Err(format!(
            "{} is already configured",
            display_source_path(canonical)
        ));
    }

    let kind = classify_selected_source(canonical);
    let name = match kind {
        SourceKind::Game => "Arma 3 directory".to_owned(),
        SourceKind::Workshop => "Steam Workshop".to_owned(),
        SourceKind::Custom => canonical
            .file_name()
            .and_then(|value| value.to_str())
            .filter(|value| !value.is_empty())
            .unwrap_or("Local addons")
            .to_owned(),
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    sources.push(StoredSource {
        id: format!("custom-{stamp:x}"),
        name,
        path: canonical.to_string_lossy().into_owned(),
        kind,
        enabled: true,
    });
    Ok(())
}

pub fn add_workshop() -> Result<Vec<AddonSource>, String> {
    let installation = crate::steam::discover_arma()
        .ok_or_else(|| "could not locate the Arma 3 Steam library".to_owned())?;
    if !installation.workshop_directory.is_dir() {
        return Err("the native Steam Workshop directory for Arma 3 does not exist".into());
    }
    add(&installation.workshop_directory.to_string_lossy())
}

/// Has `connect_workshop` add the Workshop folder, for a new installation.
pub fn plan_workshop() -> Result<(), String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    if !config.sources.is_empty() {
        return Ok(());
    }
    config.connect_workshop = true;
    save(&config)
}

/// Adds the Workshop folder if that is planned. Steam only makes the folder for
/// the first subscription, so until then the plan stays. It happens once: who
/// removes the folder later is not given it again.
pub fn connect_workshop() -> Result<(), String> {
    connect_workshop_with(crate::steam::discover_arma().as_ref())
}

pub fn connect_workshop_with(
    installation: Option<&crate::steam::ArmaInstallation>,
) -> Result<(), String> {
    let planned = || -> Result<bool, String> {
        let _config_lock = crate::persistence::lock(&config_path()?)?;
        Ok(load()?.connect_workshop)
    };
    let Some(folder) = installation
        .map(|arma| &arma.workshop_directory)
        .filter(|folder| folder.is_dir())
    else {
        return Ok(());
    };
    if !planned()? {
        return Ok(());
    }
    if !list()?
        .iter()
        .any(|source| source.kind == SourceKind::Workshop)
    {
        add(&folder.to_string_lossy())?;
    }
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    config.connect_workshop = false;
    save(&config)
}

/// Discovers addons and inspects every source in a single filesystem pass.
pub fn scan() -> Result<(Vec<DiscoveredAddon>, Vec<AddonSource>), String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    if remove_legacy_automatic_sources(&mut config.sources) {
        save(&config)?;
    }

    let repositories = crate::repository_store::list()?;
    let repository_roots = repositories
        .iter()
        .filter_map(|repository| fs::canonicalize(&repository.destination).ok())
        .collect::<Vec<_>>();
    let effective = effective_sources(config.sources, &repositories);
    let others = paths(&effective);

    let mut discovered = Vec::new();
    let mut inspected = Vec::with_capacity(effective.len());
    let mut identities = HashSet::new();
    for source in &effective {
        let root = Path::new(&source.path);
        let part_of = containing(source, &effective).map(|outer| outer.name.clone());
        let (status, addon_count) = if !source.enabled {
            (SourceStatus::Disabled, 0)
        } else if !root.is_dir() {
            (SourceStatus::Missing, 0)
        } else if part_of.is_some() {
            (SourceStatus::Ready, 0)
        } else {
            match discover_mod_roots(root, source.kind, &others) {
                Ok(mod_roots) => {
                    let count = mod_roots.len();
                    for mod_root in mod_roots {
                        let canonical =
                            fs::canonicalize(&mod_root).unwrap_or_else(|_| mod_root.clone());
                        let folder = mod_root
                            .file_name()
                            .and_then(|value| value.to_str())
                            .unwrap_or("Unnamed addon")
                            .to_owned();
                        let subfolder = mod_root
                            .strip_prefix(root)
                            .ok()
                            .and_then(Path::parent)
                            .map(|path| path.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let (meta_name, meta_workshop_id) = read_mod_metadata(&canonical);
                        let workshop_id = (source.kind == SourceKind::Workshop)
                            .then(|| folder.parse::<u64>().ok())
                            .flatten()
                            .or(meta_workshop_id);
                        let identity = addon_identity(source.kind, workshop_id, &canonical);
                        if !identities.insert(identity) {
                            continue;
                        }
                        let name = meta_name.unwrap_or_else(|| folder.clone());
                        let is_repository =
                            addon_is_repository(source.kind, &canonical, &repository_roots);
                        discovered.push(DiscoveredAddon {
                            id: format!("path:{}", canonical.to_string_lossy()),
                            name,
                            folder,
                            subfolder,
                            path: canonical.to_string_lossy().into_owned(),
                            source_kind: source.kind,
                            source_id: source.id.clone(),
                            workshop_id,
                            is_repository,
                        });
                    }
                    (SourceStatus::Ready, count)
                }
                Err(()) => (SourceStatus::Unreadable, 0),
            }
        };
        inspected.push(AddonSource {
            id: source.id.clone(),
            name: source.name.clone(),
            path: source.path.clone(),
            kind: source.kind,
            enabled: source.enabled,
            status,
            addon_count,
            managed_by_repository: source.id.starts_with("repository:"),
            part_of,
        });
    }
    Ok((discovered, inspected))
}

pub fn catalog() -> Result<Vec<DiscoveredAddon>, String> {
    scan().map(|(catalog, _)| catalog)
}

fn effective_sources(
    configured: Vec<StoredSource>,
    repositories: &[crate::repository_store::SavedRepository],
) -> Vec<StoredSource> {
    let mut sources = Vec::new();
    for repository in repositories {
        let path = Path::new(&repository.destination);
        if configured
            .iter()
            .chain(&sources)
            .any(|source: &StoredSource| same_path(Path::new(&source.path), path))
        {
            continue;
        }
        sources.push(StoredSource {
            id: format!("repository:{}", repository.id),
            name: repository.name.clone(),
            path: repository.destination.clone(),
            kind: SourceKind::Custom,
            enabled: true,
        });
    }
    sources.extend(configured);
    sources
}

fn addon_is_repository(kind: SourceKind, canonical: &Path, repository_roots: &[PathBuf]) -> bool {
    kind == SourceKind::Custom
        && repository_roots
            .iter()
            .any(|root| canonical.starts_with(root))
}

fn addon_identity(kind: SourceKind, workshop_id: Option<u64>, path: &Path) -> String {
    if kind == SourceKind::Workshop
        && let Some(id) = workshop_id
    {
        format!("workshop:{id}")
    } else {
        format!("path:{}", path.to_string_lossy())
    }
}

pub fn set_enabled(id: &str, enabled: bool) -> Result<Vec<AddonSource>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    remove_legacy_automatic_sources(&mut config.sources);
    let source = config
        .sources
        .iter_mut()
        .find(|source| source.id == id)
        .ok_or_else(|| "addon source was not found".to_owned())?;
    source.enabled = enabled;
    save(&config)?;
    drop(_config_lock);
    list()
}

pub fn remove(id: &str) -> Result<Vec<AddonSource>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    remove_legacy_automatic_sources(&mut config.sources);
    if !config.sources.iter().any(|source| source.id == id) {
        return Err("addon source was not found".into());
    }
    config.sources.retain(|source| source.id != id);
    save(&config)?;
    drop(_config_lock);
    list()
}

pub fn reorder(ids: &[String]) -> Result<Vec<AddonSource>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    remove_legacy_automatic_sources(&mut config.sources);
    let current: HashSet<&str> = config
        .sources
        .iter()
        .map(|source| source.id.as_str())
        .collect();
    let requested: HashSet<&str> = ids.iter().map(String::as_str).collect();
    if current != requested || ids.len() != config.sources.len() {
        return Err(
            "source priority update did not contain every configured source exactly once".into(),
        );
    }

    let mut remaining = std::mem::take(&mut config.sources);
    config.sources = ids
        .iter()
        .filter_map(|id| {
            let index = remaining.iter().position(|source| &source.id == id)?;
            Some(remaining.remove(index))
        })
        .collect();
    save(&config)?;
    drop(_config_lock);
    list()
}

fn paths(sources: &[StoredSource]) -> Vec<PathBuf> {
    sources.iter().map(|source| (&source.path).into()).collect()
}

fn inspect(source: &StoredSource, sources: &[StoredSource]) -> AddonSource {
    let path = Path::new(&source.path);
    let part_of = containing(source, sources).map(|outer| outer.name.clone());
    let (status, addon_count) = if !source.enabled {
        (SourceStatus::Disabled, 0)
    } else if !path.is_dir() {
        (SourceStatus::Missing, 0)
    } else if part_of.is_some() {
        (SourceStatus::Ready, 0)
    } else {
        match discover_mod_roots(path, source.kind, &paths(sources)) {
            Ok(mods) => (SourceStatus::Ready, mods.len()),
            Err(()) => (SourceStatus::Unreadable, 0),
        }
    };
    AddonSource {
        id: source.id.clone(),
        name: source.name.clone(),
        path: source.path.clone(),
        kind: source.kind,
        enabled: source.enabled,
        status,
        addon_count,
        managed_by_repository: source.id.starts_with("repository:"),
        part_of,
    }
}

/// Mods in a folder and its subfolders, as Arma3Sync finds them. The game folder
/// has the game's own data and DLC as well, so only `@` folders count there, and
/// it leaves out `others`, folders that are sources themselves.
fn discover_mod_roots(
    root: &Path,
    kind: SourceKind,
    others: &[PathBuf],
) -> Result<Vec<PathBuf>, ()> {
    // An @-prefixed directory is an explicit Arma addon boundary. Even when
    // it contains optional addon folders, those nested folders must not be
    // promoted to independent launch entries.
    let game = kind == SourceKind::Game || root.join(crate::game_launch::GAME).is_file();
    if kind == SourceKind::Custom && (has_addon_prefix(root) || (!game && looks_like_mod(root))) {
        return Ok(vec![root.to_owned()]);
    }
    let mut mods = Vec::new();
    let mut folders = vec![(root.to_owned(), 0)];
    let mut visited = 0;
    while let Some((folder, depth)) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(_) if depth == 0 => return Err(()),
            Err(_) => continue,
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            visited += 1;
            if visited > MAX_FOLDERS {
                break;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_mod = looks_like_mod(&path);
            if name.starts_with('@') || (is_mod && !game) {
                mods.push(path);
            } else if !is_mod
                && kind != SourceKind::Workshop
                && depth < MAX_DEPTH
                && !name.starts_with('.')
                && !(game
                    && (name == "!Workshop"
                        || others.iter().any(|other| {
                            other.file_name() == path.file_name() && same_path(other, &path)
                        })))
            {
                folders.push((path, depth + 1));
            }
        }
    }
    mods.sort_by_key(|path| {
        path.file_name()
            .map(|value| value.to_string_lossy().to_lowercase())
    });
    Ok(mods)
}

/// Mods in a folder the user would add as a source.
pub(crate) fn mods_in(folder: &Path) -> Vec<PathBuf> {
    discover_mod_roots(folder, SourceKind::Custom, &[]).unwrap_or_default()
}

/// The enabled source that already shows what is in `source`.
fn containing<'a>(source: &StoredSource, sources: &'a [StoredSource]) -> Option<&'a StoredSource> {
    let path = Path::new(&source.path);
    sources
        .iter()
        .filter(|outer| {
            let folder = Path::new(&outer.path);
            outer.enabled
                && outer.kind == SourceKind::Custom
                && source.kind == SourceKind::Custom
                && !same_path(folder, path)
                && path.ancestors().any(|part| same_path(folder, part))
                && !has_addon_prefix(folder)
                && !folder.join(crate::game_launch::GAME).is_file()
        })
        .min_by_key(|outer| outer.path.len())
}

fn has_addon_prefix(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('@'))
}

fn looks_like_mod(path: &Path) -> bool {
    path.join("mod.cpp").is_file()
        || path.join("meta.cpp").is_file()
        || child_directory(path, "addons").is_some()
}

fn child_directory(parent: &Path, expected: &str) -> Option<PathBuf> {
    fs::read_dir(parent)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|entry| {
            let is_directory = entry.file_type().ok()?.is_dir();
            let matches = entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(expected);
            (is_directory && matches).then(|| entry.path())
        })
}

/// Reads `meta.cpp` and `mod.cpp` (if present) in a single directory scan.
fn read_mod_metadata(mod_root: &Path) -> (Option<String>, Option<u64>) {
    let mut meta_path = None;
    let mut mod_path = None;
    if let Ok(entries) = fs::read_dir(mod_root) {
        for entry in entries.filter_map(Result::ok) {
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.eq_ignore_ascii_case("meta.cpp") {
                meta_path = Some(entry.path());
            } else if name.eq_ignore_ascii_case("mod.cpp") {
                mod_path = Some(entry.path());
            }
            if meta_path.is_some() && mod_path.is_some() {
                break;
            }
        }
    }
    let meta_contents = meta_path
        .as_deref()
        .and_then(|path| fs::read(path).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let workshop_id = meta_contents.as_deref().and_then(|contents| {
        PUBLISHED_ID_RE
            .captures(contents)?
            .get(1)?
            .as_str()
            .parse()
            .ok()
    });
    let mut name = meta_contents.as_deref().and_then(|contents| {
        let value = META_NAME_RE.captures(contents)?[1].trim().to_owned();
        (!value.is_empty()).then_some(value)
    });
    if name.is_none()
        && let Some(path) = mod_path
        && let Ok(bytes) = fs::read(path)
    {
        let contents = String::from_utf8_lossy(&bytes);
        name = META_NAME_RE.captures(&contents).and_then(|capture| {
            let value = capture[1].trim().to_owned();
            (!value.is_empty()).then_some(value)
        });
    }
    (name, workshop_id)
}

fn child_file(parent: &Path, expected: &str) -> Option<PathBuf> {
    fs::read_dir(parent)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|entry| {
            let is_file = entry.file_type().ok()?.is_file();
            let matches = entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(expected);
            (is_file && matches).then(|| entry.path())
        })
}

/// Total size of an addon folder. Slow on large mods: call off the UI thread.
pub fn folder_size(path: &Path) -> u64 {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| entry.metadata().ok())
        .map(|metadata| metadata.len())
        .sum()
}

/// The `version` a mod states in its `mod.cpp`. Many mods state none.
pub fn addon_version(mod_root: &Path) -> Option<String> {
    let contents = fs::read(child_file(mod_root, "mod.cpp")?).ok()?;
    let version = MOD_VERSION_RE
        .captures(&String::from_utf8_lossy(&contents))?
        .get(1)?
        .as_str()
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    (!version.is_empty()).then_some(version)
}

const MAX_MEASURE_ENTRIES: usize = 10_000;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct FolderStamp {
    root_mtime: (i64, u32),
    addons_mtime: Option<(i64, u32)>,
    mod_cpp_mtime: Option<(i64, u32)>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct FolderMeasure {
    pub size: u64,
    pub version: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CachedMeasure {
    stamp: FolderStamp,
    measure: FolderMeasure,
}

#[derive(Default, Deserialize, Serialize)]
pub struct MeasureCache {
    #[serde(default)]
    entries: HashMap<String, CachedMeasure>,
    #[serde(skip)]
    dirty: bool,
}

pub fn folder_stamp(path: &Path) -> Option<FolderStamp> {
    let mtime = |target: &Path| {
        fs::metadata(target)
            .ok()
            .and_then(|meta| crate::check_cache::modified_at(&meta))
    };
    let root_mtime = mtime(path)?;
    let addons_mtime = mtime(&path.join("addons")).or_else(|| mtime(&path.join("Addons")));
    let mod_cpp_mtime = mtime(&path.join("mod.cpp")).or_else(|| mtime(&path.join("Mod.cpp")));
    Some(FolderStamp {
        root_mtime,
        addons_mtime,
        mod_cpp_mtime,
    })
}

impl MeasureCache {
    pub fn load() -> Self {
        let Ok(path) = crate::persistence::config_path("measure-cache.json") else {
            return Self::default();
        };
        fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn lookup(&self, path: &str, stamp: Option<&FolderStamp>) -> Option<FolderMeasure> {
        let stamp = stamp?;
        let cached = self.entries.get(path)?;
        (&cached.stamp == stamp).then(|| cached.measure.clone())
    }

    pub fn remember(&mut self, path: &str, stamp: Option<FolderStamp>, measure: FolderMeasure) {
        let Some(stamp) = stamp else {
            return;
        };
        if self.entries.len() >= MAX_MEASURE_ENTRIES && !self.entries.contains_key(path) {
            return;
        }
        let changed = self
            .entries
            .get(path)
            .is_none_or(|old| old.stamp != stamp || old.measure != measure);
        if changed {
            self.entries
                .insert(path.to_owned(), CachedMeasure { stamp, measure });
            self.dirty = true;
        }
    }

    pub fn save(&self) {
        if !self.dirty {
            return;
        }
        let Ok(path) = crate::persistence::config_path("measure-cache.json") else {
            return;
        };
        let Ok(encoded) = serde_json::to_vec(self) else {
            return;
        };
        let _ = crate::persistence::atomic_write(&path, &encoded);
    }
}

fn remove_legacy_automatic_sources(sources: &mut Vec<StoredSource>) -> bool {
    let before = sources.len();
    // Versions prior to the explicit-source model created these two IDs.
    // User-added entries always receive a `custom-*` ID, even when the selected
    // path happens to be the game or Workshop directory.
    sources.retain(|source| source.id != "game" && source.id != "workshop");
    sources.len() != before
}

fn classify_selected_source(path: &Path) -> SourceKind {
    let Some(installation) = crate::steam::discover_arma() else {
        return SourceKind::Custom;
    };
    if same_path(path, &installation.game_directory) {
        SourceKind::Game
    } else if same_path(path, &installation.workshop_directory) {
        SourceKind::Workshop
    } else {
        SourceKind::Custom
    }
}

fn display_source_path(path: &Path) -> String {
    #[cfg(windows)]
    {
        crate::game_launch::clean_windows_path(&path.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        path.display().to_string()
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn config_path() -> Result<PathBuf, String> {
    crate::persistence::config_path("config.toml")
}

fn load() -> Result<SourcesConfig, String> {
    crate::persistence::load(&config_path()?)
}

fn save(config: &SourcesConfig) -> Result<(), String> {
    crate::persistence::save(&config_path()?, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_folders_are_managed_sources_without_overriding_explicit_sources() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("unit-mods");
        let mod_path = destination.join("@Bravo");
        fs::create_dir_all(&mod_path).unwrap();
        let repo = crate::repository_store::SavedRepository {
            id: "unit".into(),
            name: "Unit repository".into(),
            autoconfig_url: String::new(),
            destination: destination.display().to_string(),
            modset: None,
            swifty_optionals: Vec::new(),
        };

        let sources = effective_sources(Vec::new(), std::slice::from_ref(&repo));
        assert_eq!(sources.len(), 1);
        assert!(inspect(&sources[0], &[]).managed_by_repository);
        assert_eq!(
            discover_mod_roots(&destination, sources[0].kind, &[]).unwrap(),
            [mod_path]
        );

        let explicit = StoredSource {
            id: "custom-unit".into(),
            name: "Local mods".into(),
            path: repo.destination.clone(),
            kind: SourceKind::Custom,
            enabled: false,
        };
        let sources = effective_sources(vec![explicit], &[repo]);
        assert_eq!(sources.len(), 1);
        assert!(!sources[0].enabled);
        assert!(!inspect(&sources[0], &[]).managed_by_repository);
    }

    #[test]
    fn re_enables_disabled_source_and_reports_path_when_already_enabled() {
        let temp = tempfile::tempdir().unwrap();
        let mods_dir = temp.path().join("LOCAL_DEV");
        fs::create_dir_all(&mods_dir).unwrap();
        let canonical = fs::canonicalize(&mods_dir).unwrap();
        let mut sources = Vec::new();

        upsert_source(&mut sources, &canonical).unwrap();
        assert_eq!(sources.len(), 1);
        assert!(sources[0].enabled);

        // Already enabled -> clear error naming the path.
        let err = upsert_source(&mut sources, &canonical).unwrap_err();
        assert!(err.contains("LOCAL_DEV"), "expected path in error: {err}");
        assert!(err.contains("already configured"), "{err}");

        // Disabled -> re-adding re-enables cleanly instead of erroring.
        sources[0].enabled = false;
        upsert_source(&mut sources, &canonical).unwrap();
        assert_eq!(sources.len(), 1);
        assert!(sources[0].enabled);
    }

    #[test]
    fn removes_only_legacy_automatic_ids() {
        let mut sources = vec![
            StoredSource {
                id: "game".into(),
                name: "Game".into(),
                path: "/game".into(),
                kind: SourceKind::Game,
                enabled: true,
            },
            StoredSource {
                id: "custom-1".into(),
                name: "Chosen game".into(),
                path: "/game".into(),
                kind: SourceKind::Game,
                enabled: true,
            },
        ];
        assert!(remove_legacy_automatic_sources(&mut sources));
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].id, "custom-1");
    }

    #[test]
    fn a_source_inside_another_is_shown_there() {
        let temp = tempfile::tempdir().unwrap();
        let source = |path: &str| StoredSource {
            id: path.into(),
            name: path.into(),
            path: temp.path().join(path).to_string_lossy().into_owned(),
            kind: SourceKind::Custom,
            enabled: true,
        };
        for folder in ["Mods/Core/@ace", "Mods 2"] {
            fs::create_dir_all(temp.path().join(folder)).unwrap();
        }
        let mut sources = [source("Mods/Core"), source("Mods"), source("Mods 2")];
        let part_of = |sources: &[StoredSource]| {
            let shown = sources.iter().map(|item| inspect(item, sources).part_of);
            shown.collect::<Vec<_>>()
        };
        assert_eq!(part_of(&sources), [Some("Mods".into()), None, None]);
        sources[1].enabled = false;
        assert_eq!(part_of(&sources), [None, None, None]);
        sources[1].enabled = true;
        // The game folder does not offer everything in its subfolders.
        fs::write(temp.path().join("Mods").join(crate::game_launch::GAME), "").unwrap();
        assert_eq!(part_of(&sources), [None, None, None]);
    }

    #[test]
    fn the_game_folder_offers_only_the_mods_in_it() {
        let temp = tempfile::tempdir().unwrap();
        for folder in [
            "Addons",
            "GM/Addons",
            "@ace/addons",
            "Unit/Core/@cba/addons",
            "Own/@mine",
            "!Workshop/@steam",
        ] {
            fs::create_dir_all(temp.path().join(folder)).unwrap();
        }
        fs::write(temp.path().join("Addons/data.pbo"), "").unwrap();
        fs::write(temp.path().join("GM/Addons/gm.pbo"), "").unwrap();
        fs::write(temp.path().join(crate::game_launch::GAME), "").unwrap();
        assert_eq!(
            discover_mod_roots(temp.path(), SourceKind::Custom, &[temp.path().join("Own")]),
            Ok(vec![
                temp.path().join("@ace"),
                temp.path().join("Unit").join("Core").join("@cba")
            ])
        );
    }

    #[test]
    fn custom_addons_inside_a_repository_destination_are_flagged_as_repository() {
        let roots = vec![PathBuf::from("/home/user/unit-mods")];
        assert!(addon_is_repository(
            SourceKind::Custom,
            Path::new("/home/user/unit-mods/@ace"),
            &roots,
        ));
        assert!(!addon_is_repository(
            SourceKind::Custom,
            Path::new("/home/user/other-mods/@ace"),
            &roots,
        ));
        assert!(!addon_is_repository(
            SourceKind::Workshop,
            Path::new("/home/user/unit-mods/@ace"),
            &roots,
        ));
    }

    #[test]
    fn prefixed_source_is_a_boundary_for_nested_optional_addons() {
        let root = std::env::temp_dir().join(format!(
            "armasync-addon-boundary-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let addon = root.join("@lt_ace");
        let nested = addon.join("optionals/@ace_nomedical/addons");
        fs::create_dir_all(&nested).expect("create nested optional addon fixture");

        let direct =
            discover_mod_roots(&addon, SourceKind::Custom, &[]).expect("scan addon source");
        assert_eq!(direct, vec![addon.clone()]);

        let parent =
            discover_mod_roots(&root, SourceKind::Custom, &[]).expect("scan parent source");
        assert_eq!(parent, vec![addon]);

        fs::remove_dir_all(root).expect("remove addon fixture");
    }

    #[test]
    fn local_mods_with_shared_workshop_metadata_remain_distinct() {
        let first = addon_identity(
            SourceKind::Custom,
            Some(424_190_840),
            Path::new("/@LT_Moderne"),
        );
        let second = addon_identity(
            SourceKind::Custom,
            Some(424_190_840),
            Path::new("/@LT_Moderne_Terrein"),
        );
        assert_ne!(first, second);
        assert_eq!(
            addon_identity(SourceKind::Workshop, Some(424_190_840), Path::new("/one")),
            addon_identity(SourceKind::Workshop, Some(424_190_840), Path::new("/two"))
        );
    }

    #[test]
    fn measure_cache_reuses_unchanged_folders_and_invalidates_on_change() {
        let temp = tempfile::tempdir().unwrap();
        let mod_dir = temp.path().join("@CacheTest");
        fs::create_dir_all(mod_dir.join("addons")).unwrap();
        fs::write(mod_dir.join("addons/a.pbo"), b"12345").unwrap();
        fs::write(mod_dir.join("mod.cpp"), r#"version = "1.2.3";"#).unwrap();

        let key = mod_dir.to_string_lossy().into_owned();
        let stamp = folder_stamp(&mod_dir);
        assert!(stamp.is_some());

        let measure = FolderMeasure {
            size: folder_size(&mod_dir),
            version: addon_version(&mod_dir),
        };
        assert_eq!(measure.version.as_deref(), Some("1.2.3"));
        assert!(measure.size >= 5);

        let mut cache = MeasureCache::default();
        cache.remember(&key, stamp.clone(), measure.clone());
        assert_eq!(cache.lookup(&key, stamp.as_ref()), Some(measure));

        let mut stale = stamp.unwrap();
        stale.root_mtime.0 += 1;
        assert_eq!(cache.lookup(&key, Some(&stale)), None);
    }
}
