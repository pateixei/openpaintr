//! Adjustments and effects in the interface: the menus, shortcuts, and Repeat
//! that the operation registry describes, and the session of an entry being
//! adjusted, with its parameter dialog and a preview rendered off the
//! interface thread.

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher as _, Hash as _, Hasher as _},
    io,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use eframe::egui;
use openpaintr_core::{CancelToken, Pixel, Pixels};

use super::{
    App,
    curves_dialog::CurvesState,
    dialog_chrome::{Button, Chrome},
    dialogs::{escaped, modal_over_preview},
    i18n::{self, text as tr},
    levels_dialog::LevelsState,
    mouse_shortcuts::MouseBindings,
    operations::{
        ControlKind, ControlSpec, DialogKind, LastOperation, NativeDialog, Operation,
        OperationContext, OperationId, OperationKind, OperationSession as EngineOperationSession,
        ParamBag, ParamValue, UiNode, UiSchema, apply_to_editor, levels,
    },
    plugin_text::{self, Catalogs},
    selection::{Bounds, Point, Selection},
    session::ActiveSession,
};

fn repaint_notifier(ctx: &egui::Context) -> Arc<dyn Fn() + Send + Sync> {
    let repaint = ctx.clone();
    Arc::new(move || repaint.request_repaint())
}

/// Interface wrapper around the engine's [`EngineOperationSession`], adding
/// the native Levels UI state when opened for Levels.
pub struct OperationSession {
    pub inner: EngineOperationSession,
    levels: Option<LevelsState>,
    curves: Option<CurvesState>,
    /// The catalogs of the package that owns the entry, if it is a plugin's.
    package: Option<Arc<Catalogs>>,
}

impl OperationSession {
    fn new(
        operation: Arc<dyn Operation>,
        ctx: OperationContext,
        source: Pixels,
        selection: Option<&Selection>,
        package: Option<Arc<Catalogs>>,
    ) -> Self {
        let levels = (operation.descriptor().dialog == DialogKind::Native(NativeDialog::Levels))
            .then(|| LevelsState::new(levels::histogram(&ctx, &source, selection)));
        let curves = (operation.descriptor().dialog == DialogKind::Native(NativeDialog::Curves))
            .then(CurvesState::new);
        Self {
            inner: EngineOperationSession::from_pixels(operation, ctx, source, selection),
            levels,
            curves,
            package,
        }
    }

    pub fn label_key(&self) -> &str {
        self.inner.label_key()
    }

    /// What the preview may change.
    pub fn area(&self) -> Option<Bounds> {
        self.inner.area()
    }

    /// `region` of the layer as the latest render leaves it, or as it was until
    /// the first render arrives.
    pub fn region(&self, size: Point, region: Bounds) -> io::Result<Vec<Pixel>> {
        self.inner.region(size, region)
    }

    pub fn start_render(&mut self, repaint: &egui::Context) {
        self.inner.start_render(repaint_notifier(repaint));
    }

    pub fn poll(&mut self, repaint: &egui::Context) -> bool {
        self.inner.poll(repaint_notifier(repaint))
    }

    pub fn rendering(&self) -> bool {
        self.inner.rendering()
    }

    pub fn error_message(&self) -> Option<String> {
        self.inner.error().map(i18n::error_message)
    }

    fn take_finished(&mut self) -> Option<(Vec<Pixel>, ParamBag)> {
        self.inner.take_finished()
    }
}

impl std::ops::Deref for OperationSession {
    type Target = EngineOperationSession;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl std::ops::DerefMut for OperationSession {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

/// What the parameter dialog asks for this frame.
enum DialogResponse {
    None,
    Changed,
    /// The picture switched between the result and the layer as it was.
    Redraw,
    Commit,
    Cancel,
}

/// Draws a random seed using only `std`. Masked to 32 bits so `egui::DragValue`
/// (which stores values as `f64`, with 53-bit significand) displays and round-trips
/// the seed without precision loss and keeps it compact in the dialog.
pub(super) fn draw_seed() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = RandomState::new().build_hasher();
    count.hash(&mut hasher);
    if let Ok(elapsed) = SystemTime::now().duration_since(UNIX_EPOCH) {
        elapsed.as_nanos().hash(&mut hasher);
    }
    let mixed = hasher.finish();
    (mixed ^ (mixed >> 32)) & u64::from(u32::MAX)
}

fn reseed(current: u64) -> u64 {
    let mut next = draw_seed();
    while next == current {
        next = draw_seed();
    }
    next
}

fn has_seed_control(schema: &UiSchema) -> bool {
    schema
        .controls()
        .any(|control| matches!(&control.kind, ControlKind::Seed { .. }))
}

impl App {
    fn operation_context(&self, seed: u64) -> OperationContext {
        let editor = &self.tab().editor;
        OperationContext::for_editor(
            editor,
            self.palette.primary(),
            self.palette.secondary(),
            seed,
        )
    }

    fn colors_and_seed(&self, seed: u64) -> (Pixel, Pixel, u64) {
        (self.palette.primary(), self.palette.secondary(), seed)
    }

    /// Runs the entry `id`: at once when it has no dialog, otherwise by
    /// opening its dialog over a previewed canvas.
    pub(super) fn run_operation(&mut self, ctx: &egui::Context, id: &OperationId) {
        let Some(operation) = self.operations.get(id.as_str()).cloned() else {
            return;
        };
        self.commit_active_session();
        match operation.descriptor().dialog {
            DialogKind::None => {
                let params = ParamBag::new();
                self.apply_operation_with_seed(operation.as_ref(), &params, 0);
            }
            // Levels draws its own dialog, and Curves will; until then every
            // other dialog comes from the schema.
            DialogKind::Schema | DialogKind::Native(_) => {
                let seed = if has_seed_control(operation.schema()) {
                    draw_seed()
                } else {
                    0
                };
                let context = self.operation_context(seed);
                let tab = self.tab();
                let source = match tab.editor.active_pixels_shared() {
                    Ok(source) => source,
                    Err(error) => {
                        self.report(Err(error), "");
                        return;
                    }
                };
                let package = self
                    .plugin_texts
                    .package_for(operation.descriptor().id.as_str());
                let mut session = OperationSession::new(
                    operation,
                    context,
                    source,
                    tab.editor.selection.as_ref(),
                    package,
                );
                session.start_render(ctx);
                self.tab_mut().session = Some(ActiveSession::Operation(Box::new(session)));
            }
        }
    }

    /// Applies `operation` with `params` and `seed` as one history entry and
    /// remembers it for Repeat.
    fn apply_operation_with_seed(
        &mut self,
        operation: &dyn Operation,
        params: &ParamBag,
        seed: u64,
    ) {
        self.finish_opacity();
        let colors = self.colors_and_seed(seed);
        let result = apply_to_editor(
            &mut self.tab_mut().editor,
            operation,
            colors,
            params,
            &CancelToken::default(),
        );
        match result {
            Ok(changed) => {
                let remembered = changed.as_ref().map_or(params, |last| &last.params);
                self.remember(operation, remembered, seed);
                if changed.is_some() {
                    self.finish_change(Ok(true));
                }
            }
            Err(error) => self.report(Err(error), ""),
        }
        self.tab_mut().editor.mark_full_refresh();
    }

    /// Makes `operation` the target of Repeat, if it allows it.
    fn remember(&mut self, operation: &dyn Operation, params: &ParamBag, seed: u64) {
        let descriptor = operation.descriptor();
        if descriptor.supports_repeat {
            self.last_operation = Some(LastOperation {
                id: descriptor.id.clone(),
                params: params.clone(),
                seed,
            });
        }
    }

    /// Applies the last entry again with the same parameters and seed, without
    /// a dialog.
    pub(super) fn repeat_operation(&mut self) {
        let Some(last) = self.last_operation.clone() else {
            return;
        };
        let Some(operation) = self.operations.get(last.id.as_str()).cloned() else {
            return;
        };
        self.commit_active_session();
        self.apply_operation_with_seed(operation.as_ref(), &last.params, last.seed);
    }

    /// Commits the operation session as one history entry: its finished
    /// render when it has one for the current parameters, otherwise a render
    /// made now.
    pub(super) fn commit_operation(&mut self, mut session: Box<OperationSession>) {
        let params = session.params.clone();
        let seed = session.seed();
        let operation = session.operation.clone();
        let finished = session.take_finished();
        drop(session);
        let Some((after, validated)) = finished else {
            self.apply_operation_with_seed(operation.as_ref(), &params, seed);
            return;
        };
        self.finish_opacity();
        let descriptor = operation.descriptor();
        let label = super::editor::HistoryLabel::for_operation(
            descriptor.id.as_str(),
            descriptor.label_key.as_ref(),
            descriptor.kind,
        );
        let result = self.tab_mut().editor.commit_layer_preview(after, label);
        if result.is_ok() {
            self.remember(operation.as_ref(), &validated, seed);
        }
        self.finish_change(result);
        self.tab_mut().editor.mark_full_refresh();
    }

    /// Collects finished previews of the active operation session.
    pub(super) fn poll_operation_preview(&mut self, ctx: &egui::Context) {
        let tab = self.tab_mut();
        if let Some(ActiveSession::Operation(session)) = tab.session.as_mut()
            && session.poll(ctx)
        {
            tab.editor.mark_full_refresh();
        }
    }

    /// The Adjustments or Effects menu, built from the registry: native entries
    /// in their order, then those of packages, by category where they have one.
    pub(super) fn operation_menu(&mut self, ui: &mut egui::Ui, kind: OperationKind) {
        if kind == OperationKind::Effect {
            let label = self.last_operation.as_ref().and_then(|last| {
                let operation = self.operations.get(last.id.as_str())?;
                let descriptor = operation.descriptor();
                let name = self
                    .plugin_texts
                    .logical(descriptor.id.as_str(), &descriptor.label_key);
                Some(i18n::format("repeat-operation-named", &[&name]))
            });
            let enabled = label.is_some();
            let label = label.unwrap_or_else(|| tr("repeat-operation").to_owned());
            let hint = self
                .shortcuts
                .hint(super::shortcuts::Command::RepeatOperation);
            if ui
                .add_enabled(enabled, egui::Button::new(label).shortcut_text(hint))
                .clicked()
            {
                self.repeat_operation();
                ui.close();
            }
        }
        let entries: Vec<Arc<dyn Operation>> = self.operations.of_kind(kind).cloned().collect();
        let (native, external): (Vec<_>, Vec<_>) = entries.into_iter().partition(|entry| {
            entry
                .descriptor()
                .id
                .as_str()
                .starts_with(super::operations::NATIVE_PREFIX)
        });
        let mut first = kind == OperationKind::Adjustment;
        for group in [native, external] {
            if group.is_empty() {
                continue;
            }
            if !first {
                ui.separator();
            }
            first = false;
            self.operation_group(ui, &group);
        }
    }

    /// The submenus of a group (Paint.NET's order first), then its entries that
    /// have no submenu, each sorted by `order` and then by label.
    fn operation_group(&mut self, ui: &mut egui::Ui, group: &[Arc<dyn Operation>]) {
        let categories =
            super::plugin_text::distinct_categories(group.iter().map(|entry| entry.descriptor()));
        let mut submenus: Vec<(super::plugin_text::CategoryRank, String, String)> = categories
            .into_iter()
            .map(|category| {
                let sample = group
                    .iter()
                    .find(|entry| {
                        entry.descriptor().category_key.as_deref() == Some(category.as_str())
                    })
                    .map(|entry| entry.descriptor().id.as_str().to_owned())
                    .unwrap_or_default();
                let key = super::plugin_text::category_key(&category);
                let logical = self.plugin_texts.logical(&sample, &key);
                let label = self.plugin_texts.text(&sample, &key);
                let rank = super::plugin_text::category_rank(&category, &logical);
                (rank, category, label)
            })
            .collect();
        submenus.sort_by(|a, b| a.0.cmp(&b.0));

        for (_, category, label) in &submenus {
            ui.menu_button(label, |ui| {
                let mut members: Vec<&Arc<dyn Operation>> = group
                    .iter()
                    .filter(|entry| {
                        entry.descriptor().category_key.as_deref() == Some(category.as_str())
                    })
                    .collect();
                members.sort_by_key(|entry| self.entry_sort_key(entry.as_ref()));
                for entry in members {
                    self.operation_item(ui, entry.as_ref());
                }
            });
        }
        let mut direct: Vec<&Arc<dyn Operation>> = group
            .iter()
            .filter(|entry| entry.descriptor().category_key.is_none())
            .collect();
        direct.sort_by_key(|entry| self.entry_sort_key(entry.as_ref()));
        for entry in direct {
            self.operation_item(ui, entry.as_ref());
        }
    }

    /// `order`, then the label as the person reads it, for a stable menu.
    fn entry_sort_key(&self, entry: &dyn Operation) -> (u32, String) {
        let descriptor = entry.descriptor();
        let label = self
            .plugin_texts
            .logical(descriptor.id.as_str(), &descriptor.label_key);
        (descriptor.order, label.to_lowercase())
    }

    fn operation_item(&mut self, ui: &mut egui::Ui, operation: &dyn Operation) {
        let descriptor = operation.descriptor();
        let logical = self
            .plugin_texts
            .logical(descriptor.id.as_str(), &descriptor.label_key);
        let label = match descriptor.dialog {
            DialogKind::None => i18n::display(&logical).into_owned(),
            DialogKind::Schema | DialogKind::Native(_) => {
                i18n::display(&super::plugin_text::with_ellipsis(&logical)).into_owned()
            }
        };
        let hint = self.shortcuts.operation_hint(&descriptor.id);
        if ui
            .add(egui::Button::new(label).shortcut_text(hint))
            .clicked()
        {
            ui.close();
            let id = descriptor.id.clone();
            self.run_operation(ui.ctx(), &id);
        }
    }

    /// The parameter dialog of the active operation session.
    pub(super) fn operation_dialog(&mut self, ctx: &egui::Context) {
        let mouse = self.shortcuts.mouse.clone();
        let Some(ActiveSession::Operation(session)) = self.tab_mut().session.as_mut() else {
            return;
        };
        let response = operation_dialog(ctx, session, &mouse);
        match response {
            DialogResponse::None => {}
            DialogResponse::Changed => session.start_render(ctx),
            DialogResponse::Redraw => {
                self.tab_mut().editor.mark_full_refresh();
                ctx.request_repaint();
            }
            DialogResponse::Commit => {
                if let Some(ActiveSession::Operation(session)) = self.tab_mut().session.take() {
                    self.commit_operation(session);
                }
            }
            DialogResponse::Cancel => {
                self.tab_mut().session = None;
                self.tab_mut().editor.mark_full_refresh();
                ctx.request_repaint();
            }
        }
    }
}

fn dialog_body_ui(
    ui: &mut egui::Ui,
    schema: &UiSchema,
    session: &mut OperationSession,
    mouse: &MouseBindings,
) -> bool {
    if let Some(levels) = &mut session.levels {
        levels.ui(ui, &mut session.inner.params)
    } else if let Some(curves) = &mut session.curves {
        curves.ui_with_mouse(ui, &mut session.inner.params, mouse)
    } else {
        schema_ui(ui, schema, &mut session.inner.params)
    }
}

fn operation_dialog(
    ctx: &egui::Context,
    session: &mut OperationSession,
    mouse: &MouseBindings,
) -> DialogResponse {
    let package = session.package.clone();
    plugin_text::with_package(package, || operation_dialog_in_package(ctx, session, mouse))
}

fn operation_dialog_in_package(
    ctx: &egui::Context,
    session: &mut OperationSession,
    mouse: &MouseBindings,
) -> DialogResponse {
    let operation = Arc::clone(&session.inner.operation);
    let schema = operation.schema();
    let label_key = session.label_key().to_owned();
    let error = session.error_message();
    let response = modal_over_preview(ctx, "operation_dialog").show(ctx, |ui| {
        let chrome = Chrome::with_width_salt(ui, "operation_dialog", &label_key, 340.0);
        let close = chrome.header(ui, &plugin_text::entry_text(&label_key));
        let max_body = (ctx.content_rect().height() - 150.0).max(120.0);
        let mut changed = egui::ScrollArea::vertical()
            .id_salt(("operation_body", label_key.as_str()))
            .max_height(max_body)
            .auto_shrink([false, true])
            .show(ui, |ui| dialog_body_ui(ui, schema, session, mouse))
            .inner;
        if let Some(error) = &error {
            ui.colored_label(ui.visuals().error_fg_color, error.as_str());
        }
        let rendering = session.rendering();
        let mut redraw = false;
        let clicked = chrome.footer(
            ui,
            |ui| {
                redraw = ui
                    .checkbox(&mut session.inner.preview, tr("preview"))
                    .changed();
                if let Some(levels) = &session.levels
                    && ui.button(tr("levels-auto")).clicked()
                {
                    levels.auto(&mut session.inner.params);
                    changed = true;
                }
                if rendering {
                    ui.spinner();
                }
            },
            &[
                Button::new(tr("reset")),
                Button::new(tr("cancel")),
                Button::primary(tr("ok")).enabled(error.is_none()),
            ],
        );
        chrome.end(ui);
        let reset = clicked == Some(0);
        if reset {
            if let Some(curves) = &session.curves {
                curves.reset(&mut session.inner.params);
            } else {
                session.inner.params = schema.defaults();
            }
        }
        (
            changed || reset,
            clicked == Some(2),
            close || clicked == Some(1),
            redraw,
        )
    });
    let (changed, ok, cancel, redraw) = response.inner;
    if ok {
        if changed {
            session.invalidate();
        }
        DialogResponse::Commit
    } else if cancel || escaped(&response) {
        DialogResponse::Cancel
    } else if changed {
        DialogResponse::Changed
    } else if redraw {
        DialogResponse::Redraw
    } else {
        DialogResponse::None
    }
}

/// Draws the controls of `schema` and returns whether a parameter changed.
pub(super) fn schema_ui(ui: &mut egui::Ui, schema: &UiSchema, params: &mut ParamBag) -> bool {
    let mut changed = false;
    nodes_ui(ui, &schema.nodes, params, &mut changed);
    changed
}

fn nodes_ui(ui: &mut egui::Ui, nodes: &[UiNode], params: &mut ParamBag, changed: &mut bool) {
    for node in nodes {
        match node {
            UiNode::Section {
                title_key,
                children,
            } => {
                egui::CollapsingHeader::new(plugin_text::entry_text(title_key))
                    .id_salt(title_key.as_ref())
                    .show(ui, |ui| nodes_ui(ui, children, params, changed));
            }
            UiNode::Row(children) => {
                ui.horizontal(|ui| nodes_ui(ui, children, params, changed));
            }
            UiNode::Separator => {
                ui.separator();
            }
            UiNode::Info { text_key } => {
                ui.weak(plugin_text::entry_text(text_key));
            }
            UiNode::Control(control) => {
                let enabled = control
                    .enabled_if
                    .as_ref()
                    .is_none_or(|(key, value)| params.get(key) == Some(value.clone()));
                ui.add_enabled_ui(enabled, |ui| {
                    *changed |= control_ui(ui, control, params);
                });
            }
            UiNode::Linked { toggle, children } => {
                let before = params.clone();
                nodes_ui(ui, children, params, changed);
                if params.bool(&toggle.key).unwrap_or(true) {
                    link(children, &before, params);
                }
                *changed |= control_ui(ui, toggle, params);
            }
        }
    }
}

/// Gives every number control among `children` the value that one of them
/// just took, as linked controls move together.
pub(super) fn link(children: &[UiNode], before: &ParamBag, params: &mut ParamBag) {
    let linked = UiSchema {
        nodes: children.to_vec(),
    };
    let keys: Vec<_> = linked
        .controls()
        .filter(|control| {
            matches!(
                &control.kind,
                ControlKind::Int { .. } | ControlKind::Float { .. } | ControlKind::Angle { .. }
            )
        })
        .map(|control| control.key.clone())
        .collect();
    let moved = keys.iter().find_map(|key| {
        let now = params.get(key)?;
        (before.get(key) != Some(now.clone())).then_some(now)
    });
    if let Some(value) = moved {
        for key in keys {
            params.set(key, value.clone());
        }
    }
}

/// The width of a number control's row: its label and value, then its slider.
const NUMBER_ROW_WIDTH: f32 = 300.0;

/// A number control as a row with its label at the left and its value and a
/// button that restores the default at the right, above a slider as wide as
/// the row; `None` for other controls, or whether the value changed.
fn number_row(
    ui: &mut egui::Ui,
    control: &ControlSpec,
    value: &mut ParamValue,
    default: ParamValue,
) -> Option<bool> {
    let before = value.clone();
    let label = match &control.kind {
        ControlKind::Angle { .. } if !control.label_key.is_empty() => i18n::format(
            "angle-label",
            &[&plugin_text::entry_logical(&control.label_key)],
        ),
        _ => plugin_text::entry_text(&control.label_key),
    };
    let row_width = ui.available_width().clamp(160.0, NUMBER_ROW_WIDTH);
    let row = |ui: &mut egui::Ui, add_value: &mut dyn FnMut(&mut egui::Ui)| {
        ui.allocate_ui_with_layout(
            egui::vec2(row_width, ui.spacing().interact_size.y),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new(label.as_str()).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add_value);
            },
        );
    };
    let slider_width = |ui: &mut egui::Ui| ui.spacing_mut().slider_width = row_width;
    ui.push_id(control.key.as_ref(), |ui| {
        match (&control.kind, &mut *value) {
            (
                ControlKind::Float {
                    min, max, decimals, ..
                }
                | ControlKind::Angle {
                    min, max, decimals, ..
                },
                ParamValue::Float(number),
            ) => {
                let decimals = usize::from(*decimals);
                let default = match &default {
                    ParamValue::Float(default) => *default,
                    _ => *number,
                };
                let is_angle = matches!(&control.kind, ControlKind::Angle { .. });
                row(ui, &mut |ui| {
                    reset_button(ui, number, default);
                    let mut drag = egui::DragValue::new(number)
                        .range(*min..=*max)
                        .fixed_decimals(decimals)
                        .speed((f64::from(*max) - f64::from(*min)) / 300.0);
                    if is_angle {
                        drag = drag.suffix(tr("unit-deg"));
                    }
                    ui.add(drag);
                });
                slider_width(ui);
                ui.add(
                    egui::Slider::new(number, *min..=*max)
                        .show_value(false)
                        .clamping(egui::SliderClamping::Always),
                );
            }
            (ControlKind::Int { min, max, .. }, ParamValue::Int(number)) => {
                let default = match &default {
                    ParamValue::Int(default) => *default,
                    _ => *number,
                };
                row(ui, &mut |ui| {
                    reset_button(ui, number, default);
                    ui.add(egui::DragValue::new(number).range(*min..=*max));
                });
                slider_width(ui);
                ui.add(
                    egui::Slider::new(number, *min..=*max)
                        .show_value(false)
                        .clamping(egui::SliderClamping::Always),
                );
            }
            _ => return None,
        }
        Some(before != *value)
    })
    .inner
}

/// A button that restores `number` to `default`.
fn reset_button<T: PartialEq>(ui: &mut egui::Ui, number: &mut T, default: T) {
    if ui
        .add_enabled(*number != default, egui::Button::new(tr("reset-glyph")))
        .on_hover_text(tr("reset-to-default"))
        .clicked()
    {
        *number = default;
    }
}

/// One control with its label above it and a button that restores its default.
fn control_ui(ui: &mut egui::Ui, control: &ControlSpec, params: &mut ParamBag) -> bool {
    let default = control.kind.default_value();
    let mut value = params.get(&control.key).unwrap_or_else(|| default.clone());
    let before = value.clone();
    if let Some(changed) = number_row(ui, control, &mut value, default.clone()) {
        if !changed {
            return false;
        }
        params.set(control.key.clone(), value);
        return true;
    }
    if !control.label_key.is_empty() && !matches!(&control.kind, ControlKind::Checkbox { .. }) {
        ui.label(plugin_text::entry_text(&control.label_key));
    }
    ui.push_id(control.key.as_ref(), |ui| {
        ui.horizontal(|ui| {
            match (&control.kind, &mut value) {
                (ControlKind::Checkbox { .. }, ParamValue::Bool(checked)) => {
                    ui.checkbox(checked, plugin_text::entry_text(&control.label_key));
                }
                (ControlKind::Choice { option_keys, .. }, ParamValue::Choice(index)) => {
                    let selected = option_keys
                        .get(*index as usize)
                        .map_or_else(String::new, |key| plugin_text::entry_text(key));
                    egui::ComboBox::from_id_salt(control.key.as_ref())
                        .selected_text(selected)
                        .show_ui(ui, |ui| {
                            for (option, key) in option_keys.iter().enumerate() {
                                ui.selectable_value(
                                    index,
                                    option as u32,
                                    plugin_text::entry_text(key),
                                );
                            }
                        });
                }
                (ControlKind::Color { alpha, .. }, ParamValue::Rgba(rgba)) => {
                    let mut color =
                        egui::Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
                    let alpha = if *alpha {
                        egui::color_picker::Alpha::OnlyBlend
                    } else {
                        egui::color_picker::Alpha::Opaque
                    };
                    if egui::color_picker::color_edit_button_srgba(ui, &mut color, alpha).changed()
                    {
                        *rgba = color.to_srgba_unmultiplied();
                    }
                }
                (ControlKind::Seed { .. }, ParamValue::Seed(seed)) => {
                    ui.add(egui::DragValue::new(seed));
                    if ui.button(tr("reseed")).clicked() {
                        *seed = reseed(*seed);
                    }
                }
                (ControlKind::CenterOffset { min, max, .. }, ParamValue::Pair(x, y)) => {
                    let speed_x = (f64::from(max.0) - f64::from(min.0)) / 300.0;
                    let speed_y = (f64::from(max.1) - f64::from(min.1)) / 300.0;
                    ui.label(tr("center-offset-x"));
                    ui.push_id("x", |ui| {
                        ui.add(
                            egui::DragValue::new(x)
                                .range(min.0..=max.0)
                                .fixed_decimals(2)
                                .speed(speed_x),
                        );
                    });
                    ui.label(tr("center-offset-y"));
                    ui.push_id("y", |ui| {
                        ui.add(
                            egui::DragValue::new(y)
                                .range(min.1..=max.1)
                                .fixed_decimals(2)
                                .speed(speed_y),
                        );
                    });
                }
                _ => {}
            }
            reset_button(ui, &mut value, default);
        });
    });
    if value == before {
        return false;
    }
    params.set(control.key.clone(), value);
    true
}
