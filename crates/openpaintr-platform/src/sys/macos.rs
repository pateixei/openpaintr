//! Calls into macOS.

use std::{
    fs::{self, OpenOptions},
    io,
    os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _},
    path::Path,
};

use crate::System;

pub(crate) const SYSTEM: System = System::MacOs;

/// Not read yet: the macOS item settles how, without `unsafe` code.
pub(crate) fn physical_memory() -> Option<u64> {
    None
}

pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    Some(fs::Permissions::from_mode(0o666))
}

pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}

pub(crate) fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    // `O_NONBLOCK` in macOS's `<fcntl.h>`.
    options.custom_flags(0x0004)
}

pub(crate) fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|variable| std::env::var(variable).ok().filter(|name| !name.is_empty()))
}

#[cfg(any(test, feature = "testing"))]
pub(crate) mod testing {
    use std::{fs, io, os::unix::fs::PermissionsExt as _, path::Path};

    pub(crate) fn make_fifo(path: &Path) -> io::Result<bool> {
        let status = std::process::Command::new("mkfifo").arg(path).status()?;
        Ok(status.success())
    }

    pub(crate) fn make_symlink(original: &Path, link: &Path) -> io::Result<bool> {
        std::os::unix::fs::symlink(original, link)?;
        Ok(true)
    }

    pub(crate) fn set_mode(path: &Path, mode: u32) -> io::Result<bool> {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        Ok(true)
    }

    pub(crate) fn endless_file() -> Option<&'static Path> {
        Some(Path::new("/dev/zero"))
    }

    pub(crate) fn peak_resident_kib() -> Option<u64> {
        None
    }

    pub(crate) fn cpu_name() -> Option<String> {
        None
    }

    pub(crate) fn cpu_governor() -> Option<String> {
        None
    }

    pub(crate) fn metadata_platform() -> Option<String> {
        Some(format!("{}-apple-darwin", std::env::consts::ARCH))
    }
}
