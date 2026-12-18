use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use std::{io, thread};

use eframe::egui;
use eframe::egui::{TextureHandle, TextureOptions};
use openpaintr_codecs::{Loss, OptionKind, Value};
use openpaintr_core::{Document, Pixel, ThumbnailGrid};
use openpaintr_engine::files::SaveFormat;

use super::{escaped, format_bytes, modal};
use crate::color_view::DisplayTransform;
use crate::dialog_chrome::{Button, Chrome};
use crate::i18n::{self, text as tr};
use crate::storage::atomic_write_user_file;
use crate::widgets::{enum_combo_box, paint_thumbnail, pixels_to_color_image};

/// Quiet time after the last change before the size is estimated again.
const ESTIMATE_DELAY: f64 = 0.2;
const PREVIEW_SIDE: u32 = 160;

/// A document encoded in one format, and the preview of that encoding.
struct Estimate {
    bytes: io::Result<Vec<u8>>,
    preview: Option<(u32, u32, Vec<Pixel>)>,
}

/// `keeps_profile` says whether the file keeps the document's color profile.
fn estimate(format: &SaveFormat, document: &Document, keeps_profile: bool) -> Estimate {
    let preview =
        document
            .composite_thumbnail(PREVIEW_SIDE)
            .ok()
            .map(|(width, height, mut pixels)| {
                format.codec.preview(&format.options, &mut pixels);
                if keeps_profile {
                    show_as_saved(document, &mut pixels, width as usize);
                }
                (width, height, pixels)
            });
    Estimate {
        bytes: format.encode(document),
        preview,
    }
}

/// Converts a preview to sRGB as a saved file that keeps the document's profile
/// will be shown. One that leaves the profile out is read as sRGB, so its
/// preview is shown as it is. The encoded pixels are not touched.
fn show_as_saved(document: &Document, pixels: &mut [Pixel], width: usize) {
    DisplayTransform::default().convert_to_srgb(&document.metadata().color_profile, pixels, width);
}

/// The controls of a format's save options; returns whether one changed.
fn save_options(ui: &mut egui::Ui, format: &mut SaveFormat) -> bool {
    let codec = Arc::clone(&format.codec);
    let specs = codec.options();
    let mut changed = false;
    for spec in specs {
        if let Some(heading) = spec.heading_key {
            ui.label(tr(heading));
        }
        let mut value = format
            .options
            .get(spec.key)
            .cloned()
            .unwrap_or_else(|| spec.default_value());
        let label = tr(spec.label_key);
        let edited = match (&spec.kind, &mut value) {
            (OptionKind::Integer { min, max, .. }, Value::Integer(number)) => ui
                .add(egui::Slider::new(number, *min..=*max).text(label))
                .changed(),
            (OptionKind::Choice { choices, .. }, Value::Choice(chosen)) => {
                let values: Vec<_> = choices.iter().map(|choice| choice.value).collect();
                enum_combo_box(
                    ui,
                    egui::ComboBox::new(spec.key, label),
                    chosen,
                    &values,
                    |value| {
                        let choice = choices.iter().find(|choice| choice.value == value);
                        choice.map_or("", |choice| tr(choice.label_key))
                    },
                )
            }
            (OptionKind::Toggle { .. }, Value::Toggle(on)) => ui.checkbox(on, label).changed(),
            (OptionKind::Color { .. }, Value::Color(color)) => {
                ui.horizontal(|ui| {
                    let edited = ui.color_edit_button_srgb(color).changed();
                    ui.label(label);
                    edited
                })
                .inner
            }
            // The value is not of the option's kind: nothing to edit.
            _ => false,
        };
        if edited && format.options.set(specs, spec.key, value).is_ok() {
            changed = true;
        }
    }
    changed
}

pub struct SaveOptionsDialog {
    pub tab: usize,
    pub path: PathBuf,
    pub format: SaveFormat,
    pub needs_overwrite_confirm: bool,
    pub overwrite_confirmed: bool,
    /// Whether the file becomes the document's, rather than a copy of it.
    pub for_document: bool,
    /// The document as it was when the dialog opened; nothing edits it while
    /// the dialog is up.
    snapshot: Option<Arc<Document>>,
    /// Counts format changes, to recognize outdated estimates.
    generation: u64,
    /// When the format last changed; `None` once its estimate has started.
    changed_at: Option<f64>,
    /// The generation being estimated on a worker thread.
    running: Option<(u64, Receiver<Estimate>)>,
    /// Cached save-loss warnings for the current format and options, so
    /// codecs whose `losses()` inspects pixels do not recomposite every frame.
    cached_losses: Vec<Loss>,
    /// The encoding of the current format.
    encoded: Option<Vec<u8>>,
    preview: Option<TextureHandle>,
    error: Option<String>,
}

impl SaveOptionsDialog {
    pub fn new(
        path: PathBuf,
        format: SaveFormat,
        needs_overwrite_confirm: bool,
        document: &Document,
        ctx: &egui::Context,
    ) -> Self {
        let (snapshot, error) = match document.snapshot() {
            Ok(snapshot) => (Some(Arc::new(snapshot)), None),
            Err(error) => (None, Some(i18n::error_message(&error))),
        };
        let cached_losses = snapshot
            .as_deref()
            .map(|doc| format.codec.losses(doc, &format.options))
            .unwrap_or_default();
        let mut dialog = Self {
            tab: 0,
            path,
            format,
            needs_overwrite_confirm,
            overwrite_confirmed: !needs_overwrite_confirm,
            for_document: false,
            snapshot,
            generation: 0,
            changed_at: None,
            running: None,
            cached_losses,
            encoded: None,
            preview: None,
            error,
        };
        dialog.for_document = dialog.is_project();
        dialog.start_estimate(ctx);
        dialog
    }

    /// Size of the current format's encoding, once estimated.
    #[cfg(test)]
    pub fn encoded_len(&self) -> Option<usize> {
        self.encoded.as_ref().map(Vec::len)
    }

    pub fn is_project(&self) -> bool {
        self.format.codec.format().keeps_document()
    }

    fn refresh_losses(&mut self) {
        self.cached_losses = self
            .snapshot
            .as_deref()
            .map(|doc| self.format.codec.losses(doc, &self.format.options))
            .unwrap_or_default();
    }

    /// Notes a change of format at time `now`.
    pub fn format_changed(&mut self, now: f64) {
        self.generation += 1;
        self.changed_at = Some(now);
        self.refresh_losses();
        self.encoded = None;
        self.error = None;
    }

    fn start_estimate(&mut self, ctx: &egui::Context) {
        struct RepaintOnDrop(egui::Context);

        impl Drop for RepaintOnDrop {
            fn drop(&mut self) {
                self.0.request_repaint();
            }
        }

        let Some(document) = self.snapshot.clone() else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let (format, repaint) = (self.format.clone(), ctx.clone());
        let keeps_profile = !self.cached_losses.contains(&Loss::ColorProfile);
        let spawned = thread::Builder::new()
            .name("save-estimate".into())
            .spawn(move || {
                // Declared before `sender` so `sender` drops first on unwind,
                // guaranteeing `poll()` observes `Disconnected` when woken.
                let _repaint = RepaintOnDrop(repaint);
                let sender = sender;
                // The dialog may have closed meanwhile.
                let _ = sender.send(estimate(&format, &document, keeps_profile));
                drop(sender);
            });
        match spawned {
            Ok(_) => self.running = Some((self.generation, receiver)),
            Err(error) => self.error = Some(i18n::error_message(&error)),
        }
        self.changed_at = None;
    }

    /// Collects a finished estimate and starts the next one when due.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some((generation, receiver)) = &self.running {
            match receiver.try_recv() {
                Ok(estimate) => {
                    if *generation == self.generation {
                        self.apply(ctx, estimate);
                    }
                    self.running = None;
                }
                Err(TryRecvError::Disconnected) => {
                    if *generation == self.generation {
                        self.error = Some(tr("operation-failed").to_owned());
                    }
                    self.running = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        // One estimate at a time, so that a long drag doesn't pile them up.
        if self.running.is_none()
            && let Some(changed_at) = self.changed_at
        {
            let wait = changed_at + ESTIMATE_DELAY - ctx.input(|input| input.time);
            if wait <= 0.0 {
                self.start_estimate(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(wait));
            }
        }
    }

    fn apply(&mut self, ctx: &egui::Context, estimate: Estimate) {
        match estimate.bytes {
            Ok(bytes) => self.encoded = Some(bytes),
            Err(error) => self.error = Some(i18n::error_message(&error)),
        }
        if let Some((width, height, pixels)) = estimate.preview {
            let image = pixels_to_color_image(width as usize, height as usize, &pixels);
            self.preview = Some(ctx.load_texture("save_preview", image, TextureOptions::LINEAR));
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, checker: &TextureHandle) -> SaveDialogAction {
        self.poll(ctx);
        let document = self.snapshot.clone();
        let mut changed = false;
        let response = modal(ctx, "save_options").show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 40.0).clamp(320.0, 480.0);
            ui.set_width(width);
            let chrome = Chrome::new(ui, "save_options", width);
            let format = self.format.codec.format();
            let key = if self.for_document {
                "save-format-title"
            } else {
                "export-format-title"
            };
            let extension = format.extensions.first().copied().unwrap_or_default();
            let close = chrome.header(ui, &i18n::format(key, &[&extension]));
            ui.weak(self.path.display().to_string());

            let (w, h) = document
                .as_ref()
                .map_or((1, 1), |document| document.dimensions());
            ui.horizontal(|ui| {
                // Reserved while the first preview is computed, so nothing moves.
                let grid = ThumbnailGrid::new(w, h, PREVIEW_SIDE);
                let size = egui::vec2(grid.width as f32, grid.height as f32);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                if let Some(tex) = &self.preview {
                    let painter = ui.painter_at(rect);
                    paint_thumbnail(&painter, checker, tex.id(), rect, 0, None, 16.0);
                }
                ui.vertical(|ui| {
                    ui.label(i18n::format("dimensions", &[&w, &h]));
                    if self.format.codec.format().capabilities.layers
                        && let Some(document) = &document
                    {
                        ui.label(i18n::format("layer-count", &[&document.layer_count()]));
                    }
                    if let Some(encoded) = &self.encoded {
                        ui.label(i18n::format(
                            "estimated-size",
                            &[&format_bytes(encoded.len())],
                        ));
                    } else if self.error.is_none() {
                        ui.weak(tr("estimating-size"));
                    }
                });
            });

            ui.separator();
            if save_options(ui, &mut self.format) {
                let now = ui.input(|input| input.time);
                self.format_changed(now);
                changed = true;
            }
            for loss in &self.cached_losses {
                ui.colored_label(ui.visuals().warn_fg_color, tr(loss.message().key));
            }

            if self.needs_overwrite_confirm {
                ui.checkbox(&mut self.overwrite_confirmed, tr("confirm-overwrite"));
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[
                    Button::new(tr("cancel")),
                    Button::primary(tr("save"))
                        .enabled(self.error.is_none() && self.overwrite_confirmed),
                ],
            );
            chrome.end(ui);
            (clicked == Some(1), close || clicked == Some(0))
        });

        if changed {
            ctx.request_repaint_after(Duration::from_secs_f64(ESTIMATE_DELAY));
        }
        let (save, cancel) = response.inner;
        if save {
            SaveDialogAction::Save
        } else if cancel || escaped(&response) {
            SaveDialogAction::Cancel
        } else {
            SaveDialogAction::Open
        }
    }

    pub fn write_to_disk(&self) -> io::Result<()> {
        if let Some(encoded) = &self.encoded {
            return atomic_write_user_file(&self.path, encoded, true);
        }
        // Saved before the estimate finished: encode now.
        let document = self
            .snapshot
            .as_ref()
            .ok_or_else(openpaintr_core::out_of_memory)?;
        atomic_write_user_file(&self.path, &self.format.encode(document)?, true)
    }
}

pub enum SaveDialogAction {
    Open,
    Save,
    Cancel,
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use openpaintr_codecs::{
        Alpha, Blocks, Capabilities, Codec, Format, Job, MetadataKinds, OptionSpec, Options, Probe,
        Registry,
    };
    use openpaintr_core::{Document, Pixel};

    /// A codec that counts the calls to [`Codec::losses`], so that the dialog's
    /// caching of the save-loss warnings can be observed.
    struct Spy {
        calls: Arc<AtomicUsize>,
        loss: Loss,
    }

    const SPY_FORMAT: Format = Format {
        id: "test.spy",
        name_key: "lossless",
        name: "Spy",
        extensions: &["spy"],
        media_type: "application/x-spy",
        capabilities: Capabilities {
            read: false,
            write: true,
            layers: false,
            blend_modes: false,
            alpha: Alpha::Full,
            animation: false,
            lossy: true,
            metadata: MetadataKinds {
                resolution: true,
                color_profile: false,
                exif: false,
                xmp: false,
                iptc: false,
                blocks: Blocks::None,
            },
            max_side: None,
        },
    };

    const SPY_OPTIONS: &[OptionSpec] = &[OptionSpec {
        key: "lossless",
        label_key: "lossless",
        heading_key: None,
        kind: OptionKind::Toggle { default: false },
    }];

    impl Codec for Spy {
        fn format(&self) -> &Format {
            &SPY_FORMAT
        }

        fn probe(&self, _head: &[u8]) -> Probe {
            Probe::No
        }

        fn options(&self) -> &[OptionSpec] {
            SPY_OPTIONS
        }

        fn encode(
            &self,
            _document: &Document,
            _options: &Options,
            output: &mut dyn Write,
            _job: &Job,
        ) -> io::Result<()> {
            output.write_all(b"spy")?;
            Ok(())
        }

        fn losses(&self, _document: &Document, options: &Options) -> Vec<Loss> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if options.get("lossless") == Some(&Value::Toggle(true)) {
                Vec::new()
            } else {
                vec![self.loss]
            }
        }
    }

    /// A one-pixel texture the dialog paints its preview over.
    fn checker(ctx: &egui::Context) -> TextureHandle {
        ctx.load_texture(
            "checker",
            egui::ColorImage::new([1, 1], vec![egui::Color32::WHITE]),
            TextureOptions::NEAREST,
        )
    }

    fn frame(
        ctx: &egui::Context,
        dialog: &mut SaveOptionsDialog,
        checker: &TextureHandle,
        time: f64,
        events: Vec<egui::Event>,
    ) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                let _ = dialog.show(ctx, checker);
            },
        );
    }

    fn key_event(key: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn the_preview_shows_colors_as_the_saved_file_will() -> io::Result<()> {
        use openpaintr_core::{BuiltinProfile, convert_pixels};

        let p3 = BuiltinProfile::DisplayP3.bytes();
        let mut doc = Document::new(8, 8)?;
        let patch = vec![Pixel([40, 160, 90, 255]); 64];
        doc.swap_layer_pixels(0, &mut patch.clone().into())?;
        doc.assign_profile(p3)?;
        let mut on_canvas = patch.clone();
        convert_pixels(&mut on_canvas, 8, p3, &[])?;
        assert_ne!(on_canvas, patch);

        let registry = Registry::builtin();
        for (id, keeps) in [("openpaintr.png", true), ("openpaintr.tga", false)] {
            let format = SaveFormat::new(&registry, id)?;
            let losses = format.codec.losses(&doc, &format.options);
            assert_eq!(!losses.contains(&Loss::ColorProfile), keeps, "{id}");
            let (_, _, preview) = estimate(&format, &doc, keeps).preview.unwrap();
            // A file that keeps the profile looks as the canvas does; one that
            // leaves it out is read as sRGB, with the pixels as they are.
            let expected = if keeps { &on_canvas } else { &patch };
            assert_eq!(preview[0], expected[0], "{id}");
        }
        Ok(())
    }

    #[test]
    fn cached_losses_updates_and_obsolete_worker_disconnect_is_ignored() -> io::Result<()> {
        let ctx = egui::Context::default();
        let mut doc = Document::new(4, 4)?;
        doc.set_pixel(0, 0, 0, Pixel([100, 120, 140, 128]))?;
        let jxl = SaveFormat::new(&Registry::builtin(), "openpaintr.jxl")?;
        let mut dialog = SaveOptionsDialog::new(PathBuf::from("out.jxl"), jxl, false, &doc, &ctx);

        assert!(dialog.cached_losses.contains(&Loss::Lossy));

        // Flip lossless = true and verify cached_losses refreshes via format_changed.
        let opts = dialog.format.codec.options();
        dialog
            .format
            .options
            .set(opts, "lossless", Value::Toggle(true))?;
        dialog.format_changed(1.0);
        assert!(!dialog.cached_losses.contains(&Loss::Lossy));

        // Simulate an obsolete worker disconnecting (generation < self.generation):
        // must NOT set self.error or permanently block Save.
        let (tx, rx) = mpsc::channel();
        drop(tx);
        dialog.running = Some((dialog.generation - 1, rx));
        dialog.changed_at = None;
        dialog.poll(&ctx);
        assert!(
            dialog.error.is_none(),
            "obsolete worker disconnect must not set dialog error"
        );
        assert!(dialog.running.is_none());

        // Simulate the current worker disconnecting: MUST set localized error.
        let (tx, rx) = mpsc::channel();
        drop(tx);
        dialog.running = Some((dialog.generation, rx));
        dialog.poll(&ctx);
        assert!(
            dialog.error.is_some(),
            "current worker disconnect must report an error instead of hanging"
        );

        Ok(())
    }

    #[test]
    fn frames_read_cached_losses_without_recomputing_them() -> io::Result<()> {
        let ctx = egui::Context::default();
        let mut doc = Document::new(4, 4)?;
        doc.set_pixel(0, 0, 0, Pixel([100, 120, 140, 128]))?;
        let calls = Arc::new(AtomicUsize::new(0));
        let format = SaveFormat::of(Arc::new(Spy {
            calls: Arc::clone(&calls),
            loss: Loss::Lossy,
        }));
        let mut dialog =
            SaveOptionsDialog::new(PathBuf::from("out.spy"), format, false, &doc, &ctx);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(dialog.cached_losses, vec![Loss::Lossy]);

        let checker = checker(&ctx);
        for frame_index in 0..4 {
            frame(
                &ctx,
                &mut dialog,
                &checker,
                f64::from(frame_index) * 0.05,
                Vec::new(),
            );
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "later frames must read the cached losses, not call the codec again"
        );
        Ok(())
    }

    #[test]
    fn option_and_format_changes_refresh_losses_once() -> io::Result<()> {
        let ctx = egui::Context::default();
        let mut doc = Document::new(4, 4)?;
        doc.set_pixel(0, 0, 0, Pixel([100, 120, 140, 128]))?;
        let calls = Arc::new(AtomicUsize::new(0));
        let mut dialog = SaveOptionsDialog::new(
            PathBuf::from("out.spy"),
            SaveFormat::of(Arc::new(Spy {
                calls: Arc::clone(&calls),
                loss: Loss::Lossy,
            })),
            false,
            &doc,
            &ctx,
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(dialog.cached_losses, vec![Loss::Lossy]);

        // An option change in the dialog refreshes the losses for the new
        // options once, not once per refresh path.
        let checker = checker(&ctx);
        frame(&ctx, &mut dialog, &checker, 0.0, Vec::new());
        let mut time = 0.05;
        let mut toggled = false;
        for _ in 0..12 {
            for pressed in [true, false] {
                frame(
                    &ctx,
                    &mut dialog,
                    &checker,
                    time,
                    vec![key_event(egui::Key::Tab, pressed)],
                );
                time += 0.05;
            }
            for pressed in [true, false] {
                frame(
                    &ctx,
                    &mut dialog,
                    &checker,
                    time,
                    vec![key_event(egui::Key::Space, pressed)],
                );
                time += 0.05;
            }
            if dialog.format.options.toggle("lossless")? {
                toggled = true;
                break;
            }
        }
        assert!(toggled, "keyboard navigation reaches the lossless toggle");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "one option change refreshes the losses once"
        );
        assert!(dialog.cached_losses.is_empty());

        // A format change refreshes them again, for the new codec.
        dialog.format = SaveFormat::of(Arc::new(Spy {
            calls: Arc::clone(&calls),
            loss: Loss::Metadata,
        }));
        dialog.format_changed(time);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            3,
            "one format change refreshes the losses once"
        );
        assert_eq!(dialog.cached_losses, vec![Loss::Metadata]);
        Ok(())
    }
}
