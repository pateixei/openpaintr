//! Windows printing via the native `openpaintr-print-helper.exe` (Win32).

use std::{path::PathBuf, process::Command, sync::mpsc, thread};

use eframe::egui;

use crate::{
    i18n,
    printing::{PrintResult, PrintSnapshot},
};

struct RepaintOnDrop(egui::Context);
impl Drop for RepaintOnDrop {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// Printing is temporarily disabled on Windows until the native Rust backend replaces the helper.
pub(crate) const fn printing_available() -> bool {
    false
}

fn locate_helper() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|dir| dir.join("openpaintr-print-helper.exe"))
        })
        .filter(|p| p.is_file())
}

fn run_print(snapshot: &PrintSnapshot, title: &str) -> PrintResult {
    let Some(helper) = locate_helper() else {
        return PrintResult::Error(i18n::format(
            "print-error",
            &[&"openpaintr-print-helper.exe".to_string()],
        ));
    };
    let bytes = match crate::printing::render_png_from_snapshot(snapshot) {
        Ok(bytes) => bytes,
        Err(error) => {
            return PrintResult::Error(i18n::format(
                "print-error",
                &[&i18n::error_message(&error)],
            ));
        }
    };
    let temp = match crate::storage::write_print_temp_file(&bytes, ".png") {
        Ok(temp) => temp,
        Err(error) => {
            return PrintResult::Error(i18n::format(
                "print-error",
                &[&i18n::error_message(&error)],
            ));
        }
    };
    let output = Command::new(&helper)
        .arg("--title")
        .arg(title)
        .arg("--dpi-x")
        .arg(snapshot.dpi.0.to_string())
        .arg("--dpi-y")
        .arg(snapshot.dpi.1.to_string())
        .arg(temp.path())
        .output();
    // `temp` stays alive until here, after the helper has exited.
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            return PrintResult::Error(i18n::format(
                "print-error",
                &[&i18n::error_message(&error)],
            ));
        }
    };
    match output.status.code() {
        Some(0) => PrintResult::Sent,
        Some(2) => PrintResult::Cancelled,
        _ => PrintResult::Error(i18n::format(
            "print-error",
            &[&String::from_utf8_lossy(&output.stderr)],
        )),
    }
}

pub(crate) fn print_document(
    snapshot: PrintSnapshot,
    title: String,
    ctx: egui::Context,
) -> Option<mpsc::Receiver<PrintResult>> {
    let (tx, rx) = mpsc::channel();
    let spawn_tx = tx.clone();
    if let Err(error) = thread::Builder::new()
        .name("print-dialog".into())
        .spawn(move || {
            let _repaint = RepaintOnDrop(ctx.clone());
            let result = run_print(&snapshot, &title);
            let _ = spawn_tx.send(result);
            let _repaint = RepaintOnDrop(ctx);
        })
    {
        let _ = tx.send(PrintResult::Error(i18n::format(
            "print-error",
            &[&i18n::error_message(&error)],
        )));
    }
    Some(rx)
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
