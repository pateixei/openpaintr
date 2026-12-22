//! Windows: native windowing and printing integration.

mod print;

pub(crate) use print::print_document;

/// Printing is provided by the native windows backend.
pub(crate) const fn printing_available() -> bool {
    true
}

pub(crate) struct SystemClipboard;
impl SystemClipboard {
    pub(crate) fn new() -> Self {
        Self
    }
    pub(crate) fn attach_window(&mut self, _window: &eframe::CreationContext<'_>) {}
    pub(crate) fn poll(&mut self) {}
    pub(crate) fn supersede_selection(&mut self) {}
    pub(crate) fn get_image(
        &mut self,
    ) -> std::io::Result<Option<(crate::selection::Point, Vec<openpaintr_core::Pixel>)>> {
        Ok(None)
    }
    pub(crate) fn image_from_files(
        &mut self,
        _system: &mut arboard::Clipboard,
    ) -> std::io::Result<Option<(crate::selection::Point, Vec<openpaintr_core::Pixel>)>> {
        Ok(None)
    }
}
pub(crate) fn configure_event_loop(_options: &mut eframe::NativeOptions) {}
pub(crate) fn prefers_opengl() -> bool {
    false
}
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
pub(crate) fn dialog_pattern(extension: &str) -> String {
    extension.to_owned()
}
