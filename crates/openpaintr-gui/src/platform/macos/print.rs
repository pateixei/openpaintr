//! macOS printing through AppKit's native print operation.

use std::sync::mpsc;

use eframe::egui;
use objc2::{AnyThread as _, MainThreadMarker};
use objc2_app_kit::{NSImage, NSImageView, NSPrintOperation};
use objc2_foundation::{NSData, NSRect, NSString};

use crate::{
    i18n,
    printing::{PageSpec, PrintResult, PrintSnapshot},
};

struct RepaintOnDrop(egui::Context);

impl Drop for RepaintOnDrop {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

fn error(message: impl std::fmt::Display) -> PrintResult {
    let message = message.to_string();
    PrintResult::Error(i18n::format("print-error", &[&message]))
}

fn run_print(snapshot: &PrintSnapshot, title: &str, mtm: MainThreadMarker) -> PrintResult {
    let pdf_bytes = match crate::printing::render_pdf_from_snapshot(snapshot, PageSpec::default()) {
        Ok(bytes) => bytes,
        Err(print_error) => return error(i18n::error_message(&print_error)),
    };
    let data = NSData::with_bytes(&pdf_bytes);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return error("AppKit could not read the rendered PDF");
    };
    let view = NSImageView::imageViewWithImage(&image, mtm);
    view.setFrame(NSRect::new(
        objc2_foundation::NSPoint::new(0.0, 0.0),
        image.size(),
    ));
    let operation = NSPrintOperation::printOperationWithView(&view);
    operation.setJobTitle(Some(&NSString::from_str(title)));
    operation.setShowsPrintPanel(true);
    operation.setShowsProgressPanel(true);
    if operation.runOperation() {
        PrintResult::Sent
    } else {
        PrintResult::Cancelled
    }
}

pub(crate) fn print_document(
    snapshot: PrintSnapshot,
    title: String,
    ctx: egui::Context,
) -> Option<mpsc::Receiver<PrintResult>> {
    let (tx, rx) = mpsc::channel();
    let _repaint = RepaintOnDrop(ctx);
    let result = match MainThreadMarker::new() {
        Some(mtm) => run_print(&snapshot, &title, mtm),
        None => error("AppKit printing requires the main thread"),
    };
    let _ = tx.send(result);
    Some(rx)
}
