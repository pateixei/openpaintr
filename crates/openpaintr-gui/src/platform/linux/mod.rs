//! Linux: Wayland or X11, a Wayland clipboard reader, copied files, and file
//! dialogs that match extensions case by case.

use std::{fs, io, path::Path};

use openpaintr_core::Pixel;

use crate::selection::Point;

mod clipboard;
mod files;
mod print;

/// Printing uses the desktop Print portal on Linux.
pub(crate) const fn printing_available() -> bool {
    true
}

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
    let explicit = explicit_backend_env();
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

fn explicit_backend_env() -> Option<String> {
    std::env::var("OPENPAINTR_BACKEND")
        .ok()
        .or_else(|| std::env::var("OPENPAINT_BACKEND").ok())
        .or_else(|| std::env::var("WINIT_UNIX_BACKEND").ok())
}

/// Whether the program runs under WSL, whose graphics go through a translation
/// layer of their own.
fn is_wsl() -> bool {
    std::env::var_os("WSL_INTEROP").is_some()
        || std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::env::var_os("WSL2_GUI_APPS_ENABLED").is_some()
}

/// Whether `winit` is expected to connect to Wayland rather than X11.
fn uses_wayland(
    explicit_backend: Option<&str>,
    is_wsl: bool,
    has_x11_display: bool,
    has_wayland_display: bool,
) -> bool {
    match backend_choice(explicit_backend, is_wsl, has_x11_display) {
        Some(true) => false,
        Some(false) => true,
        None => has_wayland_display,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DrmCard {
    vendor: Option<u32>,
    driver: String,
}

fn read_drm_cards(root: &Path) -> Option<Vec<DrmCard>> {
    let entries = fs::read_dir(root).ok()?;
    let mut cards = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let is_card = name
            .strip_prefix("card")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
        if !is_card {
            continue;
        }
        let path = entry.path();
        let Ok(driver_link) = fs::read_link(path.join("device/driver")) else {
            continue;
        };
        let Some(driver) = driver_link
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        let vendor = openpaintr_engine::files::read_capped(&path.join("device/vendor"), 64)
            .ok()
            .and_then(|bytes| {
                let raw = std::str::from_utf8(&bytes).ok()?;
                let trimmed = raw.trim();
                let hex = trimmed
                    .strip_prefix("0x")
                    .or_else(|| trimmed.strip_prefix("0X"))?;
                u32::from_str_radix(hex, 16).ok()
            });
        cards.push(DrmCard { vendor, driver });
    }
    Some(cards)
}

/// Whether *Automatic* should prefer OpenGL over Vulkan on a Wayland session
/// given the DRM hardware cards exposed under `/sys/class/drm`.
///
/// Inspecting sysfs avoids initializing Vulkan (and waking sleeping discrete
/// GPUs on hybrid laptops) while keeping Vulkan default only on single-GPU
/// proprietary NVIDIA desktops (`nvidia`, vendor `0x10de`).
fn wayland_drm_prefers_opengl(cards: &[DrmCard]) -> bool {
    let hw_cards: Vec<&DrmCard> = cards
        .iter()
        .filter(|card| {
            !matches!(
                card.driver.to_ascii_lowercase().as_str(),
                "simpledrm" | "vkms" | "evdi" | "udl"
            )
        })
        .collect();
    !matches!(
        hw_cards.as_slice(),
        [only]
            if only.driver.eq_ignore_ascii_case("nvidia")
                && only.vendor.is_none_or(|v| v == 0x10de)
    )
}

/// Whether *Automatic* starts with OpenGL rather than the native renderer:
/// under WSL, where WSLg's OpenGL is the better-tested path, or on Linux
/// Wayland sessions except single-GPU proprietary NVIDIA desktops.
pub(crate) fn prefers_opengl() -> bool {
    let is_wsl = is_wsl();
    if is_wsl {
        return true;
    }
    let explicit = explicit_backend_env();
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    if !uses_wayland(explicit.as_deref(), is_wsl, has_x11, has_wayland) {
        return false;
    }
    read_drm_cards(Path::new("/sys/class/drm"))
        .is_none_or(|cards| wayland_drm_prefers_opengl(&cards))
}

/// The graphics interface of the native renderer: Vulkan, which Mesa and
/// NVIDIA's driver provide. `WGPU_BACKEND` overrides it, to diagnose a driver.
pub(crate) use print::print_document;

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

    #[test]
    fn wayland_detection_respects_explicit_backend_and_wsl() {
        assert!(uses_wayland(None, false, true, true));
        assert!(!uses_wayland(None, false, true, false));
        assert!(!uses_wayland(Some("x11"), false, true, true));
        assert!(uses_wayland(Some("wayland"), false, true, false));
        assert!(!uses_wayland(None, true, true, true));
        assert!(uses_wayland(Some("wayland"), true, true, true));
    }

    #[test]
    fn wayland_drm_probe_keeps_single_proprietary_gpu_and_prefers_opengl_for_mesa_or_hybrid() {
        let card = |vendor: Option<u32>, driver: &str| DrmCard {
            vendor,
            driver: driver.into(),
        };
        let nvidia = card(Some(0x10de), "nvidia");
        let simpledrm = card(None, "simpledrm");
        let intel = card(Some(0x8086), "i915");
        let intel_xe = card(Some(0x8086), "xe");
        let amd = card(Some(0x1002), "amdgpu");
        let nouveau = card(Some(0x10de), "nouveau");

        // Single desktop NVIDIA keeps Vulkan default on Wayland (even alongside simpledrm).
        assert!(!wayland_drm_prefers_opengl(std::slice::from_ref(&nvidia)));
        assert!(!wayland_drm_prefers_opengl(&[nvidia.clone(), simpledrm]));
        // Mesa drivers (Intel, AMD, Nouveau) prefer OpenGL on Wayland.
        assert!(wayland_drm_prefers_opengl(std::slice::from_ref(&intel)));
        assert!(wayland_drm_prefers_opengl(&[intel_xe]));
        assert!(wayland_drm_prefers_opengl(std::slice::from_ref(&amd)));
        assert!(wayland_drm_prefers_opengl(&[nouveau]));
        // Hybrid integrated + discrete laptops prefer OpenGL on Wayland.
        assert!(wayland_drm_prefers_opengl(&[intel, nvidia.clone()]));
        assert!(wayland_drm_prefers_opengl(&[amd, nvidia]));
        // Empty DRM card list prefers OpenGL on Wayland.
        assert!(wayland_drm_prefers_opengl(&[]));
    }
}
