use std::f32::consts::TAU;

use eframe::egui::{
    self, Color32, CornerRadius, Mesh, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
    ecolor::Hsva, pos2, vec2,
};
use openpaintr_core::Pixel;

use super::{ColorPalette, PalettePreset, RibbonSwatch};
use crate::{
    i18n::{self, text as tr},
    mouse_shortcuts::{MouseAction, MouseBindings, Scope, Trigger},
    theme::Theme,
    tool_icons::{self, ActionIcon},
    widgets::{paint_checker, pixel_to_color32},
};

pub enum PaletteAction {
    None,
    SavePalette,
    LoadPalette,
}

pub struct RibbonOutput {
    pub chevron_rect: Rect,
    pub rect: Rect,
    pub toggle_clicked: bool,
}

pub const RIBBON_CONTENT_HEIGHT: f32 = 24.0;

pub fn ribbon(
    ui: &mut egui::Ui,
    palette: &mut ColorPalette,
    open: bool,
    mouse: &MouseBindings,
    theme: Theme,
    checker: &egui::TextureHandle,
) -> RibbonOutput {
    ui.set_height(RIBBON_CONTENT_HEIGHT);
    let row = ui.horizontal(|ui| {
        ui.set_height(RIBBON_CONTENT_HEIGHT);
        ui.spacing_mut().item_spacing.x = 6.0;

        let swatches = RibbonSwatch::ALL.map(|swatch| {
            let (slot, response) =
                ui.allocate_exact_size(vec2(18.0, RIBBON_CONTENT_HEIGHT), Sense::click());
            let action = mouse.click(&response, Scope::ColorRibbonSwatch, false);
            if action == Some(MouseAction::RibbonSwatchSecondary) {
                palette.secondary = palette.primary_swatches[swatch as usize];
            } else if action == Some(MouseAction::RibbonSwatchPrimary)
                || (response.clicked() && !response.clicked_by(egui::PointerButton::Primary))
            {
                palette.selected_swatch = swatch;
                palette.editing_secondary = false;
            }
            (
                swatch,
                Rect::from_center_size(slot.center(), vec2(18.0, 18.0)),
                response,
            )
        });

        let primary = palette.primary();
        let opacity = (u16::from(primary.0[3]) * 100 + 127) / 255;
        if let Some(alpha) = alpha_bar(
            ui,
            theme,
            vec2(108.0, RIBBON_CONTENT_HEIGHT),
            primary,
            checker,
            &i18n::format("color-ribbon-opacity", &[&opacity]),
        ) {
            palette.editing_secondary = false;
            palette.set_active_alpha(alpha);
        }

        // Middle: fill remaining space before the 26px right Chevron button
        let chevron_w = 26.0_f32;
        let gap = ui.spacing().item_spacing.x;
        let bar_w = (ui.available_width() - chevron_w - gap).max(32.0);
        let (bar_slot, bar_resp) =
            ui.allocate_exact_size(vec2(bar_w, RIBBON_CONTENT_HEIGHT), Sense::click_and_drag());
        let bar_rect = Rect::from_center_size(bar_slot.center(), vec2(bar_w, 16.0));
        let radius = 8.0_f32.min(bar_rect.width() * 0.25);

        if (bar_resp.hovered() || bar_resp.dragged()) && !bar_resp.is_pointer_button_down_on() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if (bar_resp.clicked() || bar_resp.dragged() || bar_resp.is_pointer_button_down_on())
            && let Some(ptr) = bar_resp.interact_pointer_pos()
        {
            let span = (bar_rect.width() - 2.0 * radius).max(1.0);
            let hue = ((ptr.x - (bar_rect.left() + radius)) / span).clamp(0.0, 1.0);
            palette.set_primary_hue(hue);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let left_cap_center = pos2(bar_rect.left() + radius, bar_rect.center().y);
        let right_cap_center = pos2(bar_rect.right() - radius, bar_rect.center().y);
        let red: Color32 = Hsva::new(0.0, 1.0, 1.0, 1.0).into();
        let p = ui.painter();
        p.circle_filled(left_cap_center, radius, red);
        p.circle_filled(right_cap_center, radius, red);

        let strip_rect = Rect::from_min_max(
            pos2(left_cap_center.x, bar_rect.top()),
            pos2(right_cap_center.x, bar_rect.bottom()),
        );
        paint_horizontal_gradient_mesh(p, strip_rect, 48, |t| Hsva::new(t, 1.0, 1.0, 1.0).into());
        p.rect_stroke(
            bar_rect,
            CornerRadius::same(radius.round() as u8),
            Stroke::new(1.0_f32, theme.border_color()),
            StrokeKind::Outside,
        );

        // The spectrum edits the custom swatch.
        let custom = palette.primary_swatches[RibbonSwatch::Custom as usize];
        let hue = custom.hsva.h;
        let marker_x = egui::lerp(strip_rect.left()..=strip_rect.right(), hue);
        let marker_pos = pos2(marker_x, bar_rect.center().y);
        let marker_fill: Color32 = Hsva::new(hue, 1.0, 1.0, 1.0).into();
        p.circle_stroke(
            marker_pos,
            6.5,
            Stroke::new(1.0_f32, Color32::from_black_alpha(110)),
        );
        p.circle_filled(marker_pos, 6.0, marker_fill);
        p.circle_stroke(marker_pos, 6.0, Stroke::new(2.0_f32, Color32::WHITE));

        for (swatch, rect, response) in swatches {
            let pixel = palette.primary_swatches[swatch as usize].pixel;
            let selected = swatch == palette.selected_swatch;
            let border = if selected || response.has_focus() {
                Stroke::new(1.5_f32, theme.accent())
            } else {
                Stroke::new(1.0_f32, theme.border_color())
            };
            paint_color_swatch(p, Some(checker), rect, pixel, 4.0, border);
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    ui.is_enabled(),
                    selected,
                    swatch.label(),
                )
            });
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_ui(|ui| {
                    ui.label(swatch.label());
                    ui.monospace(format_hex(pixel.0));
                });
        }

        // Right: 26x24 Chevron toggle button
        let chevron_resp = tool_icons::icon_button(
            ui,
            theme,
            if open {
                ActionIcon::ChevronUp
            } else {
                ActionIcon::ChevronDown
            },
            true,
            open,
            vec2(chevron_w, RIBBON_CONTENT_HEIGHT),
            if open {
                tr("close-colors")
            } else {
                tr("open-colors")
            },
        );
        (chevron_resp.rect, chevron_resp.clicked())
    });
    RibbonOutput {
        chevron_rect: row.inner.0,
        rect: row.response.rect,
        toggle_clicked: row.inner.1,
    }
}

pub fn picker(
    ui: &mut egui::Ui,
    palette: &mut ColorPalette,
    mouse: &MouseBindings,
    theme: Theme,
    checker: &egui::TextureHandle,
) -> PaletteAction {
    let mut action = PaletteAction::None;

    // 1. Overlapping Primary / Secondary color squares + swap + sRGB + reset + Mais/Menos
    ui.horizontal(|ui| {
        let (box_rect, _) = ui.allocate_exact_size(vec2(38.0, 36.0), Sense::hover());
        let prim_rect = Rect::from_min_size(box_rect.min + vec2(1.0, 1.0), vec2(22.0, 22.0));
        let sec_rect = Rect::from_min_size(box_rect.min + vec2(14.0, 13.0), vec2(22.0, 22.0));
        // Register the foreground swatch second so egui's hit-testing matches paint order.
        let (prim_resp, sec_resp) = if palette.editing_secondary {
            let p = ui.interact(prim_rect, ui.id().with("palette_prim"), Sense::click());
            let s = ui.interact(sec_rect, ui.id().with("palette_sec"), Sense::click());
            (p, s)
        } else {
            let s = ui.interact(sec_rect, ui.id().with("palette_sec"), Sense::click());
            let p = ui.interact(prim_rect, ui.id().with("palette_prim"), Sense::click());
            (p, s)
        };
        if prim_resp.clicked() {
            palette.editing_secondary = false;
        } else if sec_resp.clicked() {
            palette.editing_secondary = true;
        }
        let draw_swatch = |rect: Rect, px: Pixel, selected: bool| {
            let border = Stroke::new(
                if selected { 1.8_f32 } else { 1.0_f32 },
                if selected {
                    theme.accent()
                } else {
                    theme.border_color()
                },
            );
            paint_color_swatch(ui.painter(), Some(checker), rect, px, 4.0, border);
        };
        if palette.editing_secondary {
            draw_swatch(prim_rect, palette.primary(), false);
            draw_swatch(sec_rect, palette.secondary(), true);
        } else {
            draw_swatch(sec_rect, palette.secondary(), false);
            draw_swatch(prim_rect, palette.primary(), true);
        }
        prim_resp.on_hover_text(tr("primary-color"));
        sec_resp.on_hover_text(tr("secondary-color"));

        if tool_icons::icon_button(
            ui,
            theme,
            ActionIcon::Swap,
            true,
            false,
            vec2(24.0, 24.0),
            tr("swap-color-hint"),
        )
        .clicked()
        {
            palette.swap();
        }
        {
            let [r, g, b, alpha] = palette.active_color().pixel.0;
            let mut rgb = [r, g, b];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                palette.set_active_rgba([rgb[0], rgb[1], rgb[2], alpha]);
            }
        }
        if ui
            .small_button(tr("reset-colors-short"))
            .on_hover_text(tr("restore-black-white"))
            .clicked()
        {
            palette.reset();
        }
        if ui
            .small_button(if palette.expanded {
                tr("less")
            } else {
                tr("more")
            })
            .on_hover_text(tr("toggle-numeric-color"))
            .clicked()
        {
            palette.expanded = !palette.expanded;
        }
    });

    // 2. Centered HSV Color Wheel
    let radius = 64.0_f32;
    let wheel_size = radius * 2.0 + 4.0;
    let avail_w = ui.available_width().max(wheel_size);
    let (row_rect, _) = ui.allocate_exact_size(vec2(avail_w, wheel_size), Sense::hover());
    let wheel_rect = Rect::from_center_size(row_rect.center(), Vec2::splat(wheel_size));
    let response = ui.interact(
        wheel_rect,
        ui.id().with("color_wheel"),
        Sense::click_and_drag(),
    );
    let center = wheel_rect.center();

    let modifiers = ui.ctx().input(|i| i.modifiers);
    if let Some(pointer) = response.interact_pointer_pos()
        && let Some(btn) = MouseBindings::active_button(ui.ctx())
    {
        let delta = pointer - center;
        let dist = delta.length();
        let origin_in_wheel = ui
            .ctx()
            .input(|i| i.pointer.press_origin())
            .is_some_and(|origin| (origin - center).length() <= radius + 6.0);
        if dist <= radius + 6.0 || (response.dragged() && origin_in_wheel) {
            let h = (delta.y.atan2(delta.x) / TAU).rem_euclid(1.0);
            let sat = (dist / radius).clamp(0.0, 1.0);
            let action = mouse.at(ui.ctx(), Scope::ColorWheel, Trigger::Button(btn), modifiers);
            let target_secondary = match action {
                Some(MouseAction::ColorSecondary) => true,
                Some(MouseAction::ColorPrimary) => false,
                _ => palette.editing_secondary,
            };
            palette.editing_secondary = target_secondary;
            let color = palette.edit_active_color();
            let hsva = &mut color.hsva;
            match action {
                Some(MouseAction::ColorHue) => {
                    hsva.h = h;
                }
                Some(MouseAction::ColorSaturation) => {
                    hsva.s = sat;
                }
                Some(MouseAction::ColorSnap) => {
                    hsva.h = snap_hue(h);
                    hsva.s = sat;
                }
                Some(MouseAction::ColorSnapHue) => {
                    hsva.h = snap_hue(h);
                }
                _ => {
                    hsva.h = h;
                    hsva.s = sat;
                }
            }
            color.update_rgb();
        }
    }

    let active_hsva = palette.active_color().hsva;
    let steps = 48;
    let mut wheel = Mesh::default();
    wheel.colored_vertex(center, Hsva::new(0.0, 0.0, active_hsva.v, 1.0).into());
    for i in 0..=steps {
        let hue = i as f32 / steps as f32;
        let position = center + Vec2::angled(hue * TAU) * radius;
        wheel.colored_vertex(position, Hsva::new(hue, 1.0, active_hsva.v, 1.0).into());
    }
    for i in 1..=steps {
        wheel.add_triangle(0, i as u32, (i + 1) as u32);
    }
    ui.painter().add(wheel);
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(1.0_f32, theme.border_color()));
    let marker = center + Vec2::angled(active_hsva.h * TAU) * (active_hsva.s * radius);
    ui.painter().circle_filled(marker, 4.5, Color32::WHITE);
    ui.painter()
        .circle_stroke(marker, 4.5, Stroke::new(1.5_f32, theme.text_primary()));

    // 3. Value / Brightness Gradient Bar + Opacity / Alpha Gradient Bar
    let bar_width = ui.available_width().max(80.0);
    let Hsva { h, s, v, .. } = active_hsva;
    if let Some(next_v) = gradient_bar(
        ui,
        theme,
        vec2(bar_width, 13.0),
        v,
        None,
        |t| Hsva::new(h, s, t, 1.0).into(),
        tr("brightness"),
    ) {
        let color = palette.edit_active_color();
        color.hsva.v = next_v;
        color.update_rgb();
    }

    if let Some(alpha) = alpha_bar(
        ui,
        theme,
        vec2(bar_width, 13.0),
        palette.active_color().pixel,
        checker,
        tr("opacity"),
    ) {
        palette.set_active_alpha(alpha);
    }

    // 4. Expanded numeric RGB / HSV / Hex / Alpha editor
    if palette.expanded {
        let current = palette.active_color().pixel.0;
        if current != palette.hex_last {
            palette.hex_draft = format_hex(current);
            palette.hex_last = current;
        }
        let mut rgb = [current[0], current[1], current[2]];
        let mut alpha = current[3];
        let mut rgb_changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new("RGB").size(11.0).color(theme.text_muted()));
            for ch in &mut rgb {
                rgb_changed |= ui
                    .add(egui::DragValue::new(ch).speed(1).range(0..=255))
                    .changed();
            }
        });
        if rgb_changed {
            palette.set_active_rgba([rgb[0], rgb[1], rgb[2], alpha]);
        }

        let hsva = palette.active_color().hsva;
        let mut h_deg = (hsva.h * 360.0).round() as i32;
        let mut s_pct = (hsva.s * 100.0).round() as i32;
        let mut v_pct = (hsva.v * 100.0).round() as i32;
        let mut hsv_changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new("HSV").size(11.0).color(theme.text_muted()));
            hsv_changed |= ui
                .add(egui::DragValue::new(&mut h_deg).range(0..=360).suffix("°"))
                .changed();
            hsv_changed |= ui
                .add(egui::DragValue::new(&mut s_pct).range(0..=100).suffix("%"))
                .changed();
            hsv_changed |= ui
                .add(egui::DragValue::new(&mut v_pct).range(0..=100).suffix("%"))
                .changed();
        });
        if hsv_changed {
            let color = palette.edit_active_color();
            color.hsva.h = (h_deg.rem_euclid(360) as f32) / 360.0;
            color.hsva.s = (s_pct.clamp(0, 100) as f32) / 100.0;
            color.hsva.v = (v_pct.clamp(0, 100) as f32) / 100.0;
            color.update_rgb();
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new("Hex").size(11.0).color(theme.text_muted()));
            let resp =
                ui.add(egui::TextEdit::singleline(&mut palette.hex_draft).desired_width(68.0));
            if resp.changed()
                && let Some(parsed) = parse_hex(&palette.hex_draft)
            {
                palette.set_active_rgba(parsed);
                palette.hex_last = parsed;
            }
            ui.label(
                RichText::new(tr("alpha"))
                    .size(11.0)
                    .color(theme.text_muted()),
            );
            if ui
                .add(egui::DragValue::new(&mut alpha).speed(1).range(0..=255))
                .changed()
            {
                palette.set_active_alpha(alpha);
            }
        });
    }

    // 5. Palette swatches grid & management toolbar
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        if ui
            .small_button("+")
            .on_hover_text(tr("add-palette-color"))
            .clicked()
        {
            palette.add_current_swatch();
        }
        ui.menu_button(tr("palette"), |ui| {
            for preset in PalettePreset::ALL {
                if ui.button(preset.label()).clicked() {
                    palette.apply_preset(preset);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(tr("load-file")).clicked() {
                action = PaletteAction::LoadPalette;
                ui.close();
            }
            if ui.button(tr("save-file")).clicked() {
                action = PaletteAction::SavePalette;
                ui.close();
            }
        });
    });

    let active_rgba = palette.active_color().pixel.0;
    let swatch_size = 17.0_f32;
    let gap = 3.0_f32;
    let cols = ((ui.available_width() + gap) / (swatch_size + gap))
        .floor()
        .max(4.0) as usize;
    let mut remove_idx: Option<usize> = None;
    let mut picked: Option<[u8; 4]> = None;

    egui::ScrollArea::vertical()
        .id_salt("palette_swatches")
        .max_height(160.0)
        .show(ui, |ui| {
            for (row_idx, chunk) in palette.swatches.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (col_idx, &rgba) in chunk.iter().enumerate() {
                        let idx = row_idx * cols + col_idx;
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(swatch_size, swatch_size), Sense::click());
                        let selected = active_rgba == rgba;
                        let border = Stroke::new(
                            if selected { 1.8_f32 } else { 1.0_f32 },
                            if selected {
                                theme.accent()
                            } else {
                                theme.border_color()
                            },
                        );
                        paint_color_swatch(
                            ui.painter(),
                            Some(checker),
                            rect,
                            Pixel(rgba),
                            4.0,
                            border,
                        );
                        if resp.clicked() {
                            picked = Some(rgba);
                        } else if resp.secondary_clicked() && palette.swatches.len() > 1 {
                            remove_idx = Some(idx);
                        }
                        resp.on_hover_text(tr("palette-swatch-help"));
                    }
                });
            }
        });
    if let Some(rgba) = picked {
        palette.set_active_rgba(rgba);
    } else if let Some(idx) = remove_idx {
        palette.swatches.remove(idx);
        palette.autosave();
    }

    action
}

pub fn format_hex([r, g, b, a]: [u8; 4]) -> String {
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{a:02X}{r:02X}{g:02X}{b:02X}")
    }
}

pub fn parse_hex(raw: &str) -> Option<[u8; 4]> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if hex.len() == 6 {
        let v = u32::from_str_radix(hex, 16).ok()?;
        Some([
            ((v >> 16) & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            (v & 0xff) as u8,
            255,
        ])
    } else if hex.len() == 8 {
        let v = u32::from_str_radix(hex, 16).ok()?;
        Some([
            ((v >> 16) & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            (v & 0xff) as u8,
            ((v >> 24) & 0xff) as u8,
        ])
    } else {
        None
    }
}

fn alpha_bar(
    ui: &mut egui::Ui,
    theme: Theme,
    size: Vec2,
    pixel: Pixel,
    checker: &egui::TextureHandle,
    tooltip: &str,
) -> Option<u8> {
    let [r, g, b, a] = pixel.0;
    let quantize = |value: f32| (value * 255.0).round() as u8;
    gradient_bar(
        ui,
        theme,
        size,
        f32::from(a) / 255.0,
        Some(checker),
        |t| Color32::from_rgba_unmultiplied(r, g, b, quantize(t)),
        tooltip,
    )
    .map(quantize)
}

fn gradient_bar(
    ui: &mut egui::Ui,
    theme: Theme,
    size: Vec2,
    value: f32,
    checker: Option<&egui::TextureHandle>,
    color_at: impl Fn(f32) -> Color32,
    tooltip: &str,
) -> Option<f32> {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let inner = Rect::from_center_size(rect.center(), vec2(size.x - 8.0, size.y.min(20.0) - 4.0));
    let updated = resp
        .interact_pointer_pos()
        .map(|pos| ((pos.x - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0));
    let value = updated.unwrap_or(value);
    let p = ui.painter();
    if let Some(tex) = checker {
        let tiles = vec2(
            (inner.width() / 8.0).max(1.0),
            (inner.height() / 8.0).max(1.0),
        );
        paint_checker(p, tex, inner, tiles);
    }
    paint_horizontal_gradient_mesh(p, inner, 24, color_at);
    p.rect_stroke(
        inner,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, theme.border_color()),
        StrokeKind::Outside,
    );

    let handle_x = egui::lerp(inner.left()..=inner.right(), value.clamp(0.0, 1.0));
    let handle_pos = Pos2::new(handle_x, inner.center().y);
    p.circle_filled(handle_pos, 5.5, Color32::WHITE);
    p.circle_stroke(handle_pos, 5.5, Stroke::new(1.8_f32, theme.accent()));

    resp.widget_info(|| {
        egui::WidgetInfo::slider(ui.is_enabled(), f64::from(value) * 100.0, tooltip)
    });
    resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text(tooltip);
    updated
}

pub(crate) fn paint_color_swatch(
    painter: &egui::Painter,
    checker: Option<&egui::TextureHandle>,
    rect: Rect,
    pixel: Pixel,
    corner_radius: f32,
    border: Stroke,
) {
    if pixel.0[3] < 255
        && let Some(checker) = checker
    {
        paint_checker(painter, checker, rect, vec2(2.0, 2.0));
    }
    painter.rect_filled(rect, corner_radius, pixel_to_color32(pixel));
    painter.rect_stroke(rect, corner_radius, border, StrokeKind::Outside);
}

fn paint_horizontal_gradient_mesh(
    painter: &egui::Painter,
    rect: Rect,
    steps: usize,
    color_at: impl Fn(f32) -> Color32,
) {
    let mut mesh = Mesh::default();
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = egui::lerp(rect.left()..=rect.right(), t);
        let color = color_at(t);
        mesh.colored_vertex(pos2(x, rect.top()), color);
        mesh.colored_vertex(pos2(x, rect.bottom()), color);
    }
    for i in 0..steps {
        let base = (i * 2) as u32;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    painter.add(mesh);
}

fn snap_hue(h: f32) -> f32 {
    let step = 1.0 / 24.0;
    ((h / step).round() * step).rem_euclid(1.0)
}
