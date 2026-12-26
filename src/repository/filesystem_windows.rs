use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const REPARSE_POINT: u32 = 0x400;
const SHARE_READ: u32 = 1;

#[derive(Clone)]
pub(crate) struct Directory {
    path: PathBuf,
    handles: Vec<Arc<File>>,
}

impl Directory {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(io::Error::other("repository root must be absolute"));
        }
        let mut current = Self {
            path: PathBuf::new(),
            handles: Vec::new(),
        };
        for part in path.components() {
            current.path.push(part);
            match part {
                Component::RootDir | Component::Normal(_) => current.pin()?,
                Component::Prefix(_) => (),
                _ => return Err(io::Error::other("invalid repository root")),
            }
        }
        Ok(current)
    }

    fn pin(&mut self) -> io::Result<()> {
        // Deny shared writes and deletion while traversing the pinned path,
        // preventing a component from being replaced or turned into a reparse point.
        let handle = OpenOptions::new()
            .access_mode(0x80)
            .share_mode(SHARE_READ)
            .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
            .open(&self.path)?;
        let metadata = handle.metadata()?;
        if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::other(
                "repository directory is a reparse point or is not a directory",
            ));
        }
        self.handles.push(Arc::new(handle));
        Ok(())
    }

    fn validate(part: Component<'_>) -> io::Result<&std::ffi::OsStr> {
        let Component::Normal(name) = part else {
            return Err(io::Error::other("invalid relative repository path"));
        };
        let text = name.to_string_lossy();
        let base = text
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        if text.ends_with([' ', '.'])
            || text.chars().any(|character| character < ' ')
            || text.contains([':', '*', '?', '"', '<', '>', '|'])
            || matches!(
                base.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || ["COM", "LPT"].iter().any(|prefix| {
                base.strip_prefix(prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            })
        {
            return Err(io::Error::other("invalid Windows repository name"));
        }
        Ok(name)
    }

    pub(crate) fn directory(&self, path: &Path, create: bool) -> io::Result<Self> {
        let mut current = self.clone();
        for part in path.components() {
            current.path.push(Self::validate(part)?);
            if create {
                match fs::create_dir(&current.path) {
                    Ok(()) => (),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                    Err(error) => return Err(error),
                }
            }
            current.pin()?;
        }
        Ok(current)
    }

    fn entry(&self, path: &Path, create: bool) -> io::Result<(Self, PathBuf)> {
        let mut parts = path.components();
        let name = Self::validate(
            parts
                .next_back()
                .ok_or_else(|| io::Error::other("empty repository path"))?,
        )?;
        let parent = self.directory(parts.as_path(), create)?;
        let entry = parent.path.join(name);
        Ok((parent, entry))
    }

    pub(crate) fn read(&self, path: &Path) -> io::Result<File> {
        let (_parent, entry) = self.entry(path, false)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(entry)?;
        Self::validate_file(&file)?;
        Ok(file)
    }

    pub(crate) fn create(&self, path: &Path) -> io::Result<File> {
        let (_parent, entry) = self.entry(path, true)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(entry)
    }

    fn validate_file(file: &File) -> io::Result<()> {
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::other("repository entry is not a regular file"));
        }
        Ok(())
    }

    pub(crate) fn lock(&self) -> io::Result<File> {
        let (_parent, entry) = self.entry(Path::new(".armasync/sync.lock"), true)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(entry)?;
        Self::validate_file(&file)?;
        fs2::FileExt::try_lock_exclusive(&file).map_err(|_| {
            io::Error::other("this destination is being checked or synchronized by another process")
        })?;
        Ok(file)
    }

    pub(crate) fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (_source, from) = self.entry(from, false)?;
        let (_target, to) = self.entry(to, true)?;
        fs::rename(from, to)
    }

    pub(crate) fn remove(&self, path: &Path) -> io::Result<()> {
        let (_parent, entry) = self.entry(path, false)?;
        fs::remove_file(entry)
    }

    pub(crate) fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let (_parent, entry) = self.entry(path, true)?;
        let mut temporary = tempfile::NamedTempFile::new_in(entry.parent().unwrap())?;
        temporary.write_all(bytes)?;
        temporary.as_file().sync_all()?;
        temporary.persist(entry).map_err(|error| error.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_junction_parents_and_state() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("file"), b"original").unwrap();

        for name in ["@addon", ".armasync"] {
            let result = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(root.path().join(name))
                .arg(outside.path())
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }

        let dir = Directory::open(root.path()).unwrap();
        assert!(dir.create(Path::new("@addon/new")).is_err());
        assert!(dir.read(Path::new("@addon/file")).is_err());
        assert!(dir.lock().is_err());
        assert!(dir.create(Path::new("file:stream")).is_err());
        assert!(dir.create(Path::new("../escape")).is_err());
        assert_eq!(fs::read(outside.path().join("file")).unwrap(), b"original");
    }

    #[test]
    fn writes_and_replaces_files_within_the_root() {
        let root = tempfile::tempdir().unwrap();
        let dir = Directory::open(root.path()).unwrap();
        let _lock = dir.lock().unwrap();
        assert!(dir.lock().is_err());
        let target = Path::new("@addon/file");
        dir.write_atomic(target, b"one").unwrap();
        dir.write_atomic(target, b"two").unwrap();
        assert_eq!(fs::read(root.path().join(target)).unwrap(), b"two");
    }
}
