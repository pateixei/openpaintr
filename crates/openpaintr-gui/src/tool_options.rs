use super::gradient_tool::{GradientChannelMode, GradientParams, GradientRepeat, GradientShape};
use super::i18n::text as tr;
use super::session::ActiveSession;
use super::text_tool::{TextAlign, TextParams};
use super::theme::Theme;
use super::tolerance::{AlphaMatchMode, FillPattern, StrokeBlend};
use super::tools::ToolContext;
use super::vector_tools::{
    CurveKind, DashPreset, LineCapStyle, LineCurveParams, ShapeFamily, ShapeFillMode, ShapeKind,
    ShapeParams,
};
use super::widgets::enum_combo;
use super::widgets::translated;
use super::{App, MAX_BRUSH_DIAMETER, MAX_OUTLINE_THICKNESS, text_tool, tool_icons, tools};
use eframe::egui;
use eframe::egui::RichText;

impl App {
    /// Applies `update` to the active session, if any, and schedules a full
    /// canvas refresh so its preview is re-rendered.
    pub(super) fn update_session(&mut self, update: impl FnOnce(&mut ActiveSession)) {
        let tab = self.tab_mut();
        if let Some(session) = tab.session.as_mut() {
            update(session);
            tab.editor.mark_full_refresh();
        }
    }

    /// Contextual options for the active tool when no editing session is open.
    pub(super) fn tool_options(&mut self, ui: &mut egui::Ui, compact: bool, wrap_wand: bool) {
        let theme = self.settings.theme;
        ui.label(theme.muted_label(tr("tool-field")));
        let mut controller = tools::controller(self.tool);
        tool_icons::paint_small_tool(ui, controller.tool());
        ui.label(theme.section_label(self.tool.label()));

        ui.spacing_mut().slider_width = if compact { 50.0 } else { 80.0 };
        controller.options_ui(ui, &mut ToolContext { app: self }, wrap_wand);
    }

    /// Diameter and hardness sliders shared by the brush-like tools.
    pub(super) fn brush_size_controls(
        &mut self,
        ui: &mut egui::Ui,
        size_key: &str,
        hardness_key: &str,
    ) {
        let theme = self.settings.theme;
        labeled_slider(
            ui,
            theme,
            size_key,
            &mut self.tool_settings.diameter,
            1..=MAX_BRUSH_DIAMETER,
            " px",
        );
        labeled_slider(
            ui,
            theme,
            hardness_key,
            &mut self.tool_settings.hardness,
            0..=100,
            "%",
        );
    }

    /// Tolerance-based options moved to a second toolbar row on narrow windows.
    pub(super) fn wrapped_tool_options(&mut self, ui: &mut egui::Ui) {
        tools::controller(self.tool).wrapped_options_ui(ui, &mut ToolContext { app: self });
    }

    pub(super) fn session_commit_buttons(&mut self, ui: &mut egui::Ui) {
        if ui
            .button(tr("apply"))
            .on_hover_text(tr("confirm-edits"))
            .clicked()
        {
            self.commit_active_session();
        }
        if ui
            .button(tr("cancel"))
            .on_hover_text(tr("cancel-edits"))
            .clicked()
        {
            self.cancel_active_session(ui.ctx());
        }
    }

    pub(super) fn tolerance_options(&mut self, ui: &mut egui::Ui, id_salt: &str) {
        let theme = self.settings.theme;
        labeled_slider(
            ui,
            theme,
            "tolerance-field",
            &mut self.tool_settings.color_tolerance,
            0..=100,
            "%",
        );
        enum_combo(
            ui,
            id_salt,
            Some(125.0),
            &mut self.tool_settings.alpha_match,
            &AlphaMatchMode::ALL,
            translated(AlphaMatchMode::label_key),
        );
    }

    pub(super) fn wand_options(&mut self, ui: &mut egui::Ui) {
        self.tolerance_options(ui, "wand_alpha");
        ui.checkbox(
            &mut self.tool_settings.wand_contiguous,
            tr("contiguous-feminine"),
        );
        ui.checkbox(
            &mut self.tool_settings.wand_composite,
            tr("sample-composite"),
        );
    }

    pub(super) fn bucket_options(&mut self, ui: &mut egui::Ui) {
        self.tolerance_options(ui, "bucket_alpha");
        Self::pattern_selector(ui, "bucket_pattern", &mut self.tool_settings.fill_pattern);
        Self::blend_selector(ui, "bucket_blend", &mut self.tool_settings.stroke_blend);
        ui.checkbox(&mut self.tool_settings.bucket_contiguous, tr("contiguous"));
        ui.checkbox(
            &mut self.tool_settings.bucket_composite,
            tr("sample-composite"),
        );
    }

    pub(super) fn pattern_selector(
        ui: &mut egui::Ui,
        id_salt: &str,
        pattern: &mut FillPattern,
    ) -> bool {
        enum_combo(
            ui,
            id_salt,
            Some(110.0),
            pattern,
            &FillPattern::ALL,
            translated(FillPattern::label_key),
        )
    }

    pub(super) fn blend_selector(
        ui: &mut egui::Ui,
        id_salt: &str,
        blend: &mut StrokeBlend,
    ) -> bool {
        enum_combo(
            ui,
            id_salt,
            Some(90.0),
            blend,
            &StrokeBlend::ALL,
            translated(StrokeBlend::label_key),
        )
    }

    pub(super) fn gradient_controls(ui: &mut egui::Ui, p: &mut GradientParams) -> bool {
        let mut changed = false;
        changed |= enum_combo(
            ui,
            "grad_shape",
            Some(115.0),
            &mut p.shape,
            &GradientShape::ALL,
            translated(GradientShape::label_key),
        );
        changed |= enum_combo(
            ui,
            "grad_repeat",
            Some(96.0),
            &mut p.repeat,
            &GradientRepeat::ALL,
            translated(GradientRepeat::label_key),
        );
        changed |= enum_combo(
            ui,
            "grad_channel",
            Some(98.0),
            &mut p.channel_mode,
            &GradientChannelMode::ALL,
            translated(GradientChannelMode::label_key),
        );
        changed |= ui.checkbox(&mut p.dither, tr("dither")).changed();
        changed | Self::blend_selector(ui, "grad_blend", &mut p.blend)
    }

    pub(super) fn line_curve_controls(ui: &mut egui::Ui, p: &mut LineCurveParams) -> bool {
        let mut changed = false;
        changed |= enum_combo(
            ui,
            "curve_kind",
            Some(100.0),
            &mut p.kind,
            &CurveKind::ALL,
            translated(CurveKind::label_key),
        );
        changed |= ui
            .add(egui::Slider::new(&mut p.thickness, 1..=MAX_OUTLINE_THICKNESS).suffix(" px"))
            .changed();
        changed |= enum_combo(
            ui,
            "dash_preset",
            Some(105.0),
            &mut p.dash,
            &DashPreset::ALL,
            translated(DashPreset::label_key),
        );
        changed |= enum_combo(
            ui,
            "start_cap",
            Some(96.0),
            &mut p.start_cap,
            &LineCapStyle::ALL,
            translated(LineCapStyle::label_key),
        );
        changed |= enum_combo(
            ui,
            "end_cap",
            Some(96.0),
            &mut p.end_cap,
            &LineCapStyle::ALL,
            translated(LineCapStyle::label_key),
        );
        changed | Self::blend_selector(ui, "line_blend", &mut p.blend)
    }

    pub(super) fn shape_controls(ui: &mut egui::Ui, p: &mut ShapeParams) -> bool {
        let mut changed = shape_picker(ui, &mut p.kind);
        changed |= enum_combo(
            ui,
            "shape_fill_mode",
            Some(120.0),
            &mut p.fill_mode,
            &ShapeFillMode::ALL,
            translated(ShapeFillMode::label_key),
        );
        changed |= ui
            .add(egui::Slider::new(&mut p.thickness, 1..=MAX_OUTLINE_THICKNESS).suffix(" px"))
            .changed();
        if p.kind == ShapeKind::RoundedRect {
            changed |= ui
                .add(
                    egui::DragValue::new(&mut p.corner_radius)
                        .range(0.0..=120.0)
                        .prefix("R "),
                )
                .changed();
        }
        changed |= Self::pattern_selector(ui, "shape_pattern", &mut p.pattern);
        changed | Self::blend_selector(ui, "shape_blend", &mut p.blend)
    }

    pub(super) fn text_controls(
        ui: &mut egui::Ui,
        families: &[String],
        p: &mut TextParams,
    ) -> bool {
        let mut changed = false;
        let prev_f = p.family.clone();
        egui::ComboBox::from_id_salt("text_family")
            .width(115.0)
            .selected_text(family_name(&p.family))
            .show_ui(ui, |ui| {
                for fam in families {
                    ui.selectable_value(&mut p.family, fam.clone(), family_name(fam));
                }
            });
        changed |= p.family != prev_f;
        changed |= ui
            .add(
                egui::DragValue::new(&mut p.size_px)
                    .range(6.0..=240.0)
                    .suffix(" px"),
            )
            .changed();
        for (flag, label, tooltip) in [
            (&mut p.bold, "B", "text-bold"),
            (&mut p.italic, "I", "text-italic"),
            (&mut p.underline, "U", "text-underline"),
            (&mut p.strikethrough, "S", "text-strikethrough"),
        ] {
            if ui
                .selectable_label(*flag, label)
                .on_hover_text(tr(tooltip))
                .clicked()
            {
                *flag = !*flag;
                changed = true;
            }
        }
        changed |= enum_combo(
            ui,
            "text_align",
            Some(82.0),
            &mut p.align,
            &TextAlign::ALL,
            translated(TextAlign::label_key),
        );
        changed | Self::blend_selector(ui, "text_blend", &mut p.blend)
    }
}

/// A muted field label followed by its slider.
pub(super) fn labeled_slider<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    theme: Theme,
    label_key: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    suffix: &str,
) -> egui::Response {
    ui.label(theme.muted_label(tr(label_key)));
    ui.add(egui::Slider::new(value, range).suffix(suffix))
}

fn shape_picker(ui: &mut egui::Ui, kind: &mut ShapeKind) -> bool {
    let trigger_size = egui::vec2(158.0, ui.spacing().interact_size.y.max(22.0));
    let (rect, trigger) = ui.allocate_exact_size(trigger_size, egui::Sense::click());
    trigger.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::ComboBox,
            ui.is_enabled(),
            tr(kind.label_key()),
        )
    });

    let visuals = ui.style().interact(&trigger);
    ui.painter().rect(
        rect,
        visuals.corner_radius,
        visuals.bg_fill,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 13.0, rect.center().y),
        egui::vec2(16.0, 16.0),
    );
    tool_icons::paint_shape_preview(ui.painter(), icon_rect, *kind, visuals.text_color());

    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 26.0, rect.top()),
        egui::pos2(rect.right() - 18.0, rect.bottom()),
    );
    let galley = ui.painter().layout(
        tr(kind.label_key()).to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        visuals.text_color(),
        text_rect.width().max(1.0),
    );
    ui.painter().with_clip_rect(text_rect).galley(
        egui::pos2(
            text_rect.left(),
            text_rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        visuals.text_color(),
    );

    let arrow_center = egui::pos2(rect.right() - 9.0, rect.center().y);
    let arrow = [
        arrow_center + egui::vec2(-3.5, -1.5),
        arrow_center + egui::vec2(3.5, -1.5),
        arrow_center + egui::vec2(0.0, 2.5),
    ];
    ui.painter().add(egui::Shape::convex_polygon(
        arrow.to_vec(),
        visuals.text_color(),
        egui::Stroke::NONE,
    ));

    let mut changed = false;
    egui::Popup::menu(&trigger)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            changed |= shape_grid_ui(ui, kind);
        });

    changed
}

/// Reusable 6-column visual grid of every built-in shape, grouped by family.
pub(crate) fn shape_grid_ui(ui: &mut egui::Ui, kind: &mut ShapeKind) -> bool {
    const COLS: usize = 6;
    const TILE_SIZE: f32 = 34.0;
    const PREVIEW_SIZE: f32 = 22.0;

    let theme = if ui.visuals().dark_mode {
        Theme::Dark
    } else {
        Theme::Light
    };

    let mut changed = false;
    ui.set_min_width(COLS as f32 * (TILE_SIZE + 4.0) + 8.0);
    egui::ScrollArea::vertical()
        .max_height(380.0)
        .show(ui, |ui| {
            for (fam_idx, fam) in ShapeFamily::ALL.iter().copied().enumerate() {
                if fam_idx > 0 {
                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(2.0);
                }
                ui.label(RichText::new(tr(fam.label_key())).strong().size(11.0));
                ui.add_space(2.0);
                let shapes: Vec<ShapeKind> = ShapeKind::ALL
                    .iter()
                    .copied()
                    .filter(|k| k.family() == fam)
                    .collect();
                for row in shapes.chunks(COLS) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        for &k in row {
                            let selected = *kind == k;
                            let (tile_rect, resp) = ui.allocate_exact_size(
                                egui::vec2(TILE_SIZE, TILE_SIZE),
                                egui::Sense::click(),
                            );
                            resp.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    ui.is_enabled(),
                                    selected,
                                    tr(k.label_key()),
                                )
                            });
                            let fill = if selected {
                                theme.pill_active_fill()
                            } else if resp.hovered() {
                                theme.hover_fill()
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let border = if selected {
                                egui::Stroke::new(1.0_f32, theme.accent().linear_multiply(0.55))
                            } else {
                                egui::Stroke::NONE
                            };
                            ui.painter().rect(
                                tile_rect,
                                egui::CornerRadius::same(5),
                                fill,
                                border,
                                egui::StrokeKind::Inside,
                            );
                            let ink = if selected {
                                theme.pill_active_fg()
                            } else {
                                theme.text_primary()
                            };
                            let preview_rect = egui::Rect::from_center_size(
                                tile_rect.center(),
                                egui::vec2(PREVIEW_SIZE, PREVIEW_SIZE),
                            );
                            tool_icons::paint_shape_preview(ui.painter(), preview_rect, k, ink);
                            if resp.on_hover_text(tr(k.label_key())).clicked() {
                                if *kind != k {
                                    *kind = k;
                                    changed = true;
                                }
                                ui.close();
                            }
                        }
                    });
                }
            }
        });
    changed
}

fn family_name(family: &str) -> &str {
    text_tool::family_label_key(family).map_or(family, tr)
}
