use super::*;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct PendingFile {
    pub(super) target: PathBuf,
    pub(super) staged: PathBuf,
    pub(super) size: u64,
    pub(super) sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) swifty_checksum: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) swifty_parts: Vec<SwiftyPart>,
}

pub(super) const JOURNAL: &str = ".armasync/install.json";

pub(super) fn staging_path(entry: &ManifestEntry) -> PathBuf {
    let mut digest = Sha1::new();
    digest.update(entry.local_path.as_os_str().as_encoded_bytes());
    digest.update(entry.size.to_le_bytes());
    digest.update(entry.sha1.as_deref().unwrap_or("").as_bytes());
    digest.update(entry.swifty_checksum.as_deref().unwrap_or("").as_bytes());
    PathBuf::from(format!(".armasync/staging/{:x}.ready", digest.finalize()))
}

pub(super) fn verify_file(
    root: &Directory,
    path: &Path,
    size: u64,
    expected: Option<&str>,
    control: &SyncControl,
) -> Result<(), RepositoryError> {
    verify_file_full(root, path, size, expected, None, &[], control)
}

pub(super) fn verify_entry(
    root: &Directory,
    path: &Path,
    entry: &ManifestEntry,
    control: &SyncControl,
) -> Result<(), RepositoryError> {
    verify_file_full(
        root,
        path,
        entry.size,
        entry.sha1.as_deref(),
        entry.swifty_checksum.as_deref(),
        &entry.swifty_parts,
        control,
    )
}

fn verify_file_full(
    root: &Directory,
    path: &Path,
    size: u64,
    expected_sha1: Option<&str>,
    expected_swifty: Option<&str>,
    swifty_parts: &[SwiftyPart],
    control: &SyncControl,
) -> Result<(), RepositoryError> {
    let file = root.read(path).map_err(local_error)?;
    if file.metadata().map_err(local_error)?.len() != size {
        return Err(RepositoryError::Sync(format!(
            "size mismatch for {}",
            path.display()
        )));
    }
    if let Some(expected) = expected_swifty {
        if !swifty::hash_reader(file, swifty_parts, control)?.eq_ignore_ascii_case(expected) {
            return Err(RepositoryError::Sync(format!(
                "Swifty checksum mismatch for {}",
                path.display()
            )));
        }
    } else if let Some(expected) = expected_sha1 {
        if !sha1_reader(file, control)?.eq_ignore_ascii_case(expected) {
            return Err(RepositoryError::Sync(format!(
                "SHA-1 mismatch for {}",
                path.display()
            )));
        }
    } else if size != 0 {
        return Err(RepositoryError::Sync(
            "cannot install an unhashed nonempty file".into(),
        ));
    }
    Ok(())
}

pub(super) fn recover_install(
    root: &Directory,
    control: &SyncControl,
) -> Result<(), RepositoryError> {
    recover_install_reporting(root, control, false, &|_, _, _| {})
}

/// `verified` skips reading staged files again that this very run has checked.
fn recover_install_reporting(
    root: &Directory,
    control: &SyncControl,
    verified: bool,
    report: &impl Fn(usize, usize, &Path),
) -> Result<(), RepositoryError> {
    let file = match root.read(Path::new(JOURNAL)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(local_error(error)),
    };
    if file.metadata().map_err(local_error)?.len() > MAX_MANIFEST_SIZE as u64 {
        return Err(RepositoryError::TooLarge);
    }
    let pending: Vec<PendingFile> = serde_json::from_reader(file)
        .map_err(|error| RepositoryError::Sync(format!("invalid install journal: {error}")))?;
    let mut touched_dirs = std::collections::HashSet::new();
    for (index, entry) in pending.iter().enumerate() {
        if !inside_addon(&entry.target) || !entry.staged.starts_with(".armasync/staging") {
            return Err(RepositoryError::UnsafePath(
                entry.target.display().to_string(),
            ));
        }
        control.checkpoint()?;
        // A crash after rename but before journal removal is safe to replay.
        match root.read(&entry.staged) {
            Ok(_) => {
                if !verified {
                    verify_file_full(
                        root,
                        &entry.staged,
                        entry.size,
                        entry.sha1.as_deref(),
                        entry.swifty_checksum.as_deref(),
                        &entry.swifty_parts,
                        control,
                    )?;
                }
                root.rename_unsynced(&entry.staged, &entry.target)
                    .map_err(local_error)?;
                if let Some(parent) = entry.target.parent() {
                    touched_dirs.insert(parent.to_path_buf());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                verify_file_full(
                    root,
                    &entry.target,
                    entry.size,
                    entry.sha1.as_deref(),
                    entry.swifty_checksum.as_deref(),
                    &entry.swifty_parts,
                    control,
                )?;
            }
            Err(error) => return Err(local_error(error)),
        }
        report(index + 1, pending.len(), &entry.target);
    }
    if !touched_dirs.is_empty() {
        touched_dirs.insert(PathBuf::from(".armasync/staging"));
        for dir in touched_dirs {
            let _ = root.sync_directory(&dir);
        }
    }
    root.remove(Path::new(JOURNAL)).map_err(local_error)
}

/// Lets the check after the sync trust the hashes made during the download.
fn remember_installed(root: &Directory, entries: &[&ManifestEntry]) {
    let mut cache = crate::check_cache::Cache::load(root);
    for entry in entries {
        let hash = entry
            .swifty_checksum
            .as_deref()
            .map(swifty::cache_value)
            .or_else(|| entry.sha1.clone());
        if let Some(hash) = hash
            && let Ok(metadata) = root
                .read(&entry.local_path)
                .and_then(|file| file.metadata())
        {
            cache.remember(
                &entry.local_path.to_string_lossy(),
                entry.size,
                crate::check_cache::modified_at(&metadata),
                hash,
            );
        }
    }
    cache.save(root);
}

pub(super) fn download_and_install<F>(
    endpoint: &TransferEndpoint,
    manifest: &SyncManifest,
    plan: &SyncPlan,
    destination: &Path,
    root: &Directory,
    control: &SyncControl,
    on_progress: &F,
) -> Result<SyncResult, RepositoryError>
where
    F: Fn(SyncProgress) + Sync,
{
    let operation_paths = plan
        .operations
        .iter()
        .map(|item| item.relative_path.as_str())
        .collect::<std::collections::HashSet<_>>();
    let mut entries = manifest
        .entries
        .iter()
        .filter(|entry| operation_paths.contains(entry.local_path.to_string_lossy().as_ref()))
        .collect::<Vec<_>>();
    if entries.len() != plan.operations.len() {
        return Err(RepositoryError::Sync(
            "sync plan no longer matches the repository manifest".into(),
        ));
    }
    if let Some(entry) = entries.iter().find(|entry| entry.compressed) {
        return Err(RepositoryError::Sync(format!(
            "compressed repository entry is not supported yet: {}",
            entry.remote_path.display()
        )));
    }
    entries.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.size));
    let mut downloads = Vec::new();
    for entry in &entries {
        control.checkpoint()?;
        let staged = staging_path(entry);
        if verify_entry(root, &staged, entry, control).is_err() {
            control.checkpoint()?;
            match root.remove_unsynced(&staged) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(local_error(error)),
            }
            match root.remove_unsynced(&staged.with_extension("part")) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(local_error(error)),
            }
            downloads.push(*entry);
        }
    }
    let mut reused_bytes = 0;
    let transfer_bytes = downloads
        .iter()
        .fold(0u64, |sum, entry| sum.saturating_add(entry.size));
    if !downloads.is_empty() {
        let available = fs2::available_space(destination).map_err(local_error)?;
        let required = transfer_bytes.saturating_add(512 * 1024 * 1024);
        if available < required {
            return Err(RepositoryError::Sync(format!(
                "insufficient free space: {available} bytes available, {required} bytes required including safety margin"
            )));
        }
        // Completed files survive failure/cancellation; partial files are replaced on retry.
        reused_bytes = stage_downloads(
            endpoint,
            &downloads,
            root,
            transfer_bytes,
            control,
            on_progress,
        )?;
    }
    if !entries.is_empty() {
        control.checkpoint()?;
        let pending = entries
            .iter()
            .map(|entry| PendingFile {
                target: entry.local_path.clone(),
                staged: staging_path(entry),
                size: entry.size,
                sha1: entry.sha1.clone(),
                swifty_checksum: entry.swifty_checksum.clone(),
                swifty_parts: entry.swifty_parts.clone(),
            })
            .collect::<Vec<_>>();
        root.write_atomic(
            Path::new(JOURNAL),
            &serde_json::to_vec(&pending)
                .map_err(|error| RepositoryError::Sync(error.to_string()))?,
        )
        .map_err(local_error)?;
        on_progress(SyncProgress {
            phase: SyncPhase::Installing,
            downloaded_bytes: transfer_bytes,
            total_bytes: transfer_bytes,
            completed_files: 0,
            total_files: entries.len(),
            current_file: None,
        });
        recover_install_reporting(root, control, true, &|completed, total, path| {
            on_progress(SyncProgress {
                phase: SyncPhase::Installing,
                downloaded_bytes: transfer_bytes,
                total_bytes: transfer_bytes,
                completed_files: completed,
                total_files: total,
                current_file: Some(path.to_string_lossy().into_owned()),
            });
        })?;
        remember_installed(root, &entries);
    }
    Ok(SyncResult {
        installed_files: entries.len(),
        deleted_files: 0,
        downloaded_bytes: transfer_bytes - reused_bytes,
        destination: destination.to_string_lossy().into_owned(),
    })
}
