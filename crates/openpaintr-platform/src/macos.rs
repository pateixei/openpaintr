//! macOS: user files under `~/Library/Application Support`.

use std::path::PathBuf;

use crate::{Environment, System, UserDirectory};

/// The name of the program's directories.
const NAME: &str = "OpenPaintR";

fn application_support(env: &Environment<'_>) -> Option<PathBuf> {
    env.absolute(System::MacOs, "HOME")
        .map(|home| home.join("Library").join("Application Support"))
}

pub(crate) fn user_dir(env: &Environment<'_>, _kind: UserDirectory) -> Option<PathBuf> {
    application_support(env).map(|root| root.join(NAME))
}

/// The bundle's `Resources/translations`, `translations/` beside the
/// executable, then the user's, which `data` replaces when set.
pub(crate) fn translation_dirs(env: &Environment<'_>, data: Option<PathBuf>) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    if let Some(exe) = env.exe_dir() {
        // In `OpenPaintR.app`, the executable is in `Contents/MacOS`.
        if exe.ends_with("Contents/MacOS")
            && let Some(contents) = exe.parent()
        {
            directories.push(contents.join("Resources").join("translations"));
        }
        directories.push(exe.join("translations"));
    }
    let user = data.or_else(|| user_dir(env, UserDirectory::Config));
    directories.extend(user.map(|base| base.join("translations")));
    directories
}

/// `/Library/Application Support/OpenPaintR/Plugins`.
pub(crate) fn system_plugin_dirs() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/Library/Application Support")
            .join(NAME)
            .join("Plugins"),
    ]
}

/// `~/Library/Fonts`, `/Library/Fonts`, and `/System/Library/Fonts`.
pub(crate) fn font_dirs(env: &Environment<'_>) -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = env
        .absolute(System::MacOs, "HOME")
        .map(|home| home.join("Library").join("Fonts"))
        .into_iter()
        .collect();
    directories.extend(["/Library/Fonts", "/System/Library/Fonts"].map(PathBuf::from));
    directories
}
