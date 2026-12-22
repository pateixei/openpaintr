use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use eframe::egui::{TextureHandle, TextureOptions};
use openpaintr_codecs::{Codec, Loss, OptionKind, Options, Value};
use openpaintr_core::{Document, Pixel, ThumbnailGrid};
use openpaintr_engine::files::SaveFormat;

use super::{escaped, format_bytes, modal};
use crate::background::{BackgroundTask, TaskPoll};
use crate::color_view::DisplayTransform;
use crate::dialog_chrome::{Button, Chrome};
use crate::i18n::{self, text as tr};
#[cfg(test)]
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

/// Whether writing to `path` may replace an existing file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritePolicy {
    /// Target did not exist when checked; write with `replace = false`.
    CreateNew,
    /// Target existed and replacement was explicitly confirmed (OS dialog for
    /// the original path, or the confirmation checkbox).
    ReplacementAuthorized,
    /// Target exists (or could not be stat'd) and replacement is NOT confirmed;
    /// Save is disabled and `write_to_disk` refuses to overwrite.
    ReplacementPending,
}

/// Outcome of [`SaveOptionsDialog::write_to_disk`].
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    Written,
    NeedsConfirmation,
}

/// Computes the initial write policy using `symlink_metadata` (never `exists()`).
pub fn initial_write_policy(path: &Path, confirmed_by_os_dialog: bool) -> WritePolicy {
    match std::fs::symlink_metadata(path) {
        Ok(_) if confirmed_by_os_dialog => WritePolicy::ReplacementAuthorized,
        Ok(_) => WritePolicy::ReplacementPending,
        Err(error) if error.kind() == io::ErrorKind::NotFound => WritePolicy::CreateNew,
        Err(_) => WritePolicy::ReplacementPending,
    }
}

pub struct SaveOptionsDialog {
    pub tab: usize,
    pub path: PathBuf,
    pub format: SaveFormat,
    /// Every format the dialog may switch to; never empty.
    offered: Vec<Arc<dyn Codec>>,
    /// The options each format was last given, kept across format switches.
    saved_options: HashMap<&'static str, Options>,
    /// The path the dialog opened with, and its format.
    original_path: PathBuf,
    original_codec_id: &'static str,
    /// The policy the target had when the dialog opened.
    original_write_policy: WritePolicy,
    /// Whether the write may replace the target right now.
    pub write_policy: WritePolicy,
    /// Whether the confirmation checkbox is drawn.
    show_overwrite_checkbox: bool,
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
    running: Option<(u64, BackgroundTask<Estimate>)>,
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
        offered: Vec<Arc<dyn Codec>>,
        initial_policy: WritePolicy,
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
        let mut offered = offered;
        if offered.is_empty() {
            offered.push(Arc::clone(&format.codec));
        }
        let original_codec_id = format.codec.format().id;
        let mut dialog = Self {
            tab: 0,
            path: path.clone(),
            format,
            offered,
            saved_options: HashMap::new(),
            original_path: path,
            original_codec_id,
            original_write_policy: initial_policy,
            write_policy: initial_policy,
            show_overwrite_checkbox: initial_policy == WritePolicy::ReplacementPending,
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

    /// The formats the dialog offers, the current one among them.
    pub fn offered(&self) -> &[Arc<dyn Codec>] {
        &self.offered
    }

    /// Switches to the offered format `codec_id`, keeping the options each
    /// format was last given, and retargets the path at the original name.
    /// An id that is not offered changes nothing.
    pub fn select_format(&mut self, codec_id: &'static str, now: f64) {
        if self.format.codec.format().id == codec_id {
            return;
        }
        let Some(found) = self
            .offered
            .iter()
            .find(|codec| codec.format().id == codec_id)
        else {
            return;
        };
        let target = Arc::clone(found);
        self.saved_options
            .insert(self.format.codec.format().id, self.format.options.clone());
        let options = self
            .saved_options
            .get(codec_id)
            .cloned()
            .unwrap_or_else(|| Options::defaults(target.options()));
        self.format = SaveFormat {
            codec: Arc::clone(&target),
            options,
        };
        // The path follows the original name, never the format chosen before.
        self.path = if codec_id == self.original_codec_id {
            self.original_path.clone()
        } else {
            match target.format().extensions.first() {
                Some(extension) => self.original_path.with_extension(extension),
                None => self.original_path.clone(),
            }
        };
        let confirmed = self.original_write_policy == WritePolicy::ReplacementAuthorized;
        self.write_policy = if self.path == self.original_path {
            initial_write_policy(&self.path, confirmed)
        } else {
            initial_write_policy(&self.path, false)
        };
        self.show_overwrite_checkbox = self.write_policy == WritePolicy::ReplacementPending;
        self.format_changed(now);
        self.preview = None;
    }

    /// Size of the current format's encoding, once estimated.
    #[cfg(test)]
    pub fn encoded_len(&self) -> Option<usize> {
        self.encoded.as_ref().map(Vec::len)
    }

    pub fn is_project(&self) -> bool {
        self.format.codec.format().keeps_document()
    }

    /// The immutable document used by an asynchronous save.
    pub(crate) fn document_snapshot(&self) -> Option<Arc<Document>> {
        self.snapshot.clone()
    }

    /// Puts the dialog back after another process created the target.
    pub(crate) fn mark_overwrite_pending(&mut self) {
        self.write_policy = WritePolicy::ReplacementPending;
        self.show_overwrite_checkbox = true;
        self.error = None;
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
        if let Some((_, task)) = &self.running
            && !task.is_cancelled()
        {
            task.cancel();
        }
        self.changed_at = Some(now);
        self.refresh_losses();
        self.encoded = None;
        self.error = None;
    }

    fn start_estimate(&mut self, ctx: &egui::Context) {
        let Some(document) = self.snapshot.clone() else {
            return;
        };
        let format = self.format.clone();
        let keeps_profile = !self.cached_losses.contains(&Loss::ColorProfile);
        let task = BackgroundTask::spawn("save-estimate", ctx.clone(), move |_| {
            estimate(&format, &document, keeps_profile)
        });
        if let Some(error) = task.spawn_error() {
            self.error = Some(i18n::error_message(&io::Error::other(error.to_owned())));
        } else {
            self.running = Some((self.generation, task));
        }
        self.changed_at = None;
    }

    /// Collects a finished estimate and starts the next one when due.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some((generation, mut task)) = self.running.take() {
            match task.poll() {
                TaskPoll::Running => self.running = Some((generation, task)),
                TaskPoll::Done(estimate) => {
                    if generation == self.generation {
                        self.apply(ctx, estimate);
                    }
                }
                TaskPoll::Cancelled => {}
                TaskPoll::Failed(error) => {
                    if generation == self.generation {
                        self.error =
                            Some(if error.as_str() == "background task exited unexpectedly" {
                                tr("operation-failed").to_owned()
                            } else {
                                error
                            });
                    }
                }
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
            let offered = self.offered();
            if offered.len() > 1 {
                let current = self.format.codec.format().id;
                let mut selected_index = offered
                    .iter()
                    .position(|codec| codec.format().id == current)
                    .unwrap_or(0);
                let indices: Vec<usize> = (0..offered.len()).collect();
                if enum_combo_box(
                    ui,
                    egui::ComboBox::new("save_format", tr("format")),
                    &mut selected_index,
                    &indices,
                    |index| tr(self.offered()[index].format().name_key),
                ) {
                    let codec_id = offered[selected_index].format().id;
                    let now = ui.input(|input| input.time);
                    self.select_format(codec_id, now);
                    changed = true;
                }
            }
            if save_options(ui, &mut self.format) {
                let now = ui.input(|input| input.time);
                self.format_changed(now);
                changed = true;
            }
            for loss in &self.cached_losses {
                ui.colored_label(ui.visuals().warn_fg_color, tr(loss.message().key));
            }

            if self.show_overwrite_checkbox {
                let mut confirmed = self.write_policy == WritePolicy::ReplacementAuthorized;
                if ui
                    .checkbox(&mut confirmed, tr("confirm-overwrite"))
                    .changed()
                {
                    self.write_policy = if confirmed {
                        WritePolicy::ReplacementAuthorized
                    } else {
                        WritePolicy::ReplacementPending
                    };
                }
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[
                    Button::new(tr("cancel")),
                    Button::primary(tr("save")).enabled(
                        self.error.is_none()
                            && self.write_policy != WritePolicy::ReplacementPending,
                    ),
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

    /// Writes the file, or reports that replacing it still needs confirming.
    #[cfg(test)]
    pub fn write_to_disk(&mut self) -> io::Result<WriteOutcome> {
        if self.write_policy == WritePolicy::ReplacementPending {
            return Ok(WriteOutcome::NeedsConfirmation);
        }
        let replace = self.write_policy == WritePolicy::ReplacementAuthorized;
        let result = if let Some(encoded) = self.encoded.clone() {
            atomic_write_user_file(&self.path, &encoded, replace)
        } else {
            // Saved before the estimate finished: encode now.
            let document = self
                .snapshot
                .as_ref()
                .ok_or_else(openpaintr_core::out_of_memory)?;
            atomic_write_user_file(&self.path, &self.format.encode(document)?, replace)
        };
        match result {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && !replace => {
                // The file appeared since the dialog opened.
                self.write_policy = WritePolicy::ReplacementPending;
                self.show_overwrite_checkbox = true;
                self.error = None;
                Ok(WriteOutcome::NeedsConfirmation)
            }
            result => result.map(|()| WriteOutcome::Written),
        }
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
    use std::sync::mpsc;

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
        let jxl_codec = Arc::clone(&jxl.codec);
        let mut dialog = SaveOptionsDialog::new(
            PathBuf::from("out.jxl"),
            jxl,
            vec![jxl_codec],
            WritePolicy::CreateNew,
            &doc,
            &ctx,
        );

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
        dialog.running = Some((dialog.generation - 1, BackgroundTask::from_receiver(rx)));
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
        dialog.running = Some((dialog.generation, BackgroundTask::from_receiver(rx)));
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
        let spy_codec = Arc::clone(&format.codec);
        let mut dialog = SaveOptionsDialog::new(
            PathBuf::from("out.spy"),
            format,
            vec![spy_codec],
            WritePolicy::CreateNew,
            &doc,
            &ctx,
        );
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
        let spy = SaveFormat::of(Arc::new(Spy {
            calls: Arc::clone(&calls),
            loss: Loss::Lossy,
        }));
        let spy_codec = Arc::clone(&spy.codec);
        let mut dialog = SaveOptionsDialog::new(
            PathBuf::from("out.spy"),
            spy,
            vec![spy_codec],
            WritePolicy::CreateNew,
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

    /// The formats the dialog offers, from the built-in registry.
    fn shared(ids: &[&str]) -> Vec<Arc<dyn Codec>> {
        let registry = Registry::builtin();
        ids.iter().filter_map(|id| registry.shared(id)).collect()
    }

    fn document_of_size(width: u32, height: u32) -> io::Result<Document> {
        let mut document = Document::new(width, height)?;
        document.fill_layer(0, Pixel([10, 20, 30, 255]))?;
        Ok(document)
    }

    #[test]
    fn switching_format_retargets_the_path_and_writes_the_chosen_format() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let ctx = egui::Context::default();
        let document = document_of_size(8, 8)?;
        let offered = shared(&["openpaintr.pdn", "openpaintr.png", "openpaintr.jpeg"]);
        let first = Arc::clone(&offered[0]);
        let mut dialog = SaveOptionsDialog::new(
            directory.path().join("picture.pdn"),
            SaveFormat::of(first),
            offered.clone(),
            WritePolicy::CreateNew,
            &document,
            &ctx,
        );
        assert_eq!(dialog.path, directory.path().join("picture.pdn"));
        assert_eq!(dialog.cached_losses, Vec::new());

        dialog.select_format("openpaintr.jpeg", 1.0);
        // The path takes the first extension the format offers.
        assert_eq!(dialog.path, directory.path().join("picture.jpg"));
        assert_eq!(dialog.format.codec.format().id, "openpaintr.jpeg");
        assert!(
            dialog.cached_losses.contains(&Loss::Lossy),
            "the other format's options are shown: {:?}",
            dialog.cached_losses
        );
        // The options of the format the dialog switched to are its own.
        let specs = dialog.format.codec.options();
        assert!(specs.iter().any(|spec| spec.key == "quality"));
        assert!(
            dialog
                .offered()
                .iter()
                .any(|codec| codec.format().id == "openpaintr.jpeg")
        );
        assert_eq!(dialog.write_to_disk()?, WriteOutcome::Written);

        // What it wrote is the file the chosen codec reads back.
        let opened = openpaintr_engine::files::read_document(
            &Registry::builtin(),
            &directory.path().join("picture.jpg"),
        )?;
        assert!(!opened.project);
        assert_eq!(opened.document.dimensions(), (8, 8));
        // The format it started from wrote nothing of its own.
        assert!(!directory.path().join("picture.pdn").exists());
        Ok(())
    }

    #[test]
    fn returning_to_a_format_restores_its_options_and_ignores_a_stale_estimate() -> io::Result<()> {
        let ctx = egui::Context::default();
        let document = document_of_size(4, 4)?;
        let calls = Arc::new(AtomicUsize::new(0));
        let spy = SaveFormat::of(Arc::new(Spy {
            calls: Arc::clone(&calls),
            loss: Loss::Lossy,
        }));
        let spy_codec = Arc::clone(&spy.codec);
        let png = SaveFormat::new(&Registry::builtin(), "openpaintr.png")?;
        let mut dialog = SaveOptionsDialog::new(
            PathBuf::from("out.spy"),
            spy,
            vec![Arc::clone(&spy_codec), Arc::clone(&png.codec)],
            WritePolicy::CreateNew,
            &document,
            &ctx,
        );
        dialog.format.options.set(
            dialog.format.codec.options(),
            "lossless",
            Value::Toggle(true),
        )?;
        assert!(dialog.format.options.toggle("lossless")?);
        let stale = dialog.generation;

        dialog.select_format("openpaintr.png", 2.0);
        assert_eq!(dialog.path, PathBuf::from("out.png"));
        assert!(
            dialog.format.options.get("lossless").is_none(),
            "the other format shows its own options"
        );
        assert!(!dialog.cached_losses.contains(&Loss::Lossy));

        dialog.select_format("test.spy", 3.0);
        assert_eq!(dialog.path, PathBuf::from("out.spy"));
        assert!(
            dialog.format.options.toggle("lossless")?,
            "the options edited for the first format come back"
        );

        // An estimate from a format the dialog has left is not applied.
        let (sender, receiver) = mpsc::channel();
        sender
            .send(Estimate {
                bytes: Ok(vec![1, 2, 3]),
                preview: None,
            })
            .ok();
        dialog.running = Some((stale, BackgroundTask::from_receiver(receiver)));
        dialog.poll(&ctx);
        assert_eq!(dialog.encoded, None, "a stale estimate is dropped");
        assert!(dialog.error.is_none());
        assert!(dialog.running.is_none());
        Ok(())
    }

    #[test]
    fn an_existing_file_is_replaced_only_once_replacement_is_confirmed() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let ctx = egui::Context::default();
        let document = document_of_size(4, 4)?;
        let path = directory.path().join("out.spy");
        std::fs::write(&path, b"keep me")?;
        let spy = SaveFormat::of(Arc::new(Spy {
            calls: Arc::new(AtomicUsize::new(0)),
            loss: Loss::Lossy,
        }));
        let spy_codec = Arc::clone(&spy.codec);
        let mut dialog = SaveOptionsDialog::new(
            path.clone(),
            spy,
            vec![Arc::clone(&spy_codec)],
            initial_write_policy(&path, false),
            &document,
            &ctx,
        );
        assert_eq!(dialog.write_policy, WritePolicy::ReplacementPending);
        assert!(dialog.show_overwrite_checkbox);
        assert_eq!(dialog.write_to_disk()?, WriteOutcome::NeedsConfirmation);
        assert_eq!(std::fs::read(&path)?, b"keep me");

        dialog.write_policy = WritePolicy::ReplacementAuthorized;
        assert_eq!(dialog.write_to_disk()?, WriteOutcome::Written);
        assert_eq!(std::fs::read(&path)?, b"spy");
        Ok(())
    }

    #[test]
    fn a_file_created_after_the_dialog_opened_needs_confirmation() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let ctx = egui::Context::default();
        let document = document_of_size(4, 4)?;
        let path = directory.path().join("out.spy");
        let spy = SaveFormat::of(Arc::new(Spy {
            calls: Arc::new(AtomicUsize::new(0)),
            loss: Loss::Lossy,
        }));
        let spy_codec = Arc::clone(&spy.codec);
        let mut dialog = SaveOptionsDialog::new(
            path.clone(),
            spy,
            vec![Arc::clone(&spy_codec)],
            initial_write_policy(&path, true),
            &document,
            &ctx,
        );
        assert_eq!(dialog.write_policy, WritePolicy::CreateNew);
        assert!(!dialog.show_overwrite_checkbox);

        // Someone else's file took its place while the dialog was up.
        std::fs::write(&path, b"someone else")?;
        assert_eq!(dialog.write_to_disk()?, WriteOutcome::NeedsConfirmation);
        assert_eq!(dialog.write_policy, WritePolicy::ReplacementPending);
        assert!(dialog.show_overwrite_checkbox);
        assert_eq!(std::fs::read(&path)?, b"someone else");

        dialog.write_policy = WritePolicy::ReplacementAuthorized;
        assert_eq!(dialog.write_to_disk()?, WriteOutcome::Written);
        assert_eq!(std::fs::read(&path)?, b"spy");
        Ok(())
    }

    #[test]
    fn a_format_that_is_not_offered_changes_nothing_and_paths_keep_their_name() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let ctx = egui::Context::default();
        let document = document_of_size(4, 4)?;
        let offered = shared(&["openpaintr.png", "openpaintr.jpeg"]);
        let path = directory.path().join("photo.JPEG");
        let mut dialog = SaveOptionsDialog::new(
            path.clone(),
            SaveFormat::new(&Registry::builtin(), "openpaintr.jpeg")?,
            offered.clone(),
            WritePolicy::CreateNew,
            &document,
            &ctx,
        );
        let before = dialog.generation;
        dialog.select_format("openpaintr.tiff", 1.0);
        assert_eq!(dialog.generation, before, "an unoffered format is refused");
        assert_eq!(dialog.path, path);
        assert_eq!(dialog.format.codec.format().id, "openpaintr.jpeg");

        dialog.select_format("openpaintr.png", 2.0);
        assert_eq!(dialog.path, directory.path().join("photo.png"));
        dialog.select_format("openpaintr.jpeg", 3.0);
        assert_eq!(dialog.path, path, "the original name and alias come back");

        // A name without an extension takes the first one the format offers,
        // and a name of another format's is not one of the offered ones.
        assert_eq!(
            crate::file_actions::chosen_save_path(PathBuf::from("drawing"), &["png", "jpg"]),
            Some((PathBuf::from("drawing.png"), false))
        );
        assert_eq!(
            crate::file_actions::chosen_save_path(PathBuf::from("a.tiff"), &["png"]),
            None
        );
        Ok(())
    }

    #[test]
    fn a_file_created_between_formats_asks_again_when_returning() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let ctx = egui::Context::default();
        let document = document_of_size(4, 4)?;
        let path = directory.path().join("out.spy");
        let spy = SaveFormat::of(Arc::new(Spy {
            calls: Arc::new(AtomicUsize::new(0)),
            loss: Loss::Lossy,
        }));
        let spy_codec = Arc::clone(&spy.codec);
        let png = SaveFormat::new(&Registry::builtin(), "openpaintr.png")?;
        let mut dialog = SaveOptionsDialog::new(
            path.clone(),
            spy,
            vec![Arc::clone(&spy_codec), Arc::clone(&png.codec)],
            WritePolicy::CreateNew,
            &document,
            &ctx,
        );
        assert_eq!(dialog.original_write_policy, WritePolicy::CreateNew);
        dialog.select_format("openpaintr.png", 1.0);
        assert_eq!(dialog.path, directory.path().join("out.png"));

        // The name the dialog started from is taken by another file.
        std::fs::write(&path, b"someone else")?;
        dialog.select_format("test.spy", 2.0);
        assert_eq!(dialog.path, path);
        assert_eq!(dialog.write_policy, WritePolicy::ReplacementPending);
        assert_ne!(
            dialog.write_policy,
            WritePolicy::ReplacementAuthorized,
            "an authorized replacement of a file that is gone does not carry over"
        );
        assert_eq!(dialog.write_to_disk()?, WriteOutcome::NeedsConfirmation);
        assert_eq!(std::fs::read(&path)?, b"someone else");
        Ok(())
    }
}
