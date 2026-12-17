//! Windows: settings roam with the user's profile and state/data stay local.

use std::path::PathBuf;

use crate::{Environment, System, UserDirectory};

/// The name of the program's directories.
const NAME: &str = "OpenPaintR";

pub(crate) fn user_dir(env: &Environment<'_>, kind: UserDirectory) -> Option<PathBuf> {
    let (variable, below_profile) = match kind {
        UserDirectory::Config => ("APPDATA", ["AppData", "Roaming"]),
        UserDirectory::State | UserDirectory::Data => ("LOCALAPPDATA", ["AppData", "Local"]),
    };
    env.absolute(System::Windows, variable)
        .or_else(|| {
            env.absolute(System::Windows, "USERPROFILE").map(|profile| {
                below_profile
                    .iter()
                    .fold(profile, |path, part| path.join(part))
            })
        })
        .map(|root| root.join(NAME))
}

/// Where earlier builds from source kept every file: `XDG_CONFIG_HOME`,
/// `XDG_STATE_HOME`, or `XDG_DATA_HOME` when set, and `%APPDATA%\openpaintr`.
pub(crate) fn legacy_user_dirs(env: &Environment<'_>, kind: UserDirectory) -> Vec<PathBuf> {
    let variable = match kind {
        UserDirectory::Config => "XDG_CONFIG_HOME",
        UserDirectory::State => "XDG_STATE_HOME",
        UserDirectory::Data => "XDG_DATA_HOME",
    };
    let roaming = env.absolute(System::Windows, "APPDATA").or_else(|| {
        env.absolute(System::Windows, "USERPROFILE")
            .map(|profile| profile.join("AppData").join("Roaming"))
    });
    env.absolute(System::Windows, variable)
        .into_iter()
        .chain(roaming)
        .map(|root| root.join("openpaintr"))
        .collect()
}

/// `translations\` beside the executable, then the user's, which `data`
/// replaces when set.
pub(crate) fn translation_dirs(env: &Environment<'_>, data: Option<PathBuf>) -> Vec<PathBuf> {
    let mut directories: Vec<_> = env
        .exe_dir()
        .map(|dir| dir.join("translations"))
        .into_iter()
        .collect();
    let user = data.or_else(|| user_dir(env, UserDirectory::Config));
    directories.extend(user.map(|base| base.join("translations")));
    directories
}

/// `%ProgramData%\OpenPaintR\plugins`, falling back to
/// `C:\ProgramData\OpenPaintR\plugins` when `ProgramData` is unset or relative.
pub(crate) fn system_plugin_dirs(env: &Environment<'_>) -> Vec<PathBuf> {
    let base = env
        .absolute(System::Windows, "ProgramData")
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    vec![base.join(NAME).join("plugins")]
}

/// The per-user `%LOCALAPPDATA%\Microsoft\Windows\Fonts` and `%WINDIR%\Fonts`
/// (`C:\Windows` when `WINDIR` is unset or relative).
pub(crate) fn font_dirs(env: &Environment<'_>) -> Vec<PathBuf> {
    let windows = env
        .absolute(System::Windows, "WINDIR")
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let mut directories: Vec<PathBuf> = env
        .absolute(System::Windows, "LOCALAPPDATA")
        .map(|local| local.join("Microsoft").join("Windows").join("Fonts"))
        .into_iter()
        .collect();
    directories.push(windows.join("Fonts"));
    directories
}
