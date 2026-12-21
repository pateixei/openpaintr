//! Opening, importing, saving, and exporting files.

use super::dialogs::{
    LayerAlertDialog, SaveOptionsDialog, WriteOutcome, WritePolicy, initial_write_policy,
};
use super::file_dialog::{Purpose, Request};
use super::i18n::text as tr;
use super::widgets::max_texture_side;
use super::workspace::DocumentTab;
use super::{App, i18n, storage};
use eframe::egui;
use openpaintr_codecs::{Codec, Loss, Options, Registry, keeps, unsupported_format};
use openpaintr_core::{Document, Pixel};
pub(super) use openpaintr_engine::files::has_extension;
use openpaintr_engine::files::{self, Opened, SaveFormat};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

    /// Notes that the active document was saved to `path` in `format`, and
    /// tells whether that file keeps all of it.
    pub(super) fn document_saved(&mut self, path: PathBuf, format: SaveFormat) -> bool {
        let tab = self.tab_mut();
        let kept = keeps(&*format.codec, &tab.editor.document, &format.options).unwrap_or(false);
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

    /// Writes the file of a confirmed save dialog. A file that appeared since
    /// the dialog opened is asked about again, so the dialog stays open.
    pub(super) fn confirm_save(&mut self, mut dialog: SaveOptionsDialog) -> SaveOutcome {
        match dialog.write_to_disk() {
            Ok(WriteOutcome::NeedsConfirmation) => {
                self.save_dialog = Some(dialog);
                SaveOutcome::Pending
            }
            Ok(WriteOutcome::Written) => {
                if dialog.for_document {
                    if dialog.tab < self.tabs.len() {
                        if dialog.tab != self.active_tab {
                            self.active_tab = dialog.tab;
                        }
                        let keeps_document = dialog.is_project();
                        let kept = self.document_saved(dialog.path, dialog.format);
                        self.report_save(kept, keeps_document);
                        return if kept {
                            SaveOutcome::SavedKept
                        } else {
                            SaveOutcome::SavedNotKept
                        };
                    }
                    return SaveOutcome::SavedKept;
                }
                self.report(Ok(()), tr("file-exported"));
                SaveOutcome::SavedKept
            }
            Err(error) => {
                self.report(Err(error), "");
                SaveOutcome::Failed
            }
        }
    }

    /// Confirms a save, showing the layer alert first when the format cannot
    /// keep the document's layers. Nothing is written before that answer.
    pub(super) fn confirm_or_alert_save(&mut self, dialog: SaveOptionsDialog) -> SaveOutcome {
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
        self.confirm_save(dialog)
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
        let mut preserved = preserve_existing
            .then(|| {
                self.notice
                    .clone()
                    .map(|notice| (notice, self.notice_action))
            })
            .flatten();
        for path in paths {
            self.open_path(ctx, path);
            if matches!(self.notice, Some((_, true))) && !matches!(preserved, Some(((_, true), _)))
            {
                preserved = self
                    .notice
                    .clone()
                    .map(|notice| (notice, self.notice_action));
            }
        }
        if let Some(((message, is_error), action)) = preserved {
            self.show_notice(message, is_error, action);
        }
    }

    pub(super) fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        let result = (|| {
            let Opened {
                document,
                project,
                format,
                losses,
            } = open_document(&self.formats, &path)?;
            let (width, height) = document.dimensions();
            let limit = max_texture_side(ctx);
            if (width.max(height) as usize) > limit {
                return Err(io::Error::other(i18n::format("canvas-limit", &[&limit])));
            }
            let name = display_name(&path);
            // A file is saved back to when it keeps documents, or when its
            // name says what it holds and nothing of it was left out.
            let named =
                named_format(&self.formats, &path).is_some_and(|codec| codec.format().id == format);
            let stored_path = (project || (named && losses.is_empty())).then(|| path.clone());
            self.recent.push(path);
            self.open_in_new_tab(document, name, stored_path);
            Ok(losses)
        })();
        match result {
            Ok(losses) => {
                let mut logical = i18n::logical_text("file-opened").to_owned();
                let lost = losses_logical(&losses);
                if !lost.is_empty() {
                    logical.push(' ');
                    logical.push_str(&lost);
                }
                let message = i18n::display(&logical);
                self.report(Ok(()), &message);
            }
            Err(error) => self.report(Err(error), ""),
        }
    }

    pub(super) fn import_layer_from_file(&mut self, ctx: &egui::Context) {
        let request = image_request(&self.formats, tr("import-layer-file"));
        self.ask_for_file(ctx, Purpose::ImportLayer, request);
    }

    pub(super) fn import_layer(&mut self, ctx: &egui::Context, path: &Path) {
        let mut lost = String::new();
        let mut converted = false;
        let result = (|| {
            let Opened {
                document: imported,
                losses,
                ..
            } = open_document(&self.formats, path)?;
            lost = losses_logical(&losses);
            let cur = self.tab().editor.document.dimensions();
            let imp = imported.dimensions();
            let limit = max_texture_side(ctx);
            if (cur.0.max(imp.0).max(cur.1.max(imp.1)) as usize) > limit {
                return Err(io::Error::other(i18n::format("canvas-limit", &[&limit])));
            }
            converted = self.tab_mut().editor.import_document_layers(imported)?;
            Ok(())
        })();
        let imported = result.is_ok();
        self.finish_geometry(result);
        if imported && !lost.is_empty() {
            self.show_notice(i18n::display(&lost).into_owned(), false, None);
        } else if imported && converted {
            self.show_notice(tr("color-profile-converted-import").into(), false, None);
        }
    }

    /// **Save** and **Save As**. Returns what came of it; otherwise a dialog
    /// may be open.
    ///
    /// **Save** writes at once to a file that keeps documents, or to one saved
    /// from here whose options still keep all of the document. Otherwise it
    /// shows the options and what would be lost before replacing the file.
    pub(super) fn save_project(&mut self, ctx: &egui::Context, save_as: bool) -> SaveOutcome {
        self.flush_edits();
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
                        // The file is there: replacing it is confirmed in the dialog.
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
        let result = format.and_then(|format| {
            let document = &self.tab().editor.document;
            storage::atomic_write_user_file(&path, &format.encode(document)?, true)?;
            Ok(format)
        });
        match result {
            Ok(format) => {
                let keeps_document = format.codec.format().keeps_document();
                // Saved without a dialog, what the dialog would say of the file is
                // said here: what it hides first.
                let losses = format
                    .codec
                    .losses(&self.tab().editor.document, &format.options);
                let said = [Loss::CutEdge, Loss::MergeMode]
                    .into_iter()
                    .filter(|loss| losses.contains(loss))
                    .map(|loss| tr(loss.message().key))
                    .collect::<Vec<_>>()
                    .join(" ");
                let kept = self.document_saved(path, format);
                self.report_save(kept, keeps_document);
                if !said.is_empty() {
                    self.report(Ok(()), &said);
                }
                if kept {
                    SaveOutcome::SavedKept
                } else {
                    SaveOutcome::SavedNotKept
                }
            }
            Err(error) => {
                self.report(Err(error), "");
                SaveOutcome::Failed
            }
        }
    }

    pub(super) fn export(&mut self, ctx: &egui::Context) {
        self.flush_edits();
        self.prompt_save_options(ctx, SaveAim::Export);
    }
}
