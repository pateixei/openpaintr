use std::{
    fmt, fs,
    io::{self, Read},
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
    let copied = read_capped(&legacy, limit).and_then(|bytes| {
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

pub fn exe_adjacent(name: &str) -> Option<PathBuf> {
    platform::exe_dir().map(|dir| dir.join(name))
}

/// Opens a file for reading without blocking, even when the path is a FIFO.
/// Callers check the open file's type before reading it.
pub fn open_nonblocking(path: &Path) -> io::Result<fs::File> {
    platform::open_without_blocking(fs::OpenOptions::new().read(true)).open(path)
}

/// Largest settings, language, shortcut, or recent-file list that is read.
pub const JSON_LIMIT: u64 = 1024 * 1024;

/// A rejected read, translated only when displayed: catalogs are themselves
/// loaded through [`read_capped`], before any translation is available.
#[derive(Debug)]
struct Rejected(&'static str);

impl fmt::Display for Rejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(super::i18n::text(self.0))
    }
}

impl std::error::Error for Rejected {}

/// Reads a regular file of at most `max` bytes.
pub fn read_capped(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = open_nonblocking(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            Rejected("error.not-a-regular-file"),
        ));
    }
    let mut bytes = Vec::new();
    // Read one byte past the cap: the file can grow after it is opened.
    file.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            Rejected("error.file-too-large"),
        ));
    }
    Ok(bytes)
}

pub use openpaintr_engine::files::{atomic_write_bytes, atomic_write_user_file};

pub fn ensure_parent_dir(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let bytes = read_capped(path, JSON_LIMIT)?;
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
    fn reads_are_capped_and_limited_to_regular_files() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("data");
        fs::write(&path, [b'a'; 8])?;
        assert_eq!(read_capped(&path, 8)?, [b'a'; 8]);
        let error = read_capped(&path, 7).expect_err("oversized");
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        assert_eq!(error.to_string(), "The file is too large.");

        let pipe = temp.path().join("pipe");
        let mut unreadable = vec![temp.path()];
        if openpaintr_platform::testing::make_fifo(&pipe)? {
            unreadable.push(&pipe);
        }
        // A device that never ends must not be read either.
        unreadable.extend(openpaintr_platform::testing::endless_file());
        for path in unreadable {
            let error = read_capped(path, 8).expect_err("not a regular file");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path:?}");
            assert_eq!(error.to_string(), "The path is not a regular file.");
        }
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
