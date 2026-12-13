use eframe::egui::{
    self, CornerRadius, CursorIcon, LayerId, Order, PointerButton, Rect, ResizeDirection, Sense,
    Stroke, StrokeKind, ViewportCommand, pos2, vec2,
};

use super::{
    app_settings::GlobalSettings,
    i18n::text as tr,
    theme::{ResolvedAppearance, Theme},
    tool_icons::{ActionIcon, icon_button},
};

fn is_maximized(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.viewport().maximized.unwrap_or(false))
}

pub fn corner_radius(ctx: &egui::Context, fullscreen: bool) -> u8 {
    if fullscreen || is_maximized(ctx) {
        0
    } else {
        ResolvedAppearance::active(ctx)
            .settings
            .corners
            .card_radius()
    }
}

pub fn window_border(ctx: &egui::Context, theme: Theme, fullscreen: bool) {
    let radius = corner_radius(ctx, fullscreen);
    if radius == 0 {
        return;
    }
    let painter = ctx.layer_painter(LayerId::new(
        Order::Foreground,
        egui::Id::new("window_border"),
    ));
    painter.rect_stroke(
        ctx.content_rect(),
        CornerRadius::same(radius),
        Stroke::new(1.0_f32, theme.border_color()),
        StrokeKind::Inside,
    );
}

fn caption_button(
    ui: &mut egui::Ui,
    theme: Theme,
    icon: ActionIcon,
    label: &str,
    selected: Option<bool>,
) -> bool {
    // The theme pill's margin and border take 2 px on each side, and the
    // title bar keeps its height of 26 px.
    let size = if selected.is_some() {
        vec2(26.0, 22.0)
    } else {
        vec2(32.0, 26.0)
    };
    let response = icon_button(
        ui,
        theme,
        icon,
        true,
        selected.unwrap_or(false),
        size,
        label,
    );
    response.widget_info(|| match selected {
        Some(selected) => {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
        }
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label),
    });
    response.clicked()
}

/// What the person asked for in the title bar's right side.
#[derive(Default)]
pub struct Requests {
    pub close: bool,
    pub preferences: bool,
    pub exit_fullscreen: bool,
}

/// A short vertical line between groups of the title bar.
pub fn divider(ui: &mut egui::Ui, theme: Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 18.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0_f32, theme.border_color()),
    );
}

/// The title bar's right side, drawn right to left: the window's buttons, a
/// divider, the theme as a sun and moon pill, and the preferences gear.
pub fn controls(
    ui: &mut egui::Ui,
    settings: &mut GlobalSettings,
    display_theme: Theme,
    fullscreen: bool,
) -> Requests {
    let maximized = is_maximized(ui.ctx());
    let mut requests = Requests {
        close: caption_button(
            ui,
            display_theme,
            ActionIcon::CloseWindow,
            tr("window-close"),
            None,
        ),
        ..Requests::default()
    };
    let (size_icon, size_label) = if fullscreen || maximized {
        (ActionIcon::RestoreWindow, "window-restore")
    } else {
        (ActionIcon::MaximizeWindow, "window-maximize")
    };
    if caption_button(ui, display_theme, size_icon, tr(size_label), None) {
        if fullscreen {
            requests.exit_fullscreen = true;
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Fullscreen(false));
        } else {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
    }
    if caption_button(
        ui,
        display_theme,
        ActionIcon::MinimizeWindow,
        tr("window-minimize"),
        None,
    ) {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }

    divider(ui, display_theme);
    let previous = settings.theme;
    let favorite_dark = if settings.last_dark_theme.is_dark() {
        settings.last_dark_theme
    } else {
        Theme::Dark
    };
    let favorite_light = if settings.last_light_theme.is_dark() {
        Theme::Light
    } else {
        settings.last_light_theme
    };
    egui::Frame::new()
        .fill(display_theme.card_fill())
        .stroke(Stroke::new(1.0_f32, display_theme.border_color()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(1))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (target, icon, is_selected) in [
                (favorite_dark, ActionIcon::Moon, display_theme.is_dark()),
                (favorite_light, ActionIcon::Sun, !display_theme.is_dark()),
            ] {
                if caption_button(
                    ui,
                    display_theme,
                    icon,
                    tr(target.label_key()),
                    Some(is_selected),
                ) {
                    settings.set_theme(target);
                }
            }
        });
    if previous != settings.theme {
        settings.resolved_appearance().apply(ui.ctx());
        ui.ctx().request_repaint();
    }
    ui.add_space(2.0);
    requests.preferences =
        caption_button(ui, display_theme, ActionIcon::Gear, tr("preferences"), None);
    requests
}

pub fn drag_space(ui: &mut egui::Ui, fullscreen: bool) {
    let width = ui.available_width();
    if fullscreen || width <= 0.0 {
        return;
    }
    let (_, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click_and_drag());
    if response.double_clicked_by(PointerButton::Primary) {
        let maximized = is_maximized(ui.ctx());
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if response.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

pub fn resize_edges(ctx: &egui::Context, fullscreen: bool) {
    if fullscreen || is_maximized(ctx) {
        return;
    }

    // Reserve a narrow hit region along each edge, with wider targets for corners.
    let viewport = ctx.content_rect();
    let x = viewport.x_range();
    let y = viewport.y_range();
    let (edge, corner) = (4.0, 12.0);
    if viewport.width() <= corner * 2.0 || viewport.height() <= corner * 2.0 {
        return;
    }
    let left = pos2(x.min + corner, y.min + corner);
    let right = pos2(x.max - corner, y.max - corner);
    for (direction, cursor, min, max) in [
        (
            ResizeDirection::North,
            CursorIcon::ResizeNorth,
            pos2(left.x, y.min),
            pos2(right.x, y.min + edge),
        ),
        (
            ResizeDirection::South,
            CursorIcon::ResizeSouth,
            pos2(left.x, y.max - edge),
            pos2(right.x, y.max),
        ),
        (
            ResizeDirection::West,
            CursorIcon::ResizeWest,
            pos2(x.min, y.min + edge),
            pos2(x.min + edge, right.y),
        ),
        (
            ResizeDirection::East,
            CursorIcon::ResizeEast,
            pos2(x.max - edge, y.min + edge),
            pos2(x.max, right.y),
        ),
        (
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNorthWest,
            viewport.min,
            pos2(left.x, y.min + edge),
        ),
        (
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNorthEast,
            pos2(right.x, y.min),
            pos2(x.max, y.min + edge),
        ),
        (
            ResizeDirection::SouthWest,
            CursorIcon::ResizeSouthWest,
            pos2(x.min, right.y),
            pos2(left.x, y.max),
        ),
        (
            ResizeDirection::SouthEast,
            CursorIcon::ResizeSouthEast,
            right,
            viewport.max,
        ),
    ] {
        let rect = Rect::from_min_max(min, max);
        if !rect.is_positive() {
            continue;
        }
        let response = egui::Area::new(egui::Id::new(("window_resize", direction as u8)))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .sense(Sense::drag())
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                ui.set_max_size(rect.size());
            })
            .response
            .on_hover_and_drag_cursor(cursor);
        if response.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}
