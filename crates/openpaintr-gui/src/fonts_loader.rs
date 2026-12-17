//! Finds the installed fonts in the background, so that a system with
//! thousands of them does not delay the first frame.

use std::{sync::mpsc, thread};

use eframe::egui;
use openpaintr_engine::installed_fonts::{Discovery, discover};

/// Starts the search and returns the channel that receives its result once,
/// requesting one repaint when it finishes.
pub fn spawn(ctx: egui::Context) -> mpsc::Receiver<Discovery> {
    struct RepaintOnDrop(egui::Context);

    impl Drop for RepaintOnDrop {
        fn drop(&mut self) {
            self.0.request_repaint();
        }
    }

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _repaint = RepaintOnDrop(ctx);
        let directories = openpaintr_platform::with_process(|env| {
            openpaintr_platform::font_dirs(openpaintr_platform::System::CURRENT, env)
        });
        // The receiver may be gone when the window closes first.
        let _ = sender.send(discover(&directories));
    });
    receiver
}
