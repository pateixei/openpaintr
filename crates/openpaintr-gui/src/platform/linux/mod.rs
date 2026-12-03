//! Linux: Wayland or X11, a Wayland clipboard reader, copied files, and file
//! dialogs that match extensions case by case.

use std::io;

use openpaintr_core::Pixel;

use crate::selection::Point;

mod clipboard;
mod files;

/// Largest image taken from the clipboard or from a copied file.
const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

/// Reads what other programs copy on Wayland, where `arboard` cannot without
/// focus, and copied image files.
pub(crate) struct SystemClipboard {
    wayland: Option<clipboard::Clipboard>,
}

impl SystemClipboard {
    pub(crate) fn new() -> Self {
        Self { wayland: None }
    }

    pub(crate) fn attach_window(&mut self, window: &eframe::CreationContext<'_>) {
        self.wayland = clipboard::Clipboard::new(window);
    }

    /// Keeps up with the system clipboard; called on every frame.
    pub(crate) fn poll(&mut self) {
        if let Some(wayland) = &mut self.wayland {
            wayland.dispatch();
        }
    }

    /// Forgets what was offered before this program put something.
    pub(crate) fn supersede_selection(&mut self) {
        if let Some(wayland) = &mut self.wayland {
            wayland.supersede_selection();
        }
    }

    pub(crate) fn get_image(&mut self) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        match &mut self.wayland {
            Some(wayland) => wayland.get_image(),
            None => Ok(None),
        }
    }

    /// The image file that a file manager copied, when the clipboard holds no
    /// image itself.
    pub(crate) fn image_from_files(
        &mut self,
        system: &mut arboard::Clipboard,
    ) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        if let Ok(paths) = system.get().file_list()
            && let [path] = paths.as_slice()
        {
            return files::read_image(path);
        }
        Ok(None)
    }
}

/// Names the window after the desktop entry's `StartupWMClass`, so that GNOME
/// matches the two for the icon and for pinning to the dash. Chooses X11 or
/// Wayland when the environment asks for one, and X11 under WSLg, whose
/// Wayland compositor misplaces the window's decorations when it is maximized
/// or made fullscreen.
pub(crate) fn configure_event_loop(options: &mut eframe::NativeOptions) {
    options.viewport = std::mem::take(&mut options.viewport).with_app_id("openpaintr");
    use winit::platform::{
        wayland::EventLoopBuilderExtWayland as _, x11::EventLoopBuilderExtX11 as _,
    };
    let explicit = std::env::var("OPENPAINTR_BACKEND")
        .ok()
        .or_else(|| std::env::var("OPENPAINT_BACKEND").ok())
        .or_else(|| std::env::var("RUSTPDN_BACKEND").ok())
        .or_else(|| std::env::var("WINIT_UNIX_BACKEND").ok());
    let is_wsl = is_wsl();
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if let Some(use_x11) = backend_choice(explicit.as_deref(), is_wsl, has_x11) {
        options.event_loop_builder = Some(Box::new(move |builder| {
            if use_x11 {
                builder.with_x11();
            } else {
                builder.with_wayland();
            }
        }));
    }
}

/// Whether the program runs under WSL, whose graphics go through a translation
/// layer of their own.
fn is_wsl() -> bool {
    std::env::var_os("WSL_INTEROP").is_some()
        || std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::env::var_os("WSL2_GUI_APPS_ENABLED").is_some()
}

/// Whether *Automatic* starts with OpenGL rather than the native renderer:
/// under WSL, where WSLg's OpenGL is the better-tested path.
pub(crate) fn prefers_opengl() -> bool {
    is_wsl()
}

/// The graphics interface of the native renderer: Vulkan, which Mesa and
/// NVIDIA's driver provide. `WGPU_BACKEND` overrides it, to diagnose a driver.
pub(crate) fn graphics_instance() -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor {
        backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::VULKAN),
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        backend_options: wgpu::BackendOptions::from_env_or_default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
    }
}

/// `Some(true)` for X11, `Some(false)` for Wayland, `None` to let the toolkit
/// choose.
fn backend_choice(
    explicit_backend: Option<&str>,
    is_wsl: bool,
    has_x11_display: bool,
) -> Option<bool> {
    match explicit_backend.map(str::trim) {
        Some(backend) if backend.eq_ignore_ascii_case("x11") => Some(true),
        Some(backend) if backend.eq_ignore_ascii_case("wayland") => Some(false),
        _ if is_wsl && has_x11_display => Some(true),
        _ => None,
    }
}

/// The desktop portal and GTK match patterns case by case, so each letter
/// stands for both cases: `PHOTO.JPG` is listed with the `jpg` files.
pub(crate) fn dialog_pattern(extension: &str) -> String {
    extension
        .chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                c.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_renderer_uses_vulkan() {
        if std::env::var_os("WGPU_BACKEND").is_none() {
            assert_eq!(graphics_instance().backends, wgpu::Backends::VULKAN);
        }
    }

    #[test]
    fn wslg_prefers_x11() {
        assert_eq!(backend_choice(None, true, true), Some(true));
        assert_eq!(backend_choice(None, true, false), None);
        assert_eq!(backend_choice(Some("wayland"), true, true), Some(false));
        assert_eq!(backend_choice(Some("x11"), false, false), Some(true));
        assert_eq!(backend_choice(None, false, true), None);
    }

    #[test]
    fn file_dialogs_list_extensions_in_either_case() {
        assert_eq!(
            ["jpg", "JPEG", "mp4"].map(dialog_pattern),
            ["[jJ][pP][gG]", "[jJ][pP][eE][gG]", "[mM][pP]4"]
        );
    }
}
