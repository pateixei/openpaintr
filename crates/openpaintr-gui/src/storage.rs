use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};

use openpaintr_platform::{self as platform, Environment, System, UserDirectory};

/// The file `name` in the user directory of `kind`, from `env`, on `system`.
fn user_file(
    system: System,
    env: &Environment<'_>,
    kind: UserDirectory,
    name: &str,
) -> io::Result<PathBuf> {
    platform::user_dir(system, env, kind).map(|directory| directory.join(name))
}

/// Path of a settings file.
pub fn config_file(name: &str) -> io::Result<PathBuf> {
    platform::with_process(|env| user_file(System::CURRENT, env, UserDirectory::Config, name))
}

/// Path of a file that records state, such as the recent files.
pub fn state_file(name: &str) -> io::Result<PathBuf> {
    platform::with_process(|env| user_file(System::CURRENT, env, UserDirectory::State, name))
}

/// Where a user file lives and where to read it from.
#[derive(Debug)]
pub struct UserFile {
    pub path: PathBuf,
    /// `path`, or the legacy file when it could not be migrated.
    pub read_from: PathBuf,
    pub migration_error: Option<io::Error>,
}

/// Copies `legacy`, a file that earlier versions kept beside the executable, to
/// `path` unless `path` already exists. The legacy file is left untouched.
pub fn migrate(path: PathBuf, legacy: Option<PathBuf>, limit: u64) -> UserFile {
    let mut file = UserFile {
        read_from: path.clone(),
        path,
        migration_error: None,
    };
    // An unreadable destination counts as existing: never replace it.
    if !matches!(file.path.try_exists(), Ok(false)) {
        return file;
    }
    let Some(legacy) = legacy.filter(|legacy| matches!(legacy.try_exists(), Ok(true))) else {
        return file;
    };
    let copied = openpaintr_engine::files::read_capped(&legacy, limit).and_then(|bytes| {
        ensure_parent_dir(&file.path)?;
        match atomic_write_bytes(&file.path, &bytes, false) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            other => other,
        }
    });
    if let Err(error) = copied {
        // Keep the customizations visible in this session.
        file.read_from = legacy;
        file.migration_error = Some(error);
    }
    file
}

/// The older copy of the file `name` of `kind` that a first start copies to its
/// place: the one beside the executable, named `beside` there, if there is one,
/// and else the first that builds before the platform layer left in another
/// directory (see [`platform::legacy_user_dirs`]).
pub fn legacy_file(kind: UserDirectory, beside: Option<&str>, name: &str) -> Option<PathBuf> {
    let exists = |path: &PathBuf| matches!(path.try_exists(), Ok(true));
    beside.and_then(exe_adjacent).filter(exists).or_else(|| {
        platform::with_process(|env| platform::legacy_user_dirs(System::CURRENT, env, kind))
            .into_iter()
            .map(|directory| directory.join(name))
            .find(exists)
    })
}

/// [`config_file`] after an earlier build's copy of the file, if any, was
/// copied to it; a copy that fails leaves the path as it is.
pub fn migrated_config_file(name: &str) -> io::Result<PathBuf> {
    let path = config_file(name)?;
    Ok(migrate(
        path,
        legacy_file(UserDirectory::Config, None, name),
        JSON_LIMIT,
    )
    .path)
}

pub fn exe_adjacent(name: &str) -> Option<PathBuf> {
    platform::exe_dir().map(|dir| dir.join(name))
}

/// Largest settings, language, shortcut, or recent-file list that is read.
pub const JSON_LIMIT: u64 = 1024 * 1024;

pub use openpaintr_engine::files::{atomic_write_bytes, atomic_write_user_file};

pub fn ensure_parent_dir(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let bytes = openpaintr_engine::files::read_capped(path, JSON_LIMIT)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

/// Output options for [`write_json_atomic`].
#[derive(Clone, Copy, Debug)]
pub struct JsonWrite {
    pub pretty: bool,
    pub trailing_newline: bool,
    /// Overwrite an existing file; when false the write fails if it exists.
    pub replace: bool,
}

impl JsonWrite {
    /// Indented JSON that replaces any existing file.
    pub const PRETTY: Self = Self {
        pretty: true,
        trailing_newline: false,
        replace: true,
    };
    /// Single-line JSON that replaces any existing file.
    pub const COMPACT: Self = Self {
        pretty: false,
        ..Self::PRETTY
    };
}

pub fn write_json_atomic<T: Serialize>(
    path: &Path,
    value: &T,
    options: JsonWrite,
) -> io::Result<()> {
    ensure_parent_dir(path)?;
    let mut bytes = if options.pretty {
        serde_json::to_vec_pretty(value)
    } else {
        serde_json::to_vec(value)
    }
    .map_err(io::Error::other)?;
    if options.trailing_newline {
        bytes.push(b'\n');
    }
    atomic_write_bytes(path, &bytes, options.replace)
}

/// A temporary print file: kept alive by holding it, removed on drop.
pub(crate) struct PrintTempFile {
    file: tempfile::NamedTempFile,
}

impl PrintTempFile {
    #[allow(dead_code)] // Used by the macOS and Windows print backends.
    pub(crate) fn path(&self) -> &Path {
        self.file.path()
    }

    #[allow(dead_code)] // Used by the Linux print backend.
    pub(crate) fn as_file(&self) -> &fs::File {
        self.file.as_file()
    }

    #[allow(dead_code)] // Used by the Linux print backend.
    pub(crate) fn as_file_mut(&mut self) -> &mut fs::File {
        self.file.as_file_mut()
    }
}

/// Writes `bytes` to a temporary file with the given suffix. Anonymous
/// (no suffix) when `suffix` is empty.
pub(crate) fn write_print_temp_file(bytes: &[u8], suffix: &str) -> io::Result<PrintTempFile> {
    use std::io::Write as _;
    let mut builder = tempfile::Builder::new();
    if !suffix.is_empty() {
        builder.suffix(suffix);
    }
    let mut file = builder.tempfile()?;
    file.write_all(bytes)?;
    Ok(PrintTempFile { file })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_copies_old_files_once_and_keeps_them() -> io::Result<()> {
        use openpaintr_platform::testing::set_mode;

        let temp = tempfile::tempdir()?;
        let beside = temp.path().join("bin");
        fs::create_dir(&beside)?;
        let legacy = beside.join("old.json");
        fs::write(&legacy, "old")?;
        // The executable directory may be read-only.
        let read_only = set_mode(&beside, 0o500)?;
        let new = temp.path().join("config/openpaintr/new.json");

        let file = migrate(new.clone(), Some(legacy.clone()), 16);
        assert_eq!(file.read_from, new);
        assert!(file.migration_error.is_none());
        assert_eq!(fs::read_to_string(&new)?, "old");
        assert_eq!(fs::read_to_string(&legacy)?, "old");

        // An existing file is never replaced.
        fs::write(&new, "changed")?;
        migrate(new.clone(), Some(legacy.clone()), 16);
        assert_eq!(fs::read_to_string(&new)?, "changed");

        // Nothing to migrate.
        let absent = temp.path().join("absent.json");
        let file = migrate(absent.clone(), Some(beside.join("none")), 16);
        assert_eq!(file.read_from, absent);
        assert!(file.migration_error.is_none() && !absent.exists());

        // When the copy fails, the old file is still read.
        let blocked = beside.join("data/new.json");
        let mut failing = vec![migrate(absent.clone(), Some(legacy.clone()), 2)];
        if read_only {
            failing.push(migrate(blocked, Some(legacy.clone()), 16));
        }
        for file in failing {
            assert_eq!(file.read_from, legacy);
            assert!(file.migration_error.is_some());
        }
        assert!(!absent.exists());
        set_mode(&beside, 0o700)?;
        Ok(())
    }

    #[test]
    fn json_files_over_the_limit_are_rejected() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("data.json");
        let json = |size: u64| format!("\"{}\"", "a".repeat(size as usize - 2));
        fs::write(&path, json(JSON_LIMIT))?;
        assert!(read_json::<String>(&path).is_ok());
        fs::write(&path, json(JSON_LIMIT + 1))?;
        let error = read_json::<String>(&path).expect_err("oversized");
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        Ok(())
    }
}
