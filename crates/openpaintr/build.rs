//! Gives the Windows executables their icon and version information, which
//! Explorer, the taskbar, and the file's properties show. Other systems take
//! the icon from their package, so this does nothing there.

#![forbid(unsafe_code)]

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/openpaintr.ico");
    // The target's system, not the one that builds: a build script runs on the
    // host. Approved exception to rule A6.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../../packaging/windows/openpaintr.ico")
        .set("ProductName", "OpenPaintR")
        .set("FileDescription", "OpenPaintR image editor")
        .set("LegalCopyright", "OpenPaintR contributors");
    // Without a resource compiler, as when building for Windows from another
    // system without one, the program is built without its icon.
    if let Err(error) = resource.compile() {
        println!("cargo:warning=the Windows icon was not embedded: {error}");
    }
}
