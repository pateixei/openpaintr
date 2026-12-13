//! The OpenPaintR editor window.

#![deny(unsafe_code)]

mod app_settings;
mod background;
mod canvas;
mod clipboard;
mod clipboard_actions;
mod color_profile_dialog;
mod color_view;
mod colors;
mod command_bar;
mod commands;
mod credits;
mod curves_dialog;
mod dialog_chrome;
mod dialogs;
mod file_actions;
mod file_dialog;
mod file_io;
mod flash;
mod font_picker;
mod fonts_loader;
mod frame;
mod geometry_dialogs;
mod glass;
mod history_budget;
mod i18n;
mod icon_atlas;
mod levels_dialog;
mod menus;
mod mouse_shortcuts;
mod operation_ui;
mod panels;
mod platform;
mod plugin_text;
#[cfg(feature = "plugins")]
mod plugins_loader;
mod preferences;
mod preview;
mod printing;
mod renderer;
mod session;
mod session_handles;
mod shortcuts;
mod storage;
mod text_family;
mod theme;
mod thumbnails;
mod tool;
mod tool_defaults;
mod tool_icons;
mod tool_options;
mod tool_settings;
mod tools;
mod transform;
mod view;
mod widgets;
mod window_chrome;
mod workspace;

// The engine's modules, under the names the interface knows them by.
use app_settings::GlobalSettings;
use clipboard_actions::PasteResizeDialog;
use color_profile_dialog::ColorProfileDialog;
use colors::ColorPalette;
use dialogs::{LayerAlertDialog, LayerPropertiesDialog, RecentFiles, SaveOptionsDialog};
use eframe::egui;
use eframe::egui::{ColorImage, Rect, TextureHandle, TextureOptions, TextureWrapMode};
use file_actions::new_document;
use geometry_dialogs::SizeDialog;
use history_budget::HistoryBudget;
use i18n::text as tr;
use openpaintr_codecs::Registry;
use openpaintr_core::{Document, Pixel};
use openpaintr_engine::{
    drag, editor, engine_messages, floating, geometry, gradient_tool, operations, paint,
    render_settings, scripts, selection, text_tool, tolerance, transform_state, vector_tools,
};
use panels::layers::{LayerCard, LayerDrag};
use selection::{Combine, Point, Selection};
use session::ActiveSession;
use shortcuts::{OperationAction, ShortcutDialog, Shortcuts};
use std::io;
use std::sync::Arc;
use text_tool::FontCatalog;
use tool::Tool;
use tool_defaults::ToolDefaults;
use tool_settings::ToolSettings;
use widgets::enum_combo;
use widgets::translated;
use workspace::{DocumentTab, PendingClose};

const APP_NAME: &str = "OpenPaintR";
const CANVAS_ID: &str = "document_canvas";
const LAYERS_ID: &str = "layers_card_focus";
const DEFAULT_SIZE: (u32, u32) = (640, 480);
/// The height of the title bar.
const TITLE_BAR_HEIGHT: f32 = 42.0;
/// The space between floating bars and the window's edges.
#[cfg(test)]
const FLOAT_GAP: i8 = 8;
/// The width of the tool rail, its gap included.
const TOOL_RAIL_WIDTH: f32 = 84.0;
/// The width of the collapsed tool rail, which keeps only its expand button.
const COLLAPSED_TOOL_RAIL_WIDTH: f32 = 46.0;
const DEFAULT_PRIMARY: [u8; 3] = [103, 75, 195];
const DEFAULT_SECONDARY: [u8; 3] = [255, 255, 255];
const MAX_BRUSH_DIAMETER: u32 = 96;
const MAX_OUTLINE_THICKNESS: u32 = 64;

/// Opens the editor and runs it until its window closes, with the renderer
/// chosen in Preferences or the other one when it cannot start.
pub fn run() -> io::Result<()> {
    run_with_files(Vec::new())
}

/// Like [`run`], opening each file in `initial_files` once the editor starts.
pub fn run_with_files(initial_files: Vec<std::path::PathBuf>) -> io::Result<()> {
    let locale = i18n::Locale::load();
    let document = locale.with(|| new_document(DEFAULT_SIZE.0, DEFAULT_SIZE.1))?;
    let settings = GlobalSettings::load();
    let options = || {
        let mut options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_decorations(false)
                .with_transparent(true)
                .with_inner_size([1120.0, 760.0])
                .with_min_inner_size([720.0, 480.0]),
            ..Default::default()
        };
        platform::configure_event_loop(&mut options);
        options
    };
    renderer::run_native(
        APP_NAME,
        settings.renderer,
        options,
        move |creation, failure| {
            Box::new(start(
                creation,
                document,
                settings,
                locale,
                failure,
                initial_files,
            ))
        },
    )
}

/// The editor once its window and renderer exist. `failure` is the renderer
/// that could not start before this one, and why, if one could not.
fn start(
    creation: &eframe::CreationContext<'_>,
    document: Document,
    settings: GlobalSettings,
    locale: i18n::Locale,
    failure: Option<renderer::Failure>,
    initial_files: Vec<std::path::PathBuf>,
) -> App {
    let mut app = App::with_settings(&creation.egui_ctx, document, settings);
    app.history_budget = app.settings.history_memory.budget();
    app.clipboard.attach_window(creation);
    app.renderer = renderer::ActiveRenderer::of(creation);
    app.locale = locale;
    creation.egui_ctx.set_fonts(i18n::fonts(locale));
    app.font_catalog = FontCatalog::preferring(locale.prefers_simplified_chinese());
    // The family saved in the tool defaults wins over the one `text.json`
    // kept; `text.json` stays the fallback for a run that has none.
    app.tool_defaults
        .apply_to(&mut app.tool_settings, text_family::load().as_deref());
    app.locale.with(|| {
        // Set first, so that an error found below replaces it.
        if let Some((failed, why)) = failure {
            let message = i18n::format(renderer::fallback_key(failed), &[&why]);
            app.notice = Some((message, false));
        }
        app.shortcuts = Shortcuts::from_user_files(OperationAction::from_registry(&app.operations));
        if let Some(error) = &app.shortcuts.storage_error {
            let message = i18n::format("shortcuts-error", &[error]);
            app.show_error(message);
        }
        app.recent = RecentFiles::from_user_files();
        app.palette = ColorPalette::from_user_files(DEFAULT_PRIMARY, DEFAULT_SECONDARY);
        // Open initial files on the first frame so `egui_ctx` has received
        // the GPU's real `max_texture_side` instead of its 2048 default.
        app.pending_initial_files = initial_files;
    });
    app
}

struct App {
    locale: i18n::Locale,
    tabs: Vec<DocumentTab>,
    active_tab: usize,
    shortcuts: Shortcuts,
    shortcut_dialog: Option<ShortcutDialog>,
    preferences: Option<preferences::Preferences>,
    /// Whether the Credits window is open.
    credits_open: bool,
    recent: RecentFiles,
    clipboard: clipboard::Clipboard,
    size_dialog: Option<SizeDialog>,
    color_profile_dialog: Option<ColorProfileDialog>,
    save_dialog: Option<SaveOptionsDialog>,
    paste_resize_dialog: Option<PasteResizeDialog>,
    /// The file formats that open and save.
    formats: Arc<Registry>,
    /// Every adjustment and effect.
    operations: Arc<operations::Registry>,
    /// A rebuilt registry staged to replace `operations` at the start of the
    /// next frame, so one frame never observes two registries.
    pending_operations: Option<Arc<operations::Registry>>,
    /// The catalogs of the installed packages, for their entries' text.
    plugin_texts: plugin_text::PluginTexts,
    /// The background load of the installed packages, until its result arrives.
    #[cfg(feature = "plugins")]
    plugin_loader: Option<std::sync::mpsc::Receiver<plugins_loader::Loaded>>,
    /// What Repeat applies again.
    last_operation: Option<operations::LastOperation>,
    layer_dialog: Option<LayerPropertiesDialog>,
    /// Shows the system's file dialogs.
    show_file_dialog: file_dialog::Show,
    file_dialog: Option<file_dialog::Pending>,
    /// The active cancellable open, import, or save operation.
    file_io: Option<file_io::FileIoTask>,
    /// Opens queued while another file operation is running.
    queued_opens: std::collections::VecDeque<std::path::PathBuf>,
    /// An error notice that must survive the remaining queued opens.
    file_io_notice: Option<(String, bool, Option<frame::NoticeAction>)>,
    /// What a dialog starts from: the window it belongs to.
    dialog_base: rfd::AsyncFileDialog,
    dialog_parent_attached: bool,
    palette: ColorPalette,
    colors_open: bool,
    /// The Layers and History dock over the canvas.
    dock: panels::dock::Dock,
    /// The tool rail shows its tools, or only the button that expands it.
    tool_rail_open: bool,
    tool: Tool,
    last_paint_tool: Tool,
    tool_size_popup: bool,
    tool_settings: ToolSettings,
    /// The tool and the options the next start opens with.
    tool_defaults: ToolDefaults,
    font_catalog: FontCatalog,
    font_picker: font_picker::FontPicker,
    /// The installed fonts being found; the result arrives once.
    font_loader: Option<std::sync::mpsc::Receiver<openpaintr_engine::installed_fonts::Discovery>>,
    /// Whether the missing saved family was already reported.
    font_missing_reported: bool,
    settings: GlobalSettings,
    /// The renderer drawing the window, for the Credits window.
    renderer: renderer::ActiveRenderer,
    checker: TextureHandle,
    checker_style: theme::CheckerStyle,
    history_budget: HistoryBudget,
    notice: Option<(String, bool)>,
    notice_action: Option<frame::NoticeAction>,
    error_flash: Option<flash::Flash>,
    pending_close: Option<PendingClose>,
    /// The alert a save in a format that cannot keep layers shows.
    layer_alert: Option<LayerAlertDialog>,
    pending_initial_files: Vec<std::path::PathBuf>,
    new_size: Option<(u32, u32)>,
    allow_close: bool,
    fullscreen: bool,
    observed_fullscreen: Option<bool>,
    color_popup_rect: Option<Rect>,
    layers_clicked: bool,
    layer_drag: Option<LayerDrag>,
    layer_card: LayerCard,
    print_job: Option<std::sync::mpsc::Receiver<printing::PrintResult>>,
    print_preparation: Option<background::BackgroundTask<io::Result<printing::PrintSnapshot>>>,
    print_title: String,
    print_backend: Option<Arc<dyn printing::PrintBackend>>,
}

fn checker_image(style: theme::CheckerStyle) -> ColorImage {
    let (light, dark) = style.colors();
    ColorImage::new([2, 2], vec![light, dark, dark, light])
}

impl App {
    #[cfg(test)]
    fn new(ctx: &egui::Context, document: Document) -> Self {
        Self::with_settings(ctx, document, GlobalSettings::default())
    }

    fn with_settings(ctx: &egui::Context, document: Document, settings: GlobalSettings) -> Self {
        settings.resolved_appearance().apply(ctx);
        let tool_defaults = ToolDefaults::load();
        let checker_style = settings.appearance.checker_style;
        let checker = ctx.load_texture(
            tr("transparency"),
            checker_image(checker_style),
            TextureOptions {
                wrap_mode: TextureWrapMode::Repeat,
                ..TextureOptions::NEAREST
            },
        );
        let operations = Arc::new(operations::Registry::builtin());
        Self {
            locale: i18n::Locale::default(),
            tabs: vec![DocumentTab::new(document, String::new(), None)],
            active_tab: 0,
            shortcuts: Shortcuts::with_operations(OperationAction::from_registry(&operations)),
            shortcut_dialog: None,
            preferences: None,
            credits_open: false,
            recent: RecentFiles::default(),
            clipboard: clipboard::Clipboard::new(),
            size_dialog: None,
            color_profile_dialog: None,
            save_dialog: None,
            paste_resize_dialog: None,
            formats: Arc::new(Registry::builtin()),
            operations,
            pending_operations: None,
            plugin_texts: plugin_text::PluginTexts::default(),
            #[cfg(feature = "plugins")]
            plugin_loader: (!cfg!(test)).then(|| plugins_loader::spawn(ctx.clone())),
            last_operation: None,
            layer_dialog: None,
            show_file_dialog: file_dialog::system(),
            file_dialog: None,
            file_io: None,
            queued_opens: std::collections::VecDeque::new(),
            file_io_notice: None,
            dialog_base: rfd::AsyncFileDialog::new(),
            dialog_parent_attached: false,
            palette: ColorPalette::new(DEFAULT_PRIMARY, DEFAULT_SECONDARY),
            colors_open: false,
            dock: panels::dock::Dock::default(),
            tool_rail_open: true,
            tool: tool_defaults.startup_tool,
            last_paint_tool: tool_defaults.startup_tool,
            tool_size_popup: false,
            tool_settings: {
                let mut tool_settings = ToolSettings::default();
                tool_defaults.apply_to(&mut tool_settings, None);
                tool_settings
            },
            tool_defaults,
            font_catalog: FontCatalog::new(),
            font_picker: font_picker::FontPicker::default(),
            font_loader: (!cfg!(test)).then(|| fonts_loader::spawn(ctx.clone())),
            font_missing_reported: false,
            settings,
            renderer: renderer::ActiveRenderer::default(),
            checker,
            checker_style,
            history_budget: HistoryBudget::default(),
            notice: None,
            notice_action: None,
            error_flash: None,
            pending_close: None,
            layer_alert: None,
            pending_initial_files: Vec::new(),
            new_size: None,
            allow_close: false,
            fullscreen: false,
            observed_fullscreen: None,
            color_popup_rect: None,
            layers_clicked: false,
            layer_drag: None,
            layer_card: LayerCard::default(),
            print_job: None,
            print_preparation: None,
            print_title: String::new(),
            print_backend: None,
        }
    }

    pub(crate) fn active_appearance(&self) -> theme::ResolvedAppearance {
        self.preferences
            .as_ref()
            .map(|preferences| preferences.settings.resolved_appearance())
            .unwrap_or_else(|| self.settings.resolved_appearance())
    }

    pub(crate) fn sync_checker(&mut self, style: theme::CheckerStyle) {
        if self.checker_style == style {
            return;
        }
        self.checker.set(
            checker_image(style),
            TextureOptions {
                wrap_mode: TextureWrapMode::Repeat,
                ..TextureOptions::NEAREST
            },
        );
        self.checker_style = style;
    }

    fn finish_opacity(&mut self) {
        let tab = self.tab_mut();
        if let Some((layer, before)) = tab.opacity_edit.take() {
            tab.editor.record_layer_meta(layer, before, "opacity");
        }
    }

    fn flush_edits(&mut self) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        self.commit_active_session();
    }

    fn finish_change(&mut self, result: io::Result<bool>) {
        if let Err(error) = result {
            self.report(Err(error), "");
        }
    }

    pub(crate) fn clear_notice(&mut self) {
        self.notice = None;
        self.notice_action = None;
    }

    fn report(&mut self, result: io::Result<()>, success: &str) {
        match result {
            Ok(()) if success.is_empty() => self.clear_notice(),
            Ok(()) => self.show_notice(success.into(), false, None),
            Err(error) => self.show_error(i18n::error_message(&error)),
        }
    }

    /// Alerts the user: shows an error in the status bar and flashes it. Every
    /// error goes through here.
    pub(crate) fn show_error(&mut self, message: String) {
        self.show_notice(message, true, None);
    }

    fn combine_selector(&mut self, ui: &mut egui::Ui) {
        enum_combo(
            ui,
            "selection_combine",
            None,
            &mut self.tool_settings.selection_combine,
            &Combine::ALL,
            translated(Combine::label_key),
        );
    }

    fn commit_selection_with(
        &mut self,
        selection: io::Result<Selection>,
        mode: Combine,
        label: &'static str,
    ) {
        match selection.and_then(|selection| self.selection_candidate(selection, mode)) {
            Ok(selection) => {
                self.tab_mut().editor.set_selection(Some(selection), label);
            }
            Err(error) => self.report(Err(error), ""),
        }
    }

    fn selection_candidate(&self, selection: Selection, mode: Combine) -> io::Result<Selection> {
        let editor = &self.tab().editor;
        let size = editor.document.dimensions();
        selection
            .feather_with_aa(
                size,
                self.tool_settings.selection_feather,
                self.settings.antialiasing,
            )?
            .combine(editor.selection.as_ref(), size, mode)
    }

    fn wand(&self, seed: Point, contiguous: bool) -> io::Result<Selection> {
        let tab = self.tab();
        let size = tab.editor.document.dimensions();
        let source = tab
            .editor
            .sample_buffer(self.tool_settings.wand_composite)?;
        Selection::wand_with_aa(
            size,
            seed,
            self.tool_settings.color_tolerance,
            self.tool_settings.alpha_match,
            contiguous,
            self.settings.antialiasing,
            |(x, y)| source[y as usize * size.0 as usize + x as usize],
        )
    }

    pub fn has_active_session(&self) -> bool {
        self.tab().session.is_some()
    }

    pub fn commit_active_session(&mut self) {
        let Some(mut session) = self.tab_mut().session.take() else {
            self.tab_mut().session_creation = None;
            return;
        };
        self.tab_mut().session_creation = None;
        match session {
            ActiveSession::Transform(transform) => {
                self.commit_transform(transform);
                return;
            }
            ActiveSession::CanvasResize(cr) => {
                if cr.preview_size != cr.original {
                    let selected = self.tab().editor.selected;
                    let result =
                        geometry::canvas_size(&self.tab().editor.document, cr.preview_size, (0, 0));
                    self.install_geometry(result, selected, "canvas-size");
                } else {
                    self.tab_mut().editor.mark_full_refresh();
                }
                return;
            }
            ActiveSession::Text(ref text) if text.text.trim().is_empty() => return,
            // Only OK applies an adjustment or effect; closing or saving the
            // document while its dialog is open discards it.
            ActiveSession::Operation(_) => {
                self.tab_mut().editor.mark_full_refresh();
                return;
            }
            _ => {}
        }
        let size = self.tab().editor.document.dimensions();
        let rendering = self.settings;
        let label = session.commit_label();
        let preview = {
            let tab = &mut self.tabs[self.active_tab];
            let layer = tab.editor.selected;
            let selection = tab.editor.selection.as_ref();
            tab.editor.document.layer_pixels(layer).and_then(|src| {
                let fonts = &mut self.font_catalog;
                session.render_layer_preview(fonts, src, size, selection, rendering)
            })
        };
        if let Some(after) = preview {
            let result = self.tab_mut().editor.commit_layer_preview(after, label);
            self.finish_change(result);
            self.tab_mut().editor.mark_full_refresh();
        }
    }

    fn activate_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            self.finish_opacity();
            self.commit_active_session();
            if matches!(
                self.tool,
                Tool::Brush
                    | Tool::Pencil
                    | Tool::Eraser
                    | Tool::CloneStamp
                    | Tool::Recolor
                    | Tool::Bucket
            ) {
                self.last_paint_tool = self.tool;
            }
            self.tab_mut().clear_gestures();
            self.tool = tool;
        }
        self.shortcuts.remember_tool(tool.shortcut());
    }

    fn clear_canvas_selection(&mut self) {
        let tab = self.tab_mut();
        tab.selection_gesture = None;
        tab.selection_path.clear();
        tab.stroke_gesture = None;
        tab.editor.set_selection(None, "deselect");
    }

    fn bucket_fill(&mut self, seed: Point, color: Pixel, contiguous: bool) {
        self.finish_opacity();
        let (primary, secondary) = if color == self.palette.secondary()
            && self.palette.primary() != self.palette.secondary()
        {
            self.palette.pair(true)
        } else {
            (color, self.palette.secondary())
        };
        let pattern = self.tool_settings.fill_pattern;
        let blend = self.tool_settings.stroke_blend;
        let tolerance = self.tool_settings.color_tolerance;
        let alpha_mode = self.tool_settings.alpha_match;
        let composite = self.tool_settings.bucket_composite;
        let aa_mode = self.settings.antialiasing;
        let result = self.tab_mut().editor.bucket_fill(
            seed, primary, secondary, pattern, blend, tolerance, alpha_mode, contiguous, composite,
            aa_mode,
        );
        self.finish_change(result);
    }

    fn paint_selection(&mut self, erase: bool) {
        self.finish_opacity();
        self.commit_active_session();
        let color = self.palette.primary();
        let result = if erase {
            self.tab_mut().editor.erase_selection("erase-selection")
        } else {
            self.tab_mut()
                .editor
                .fill_selection(color, "fill-selection")
        };
        self.finish_change(result);
    }

    fn has_modal_open(&self) -> bool {
        self.pending_close.is_some()
            || self.file_dialog.is_some()
            || self.file_io.is_some()
            || self.new_size.is_some()
            || self.size_dialog.is_some()
            || self.color_profile_dialog.is_some()
            || self.save_dialog.is_some()
            || self.layer_alert.is_some()
            || self.paste_resize_dialog.is_some()
            || self.layer_dialog.is_some()
            || self.shortcut_dialog.is_some()
            || self.preferences.is_some()
            || self.credits_open
            || matches!(self.tab().session, Some(ActiveSession::Operation(_)))
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.remember_window(frame);
        self.clipboard.poll();
        self.ui_frame(ctx);
    }
}

#[cfg(test)]
mod tests;
