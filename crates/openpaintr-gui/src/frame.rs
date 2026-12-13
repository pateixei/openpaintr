#[cfg(test)]
use std::sync::Arc;

use eframe::egui::{self, Align, Color32, RichText, vec2};

use super::{
    App, CANVAS_ID, COLLAPSED_TOOL_RAIL_WIDTH, LAYERS_ID, TITLE_BAR_HEIGHT, TOOL_RAIL_WIDTH,
    colors, credits, glass,
    i18n::{self, text as tr},
    session::ActiveSession,
    shortcuts::Command,
    tool_icons::{ActionIcon, icon_button},
    view::{ZOOM_IN_FACTOR, ZOOM_OUT_FACTOR},
    widgets::max_canvas_side,
    window_chrome,
    workspace::Action,
};

/// Clickable action link attached to a status bar notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NoticeAction {
    /// Translation key for the link text.
    pub label_key: &'static str,
    /// Interface command run when the link is clicked.
    pub command: NoticeCommand,
}

/// Interface action triggered by clicking a status bar notice link.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoticeCommand {
    /// Runs a registered editor command.
    Command(Command),
    /// Opens Preferences on the given section.
    Preferences(super::preferences::Section),
}

fn arrow_key_dir(input: &egui::InputState) -> (i64, i64) {
    let mut dx = 0_i64;
    let mut dy = 0_i64;
    if input.key_pressed(egui::Key::ArrowLeft) {
        dx -= 1;
    }
    if input.key_pressed(egui::Key::ArrowRight) {
        dx += 1;
    }
    if input.key_pressed(egui::Key::ArrowUp) {
        dy -= 1;
    }
    if input.key_pressed(egui::Key::ArrowDown) {
        dy += 1;
    }
    (dx, dy)
}

impl App {
    pub(super) fn show_notice(
        &mut self,
        message: String,
        is_error: bool,
        action: Option<NoticeAction>,
    ) {
        self.notice = Some((message, is_error));
        self.notice_action = action;
        self.error_flash = is_error.then(super::flash::Flash::default);
    }

    fn run_notice_action(&mut self, ctx: &egui::Context, command: NoticeCommand) {
        match command {
            NoticeCommand::Command(command) => self.execute_command(ctx, command),
            NoticeCommand::Preferences(section) => {
                let mut preferences = super::preferences::Preferences::new(
                    self.settings,
                    self.locale,
                    self.tool_defaults.clone(),
                );
                preferences.section = section;
                self.preferences = Some(preferences);
            }
        }
    }

    pub(crate) fn select_layer(&mut self, layer: usize) {
        self.finish_opacity();
        self.commit_active_session();
        self.tab_mut().editor.selected = layer;
    }

    pub(crate) fn cancel_active_session(&mut self, ctx: &egui::Context) {
        let tab = self.tab_mut();
        tab.session_creation = None;
        tab.editor.clear_restoring();
        if let Some(session) = tab.session.take() {
            if let ActiveSession::Transform(transform) = session
                && transform.floating.is_some()
                && transform.recorded_selection == Some(tab.editor.undo_len())
            {
                let _ = tab.editor.undo();
            }
            tab.editor.mark_full_refresh();
            ctx.request_repaint();
        }
    }

    /// Stages a new operation registry to take effect at the start of the next
    /// frame; the current frame keeps its live `Arc<Registry>` unchanged.
    #[cfg(test)]
    pub(crate) fn queue_operations(&mut self, registry: Arc<super::operations::Registry>) {
        self.pending_operations = Some(registry);
    }

    /// Rebuilds the operation registry from `providers` via
    /// `Registry::from_providers` and stages it for the start of the next frame.
    #[cfg(test)]
    pub(crate) fn rebuild_operations(
        &mut self,
        providers: &[(
            &dyn super::operations::OperationProvider,
            super::operations::Origin,
        )],
    ) -> Vec<(super::operations::OperationId, std::io::Error)> {
        let (registry, rejected) = super::operations::Registry::from_providers(providers);
        self.queue_operations(Arc::new(registry));
        rejected
    }

    /// Takes the installed fonts once their search finishes. A chosen family that
    /// is not among them stays chosen and is reported once, since the default is
    /// drawn in its place until it is installed again.
    fn poll_font_discovery(&mut self) {
        use std::sync::mpsc::TryRecvError;

        let Some(receiver) = &self.font_loader else {
            return;
        };
        let discovery = match receiver.try_recv() {
            Ok(discovery) => discovery,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.font_loader = None;
                return;
            }
        };
        self.font_loader = None;
        self.set_installed_fonts(&discovery.families);
    }

    /// Takes the Text tool's options, and keeps the family for the next run.
    pub(super) fn set_text_params(&mut self, params: super::text_tool::TextParams) {
        let changed = self.tool_settings.text_params().family != params.family;
        let family = params.family.clone();
        self.tool_settings.set_text_params(params);
        if changed && let Err(error) = super::text_family::save(&family) {
            let message = i18n::format("settings-save-error", &[&error]);
            self.show_error(message);
        }
    }

    /// Lists `families` in the Text tool.
    pub(super) fn set_installed_fonts(
        &mut self,
        families: &[openpaintr_engine::installed_fonts::InstalledFamily],
    ) {
        self.font_catalog.set_installed(families);
        self.font_picker.reset();
        let family = self.tool_settings.text_params().family;
        if !self.font_catalog.offers(&family) && !self.font_missing_reported {
            self.font_missing_reported = true;
            self.show_notice(
                super::i18n::format("text-font-missing", &[&family]),
                false,
                None,
            );
        }
    }

    /// Takes the installed packages once their background load finishes, and
    /// reports each problem in the status bar with one message.
    #[cfg(feature = "plugins")]
    fn poll_plugin_load(&mut self, ctx: &egui::Context) {
        use super::{i18n, plugins_loader::Problem};
        use std::sync::mpsc::TryRecvError;

        let Some(receiver) = &self.plugin_loader else {
            return;
        };
        let loaded = match receiver.try_recv() {
            Ok(loaded) => loaded,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.plugin_loader = None;
                return;
            }
        };
        self.plugin_loader = None;
        self.plugin_texts = loaded.texts;
        self.pending_operations = Some(loaded.registry);
        let messages: Vec<String> = loaded
            .problems
            .iter()
            .map(|problem| match problem {
                Problem::Package { path, error } => i18n::format_logical(
                    "plugin-load-error",
                    &[path, &i18n::logical_error_message(error)],
                ),
                Problem::Entry { id, error } => i18n::format_logical(
                    "plugin-entry-rejected",
                    &[id, &i18n::logical_error_message(error)],
                ),
            })
            .collect();
        if !messages.is_empty() {
            self.show_error(i18n::display(&messages.join(" · ")).into_owned());
        }
        ctx.request_repaint();
    }

    fn apply_pending_operations(&mut self) {
        if let Some(next) = self.pending_operations.take() {
            let actions = super::shortcuts::OperationAction::from_registry(&next);
            self.shortcuts.register_actions(actions.clone());
            if let Some(dialog) = self.shortcut_dialog.as_mut() {
                dialog.register_actions(actions);
            }
            self.operations = next;
        }
    }

    pub(super) fn ui_frame(&mut self, ctx: &egui::Context) {
        self.locale.with(|| {
            #[cfg(feature = "plugins")]
            self.poll_plugin_load(ctx);
            self.poll_font_discovery();
            self.poll_file_io(ctx);
            self.poll_print_job(ctx);
            self.apply_pending_operations();
            self.localized_frame(ctx);
        });
    }

    fn localized_frame(&mut self, ctx: &egui::Context) {
        self.sync_frame_events(ctx);
        let escape = self.handle_escape_key(ctx);
        let handled_session_key = escape || self.handle_session_keys(ctx);
        self.dispatch_shortcuts(ctx, handled_session_key);
        let ribbon = self.show_top_chrome(ctx);
        self.show_status_bar(ctx);
        self.show_workspace(ctx);
        self.show_modals(ctx, ribbon);
    }

    fn sync_frame_events(&mut self, ctx: &egui::Context) {
        if !self.pending_initial_files.is_empty() {
            let paths = std::mem::take(&mut self.pending_initial_files);
            self.open_paths(ctx, paths, true);
        }
        self.poll_file_dialog(ctx);
        if !self.has_modal_open() && self.file_dialog.is_none() {
            let dropped: Vec<_> = ctx.input(|input| {
                input
                    .raw
                    .dropped_files
                    .iter()
                    .filter_map(|file| file.path.clone())
                    .collect()
            });
            self.open_paths(ctx, dropped, false);
        }
        if let Some(error) = self.palette.take_save_error() {
            self.show_error(i18n::format("palette-save-error", &[&error]));
        }
        if let Some(error) = self.recent.take_save_error() {
            self.show_error(i18n::format("recent-save-error", &[&error]));
        }
        let os_fullscreen = ctx.input(|input| input.viewport().fullscreen);
        if os_fullscreen != self.observed_fullscreen {
            self.observed_fullscreen = os_fullscreen;
            if let Some(full) = os_fullscreen {
                self.fullscreen = full;
            }
        }
        if !ctx.input(|input| input.pointer.primary_down()) {
            self.finish_opacity();
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // The document of an open file dialog stays.
            if self.file_dialog.is_none() {
                self.request(ctx, Action::Close);
            }
        }
    }

    fn handle_escape_key(&mut self, ctx: &egui::Context) -> bool {
        // In the layers card, Escape is the card's own key.
        // A session started from the card takes the keyboard back.
        if self.layers_clicked && self.has_active_session() {
            self.release_layers_card(ctx);
        }
        let card_keys = self.layer_card.rename.is_some()
            || (self.layers_clicked
                && !self.colors_open
                && ctx.memory(|memory| memory.has_focus(egui::Id::new(LAYERS_ID))));
        let escape = !self.has_modal_open()
            && !ctx.wants_keyboard_input()
            && !card_keys
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            let over_dock = ctx
                .input(|input| input.pointer.hover_pos())
                .is_some_and(|pos| self.dock.contains(pos));
            if self.colors_open {
                self.colors_open = false;
                self.color_popup_rect = None;
                ctx.request_repaint();
            } else if self.has_active_session() {
                self.cancel_active_session(ctx);
            } else if self.dock.open.is_some() && over_dock {
                // Over the open panel, Escape closes it, pinned or not.
                self.dock.close();
                self.release_dock_focus(ctx);
                ctx.request_repaint();
            } else {
                self.clear_canvas_selection();
                ctx.request_repaint();
            }
        }
        escape
    }

    fn handle_session_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.has_modal_open() || ctx.wants_keyboard_input() {
            return false;
        }
        if self
            .tab()
            .session
            .as_ref()
            .is_some_and(|s| s.as_text().is_some())
        {
            return self.handle_text_session_input(ctx);
        }
        if let Some(prev_ctrl) = self
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
            .map(|cr| cr.prev_ctrl)
        {
            let cur_ctrl = ctx.input(|input| input.modifiers.ctrl || input.modifiers.command);
            let ctrl_just_pressed = !prev_ctrl && cur_ctrl;
            if let Some(cr) = self
                .tab_mut()
                .session
                .as_mut()
                .and_then(ActiveSession::as_canvas_resize_mut)
            {
                cr.prev_ctrl = cur_ctrl;
            }
            if ctrl_just_pressed || ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
                self.commit_active_session();
                ctx.request_repaint();
            } else {
                let limit = i64::from(max_canvas_side(ctx));
                let (dx, dy) = ctx.input(|input| {
                    let step = if input.modifiers.shift { 10 } else { 1 };
                    let (ax, ay) = arrow_key_dir(input);
                    (ax * step, ay * step)
                });
                if (dx != 0 || dy != 0)
                    && let Some(cr) = self
                        .tab_mut()
                        .session
                        .as_mut()
                        .and_then(ActiveSession::as_canvas_resize_mut)
                {
                    cr.preview_size.0 = (i64::from(cr.preview_size.0) + dx).clamp(1, limit) as u32;
                    cr.preview_size.1 = (i64::from(cr.preview_size.1) + dy).clamp(1, limit) as u32;
                    ctx.request_repaint();
                }
            }
            return true;
        }
        if self.has_active_session() {
            if ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
                self.commit_active_session();
                ctx.request_repaint();
                return true;
            }
            let (dx, dy) = ctx.input(|input| {
                let step = if input.modifiers.ctrl || input.modifiers.command {
                    10.0_f32
                } else {
                    1.0_f32
                };
                let (ax, ay) = arrow_key_dir(input);
                (ax as f32 * step, ay as f32 * step)
            });
            if dx != 0.0 || dy != 0.0 {
                let tab = self.tab_mut();
                if let Some(session) = tab.session.as_mut() {
                    session.nudge(dx, dy);
                }
                tab.editor.mark_full_refresh();
                ctx.request_repaint();
                return true;
            }
        }
        false
    }

    fn handle_text_session_input(&mut self, ctx: &egui::Context) -> bool {
        if let Some(text) = self.tab().session.as_ref().and_then(ActiveSession::as_text) {
            let canvas_rect = ctx
                .read_response(egui::Id::new(CANVAS_ID))
                .map(|response| response.rect)
                .unwrap_or_else(|| ctx.content_rect());
            let zoom = self.tab().display_zoom.max(0.01);
            let origin = canvas_rect.min + text.anchor * zoom;
            let rect = egui::Rect::from_min_size(origin, text.last_bounds * zoom);
            let cursor_rect = egui::Rect::from_min_size(
                origin,
                egui::vec2(2.0, (text.params.size_px * zoom).max(12.0)),
            );
            ctx.output_mut(|output| {
                output.ime = Some(egui::output::IMEOutput { rect, cursor_rect });
            });
        }
        let mut text_changed = false;
        let mut commit_text = false;
        let mut nudged = false;
        let mut inserted = String::new();
        let mut backspace = false;
        let (shift_enter, plain_enter) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::Enter) && input.modifiers.shift,
                input.key_pressed(egui::Key::Enter)
                    && !input.modifiers.shift
                    && !input.modifiers.ctrl
                    && !input.modifiers.alt
                    && !input.modifiers.command,
            )
        });
        if shift_enter {
            inserted.push('\n');
        } else if plain_enter {
            commit_text = true;
        } else {
            ctx.input(|input| {
                let shortcut_mod =
                    input.modifiers.command || (input.modifiers.ctrl && !input.modifiers.alt);
                for event in &input.events {
                    match event {
                        egui::Event::Text(s)
                            if !shortcut_mod && !s.chars().any(char::is_control) =>
                        {
                            inserted.push_str(s);
                        }
                        egui::Event::Ime(egui::ImeEvent::Commit(s)) => {
                            inserted.push_str(s);
                        }
                        _ => {}
                    }
                }
                if !input.modifiers.ctrl
                    && !input.modifiers.alt
                    && !input.modifiers.command
                    && input.key_pressed(egui::Key::Backspace)
                {
                    backspace = true;
                }
            });
        }
        if commit_text {
            self.commit_active_session();
            ctx.request_repaint();
        } else if let Some(text) = self
            .tab_mut()
            .session
            .as_mut()
            .and_then(ActiveSession::as_text_mut)
        {
            if backspace && text.text.pop().is_some() {
                text_changed = true;
            }
            if !inserted.is_empty() {
                text.text.push_str(&inserted);
                text_changed = true;
            }
            let (dx, dy) = ctx.input(|input| {
                if !input.modifiers.ctrl && !input.modifiers.command {
                    return (0.0_f32, 0.0_f32);
                }
                let (ax, ay) = arrow_key_dir(input);
                (ax as f32 * 5.0, ay as f32 * 5.0)
            });
            if dx != 0.0 || dy != 0.0 {
                text.nudge(dx, dy);
                nudged = true;
                text_changed = true;
            }
            if text_changed {
                self.tab_mut().editor.mark_full_refresh();
                ctx.request_repaint();
            }
        }
        let has_shortcut_mod =
            ctx.input(|i| i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command);
        !has_shortcut_mod || nudged
    }

    fn dispatch_shortcuts(&mut self, ctx: &egui::Context, handled_session_key: bool) {
        let focus = ctx.memory(|memory| memory.focused());
        let layers_focused = self.layers_clicked && focus == Some(egui::Id::new(LAYERS_ID));
        let editor_shortcuts = focus.is_none_or(|id| id == egui::Id::new(CANVAS_ID));
        if !handled_session_key
            && !self.has_modal_open()
            && (editor_shortcuts || (layers_focused && !egui::Popup::is_any_open(ctx)))
            && !ctx.input(|input| input.pointer.any_down())
        {
            for command in self.shortcuts.commands(ctx, layers_focused) {
                if let Some(transform) = self
                    .tab()
                    .session
                    .as_ref()
                    .and_then(ActiveSession::as_transform)
                    && command != Command::Deselect
                    && (!transform.affine.is_identity()
                        || !matches!(command, Command::MovePixels | Command::MoveMask))
                {
                    continue;
                }
                self.execute_command(ctx, command);
                if self.has_modal_open() {
                    break;
                }
            }
            // A transform in progress ignores them, as it ignores commands.
            let transforming = self
                .tab()
                .session
                .as_ref()
                .and_then(ActiveSession::as_transform)
                .is_some_and(|transform| !transform.affine.is_identity());
            if !self.has_modal_open() && !transforming {
                for id in self.shortcuts.operations(ctx, layers_focused) {
                    self.run_operation(ctx, &id);
                    if self.has_modal_open() {
                        break;
                    }
                }
            }
        }
    }

    fn show_top_chrome(&mut self, ctx: &egui::Context) -> colors::RibbonOutput {
        let appearance = self.active_appearance();
        let theme = appearance.theme;
        let density = appearance.settings.density;
        let gap = density.float_gap();
        let bar_radius = appearance.settings.corners.bar_radius();
        let (bar_mx, bar_my) = density.bar_margin();
        let material = glass::Material::for_appearance(appearance);
        let window_radius = window_chrome::corner_radius(ctx, self.fullscreen);
        // Everything floats over the window's workspace backdrop.
        appearance.paint_workspace(
            &ctx.layer_painter(egui::LayerId::background()),
            ctx.content_rect(),
            f32::from(window_radius),
        );

        window_chrome::resize_edges(ctx, self.fullscreen);

        // The title bar, a sheet of glass over the workspace.
        egui::TopBottomPanel::top("menubar")
            .exact_height(TITLE_BAR_HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(material.fill(appearance.settings.surface.chrome_opacity()))
                    .corner_radius(egui::CornerRadius {
                        nw: window_radius,
                        ne: window_radius,
                        sw: 0,
                        se: 0,
                    })
                    .inner_margin(egui::Margin::symmetric(10, 0)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| {
                // A faint lit line where the title bar meets the workspace.
                let rect = ui.max_rect();
                ui.painter().hline(
                    ctx.content_rect().x_range(),
                    rect.bottom() + 0.5,
                    egui::Stroke::new(1.0_f32, material.border),
                );
                self.menu_bar(ui);
            });

        // The toolbar: icons floating on a translucent bar.
        egui::TopBottomPanel::top("command_bar")
            .default_height(26.0 + f32::from(bar_my) * 2.0 + f32::from(gap))
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: gap,
                right: gap,
                top: gap,
                bottom: 0,
            }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                glass::show_panel(
                    ui,
                    appearance,
                    bar_radius,
                    egui::Margin::symmetric(bar_mx, bar_my),
                    |ui| self.command_bar(ui),
                );
            });

        let ribbon = egui::TopBottomPanel::top("color_ribbon")
            // The content sizes the panel; the first frame already has its height.
            .default_height(colors::RIBBON_CONTENT_HEIGHT + 10.0 + 4.0)
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: gap,
                right: gap,
                top: 4,
                bottom: 0,
            }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                glass::show_panel(
                    ui,
                    appearance,
                    bar_radius,
                    egui::Margin::symmetric(8, 5),
                    |ui| {
                        colors::ribbon(
                            ui,
                            &mut self.palette,
                            self.colors_open,
                            &self.shortcuts.mouse,
                            theme,
                            &self.checker,
                        )
                    },
                )
                .inner
            })
            .inner;
        if ribbon.toggle_clicked {
            self.colors_open = !self.colors_open;
            if !self.colors_open {
                self.color_popup_rect = None;
            }
            ctx.request_repaint();
        }
        ribbon
    }

    fn show_status_bar(&mut self, ctx: &egui::Context) {
        let appearance = self.active_appearance();
        let theme = appearance.theme;
        let gap = appearance.settings.density.float_gap();
        let bar_radius = appearance.settings.corners.bar_radius();
        let mut triggered_notice_action = None;
        let mut cancel_file_io = false;
        egui::TopBottomPanel::bottom("status")
            .default_height(32.0 + f32::from(gap))
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: gap,
                right: gap,
                top: 0,
                bottom: gap,
            }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                glass::show_panel(
                    ui,
                    appearance,
                    bar_radius,
                    egui::Margin::symmetric(10, 4),
                    |ui| {
                        ui.horizontal(|ui| {
                            if let Some((notice, error)) = &self.notice {
                                let mut color = if *error {
                                    theme.error()
                                } else {
                                    theme.accent()
                                };
                                let mut fill = Color32::TRANSPARENT;
                                if *error && let Some(flash) = &mut self.error_flash {
                                    match flash.inverted(ui.ctx()) {
                                        Some(true) => (color, fill) = (theme.status_fill(), color),
                                        Some(false) => {}
                                        None => self.error_flash = None,
                                    }
                                }
                                // The frame is always present so that the text never moves.
                                egui::Frame::new()
                                    .fill(fill)
                                    .corner_radius(3)
                                    .inner_margin(egui::Margin::symmetric(4, 0))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(notice).size(12.0).color(color),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(notice);
                                    });
                                if let Some(action) = self.notice_action
                                    && ui
                                        .link(RichText::new(tr(action.label_key)).size(12.0))
                                        .clicked()
                                {
                                    triggered_notice_action = Some(action.command);
                                }
                            } else {
                                self.notice_action = None;
                                ui.label(theme.muted_label(tr("ready")));
                            }

                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if let Some(task) = &self.file_io {
                                    ui.label(tr(task.label_key()));
                                    ui.add(egui::Spinner::new());
                                    ui.add(egui::ProgressBar::new(task.progress).show_percentage());
                                    if task.is_cancelled() {
                                        ui.weak(tr("file-io-cancelling"));
                                    } else if ui.button(tr("cancel")).clicked() {
                                        cancel_file_io = true;
                                    }
                                    ui.separator();
                                }
                                if icon_button(
                                    ui,
                                    theme,
                                    ActionIcon::ZoomIn,
                                    true,
                                    false,
                                    vec2(20.0, 20.0),
                                    tr("zoom-enlarge"),
                                )
                                .clicked()
                                {
                                    self.step_zoom(ZOOM_IN_FACTOR);
                                }
                                let mut scale = self.tab().display_zoom * 100.0;
                                ui.spacing_mut().slider_width = 76.0;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut scale, 1.0..=3200.0)
                                            .logarithmic(true)
                                            .show_value(false)
                                            .clamping(egui::SliderClamping::Edits),
                                    )
                                    .on_hover_text(tr("continuous-zoom"))
                                    .changed()
                                {
                                    self.tab_mut().zoom = Some(scale / 100.0);
                                }
                                if icon_button(
                                    ui,
                                    theme,
                                    ActionIcon::ZoomOut,
                                    true,
                                    false,
                                    vec2(20.0, 20.0),
                                    tr("zoom-out"),
                                )
                                .clicked()
                                {
                                    self.step_zoom(ZOOM_OUT_FACTOR);
                                }
                                ui.menu_button(
                                    RichText::new(format!(
                                        "{:.0}%",
                                        self.tab().display_zoom * 100.0
                                    ))
                                    .size(12.0)
                                    .color(theme.text_primary()),
                                    |ui| {
                                        if ui.button(tr("fit-window")).clicked() {
                                            let tab = self.tab_mut();
                                            tab.zoom = None;
                                            tab.view.centered = false;
                                            ui.close();
                                        }
                                        if ui.button(tr("zoom-actual")).clicked() {
                                            self.tab_mut().zoom = Some(1.0);
                                            ui.close();
                                        }
                                        if ui.button("200%").clicked() {
                                            self.tab_mut().zoom = Some(2.0);
                                            ui.close();
                                        }
                                    },
                                );

                                ui.separator();
                                let tab = self.tab();
                                if let Some(coords) = tab.view.coords(&tab.editor.document) {
                                    ui.label(theme.muted_label(coords));
                                    ui.separator();
                                }
                                ui.label(
                                    theme.muted_label(tab.view.dimensions(&tab.editor.document)),
                                );
                            });
                        });
                    },
                );
            });
        if cancel_file_io {
            self.cancel_file_io();
        }
        if let Some(command) = triggered_notice_action {
            self.run_notice_action(ctx, command);
        }
    }

    fn show_workspace(&mut self, ctx: &egui::Context) {
        let appearance = self.active_appearance();
        let gap = appearance.settings.density.float_gap();
        let bar_radius = appearance.settings.corners.bar_radius();
        let tool_rail_width = if self.tool_rail_open {
            TOOL_RAIL_WIDTH
        } else {
            COLLAPSED_TOOL_RAIL_WIDTH
        };
        egui::SidePanel::left("tool_rail")
            .exact_width(tool_rail_width)
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: gap,
                right: 0,
                top: gap,
                bottom: gap,
            }))
            .show(ctx, |ui| {
                glass::show_panel(
                    ui,
                    appearance,
                    bar_radius,
                    egui::Margin::symmetric(4, 6),
                    |ui| {
                        if self.tool_rail_open {
                            self.tool_rail(ui);
                        } else {
                            self.collapsed_tool_rail(ui);
                        }
                    },
                );
            });

        // The canvas takes the rest of the window; the Layers and History
        // dock floats over its right side.
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(gap, 4)))
            .show(ctx, |ui| {
                if self.file_io.is_some() {
                    ui.disable();
                }
                self.workspace_tabs(ui);
                ui.add_space(2.0);
                self.poll_operation_preview(ctx);
                let zoom = self.canvas(ui);
                if zoom != self.tab().display_zoom {
                    self.tab_mut().display_zoom = zoom;
                    ctx.request_repaint();
                }
            });
        self.dock(ctx);
        self.trim_histories();
        // After the canvas, whose composite the tab thumbnail samples.
        self.refresh_thumbnails(ctx);
    }

    fn show_modals(&mut self, ctx: &egui::Context, ribbon: colors::RibbonOutput) {
        self.color_dropdown_popup(ctx, ribbon);
        self.dialogs(ctx);
        self.paste_resize_dialog(ctx);
        self.color_profile_dialog(ctx);
        self.geometry_dialogs(ctx);
        self.file_dialog_blocker(ctx);
        self.operation_dialog(ctx);
        if self.credits_open {
            self.credits_open = credits::show(ctx, &self.renderer);
        }
        self.preferences_dialog(ctx);
        if let Some(mut dialog) = self.shortcut_dialog.take()
            && !self
                .shortcuts
                .settings(ctx, &mut dialog, &self.plugin_texts)
        {
            self.shortcut_dialog = Some(dialog);
        }
        window_chrome::window_border(ctx, self.active_appearance().theme, self.fullscreen);
    }
}
