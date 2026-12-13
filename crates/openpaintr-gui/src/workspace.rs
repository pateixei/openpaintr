//! Open documents: their tabs, switching, reordering, closing, and shared history budget.

use super::color_view::DisplayTransform;
use super::editor::{Editor, LayerNames};
use super::file_actions::{image_request, new_document};
use super::file_dialog::Purpose;
use super::i18n::text as tr;
use super::preview::PreviewState;
use super::selection::{Combine, Point};
use super::session::ActiveSession;
use super::thumbnails::Thumbnails;
use super::view::View;
use super::{App, DEFAULT_SIZE, i18n, tool_icons};
use eframe::egui;
use eframe::egui::{
    Color32, PointerButton, Rect, RichText, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use openpaintr_core::Document;
use openpaintr_core::LayerMeta;
use openpaintr_engine::files::SaveFormat;
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub(super) enum Action {
    New,
    Open,
    Close,
    CloseAll,
    CloseDocument,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CloseScope {
    Single,
    All,
    Exit,
}

pub(super) struct PendingClose {
    pub(super) scope: CloseScope,
    pub(super) tab_index: usize,
    pub(super) waiting_save_dialog: bool,
    /// The document's file does not keep all of it: saving means choosing a
    /// format that does.
    pub(super) needs_document: bool,
}

pub(super) struct SelectionGesture {
    pub(super) anchor: Point,
    pub(super) anchor_f: Vec2,
    pub(super) last_world: Vec2,
    pub(super) button: PointerButton,
    pub(super) combine: Combine,
}

pub(super) struct StrokeGesture {
    pub(super) button: PointerButton,
    pub(super) waiting_for_drag: bool,
}

pub(super) struct PanGesture {
    pub(super) button: PointerButton,
    pub(super) last_position: Option<egui::Pos2>,
}

pub(super) struct DocumentTab {
    pub(super) editor: Editor,
    pub(super) name: String,
    /// The file that **Save** writes.
    pub(super) project_path: Option<PathBuf>,
    /// How that file was last saved from here; `None` until it is.
    pub(super) save_options: Option<SaveFormat>,
    pub(super) zoom: Option<f32>,
    pub(super) display_zoom: f32,
    pub(super) view: View,
    pub(super) session: Option<ActiveSession>,
    pub(super) session_creation: Option<(PointerButton, Vec2)>,
    pub(super) clone_anchor: Option<Point>,
    pub(super) clone_offset: Option<(i64, i64)>,
    pub(super) zoom_drag: Option<(PointerButton, egui::Pos2, Vec2, f32, bool)>,
    pub(super) image: Option<TextureHandle>,
    pub(super) image_options: Option<TextureOptions>,
    pub(super) image_corner: Option<Color32>,
    pub(super) image_mip_level: u32,
    pub(super) image_source_size: Point,
    pub(super) thumbnails: Thumbnails,
    /// The conversion from the document's profile to what the screen shows.
    pub(super) display: DisplayTransform,
    /// What the texture shows while a session previews the active layer.
    pub(super) preview: PreviewState,
    /// Orders tabs by when each was last active; the largest is the latest.
    pub(super) activated: u64,
    pub(super) selection_gesture: Option<SelectionGesture>,
    pub(super) selection_path: Vec<Point>,
    pub(super) stroke_gesture: Option<StrokeGesture>,
    pub(super) pan_gesture: Option<PanGesture>,
    pub(super) opacity_edit: Option<(usize, LayerMeta)>,
}

/// Shows an item that can be dragged onto another one to reorder them, and
/// returns the move when one is dropped here. The item senses drags beneath its
/// contents, so the buttons inside it keep their clicks.
pub(super) fn reorderable_item(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    index: usize,
    contents: impl FnOnce(&mut egui::Ui),
) -> Option<(usize, usize)> {
    let item = egui::UiBuilder::new()
        .id_salt(id)
        .sense(egui::Sense::drag());
    let response = ui.scope_builder(item, contents).response;
    response.dnd_set_drag_payload(index);
    response
        .dnd_release_payload::<usize>()
        .map(|from| (*from, index))
        .filter(|(from, to)| from != to)
}

impl App {
    pub(super) fn tab(&self) -> &DocumentTab {
        &self.tabs[self.active_tab]
    }

    pub(super) fn tab_mut(&mut self) -> &mut DocumentTab {
        &mut self.tabs[self.active_tab]
    }

    pub(super) fn cancel_tab_modals(&mut self) {
        self.size_dialog = None;
        self.color_profile_dialog = None;
        self.save_dialog = None;
        self.paste_resize_dialog = None;
        if let Some(dialog) = self.layer_dialog.take()
            && let Some(tab) = self.tabs.get_mut(dialog.tab)
        {
            let _ = tab.editor.set_layer_meta(dialog.layer, dialog.original);
        }
    }

    pub(super) fn switch_tab(&mut self, index: usize) {
        if self.file_io.is_some() || index >= self.tabs.len() || index == self.active_tab {
            return;
        }
        self.finish_opacity();
        self.cancel_tab_modals();
        let tab = self.tab_mut();
        tab.editor.finish_stroke();
        tab.pan_gesture = None;
        self.active_tab = index;
        self.clear_notice();
    }

    pub(super) fn cycle_tab(&mut self, delta: isize) {
        if self.tabs.len() <= 1 {
            return;
        }
        let len = self.tabs.len() as isize;
        let next = (self.active_tab as isize + delta).rem_euclid(len) as usize;
        self.switch_tab(next);
    }

    pub(super) fn reorder_tab(&mut self, from: usize, to: usize) {
        if self.file_io.is_some() || from >= self.tabs.len() || to >= self.tabs.len() || from == to
        {
            return;
        }
        let active = self.active_tab;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active_tab = if active == from {
            to
        } else if from < active && active <= to {
            active - 1
        } else if to <= active && active < from {
            active + 1
        } else {
            active
        };
    }

    pub(super) fn open_in_new_tab(
        &mut self,
        document: Document,
        name: String,
        path: Option<PathBuf>,
    ) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        let tab = DocumentTab::new(document, name, path);
        if self.tabs.len() == 1 && self.tabs[0].is_untouched_default() {
            self.tabs[0] = tab;
            self.active_tab = 0;
        } else {
            self.tabs.push(tab);
            self.active_tab = self.tabs.len() - 1;
        }
        self.clear_notice();
        // The profile stays in the document; the view cannot use it.
        let profile = &self.tab().editor.document.metadata().color_profile;
        if !profile.is_empty() && openpaintr_core::check_profile(profile).is_err() {
            self.show_notice(tr("color-profile-unusable").into(), true, None);
        }
    }

    pub(super) fn close_tab_at(&mut self, index: usize) {
        if self.file_io.is_some() {
            return;
        }
        if self.tabs.len() <= 1 {
            match new_document(DEFAULT_SIZE.0, DEFAULT_SIZE.1) {
                Ok(document) => {
                    self.tabs[0] = DocumentTab::new(document, String::new(), None);
                    self.active_tab = 0;
                    self.clear_notice();
                }
                Err(error) => self.report(Err(error), ""),
            }
            return;
        }
        self.tabs.remove(index);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if index < self.active_tab {
            self.active_tab -= 1;
        }
        self.clear_notice();
    }

    pub(super) fn finish_empty_close(&mut self, ctx: &egui::Context, scope: CloseScope) {
        if scope == CloseScope::All {
            self.tabs.truncate(1);
            self.active_tab = 0;
            self.close_tab_at(0);
        } else {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(super) fn request(&mut self, ctx: &egui::Context, action: Action) {
        if self.file_io.is_some() {
            return;
        }
        self.flush_edits();
        match action {
            Action::New | Action::Open => {
                self.commit_active_session();
                self.perform(ctx, action);
            }
            Action::CloseDocument => self.begin_close_flow(ctx, CloseScope::Single),
            Action::CloseAll => self.begin_close_flow(ctx, CloseScope::All),
            Action::Close => self.begin_close_flow(ctx, CloseScope::Exit),
        }
    }

    /// Asks about the unsaved changes of a tab before closing it.
    fn ask_to_close(&mut self, scope: CloseScope, tab_index: usize) {
        let needs_document = !self.file_keeps(&self.tabs[tab_index]);
        self.pending_close = Some(PendingClose {
            scope,
            tab_index,
            waiting_save_dialog: false,
            needs_document,
        });
    }

    pub(super) fn begin_close_flow(&mut self, ctx: &egui::Context, scope: CloseScope) {
        if self.file_io.is_some() {
            return;
        }
        self.cancel_tab_modals();
        match scope {
            CloseScope::Single => {
                if self.tab().editor.has_unsaved_edits() {
                    self.ask_to_close(scope, self.active_tab);
                } else {
                    self.close_tab_at(self.active_tab);
                }
            }
            CloseScope::All | CloseScope::Exit => {
                if let Some(dirty_idx) = self
                    .tabs
                    .iter()
                    .position(|tab| tab.editor.has_unsaved_edits())
                {
                    self.switch_tab(dirty_idx);
                    self.ask_to_close(scope, dirty_idx);
                } else {
                    self.finish_empty_close(ctx, scope);
                }
            }
        }
    }

    pub(super) fn advance_close_flow(
        &mut self,
        ctx: &egui::Context,
        scope: CloseScope,
        closed_idx: usize,
    ) {
        match scope {
            CloseScope::Single => {
                self.close_tab_at(closed_idx);
            }
            CloseScope::All | CloseScope::Exit => {
                if scope == CloseScope::All || self.tabs.len() > 1 {
                    self.close_tab_at(closed_idx);
                    if self.tabs.len() == 1
                        && self.tabs[0].is_untouched_default()
                        && scope == CloseScope::All
                    {
                        return;
                    }
                    if scope == CloseScope::All
                        && !self.tabs.iter().any(|t| t.editor.has_unsaved_edits())
                    {
                        self.finish_empty_close(ctx, CloseScope::All);
                        return;
                    }
                } else {
                    self.finish_empty_close(ctx, CloseScope::Exit);
                    return;
                }
                self.begin_close_flow(ctx, scope);
            }
        }
    }

    pub(super) fn perform(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::New => self.new_size = Some(DEFAULT_SIZE),
            Action::Open => {
                let request = image_request(&self.formats, tr("open"));
                self.ask_for_file(ctx, Purpose::Open, request);
            }
            Action::CloseDocument | Action::CloseAll | Action::Close => {
                self.request(ctx, action);
            }
        }
    }

    pub(super) fn workspace_tabs(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let mut close_idx = None;
        let mut reorder: Option<(usize, usize)> = None;
        let mut add_new = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let many = self.tabs.len() > 1;
            if many {
                if ui
                    .add(egui::Button::new("◀").frame(false))
                    .on_hover_text(tr("previous-document"))
                    .clicked()
                {
                    self.cycle_tab(-1);
                }
                if ui
                    .add(egui::Button::new("▶").frame(false))
                    .on_hover_text(tr("next-document"))
                    .clicked()
                {
                    self.cycle_tab(1);
                }
            }
            egui::ScrollArea::horizontal()
                .id_salt("open_documents")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for index in 0..self.tabs.len() {
                            let active = index == self.active_tab;
                            let (title, dirty, thumb_id, thumb_size) = {
                                let tab = &self.tabs[index];
                                let title = if tab.editor.has_unsaved_edits() {
                                    format!("{} *", tab.title())
                                } else {
                                    tab.title().to_owned()
                                };
                                let (tid, tsz) =
                                    tab.thumbnails.tab.as_ref().map_or((None, Vec2::ZERO), |t| {
                                        (Some(t.id()), t.size_vec2())
                                    });
                                (
                                    i18n::display(&title).into_owned(),
                                    tab.editor.has_unsaved_edits(),
                                    tid,
                                    tsz,
                                )
                            };
                            let tab_radius = self
                                .active_appearance()
                                .settings
                                .corners
                                .widget_radius()
                                .saturating_add(1)
                                .min(6);
                            let frame = if active {
                                egui::Frame::new()
                                    .fill(self.active_appearance().theme.card_fill())
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        self.active_appearance().theme.border_color(),
                                    ))
                                    .corner_radius(egui::CornerRadius {
                                        nw: tab_radius,
                                        ne: tab_radius,
                                        sw: tab_radius.min(2),
                                        se: tab_radius.min(2),
                                    })
                                    .inner_margin(egui::Margin::symmetric(8, 3))
                            } else {
                                egui::Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(tab_radius)
                                    .inner_margin(egui::Margin::symmetric(8, 3))
                            };
                            let dropped = reorderable_item(ui, ("tab_dnd", index), index, |ui| {
                                frame.show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        if let Some(tid) = thumb_id {
                                            let aspect = (thumb_size.x / thumb_size.y.max(1.0))
                                                .clamp(0.5, 1.5);
                                            let sz = vec2(15.0 * aspect, 15.0);
                                            let (r, _) =
                                                ui.allocate_exact_size(sz, egui::Sense::hover());
                                            ui.painter().image(
                                                tid,
                                                r,
                                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                                Color32::WHITE,
                                            );
                                            ui.painter().rect_stroke(
                                                r,
                                                2.0,
                                                egui::Stroke::new(
                                                    0.8_f32,
                                                    self.active_appearance().theme.border_color(),
                                                ),
                                                egui::StrokeKind::Outside,
                                            );
                                        }
                                        let label =
                                            RichText::new(title).size(12.5).color(if active {
                                                self.active_appearance().theme.text_primary()
                                            } else {
                                                self.active_appearance().theme.text_muted()
                                            });
                                        let label_resp = ui
                                            .add(egui::Button::new(label).frame(false))
                                            .on_hover_text(if dirty {
                                                tr("unsaved-drag-reorder")
                                            } else {
                                                tr("drag-reorder")
                                            });
                                        if label_resp.clicked() {
                                            chosen = Some(index);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("×").size(13.0).color(
                                                        self.active_appearance().theme.text_muted(),
                                                    ),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text(tr("close-document"))
                                            .clicked()
                                        {
                                            close_idx = Some(index);
                                        }
                                    });
                                });
                            });
                            if let Some(pair) = dropped {
                                reorder = Some(pair);
                            }
                        }
                        if tool_icons::icon_button(
                            ui,
                            self.active_appearance().theme,
                            tool_icons::ActionIcon::Plus,
                            true,
                            false,
                            vec2(22.0, 22.0),
                            tr("new-document"),
                        )
                        .clicked()
                        {
                            add_new = true;
                        }
                    });
                });
        });
        if add_new {
            self.perform(ui.ctx(), Action::New);
        } else if let Some((from, to)) = reorder {
            self.reorder_tab(from, to);
        } else if let Some(idx) = close_idx {
            self.switch_tab(idx);
            self.request(ui.ctx(), Action::CloseDocument);
        } else if let Some(index) = chosen {
            self.switch_tab(index);
        }
    }

    /// Keeps the histories of all documents within the shared budget, forgetting
    /// the oldest entries of the least recently active documents first. Every
    /// document keeps its latest entry.
    pub(super) fn trim_histories(&mut self) {
        let latest = self.tabs.iter().map(|tab| tab.activated).max().unwrap_or(0);
        let active = &mut self.tabs[self.active_tab];
        if active.activated == 0 || active.activated < latest {
            active.activated = latest + 1;
        }
        let mut used: usize = self.tabs.iter().map(|tab| tab.editor.history_bytes()).sum();
        if used <= self.history_budget.limit {
            return;
        }
        let mut order: Vec<usize> = (0..self.tabs.len()).collect();
        order.sort_by_key(|&index| self.tabs[index].activated);
        for &index in &order {
            while used > self.history_budget.limit {
                let Some(freed) = self.tabs[index].editor.drop_oldest_redo() else {
                    break;
                };
                used = used.saturating_sub(freed);
            }
        }
        for index in order {
            while used > self.history_budget.limit {
                let Some(freed) = self.tabs[index].editor.drop_oldest_entry() else {
                    break;
                };
                used = used.saturating_sub(freed);
            }
        }
    }
}

impl DocumentTab {
    pub(super) fn new(document: Document, name: String, project_path: Option<PathBuf>) -> Self {
        Self {
            editor: Editor::with_names(document, translated_layer_names()),
            name,
            project_path,
            save_options: None,
            zoom: None,
            display_zoom: 1.0,
            view: View::default(),
            session: None,
            session_creation: None,
            clone_anchor: None,
            clone_offset: None,
            zoom_drag: None,
            image: None,
            image_options: None,
            image_corner: None,
            image_mip_level: 0,
            image_source_size: (0, 0),
            thumbnails: Thumbnails::default(),
            display: DisplayTransform::default(),
            preview: PreviewState::default(),
            activated: 0,
            selection_gesture: None,
            selection_path: Vec::new(),
            stroke_gesture: None,
            pan_gesture: None,
            opacity_edit: None,
        }
    }

    pub(super) fn title(&self) -> &str {
        if self.name.is_empty() {
            i18n::logical_text("untitled")
        } else {
            &self.name
        }
    }

    pub(super) fn is_untouched_default(&self) -> bool {
        !self.editor.has_edits()
            && !self.editor.can_redo()
            && self.session.is_none()
            && self.project_path.is_none()
            && self.name.is_empty()
    }

    pub(super) fn clear_gestures(&mut self) {
        self.editor.finish_stroke();
        self.selection_gesture = None;
        self.selection_path.clear();
        self.stroke_gesture = None;
        self.zoom_drag = None;
        self.pan_gesture = None;
    }
}

/// Layer names in the interface language of the moment they are created.
fn translated_layer_names() -> LayerNames {
    LayerNames {
        numbered: |number| i18n::format_logical("layer-number", &[&number]),
        copy: |original| i18n::format_logical("layer-copy", &[&original]),
        cut_edge: || i18n::logical_text("cut-edge-layer").to_owned(),
    }
}
