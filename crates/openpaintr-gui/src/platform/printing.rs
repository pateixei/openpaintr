//! Printing: page geometry, image placement, and document compositing.
//! Platform backends deliver each composited snapshot in their native format.

use std::{io, sync::mpsc};

use eframe::egui;
use openpaintr_core::{CancelToken, Document};

use crate::{
    App,
    background::{BackgroundTask, TaskPoll},
    color_view::DisplayTransform,
    i18n::{self, text as tr},
};

/// A printable page in PDF points (1/72 inch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSpec {
    pub width_pt: f64,
    pub height_pt: f64,
    pub margin_top_pt: f64,
    pub margin_bottom_pt: f64,
    pub margin_left_pt: f64,
    pub margin_right_pt: f64,
}

impl Default for PageSpec {
    fn default() -> Self {
        // A4, 36 pt (12.7 mm) margins on every side.
        Self {
            width_pt: 595.28,
            height_pt: 841.89,
            margin_top_pt: 36.0,
            margin_bottom_pt: 36.0,
            margin_left_pt: 36.0,
            margin_right_pt: 36.0,
        }
    }
}

/// Where an image sits on a page, in PDF points (bottom-left origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x_pt: f64,
    pub y_pt: f64,
    pub width_pt: f64,
    pub height_pt: f64,
}

fn sanitize_dpi(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        96.0
    }
}

/// Sizes an image from its pixel dimensions and DPI, scales it down (never
/// up) to fit the printable box, and centers it within that box.
pub fn layout_image(pixel_size: (u32, u32), dpi: (f64, f64), page: PageSpec) -> Placement {
    let (dpi_x, dpi_y) = (sanitize_dpi(dpi.0), sanitize_dpi(dpi.1));
    let physical_w = pixel_size.0 as f64 * 72.0 / dpi_x;
    let physical_h = pixel_size.1 as f64 * 72.0 / dpi_y;
    let printable_w = (page.width_pt - page.margin_left_pt - page.margin_right_pt).max(0.0);
    let printable_h = (page.height_pt - page.margin_top_pt - page.margin_bottom_pt).max(0.0);
    let mut scale: f64 = 1.0;
    if physical_w > printable_w && physical_w > 0.0 {
        scale = scale.min(printable_w / physical_w);
    }
    if physical_h > printable_h && physical_h > 0.0 {
        scale = scale.min(printable_h / physical_h);
    }
    let width_pt = physical_w * scale;
    let height_pt = physical_h * scale;
    Placement {
        x_pt: page.margin_left_pt + (printable_w - width_pt) / 2.0,
        y_pt: page.margin_bottom_pt + (printable_h - height_pt) / 2.0,
        width_pt,
        height_pt,
    }
}

/// The composited, sRGB, white-backed image of a document, ready to ship.
#[derive(Debug, Clone)]
pub(crate) struct PrintSnapshot {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub dpi: (f64, f64),
}

/// Composites `document`, converts it to sRGB, and flattens partial alpha
/// over white into tight RGB bytes.
#[cfg(test)]
pub fn composite_rgb_on_white(document: &Document) -> io::Result<(u32, u32, Vec<u8>)> {
    composite_rgb_on_white_with_cancel(document, &CancelToken::new())
}

fn composite_rgb_on_white_with_cancel(
    document: &Document,
    cancel: &CancelToken,
) -> io::Result<(u32, u32, Vec<u8>)> {
    cancel.check()?;
    let (width, height) = document.dimensions();
    let mut pixels = document.composite()?;
    cancel.check()?;
    DisplayTransform::default().convert_to_srgb(
        &document.metadata().color_profile,
        &mut pixels,
        width as usize,
    );
    cancel.check()?;
    let mut rgb = Vec::with_capacity(pixels.len() * 3);
    for (index, pixel) in pixels.into_iter().enumerate() {
        if index % 4096 == 0 {
            cancel.check()?;
        }
        let [r, g, b, a] = pixel.0;
        let blend = |channel: u8| -> u8 {
            ((u32::from(channel) * u32::from(a) + 255 * u32::from(255 - a) + 127) / 255) as u8
        };
        rgb.push(blend(r));
        rgb.push(blend(g));
        rgb.push(blend(b));
    }
    cancel.check()?;
    Ok((width, height, rgb))
}

fn prepare_print_snapshot(document: &Document, cancel: &CancelToken) -> io::Result<PrintSnapshot> {
    let (width, height, rgb) = composite_rgb_on_white_with_cancel(document, cancel)?;
    Ok(PrintSnapshot {
        width,
        height,
        rgb,
        dpi: document.resolution_dpi(),
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn render_pdf_from_snapshot(
    snapshot: &PrintSnapshot,
    page: PageSpec,
) -> io::Result<Vec<u8>> {
    crate::platform::pdf::render_pdf_from_rgb(
        snapshot.width,
        snapshot.height,
        &snapshot.rgb,
        snapshot.dpi,
        page,
    )
}

/// Renders a one-page PDF 1.4 of the document. Never mutates the document,
/// its history, or its saved state.
#[cfg(test)]
pub fn render_print_pdf(document: &Document, page: PageSpec) -> io::Result<Vec<u8>> {
    let (width, height, rgb) = composite_rgb_on_white(document)?;
    let dpi = document.resolution_dpi();
    crate::platform::pdf::render_pdf_from_rgb(width, height, &rgb, dpi, page)
}

#[cfg(test)]
fn render_png_from_rgb(width: u32, height: u32, rgb: &[u8]) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgb)?;
    writer.finish()?;
    Ok(bytes)
}

/// Encodes the white-composited document as an RGB PNG.
#[cfg(test)]
pub fn render_print_png(document: &Document) -> io::Result<Vec<u8>> {
    let (width, height, rgb) = composite_rgb_on_white(document)?;
    render_png_from_rgb(width, height, &rgb)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintResult {
    Sent,
    Cancelled,
    Error(String),
}

/// A print backend: receives a composited snapshot and reports back through
/// the returned receiver. Implementations run off the UI thread.
pub trait PrintBackend: Send + Sync {
    fn start(
        &self,
        snapshot: PrintSnapshot,
        title: String,
        ctx: egui::Context,
    ) -> Option<mpsc::Receiver<PrintResult>>;
}

impl App {
    pub(crate) fn printing_available(&self) -> bool {
        self.print_backend.is_some() || crate::platform::printing_available()
    }

    pub(crate) fn print_document(&mut self, ctx: &egui::Context) {
        if !self.printing_available()
            || self.print_job.is_some()
            || self.print_preparation.is_some()
        {
            return;
        }
        let document = match self.tab().editor.document.snapshot() {
            Ok(document) => document,
            Err(error) => {
                self.show_error(i18n::error_message(&error));
                return;
            }
        };
        let name = self.tab().name.clone();
        self.print_title = if name.is_empty() {
            tr("untitled").to_owned()
        } else {
            name
        };
        let task = BackgroundTask::spawn("print-prepare", ctx.clone(), move |cancel| {
            prepare_print_snapshot(&document, &cancel)
        });
        if let Some(error) = task.spawn_error().map(str::to_owned) {
            self.print_title.clear();
            self.show_error(i18n::error_message(&io::Error::other(error)));
            return;
        }
        self.print_preparation = Some(task);
    }

    fn poll_print_preparation(&mut self, ctx: &egui::Context) {
        let Some(mut task) = self.print_preparation.take() else {
            return;
        };
        match task.poll() {
            TaskPoll::Running => self.print_preparation = Some(task),
            TaskPoll::Cancelled => self.print_title.clear(),
            TaskPoll::Failed(error) => {
                self.print_title.clear();
                if error == "background task exited unexpectedly" {
                    self.show_error(i18n::format(
                        "print-error",
                        &[&i18n::text("print-worker-exited")],
                    ));
                } else {
                    self.show_error(error);
                }
            }
            TaskPoll::Done(Ok(snapshot)) => {
                let title = std::mem::take(&mut self.print_title);
                self.print_job = match &self.print_backend {
                    Some(backend) => backend.start(snapshot, title, ctx.clone()),
                    None => crate::platform::print_document(snapshot, title, ctx.clone()),
                };
            }
            TaskPoll::Done(Err(error)) => {
                self.print_title.clear();
                self.show_error(i18n::error_message(&error));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn cancel_print_preparation(&mut self) {
        if let Some(task) = &self.print_preparation {
            task.cancel();
        }
    }

    pub(crate) fn poll_print_job(&mut self, ctx: &egui::Context) {
        self.poll_print_preparation(ctx);
        let Some(receiver) = &mut self.print_job else {
            return;
        };
        match receiver.try_recv() {
            Ok(PrintResult::Sent) => {
                self.print_job = None;
                self.show_notice(tr("print-sent").into(), false, None);
            }
            Ok(PrintResult::Cancelled) => {
                self.print_job = None;
            }
            Ok(PrintResult::Error(message)) => {
                self.print_job = None;
                self.show_error(message);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.print_job = None;
                self.show_error(i18n::format(
                    "print-error",
                    &[&i18n::text("print-worker-exited")],
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{Base, Command, Shortcuts};
    use openpaintr_core::Pixel;
    use std::sync::{Arc, Mutex};

    fn approx(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn layout_uses_dpi_and_never_upscales() {
        let page = PageSpec::default();
        // 96 dpi: 96 px = 72 pt, fits, centered in printable box.
        let p = layout_image((96, 96), (96.0, 96.0), page);
        approx(p.width_pt, 72.0);
        approx(p.height_pt, 72.0);
        approx(
            p.x_pt,
            page.margin_left_pt + (page.width_pt - 72.0 - 2.0 * 36.0) / 2.0,
        );
        approx(
            p.y_pt,
            page.margin_bottom_pt + (page.height_pt - 72.0 - 2.0 * 36.0) / 2.0,
        );
        // 300 dpi: 300 px = 72 pt as well.
        let p = layout_image((300, 150), (300.0, 300.0), page);
        approx(p.width_pt, 72.0);
        approx(p.height_pt, 36.0);
    }

    #[test]
    fn layout_scales_down_preserving_aspect_and_centers_asymmetric_margins() {
        let page = PageSpec {
            width_pt: 200.0,
            height_pt: 200.0,
            margin_top_pt: 10.0,
            margin_bottom_pt: 30.0,
            margin_left_pt: 20.0,
            margin_right_pt: 40.0,
        };
        // 200x100 px at 72 dpi -> 200x100 pt, printable 140x160: scale 0.7.
        let p = layout_image((200, 100), (72.0, 72.0), page);
        approx(p.width_pt, 140.0);
        approx(p.height_pt, 70.0);
        approx(p.x_pt, 20.0);
        approx(p.y_pt, 30.0 + (160.0 - 70.0) / 2.0);
    }

    #[test]
    fn layout_invalid_dpi_falls_back_to_96() {
        let page = PageSpec::default();
        for dpi in [
            (0.0, 96.0),
            (-1.0, 96.0),
            (f64::NAN, 96.0),
            (f64::INFINITY, 96.0),
            (96.0, 0.0),
        ] {
            let p = layout_image((96, 96), dpi, page);
            approx(p.width_pt, 72.0);
            approx(p.height_pt, 72.0);
        }
    }

    #[test]
    fn render_print_pdf_is_valid_and_keeps_state() -> io::Result<()> {
        let mut document = Document::new(2, 2)?;
        document.set_pixel(0, 0, 0, Pixel([255, 0, 0, 255]))?;
        document.set_pixel(0, 1, 0, Pixel([200, 100, 50, 128]))?;
        document.set_pixel(0, 0, 1, Pixel([0, 200, 0, 255]))?;
        document.set_pixel(0, 1, 1, Pixel([0, 0, 0, 0]))?;
        let editor = crate::editor::Editor::new(document);
        let revision_before = editor.document.layer_revision(0);
        let unsaved_before = editor.has_unsaved_edits();
        let bytes = render_print_pdf(&editor.document, PageSpec::default())?;
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-"));
        assert!(text.contains("%%EOF"));
        assert!(text.contains("/MediaBox"));
        assert!(text.contains("/Image"));
        assert!(text.contains("/Width"));
        assert!(text.contains("/Height"));
        assert!(text.contains("/FlateDecode"));
        // The zlib image stream decompresses to the exact white-composited RGB.
        let start = bytes
            .windows(7)
            .position(|w| w == b"stream\n")
            .expect("stream");
        let end = bytes[start..]
            .windows(9)
            .position(|w| w == b"endstream")
            .expect("endstream")
            + start;
        let mut decoder = flate2::read::ZlibDecoder::new(&bytes[start + 7..end]);
        let mut rgb = Vec::new();
        use std::io::Read as _;
        decoder.read_to_end(&mut rgb)?;
        assert_eq!(
            rgb,
            vec![255, 0, 0, 227, 177, 152, 0, 200, 0, 255, 255, 255]
        );
        assert_eq!(editor.document.layer_revision(0), revision_before);
        assert_eq!(editor.has_unsaved_edits(), unsaved_before);
        Ok(())
    }

    #[test]
    fn render_print_png_produces_png() -> io::Result<()> {
        let mut document = Document::new(1, 1)?;
        document.set_pixel(0, 0, 0, Pixel([200, 100, 50, 128]))?;
        let bytes = render_print_png(&document)?;
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info()?;
        assert_eq!(reader.info().width, 1);
        assert_eq!(reader.info().height, 1);
        let mut out = vec![0u8; 3];
        reader.next_frame(&mut out)?;
        assert_eq!(out, vec![227, 177, 152]);
        Ok(())
    }

    #[test]
    fn print_defaults_match_in_both_profiles_without_conflict() {
        assert_eq!(Command::Print.id(), "file.print");
        assert_eq!(Command::Print.defaults(Base::PaintNet), &["Ctrl+P"]);
        assert_eq!(Command::Print.defaults(Base::Adobe), &["Ctrl+P"]);
        // The default profile compiles: Ctrl+P is bound exactly once.
        let shortcuts = Shortcuts::with_operations(Vec::new());
        let _ = shortcuts;
    }

    struct FakeBackend {
        result: Mutex<Option<PrintResult>>,
        keep_open: bool,
        held_senders: Mutex<Vec<mpsc::Sender<PrintResult>>>,
        calls: Mutex<usize>,
    }
    impl PrintBackend for FakeBackend {
        fn start(
            &self,
            _snapshot: PrintSnapshot,
            _title: String,
            _ctx: egui::Context,
        ) -> Option<mpsc::Receiver<PrintResult>> {
            *self.calls.lock().unwrap() += 1;
            let (tx, rx) = mpsc::channel();
            if let Some(result) = self.result.lock().unwrap().take() {
                let _ = tx.send(result);
            } else if self.keep_open {
                self.held_senders.lock().unwrap().push(tx);
            }
            Some(rx)
        }
    }

    fn app_with_backend(
        result: Option<PrintResult>,
        keep_open: bool,
    ) -> (egui::Context, App, Arc<FakeBackend>) {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Document::new(2, 2).unwrap());
        let backend = Arc::new(FakeBackend {
            result: Mutex::new(result),
            keep_open,
            held_senders: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
        });
        app.print_backend = Some(backend.clone());
        (ctx, app, backend)
    }

    fn settle_print(app: &mut App, ctx: &egui::Context) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.poll_print_job(ctx);
            if app.print_preparation.is_none() {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "print preparation did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn print_preparation_completes_off_the_ui_thread() -> io::Result<()> {
        let document = Document::new(2, 2)?;
        let ui_thread = std::thread::current().id();
        let mut task = BackgroundTask::spawn(
            "test-print-prepare",
            egui::Context::default(),
            move |cancel| {
                let worker_thread = std::thread::current().id();
                prepare_print_snapshot(&document, &cancel).map(|snapshot| (worker_thread, snapshot))
            },
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match task.poll() {
                TaskPoll::Running => {
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                TaskPoll::Done(Ok((worker_thread, snapshot))) => {
                    assert_ne!(worker_thread, ui_thread);
                    assert_eq!((snapshot.width, snapshot.height), (2, 2));
                    return Ok(());
                }
                _ => panic!("print preparation failed"),
            }
        }
    }

    #[test]
    fn cancelled_print_preparation_never_starts_the_backend() {
        let (ctx, mut app, backend) = app_with_backend(None, true);
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        app.print_preparation = Some(BackgroundTask::spawn(
            "test-print-cancel",
            ctx.clone(),
            move |_| {
                let _ = started_sender.send(());
                let _ = release_receiver.recv();
                Ok::<_, io::Error>(PrintSnapshot {
                    width: 1,
                    height: 1,
                    rgb: vec![255, 255, 255],
                    dpi: (96.0, 96.0),
                })
            },
        ));
        app.print_title = "title".to_owned();
        assert!(
            started_receiver
                .recv_timeout(std::time::Duration::from_secs(5))
                .is_ok()
        );
        app.cancel_print_preparation();
        let _ = release_sender.send(());
        settle_print(&mut app, &ctx);
        assert!(app.print_preparation.is_none());
        assert!(app.print_job.is_none());
        assert!(app.print_title.is_empty());
        assert_eq!(*backend.calls.lock().unwrap(), 0);
    }

    #[test]
    fn failed_print_preparation_reports_the_worker_error() {
        let (ctx, mut app, _) = app_with_backend(None, false);
        let (sender, receiver) = mpsc::channel();
        sender
            .send(Err(io::Error::other("prepare failed")))
            .expect("receiver");
        app.print_preparation = Some(BackgroundTask::from_receiver(receiver));
        app.print_title = "title".to_owned();
        app.poll_print_job(&ctx);
        assert!(app.print_preparation.is_none());
        assert!(
            app.notice
                .as_ref()
                .is_some_and(|(message, error)| *error && message.contains("prepare failed"))
        );
    }

    #[test]
    fn disconnected_print_preparation_reports_the_existing_error() {
        let (ctx, mut app, _) = app_with_backend(None, false);
        let (sender, receiver) = mpsc::channel();
        drop(sender);
        app.print_preparation = Some(BackgroundTask::from_receiver(receiver));
        app.print_title = "title".to_owned();
        app.poll_print_job(&ctx);
        assert!(app.print_preparation.is_none());
        assert!(
            app.notice
                .as_ref()
                .is_some_and(|(message, error)| *error && message.contains("exited unexpectedly"))
        );
    }

    #[test]
    fn print_command_reports_sent_cancelled_and_error() {
        let (ctx, mut app, _) = app_with_backend(Some(PrintResult::Sent), false);
        app.execute_command(&ctx, Command::Print);
        settle_print(&mut app, &ctx);
        assert_eq!(
            app.notice.as_ref().map(|(m, _)| m.as_str()),
            Some("Sent to printer.")
        );
        let (ctx, mut app, _) = app_with_backend(Some(PrintResult::Cancelled), false);
        app.execute_command(&ctx, Command::Print);
        settle_print(&mut app, &ctx);
        assert_eq!(app.notice, None);
        let (ctx, mut app, _) = app_with_backend(Some(PrintResult::Error("boom".into())), false);
        app.execute_command(&ctx, Command::Print);
        settle_print(&mut app, &ctx);
        assert!(
            app.notice
                .as_ref()
                .is_some_and(|(m, err)| *err && m == "boom")
        );
    }

    #[test]
    fn print_command_rejects_concurrent_jobs() {
        let (ctx, mut app, backend) = app_with_backend(None, true);
        app.execute_command(&ctx, Command::Print);
        settle_print(&mut app, &ctx);
        app.execute_command(&ctx, Command::Print);
        assert_eq!(*backend.calls.lock().unwrap(), 1);
    }

    #[test]
    fn print_job_recovers_when_worker_disconnects() {
        let (ctx, mut app, backend) = app_with_backend(None, false);
        app.execute_command(&ctx, Command::Print);
        settle_print(&mut app, &ctx);
        assert!(app.print_job.is_none());
        assert!(
            app.notice
                .as_ref()
                .is_some_and(|(m, err)| *err && m.contains("exited unexpectedly"))
        );
        app.execute_command(&ctx, Command::Print);
        settle_print(&mut app, &ctx);
        assert_eq!(*backend.calls.lock().unwrap(), 2);
    }
}
