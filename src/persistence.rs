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

pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let output = toml::to_string_pretty(value).map_err(|error| error.to_string())?;
    atomic_write(path, output.as_bytes())
        .map_err(|error| format!("could not save {}: {error}", path.display()))
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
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
        std::fs::write(&path, "[bad").unwrap();
        assert!(load::<Counter>(&path).is_err(), "not silently replaced");
    }
}
