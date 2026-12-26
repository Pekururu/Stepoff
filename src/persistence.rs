//! Shared durable config writes. Callers hold `lock` across read/modify/write.
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

pub fn config_path(name: &str) -> Result<PathBuf, String> {
    Ok(config_base()?.join("stepoff").join(name))
}

#[cfg(windows)]
fn config_base() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "could not determine LOCALAPPDATA".into())
}

#[cfg(not(windows))]
fn config_base() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|path| path.join(".config")))
        .ok_or_else(|| "could not determine configuration directory".into())
}

pub fn lock(path: &Path) -> Result<File, String> {
    let parent = path.parent().ok_or("invalid config path")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(|error| error.to_string())?;
    fs2::FileExt::lock_exclusive(&file).map_err(|error| error.to_string())?;
    Ok(file)
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let input = match fs::read_to_string(path) {
        Ok(input) => input,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => return Err(format!("could not read {}: {error}", path.display())),
    };
    toml::from_str(&input).map_err(|error| format!("could not parse {}: {error}", path.display()))
}

/// Copies an Armasync installation's settings when Stepoff has none yet.
/// Returns the folder they came from. The original files are never modified.
pub fn import_armasync() -> Result<Option<PathBuf>, String> {
    let base = config_base()?;
    #[cfg(windows)]
    let candidates = [base.join("armasync-egui")];
    #[cfg(not(windows))]
    let candidates = {
        let mut candidates = vec![base.join("armasync-egui"), base.join("armasync")];
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            candidates.push(home.join(".config/armasync-egui"));
            candidates.push(home.join(".config/armasync"));
        }
        candidates
    };
    import_first(&candidates, &base.join("stepoff"))
}

fn import_first(candidates: &[PathBuf], target: &Path) -> Result<Option<PathBuf>, String> {
    if target.exists() {
        return Ok(None);
    }
    for source in candidates {
        let files = fs::read_dir(source)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "toml"))
            .collect::<Vec<_>>();
        if files.is_empty() {
            continue;
        }
        let copy = || -> std::io::Result<()> {
            let parent = target
                .parent()
                .ok_or_else(|| std::io::Error::other("invalid config path"))?;
            fs::create_dir_all(parent)?;
            // Renamed into place at the end, so a failed import is retried
            // instead of leaving half the settings behind.
            let staging = tempfile::tempdir_in(parent)?;
            for file in &files {
                if let Some(name) = file.file_name() {
                    fs::copy(file, staging.path().join(name))?;
                }
            }
            fs::rename(staging.path(), target)
        };
        copy().map_err(|error| format!("could not import {}: {error}", source.display()))?;
        return Ok(Some(source.clone()));
    }
    Ok(None)
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let output = toml::to_string_pretty(value).map_err(|error| error.to_string())?;
    atomic_write(path, output.as_bytes())
        .map_err(|error| format!("could not save {}: {error}", path.display()))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("invalid config path"))?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default, serde::Serialize, serde::Deserialize)]
    struct Counter {
        value: usize,
    }
    #[test]
    fn serializes_concurrent_read_modify_write_transactions() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("counter.toml");
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let path = &path;
                scope.spawn(move || {
                    for _ in 0..10 {
                        let _guard = lock(path).unwrap();
                        let mut count: Counter = load(path).unwrap();
                        count.value += 1;
                        save(path, &count).unwrap();
                    }
                });
            }
        });
        assert_eq!(load::<Counter>(&path).unwrap().value, 80);
        assert!(!std::fs::read_dir(temp.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".tmp")
        }));
    }
    #[test]
    fn imports_first_existing_source_once_and_reports_corruption() {
        let temp = tempfile::tempdir().unwrap();
        let (missing, old, target) = (
            temp.path().join("missing"),
            temp.path().join("old"),
            temp.path().join("stepoff"),
        );
        save(&old.join("count.toml"), &Counter { value: 4 }).unwrap();
        std::fs::write(old.join("count.lock"), "").unwrap();
        let candidates = [missing, old.clone()];
        assert_eq!(
            import_first(&candidates, &target).unwrap(),
            Some(old.clone())
        );
        assert!(!target.join("count.lock").exists());
        save(&target.join("count.toml"), &Counter { value: 5 }).unwrap();
        assert_eq!(import_first(&candidates, &target).unwrap(), None);
        let value = |dir: &Path| load::<Counter>(&dir.join("count.toml")).unwrap().value;
        assert_eq!((value(&old), value(&target)), (4, 5));
        std::fs::write(target.join("count.toml"), "[bad").unwrap();
        assert!(load::<Counter>(&target.join("count.toml")).is_err());
    }
}
