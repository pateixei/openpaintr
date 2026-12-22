//! Opening, importing, saving, and exporting files.

use super::background::TaskPoll;
use super::dialogs::{LayerAlertDialog, SaveOptionsDialog, WritePolicy, initial_write_policy};
use super::file_dialog::{Purpose, Request};
use super::file_io::{FileIoResult, FileIoTask};
use super::i18n::text as tr;
#[cfg(test)]
use super::storage;
use super::widgets::max_texture_side;
use super::workspace::DocumentTab;
use super::{App, i18n};
use eframe::egui;
use openpaintr_codecs::{Codec, Loss, Options, Registry, keeps, unsupported_format};
use openpaintr_core::{Document, Pixel};
#[cfg(test)]
use openpaintr_engine::files;
pub(super) use openpaintr_engine::files::has_extension;
use openpaintr_engine::files::{Opened, SaveFormat};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The choices of files to open: each label and its extensions.
pub(super) fn open_filters(formats: &Registry) -> Vec<(&str, Vec<&str>)> {
    let all = formats
        .readable()
        .flat_map(|codec| codec.format().extensions.iter().copied())
        .collect();
    // Then each format, the last registered first.
    let mut each: Vec<_> = formats
        .readable()
        .map(|codec| {
            let format = codec.format();
            (tr(format.name_key), format.extensions.to_vec())
        })
        .collect();
    each.reverse();
    std::iter::once((tr("supported-files"), all))
        .chain(each)
        .collect()
}

/// The extensions as the system's file dialog matches them in either case.
pub(super) fn filter_patterns(extensions: &[&str]) -> Vec<String> {
    extensions
        .iter()
        .map(|extension| super::platform::dialog_pattern(extension))
        .collect()
}

/// The dialog that asks for an image to open.
pub(super) fn image_request(formats: &Registry, title: &str) -> Request {
    Request {
        title: title.to_owned(),
        filters: open_filters(formats)
            .into_iter()
            .map(|(label, extensions)| (label.to_owned(), filter_patterns(&extensions)))
            .collect(),
        save_name: None,
    }
}

/// The path to save to, from the one chosen in a dialog for files ending in one
/// of `extensions`, and whether replacing an existing file still needs
/// confirmation. The first extension is added if there is none; `None` for
/// another one.
pub(super) fn chosen_save_path(mut path: PathBuf, extensions: &[&str]) -> Option<(PathBuf, bool)> {
    let extension_added = path.extension().is_none();
    if extension_added {
        path.set_extension(extensions.first()?);
    }
    // The dialog confirmed only the name as chosen.
    extensions
        .iter()
        .any(|extension| has_extension(&path, extension))
        .then(|| {
            let needs_confirm = extension_added && std::fs::symlink_metadata(&path).is_ok();
            (path, needs_confirm)
        })
}

/// The formats that **Save** offers, or else those that export.
pub(super) fn save_formats(formats: &Registry, project: bool) -> impl Iterator<Item = &dyn Codec> {
    formats
        .writable()
        .filter(move |codec| codec.format().keeps_document() == project)
}

/// What a save is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SaveAim {
    /// The document gets a new file, in any format.
    SaveAs,
    /// The document gets a new file that keeps all of it.
    Document,
    /// A copy in a format that does not keep documents; nothing else changes.
    Export,
}

/// The formats offered for `aim`: those that keep documents first.
pub(super) fn offered_formats(formats: &Registry, aim: SaveAim) -> Vec<&dyn Codec> {
    let keeping = save_formats(formats, true);
    match aim {
        SaveAim::SaveAs => keeping.chain(save_formats(formats, false)).collect(),
        SaveAim::Document => keeping.collect(),
        SaveAim::Export => save_formats(formats, false).collect(),
    }
}

/// Result of a save attempt, used by the close flow without boolean ambiguity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SaveOutcome {
    Pending,
    SavedKept,
    SavedNotKept,
    Cancelled,
    Failed,
}

/// Whether a save wrote its file, whatever the file kept of the document.
pub(super) fn written(outcome: SaveOutcome) -> bool {
    matches!(outcome, SaveOutcome::SavedKept | SaveOutcome::SavedNotKept)
}

impl std::fmt::Display for SaveOutcome {
    /// Says whether the file was written, as the boolean it replaced did.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", written(*self))
    }
}

/// Whether saving a document in `codec` should show the multi-layer alert.
/// Never triggered for Export (`for_document == false`).
pub(super) fn needs_layer_alert(
    for_document: bool,
    document: &Document,
    codec: &dyn Codec,
) -> bool {
    for_document && document.layer_count() > 1 && !codec.format().capabilities.layers
}

/// The writable format that the name of `path` asks for.
fn named_format<'a>(formats: &'a Registry, path: &Path) -> Option<&'a dyn Codec> {
    formats.writable().find(|codec| {
        let extensions = codec.format().extensions;
        extensions
            .iter()
            .any(|extension| has_extension(path, extension))
    })
}

/// The format of the project file at `path`: that of its name if it keeps
/// documents, and otherwise the first that does.
fn project_format(formats: &Registry, path: &Path) -> io::Result<SaveFormat> {
    let named = save_formats(formats, true).find(|codec| {
        let extensions = codec.format().extensions;
        extensions
            .iter()
            .any(|extension| has_extension(path, extension))
    });
    let codec = named
        .or_else(|| save_formats(formats, true).next())
        .and_then(|codec| formats.shared(codec.format().id));
    codec.map(SaveFormat::of).ok_or_else(unsupported_format)
}

pub(super) fn new_document(width: u32, height: u32) -> io::Result<Document> {
    let mut document = Document::new(width, height)?;
    document.set_layer_name(0, i18n::logical_text("background"))?;
    document.fill_layer(0, Pixel([255, 255, 255, 255]))?;
    Ok(document)
}

#[cfg(test)]
pub(super) fn open_document(formats: &Registry, path: &Path) -> io::Result<Opened> {
    let mut opened = files::read_document(formats, path)?;
    if !opened.project {
        opened
            .document
            .set_layer_name(0, i18n::logical_text("background"))?;
    }
    Ok(opened)
}

/// What the interface says a file lost on opening; empty when nothing.
fn losses_logical(losses: &[Loss]) -> String {
    let texts: Vec<_> = losses
        .iter()
        .map(|loss| i18n::logical_text(loss.message().key))
        .collect();
    texts.join(" ")
}

pub(super) fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
pub(super) fn write_project_atomically(
    formats: &Registry,
    document: &Document,
    path: &Path,
    replace: bool,
) -> io::Result<()> {
    let bytes = project_format(formats, path)?.encode(document)?;
    storage::atomic_write_bytes(path, &bytes, replace)
}

impl App {
    /// Whether the file that **Save** writes for `tab` keeps all of its
    /// document. A tab without a file has none that does not.
    pub(super) fn file_keeps(&self, tab: &DocumentTab) -> bool {
        let Some(path) = &tab.project_path else {
            return true;
        };
        let Some(codec) = named_format(&self.formats, path) else {
            return true;
        };
        let defaults;
        let options = match &tab.save_options {
            Some(format) if format.codec.format().id == codec.format().id => &format.options,
            _ => {
                defaults = Options::defaults(codec.options());
                &defaults
            }
        };
        // If it cannot be told, the document is offered a file that keeps it.
        keeps(codec, &tab.editor.document, options).unwrap_or(false)
    }

    /// Installs an already-computed save result without recompositing the
    /// document on the interface thread.
    pub(super) fn document_saved_with_kept(
        &mut self,
        path: PathBuf,
        format: SaveFormat,
        kept: bool,
    ) -> bool {
        let tab = self.tab_mut();
        tab.name = display_name(&path);
        tab.project_path = Some(path.clone());
        tab.save_options = Some(format);
        if kept {
            tab.editor.mark_saved();
        } else {
            tab.editor.mark_not_kept();
        }
        self.recent.push(path);
        kept
    }

    /// Reports a save of the active document.
    pub(super) fn report_save(&mut self, kept: bool, keeps_document: bool) {
        let key = if keeps_document {
            "project-saved"
        } else if kept {
            "file-saved"
        } else {
            "file-saved-flat"
        };
        self.report(Ok(()), tr(key));
    }

    /// The formats offered for `aim` in the active document, the one to propose
    /// first.
    fn offered_for<'a>(&self, formats: &'a Registry, aim: SaveAim) -> Vec<&'a dyn Codec> {
        let mut offered = offered_formats(formats, aim);
        // The format of the document's file is proposed again.
        if aim == SaveAim::SaveAs
            && let Some(path) = &self.tab().project_path
            && let Some(current) = named_format(formats, path)
        {
            let id = current.format().id;
            offered.sort_by_key(|codec| codec.format().id != id);
        }
        offered
    }

    /// Asks where to save for `aim`; the options of the chosen format follow.
    pub(super) fn prompt_save_options(&mut self, ctx: &egui::Context, aim: SaveAim) {
        let title = match aim {
            SaveAim::Export => tr("export-image"),
            SaveAim::SaveAs | SaveAim::Document => tr("save-as"),
        };
        let base = Path::new(self.tab().title())
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_else(|| self.tab().title())
            .to_owned();
        let formats = Arc::clone(&self.formats);
        let offered = self.offered_for(&formats, aim);
        let Some(first) = offered
            .iter()
            .find_map(|codec| codec.format().extensions.first())
        else {
            self.report(Err(unsupported_format()), "");
            return;
        };
        // One filter for every offered format, as the formats are chosen after.
        let all_extensions: Vec<&str> = offered
            .iter()
            .flat_map(|codec| codec.format().extensions.iter().copied())
            .collect();
        let filters = vec![(
            tr("supported-files").to_owned(),
            filter_patterns(&all_extensions),
        )];
        let request = Request {
            title: title.to_owned(),
            filters,
            save_name: Some(format!("{base}.{first}")),
        };
        self.ask_for_file(ctx, Purpose::Save(aim), request);
    }

    /// Opens the options of the format that the name of the chosen `path` asks
    /// for.
    pub(super) fn save_path_chosen(&mut self, ctx: &egui::Context, aim: SaveAim, path: PathBuf) {
        let formats = Arc::clone(&self.formats);
        let offered = self.offered_for(&formats, aim);
        let extensions: Vec<_> = offered
            .iter()
            .flat_map(|codec| codec.format().extensions.iter().copied())
            .collect();
        // Whether the dialog added the extension tells whether it confirmed the name.
        let extension_added = path.extension().is_none();
        let chosen = chosen_save_path(path, &extensions).and_then(|(path, _)| {
            let codec = offered.iter().find(|codec| {
                let own = codec.format().extensions;
                own.iter().any(|extension| has_extension(&path, extension))
            })?;
            Some((formats.shared(codec.format().id)?, path))
        });
        let Some((codec, path)) = chosen else {
            let endings: Vec<_> = extensions.iter().map(|ext| format!(".{ext}")).collect();
            let message = i18n::format("use-extension", &[&endings.join(", ")]);
            let error = io::Error::new(io::ErrorKind::InvalidInput, message);
            self.report(Err(error), "");
            return;
        };
        let offered_shared: Vec<Arc<dyn Codec>> = offered
            .iter()
            .filter_map(|codec| formats.shared(codec.format().id))
            .collect();
        let policy = initial_write_policy(&path, !extension_added);
        self.open_save_options(
            ctx,
            path,
            SaveFormat::of(codec),
            offered_shared,
            policy,
            aim,
        );
    }

    fn open_save_options(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        format: SaveFormat,
        offered: Vec<Arc<dyn Codec>>,
        initial_policy: WritePolicy,
        aim: SaveAim,
    ) {
        let mut dialog = SaveOptionsDialog::new(
            path,
            format,
            offered,
            initial_policy,
            &self.tab().editor.document,
            ctx,
        );
        dialog.tab = self.active_tab;
        dialog.for_document = aim != SaveAim::Export;
        self.save_dialog = Some(dialog);
    }

    /// Starts writing a confirmed save dialog. The dialog stays owned by the
    /// task so an overwrite race can put it back without losing its options.
    pub(super) fn confirm_save(
        &mut self,
        ctx: &egui::Context,
        dialog: SaveOptionsDialog,
    ) -> SaveOutcome {
        if dialog.write_policy == WritePolicy::ReplacementPending {
            self.save_dialog = Some(dialog);
            return SaveOutcome::Pending;
        }
        let Some(snapshot) = dialog.document_snapshot() else {
            self.report(Err(openpaintr_core::out_of_memory()), "");
            return SaveOutcome::Failed;
        };
        let path = dialog.path.clone();
        let format = dialog.format.clone();
        let tab = dialog.tab;
        let for_document = dialog.for_document;
        let replace = dialog.write_policy == WritePolicy::ReplacementAuthorized;
        let task = FileIoTask::save(
            ctx.clone(),
            path,
            format,
            snapshot,
            replace,
            tab,
            for_document,
            false,
            Some(dialog),
        );
        if self.install_file_io(task) {
            SaveOutcome::Pending
        } else {
            SaveOutcome::Failed
        }
    }

    /// Confirms a save, showing the layer alert first when the format cannot
    /// keep the document's layers. Nothing is written before that answer.
    pub(super) fn confirm_or_alert_save(
        &mut self,
        ctx: &egui::Context,
        dialog: SaveOptionsDialog,
    ) -> SaveOutcome {
        if dialog.tab < self.tabs.len()
            && needs_layer_alert(
                dialog.for_document,
                &self.tabs[dialog.tab].editor.document,
                &*dialog.format.codec,
            )
        {
            self.layer_alert = Some(LayerAlertDialog::new(dialog));
            return SaveOutcome::Pending;
        }
        self.confirm_save(ctx, dialog)
    }

    /// Opens the options of the Paint.NET file that keeps what the alert's
    /// format cannot, for the same document under the same name.
    pub(super) fn open_pdn_save_from_alert(
        &mut self,
        ctx: &egui::Context,
        alert: LayerAlertDialog,
    ) -> SaveOutcome {
        let pdn_codec = self.formats.shared("openpaintr.pdn").or_else(|| {
            save_formats(&self.formats, true)
                .next()
                .and_then(|codec| self.formats.shared(codec.format().id))
        });
        let Some(pdn_codec) = pdn_codec else {
            self.report(Err(unsupported_format()), "");
            return SaveOutcome::Failed;
        };
        let pdn_path = alert.dialog.path.with_extension(
            pdn_codec
                .format()
                .extensions
                .first()
                .copied()
                .unwrap_or("pdn"),
        );
        // The new file answers for itself: the flat file's confirmation says
        // nothing about it.
        let pdn_policy = initial_write_policy(&pdn_path, false);
        let offered_document: Vec<Arc<dyn Codec>> =
            offered_formats(&self.formats, SaveAim::Document)
                .iter()
                .filter_map(|codec| self.formats.shared(codec.format().id))
                .collect();
        if alert.dialog.tab < self.tabs.len() && alert.dialog.tab != self.active_tab {
            self.active_tab = alert.dialog.tab;
        }
        self.open_save_options(
            ctx,
            pdn_path,
            SaveFormat::of(pdn_codec),
            offered_document,
            pdn_policy,
            SaveAim::Document,
        );
        SaveOutcome::Pending
    }

    pub(super) fn open_paths(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        preserve_existing: bool,
    ) {
        if paths.is_empty() {
            return;
        }
        if self.file_io.is_none() && self.queued_opens.is_empty() {
            self.file_io_notice = preserve_existing
                .then(|| {
                    self.notice
                        .clone()
                        .map(|(message, is_error)| (message, is_error, self.notice_action))
                })
                .flatten();
        }
        if self.file_io.is_some() {
            self.queued_opens.extend(paths);
            return;
        }
        let mut paths = paths.into_iter();
        if let Some(path) = paths.next() {
            self.open_path(ctx, path);
        }
        self.queued_opens.extend(paths);
    }

    pub(super) fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.file_io.is_some() {
            return;
        }
        let task = FileIoTask::open(
            ctx.clone(),
            Arc::clone(&self.formats),
            path,
            i18n::logical_text("background").to_owned(),
        );
        self.install_file_io(task);
    }

    pub(super) fn import_layer_from_file(&mut self, ctx: &egui::Context) {
        if self.file_io.is_some() {
            return;
        }
        let request = image_request(&self.formats, tr("import-layer-file"));
        self.ask_for_file(ctx, Purpose::ImportLayer, request);
    }

    pub(super) fn import_layer(&mut self, ctx: &egui::Context, path: &Path) {
        if self.file_io.is_some() {
            return;
        }
        self.flush_edits();
        let tab = self.active_tab;
        let current = match self.tab().editor.document.snapshot() {
            Ok(document) => document,
            Err(error) => {
                self.report(Err(error), "");
                return;
            }
        };
        let selected = self.tab().editor.selected;
        let selection = self.tab().editor.selection.clone();
        let limit = max_texture_side(ctx);
        let limit_message = i18n::format("canvas-limit", &[&limit]);
        let task = FileIoTask::import(
            ctx.clone(),
            Arc::clone(&self.formats),
            path.to_path_buf(),
            i18n::logical_text("background").to_owned(),
            current,
            selected,
            selection,
            limit,
            limit_message,
            tab,
        );
        self.install_file_io(task);
    }

    /// **Save** and **Save As**. Returns what came of it; otherwise a dialog
    /// may be open.
    ///
    /// **Save** writes at once to a file that keeps documents, or to one saved
    /// from here whose options still keep all of the document. Otherwise it
    /// shows the options and what would be lost before replacing the file.
    pub(super) fn save_project(&mut self, ctx: &egui::Context, save_as: bool) -> SaveOutcome {
        self.flush_edits();
        if self.file_io.is_some() {
            return SaveOutcome::Pending;
        }
        let Some(path) = self.tab().project_path.clone().filter(|_| !save_as) else {
            self.prompt_save_options(ctx, SaveAim::SaveAs);
            return SaveOutcome::Pending;
        };
        let tab = self.tab();
        let chosen = tab.save_options.clone();
        let format = match named_format(&self.formats, &path) {
            Some(codec) if !codec.format().keeps_document() => {
                let id = codec.format().id;
                let saved = chosen.filter(|format| format.codec.format().id == id);
                let silent = saved.as_ref().is_some_and(|format| {
                    let document = &tab.editor.document;
                    keeps(codec, document, &format.options).unwrap_or(false)
                });
                let format = saved.or_else(|| self.formats.shared(id).map(SaveFormat::of));
                match format {
                    Some(format) if silent => Ok(format),
                    Some(format) => {
                        let offered: Vec<Arc<dyn Codec>> =
                            offered_formats(&self.formats, SaveAim::SaveAs)
                                .iter()
                                .filter_map(|codec| self.formats.shared(codec.format().id))
                                .collect();
                        let policy = initial_write_policy(&path, false);
                        self.open_save_options(ctx, path, format, offered, policy, SaveAim::SaveAs);
                        return SaveOutcome::Pending;
                    }
                    None => Err(unsupported_format()),
                }
            }
            _ => chosen
                .filter(|format| format.codec.format().keeps_document())
                .map_or_else(|| project_format(&self.formats, &path), Ok),
        };
        let format = match format {
            Ok(format) => format,
            Err(error) => {
                self.report(Err(error), "");
                return SaveOutcome::Failed;
            }
        };
        let document = match self.tab().editor.document.snapshot() {
            Ok(document) => document,
            Err(error) => {
                self.report(Err(error), "");
                return SaveOutcome::Failed;
            }
        };
        let tab = self.active_tab;
        let task = FileIoTask::save(
            ctx.clone(),
            path,
            format,
            Arc::new(document),
            true,
            tab,
            true,
            true,
            None,
        );
        if self.install_file_io(task) {
            SaveOutcome::Pending
        } else {
            SaveOutcome::Failed
        }
    }

    /// Runs file work to completion in headless tests and returns its final
    /// save outcome. Production callers only poll once per frame.
    #[cfg(test)]
    pub(super) fn settle_file_io(&mut self, ctx: &egui::Context) -> SaveOutcome {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut outcome = SaveOutcome::Pending;
        while self.file_io.is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "file I/O did not finish"
            );
            if let Some(result) = self.poll_file_io(ctx) {
                outcome = result;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        outcome
    }

    #[cfg(test)]
    pub(super) fn save_project_sync(&mut self, ctx: &egui::Context, save_as: bool) -> SaveOutcome {
        let outcome = self.save_project(ctx, save_as);
        if self.file_io.is_some() {
            self.settle_file_io(ctx)
        } else {
            outcome
        }
    }

    #[cfg(test)]
    pub(super) fn confirm_save_sync(
        &mut self,
        ctx: &egui::Context,
        dialog: SaveOptionsDialog,
    ) -> SaveOutcome {
        let outcome = self.confirm_save(ctx, dialog);
        if self.file_io.is_some() {
            self.settle_file_io(ctx)
        } else {
            outcome
        }
    }

    #[cfg(test)]
    pub(super) fn confirm_or_alert_save_sync(
        &mut self,
        ctx: &egui::Context,
        dialog: SaveOptionsDialog,
    ) -> SaveOutcome {
        let outcome = self.confirm_or_alert_save(ctx, dialog);
        if self.file_io.is_some() {
            self.settle_file_io(ctx)
        } else {
            outcome
        }
    }

    fn install_file_io(&mut self, task: FileIoTask) -> bool {
        if let Some(error) = task.spawn_error().map(str::to_owned) {
            self.show_error(i18n::error_message(&io::Error::other(error)));
            return false;
        }
        self.file_io = Some(task);
        true
    }

    pub(super) fn cancel_file_io(&mut self) {
        if let Some(task) = &self.file_io {
            task.cancel();
        }
    }

    pub(super) fn poll_file_io(&mut self, ctx: &egui::Context) -> Option<SaveOutcome> {
        let mut task = self.file_io.take()?;
        match task.poll() {
            TaskPoll::Running => {
                self.file_io = Some(task);
                ctx.request_repaint_after(Duration::from_millis(50));
                None
            }
            TaskPoll::Cancelled => self.finish_file_io_cancelled(ctx, task),
            TaskPoll::Failed(error) => self.finish_file_io_failed(ctx, task, error),
            TaskPoll::Done(Ok(result)) => self.finish_file_io_done(ctx, task, result),
            TaskPoll::Done(Err(error)) => self.finish_file_io_error(ctx, task, error),
        }
    }

    fn finish_file_io_cancelled(
        &mut self,
        ctx: &egui::Context,
        task: FileIoTask,
    ) -> Option<SaveOutcome> {
        let outcome =
            (task.kind == super::file_io::FileIoKind::Save).then_some(SaveOutcome::Cancelled);
        if outcome.is_some() {
            self.finish_close_save(ctx, SaveOutcome::Cancelled);
        }
        self.open_next_queued(ctx);
        outcome
    }

    fn finish_file_io_failed(
        &mut self,
        ctx: &egui::Context,
        task: FileIoTask,
        error: String,
    ) -> Option<SaveOutcome> {
        let message = if error == "background task exited unexpectedly" {
            tr("operation-failed").to_owned()
        } else {
            error
        };
        self.show_error(message);
        let outcome =
            (task.kind == super::file_io::FileIoKind::Save).then_some(SaveOutcome::Failed);
        if outcome.is_some() {
            self.finish_close_save(ctx, SaveOutcome::Failed);
        }
        self.open_next_queued(ctx);
        outcome
    }

    fn finish_file_io_error(
        &mut self,
        ctx: &egui::Context,
        mut task: FileIoTask,
        error: io::Error,
    ) -> Option<SaveOutcome> {
        if error.kind() == io::ErrorKind::AlreadyExists && task.dialog.is_some() {
            let mut dialog = task.dialog.take().expect("dialog checked above");
            dialog.mark_overwrite_pending();
            self.save_dialog = Some(dialog);
            self.finish_close_save(ctx, SaveOutcome::Pending);
            return (task.kind == super::file_io::FileIoKind::Save).then_some(SaveOutcome::Pending);
        }
        self.report(Err(error), "");
        let outcome =
            (task.kind == super::file_io::FileIoKind::Save).then_some(SaveOutcome::Failed);
        if outcome.is_some() {
            self.finish_close_save(ctx, SaveOutcome::Failed);
        }
        self.open_next_queued(ctx);
        outcome
    }

    fn finish_file_io_done(
        &mut self,
        ctx: &egui::Context,
        task: FileIoTask,
        result: FileIoResult,
    ) -> Option<SaveOutcome> {
        let outcome = match result {
            FileIoResult::Open(opened) => {
                self.complete_open(ctx, task.path, opened);
                None
            }
            FileIoResult::Import(imported) => {
                self.complete_import(task.tab, imported);
                None
            }
            FileIoResult::Save(saved) => Some(self.complete_save(ctx, task, saved)),
        };
        self.open_next_queued(ctx);
        outcome
    }

    fn complete_open(&mut self, ctx: &egui::Context, path: PathBuf, opened: Opened) {
        let Opened {
            document,
            project,
            format,
            losses,
        } = opened;
        let (width, height) = document.dimensions();
        let limit = max_texture_side(ctx);
        if (width.max(height) as usize) > limit {
            self.report(
                Err(io::Error::other(i18n::format("canvas-limit", &[&limit]))),
                "",
            );
            return;
        }
        let name = display_name(&path);
        let named =
            named_format(&self.formats, &path).is_some_and(|codec| codec.format().id == format);
        let stored_path = (project || (named && losses.is_empty())).then(|| path.clone());
        self.recent.push(path);
        self.open_in_new_tab(document, name, stored_path);
        let mut logical = i18n::logical_text("file-opened").to_owned();
        let lost = losses_logical(&losses);
        if !lost.is_empty() {
            logical.push(' ');
            logical.push_str(&lost);
        }
        self.report(Ok(()), &i18n::display(&logical));
    }

    fn complete_import(&mut self, tab: usize, imported: super::file_io::ImportCompletion) {
        if tab >= self.tabs.len() {
            return;
        }
        self.active_tab = tab;
        let result = self.tabs[tab].editor.replace_document_preserving_selection(
            imported.document,
            imported.layer,
            "import-layer",
        );
        let imported_ok = result.is_ok();
        self.finish_geometry(result);
        if imported_ok && !imported.losses.is_empty() {
            self.show_notice(
                i18n::display(&losses_logical(&imported.losses)).into_owned(),
                false,
                None,
            );
        } else if imported_ok && imported.converted {
            self.show_notice(tr("color-profile-converted-import").to_owned(), false, None);
        }
    }

    fn complete_save(
        &mut self,
        ctx: &egui::Context,
        task: FileIoTask,
        saved: super::file_io::SaveCompletion,
    ) -> SaveOutcome {
        let Some(format) = task.format.clone() else {
            return SaveOutcome::Failed;
        };
        let keeps_document = format.codec.format().keeps_document();
        if !task.for_document {
            self.report(Ok(()), tr("file-exported"));
            self.finish_close_save(ctx, SaveOutcome::SavedKept);
            return SaveOutcome::SavedKept;
        }
        if task.tab >= self.tabs.len() {
            self.finish_close_save(ctx, SaveOutcome::Failed);
            return SaveOutcome::Failed;
        }
        self.active_tab = task.tab;
        let kept = self.document_saved_with_kept(task.path, format, saved.kept);
        self.report_save(kept, keeps_document);
        if task.direct_save {
            self.report_save_losses(&saved.losses);
        }
        let outcome = if kept {
            SaveOutcome::SavedKept
        } else {
            SaveOutcome::SavedNotKept
        };
        self.finish_close_save(ctx, outcome);
        outcome
    }

    fn report_save_losses(&mut self, losses: &[Loss]) {
        let said = [Loss::CutEdge, Loss::MergeMode]
            .into_iter()
            .filter(|loss| losses.contains(loss))
            .map(|loss| tr(loss.message().key))
            .collect::<Vec<_>>()
            .join(" ");
        if !said.is_empty() {
            self.report(Ok(()), &said);
        }
    }

    fn open_next_queued(&mut self, ctx: &egui::Context) {
        if self.file_io.is_some()
            || self.pending_close.is_some()
            || self.save_dialog.is_some()
            || self.layer_alert.is_some()
            || self.file_dialog.is_some()
        {
            return;
        }
        if let Some((message, is_error)) = self.notice.clone()
            && is_error
            && !matches!(self.file_io_notice, Some((_, true, _)))
        {
            self.file_io_notice = Some((message, is_error, self.notice_action));
        }
        if self.queued_opens.is_empty() {
            if let Some((message, is_error, action)) = self.file_io_notice.take() {
                self.show_notice(message, is_error, action);
            }
            return;
        }
        if let Some(path) = self.queued_opens.pop_front() {
            self.open_path(ctx, path);
        }
    }

    pub(super) fn export(&mut self, ctx: &egui::Context) {
        self.flush_edits();
        self.prompt_save_options(ctx, SaveAim::Export);
    }
}
