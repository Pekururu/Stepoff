//! Cross-platform Arma 3 `.rpt` crash & diagnostic log discovery, tail reading,
//! error/warning filtering, and old-log cleanup.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use walkdir::WalkDir;

use crate::steam::ArmaInstallation;

pub const DEFAULT_TAIL_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RptFile {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<u64>,
}

/// Candidate directories where Arma 3 writes `.rpt`, `.bidmp`, and `.mdmp` files.
pub fn directories(installation: Option<&ArmaInstallation>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        let _ = installation;
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let candidate = PathBuf::from(local).join("Arma 3");
            if candidate.is_dir() {
                dirs.push(candidate);
            }
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(item) = installation {
        let users = item.prefix_directory.join("pfx/drive_c/users");
        if let Ok(entries) = fs::read_dir(&users) {
            for entry in entries.filter_map(Result::ok) {
                if !entry.file_type().is_ok_and(|k| k.is_dir()) {
                    continue;
                }
                let candidate = entry.path().join("AppData/Local/Arma 3");
                if candidate.is_dir() {
                    dirs.push(candidate);
                }
            }
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = installation;
    }
    dirs
}

/// Lists Arma 3 `.rpt` files newest-first across the active platform's log folders.
pub fn list(installation: Option<&ArmaInstallation>) -> Vec<RptFile> {
    list_in(&directories(installation))
}

pub fn list_in(dirs: &[PathBuf]) -> Vec<RptFile> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for dir in dirs {
        for entry in WalkDir::new(dir)
            .max_depth(2)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rpt"))
            {
                continue;
            }
            let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            if !seen.insert(canonical.clone()) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.push(RptFile {
                name,
                path: canonical,
                size: meta.len(),
                modified,
            });
        }
    }
    files.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.name.cmp(&a.name))
    });
    files
}

/// Reads up to the last `max_bytes` of an `.rpt` file, aligning to a clean line
/// boundary when truncated from the front.
pub fn read_tail(path: &Path, max_bytes: usize) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let len = file.metadata().map_err(|error| error.to_string())?.len();
    let max_u64 = max_bytes as u64;
    let truncated = len > max_u64;
    if truncated {
        file.seek(SeekFrom::End(-(max_u64 as i64)))
            .map_err(|error| error.to_string())?;
    }
    let mut buf = Vec::with_capacity((len.min(max_u64)) as usize);
    file.read_to_end(&mut buf)
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let body = if truncated {
        match text.find('\n') {
            Some(pos) => &text[pos + 1..],
            None => &text,
        }
    } else {
        &text
    };
    Ok(body.to_owned())
}

/// Extracts lines containing errors, warnings, script faults, or crash markers.
pub fn filter_errors(content: &str) -> String {
    const MARKERS: &[&str] = &[
        "error",
        "warning",
        "exception",
        "scripting",
        "access violation",
        "critical",
        "crash",
        "file ",
        "missing",
    ];
    let matched: Vec<&str> = content
        .lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            MARKERS.iter().any(|marker| lower.contains(marker))
        })
        .collect();
    if matched.is_empty() {
        "No errors or warnings found in this RPT tail.".into()
    } else {
        matched.join("\n")
    }
}

/// Removes `.rpt`, `.bidmp`, and `.mdmp` files older than the newest `keep_newest`
/// RPT logs. Returns `(files_deleted, bytes_reclaimed)`.
pub fn clean_old(
    installation: Option<&ArmaInstallation>,
    keep_newest: usize,
) -> Result<(usize, u64), String> {
    clean_old_in(&directories(installation), keep_newest)
}

pub fn clean_old_in(dirs: &[PathBuf], keep_newest: usize) -> Result<(usize, u64), String> {
    let rpts = list_in(dirs);
    let mut deleted = 0usize;
    let mut freed = 0u64;
    for old in rpts.iter().skip(keep_newest) {
        if fs::remove_file(&old.path).is_ok() {
            deleted += 1;
            freed = freed.saturating_add(old.size);
        }
    }
    // Also clean companion crash dumps (`.bidmp`, `.mdmp`) older than the kept RPTs.
    let cutoff = rpts
        .get(keep_newest.saturating_sub(1))
        .and_then(|r| r.modified);
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            if !entry.file_type().is_ok_and(|k| k.is_file()) {
                continue;
            }
            let path = entry.path();
            let is_dump = path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("bidmp") || ext.eq_ignore_ascii_case("mdmp")
            });
            if !is_dump {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            let should_delete = match (cutoff, modified) {
                (Some(cut), Some(m)) => m < cut,
                (None, _) => true,
                _ => false,
            };
            if should_delete && fs::remove_file(&path).is_ok() {
                deleted += 1;
                freed = freed.saturating_add(meta.len());
            }
        }
    }
    Ok((deleted, freed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn lists_tails_filters_and_cleans_old_rpts() {
        let temp = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let make = |name: &str, body: &str, age_secs: u64| {
            let p = temp.path().join(name);
            fs::write(&p, body).unwrap();
            let f = fs::OpenOptions::new().write(true).open(&p).unwrap();
            f.set_modified(now - Duration::from_secs(age_secs)).unwrap();
            p
        };
        make("arma3_old.rpt", "old info\n", 300);
        make("arma3_old.mdmp", "dumpdata", 300);
        let newest = make(
            "arma3_new.rpt",
            "12:00:00 Info start\n12:00:01 Error in expression <foo>\n12:00:02 Normal line\n",
            10,
        );

        let found = list_in(&[temp.path().to_path_buf()]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "arma3_new.rpt");

        let tail = read_tail(&newest, 4096).unwrap();
        let filtered = filter_errors(&tail);
        assert!(filtered.contains("Error in expression"));
        assert!(!filtered.contains("Info start"));

        let (deleted, freed) = clean_old_in(&[temp.path().to_path_buf()], 1).unwrap();
        assert_eq!(deleted, 2);
        assert!(freed > 0);
        assert_eq!(list_in(&[temp.path().to_path_buf()]).len(), 1);
    }
}
