use super::i18n::text as tr;
use eframe::egui::{
    self, Color32, CornerRadius, Painter, Rect, Shape as PaintShape, Stroke, StrokeKind, Vec2,
    pos2, vec2,
};

use super::{
    Tool,
    icon_atlas::Icon,
    selection::Shape,
    shortcuts::Command,
    theme::{ResolvedAppearance, Theme},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionIcon {
    NewDoc,
    OpenFolder,
    SaveDisk,
    ExportPng,
    Undo,
    Redo,
    EyeOpen,
    EyeClosed,
    Plus,
    NewLayer,
    Duplicate,
    Trash,
    MergeDown,
    ArrowUp,
    ArrowDown,
    Gear,
    /// Three dots: more commands.
    More,
    /// Flip and rotate the layer.
    LayerGeometry,
    ChevronUp,
    ChevronDown,
    Swap,
    ZoomOut,
    ZoomIn,
    Move,
    Sun,
    Moon,
    MinimizeWindow,
    MaximizeWindow,
    RestoreWindow,
    CloseWindow,
    /// Stacked sheets: the Layers panel.
    Layers,
    /// A clock with a turning arrow: the History panel.
    History,
    /// A pushpin: keeps a panel open.
    Pin,
    Crop,
    Cut,
    Paste,
    /// A four-pointed star: an effect.
    Sparkle,
    /// A ringed dot: an action without its own icon.
    Generic,
}

pub fn paint_logo(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(107, 88, 214));
    let inner = rect.shrink(2.0);
    p.rect_filled(
        Rect::from_min_max(inner.min, pos2(inner.center().x, inner.max.y)),
        CornerRadius {
            nw: 2,
            ne: 0,
            sw: 2,
            se: 0,
        },
        Color32::from_rgb(80, 178, 244),
    );
    p.rect_filled(
        Rect::from_min_max(pos2(inner.center().x, inner.center().y), inner.max),
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 0,
            se: 2,
        },
        Color32::from_rgb(245, 118, 158),
    );
    p.line_segment(
        [
            pos2(inner.left() + 3.0, inner.bottom() - 3.0),
            pos2(inner.right() - 3.0, inner.top() + 3.0),
        ],
        Stroke::new(2.2_f32, Color32::WHITE),
    );
}

const fn icon_uses_dark_atlas(theme: Theme, active: bool) -> bool {
    if active {
        theme.active_pill_is_dark()
    } else {
        theme.is_dark()
    }
}

fn button_fill(theme: Theme, enabled: bool, active: bool, hot: bool, close: bool) -> Color32 {
    if enabled && active {
        theme.pill_active_fill()
    } else if close && enabled && hot {
        Color32::from_rgb(184, 45, 65)
    } else if enabled && hot {
        theme.hover_fill()
    } else {
        Color32::TRANSPARENT
    }
}

pub fn rail_collapse_button(
    ui: &mut egui::Ui,
    theme: Theme,
    size: Vec2,
    pointing_right: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hot = response.hovered() || response.has_focus();
    let mut mesh = egui::Mesh::default();
    if hot && ui.is_enabled() {
        let fill = theme.hover_fill();
        let i0 = mesh.vertices.len() as u32;
        mesh.colored_vertex(rect.left_top(), fill);
        mesh.colored_vertex(rect.right_top(), fill);
        mesh.colored_vertex(rect.right_bottom(), fill);
        mesh.colored_vertex(rect.left_bottom(), fill);
        mesh.add_triangle(i0, i0 + 1, i0 + 2);
        mesh.add_triangle(i0, i0 + 2, i0 + 3);
    }
    let color = if ui.is_enabled() {
        theme.text_primary()
    } else {
        theme.text_muted().gamma_multiply(0.45)
    };
    let c = rect.center();
    let add_bar = |mesh: &mut egui::Mesh, a: egui::Pos2, b: egui::Pos2, half_w: f32| {
        let dir = (b - a).normalized();
        let n = vec2(-dir.y, dir.x) * half_w;
        let i0 = mesh.vertices.len() as u32;
        mesh.colored_vertex(a + n, color);
        mesh.colored_vertex(a - n, color);
        mesh.colored_vertex(b - n, color);
        mesh.colored_vertex(b + n, color);
        mesh.add_triangle(i0, i0 + 1, i0 + 2);
        mesh.add_triangle(i0, i0 + 2, i0 + 3);
    };
    let sign = if pointing_right { 1.0 } else { -1.0 };
    add_bar(
        &mut mesh,
        c + vec2(-2.2 * sign, -4.2),
        c + vec2(2.2 * sign, 0.0),
        0.75,
    );
    add_bar(
        &mut mesh,
        c + vec2(2.2 * sign, 0.0),
        c + vec2(-2.2 * sign, 4.2),
        0.75,
    );
    ui.painter().add(PaintShape::mesh(mesh));
    tool_tooltip(response, ui, tooltip)
}

pub fn shape_tool_button(
    ui: &mut egui::Ui,
    theme: Theme,
    kind: crate::vector_tools::ShapeKind,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            Tool::DrawShape.label(),
        )
    });
    let fill = button_fill(theme, ui.is_enabled(), selected, response.hovered(), false);
    let stroke = if selected {
        Stroke::new(1.0_f32, theme.accent().linear_multiply(0.45))
    } else {
        Stroke::NONE
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    let ink = if !ui.is_enabled() {
        theme.text_primary().gamma_multiply(0.45)
    } else if selected {
        theme.pill_active_fg()
    } else {
        theme.text_primary()
    };
    if kind == crate::vector_tools::ShapeKind::Rectangle {
        Icon::ShapeRect.paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
            icon_uses_dark_atlas(theme, selected),
            ui.is_enabled(),
        );
    } else {
        paint_shape_preview(
            ui.painter(),
            Rect::from_center_size(rect.center(), vec2(20.0, 20.0)),
            kind,
            ink,
        );
    }
    // Small bottom-right flyout corner indicator (as a 3-vertex mesh).
    let br = rect.right_bottom() - vec2(3.0, 3.0);
    let corner_color = ink.gamma_multiply(0.75);
    let mut corner = egui::Mesh::default();
    corner.colored_vertex(br, corner_color);
    corner.colored_vertex(br - vec2(4.0, 0.0), corner_color);
    corner.colored_vertex(br - vec2(0.0, 4.0), corner_color);
    corner.add_triangle(0, 1, 2);
    ui.painter().add(PaintShape::mesh(corner));
    tool_tooltip(response, ui, tr(kind.label_key()))
}

pub fn button(ui: &mut egui::Ui, theme: Theme, tool: Tool, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            tool.label(),
        )
    });
    let fill = button_fill(theme, ui.is_enabled(), selected, response.hovered(), false);
    let stroke = if selected {
        Stroke::new(1.0_f32, theme.accent().linear_multiply(0.45))
    } else {
        Stroke::NONE
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    paint_tool_symbol(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
        theme,
        ui.is_enabled(),
        selected,
        tool,
    );
    tool_tooltip(response, ui, tool.label())
}

fn tool_tooltip(response: egui::Response, ui: &egui::Ui, label: &str) -> egui::Response {
    if response.hovered() {
        let mut tooltip = egui::Tooltip::for_enabled(&response).gap(5.0);
        tooltip.popup = tooltip.popup.frame(
            egui::Frame::new()
                .fill(ui.visuals().window_fill().gamma_multiply(0.70))
                .corner_radius(5)
                .inner_margin(egui::Margin::symmetric(7, 4)),
        );
        tooltip.show(|ui| {
            ui.label(label);
        });
    }
    response
}

pub fn move_button(ui: &mut egui::Ui, theme: Theme, selected: bool) -> egui::Response {
    let response = icon_button(
        ui,
        theme,
        ActionIcon::Move,
        true,
        selected,
        vec2(32.0, 32.0),
        "",
    );
    tool_tooltip(response, ui, tr("move-selected-pixels"))
}

pub fn paint_small_tool(ui: &mut egui::Ui, tool: Tool) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
    let theme = ResolvedAppearance::active(ui.ctx()).theme;
    paint_tool_symbol(ui.painter(), rect, theme, ui.is_enabled(), false, tool);
}

pub fn paint_shape_preview(
    painter: &Painter,
    rect: Rect,
    kind: crate::vector_tools::ShapeKind,
    color: Color32,
) {
    let inner = rect.shrink((rect.width().min(rect.height()) * 0.08).max(1.0));
    if inner.width() <= 1.0 || inner.height() <= 1.0 {
        return;
    }
    let stroke = Stroke::new(
        (inner.width().min(inner.height()) * 0.08).clamp(1.1, 1.7),
        color,
    );
    for (pts, closed) in kind.preview_polylines() {
        if pts.len() < 2 {
            continue;
        }
        let mapped: Vec<egui::Pos2> = pts
            .into_iter()
            .map(|(nx, ny)| {
                pos2(
                    inner.left() + nx * inner.width(),
                    inner.top() + ny * inner.height(),
                )
            })
            .collect();
        let shape = if closed {
            egui::epaint::PathShape::closed_line(mapped, stroke)
        } else {
            egui::epaint::PathShape::line(mapped, stroke)
        };
        painter.add(PaintShape::Path(shape));
    }
}

pub fn icon_button(
    ui: &mut egui::Ui,
    theme: Theme,
    icon: ActionIcon,
    enabled: bool,
    active: bool,
    size: Vec2,
    tooltip: &str,
) -> egui::Response {
    let enabled = enabled && ui.is_enabled();
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hot = response.hovered() || response.has_focus();
    let close = matches!(icon, ActionIcon::CloseWindow);
    let fill = button_fill(theme, enabled, active, hot, close);
    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    if let Some(icon) = icon.atlas() {
        let size = rect.width().min(rect.height()).clamp(10.0, 24.0) - 3.0;
        icon.paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), vec2(size, size)),
            icon_uses_dark_atlas(theme, active),
            enabled,
        );
    } else {
        let color = if close && enabled && hot {
            Color32::WHITE
        } else if !enabled {
            theme.text_muted().gamma_multiply(0.45)
        } else if active {
            theme.pill_active_fg()
        } else {
            theme.text_primary()
        };
        paint_action_icon(ui.painter(), rect, color, icon);
    }
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

fn tool_icon(tool: Tool) -> Option<Icon> {
    Some(match tool {
        Tool::Brush => Icon::Brush,
        Tool::Bucket => Icon::Bucket,
        Tool::Eraser => Icon::Eraser,
        Tool::Eyedropper => Icon::Eyedropper,
        Tool::CloneStamp => Icon::Clone,
        Tool::LineCurve => Icon::Line,
        Tool::DrawShape => Icon::ShapeRect,
        Tool::Text => Icon::Text,
        Tool::Pan => Icon::Hand,
        Tool::Zoom => Icon::Zoom,
        Tool::Select(Shape::Rectangle) => Icon::Rectangle,
        Tool::Select(Shape::Ellipse) => Icon::Ellipse,
        Tool::Lasso => Icon::Lasso,
        Tool::Wand => Icon::Wand,
        Tool::Pencil | Tool::Recolor | Tool::Gradient => return None,
    })
}

fn paint_tool_symbol(
    painter: &Painter,
    rect: Rect,
    theme: Theme,
    enabled: bool,
    selected: bool,
    tool: Tool,
) {
    if let Some(icon) = tool_icon(tool) {
        icon.paint(
            painter,
            rect,
            icon_uses_dark_atlas(theme, selected),
            enabled,
        );
        return;
    }
    let ink = if !enabled {
        theme.text_primary().gamma_multiply(0.45)
    } else if selected {
        theme.pill_active_fg()
    } else {
        theme.text_primary()
    };
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let stroke = Stroke::new((s * 0.08).max(1.2), ink);
    match tool {
        Tool::Pencil => {
            let p0 = c + vec2(-s * 0.28, s * 0.28);
            let p1 = c + vec2(s * 0.24, -s * 0.24);
            painter.line_segment([p0, p1], Stroke::new((s * 0.14).max(1.8), ink));
            painter.circle_filled(p0 - vec2(s * 0.04, -s * 0.04), (s * 0.06).max(1.0), ink);
        }
        Tool::Recolor => {
            let accent = if enabled { theme.accent() } else { ink };
            painter.circle_filled(c + vec2(-s * 0.14, s * 0.08), s * 0.18, ink);
            painter.circle_filled(c + vec2(s * 0.14, -s * 0.08), s * 0.18, accent);
        }
        Tool::Gradient => {
            let r = Rect::from_center_size(c, vec2(s * 0.72, s * 0.62));
            let mut mesh = egui::Mesh::default();
            let i0 = mesh.vertices.len() as u32;
            let c_left = ink;
            let c_right = theme.accent();
            mesh.colored_vertex(r.left_top(), c_left);
            mesh.colored_vertex(r.right_top(), c_right);
            mesh.colored_vertex(r.right_bottom(), c_right);
            mesh.colored_vertex(r.left_bottom(), c_left);
            mesh.add_triangle(i0, i0 + 1, i0 + 2);
            mesh.add_triangle(i0, i0 + 2, i0 + 3);
            painter.add(PaintShape::mesh(mesh));
            painter.rect_stroke(r, 2.0, stroke, StrokeKind::Inside);
        }
        _ => {}
    }
}

impl ActionIcon {
    fn atlas(self) -> Option<Icon> {
        Some(match self {
            Self::NewDoc => Icon::New,
            Self::OpenFolder => Icon::Open,
            Self::SaveDisk => Icon::Save,
            Self::ExportPng => Icon::Export,
            Self::Undo => Icon::Undo,
            Self::Redo => Icon::Redo,
            Self::NewLayer => Icon::NewLayer,
            Self::Duplicate => Icon::Duplicate,
            Self::Trash => Icon::DeleteLayer,
            Self::MergeDown => Icon::MergeDown,
            Self::ArrowUp => Icon::LayerUp,
            Self::ArrowDown => Icon::LayerDown,
            Self::Gear => Icon::Settings,
            Self::Swap => Icon::Swap,
            Self::ZoomOut => Icon::ZoomOut,
            Self::ZoomIn => Icon::ZoomIn,
            Self::Move => Icon::Move,
            Self::Crop => Icon::Crop,
            Self::Cut => Icon::Cut,
            Self::Paste => Icon::Paste,
            _ => return None,
        })
    }
}

pub fn command_image(ui: &egui::Ui, command: Command) -> Option<egui::Image<'static>> {
    let icon = match command {
        Command::New => Icon::New,
        Command::Open => Icon::Open,
        Command::Save => Icon::Save,
        Command::SaveAs => Icon::SaveAs,
        Command::Export => Icon::Export,
        Command::Undo => Icon::Undo,
        Command::Redo => Icon::Redo,
        Command::Cut => Icon::Cut,
        Command::Copy => Icon::Copy,
        Command::Paste => Icon::Paste,
        Command::Erase => Icon::Delete,
        Command::MovePixels => Icon::Move,
        Command::MoveMask | Command::RotateZoom | Command::FreeTransform => Icon::Transform,
        Command::Crop => Icon::Crop,
        Command::ZoomIn => Icon::ZoomIn,
        Command::ZoomOut => Icon::ZoomOut,
        Command::Fit => Icon::Fit,
        Command::ActualSize => Icon::ActualSize,
        Command::Grid => Icon::Grid,
        Command::Rulers => Icon::Rulers,
        Command::Pan => Icon::Hand,
        Command::Zoom => Icon::Zoom,
        Command::Eyedropper => Icon::Eyedropper,
        Command::CloneStamp => Icon::Clone,
        Command::Text => Icon::Text,
        Command::LineCurve => Icon::Curve,
        Command::Shape => Icon::ShapeStar,
        Command::AddLayer => Icon::NewLayer,
        Command::DeleteLayer => Icon::DeleteLayer,
        Command::DuplicateLayer => Icon::Duplicate,
        Command::MergeLayerDown => Icon::MergeDown,
        Command::MoveLayerUp => Icon::LayerUp,
        Command::MoveLayerDown => Icon::LayerDown,
        Command::LayerProperties | Command::Settings => Icon::Settings,
        Command::SwapColors => Icon::Swap,
        Command::Exit => Icon::Exit,
        _ => return None,
    };
    icon.image(ui, 16.0)
}

/// Paints `icon` in `rect`, as an icon button would.
pub fn paint_icon(
    painter: &Painter,
    rect: Rect,
    theme: Theme,
    icon: ActionIcon,
    enabled: bool,
    active: bool,
) {
    if let Some(atlas) = icon.atlas() {
        let size = rect.width().min(rect.height()).clamp(10.0, 24.0) - 3.0;
        atlas.paint(
            painter,
            Rect::from_center_size(rect.center(), vec2(size, size)),
            icon_uses_dark_atlas(theme, active),
            enabled,
        );
    } else {
        let color = if !enabled {
            theme.text_muted().gamma_multiply(0.45)
        } else if active {
            theme.pill_active_fg()
        } else {
            theme.text_primary()
        };
        paint_action_icon(painter, rect, color, icon);
    }
}

/// Paints the symbol of `tool` in `rect`.
pub fn paint_tool(
    painter: &Painter,
    rect: Rect,
    theme: Theme,
    enabled: bool,
    active: bool,
    tool: Tool,
) {
    paint_tool_symbol(painter, rect, theme, enabled, active, tool);
}

/// Paints one of the drawn icons, those without a picture in the atlas.
pub fn paint_action_icon(painter: &Painter, rect: Rect, color: Color32, icon: ActionIcon) {
    let c = rect.center();
    let stroke = Stroke::new(1.5_f32, color);
    let thin = Stroke::new(1.3_f32, color);
    match icon {
        ActionIcon::EyeOpen => {
            painter.add(PaintShape::line(
                vec![
                    c + vec2(-7.0, 0.0),
                    c + vec2(-3.5, -3.8),
                    c + vec2(0.0, -4.5),
                    c + vec2(3.5, -3.8),
                    c + vec2(7.0, 0.0),
                    c + vec2(3.5, 3.8),
                    c + vec2(0.0, 4.5),
                    c + vec2(-3.5, 3.8),
                    c + vec2(-7.0, 0.0),
                ],
                thin,
            ));
            painter.circle_filled(c, 2.2, color);
        }
        ActionIcon::EyeClosed => {
            painter.add(PaintShape::line(
                vec![
                    c + vec2(-6.5, 0.0),
                    c + vec2(-3.0, 3.2),
                    c + vec2(0.0, 3.8),
                    c + vec2(3.0, 3.2),
                    c + vec2(6.5, 0.0),
                ],
                thin,
            ));
            painter.line_segment([c + vec2(-5.0, 4.5), c + vec2(5.0, -4.5)], thin);
        }
        ActionIcon::Plus => {
            painter.line_segment([c + vec2(-4.5, 0.0), c + vec2(4.5, 0.0)], stroke);
            painter.line_segment([c + vec2(0.0, -4.5), c + vec2(0.0, 4.5)], stroke);
        }
        ActionIcon::More => {
            for dx in [-5.0, 0.0, 5.0] {
                painter.circle_filled(c + vec2(dx, 0.0), 1.6, color);
            }
        }
        ActionIcon::LayerGeometry => {
            painter.add(PaintShape::closed_line(
                vec![
                    c + vec2(-1.5, -6.0),
                    c + vec2(-1.5, 6.0),
                    c + vec2(-7.5, 6.0),
                ],
                thin,
            ));
            painter.add(PaintShape::convex_polygon(
                vec![c + vec2(1.5, -6.0), c + vec2(7.5, 6.0), c + vec2(1.5, 6.0)],
                color,
                Stroke::NONE,
            ));
        }
        ActionIcon::ChevronUp => {
            painter.line_segment([c + vec2(-4.0, 2.0), c + vec2(0.0, -2.2)], thin);
            painter.line_segment([c + vec2(0.0, -2.2), c + vec2(4.0, 2.0)], thin);
        }
        ActionIcon::ChevronDown => {
            painter.line_segment([c + vec2(-4.0, -2.0), c + vec2(0.0, 2.2)], thin);
            painter.line_segment([c + vec2(0.0, 2.2), c + vec2(4.0, -2.0)], thin);
        }
        ActionIcon::Sun => {
            painter.circle_stroke(c, 3.0, thin);
            for spoke in 0..8 {
                let angle = spoke as f32 * std::f32::consts::FRAC_PI_4;
                let dir = vec2(angle.cos(), angle.sin());
                painter.line_segment([c + 4.9 * dir, c + 6.6 * dir], thin);
            }
        }
        ActionIcon::Moon => {
            let arc = |center: egui::Pos2, radius: f32, start: f32, sweep: f32| {
                (0..=16).map(move |step| {
                    let angle = (start + sweep * step as f32 / 16.0).to_radians();
                    center + radius * vec2(angle.cos(), angle.sin())
                })
            };
            let outer = arc(c, 6.0, -90.0, -270.0);
            let inner = arc(c + vec2(4.0, -4.0), 20.0_f32.sqrt(), 63.435, 143.13);
            painter.add(PaintShape::line(outer.chain(inner).collect(), thin));
        }
        ActionIcon::MinimizeWindow => {
            painter.line_segment([c + vec2(-5.0, 3.5), c + vec2(5.0, 3.5)], thin);
        }
        ActionIcon::MaximizeWindow => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(10.0, 10.0)),
                1.0,
                thin,
                StrokeKind::Middle,
            );
        }
        ActionIcon::RestoreWindow => {
            let front = Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(8.0, 8.0));
            painter.add(PaintShape::line(
                vec![
                    pos2(front.left() + 3.0, front.top()),
                    pos2(front.left() + 3.0, front.top() - 3.0),
                    pos2(front.right() + 3.0, front.top() - 3.0),
                    pos2(front.right() + 3.0, front.bottom() - 3.0),
                    pos2(front.right(), front.bottom() - 3.0),
                ],
                thin,
            ));
            painter.rect_stroke(front, 1.0, thin, StrokeKind::Middle);
        }
        ActionIcon::CloseWindow => {
            painter.line_segment([c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)], thin);
            painter.line_segment([c + vec2(4.5, -4.5), c + vec2(-4.5, 4.5)], thin);
        }
        ActionIcon::Layers => {
            let sheet = |dy: f32| {
                vec![
                    c + vec2(0.0, -4.5 + dy),
                    c + vec2(7.0, -1.0 + dy),
                    c + vec2(0.0, 2.5 + dy),
                    c + vec2(-7.0, -1.0 + dy),
                ]
            };
            painter.add(PaintShape::closed_line(sheet(-1.5), thin));
            for dy in [2.0, 5.0] {
                painter.add(PaintShape::line(
                    vec![
                        c + vec2(-7.0, -1.0 + dy),
                        c + vec2(0.0, 2.5 + dy),
                        c + vec2(7.0, -1.0 + dy),
                    ],
                    thin,
                ));
            }
        }
        ActionIcon::History => {
            // Most of a circle, from the left round to the top left, with
            // the arrow's head at its start.
            let points: Vec<egui::Pos2> = (0..=20)
                .map(|step| {
                    let angle = (200.0 - 290.0 * step as f32 / 20.0).to_radians();
                    c + 6.5 * vec2(angle.cos(), -angle.sin())
                })
                .collect();
            let start = points[0];
            painter.add(PaintShape::line(points, thin));
            painter.line_segment([start, start + vec2(-0.5, -3.2)], thin);
            painter.line_segment([start, start + vec2(3.0, -0.8)], thin);
            painter.line_segment([c, c + vec2(0.0, -3.6)], thin);
            painter.line_segment([c, c + vec2(2.6, 1.8)], thin);
        }
        ActionIcon::Pin => {
            let head = [
                c + vec2(-3.5, -7.0),
                c + vec2(3.5, -7.0),
                c + vec2(2.5, -1.5),
                c + vec2(5.0, 1.5),
                c + vec2(-5.0, 1.5),
                c + vec2(-2.5, -1.5),
            ];
            painter.add(PaintShape::closed_line(head.to_vec(), thin));
            painter.line_segment([c + vec2(0.0, 1.5), c + vec2(0.0, 7.5)], thin);
        }
        ActionIcon::Sparkle => {
            let (long, short) = (7.0, 2.0);
            let points = (0..8)
                .map(|step| {
                    let angle = step as f32 * std::f32::consts::FRAC_PI_4;
                    let radius = if step % 2 == 0 { long } else { short };
                    c + radius * vec2(angle.cos(), angle.sin())
                })
                .collect();
            painter.add(PaintShape::closed_line(points, thin));
        }
        ActionIcon::Generic => {
            painter.circle_stroke(c, 6.0, thin);
            painter.circle_filled(c, 2.2, color);
        }
        _ => unreachable!("icon has an atlas texture"),
    }
}
