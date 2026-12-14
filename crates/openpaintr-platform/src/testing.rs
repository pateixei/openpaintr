//! Helpers for tests of behavior that only some systems have. Each says whether
//! it could do its work, so that a test can skip what the system lacks. The
//! system's own version is in `sys`.

use std::{io, path::Path};

use crate::sys::testing as system;

/// Creates a FIFO at `path`; `false` where the system has none.
pub fn make_fifo(path: &Path) -> io::Result<bool> {
    system::make_fifo(path)
}

/// Creates a symbolic link at `link` pointing to `original`; `false` where
/// the system does not create unprivileged symlinks.
pub fn make_symlink(original: &Path, link: &Path) -> io::Result<bool> {
    system::make_symlink(original, link)
}

/// Sets the Unix permission bits of `path`; `false` where there are none.
pub fn set_mode(path: &Path, mode: u32) -> io::Result<bool> {
    system::set_mode(path, mode)
}

/// A file that never ends, such as `/dev/zero`, if the system has one.
pub fn endless_file() -> Option<&'static Path> {
    system::endless_file()
}

/// The peak resident memory of this process in KiB, where the system reports
/// it.
pub fn peak_resident_kib() -> Option<u64> {
    system::peak_resident_kib()
}

/// The processor's model name, for benchmark records.
pub fn cpu_name() -> Option<String> {
    system::cpu_name()
}

/// The first processor's frequency governor, for benchmark records.
pub fn cpu_governor() -> Option<String> {
    system::cpu_governor()
}

/// The platform that `cargo metadata` may be limited to, so that only what the
/// build downloaded is needed; `None` to list every platform.
pub fn metadata_platform() -> Option<String> {
    system::metadata_platform()
}
