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

pub(crate) const FONT_FILES: &[(&str, &str, &str)] = &[
    // Debian / Ubuntu
    (
        "DejaVu Sans",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ),
    (
        "DejaVu Serif",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
    ),
    (
        "Liberation Sans",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    ),
    (
        "Ubuntu",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf",
    ),
    // Fedora / RHEL
    (
        "DejaVu Sans",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
    ),
    (
        "DejaVu Serif",
        "/usr/share/fonts/dejavu-serif-fonts/DejaVuSerif.ttf",
        "/usr/share/fonts/dejavu-serif-fonts/DejaVuSerif-Bold.ttf",
    ),
    (
        "Liberation Sans",
        "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Bold.ttf",
    ),
    // openSUSE
    (
        "DejaVu Sans",
        "/usr/share/fonts/truetype/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/DejaVuSans-Bold.ttf",
    ),
    (
        "DejaVu Serif",
        "/usr/share/fonts/truetype/DejaVuSerif.ttf",
        "/usr/share/fonts/truetype/DejaVuSerif-Bold.ttf",
    ),
    (
        "Liberation Sans",
        "/usr/share/fonts/truetype/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/LiberationSans-Bold.ttf",
    ),
    // Arch Linux
    (
        "DejaVu Sans",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    ),
    (
        "DejaVu Serif",
        "/usr/share/fonts/TTF/DejaVuSerif.ttf",
        "/usr/share/fonts/TTF/DejaVuSerif-Bold.ttf",
    ),
    (
        "Liberation Sans",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
    ),
];

/// The physical memory in bytes, from the `MemTotal` line of `/proc/meminfo`.
pub fn mem_total(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|kib| kib.parse::<u64>().ok())
        .map(|kib| kib.saturating_mul(1024))
}
