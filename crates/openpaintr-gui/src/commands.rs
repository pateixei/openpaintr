//! Running the commands that shortcuts, menus, and buttons trigger.

use super::color_profile_dialog::ColorProfileDialog;
use super::editor::Editor;
use super::geometry::{Affine, Orthogonal, Resampling};
use super::geometry_dialogs::{SizeDialog, SizeKind};
use super::session::ActiveSession;
use super::shortcuts::Command;
use super::transform::{Transform, TransformTarget};
use super::view::{MAX_ZOOM, MIN_ZOOM, ZOOM_IN_FACTOR, ZOOM_OUT_FACTOR};
use super::widgets::max_canvas_side;
use super::workspace::Action;
use super::{App, MAX_BRUSH_DIAMETER, Tool, geometry};
use eframe::egui;
use eframe::egui::vec2;
use std::io;

/// The project documentation, opened in a browser tab by the Help menu.
pub(super) const DOCUMENTATION_URL: &str =
    "https://github.com/pateixei/openpaintr/blob/main/docs/readme-detailed.md";
/// The issue tracker form, opened in a browser tab by the Help menu.
pub(super) const REPORT_PROBLEM_URL: &str = "https://github.com/pateixei/openpaintr/issues/new";
/// The project page, opened in a browser tab by the Help menu.
pub(super) const PROJECT_PAGE_URL: &str = "https://github.com/pateixei/openpaintr";

impl App {
    pub fn step_zoom(&mut self, factor: f32) {
        let next = (self.tab().display_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.tab_mut().zoom = Some(next);
    }

    pub fn commit_transform(&mut self, transform: Transform) {
        let transform = transform.into_state();
        let mut merged = false;
        let result = if let Some(floating) = transform.floating {
            let editor = &mut self.tab_mut().editor;
            merged = editor.floating_blend(&floating, transform.affine).is_some();
            editor.commit_floating(&floating, transform.affine, transform.method)
        } else {
            match transform.target {
                TransformTarget::Mask => self.tab_mut().editor.transform_mask(transform.affine),
                target => self.tab_mut().editor.apply_transform(
                    transform.affine,
                    transform.method,
                    target == TransformTarget::Pixels,
                    transform.clone_source,
                ),
            }
        };
        merged &= result.is_ok();
        self.finish_geometry(result);
        if merged {
            self.report_merge();
        }
    }

    pub(super) fn run_layer_op(&mut self, op: impl FnOnce(&mut Editor) -> io::Result<()>) {
        self.finish_opacity();
        self.commit_active_session();
        let result = op(&mut self.tab_mut().editor);
        self.finish_geometry(result);
    }

    fn execute_file_command(&mut self, ctx: &egui::Context, command: Command) -> bool {
        use Command::*;
        match command {
            New => self.perform(ctx, Action::New),
            Open => self.perform(ctx, Action::Open),
            Save | SaveAs => {
                self.save_project(ctx, command == SaveAs);
            }
            Export => self.export(ctx),
            Print => self.print_document(ctx),
            Close => self.request(ctx, Action::CloseDocument),
            CloseAll => self.request(ctx, Action::CloseAll),
            Exit => self.request(ctx, Action::Close),
            NextDocument => self.cycle_tab(1),
            PrevDocument => self.cycle_tab(-1),
            _ => return false,
        }
        true
    }

    fn execute_tool_command(&mut self, command: Command) -> bool {
        use Command::*;
        match command {
            Brush => self.activate_tool(Tool::Brush),
            Pencil => self.activate_tool(Tool::Pencil),
            Bucket => self.activate_tool(Tool::Bucket),
            Eraser => self.activate_tool(Tool::Eraser),
            Eyedropper => self.activate_tool(Tool::Eyedropper),
            CloneStamp => self.activate_tool(Tool::CloneStamp),
            Recolor => self.activate_tool(Tool::Recolor),
            Gradient => self.activate_tool(Tool::Gradient),
            LineCurve => self.activate_tool(Tool::LineCurve),
            Shape => self.activate_tool(Tool::DrawShape),
            Text => self.activate_tool(Tool::Text),
            Rectangle => self.activate_tool(Tool::Select(super::selection::Shape::Rectangle)),
            Ellipse => self.activate_tool(Tool::Select(super::selection::Shape::Ellipse)),
            Lasso => self.activate_tool(Tool::Lasso),
            Wand => self.activate_tool(Tool::Wand),
            Pan => self.activate_tool(Tool::Pan),
            Zoom => self.activate_tool(Tool::Zoom),
            TemporaryPan => {}
            BrushSmaller | BrushLarger | BrushSmallerFast | BrushLargerFast => {
                let delta = match command {
                    BrushSmaller => -1,
                    BrushLarger => 1,
                    BrushSmallerFast => -5,
                    _ => 5,
                };
                if self.adjust_stroke_size(delta) == super::canvas::SizeAdjust::NoTarget {
                    self.tool_settings.diameter = self
                        .tool_settings
                        .diameter
                        .saturating_add_signed(delta)
                        .clamp(1, MAX_BRUSH_DIAMETER);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn execute_command(&mut self, ctx: &egui::Context, command: Command) {
        if self.file_io.is_some() {
            return;
        }
        use Command::*;
        if matches!(command, Deselect) && self.has_active_session() {
            self.commit_active_session();
            self.tab_mut().editor.set_selection(None, "deselect");
            return;
        }
        if self.execute_file_command(ctx, command) || self.execute_tool_command(command) {
            return;
        }
        match command {
            Undo | Redo => self.step_history(command == Redo),
            Cut => self.copy_to_clipboard(false, true),
            Copy => self.copy_to_clipboard(false, false),
            CopyComposite => self.copy_to_clipboard(true, false),
            Paste | PasteLayer => {
                self.paste_from_clipboard(command == PasteLayer, max_canvas_side(ctx));
            }
            PasteImage => self.paste_new_document(ctx),
            CopyMask => self.copy_mask(),
            PasteMask => self.paste_mask(super::selection::Combine::Replace),
            SelectAll => {
                self.commit_active_session();
                self.tab_mut().editor.select_all();
            }
            Deselect => {
                self.tab_mut().editor.set_selection(None, "deselect");
            }
            Invert => {
                self.commit_active_session();
                self.tab_mut().editor.invert_selection();
            }
            Fill | Erase => self.paint_selection(command == Erase),
            MovePixels | FreeTransform if self.tab().editor.selection.is_some() => {
                self.start_transform(TransformTarget::Pixels)
            }
            MovePixels | FreeTransform => self.start_transform(TransformTarget::Layer),
            MoveMask => self.start_transform(TransformTarget::Mask),
            ZoomIn => self.step_zoom(ZOOM_IN_FACTOR),
            ZoomOut => self.step_zoom(ZOOM_OUT_FACTOR),
            Fit => {
                let tab = self.tab_mut();
                tab.zoom = None;
                tab.view.centered = false;
                tab.view.fit_selection = false;
            }
            FitSelection => {
                let tab = self.tab_mut();
                tab.view.fit_selection = tab.editor.selection.is_some();
            }
            ActualSize => self.tab_mut().zoom = Some(1.0),
            Fullscreen => {
                let next = !self.fullscreen;
                self.fullscreen = next;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(next));
            }
            Grid => {
                let tab = self.tab_mut();
                tab.view.grid = !tab.view.grid;
            }
            Rulers => {
                let tab = self.tab_mut();
                tab.view.rulers = !tab.view.rulers;
            }
            Crop => self.crop(ctx),
            ColorProfile => {
                self.commit_active_session();
                self.color_profile_dialog = Some(ColorProfileDialog::new(self.active_tab));
            }
            Resize | CanvasSize => {
                self.commit_active_session();
                let original = self.tab().editor.document.dimensions();
                self.size_dialog = Some(SizeDialog {
                    tab: self.active_tab,
                    kind: if command == Resize {
                        SizeKind::Resize
                    } else {
                        SizeKind::Canvas
                    },
                    original,
                    dimensions: original,
                    proportional: true,
                    anchor: (1, 1),
                    method: Resampling::Antialiased,
                });
            }
            FlipImageX | FlipImageY | RotateCw | RotateCcw | RotateHalf => {
                self.finish_opacity();
                self.commit_active_session();
                let operation = match command {
                    FlipImageX => Orthogonal::FlipX,
                    FlipImageY => Orthogonal::FlipY,
                    RotateCw => Orthogonal::Clockwise,
                    RotateCcw => Orthogonal::Counterclockwise,
                    _ => Orthogonal::HalfTurn,
                };
                let selected = self.tab().editor.selected;
                let result = geometry::orthogonal(&self.tab().editor.document, operation);
                self.install_geometry(result, selected, operation.label_key());
            }
            Flatten => {
                self.finish_opacity();
                self.commit_active_session();
                let result = geometry::flatten(
                    &self.tab().editor.document,
                    super::i18n::logical_text("merged-image"),
                );
                self.install_geometry(result, 0, "flatten");
            }
            AddLayer => self.run_layer_op(Editor::add_layer),
            InsertLayerInPanel => self.run_layer_op(|ed| ed.insert_blank_layer(ed.selected + 1)),
            DeleteLayer | DeleteLayerInPanel => {
                if command == DeleteLayerInPanel && self.tab().editor.document.layer_count() == 1 {
                    return;
                }
                self.run_layer_op(|ed| ed.delete_layer(ed.selected));
            }
            DuplicateLayer => self.run_layer_op(|ed| ed.duplicate_layer(ed.selected)),
            MergeLayerDown => self.run_layer_op(|ed| ed.merge_layer_down(ed.selected)),
            ImportLayer => self.import_layer_from_file(ctx),
            LayerProperties | PanelProperties => {
                self.open_layer_properties(self.tab().editor.selected)
            }
            RenameLayer | PanelRename => self.start_layer_rename(),
            PanelMenu => self.layer_card.open_menu = true,
            PanelRelease => self.release_layers_card(ctx),
            FocusLayers => {
                self.dock.show(crate::panels::dock::DockMode::Layers);
                self.focus_layers_card(ctx);
            }
            ToggleTools => self.toggle_tool_rail(),
            ToggleHistory => self.toggle_history_panel(),
            MoveLayerTop | MoveLayerUp | MoveLayerDown | MoveLayerBottom | PanelMoveTop
            | PanelMoveUp | PanelMoveDown | PanelMoveBottom => {
                self.run_layer_op(|ed| {
                    let count = ed.document.layer_count();
                    let selected = ed.selected;
                    let (to, label) = match command {
                        MoveLayerTop | PanelMoveTop => (count - 1, "layer-to-top"),
                        MoveLayerUp | PanelMoveUp => ((selected + 1).min(count - 1), "layer-up"),
                        MoveLayerDown | PanelMoveDown => (selected.saturating_sub(1), "layer-down"),
                        _ => (0, "layer-to-bottom"),
                    };
                    ed.move_layer(selected, to, label)
                });
            }
            GoTopLayer | GoUpLayer | GoDownLayer | GoBottomLayer | PanelGoTop | PanelGoUp
            | PanelGoDown | PanelGoBottom => {
                self.finish_opacity();
                self.commit_active_session();
                let ed = &mut self.tab_mut().editor;
                match command {
                    GoTopLayer | PanelGoTop => ed.select_first_layer(),
                    GoUpLayer | PanelGoUp => ed.select_prev_layer(),
                    GoDownLayer | PanelGoDown => ed.select_next_layer(),
                    _ => ed.select_last_layer(),
                }
            }
            ToggleLayer | PanelToggleLayer => {
                self.commit_active_session();
                let layer = self.tab().editor.selected;
                self.toggle_layer_visibility(layer);
            }
            FlipLayerX | FlipLayerY | RotateLayerHalf => {
                let operation = match command {
                    FlipLayerX => Orthogonal::FlipX,
                    FlipLayerY => Orthogonal::FlipY,
                    _ => Orthogonal::HalfTurn,
                };
                self.run_layer_op(|ed| ed.orthogonal_layer(operation));
            }
            RotateZoom => self.start_transform(TransformTarget::Layer),
            RepeatOperation => self.repeat_operation(),
            SwapColors => self.palette.swap(),
            ResetColors => self.palette.reset(),
            Preferences => {
                self.preferences = Some(super::preferences::Preferences::new(
                    self.settings,
                    self.locale,
                    self.tool_defaults.clone(),
                ));
            }
            Settings => self.shortcut_dialog = Some(self.shortcuts.dialog()),
            Documentation => ctx.open_url(egui::OpenUrl::new_tab(DOCUMENTATION_URL)),
            ReportProblem => ctx.open_url(egui::OpenUrl::new_tab(REPORT_PROBLEM_URL)),
            ProjectPage => ctx.open_url(egui::OpenUrl::new_tab(PROJECT_PAGE_URL)),
            About => self.credits_open = true,
            // Tool commands returned from `execute_tool_command` above.
            _ => {}
        }
    }

    pub fn start_transform(&mut self, target: TransformTarget) {
        self.finish_opacity();
        self.commit_active_session();
        self.tab_mut().editor.finish_stroke();
        let size = self.tab().editor.document.dimensions();
        let mut affine = Affine::centered(size);
        let (min, max) = if target == TransformTarget::Layer {
            ((0, 0), (size.0 - 1, size.1 - 1))
        } else {
            let Some(bounds) = self
                .tab()
                .editor
                .selection
                .as_ref()
                .and_then(|selection| selection.bounds(size))
            else {
                return;
            };
            bounds
        };
        let min = vec2(min.0 as f32, min.1 as f32);
        let max = vec2(max.0 as f32 + 1.0, max.1 as f32 + 1.0);
        let center = (min + max) * 0.5;
        affine.center = (f64::from(center.x), f64::from(center.y));
        self.tab_mut().session = Some(ActiveSession::Transform(Transform::new(
            target,
            affine,
            (min, max),
        )));
    }
}
