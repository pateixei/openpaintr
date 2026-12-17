//! Linux, following the XDG base directory specification.

use std::path::PathBuf;

use crate::{Environment, System, UserDirectory};

/// The name of the program's directories.
const NAME: &str = "openpaintr";

pub(crate) fn user_dir(env: &Environment<'_>, kind: UserDirectory) -> Option<PathBuf> {
    let (variable, below_home) = match kind {
        UserDirectory::Config => ("XDG_CONFIG_HOME", ".config"),
        UserDirectory::State => ("XDG_STATE_HOME", ".local/state"),
        UserDirectory::Data => ("XDG_DATA_HOME", ".local/share"),
    };
    env.absolute(System::Linux, variable)
        .or_else(|| {
            env.absolute(System::Linux, "HOME")
                .map(|home| home.join(below_home))
        })
        .map(|root| root.join(NAME))
}

fn xdg_data_dirs(env: &Environment<'_>) -> Vec<PathBuf> {
    let mut system: Vec<PathBuf> = env.variable("XDG_DATA_DIRS").map_or_else(Vec::new, |list| {
        System::Linux
            .split_paths(&list)
            .into_iter()
            .filter(|path| System::Linux.is_absolute(path.as_os_str()))
            .collect()
    });
    if system.is_empty() {
        system = ["/usr/local/share", "/usr/share"].map(PathBuf::from).into();
    }
    system
}

/// The system data directories, the executable's `translations/`, then the
/// user's data directory, which `data` replaces when set.
pub(crate) fn translation_dirs(env: &Environment<'_>, data: Option<PathBuf>) -> Vec<PathBuf> {
    // XDG lists the most important directory first.
    let mut directories: Vec<_> = xdg_data_dirs(env)
        .into_iter()
        .rev()
        .map(|base| base.join(NAME).join("translations"))
        .collect();
    directories.extend(env.exe_dir().map(|dir| dir.join("translations")));
    let user = data.or_else(|| user_dir(env, UserDirectory::Data));
    directories.extend(user.map(|base| base.join("translations")));
    directories
}

/// `<dir>/openpaintr/plugins` for each entry of `XDG_DATA_DIRS` (default
/// `/usr/local/share:/usr/share`), followed by `/usr/share/openpaintr/plugins`
/// if not already listed. Earlier entries win.
pub(crate) fn system_plugin_dirs(env: &Environment<'_>) -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = xdg_data_dirs(env)
        .into_iter()
        .map(|base| base.join(NAME).join("plugins"))
        .collect();
    let fallback = PathBuf::from("/usr/share").join(NAME).join("plugins");
    if !directories.iter().any(|dir| dir == &fallback) {
        directories.push(fallback);
    }
    directories
}

/// `~/.fonts`, `fonts/` in the user's data directory, and in each entry of
/// `XDG_DATA_DIRS`. Earlier entries win when two files hold the same face.
pub(crate) fn font_dirs(env: &Environment<'_>) -> Vec<PathBuf> {
    let home = env.absolute(System::Linux, "HOME");
    let data_home = env
        .absolute(System::Linux, "XDG_DATA_HOME")
        .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
    let mut directories: Vec<PathBuf> = home.map(|home| home.join(".fonts")).into_iter().collect();
    directories.extend(data_home.map(|base| base.join("fonts")));
    directories.extend(
        xdg_data_dirs(env)
            .into_iter()
            .map(|base| base.join("fonts")),
    );
    directories
}

/// The physical memory in bytes, from the `MemTotal` line of `/proc/meminfo`.
pub fn mem_total(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|kib| kib.parse::<u64>().ok())
        .map(|kib| kib.saturating_mul(1024))
}
