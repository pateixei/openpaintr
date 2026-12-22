//! Calls into Windows.

use std::{
    fs::{self, OpenOptions},
    io,
    path::Path,
};

use crate::System;

pub(crate) const SYSTEM: System = System::Windows;

/// The installed physical memory, as Windows reports it.
pub(crate) fn physical_memory() -> Option<u64> {
    use sysinfo::{MemoryRefreshKind, RefreshKind, System};

    let system = System::new_with_specifics(
        RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
    )
    .ok()?;
    Some(system.total_memory()).filter(|bytes| *bytes > 0)
}

/// New files inherit the folder's permissions.
pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    None
}

pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    let _ = path;
    Ok(())
}

/// Windows has no FIFOs among files, and opening a file does not block.
pub(crate) fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

pub(crate) fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|variable| std::env::var(variable).ok().filter(|name| !name.is_empty()))
}

#[cfg(any(test, feature = "testing"))]
pub(crate) mod testing {
    use std::{io, path::Path};

    pub(crate) fn make_fifo(_path: &Path) -> io::Result<bool> {
        Ok(false)
    }

    pub(crate) fn make_symlink(_original: &Path, _link: &Path) -> io::Result<bool> {
        Ok(false)
    }

    pub(crate) fn set_mode(_path: &Path, _mode: u32) -> io::Result<bool> {
        Ok(false)
    }

    pub(crate) fn endless_file() -> Option<&'static Path> {
        None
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
        #[cfg(target_env = "gnu")]
        let env = "gnu";
        #[cfg(not(target_env = "gnu"))]
        let env = "msvc";
        Some(format!("{}-pc-windows-{env}", std::env::consts::ARCH))
    }
}
