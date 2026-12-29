//! Repository orchestration and shared job state.
pub(crate) mod decoding;
mod installation;
mod planning;
mod swifty;
#[cfg(test)]
mod tests;
mod transport;
mod zsync;
use decoding::*;
use installation::*;
use planning::*;
use swifty::SwiftyPart;
use transport::*;
#[cfg(unix)]
pub(crate) mod filesystem;
#[cfg(windows)]
#[path = "repository/filesystem_windows.rs"]
pub(crate) mod filesystem;
use filesystem::Directory;
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::net::ToSocketAddrs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use jaded::{Content, ObjectData, Parser, PrimitiveType, Value};
use sha1::{Digest, Sha1};
use suppaftp::{FtpError, FtpStream, types::FileType};
use url::Url;

use crate::model::{
    AddonCatalogEntry, CheckPhase, CheckProgress, ExtraFile, ManifestSummary, PublishedModset,
    PublishedServer, RepositoryInfo, RepositorySnapshot, SyncAction, SyncPhase, SyncPlan,
    SyncPlanItem, SyncProgress, SyncResult,
};

const MAX_AUTOCONFIG_SIZE: usize = 1024 * 1024;
const MAX_MANIFEST_SIZE: usize = 64 * 1024 * 1024;
/// Repositories hold thousands of small files, where the wait per file and not
/// the line sets the pace.
const MAX_PARALLEL_DOWNLOADS: usize = 16;
/// Tries per file or connection, waiting 1, 2, 4 and 8 seconds in between.
const MAX_ATTEMPTS: u32 = 5;
const HTTPS_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HTTPS_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// How often the file check reports back while hashing.
const REPORT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(120);

#[derive(Debug, thiserror::Error)]
pub enum RepositoryError {
    #[error("the repository address must use HTTPS, HTTP or FTP")]
    InsecureUrl,
    #[error("invalid auto-config URL: {0}")]
    InvalidUrl(String),
    #[error("could not download auto-config: {0}")]
    Download(String),
    #[error("repository data exceeds its expected size limit")]
    TooLarge,
    #[error("could not decompress repository metadata: {0}")]
    Compression(String),
    #[error("could not decode Java serialization: {0}")]
    Serialization(String),
    #[error("repository metadata has an unsupported structure: {0}")]
    Unsupported(String),
    #[error("could not connect to repository transfer service: {0}")]
    Transfer(String),
    #[error("repository contains an unsafe path component: {0}")]
    UnsafePath(String),
    #[error("the download folder cannot be used: {0}")]
    Local(String),
    #[error("synchronization failed: {0}")]
    Sync(String),
    #[error("the server does not have {0}")]
    NotFound(String),
    /// The server lacks a file of its own list or has another version of it.
    #[error("the file list is out of date; ask its admin to rebuild it ({0})")]
    Outdated(String),
    #[error("synchronization stopped")]
    Cancelled,
}

pub struct SyncControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
    wait_lock: Mutex<()>,
    wait_signal: Condvar,
}

impl SyncControl {
    fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            wait_lock: Mutex::new(()),
            wait_signal: Condvar::new(),
        }
    }

    pub fn pause(&self) {
        let _guard = self
            .wait_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.paused.store(true, Ordering::Release);
    }

    pub fn resume(&self) {
        let _guard = self
            .wait_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.paused.store(false, Ordering::Release);
        self.wait_signal.notify_all();
    }

    pub fn cancel(&self) {
        let _guard = self
            .wait_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.cancelled.store(true, Ordering::Release);
        self.paused.store(false, Ordering::Release);
        self.wait_signal.notify_all();
    }

    fn checkpoint(&self) -> Result<(), RepositoryError> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(RepositoryError::Cancelled);
        }
        if self.paused.load(Ordering::Acquire) {
            let guard = self
                .wait_lock
                .lock()
                .map_err(|_| RepositoryError::Sync("sync control lock was poisoned".into()))?;
            let _guard = self
                .wait_signal
                .wait_while(guard, |_| {
                    self.paused.load(Ordering::Acquire) && !self.cancelled.load(Ordering::Acquire)
                })
                .map_err(|_| RepositoryError::Sync("sync control lock was poisoned".into()))?;
        }
        if self.cancelled.load(Ordering::Acquire) {
            Err(RepositoryError::Cancelled)
        } else {
            Ok(())
        }
    }
}

struct ActiveSync {
    id: String,
    control: Arc<SyncControl>,
}

#[derive(Default)]
pub struct SyncCoordinator {
    active: Mutex<Option<ActiveSync>>,
}

impl SyncCoordinator {
    pub fn begin(&self, id: String) -> Result<Arc<SyncControl>, String> {
        let mut active = self
            .active
            .lock()
            .map_err(|_| "sync state is unavailable")?;
        if active.is_some() {
            return Err("another repository synchronization is already running".into());
        }
        let control = Arc::new(SyncControl::new());
        *active = Some(ActiveSync {
            id,
            control: control.clone(),
        });
        Ok(control)
    }

    pub fn finish(&self, id: &str) {
        if let Ok(mut active) = self.active.lock()
            && active.as_ref().is_some_and(|sync| sync.id == id)
        {
            *active = None;
        }
    }

    pub fn control(&self, id: &str) -> Result<Arc<SyncControl>, String> {
        self.active
            .lock()
            .map_err(|_| "sync state is unavailable")?
            .as_ref()
            .filter(|sync| sync.id == id)
            .map(|sync| sync.control.clone())
            .ok_or_else(|| "that synchronization is no longer running".into())
    }
}

struct RepositoryEndpoint {
    info: RepositoryInfo,
    servers: Vec<PublishedServer>,
    login: String,
    password: String,
    swifty: Option<swifty::SwiftyRepo>,
}

#[derive(Debug)]
struct SyncManifest {
    summary: ManifestSummary,
    entries: Vec<ManifestEntry>,
    /// Lowercase repository folders in which players may keep files of their
    /// own. `None` if the repository's list could not be read.
    kept_folders: Option<Vec<String>>,
}

#[derive(Debug)]
struct ManifestEntry {
    remote_path: PathBuf,
    local_path: PathBuf,
    addon_name: String,
    addon_remote_root: PathBuf,
    size: u64,
    compressed_size: u64,
    sha1: Option<String>,
    compressed: bool,
    swifty_checksum: Option<String>,
    swifty_parts: Vec<SwiftyPart>,
}

impl SyncManifest {
    /// Puts addons into the subfolders their repository has them in, as Arma3Sync
    /// does. Earlier versions put them all side by side; those are updated where
    /// they are instead of being downloaded a second time.
    fn place_addons(&mut self, destination: &Path) {
        let mut nested = std::collections::HashMap::new();
        for entry in &mut self.entries {
            let keep = *nested
                .entry(entry.addon_remote_root.clone())
                .or_insert_with(|| {
                    addon_folder(destination, &entry.addon_name, &entry.addon_remote_root)
                        != destination.join(&entry.addon_name)
                });
            if keep {
                entry.local_path = entry.remote_path.clone();
            }
        }
    }
}

/// Where an addon of a repository is, or will be.
pub(crate) fn addon_folder(destination: &Path, name: &str, remote: &Path) -> PathBuf {
    let direct = destination.join(name);
    if direct.is_dir() {
        direct
    } else {
        destination.join(remote)
    }
}

impl ManifestEntry {
    /// The addon's own folder below the destination.
    fn local_root(&self) -> &Path {
        if self.local_path == self.remote_path {
            &self.addon_remote_root
        } else {
            Path::new(&self.addon_name)
        }
    }
}

/// Whether `path` is below an addon folder, and not that folder itself.
fn inside_addon(path: &Path) -> bool {
    path.components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
        && path.parent().is_some_and(|parent| {
            parent
                .components()
                .any(|part| part.as_os_str().to_string_lossy().starts_with('@'))
        })
}

pub async fn inspect(source_url: &str) -> Result<RepositorySnapshot, RepositoryError> {
    let endpoint = download_autoconfig(source_url).await?;
    let optional_addons = endpoint
        .swifty
        .as_ref()
        .map(|s| {
            s.optional_mods
                .iter()
                .map(|m| m.addon_name.clone())
                .collect()
        })
        .unwrap_or_default();
    let transfer = make_transfer_endpoint(&endpoint)?;
    let (manifest, published_modsets) =
        tokio::task::spawn_blocking(move || fetch_repository_metadata(&transfer))
            .await
            .map_err(|error| RepositoryError::Transfer(error.to_string()))??;
    let addons = build_addon_catalog(&manifest.entries);
    Ok(RepositorySnapshot {
        repository: endpoint.info,
        manifest: manifest.summary,
        published_modsets,
        published_servers: endpoint.servers,
        addons,
        optional_addons,
    })
}

/// Inspects a repository and plans a sync from a single metadata fetch so
/// `.a3s/autoconfig`, `.a3s/sync`, `.a3s/events`, and `.a3s/serverinfo` are
/// never downloaded or decoded twice during a check.
pub async fn inspect_and_plan<S, F>(
    source_url: &str,
    destination: PathBuf,
    full_verification: bool,
    control: Arc<SyncControl>,
    select_addons: S,
    on_progress: F,
) -> Result<(RepositorySnapshot, SyncPlan), RepositoryError>
where
    S: FnOnce(&RepositorySnapshot) -> Result<Vec<String>, String> + Send + 'static,
    F: Fn(CheckProgress) + Send + 'static,
{
    on_progress(CheckProgress {
        phase: CheckPhase::Metadata,
        addon: None,
        checked_files: 0,
        total_files: 0,
        checked_bytes: 0,
        total_bytes: 0,
    });
    let endpoint = download_autoconfig(source_url).await?;
    let optional_addons = endpoint
        .swifty
        .as_ref()
        .map(|s| {
            s.optional_mods
                .iter()
                .map(|m| m.addon_name.clone())
                .collect()
        })
        .unwrap_or_default();
    let transfer = make_transfer_endpoint(&endpoint)?;
    tokio::task::spawn_blocking(move || {
        let root = Directory::open(&destination).map_err(local_error)?;
        let _lock = root.lock().map_err(local_error)?;
        control.checkpoint()?;
        let (mut manifest, published_modsets) = fetch_repository_metadata(&transfer)?;
        let snapshot = RepositorySnapshot {
            repository: endpoint.info,
            manifest: manifest.summary.clone(),
            published_modsets,
            published_servers: endpoint.servers,
            addons: build_addon_catalog(&manifest.entries),
            optional_addons,
        };
        let selected_addons = select_addons(&snapshot).map_err(RepositoryError::Unsupported)?;
        manifest.place_addons(&destination);
        let mut plan = build_sync_plan_controlled(
            &manifest,
            &selected_addons,
            &root,
            full_verification,
            &control,
            &on_progress,
        )?;
        plan.extra_files = find_extra_files(&manifest, &plan.resolved_addons, &destination);
        Ok((snapshot, plan))
    })
    .await
    .map_err(|error| RepositoryError::Local(error.to_string()))?
}

pub async fn plan_sync<F: Fn(CheckProgress) + Send + 'static>(
    source_url: &str,
    selected_addons: Vec<String>,
    destination: PathBuf,
    full_verification: bool,
    control: Arc<SyncControl>,
    on_progress: F,
) -> Result<SyncPlan, RepositoryError> {
    // Fetching the file list happens before any per-file counts exist, and on a
    // large repository it is not quick.
    on_progress(CheckProgress {
        phase: CheckPhase::Metadata,
        addon: None,
        checked_files: 0,
        total_files: 0,
        checked_bytes: 0,
        total_bytes: 0,
    });
    let endpoint = download_autoconfig(source_url).await?;
    let transfer = make_transfer_endpoint(&endpoint)?;
    tokio::task::spawn_blocking(move || {
        let root = Directory::open(&destination).map_err(local_error)?;
        let _lock = root.lock().map_err(local_error)?;
        control.checkpoint()?;
        let (mut manifest, _) = fetch_repository_metadata(&transfer)?;
        manifest.place_addons(&destination);
        let mut plan = build_sync_plan_controlled(
            &manifest,
            &selected_addons,
            &root,
            full_verification,
            &control,
            &on_progress,
        )?;
        plan.extra_files = find_extra_files(&manifest, &plan.resolved_addons, &destination);
        Ok(plan)
    })
    .await
    .map_err(|error| RepositoryError::Local(error.to_string()))?
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransferProtocol {
    Ftp,
    Http,
    Https,
    SwiftyHttps,
    SwiftyHttp,
}

#[derive(Clone)]
struct TransferEndpoint {
    protocol: TransferProtocol,
    host: String,
    port: i32,
    login: String,
    password: String,
    swifty: Option<swifty::SwiftyRepo>,
}

pub async fn execute_sync<F>(
    source_url: &str,
    selected_addons: Vec<String>,
    destination: PathBuf,
    control: Arc<SyncControl>,
    on_progress: F,
) -> Result<SyncResult, RepositoryError>
where
    F: Fn(SyncProgress) + Send + Sync + 'static,
{
    on_progress(SyncProgress {
        phase: SyncPhase::Preparing,
        downloaded_bytes: 0,
        total_bytes: 0,
        completed_files: 0,
        total_files: 0,
        current_file: None,
    });
    let endpoint = download_autoconfig(source_url).await?;
    let transfer = make_transfer_endpoint(&endpoint)?;
    tokio::task::spawn_blocking(move || {
        let root = Directory::open(&destination).map_err(local_error)?;
        let _lock = root.lock().map_err(local_error)?;
        recover_install(&root, &control)?;
        control.checkpoint()?;
        let (mut manifest, _) = fetch_repository_metadata(&transfer)?;
        manifest.place_addons(&destination);
        let plan = build_sync_plan_controlled(
            &manifest,
            &selected_addons,
            &root,
            false,
            &control,
            &|_| {},
        )?;
        if !plan.missing_addons.is_empty() || !plan.ambiguous_addons.is_empty() {
            return Err(RepositoryError::Sync(format!(
                "unresolved addons; missing: {:?}; ambiguous: {:?}",
                plan.missing_addons, plan.ambiguous_addons
            )));
        }
        control.checkpoint()?;
        let mut result = download_and_install(
            &transfer,
            &manifest,
            &plan,
            &destination,
            &root,
            &control,
            &on_progress,
        )?;
        // Without the list of protected folders, the user has to decide.
        if manifest.kept_folders.is_some() {
            let files = find_extra_files(&manifest, &plan.resolved_addons, &destination);
            result.deleted_files = remove_files(&root, &destination, &files)?;
        }
        Ok(result)
    })
    .await
    .map_err(|error| RepositoryError::Sync(error.to_string()))?
}

/// Deletes files a plan listed as extra, and folders that end up empty.
pub fn remove_extra_files(
    destination: &Path,
    files: &[ExtraFile],
) -> Result<usize, RepositoryError> {
    let root = Directory::open(destination).map_err(local_error)?;
    let _lock = root.lock().map_err(local_error)?;
    remove_files(&root, destination, files)
}

fn remove_files(
    root: &Directory,
    destination: &Path,
    files: &[ExtraFile],
) -> Result<usize, RepositoryError> {
    let mut touched_dirs = std::collections::HashSet::new();
    for file in files {
        let path = Path::new(&file.relative_path);
        if !inside_addon(path) {
            return Err(RepositoryError::UnsafePath(file.relative_path.clone()));
        }
        match root.remove_unsynced(path) {
            Ok(()) => {
                if let Some(parent) = path.parent() {
                    touched_dirs.insert(parent.to_path_buf());
                }
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(RepositoryError::Local(format!(
                    "{}: {error}",
                    file.relative_path
                )));
            }
            _ => {}
        }
        // `remove_dir` refuses folders that still hold something.
        let _ = path
            .ancestors()
            .skip(1)
            .take_while(|folder| inside_addon(folder))
            .try_for_each(|folder| std::fs::remove_dir(destination.join(folder)));
    }
    for dir in touched_dirs {
        let _ = root.sync_directory(&dir);
    }
    Ok(files.len())
}

fn local_error(error: std::io::Error) -> RepositoryError {
    RepositoryError::Local(error.to_string())
}

/// Copies Arma3Sync event `userconfig/<folder>` directories from a synced
/// repository into `<arma_dir>/userconfig/<folder>` without following symlinks.
/// Returns the number of files copied or updated.
pub fn sync_userconfig_folders(
    repo_destination: &Path,
    arma_dir: &Path,
    folders: &[String],
) -> Result<usize, String> {
    if folders.is_empty() {
        return Ok(0);
    }
    let repo_uc = repo_destination.join("userconfig");
    let target_uc = arma_dir.join("userconfig");
    let mut copied = 0usize;
    for folder in folders {
        let name = safe_component(folder).map_err(|error| error.to_string())?;
        let source_root = repo_uc.join(name);
        if !source_root.is_dir() {
            continue;
        }
        let dest_root = target_uc.join(name);
        for entry in walkdir::WalkDir::new(&source_root)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if entry.file_type().is_symlink() || !entry.file_type().is_file() {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(&source_root) else {
                continue;
            };
            let dest = dest_root.join(rel);
            let same = std::fs::read(&dest)
                .ok()
                .zip(std::fs::read(entry.path()).ok())
                .is_some_and(|(a, b)| a == b);
            if same {
                continue;
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::copy(entry.path(), &dest).map_err(|error| error.to_string())?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn sha1_reader(mut file: std::fs::File, control: &SyncControl) -> Result<String, RepositoryError> {
    let mut digest = Sha1::new();
    let mut buffer = [0u8; 256 * 1024];
    loop {
        control.checkpoint()?;
        let count = file.read(&mut buffer).map_err(local_error)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[cfg(test)]
mod userconfig_tests {
    use super::*;

    #[test]
    fn syncs_userconfig_folders_and_rejects_traversal() {
        let repo = tempfile::tempdir().unwrap();
        let arma = tempfile::tempdir().unwrap();
        let cfg = repo.path().join("userconfig/ace/clientside.hpp");
        std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        std::fs::write(&cfg, "setting = 1;").unwrap();

        let copied = sync_userconfig_folders(repo.path(), arma.path(), &["ace".into()]).unwrap();
        assert_eq!(copied, 1);
        assert_eq!(
            std::fs::read_to_string(arma.path().join("userconfig/ace/clientside.hpp")).unwrap(),
            "setting = 1;"
        );
        // Second sync is a no-op when content matches.
        assert_eq!(
            sync_userconfig_folders(repo.path(), arma.path(), &["ace".into()]).unwrap(),
            0
        );
        assert!(sync_userconfig_folders(repo.path(), arma.path(), &["../escape".into()]).is_err());
    }
}
