//! Systems where `winit`, `arboard`, and the file dialogs need no help.

pub(crate) use super::desktop::{SystemClipboard, dialog_pattern, graphics_instance};

/// The toolkit chooses on its own.
pub(crate) fn configure_event_loop(_options: &mut eframe::NativeOptions) {}

/// *Automatic* starts with the native renderer.
pub(crate) fn prefers_opengl() -> bool {
    false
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
