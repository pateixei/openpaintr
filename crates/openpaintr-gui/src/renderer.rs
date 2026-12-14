//! Which renderer draws the interface: eframe's `wgpu` renderer on the
//! system's native graphics interface (Vulkan, Direct3D 12, or Metal), or
//! OpenGL through `glow` when the person chooses it or the native renderer
//! cannot start.

use std::{cell::RefCell, io, rc::Rc, sync::Arc};

use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use serde::{Deserialize, Serialize};

use super::platform;

/// The renderer chosen in Preferences; it takes effect on the next start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RendererChoice {
    /// The native renderer, or OpenGL when it cannot start.
    #[default]
    #[serde(rename = "automatic")]
    Automatic,
    /// The native renderer; OpenGL still takes over when it cannot start, so
    /// that the program opens and the choice can be changed.
    #[serde(rename = "native")]
    Native,
    #[serde(rename = "opengl")]
    OpenGl,
}

impl RendererChoice {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Native, Self::OpenGl];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Automatic => "renderer-automatic",
            Self::Native => "renderer-native",
            Self::OpenGl => "renderer-opengl",
        }
    }

    /// The renderers to try, in order, until one starts. `prefers_opengl` is
    /// the platform's answer for *Automatic*.
    pub fn attempts(self, prefers_opengl: bool) -> &'static [eframe::Renderer] {
        use eframe::Renderer::{Glow, Wgpu};
        match self {
            Self::Automatic if prefers_opengl => &[Glow, Wgpu],
            Self::Automatic | Self::Native => &[Wgpu, Glow],
            Self::OpenGl => &[Glow],
        }
    }

    /// The choice that `OPENPAINTR_RENDERER` makes in place of the saved one,
    /// to diagnose a driver: `wgpu` or `native`, `glow` or `opengl`, or
    /// `automatic`.
    pub fn from_override(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "automatic" | "auto" => Some(Self::Automatic),
            "wgpu" | "native" => Some(Self::Native),
            "glow" | "opengl" | "gl" => Some(Self::OpenGl),
            _ => None,
        }
    }
}

/// The variable that overrides the saved choice for one run.
pub const OVERRIDE_VARIABLE: &str = "OPENPAINTR_RENDERER";

/// A renderer that could not start, and why.
pub type Failure = (eframe::Renderer, String);

/// Runs eframe until its window closes, trying the renderers that `saved`, or
/// `OPENPAINTR_RENDERER` in its place, names, in order. A renderer that fails
/// before `start` has run is followed by the next, and `start` learns why;
/// eframe's event loop can be run again for it. `options` gives the window's
/// options for each attempt.
pub fn run_native<'app>(
    app_name: &str,
    saved: RendererChoice,
    options: impl Fn() -> eframe::NativeOptions,
    start: impl FnOnce(&eframe::CreationContext<'_>, Option<Failure>) -> Box<dyn eframe::App> + 'app,
) -> io::Result<()> {
    let choice = std::env::var(OVERRIDE_VARIABLE)
        .ok()
        .and_then(|value| RendererChoice::from_override(&value))
        .unwrap_or(saved);
    let prefers_opengl = choice == RendererChoice::Automatic && platform::prefers_opengl();
    let attempts = choice.attempts(prefers_opengl);
    // Taken by the first renderer that starts the editor.
    let pending = Rc::new(RefCell::new(Some(start)));
    let mut failure: Option<Failure> = None;
    for (index, &renderer) in attempts.iter().enumerate() {
        let mut attempt = options();
        configure(&mut attempt, renderer);
        let taken = Rc::clone(&pending);
        let earlier = failure.take();
        let result = eframe::run_native(
            app_name,
            attempt,
            Box::new(move |creation| {
                let start = taken
                    .borrow_mut()
                    .take()
                    .ok_or("the editor was already started")?;
                Ok(start(creation, earlier))
            }),
        );
        match result {
            Ok(()) => return Ok(()),
            Err(error)
                if retry_after_failure(pending.borrow().is_none(), attempts.len() - index - 1) =>
            {
                eprintln!("{app_name}: the {renderer} renderer could not start: {error}");
                failure = Some((renderer, error.to_string()));
            }
            Err(error) => return Err(io::Error::other(error.to_string())),
        }
    }
    Ok(())
}

/// Sets `options` to start with `renderer`.
pub fn configure(options: &mut eframe::NativeOptions, renderer: eframe::Renderer) {
    options.renderer = renderer;
    options.wgpu_options = WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(WgpuSetupCreateNew {
            instance_descriptor: platform::graphics_instance(),
            device_descriptor: Arc::new(device_descriptor),
            ..WgpuSetupCreateNew::default()
        }),
        ..WgpuConfiguration::default()
    };
}

/// What eframe asks for, except that textures may be as large as the device
/// allows, as with OpenGL: the largest image the program opens is the largest
/// texture.
fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor {
        label: Some("OpenPaintR interface"),
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
            ..wgpu::Limits::default()
        },
        ..wgpu::DeviceDescriptor::default()
    }
}

/// The notice shown when `failed` could not start and the other renderer
/// took over.
pub fn fallback_key(failed: eframe::Renderer) -> &'static str {
    match failed {
        eframe::Renderer::Wgpu => "renderer-fallback",
        eframe::Renderer::Glow => "renderer-fallback-native",
    }
}

/// Whether to try the next renderer after one failed: only when the program
/// had not started yet, so that nothing the person did is lost.
pub fn retry_after_failure(app_started: bool, renderers_left: usize) -> bool {
    !app_started && renderers_left > 0
}

/// The renderer in use, for the Credits window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveRenderer {
    /// The graphics interface, such as `Vulkan` or `OpenGL`.
    pub interface: &'static str,
    /// The graphics card's name, when the renderer reports it.
    pub device: Option<String>,
}

impl ActiveRenderer {
    pub fn of(creation: &eframe::CreationContext<'_>) -> Self {
        match &creation.wgpu_render_state {
            Some(state) => {
                let info = state.adapter.get_info();
                Self {
                    interface: interface_name(info.backend),
                    device: Some(info.name).filter(|name| !name.is_empty()),
                }
            }
            None => Self {
                interface: "OpenGL",
                device: None,
            },
        }
    }

    /// Such as `Vulkan · NVIDIA GeForce RTX 3060 Ti`.
    pub fn describe(&self) -> String {
        match &self.device {
            Some(device) => format!("{} · {device}", self.interface),
            None => self.interface.to_owned(),
        }
    }
}

/// The usual name of a graphics interface; these are names, not translated.
pub fn interface_name(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::Dx12 => "Direct3D 12",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::BrowserWebGpu => "WebGPU",
        wgpu::Backend::Noop => "none",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_renderer_comes_first_and_opengl_is_the_fallback() {
        use eframe::Renderer::{Glow, Wgpu};
        assert_eq!(RendererChoice::default(), RendererChoice::Automatic);
        assert_eq!(RendererChoice::Automatic.attempts(false), [Wgpu, Glow]);
        assert_eq!(RendererChoice::Native.attempts(false), [Wgpu, Glow]);
        assert_eq!(RendererChoice::OpenGl.attempts(false), [Glow]);
        // Under WSL, Automatic starts with OpenGL; an explicit choice is kept.
        assert_eq!(RendererChoice::Automatic.attempts(true), [Glow, Wgpu]);
        assert_eq!(RendererChoice::Native.attempts(true), [Wgpu, Glow]);
        assert_eq!(RendererChoice::OpenGl.attempts(true), [Glow]);
    }

    #[test]
    fn the_variable_overrides_the_saved_choice() {
        assert_eq!(
            RendererChoice::from_override("wgpu"),
            Some(RendererChoice::Native)
        );
        assert_eq!(
            RendererChoice::from_override(" OpenGL "),
            Some(RendererChoice::OpenGl)
        );
        assert_eq!(
            RendererChoice::from_override("glow"),
            Some(RendererChoice::OpenGl)
        );
        assert_eq!(
            RendererChoice::from_override("automatic"),
            Some(RendererChoice::Automatic)
        );
        assert_eq!(RendererChoice::from_override("vulkan"), None);
    }

    #[test]
    fn the_notice_names_the_renderer_that_took_over() {
        assert_eq!(fallback_key(eframe::Renderer::Wgpu), "renderer-fallback");
        assert_eq!(
            fallback_key(eframe::Renderer::Glow),
            "renderer-fallback-native"
        );
    }

    #[test]
    fn a_failure_after_the_program_started_is_not_retried() {
        assert!(retry_after_failure(false, 1));
        assert!(!retry_after_failure(true, 1));
        assert!(!retry_after_failure(false, 0));
    }

    #[test]
    fn configure_sets_the_renderer_and_this_system_s_interface() {
        for renderer in [eframe::Renderer::Wgpu, eframe::Renderer::Glow] {
            let mut options = eframe::NativeOptions::default();
            configure(&mut options, renderer);
            assert_eq!(options.renderer, renderer);
            let WgpuSetup::CreateNew(setup) = &options.wgpu_options.wgpu_setup else {
                panic!("a new device is created");
            };
            assert_eq!(
                setup.instance_descriptor.backends,
                platform::graphics_instance().backends
            );
        }
    }

    #[test]
    fn interfaces_have_their_usual_names() {
        assert_eq!(interface_name(wgpu::Backend::Dx12), "Direct3D 12");
        assert_eq!(interface_name(wgpu::Backend::Metal), "Metal");
        let renderer = ActiveRenderer {
            interface: "Vulkan",
            device: Some("Card".into()),
        };
        assert_eq!(renderer.describe(), "Vulkan · Card");
        assert_eq!(ActiveRenderer::default().device, None);
    }

    #[test]
    fn choices_are_saved_by_name() {
        for (choice, name) in [
            (RendererChoice::Automatic, "\"automatic\""),
            (RendererChoice::Native, "\"native\""),
            (RendererChoice::OpenGl, "\"opengl\""),
        ] {
            assert_eq!(serde_json::to_string(&choice).ok().as_deref(), Some(name));
        }
    }
}
