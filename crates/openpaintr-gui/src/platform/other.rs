//! Systems where `winit`, `arboard`, and the file dialogs need no help.

use std::io;

use openpaintr_core::Pixel;

use crate::selection::Point;

/// Nothing beyond `arboard`.
pub(crate) struct SystemClipboard;

impl SystemClipboard {
    pub(crate) fn new() -> Self {
        Self
    }

    pub(crate) fn attach_window(&mut self, _window: &eframe::CreationContext<'_>) {}

    pub(crate) fn poll(&mut self) {}

    pub(crate) fn supersede_selection(&mut self) {}

    pub(crate) fn get_image(&mut self) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        Ok(None)
    }

    pub(crate) fn image_from_files(
        &mut self,
        _system: &mut arboard::Clipboard,
    ) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        Ok(None)
    }
}

/// The toolkit chooses on its own.
pub(crate) fn configure_event_loop(_options: &mut eframe::NativeOptions) {}

/// *Automatic* starts with the native renderer.
pub(crate) fn prefers_opengl() -> bool {
    false
}

/// The graphics interface of the native renderer: Direct3D 12 on Windows and
/// Metal on macOS; each system builds only its own. Direct3D 12 draws through
/// a DirectComposition visual, the kind of swap chain that keeps the window
/// transparent. `WGPU_BACKEND` overrides it, to diagnose a driver.
pub(crate) fn graphics_instance() -> wgpu::InstanceDescriptor {
    let mut backend_options = wgpu::BackendOptions::from_env_or_default();
    backend_options.dx12.presentation_system = wgpu::wgt::Dx12SwapchainKind::from_env()
        .unwrap_or(wgpu::wgt::Dx12SwapchainKind::DxgiFromVisual);
    wgpu::InstanceDescriptor {
        backends: wgpu::Backends::from_env()
            .unwrap_or(wgpu::Backends::DX12 | wgpu::Backends::METAL),
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        backend_options,
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
    }
}

/// File dialogs match extensions in either case.
pub(crate) fn dialog_pattern(extension: &str) -> String {
    extension.to_owned()
}

/// Printing is unavailable on systems without a dedicated print backend.
pub(crate) const fn printing_available() -> bool {
    false
}

/// Printing is unavailable on systems without a dedicated print backend.
pub(crate) fn print_document(
    _snapshot: crate::printing::PrintSnapshot,
    _title: String,
    _ctx: eframe::egui::Context,
) -> Option<std::sync::mpsc::Receiver<crate::printing::PrintResult>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(crate::printing::PrintResult::Error(
        crate::i18n::text("print-unsupported").to_owned(),
    ));
    Some(rx)
}
