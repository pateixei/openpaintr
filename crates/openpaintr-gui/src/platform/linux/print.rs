//! Linux printing through the XDG desktop Print portal (ashpd).

use std::{
    io::{Seek, SeekFrom},
    sync::{Arc, mpsc},
    thread,
};

use ashpd::WindowIdentifier;
use ashpd::desktop::print::{Orientation, PageSetup, PrintProxy, Settings};
use eframe::egui;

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

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::sync::{Condvar, Mutex};
    use std::task::{Context, Poll, Wake};
    struct Parker {
        state: Mutex<bool>,
        cv: Condvar,
    }
    impl Wake for Parker {
        fn wake(self: Arc<Self>) {
            *self.state.lock().unwrap() = true;
            self.cv.notify_one();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            *self.state.lock().unwrap() = true;
            self.cv.notify_one();
        }
    }
    let parker = Arc::new(Parker {
        state: Mutex::new(false),
        cv: Condvar::new(),
    });
    let waker = std::task::Waker::from(Arc::clone(&parker));
    let mut future = Box::pin(future);
    loop {
        let mut cx = Context::from_waker(&waker);
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        let mut ready = parker.state.lock().unwrap();
        if !*ready {
            ready = parker.cv.wait(ready).unwrap();
        }
        *ready = false;
    }
}

fn map_error(error: ashpd::Error) -> PrintResult {
    match error {
        ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled) => PrintResult::Cancelled,
        other => PrintResult::Error(i18n::format("print-error", &[&other.to_string()])),
    }
}

fn run_print(snapshot: PrintSnapshot, title: String) -> PrintResult {
    let result = block_on(async {
        let proxy = PrintProxy::new().await.map_err(map_error)?;
        let prepared = proxy
            .prepare_print(
                None::<&WindowIdentifier>,
                &title,
                Settings::default(),
                PageSetup::default(),
                None,
                true,
            )
            .await
            .map_err(map_error)?
            .response()
            .map_err(map_error)?;
        let setup = &prepared.page_setup;
        let page = PageSpec::from_mm(
            setup.width.unwrap_or(210.0),
            setup.height.unwrap_or(297.0),
            setup.margin_top.unwrap_or(12.7),
            setup.margin_bottom.unwrap_or(12.7),
            setup.margin_left.unwrap_or(12.7),
            setup.margin_right.unwrap_or(12.7),
            setup.orientation == Some(Orientation::Landscape)
                || setup.orientation == Some(Orientation::ReverseLandscape),
        );
        let bytes =
            crate::printing::render_pdf_from_snapshot(&snapshot, page).map_err(|error| {
                PrintResult::Error(i18n::format("print-error", &[&i18n::error_message(&error)]))
            })?;
        let mut file = crate::storage::write_print_temp_file(&bytes, "").map_err(|error| {
            PrintResult::Error(i18n::format("print-error", &[&i18n::error_message(&error)]))
        })?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| {
                PrintResult::Error(i18n::format("print-error", &[&i18n::error_message(&error)]))
            })?;
        proxy
            .print(
                None::<&WindowIdentifier>,
                &title,
                file.as_file(),
                Some(prepared.token),
                true,
            )
            .await
            .map_err(map_error)?
            .response()
            .map_err(map_error)?;
        Ok(PrintResult::Sent)
    });
    match result {
        Ok(value) => value,
        Err(value) => value,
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
            let result = run_print(snapshot, title);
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
