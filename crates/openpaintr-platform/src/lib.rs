//! Everything that differs between operating systems, in one place.
//!
//! The rest of the program asks these functions and never tests which system it
//! runs on. Answers that are only a matter of paths are plain functions of an
//! [`Environment`], in [`linux`], [`windows`], and [`macos`]; all three compile
//! on every system, so that tests anywhere check every system's answer. The
//! few calls into the running system are in `sys`, chosen once below.

#![forbid(unsafe_code)]

use std::{
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};

pub mod linux;
pub mod macos;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod windows;

#[cfg_attr(target_os = "linux", path = "sys/linux.rs")]
#[cfg_attr(target_os = "windows", path = "sys/windows.rs")]
#[cfg_attr(target_os = "macos", path = "sys/macos.rs")]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", target_os = "macos")),
    path = "sys/other.rs"
)]
mod sys;

/// The operating systems whose conventions the program follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Linux,
    Windows,
    MacOs,
}

impl System {
    /// The system the program was built for.
    pub const CURRENT: Self = sys::SYSTEM;

    /// Whether `path` is absolute by this system's rules, whichever system
    /// asks: `/home` on Linux and macOS, `C:\\Users` or `\\\\server` on Windows.
    pub fn is_absolute(self, path: &OsStr) -> bool {
        let text = path.to_string_lossy();
        let bytes = text.as_bytes();
        match self {
            Self::Linux | Self::MacOs => bytes.first() == Some(&b'/'),
            Self::Windows => {
                let separator = |byte: Option<&u8>| matches!(byte, Some(b'\\' | b'/'));
                let drive = bytes.len() >= 3
                    && bytes[0].is_ascii_alphabetic()
                    && bytes[1] == b':'
                    && separator(bytes.get(2));
                let share = separator(bytes.first()) && separator(bytes.get(1));
                drive || share
            }
        }
    }

    /// The paths of a list such as `PATH`, split by this system's separator
    /// (`:`, or `;` on Windows); empty entries are dropped.
    pub fn split_paths(self, list: &OsStr) -> Vec<PathBuf> {
        if self == Self::CURRENT {
            return std::env::split_paths(list)
                .filter(|part| !part.as_os_str().is_empty())
                .collect();
        }
        let separator = match self {
            Self::Linux | Self::MacOs => ':',
            Self::Windows => ';',
        };
        list.to_string_lossy()
            .split(separator)
            .filter(|part| !part.is_empty())
            .map(PathBuf::from)
            .collect()
    }
}

/// Environment variable that puts every user file in one directory.
pub const DATA_DIR_VARIABLE: &str = "OPENPAINTR_DATA_DIR";
/// A file with this name beside the executable selects portable mode.
pub const PORTABLE_MARKER: &str = "portable";
/// The data directory of portable mode, beside the executable.
pub const PORTABLE_DIRECTORY: &str = "data";

/// What the answers depend on: environment variables and the directory of the
/// executable. Tests pass their own.
#[derive(Clone, Copy)]
pub struct Environment<'a> {
    variable: &'a dyn Fn(&str) -> Option<OsString>,
    exe_dir: Option<&'a Path>,
}

impl<'a> Environment<'a> {
    pub fn new(variable: &'a dyn Fn(&str) -> Option<OsString>, exe_dir: Option<&'a Path>) -> Self {
        Self { variable, exe_dir }
    }

    pub fn variable(&self, name: &str) -> Option<OsString> {
        (self.variable)(name)
    }

    /// The variable as a path, if it is set to one that is absolute on
    /// `system`: relative values would depend on the working directory.
    pub fn absolute(&self, system: System, name: &str) -> Option<PathBuf> {
        self.variable(name)
            .filter(|value| system.is_absolute(value))
            .map(PathBuf::from)
    }

    pub fn exe_dir(&self) -> Option<&'a Path> {
        self.exe_dir
    }
}

/// The variable of the running process.
pub fn process_variable(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// The directory of the running executable.
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

/// Runs `f` with the environment of the running process.
pub fn with_process<T>(f: impl FnOnce(&Environment<'_>) -> T) -> T {
    let exe = exe_dir();
    f(&Environment::new(&process_variable, exe.as_deref()))
}

/// The kinds of user directories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserDirectory {
    /// Settings, shortcuts, palette, and language.
    Config,
    /// What the program records, such as recent files.
    State,
    /// Data the program keeps for the user, such as installed plugins.
    Data,
}

/// The directory that holds every user file, if one replaces the system's
/// locations: `OPENPAINTR_DATA_DIR`, or `data/` beside a portable executable.
pub fn data_dir(system: System, env: &Environment<'_>) -> Option<PathBuf> {
    env.absolute(system, DATA_DIR_VARIABLE).or_else(|| {
        env.exe_dir()
            .filter(|dir| dir.join(PORTABLE_MARKER).is_file())
            .map(|dir| dir.join(PORTABLE_DIRECTORY))
    })
}

/// Where user files of `kind` go on `system`: the data directory when set, the
/// system's location otherwise, and else the executable's directory.
pub fn user_dir(system: System, env: &Environment<'_>, kind: UserDirectory) -> io::Result<PathBuf> {
    // No fallback from the data directory: if it cannot be written, saving
    // reports it.
    if let Some(data) = data_dir(system, env) {
        return Ok(data);
    }
    let found = match system {
        System::Linux => linux::user_dir(env, kind),
        System::Windows => windows::user_dir(env, kind),
        System::MacOs => macos::user_dir(env, kind),
    };
    found
        .or_else(|| env.exe_dir().map(Path::to_path_buf))
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Where builds made before the platform layer kept the files of `kind` on
/// `system`, in order of preference and without the current directory. Only
/// the directories that differ from [`user_dir`] are listed, so a system whose
/// answer did not change has none.
pub fn legacy_user_dirs(
    system: System,
    env: &Environment<'_>,
    kind: UserDirectory,
) -> Vec<PathBuf> {
    let current = user_dir(system, env, kind).ok();
    let same = |path: &Path| {
        current.as_ref().is_some_and(|current| {
            let (a, b) = (current.to_string_lossy(), path.to_string_lossy());
            // Windows and macOS file systems ignore case.
            if system == System::Linux {
                a == b
            } else {
                a.to_lowercase() == b.to_lowercase()
            }
        })
    };
    let found = match system {
        System::Linux => Vec::new(),
        System::Windows => windows::legacy_user_dirs(env, kind),
        System::MacOs => macos::legacy_user_dirs(env, kind),
    };
    let mut kept: Vec<PathBuf> = Vec::new();
    for path in found {
        if !same(&path) && !kept.contains(&path) {
            kept.push(path);
        }
    }
    kept
}

/// Directories that may add or override translation catalogs, later ones
/// winning. The working directory is never searched.
pub fn translation_dirs(system: System, env: &Environment<'_>) -> Vec<PathBuf> {
    let data = data_dir(system, env);
    match system {
        System::Linux => linux::translation_dirs(env, data),
        System::Windows => windows::translation_dirs(env, data),
        System::MacOs => macos::translation_dirs(env, data),
    }
}

/// Directories that hold installed system-wide plugin packages, in search order
/// (earlier entries win). They are returned whether or not they exist on disk,
/// and do not include user or portable data directories.
pub fn system_plugin_dirs(system: System, env: &Environment<'_>) -> Vec<PathBuf> {
    match system {
        System::Linux => linux::system_plugin_dirs(env),
        System::Windows => windows::system_plugin_dirs(env),
        System::MacOs => macos::system_plugin_dirs(),
    }
}

/// Directories that hold installed fonts, in order of preference: the user's
/// first. They are returned whether or not they exist on disk.
pub fn font_dirs(system: System, env: &Environment<'_>) -> Vec<PathBuf> {
    match system {
        System::Linux => linux::font_dirs(env),
        System::Windows => windows::font_dirs(env),
        System::MacOs => macos::font_dirs(env),
    }
}

/// The physical memory in bytes, if the system reports it.
pub fn physical_memory() -> Option<u64> {
    sys::physical_memory()
}

/// The permissions that a newly created file asks for, which the user's
/// settings then restrict; `None` keeps the system's default.
pub fn new_file_permissions() -> Option<fs::Permissions> {
    sys::new_file_permissions()
}

/// Synchronizes a directory after an atomic file replacement.
pub fn sync_dir(path: &Path) -> io::Result<()> {
    sys::sync_dir(path)
}

/// Makes `options` open without blocking where the system can, so that opening
/// a FIFO returns at once and the caller can check the file's type.
pub fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    sys::open_without_blocking(options)
}

/// The preferred system locale tag or POSIX locale identifier, if set.
pub fn system_locale() -> Option<String> {
    sys::system_locale()
}

/// Resolves the preferred locale from `LC_ALL`, `LC_MESSAGES`, and `LANG`,
/// ignoring empty values and falling back to the OS locale query.
pub(crate) fn resolve_locale(
    mut env_var: impl FnMut(&str) -> Option<String>,
    fallback: impl FnOnce() -> Option<String>,
) -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|variable| env_var(variable).filter(|name| !name.is_empty()))
        .or_else(|| fallback().filter(|name| !name.is_empty()))
}

#[cfg(test)]
mod tests;
