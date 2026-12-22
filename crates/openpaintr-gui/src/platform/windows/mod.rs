//! Windows: native windowing and printing integration.

mod print;

pub(crate) use print::print_document;

/// Printing is provided by the native windows backend.
pub(crate) const fn printing_available() -> bool {
    true
}

pub(crate) use super::desktop::{SystemClipboard, dialog_pattern, graphics_instance};

pub(crate) fn configure_event_loop(_options: &mut eframe::NativeOptions) {}

pub(crate) fn prefers_opengl() -> bool {
    false
}
