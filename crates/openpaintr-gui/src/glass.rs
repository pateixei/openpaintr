//! The Liquid Glass material: translucent surfaces with a lit border, a soft
//! shadow, a faint glow, and, over the image, a blurred copy of what lies
//! behind them.
//!
//! A surface is a [`Silhouette`]: one rounded rectangle, or a content bar
//! fused with the mode bar on its right into a single outline whose junctions
//! curve inward.

use std::{cell::RefCell, sync::Arc};

use eframe::egui::{self, Color32, Mesh, Painter, Pos2, Rect, Shadow, TextureId, Vec2, pos2, vec2};

use super::theme::{ResolvedAppearance, SurfaceStyle, Theme};

/// How opaque the window's bars, menus, and dialogs are by default.
#[cfg(test)]
pub const CHROME_OPACITY: f32 = 0.85;
/// How much more saturated what shows through is.
pub const BACKDROP_SATURATION: f32 = 1.3;
/// The default radius of dialogs.
#[cfg(test)]
pub const DIALOG_RADIUS: u8 = 18;

/// Arc segments in each rounded corner.
const CORNER_STEPS: usize = 8;
/// Half the width of the antialiased fringe of an outline, in points.
const FEATHER: f32 = 0.5;

/// The colors of the material in a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// The tint, without its opacity.
    pub tint: Color32,
    pub border: Color32,
    pub highlight: Color32,
    pub shadow: Shadow,
    pub glow: Shadow,
}

impl Material {
    pub fn of(theme: Theme) -> Self {
        let palette = theme.palette();
        Self {
            tint: palette.glass_tint,
            border: palette.glass_border,
            highlight: palette.glass_highlight,
            shadow: Shadow {
                offset: [0, 10],
                blur: 30,
                spread: 0,
                color: Color32::from_black_alpha(palette.glass_shadow_alpha),
            },
            glow: Shadow {
                offset: [0, 0],
                blur: 20,
                spread: 0,
                color: palette.glass_glow,
            },
        }
    }

    /// Material adjusted for the active surface style and glow toggle.
    pub fn for_appearance(appearance: ResolvedAppearance) -> Self {
        let mut material = Self::of(appearance.theme);
        if !appearance.settings.glass_glow || appearance.settings.surface == SurfaceStyle::Solid {
            material.glow.color = Color32::TRANSPARENT;
        }
        if appearance.settings.surface == SurfaceStyle::Solid {
            material.border = appearance.theme.border_color();
            material.highlight = appearance.theme.border_color();
            material.shadow.blur = 18;
            material.shadow.offset = [0, 6];
        }
        material
    }

    /// The tint at `opacity`.
    pub fn fill(self, opacity: f32) -> Color32 {
        self.tint.gamma_multiply(opacity)
    }

    /// A frame of the material configured for `appearance`.
    pub fn frame_for(appearance: ResolvedAppearance, radius: u8) -> egui::Frame {
        let material = Self::for_appearance(appearance);
        egui::Frame::new()
            .fill(material.fill(appearance.settings.surface.chrome_opacity()))
            .stroke(egui::Stroke::new(1.0_f32, material.border))
            .corner_radius(radius)
            .shadow(material.shadow)
    }
}

/// What shows blurred through a surface: a small, blurred copy of the image,
/// and where the image is on screen.
#[derive(Clone, Copy, Debug)]
pub struct Backdrop {
    pub texture: TextureId,
    pub image: Rect,
}

/// The outline of a surface: a rounded `bar`, and, when it has width, a
/// `content` rectangle against the bar's left side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silhouette {
    pub content: Rect,
    pub bar: Rect,
    pub radius: f32,
    /// The radius of the inward curves where the content meets the bar.
    pub fillet: f32,
}

impl Silhouette {
    /// A single rounded rectangle.
    pub fn rect(rect: Rect, radius: f32) -> Self {
        Self {
            content: Rect::from_min_size(rect.left_top(), Vec2::ZERO),
            bar: rect,
            radius,
            fillet: 0.0,
        }
    }

    pub fn bounds(&self) -> Rect {
        if self.has_content() {
            self.content.union(self.bar)
        } else {
            self.bar
        }
    }

    fn has_content(&self) -> bool {
        self.content.width() >= 1.0 && self.content.height() >= 1.0
    }

    /// The corners of the outline before rounding, clockwise on screen from
    /// the top left.
    fn corners(&self) -> Vec<Pos2> {
        let b = self.bar;
        if !self.has_content() {
            return vec![
                b.left_top(),
                b.right_top(),
                b.right_bottom(),
                b.left_bottom(),
            ];
        }
        let c = self.content;
        let join = b.left();
        let mut corners = vec![c.left_top()];
        if (b.top() - c.top()).abs() < 0.5 {
            corners.push(b.right_top());
        } else {
            corners.extend([pos2(join, c.top()), pos2(join, b.top()), b.right_top()]);
        }
        if (b.bottom() - c.bottom()).abs() < 0.5 {
            corners.push(b.right_bottom());
        } else {
            corners.extend([
                b.right_bottom(),
                pos2(join, b.bottom()),
                pos2(join, c.bottom()),
            ]);
        }
        corners.push(c.left_bottom());
        corners
    }

    /// The rounded outline, clockwise on screen.
    pub fn outline(&self) -> Vec<Pos2> {
        let corners = self.corners();
        let n = corners.len();
        let mut points = Vec::with_capacity(n * (CORNER_STEPS + 1));
        for i in 0..n {
            let (prev, v, next) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
            let (into, out) = (v - prev, next - v);
            let (len_in, len_out) = (into.length(), out.length());
            if len_in < f32::EPSILON || len_out < f32::EPSILON {
                points.push(v);
                continue;
            }
            let (d_in, d_out) = (into / len_in, out / len_out);
            // Clockwise on screen, a right turn is convex.
            let convex = d_in.x * d_out.y - d_in.y * d_out.x > 0.0;
            let wanted = if convex { self.radius } else { self.fillet };
            let radius = wanted.min(len_in * 0.5).min(len_out * 0.5).max(0.0);
            if radius < 0.25 {
                points.push(v);
                continue;
            }
            let center = v - d_in * radius + d_out * radius;
            let (from, to) = (v - d_in * radius - center, v + d_out * radius - center);
            let start = from.y.atan2(from.x);
            let mut sweep = to.y.atan2(to.x) - start;
            if sweep > std::f32::consts::PI {
                sweep -= std::f32::consts::TAU;
            } else if sweep < -std::f32::consts::PI {
                sweep += std::f32::consts::TAU;
            }
            for step in 0..=CORNER_STEPS {
                let angle = start + sweep * step as f32 / CORNER_STEPS as f32;
                points.push(center + radius * Vec2::angled(angle));
            }
        }
        points.dedup_by(|a, b| a.distance(*b) < 0.01);
        if points.len() > 1 && points[0].distance(points[points.len() - 1]) < 0.01 {
            points.pop();
        }
        points
    }

    /// The pieces of the outline's own shadow: one per rectangle.
    fn shadow_parts(&self) -> Vec<(Rect, f32)> {
        let mut parts = vec![(self.bar, self.radius)];
        if self.has_content() {
            parts.push((self.content, self.radius));
        }
        parts
    }
}

/// The outward normal at each point of a clockwise outline, scaled so that
/// moving along it keeps the edges parallel.
fn normals(points: &[Pos2]) -> Vec<Vec2> {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (prev, p, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            // Clockwise on screen, the outside is on the left of each edge.
            let edge_normal = |d: Vec2| vec2(d.y, -d.x).normalized();
            let (a, b) = (edge_normal(p - prev), edge_normal(next - p));
            let sum = a + b;
            let len_sq = sum.length_sq();
            if len_sq < 1e-6 {
                a
            } else {
                // Lengthen the bisector so that the offset edges stay one
                // unit from the originals, within reason.
                let bisector = sum / len_sq.sqrt();
                let cos = bisector.dot(a).max(0.3);
                bisector / cos
            }
        })
        .collect()
}

/// Triangles that fill a simple polygon, as index triples, by clipping ears.
pub fn triangulate(points: &[Pos2]) -> Vec<[u32; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let orientation = area.signum();
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b - a).x * (c - a).y - (b - a).y * (c - a).x;
    // Fast O(N) triangle fan for convex polygons (all rounded-rectangle panels
    // and dialogs), falling back to ear-clipping for concave or degenerate shapes.
    let area_abs = area.abs();
    if area.is_finite() && area_abs > 1e-6 {
        let convex = (0..n).all(|i| {
            let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            let ab = b - a;
            let bc = c - b;
            let eps = 1e-6 * (ab.length_sq() * bc.length_sq()).sqrt();
            let signed = cross(a, b, c) * orientation;
            if signed.abs() <= eps {
                ab.dot(bc) >= 0.0
            } else {
                signed > 0.0
            }
        });
        if convex {
            return (1..n - 1).map(|i| [0, i as u32, (i + 1) as u32]).collect();
        }
    }
    let mut remaining: Vec<usize> = (0..n).collect();
    let mut triangles = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while remaining.len() > 3 && guard < n * n {
        guard += 1;
        let m = remaining.len();
        let ear = (0..m).find(|&i| {
            let (ia, ib, ic) = (
                remaining[(i + m - 1) % m],
                remaining[i],
                remaining[(i + 1) % m],
            );
            let (a, b, c) = (points[ia], points[ib], points[ic]);
            if cross(a, b, c) * orientation <= 1e-6 {
                return false;
            }
            !remaining.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = points[j];
                let inside = |u: Pos2, v: Pos2| cross(u, v, p) * orientation >= 0.0;
                inside(a, b) && inside(b, c) && inside(c, a)
            })
        });
        // A degenerate outline still gets filled, if roughly.
        let i = ear.unwrap_or(0);
        let (ia, ib, ic) = (
            remaining[(i + m - 1) % m],
            remaining[i],
            remaining[(i + 1) % m],
        );
        triangles.push([ia as u32, ib as u32, ic as u32]);
        remaining.remove(i);
    }
    if remaining.len() == 3 {
        triangles.push([
            remaining[0] as u32,
            remaining[1] as u32,
            remaining[2] as u32,
        ]);
    }
    triangles
}

/// The shapes of a surface of the material, fading with `opacity` from 0 to
/// 1: those under what shows through it, and those over it.
fn shapes(
    silhouette: &Silhouette,
    outline: &Outline,
    material: Material,
    fill_opacity: f32,
    opacity: f32,
) -> (Vec<egui::Shape>, Vec<egui::Shape>) {
    let mut under = Vec::new();
    for (rect, radius) in silhouette.shadow_parts() {
        let radius = radius.round().clamp(0.0, 255.0) as u8;
        for shadow in [material.glow, material.shadow] {
            if shadow.color.a() == 0 {
                continue;
            }
            let shadow = Shadow {
                color: shadow.color.gamma_multiply(opacity),
                ..shadow
            };
            under.push(shadow.as_shape(rect, radius).into());
        }
    }
    let Outline {
        points,
        normals,
        inner,
        triangles,
    } = outline;

    // The tint, with an antialiased fringe.
    let fill = material.fill(fill_opacity * opacity);
    let mut mesh = Mesh::default();
    for &pos in inner {
        mesh.colored_vertex(pos, fill);
    }
    for [a, b, c] in triangles {
        mesh.add_triangle(*a, *b, *c);
    }
    let n = points.len() as u32;
    for (&p, &normal) in points.iter().zip(normals) {
        mesh.colored_vertex(p + normal * FEATHER, Color32::TRANSPARENT);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.add_triangle(i, j, n + i);
        mesh.add_triangle(j, n + j, n + i);
    }

    // The lit border, brightest at the top.
    let bounds = silhouette.bounds();
    let mut light = Mesh::default();
    for (&p, &normal) in points.iter().zip(normals) {
        let t = ((p.y - bounds.top()) / bounds.height().max(1.0)).clamp(0.0, 1.0);
        let lit = lerp_color(material.highlight, material.border, t.sqrt());
        let lit = lit.gamma_multiply(opacity);
        light.colored_vertex(p - normal * 0.5, lit);
        light.colored_vertex(p + normal * 0.5, lit);
        light.colored_vertex(p - normal * 1.5, Color32::TRANSPARENT);
        light.colored_vertex(p + normal * 1.5, Color32::TRANSPARENT);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (i * 4, j * 4);
        // The solid band, then the fringes inside and outside it.
        light.add_triangle(a, b, a + 1);
        light.add_triangle(b, b + 1, a + 1);
        light.add_triangle(a + 2, b + 2, a);
        light.add_triangle(b + 2, b, a);
        light.add_triangle(a + 1, b + 1, a + 3);
        light.add_triangle(b + 1, b + 3, a + 3);
    }
    (under, vec![mesh.into(), light.into()])
}

/// An outline ready to paint.
struct Outline {
    points: Vec<Pos2>,
    normals: Vec<Vec2>,
    /// The points moved half the fringe inward.
    inner: Vec<Pos2>,
    triangles: Vec<[u32; 3]>,
}

type SilhouetteKey = [u32; 10];

fn silhouette_key(s: &Silhouette) -> SilhouetteKey {
    [
        s.bar.min.x.to_bits(),
        s.bar.min.y.to_bits(),
        s.bar.max.x.to_bits(),
        s.bar.max.y.to_bits(),
        s.content.min.x.to_bits(),
        s.content.min.y.to_bits(),
        s.content.max.x.to_bits(),
        s.content.max.y.to_bits(),
        s.radius.to_bits(),
        s.fillet.to_bits(),
    ]
}

const OUTLINE_CACHE_CAP: usize = 16;

thread_local! {
    static OUTLINE_CACHE: RefCell<Vec<(SilhouetteKey, Arc<Outline>)>> = const { RefCell::new(Vec::new()) };
}

impl Outline {
    fn of(silhouette: &Silhouette) -> Option<Arc<Self>> {
        let key = silhouette_key(silhouette);
        if let Some(cached) = OUTLINE_CACHE.with(|cache| {
            let cache = cache.borrow();
            cache
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, outline)| Arc::clone(outline))
        }) {
            return Some(cached);
        }
        let points = silhouette.outline();
        if points.len() < 3 {
            return None;
        }
        let triangles = triangulate(&points);
        let normals = normals(&points);
        let inner = points
            .iter()
            .zip(&normals)
            .map(|(&p, &n)| p - n * FEATHER)
            .collect();
        let outline = Arc::new(Self {
            points,
            normals,
            inner,
            triangles,
        });
        OUTLINE_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= OUTLINE_CACHE_CAP {
                cache.remove(0);
            }
            cache.push((key, Arc::clone(&outline)));
        });
        Some(outline)
    }
}

/// Paints a surface of the material, fading with `opacity` from 0 to 1.
pub fn paint(
    painter: &Painter,
    silhouette: &Silhouette,
    appearance: ResolvedAppearance,
    fill_opacity: f32,
    backdrop: Option<Backdrop>,
    opacity: f32,
) {
    let opacity = opacity.clamp(0.0, 1.0);
    let Some(outline) = Outline::of(silhouette).filter(|_| opacity > 0.0) else {
        return;
    };
    let material = Material::for_appearance(appearance);
    let (under, over) = shapes(silhouette, &outline, material, fill_opacity, opacity);
    painter.extend(under);
    // What lies behind, blurred, where the image is (skipped for solid surfaces).
    if appearance.settings.surface.uses_backdrop()
        && let Some(backdrop) = backdrop
        && backdrop.image.is_positive()
    {
        let clip = painter.clip_rect().intersect(backdrop.image);
        if clip.is_positive() && clip.intersects(silhouette.bounds()) {
            let mut mesh = Mesh::with_texture(backdrop.texture);
            let color = Color32::WHITE.gamma_multiply(opacity);
            for &pos in &outline.inner {
                let uv = ((pos - backdrop.image.min) / backdrop.image.size()).to_pos2();
                mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
            }
            for [a, b, c] in &outline.triangles {
                mesh.add_triangle(*a, *b, *c);
            }
            painter.with_clip_rect(clip).add(mesh);
        }
    }
    painter.extend(over);
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Shows `contents` on a floating panel of the material, with `margin` inside.
pub fn show_panel<R>(
    ui: &mut egui::Ui,
    appearance: ResolvedAppearance,
    radius: u8,
    margin: egui::Margin,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let where_to_paint = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        contents(ui)
    });
    let silhouette = Silhouette::rect(inner.response.rect, f32::from(radius));
    if let Some(outline) = Outline::of(&silhouette) {
        let material = Material::for_appearance(appearance);
        let (mut under, over) = shapes(
            &silhouette,
            &outline,
            material,
            appearance.settings.surface.chrome_opacity(),
            1.0,
        );
        under.extend(over);
        ui.painter().set(where_to_paint, egui::Shape::Vec(under));
    }
    inner
}

/// Blurs `pixels`, a `width` × `height` image, in place, with three box
/// passes of `radius` in each direction, and raises their saturation by
/// `saturation`. Interface-only: it smooths the backdrop of the glass.
pub fn soften(
    pixels: &mut [[f32; 3]],
    width: usize,
    height: usize,
    radius: usize,
    saturation: f32,
) {
    if width == 0 || height == 0 || pixels.len() != width * height {
        return;
    }
    let mut scratch = vec![[0.0_f32; 3]; pixels.len()];
    for _ in 0..3 {
        box_pass(pixels, &mut scratch, width, height, radius, true);
        box_pass(&scratch, pixels, width, height, radius, false);
    }
    for pixel in pixels.iter_mut() {
        let luma = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
        for channel in pixel.iter_mut() {
            *channel = (luma + (*channel - luma) * saturation).clamp(0.0, 1.0);
        }
    }
}

fn box_pass(
    src: &[[f32; 3]],
    dst: &mut [[f32; 3]],
    width: usize,
    height: usize,
    radius: usize,
    horizontal: bool,
) {
    let (lines, length) = if horizontal {
        (height, width)
    } else {
        (width, height)
    };
    let index = |line: usize, at: usize| {
        if horizontal {
            line * width + at
        } else {
            at * width + line
        }
    };
    for line in 0..lines {
        for at in 0..length {
            let from = at.saturating_sub(radius);
            let to = (at + radius).min(length - 1);
            let mut sum = [0.0_f32; 3];
            for k in from..=to {
                let p = src[index(line, k)];
                sum[0] += p[0];
                sum[1] += p[1];
                sum[2] += p[2];
            }
            let count = (to - from + 1) as f32;
            dst[index(line, at)] = [sum[0] / count, sum[1] / count, sum[2] / count];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(points: &[Pos2]) -> f32 {
        let n = points.len();
        (0..n)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                a.x * b.y - b.x * a.y
            })
            .sum::<f32>()
            .abs()
            * 0.5
    }

    fn triangles_area(points: &[Pos2], triangles: &[[u32; 3]]) -> f32 {
        triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| points[i as usize]);
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() * 0.5
            })
            .sum()
    }

    #[test]
    fn a_fused_outline_is_one_shape_with_inward_curves() {
        let bar = Rect::from_min_size(pos2(200.0, 0.0), vec2(48.0, 90.0));
        for content_height in [90.0, 200.0, 60.0] {
            let silhouette = Silhouette {
                content: Rect::from_min_size(pos2(148.0, 0.0), vec2(52.0, content_height)),
                bar,
                radius: 16.0,
                fillet: 10.0,
            };
            let outline = silhouette.outline();
            let triangles = triangulate(&outline);
            let (outline_area, filled) = (area(&outline), triangles_area(&outline, &triangles));
            assert!(
                (outline_area - filled).abs() < 0.5,
                "{content_height}: {outline_area} vs {filled}"
            );
            let bounds = silhouette.bounds();
            assert!(outline.iter().all(|p| bounds.expand(0.01).contains(*p)));
            // The rounded union is a little smaller than the two rectangles.
            let boxes = 52.0 * content_height + 48.0 * 90.0;
            assert!(outline_area < boxes && outline_area > boxes * 0.9);
        }
    }

    #[test]
    fn a_lone_bar_is_a_rounded_rectangle() {
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(48.0, 80.0));
        let outline = Silhouette::rect(rect, 12.0).outline();
        let expected = 48.0 * 80.0 - (4.0 - std::f32::consts::PI) * 144.0;
        assert!((area(&outline) - expected).abs() < 3.0);
    }

    #[test]
    fn softening_keeps_flat_color_and_spreads_a_dot() {
        let mut flat = vec![[0.25, 0.5, 0.75]; 16];
        soften(&mut flat, 4, 4, 1, 1.0);
        for pixel in flat {
            for (got, want) in pixel.iter().zip([0.25, 0.5, 0.75]) {
                assert!((got - want).abs() < 1e-5);
            }
        }
        let mut dot = vec![[0.0; 3]; 25];
        dot[12] = [1.0; 3];
        soften(&mut dot, 5, 5, 1, 1.0);
        assert!(dot[0][0] > 0.0 && dot[12][0] < 1.0);
    }

    #[test]
    fn convex_triangulation_fast_path_and_outline_cache_match() {
        let rect = Rect::from_min_size(pos2(12.0, 24.0), vec2(120.0, 64.0));
        let silhouette = Silhouette::rect(rect, 12.0);
        let first = Outline::of(&silhouette).expect("outline");
        let second = Outline::of(&silhouette).expect("cached outline");
        assert!(
            Arc::ptr_eq(&first, &second),
            "identical silhouette must reuse cached Outline"
        );
        assert_eq!(first.triangles.len(), first.points.len() - 2);
        let outline_area = area(&first.points);
        let tri_area = triangles_area(&first.points, &first.triangles);
        assert!((outline_area - tri_area).abs() < 0.5);
    }

    #[test]
    fn large_polygon_with_small_concave_notch_uses_ear_clipping_and_matches_area() {
        // Total area ~ 1_000_000 (1e-6 * area_abs = 1.0), whereas the 2 px * 0.5 px
        // inward notch has cross product -0.5, which previously tripped the convex fan.
        let points = [
            pos2(0.0, 0.0),
            pos2(499.0, 0.0),
            pos2(500.0, 0.5),
            pos2(501.0, 0.0),
            pos2(1000.0, 0.0),
            pos2(1000.0, 1000.0),
            pos2(0.0, 1000.0),
        ];
        let triangles = triangulate(&points);
        let poly_area = area(&points);
        let tri_area = triangles_area(&points, &triangles);
        assert!(
            (poly_area - tri_area).abs() < 1e-2,
            "concave notch must not be bridged by convex fan: poly={poly_area}, tri={tri_area}"
        );
        // No triangle may cross outside y = 0 along the top notch (vertices 1 and 3
        // cannot form a direct triangle edge skipping vertex 2).
        assert!(
            !triangles
                .iter()
                .any(|tri| tri.contains(&1) && tri.contains(&3) && !tri.contains(&2)),
            "triangles must respect the inward notch: {triangles:?}"
        );
    }
}
