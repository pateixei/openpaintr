//! Systems the program does not follow yet: Linux's conventions, and nothing
//! read from the system.

use std::{
    fs::{self, OpenOptions},
    io,
    path::Path,
};

use crate::System;

pub(crate) const SYSTEM: System = System::Linux;

pub(crate) fn physical_memory() -> Option<u64> {
    None
}

pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    None
}

pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}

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
        None
    }
}
