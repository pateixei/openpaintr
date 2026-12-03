use super::i18n::text as tr;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2, pos2, vec2};
use openpaintr_core::Document;

pub const MIN_ZOOM: f32 = 0.01;
pub const MAX_ZOOM: f32 = 32.0;
pub const ZOOM_IN_FACTOR: f32 = 1.25;
pub const ZOOM_OUT_FACTOR: f32 = 0.8;
/// The height of the horizontal ruler and the width of the vertical one.
pub const RULER_HEIGHT: f32 = 22.0;
pub const RULER_WIDTH: f32 = 34.0;
/// The space between a ruler and the image.
pub const RULER_GAP: f32 = 1.0;

/// Where the horizontal and vertical rulers go: each as long as the image and
/// next to its top or left edge. While that edge is outside the viewport, the
/// ruler stays along the viewport's. A ruler is empty when none of the image's
/// length is in view.
pub fn ruler_rects(image: Rect, viewport: Rect) -> (Rect, Rect) {
    let top = (image.top() - RULER_GAP - RULER_HEIGHT).max(viewport.top());
    let left = (image.left() - RULER_GAP - RULER_WIDTH).max(viewport.left());
    let horizontal = Rect::from_min_max(
        pos2(image.left().max(left + RULER_WIDTH), top),
        pos2(image.right().min(viewport.right()), top + RULER_HEIGHT),
    );
    let vertical = Rect::from_min_max(
        pos2(left, image.top().max(top + RULER_HEIGHT)),
        pos2(left + RULER_WIDTH, image.bottom().min(viewport.bottom())),
    );
    (horizontal, vertical)
}

#[derive(Clone, Copy, Debug)]
pub struct CanvasViewport {
    pub rect: Rect,
    pub zoom: f32,
}

impl CanvasViewport {
    pub fn to_screen(self, world: Vec2) -> Pos2 {
        self.rect.min + world * self.zoom
    }

    pub fn to_world(self, screen: Pos2) -> Vec2 {
        (screen - self.rect.min) / self.zoom
    }

    pub fn to_pixel(self, screen: Pos2, size: (u32, u32)) -> Option<(u32, u32)> {
        let p = self.to_world(screen);
        (p.x >= 0.0 && p.y >= 0.0 && p.x < size.0 as f32 && p.y < size.1 as f32)
            .then_some((p.x as u32, p.y as u32))
    }

    pub fn project(self, affine: super::geometry::Affine, pt: Vec2) -> Pos2 {
        let (x, y) = affine.forward((f64::from(pt.x), f64::from(pt.y)));
        self.to_screen(vec2(x as f32, y as f32))
    }

    pub fn drag_origin(self, response: &egui::Response, pointer: Pos2) -> Vec2 {
        self.to_world(pointer - response.total_drag_delta().unwrap_or_default())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Unit {
    #[default]
    Pixels,
    Inches,
    Centimeters,
}

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pixels => tr("pixels"),
            Self::Inches => tr("inches"),
            Self::Centimeters => tr("centimeters"),
        }
    }

    fn step_in_pixels(self, dpi: f64) -> f64 {
        match self {
            Self::Pixels => 1.0,
            Self::Inches => dpi,
            Self::Centimeters => dpi / 2.54,
        }
    }

    pub fn suffix(self) -> &'static str {
        match self {
            Self::Pixels => tr("unit-px"),
            Self::Inches => tr("unit-in"),
            Self::Centimeters => tr("unit-cm"),
        }
    }
}

#[derive(Default)]
pub struct View {
    pub offset: Vec2,
    pub scroll_to: Option<Vec2>,
    pub centered: bool,
    /// The size of the window when the document was last shown.
    pub window: Option<Vec2>,
    pub fit_selection: bool,
    pub grid: bool,
    pub rulers: bool,
    pub unit: Unit,
    pub pointer: Option<Pos2>,
}

impl View {
    pub fn dimensions(&self, document: &Document) -> String {
        let (width, height) = document.dimensions();
        let (dpi_x, dpi_y) = document.resolution_dpi();
        match self.unit {
            Unit::Pixels => format!("{width} × {height} {}", Unit::Pixels.suffix()),
            unit => format!(
                "{:.2} × {:.2} {}",
                f64::from(width) / unit.step_in_pixels(dpi_x),
                f64::from(height) / unit.step_in_pixels(dpi_y),
                unit.suffix()
            ),
        }
    }

    pub fn coords(&self, document: &Document) -> Option<String> {
        let pos = self.pointer?;
        let (dpi_x, dpi_y) = document.resolution_dpi();
        Some(match self.unit {
            Unit::Pixels => format!(
                "{}, {} {}",
                pos.x as u32,
                pos.y as u32,
                Unit::Pixels.suffix()
            ),
            unit => format!(
                "{:.2}, {:.2} {}",
                f64::from(pos.x) / unit.step_in_pixels(dpi_x),
                f64::from(pos.y) / unit.step_in_pixels(dpi_y),
                unit.suffix()
            ),
        })
    }

    pub fn guides(&self, ui: &egui::Ui, rect: Rect, zoom: f32, dpi: (f64, f64)) {
        let clip = ui.clip_rect().intersect(rect);
        if self.grid && zoom >= 4.0 && clip.is_positive() {
            let painter = ui.painter_at(clip);
            let color = Color32::from_black_alpha(100);
            for x in ((clip.left() - rect.left()) / zoom).ceil() as u32
                ..=((clip.right() - rect.left()) / zoom) as u32
            {
                let x = rect.left() + x as f32 * zoom;
                painter.line_segment(
                    [pos2(x, clip.top()), pos2(x, clip.bottom())],
                    (1.0_f32, color),
                );
            }
            for y in ((clip.top() - rect.top()) / zoom).ceil() as u32
                ..=((clip.bottom() - rect.top()) / zoom) as u32
            {
                let y = rect.top() + y as f32 * zoom;
                painter.line_segment(
                    [pos2(clip.left(), y), pos2(clip.right(), y)],
                    (1.0_f32, color),
                );
            }
        }
        if !self.rulers {
            return;
        }
        let viewport = ui.clip_rect();
        let (horizontal, vertical) = ruler_rects(rect, viewport);
        let color = ui.visuals().text_color();
        let fill = ui.visuals().panel_fill;
        let painter = ui.painter_at(viewport);
        // Where both rulers stay along the viewport, the image passes beneath
        // the corner between them.
        let corner = Rect::from_x_y_ranges(vertical.x_range(), horizontal.y_range());
        for area in [horizontal, vertical, corner] {
            if area.is_positive() && (area != corner || corner.intersects(rect)) {
                painter.rect_filled(area, 0.0, fill);
            }
        }
        let font = egui::FontId::proportional(10.0);
        for (horizontal_axis, density) in [(true, dpi.0), (false, dpi.1)] {
            let origin = if horizontal_axis {
                rect.left()
            } else {
                rect.top()
            };
            let ruler = if horizontal_axis {
                horizontal
            } else {
                vertical
            };
            let (min, max) = if horizontal_axis {
                (ruler.left(), ruler.right())
            } else {
                (ruler.top(), ruler.bottom())
            };
            if !ruler.is_positive() {
                continue;
            }
            let spacing = (self.unit.step_in_pixels(density) * f64::from(zoom)) as f32;
            if !spacing.is_finite() || spacing <= f32::MIN_POSITIVE {
                continue;
            }
            let minimum = if self.unit == Unit::Pixels { 1.0 } else { 0.01 };
            let desired = (55.0 / spacing).max(minimum);
            if !desired.is_finite() {
                continue;
            }
            let magnitude = 10.0_f32.powf(desired.log10().floor());
            let step = [1.0, 2.0, 5.0, 10.0]
                .into_iter()
                .map(|step| step * magnitude)
                .find(|step| *step >= desired)
                .unwrap_or(10.0 * magnitude);
            let pixels = step * spacing;
            let start = ((min - origin) / pixels).ceil().max(0.0) as u32;
            let end = ((max - origin) / pixels).floor().max(0.0) as u32;
            for index in start..=end {
                let position = origin + index as f32 * pixels;
                if position < min || position > max {
                    continue;
                }
                let decimals = if step >= 1.0 {
                    0
                } else if step >= 0.1 {
                    1
                } else {
                    2
                };
                let label = format!("{:.*}", decimals, index as f32 * step);
                if horizontal_axis {
                    painter.line_segment(
                        [
                            pos2(position, horizontal.bottom() - 5.0),
                            pos2(position, horizontal.bottom()),
                        ],
                        (1.0_f32, color),
                    );
                    painter.text(
                        pos2(position + 2.0, horizontal.top() + 2.0),
                        egui::Align2::LEFT_TOP,
                        label,
                        font.clone(),
                        color,
                    );
                } else {
                    painter.line_segment(
                        [
                            pos2(vertical.right() - 5.0, position),
                            pos2(vertical.right(), position),
                        ],
                        (1.0_f32, color),
                    );
                    painter.text(
                        pos2(vertical.left() + 2.0, position),
                        egui::Align2::LEFT_CENTER,
                        label,
                        font.clone(),
                        color,
                    );
                }
            }
        }
    }
}
