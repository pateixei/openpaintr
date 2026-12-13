//! What is painted over the canvas: selections, outlines, and guides.

use std::{
    cell::RefCell,
    sync::{Arc, Weak},
};

use crate::App;
use crate::selection::{Mask, Point, Region, Selection, Shape};
use crate::session::rectangle_outline;
use crate::theme::ResolvedAppearance;
use eframe::egui;
use eframe::egui::{Color32, Rect, Vec2, vec2};

const MASK_OVERLAY_CACHE_CAP: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
struct MaskOverlayKey {
    inverted: bool,
    canvas: [u32; 4],
    clip: [u32; 4],
    zoom: u32,
    size: Point,
    tint_rgb: [u8; 3],
}

struct CachedMaskOverlay {
    mask: Weak<Mask>,
    key: MaskOverlayKey,
    shapes: Vec<egui::Shape>,
}

thread_local! {
    static MASK_OVERLAY_CACHE: RefCell<Vec<CachedMaskOverlay>> = const { RefCell::new(Vec::new()) };
}

fn rect_bits(rect: Rect) -> [u32; 4] {
    [
        rect.min.x.to_bits(),
        rect.min.y.to_bits(),
        rect.max.x.to_bits(),
        rect.max.y.to_bits(),
    ]
}

fn build_mask_overlay_shapes(
    canvas: Rect,
    zoom: f32,
    size: Point,
    (start, end): (Point, Point),
    stride: u32,
    selection: &Selection,
    tint_rgb: [u8; 3],
) -> Vec<egui::Shape> {
    let mut shapes = Vec::new();
    let coverage =
        build_selection_coverage_mesh(canvas, zoom, (start, end), stride, selection, tint_rgb);
    if !coverage.is_empty() {
        shapes.push(egui::Shape::mesh(coverage));
    }
    let step = stride as usize;
    let cols = if end.0 > start.0 {
        (end.0 - start.0).div_ceil(stride) as usize
    } else {
        0
    };
    let mut prev_row: Vec<bool> = Vec::with_capacity(cols);
    let mut cur_row: Vec<bool> = Vec::with_capacity(cols);
    for (row_idx, y) in (start.1..end.1).step_by(step).enumerate() {
        cur_row.clear();
        let mut prev_x_in = false;
        for (col_idx, x) in (start.0..end.0).step_by(step).enumerate() {
            let here = selection.contains((x, y));
            cur_row.push(here);
            let left = if col_idx > 0 {
                prev_x_in
            } else {
                x >= stride && selection.contains((x - stride, y))
            };
            let above = if row_idx > 0 {
                prev_row[col_idx]
            } else {
                y >= stride && selection.contains((x, y - stride))
            };
            prev_x_in = here;

            let top_left = canvas.min + zoom * vec2(x as f32, y as f32);
            let cell = vec2(
                (size.0 - x).min(stride) as f32,
                (size.1 - y).min(stride) as f32,
            ) * zoom;
            let color = if (x / stride + y / stride).is_multiple_of(2) {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            let stroke = egui::Stroke::new(1.0_f32, color);
            if left != here {
                shapes.push(egui::Shape::line_segment(
                    [top_left, top_left + vec2(0.0, cell.y)],
                    stroke,
                ));
            }
            if above != here {
                shapes.push(egui::Shape::line_segment(
                    [top_left, top_left + vec2(cell.x, 0.0)],
                    stroke,
                ));
            }
            if here && x.saturating_add(stride) >= size.0 {
                let right = top_left + vec2(cell.x, 0.0);
                shapes.push(egui::Shape::line_segment(
                    [right, right + vec2(0.0, cell.y)],
                    stroke,
                ));
            }
            if here && y.saturating_add(stride) >= size.1 {
                let bottom = top_left + vec2(0.0, cell.y);
                shapes.push(egui::Shape::line_segment(
                    [bottom, bottom + vec2(cell.x, 0.0)],
                    stroke,
                ));
            }
        }
        std::mem::swap(&mut prev_row, &mut cur_row);
    }
    shapes
}

pub(crate) fn paint_dashed_line(painter: &egui::Painter, points: &[egui::Pos2]) {
    painter.add(egui::Shape::line(
        points.to_vec(),
        egui::Stroke::new(2.0_f32, Color32::BLACK),
    ));
    painter.extend(egui::Shape::dashed_line(
        points,
        egui::Stroke::new(1.0_f32, Color32::WHITE),
        4.0,
        4.0,
    ));
}

pub(crate) fn paint_selection_overlay(
    painter: &egui::Painter,
    canvas: Rect,
    zoom: f32,
    size: Point,
    selection: &Selection,
) {
    let clip = painter.clip_rect();
    let from = (clip.min - canvas.min) / zoom;
    let to = (clip.max - canvas.min) / zoom;
    let start = (from.x.floor() as u32, from.y.floor() as u32);
    let end = (
        (to.x.ceil() as u32).min(size.0),
        (to.y.ceil() as u32).min(size.1),
    );
    let stride = (1.0 / zoom).ceil().max(1.0) as u32;
    let appearance = ResolvedAppearance::active(painter.ctx());
    let tint_rgb = appearance.settings.selection_tint.rgb(appearance.theme);

    match &selection.region {
        Region::Shape(shape, (min, max)) => {
            let bounds = Rect::from_min_max(
                canvas.min + zoom * vec2(min.0 as f32, min.1 as f32),
                canvas.min + zoom * vec2(max.0 as f32 + 1.0, max.1 as f32 + 1.0),
            );
            if selection.inverted {
                paint_selection_coverage(
                    painter,
                    canvas,
                    zoom,
                    (start, end),
                    stride,
                    selection,
                    tint_rgb,
                );
            } else if *shape == Shape::Rectangle {
                painter.rect_filled(bounds, 0, selection_tint_with_rgb(tint_rgb, 255 / 3));
            } else {
                // Restrict ellipse coverage sampling to its visible bounds.
                let start = (start.0.max(min.0), start.1.max(min.1));
                let end = (end.0.min(max.0 + 1), end.1.min(max.1 + 1));
                paint_selection_coverage(
                    painter,
                    canvas,
                    zoom,
                    (start, end),
                    stride,
                    selection,
                    tint_rgb,
                );
            }
            match shape {
                Shape::Rectangle => paint_dashed_line(painter, &rectangle_outline(bounds)),
                Shape::Ellipse => {
                    let points = (0..=96)
                        .map(|step| {
                            let angle = std::f32::consts::TAU * step as f32 / 96.0;
                            bounds.center() + Vec2::angled(angle) * (bounds.size() * 0.5)
                        })
                        .collect::<Vec<_>>();
                    paint_dashed_line(painter, &points);
                }
            }
        }
        Region::Mask(mask) => {
            let key = MaskOverlayKey {
                inverted: selection.inverted,
                canvas: rect_bits(canvas),
                clip: rect_bits(clip),
                zoom: zoom.to_bits(),
                size,
                tint_rgb,
            };
            let cached = MASK_OVERLAY_CACHE.with(|cache| {
                let cache = cache.borrow();
                cache.iter().find_map(|entry| {
                    (entry.key == key
                        && entry
                            .mask
                            .upgrade()
                            .is_some_and(|existing| Arc::ptr_eq(&existing, mask)))
                    .then(|| entry.shapes.clone())
                })
            });
            let shapes = cached.unwrap_or_else(|| {
                let shapes = build_mask_overlay_shapes(
                    canvas,
                    zoom,
                    size,
                    (start, end),
                    stride,
                    selection,
                    tint_rgb,
                );
                MASK_OVERLAY_CACHE.with(|cache| {
                    let mut cache = cache.borrow_mut();
                    cache.retain(|entry| entry.mask.strong_count() > 0);
                    if cache.len() >= MASK_OVERLAY_CACHE_CAP {
                        cache.remove(0);
                    }
                    cache.push(CachedMaskOverlay {
                        mask: Arc::downgrade(mask),
                        key,
                        shapes: shapes.clone(),
                    });
                });
                shapes
            });
            painter.extend(shapes);
        }
    }
    if selection.inverted {
        let rect = canvas.shrink(1.0);
        if rect.is_positive() {
            paint_dashed_line(painter, &rectangle_outline(rect));
        }
    }
}

fn selection_tint_with_rgb([r, g, b]: [u8; 3], opacity: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, opacity)
}

pub(crate) fn paint_selection_coverage(
    painter: &egui::Painter,
    canvas: Rect,
    zoom: f32,
    (start, end): (Point, Point),
    stride: u32,
    selection: &Selection,
    tint_rgb: [u8; 3],
) {
    let mesh =
        build_selection_coverage_mesh(canvas, zoom, (start, end), stride, selection, tint_rgb);
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn build_selection_coverage_mesh(
    canvas: Rect,
    zoom: f32,
    (start, end): (Point, Point),
    stride: u32,
    selection: &Selection,
    tint_rgb: [u8; 3],
) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    for y in (start.1..end.1).step_by(stride as usize) {
        let mut x = start.0;
        while x < end.0 {
            let opacity = selection.coverage_u8((x, y)).div_ceil(3);
            let mut next = x.saturating_add(stride);
            while next < end.0 && selection.coverage_u8((next, y)).div_ceil(3) == opacity {
                next = next.saturating_add(stride);
            }
            if opacity > 0 {
                let top_left = canvas.min + zoom * vec2(x as f32, y as f32);
                let bottom_right = canvas.min
                    + zoom
                        * vec2(
                            next.min(end.0) as f32,
                            y.saturating_add(stride).min(end.1) as f32,
                        );
                mesh.add_colored_rect(
                    Rect::from_min_max(top_left, bottom_right),
                    selection_tint_with_rgb(tint_rgb, opacity),
                );
            }
            x = next;
        }
    }
    mesh
}

impl App {
    pub(crate) fn paint_canvas_guides(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        zoom: f32,
        size: Point,
    ) {
        let tab = self.tab();
        if let Some(selection) = tab.editor.selection.as_ref() {
            paint_selection_overlay(painter, rect, zoom, size, selection);
        }
        tab.view
            .guides(ui, rect, zoom, tab.editor.document.resolution_dpi());
    }
}
