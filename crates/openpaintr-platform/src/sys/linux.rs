//! Calls into Linux.

use std::{
    fs::{self, OpenOptions},
    io::{self, Read as _},
    os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _},
    path::Path,
};

use crate::System;

pub(crate) const SYSTEM: System = System::Linux;

/// More than `/proc/meminfo` ever holds.
const MEMINFO_LIMIT: u64 = 64 * 1024;

pub(crate) fn physical_memory() -> Option<u64> {
    let mut text = String::new();
    fs::File::open("/proc/meminfo")
        .ok()?
        .take(MEMINFO_LIMIT)
        .read_to_string(&mut text)
        .ok()?;
    crate::linux::mem_total(&text)
}

pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    Some(fs::Permissions::from_mode(0o666))
}

pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}

pub(crate) fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    // `O_NONBLOCK` on x86-64 and AArch64.
    options.custom_flags(0o4000)
}

pub(crate) fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|variable| std::env::var(variable).ok().filter(|name| !name.is_empty()))
}

#[cfg(any(test, feature = "testing"))]
pub(crate) mod testing {
    use std::{
        fs,
        io::{self, Read as _},
        os::unix::fs::PermissionsExt as _,
        path::Path,
    };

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
        let status = read_small("/proc/self/status")?;
        let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
        line.split_whitespace().nth(1)?.parse().ok()
    }

    pub(crate) fn cpu_name() -> Option<String> {
        read_small("/proc/cpuinfo")?
            .lines()
            .find_map(|line| line.strip_prefix("model name"))
            .map(|value| value.trim_start_matches([' ', '\t', ':']).to_owned())
    }

    pub(crate) fn cpu_governor() -> Option<String> {
        read_small("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
            .map(|text| text.trim().to_owned())
    }

    pub(crate) fn metadata_platform() -> Option<String> {
        Some(format!("{}-unknown-linux-gnu", std::env::consts::ARCH))
    }

    /// A system file of at most 1 MiB, as text.
    fn read_small(path: &str) -> Option<String> {
        let mut text = String::new();
        fs::File::open(path)
            .ok()?
            .take(1024 * 1024)
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    }
}
