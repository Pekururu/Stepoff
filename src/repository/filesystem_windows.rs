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
const SHARING_VIOLATION: i32 = 32;

/// Says what Windows refused and what helps. "Access is denied" can mean that
/// another program has the file open just as well as missing permissions.
fn explain(error: io::Error, path: &Path) -> io::Error {
    let refused = |error: &io::Error| error.raw_os_error() == Some(SHARING_VIOLATION);
    if !refused(&error) && error.kind() != io::ErrorKind::PermissionDenied {
        return error;
    }
    let in_use = refused(&error)
        || path.is_file()
            && OpenOptions::new()
                .write(true)
                .open(path)
                .is_err_and(|error| refused(&error));
    let path = path.display();
    let message = if in_use {
        format!("{path} is in use; close Arma 3 and other programs that use it, then try again")
    } else {
        format!(
            "Windows denies access to {path}; choose another download folder, \
             or allow Stepoff in Windows Security or your antivirus"
        )
    };
    io::Error::new(error.kind(), message)
}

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
            .open(&self.path)
            .map_err(|error| explain(error, &self.path))?;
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
                    Err(error) => return Err(explain(error, &current.path)),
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

    pub(crate) fn read_child(&self, name: &std::ffi::OsStr) -> io::Result<File> {
        let name = Self::validate(Component::Normal(name))?;
        let entry = self.path.join(name);
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&entry)
            .map_err(|error| explain(error, &entry))?;
        Self::validate_file(&file)?;
        Ok(file)
    }

    pub(crate) fn read(&self, path: &Path) -> io::Result<File> {
        let (_parent, entry) = self.entry(path, false)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&entry)
            .map_err(|error| explain(error, &entry))?;
        Self::validate_file(&file)?;
        Ok(file)
    }

    pub(crate) fn create(&self, path: &Path) -> io::Result<File> {
        let (_parent, entry) = self.entry(path, true)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&entry)
            .map_err(|error| explain(error, &entry))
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
            .open(&entry)
            .map_err(|error| explain(error, &entry))?;
        Self::validate_file(&file)?;
        fs2::FileExt::try_lock_exclusive(&file).map_err(|_| {
            io::Error::other("this destination is being checked or synchronized by another process")
        })?;
        Ok(file)
    }

    pub(crate) fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (_source, from) = self.entry(from, false)?;
        let (_target, to) = self.entry(to, true)?;
        // Windows does not replace read-only files, which copied mods can be.
        if let Ok(metadata) = fs::symlink_metadata(&to)
            && metadata.is_file()
            && metadata.permissions().readonly()
        {
            let mut permissions = metadata.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(&to, permissions).map_err(|error| explain(error, &to))?;
        }
        fs::rename(from, &to).map_err(|error| explain(error, &to))
    }

    pub(crate) fn rename_unsynced(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.rename(from, to)
    }

    pub(crate) fn remove(&self, path: &Path) -> io::Result<()> {
        let (_parent, entry) = self.entry(path, false)?;
        fs::remove_file(&entry).map_err(|error| explain(error, &entry))
    }

    pub(crate) fn remove_unsynced(&self, path: &Path) -> io::Result<()> {
        self.remove(path)
    }

    pub(crate) fn sync_directory(&self, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    pub(crate) fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let (_parent, entry) = self.entry(path, true)?;
        let mut temporary = tempfile::NamedTempFile::new_in(entry.parent().unwrap())
            .map_err(|error| explain(error, &entry))?;
        temporary.write_all(bytes)?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(&entry)
            .map_err(|error| explain(error.error, &entry))?;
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

    #[test]
    fn replaces_read_only_files_and_explains_refusals() {
        let root = tempfile::tempdir().unwrap();
        let dir = Directory::open(root.path()).unwrap();
        let (staged, target) = (Path::new("staged"), Path::new("@addon/file"));
        let file = root.path().join(target);
        dir.write_atomic(target, b"old").unwrap();
        dir.write_atomic(staged, b"new").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions).unwrap();
        dir.rename(staged, target).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");

        // Arma lets others read its mods, but not replace them.
        dir.write_atomic(staged, b"newer").unwrap();
        let held = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .open(&file)
            .unwrap();
        let error = dir.rename(staged, target).unwrap_err().to_string();
        assert!(error.contains("file is in use"), "{error}");
        drop(held);
        dir.rename(staged, target).unwrap();

        let locked = root.path().join("locked");
        fs::create_dir(&locked).unwrap();
        let access = |arguments: [&str; 2]| {
            let output = std::process::Command::new("icacls.exe")
                .arg(&locked)
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        // Everyone, by the name that is the same in every language.
        access(["/deny", "*S-1-1-0:(WD,AD)"]);
        let error = dir.create(Path::new("locked/new")).unwrap_err();
        access(["/remove:d", "*S-1-1-0"]);
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains("denies access to"), "{error}");
    }
}
