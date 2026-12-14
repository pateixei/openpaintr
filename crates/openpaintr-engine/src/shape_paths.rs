//! Canonical vector geometry for every built-in [`ShapeKind`].
//!
//! Both the rasterizer ([`build_gfx_path`]) and the UI thumbnail generator
//! ([`preview_polylines`]) trace through the same [`PathSink`] so that previews
//! and committed pixels never diverge.

use emath::Vec2;
use gfx::path::Path as GfxPath;
use openpaintr_core::math;

use super::{geometry::Affine, vector_tools::ShapeKind};

const BEZIER_CIRCLE_KAPPA: f32 = 0.552_284_8;
const ARROW_RIGHT: [(f32, f32); 7] = [
    (0.0, 0.28),
    (0.58, 0.28),
    (0.58, 0.05),
    (1.0, 0.5),
    (0.58, 0.95),
    (0.58, 0.72),
    (0.0, 0.72),
];

trait PathSink {
    fn move_to(&mut self, x: f32, y: f32);
    fn line_to(&mut self, x: f32, y: f32);
    fn cubic_to(&mut self, c1: (f32, f32), c2: (f32, f32), to: (f32, f32));
    fn close(&mut self);
}

struct GfxPathSink<'a>(&'a mut GfxPath);

impl PathSink for GfxPathSink<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_f(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_f(x, y);
    }

    fn cubic_to(&mut self, c1: (f32, f32), c2: (f32, f32), to: (f32, f32)) {
        self.0.cubic_f(c1, c2, to);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

struct PolylineSink {
    contours: Vec<(Vec<(f32, f32)>, bool)>,
    current: Vec<(f32, f32)>,
}

impl PolylineSink {
    fn new() -> Self {
        Self {
            contours: Vec::new(),
            current: Vec::new(),
        }
    }

    fn flush(&mut self, closed: bool) {
        if !self.current.is_empty() {
            let pts = std::mem::take(&mut self.current);
            self.contours.push((pts, closed));
        }
    }

    fn finish(mut self) -> Vec<(Vec<(f32, f32)>, bool)> {
        self.flush(false);
        self.contours
    }
}

impl PathSink for PolylineSink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.flush(false);
        self.current.push((x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.current.push((x, y));
    }

    fn cubic_to(&mut self, c1: (f32, f32), c2: (f32, f32), to: (f32, f32)) {
        let Some(&p0) = self.current.last() else {
            self.current.push(to);
            return;
        };
        const STEPS: usize = 10;
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let mt = 1.0 - t;
            let mt2 = mt * mt;
            let t2 = t * t;
            let x = mt2 * mt * p0.0 + 3.0 * mt2 * t * c1.0 + 3.0 * mt * t2 * c2.0 + t2 * t * to.0;
            let y = mt2 * mt * p0.1 + 3.0 * mt2 * t * c1.1 + 3.0 * mt * t2 * c2.1 + t2 * t * to.1;
            self.current.push((x, y));
        }
    }

    fn close(&mut self) {
        self.flush(true);
    }
}

/// Curve flattening tolerance in canvas pixels. Tightening below `jflib-gfx`'s
/// `0.2 px` default removes visible chord faceting on large ellipses, curves,
/// and smooth freeform paths in Analytical AA mode.
pub(crate) const CURVE_TOLERANCE_PX: f32 = 0.05;

/// Traces a smooth closed centripetal (`alpha = 0.5`) Catmull-Rom spline
/// through `pts`, avoiding overshoot loops when chord lengths vary sharply
/// (such as across a long closing chord). Deduplicates near-coincident
/// consecutive points and falls back to straight segments when fewer than 3
/// distinct points remain.
fn trace_closed_catmull_rom(path: &mut GfxPath, pts: &[Vec2], scale: f32) {
    let mut clean: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &pt in pts {
        if clean
            .last()
            .is_none_or(|prev| (*prev - pt).length_sq() >= 1e-6)
        {
            clean.push(pt);
        }
    }
    while clean.len() > 1 && (clean[0] - *clean.last().expect("non-empty")).length_sq() < 1e-6 {
        clean.pop();
    }
    let n = clean.len();
    if n < 3 {
        super::vector_tools::trace_path(
            path,
            clean.iter().map(|pt| (pt.x * scale, pt.y * scale)),
            false,
        );
        return;
    }

    // Centripetal knot interval `|b - a|^0.5` via two IEEE-754 square roots
    // (rule A7 deterministic across platforms).
    let knot = |a: Vec2, b: Vec2| -> f32 {
        let d = b - a;
        (d.x * d.x + d.y * d.y).sqrt().sqrt().max(1e-4)
    };
    let mut d = Vec::with_capacity(n);
    for i in 0..n {
        d.push(knot(clean[i], clean[(i + 1) % n]));
    }

    path.move_f(clean[0].x * scale, clean[0].y * scale);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let next2 = (i + 2) % n;
        let p0 = clean[prev];
        let p1 = clean[i];
        let p2 = clean[next];
        let p3 = clean[next2];
        let d01 = d[prev];
        let d12 = d[i];
        let d23 = d[next];

        // Non-uniform Catmull-Rom cubic Hermite tangents scaled by `d12 / 3`:
        // reduces identically to `(p2 - p0) / 6` when `d01 == d12 == d23` while
        // keeping handles tightly bounded across disparate chord lengths.
        let m1_scaled =
            (p1 - p0) * (d12 * d12 / (d01 * (d01 + d12))) + (p2 - p1) * (d01 / (d01 + d12));
        let m2_scaled =
            (p2 - p1) * (d23 / (d12 + d23)) + (p3 - p2) * (d12 * d12 / (d23 * (d12 + d23)));
        let c1 = p1 + m1_scaled / 3.0;
        let c2 = p2 - m2_scaled / 3.0;
        path.cubic_f(
            (c1.x * scale, c1.y * scale),
            (c2.x * scale, c2.y * scale),
            (p2.x * scale, p2.y * scale),
        );
    }
    path.close();
}

/// Builds the rasterization [`GfxPath`] for `kind` inside `bounds` with `affine`
/// and coordinate `scale`.
pub(crate) fn build_gfx_path(
    kind: ShapeKind,
    bounds: (Vec2, Vec2),
    corner_radius: f32,
    freeform_pts: &[Vec2],
    affine: Affine,
    scale: f32,
) -> GfxPath {
    let mut path = GfxPath::default();
    path.set_tolerance(CURVE_TOLERANCE_PX * scale);
    if kind == ShapeKind::Freeform {
        if freeform_pts.len() >= 3 {
            trace_closed_catmull_rom(&mut path, freeform_pts, scale);
        } else {
            super::vector_tools::trace_path(
                &mut path,
                freeform_pts.iter().map(|pt| (pt.x * scale, pt.y * scale)),
                false,
            );
        }
        return path;
    }

    let (min, max) = bounds;
    let w = (max.x - min.x).max(1.0);
    let h = (max.y - min.y).max(1.0);
    let tx = |nx: f32, ny: f32| -> (f32, f32) {
        let local = (f64::from(min.x + nx * w), f64::from(min.y + ny * h));
        let (wx, wy) = affine.forward(local);
        (wx as f32 * scale, wy as f32 * scale)
    };
    let (rx, ry) = if !corner_radius.is_finite() || corner_radius <= 0.05 {
        (0.0, 0.0)
    } else {
        (
            (corner_radius / w).clamp(0.0, 0.48),
            (corner_radius / h).clamp(0.0, 0.48),
        )
    };
    let mut sink = GfxPathSink(&mut path);
    trace_shape_geometry(kind, (rx, ry), &tx, &mut sink);
    path
}

/// Returns flattened contours `(points, closed)` in normalized `[0, 1] x [0, 1]`
/// coordinates for rendering a shape thumbnail in the UI.
pub(crate) fn preview_polylines(kind: ShapeKind) -> Vec<(Vec<(f32, f32)>, bool)> {
    if kind == ShapeKind::Freeform {
        return vec![(
            vec![
                (0.10, 0.78),
                (0.24, 0.28),
                (0.42, 0.68),
                (0.58, 0.22),
                (0.76, 0.72),
                (0.90, 0.34),
            ],
            false,
        )];
    }
    let mut sink = PolylineSink::new();
    let id = |nx: f32, ny: f32| (nx, ny);
    trace_shape_geometry(kind, (0.22, 0.22), &id, &mut sink);
    sink.finish()
}

fn trace_poly<S: PathSink>(sink: &mut S, pts: impl IntoIterator<Item = (f32, f32)>, closed: bool) {
    let mut iter = pts.into_iter();
    let Some((fx, fy)) = iter.next() else {
        return;
    };
    sink.move_to(fx, fy);
    for (x, y) in iter {
        sink.line_to(x, y);
    }
    if closed {
        sink.close();
    }
}

fn trace_circle<S: PathSink>(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    tx: &impl Fn(f32, f32) -> (f32, f32),
    sink: &mut S,
) {
    let kx = BEZIER_CIRCLE_KAPPA * rx;
    let ky = BEZIER_CIRCLE_KAPPA * ry;
    let (p0x, p0y) = tx(cx, cy - ry);
    sink.move_to(p0x, p0y);
    sink.cubic_to(tx(cx + kx, cy - ry), tx(cx + rx, cy - ky), tx(cx + rx, cy));
    sink.cubic_to(tx(cx + rx, cy + ky), tx(cx + kx, cy + ry), tx(cx, cy + ry));
    sink.cubic_to(tx(cx - kx, cy + ry), tx(cx - rx, cy + ky), tx(cx - rx, cy));
    sink.cubic_to(tx(cx - rx, cy - ky), tx(cx - kx, cy - ry), (p0x, p0y));
    sink.close();
}

fn radial_polygon<S: PathSink>(
    count: usize,
    radius_at: impl Fn(usize) -> f32,
    tx: &impl Fn(f32, f32) -> (f32, f32),
    sink: &mut S,
) {
    trace_poly(
        sink,
        (0..count).map(|i| {
            let angle =
                -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / count as f32;
            let r = radius_at(i);
            let (sin, cos) = math::sin_cos_f32(angle);
            tx(0.5 + r * cos, 0.5 + r * sin)
        }),
        true,
    );
}

/// Traces an arc segment from `a0` to `a1` (radians, standard screen coords
/// where +x is right and +y is down) along the circle `(cx, cy, r)`.
fn trace_arc<S: PathSink>(
    center: (f32, f32),
    r: f32,
    angles: (f32, f32),
    segments: usize,
    tx: &impl Fn(f32, f32) -> (f32, f32),
    sink: &mut S,
) {
    let (cx, cy) = center;
    let (a0, a1) = angles;
    let total = a1 - a0;
    let step = total / segments as f32;
    let (quarter_sin, quarter_cos) = math::sin_cos_f32(step / 4.0);
    let handle = (4.0 / 3.0) * (quarter_sin / quarter_cos);
    for i in 0..segments {
        let t0 = a0 + i as f32 * step;
        let t1 = t0 + step;
        let (s0, c0) = math::sin_cos_f32(t0);
        let (s1, c1) = math::sin_cos_f32(t1);
        let cp1 = (cx + r * (c0 - handle * s0), cy + r * (s0 + handle * c0));
        let cp2 = (cx + r * (c1 + handle * s1), cy + r * (s1 - handle * c1));
        let end = (cx + r * c1, cy + r * s1);
        sink.cubic_to(tx(cp1.0, cp1.1), tx(cp2.0, cp2.1), tx(end.0, end.1));
    }
}

fn trace_shape_geometry<S: PathSink>(
    kind: ShapeKind,
    rounded_radii: (f32, f32),
    tx: &impl Fn(f32, f32) -> (f32, f32),
    sink: &mut S,
) {
    let poly = |pts: &[(f32, f32)], closed: bool, s: &mut S| {
        trace_poly(s, pts.iter().map(|&(x, y)| tx(x, y)), closed);
    };

    match kind {
        ShapeKind::Rectangle => poly(
            &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
            true,
            sink,
        ),
        ShapeKind::RoundedRect => {
            let (rx, ry) = rounded_radii;
            if rx <= 0.0 || ry <= 0.0 {
                poly(
                    &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
                    true,
                    sink,
                );
            } else {
                let k = BEZIER_CIRCLE_KAPPA;
                let (p0x, p0y) = tx(rx, 0.0);
                sink.move_to(p0x, p0y);
                let l = tx(1.0 - rx, 0.0);
                sink.line_to(l.0, l.1);
                sink.cubic_to(
                    tx(1.0 - rx * (1.0 - k), 0.0),
                    tx(1.0, ry * (1.0 - k)),
                    tx(1.0, ry),
                );
                let l = tx(1.0, 1.0 - ry);
                sink.line_to(l.0, l.1);
                sink.cubic_to(
                    tx(1.0, 1.0 - ry * (1.0 - k)),
                    tx(1.0 - rx * (1.0 - k), 1.0),
                    tx(1.0 - rx, 1.0),
                );
                let l = tx(rx, 1.0);
                sink.line_to(l.0, l.1);
                sink.cubic_to(
                    tx(rx * (1.0 - k), 1.0),
                    tx(0.0, 1.0 - ry * (1.0 - k)),
                    tx(0.0, 1.0 - ry),
                );
                let l = tx(0.0, ry);
                sink.line_to(l.0, l.1);
                sink.cubic_to(tx(0.0, ry * (1.0 - k)), tx(rx * (1.0 - k), 0.0), (p0x, p0y));
                sink.close();
            }
        }
        ShapeKind::Ellipse => {
            let k = BEZIER_CIRCLE_KAPPA * 0.5;
            let (p0x, p0y) = tx(0.5, 0.0);
            sink.move_to(p0x, p0y);
            sink.cubic_to(tx(0.5 + k, 0.0), tx(1.0, 0.5 - k), tx(1.0, 0.5));
            sink.cubic_to(tx(1.0, 0.5 + k), tx(0.5 + k, 1.0), tx(0.5, 1.0));
            sink.cubic_to(tx(0.5 - k, 1.0), tx(0.0, 0.5 + k), tx(0.0, 0.5));
            sink.cubic_to(tx(0.0, 0.5 - k), tx(0.5 - k, 0.0), (p0x, p0y));
            sink.close();
        }
        ShapeKind::Diamond => poly(
            &[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)],
            true,
            sink,
        ),
        ShapeKind::Trapezoid => poly(
            &[(0.2, 0.0), (0.8, 0.0), (1.0, 1.0), (0.0, 1.0)],
            true,
            sink,
        ),
        ShapeKind::Parallelogram => poly(
            &[(0.25, 0.0), (1.0, 0.0), (0.75, 1.0), (0.0, 1.0)],
            true,
            sink,
        ),
        ShapeKind::Triangle => poly(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)], true, sink),
        ShapeKind::RightTriangle => poly(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)], true, sink),
        ShapeKind::Pentagon => radial_polygon(5, |_| 0.5, tx, sink),
        ShapeKind::Hexagon => radial_polygon(6, |_| 0.5, tx, sink),
        ShapeKind::Star4 => radial_polygon(
            8,
            |i| if i.is_multiple_of(2) { 0.5 } else { 0.5 * 0.38 },
            tx,
            sink,
        ),
        ShapeKind::Star5 => radial_polygon(
            10,
            |i| if i.is_multiple_of(2) { 0.5 } else { 0.5 * 0.38 },
            tx,
            sink,
        ),
        ShapeKind::Star6 => radial_polygon(
            12,
            |i| if i.is_multiple_of(2) { 0.5 } else { 0.5 * 0.45 },
            tx,
            sink,
        ),
        ShapeKind::ArrowRight => poly(&ARROW_RIGHT, true, sink),
        ShapeKind::ArrowLeft => {
            trace_poly(sink, ARROW_RIGHT.iter().map(|&(x, y)| tx(1.0 - x, y)), true)
        }
        ShapeKind::ArrowUp => {
            trace_poly(sink, ARROW_RIGHT.iter().map(|&(x, y)| tx(y, 1.0 - x)), true)
        }
        ShapeKind::ArrowDown => trace_poly(sink, ARROW_RIGHT.iter().map(|&(x, y)| tx(y, x)), true),
        ShapeKind::DoubleArrow => poly(
            &[
                (0.0, 0.5),
                (0.28, 0.15),
                (0.28, 0.34),
                (0.72, 0.34),
                (0.72, 0.15),
                (1.0, 0.5),
                (0.72, 0.85),
                (0.72, 0.66),
                (0.28, 0.66),
                (0.28, 0.85),
            ],
            true,
            sink,
        ),
        ShapeKind::Chevron => poly(
            &[
                (0.0, 0.1),
                (0.55, 0.1),
                (1.0, 0.5),
                (0.55, 0.9),
                (0.0, 0.9),
                (0.45, 0.5),
            ],
            true,
            sink,
        ),
        ShapeKind::CurvedArrow => {
            // Sweeping arc from bottom-left up and over to a right-downward head.
            let (sx, sy) = tx(0.08, 0.84);
            sink.move_to(sx, sy);
            sink.cubic_to(tx(0.06, 0.30), tx(0.46, 0.08), tx(0.76, 0.34));
            let p = tx(0.88, 0.22);
            sink.line_to(p.0, p.1);
            let p = tx(0.92, 0.64);
            sink.line_to(p.0, p.1);
            let p = tx(0.52, 0.58);
            sink.line_to(p.0, p.1);
            let p = tx(0.64, 0.46);
            sink.line_to(p.0, p.1);
            sink.cubic_to(tx(0.44, 0.28), tx(0.22, 0.44), tx(0.24, 0.84));
            sink.close();
        }
        ShapeKind::BentArrow => poly(
            &[
                (0.08, 0.94),
                (0.08, 0.24),
                (0.60, 0.24),
                (0.60, 0.06),
                (0.96, 0.34),
                (0.60, 0.62),
                (0.60, 0.44),
                (0.28, 0.44),
                (0.28, 0.94),
            ],
            true,
            sink,
        ),
        ShapeKind::UTurnArrow => {
            // Goes up the left leg, loops 180 degrees across the top, points down on the right.
            let (sx, sy) = tx(0.10, 0.92);
            sink.move_to(sx, sy);
            let p = tx(0.10, 0.40);
            sink.line_to(p.0, p.1);
            trace_arc(
                (0.42, 0.40),
                0.32,
                (std::f32::consts::PI, std::f32::consts::TAU),
                2,
                tx,
                sink,
            );
            let p = tx(0.74, 0.56);
            sink.line_to(p.0, p.1);
            let p = tx(0.92, 0.56);
            sink.line_to(p.0, p.1);
            let p = tx(0.65, 0.94);
            sink.line_to(p.0, p.1);
            let p = tx(0.38, 0.56);
            sink.line_to(p.0, p.1);
            let p = tx(0.56, 0.56);
            sink.line_to(p.0, p.1);
            let p = tx(0.56, 0.40);
            sink.line_to(p.0, p.1);
            trace_arc(
                (0.42, 0.40),
                0.14,
                (0.0, -std::f32::consts::PI),
                2,
                tx,
                sink,
            );
            let p = tx(0.28, 0.92);
            sink.line_to(p.0, p.1);
            sink.close();
        }
        ShapeKind::PointingHand => {
            // Stylized hand with index finger pointing right, thumb up, and three curled fingers.
            let (sx, sy) = tx(0.04, 0.30);
            sink.move_to(sx, sy);
            // Wrist top to thumb base
            let p = tx(0.22, 0.30);
            sink.line_to(p.0, p.1);
            // Thumb curving up and over
            sink.cubic_to(tx(0.26, 0.14), tx(0.38, 0.08), tx(0.46, 0.12));
            sink.cubic_to(tx(0.52, 0.15), tx(0.50, 0.23), tx(0.46, 0.27));
            // Top of pointing index finger
            let p = tx(0.88, 0.27);
            sink.line_to(p.0, p.1);
            // Rounded index fingertip
            sink.cubic_to(tx(0.98, 0.27), tx(0.98, 0.43), tx(0.88, 0.43));
            // Underside of index finger back to middle finger
            let p = tx(0.60, 0.43);
            sink.line_to(p.0, p.1);
            // Curled middle finger
            sink.cubic_to(tx(0.70, 0.43), tx(0.70, 0.56), tx(0.58, 0.56));
            // Curled ring finger
            sink.cubic_to(tx(0.66, 0.56), tx(0.66, 0.69), tx(0.54, 0.69));
            // Curled pinky finger
            sink.cubic_to(tx(0.60, 0.69), tx(0.60, 0.81), tx(0.48, 0.81));
            // Palm base back to wrist
            sink.cubic_to(tx(0.36, 0.82), tx(0.26, 0.78), tx(0.20, 0.74));
            let p = tx(0.04, 0.74);
            sink.line_to(p.0, p.1);
            sink.close();
        }
        ShapeKind::PointerCursor => poly(
            &[
                (0.14, 0.04),
                (0.82, 0.56),
                (0.50, 0.59),
                (0.66, 0.89),
                (0.52, 0.96),
                (0.36, 0.66),
                (0.14, 0.84),
            ],
            true,
            sink,
        ),
        ShapeKind::LocationPin => {
            // Outer teardrop contour.
            let (p0x, p0y) = tx(0.50, 0.96);
            sink.move_to(p0x, p0y);
            sink.cubic_to(tx(0.24, 0.68), tx(0.14, 0.52), tx(0.14, 0.38));
            sink.cubic_to(tx(0.14, 0.18), tx(0.30, 0.04), tx(0.50, 0.04));
            sink.cubic_to(tx(0.70, 0.04), tx(0.86, 0.18), tx(0.86, 0.38));
            sink.cubic_to(tx(0.86, 0.52), tx(0.76, 0.68), (p0x, p0y));
            sink.close();
            // Inner circular cutout (RULE_EVENODD).
            trace_circle(0.50, 0.38, 0.15, 0.15, tx, sink);
        }
        ShapeKind::Target => {
            // Concentric target ring (RULE_EVENODD) + center bullseye + 4 outer ticks.
            trace_circle(0.50, 0.50, 0.36, 0.36, tx, sink);
            trace_circle(0.50, 0.50, 0.25, 0.25, tx, sink);
            trace_circle(0.50, 0.50, 0.12, 0.12, tx, sink);
            // Non-overlapping crosshair ticks just outside the outer ring.
            poly(
                &[(0.46, 0.02), (0.54, 0.02), (0.54, 0.11), (0.46, 0.11)],
                true,
                sink,
            );
            poly(
                &[(0.46, 0.89), (0.54, 0.89), (0.54, 0.98), (0.46, 0.98)],
                true,
                sink,
            );
            poly(
                &[(0.02, 0.46), (0.11, 0.46), (0.11, 0.54), (0.02, 0.54)],
                true,
                sink,
            );
            poly(
                &[(0.89, 0.46), (0.98, 0.46), (0.98, 0.54), (0.89, 0.54)],
                true,
                sink,
            );
        }
        ShapeKind::Heart => {
            let (p0x, p0y) = tx(0.5, 0.92);
            sink.move_to(p0x, p0y);
            sink.cubic_to(tx(0.05, 0.62), tx(0.0, 0.22), tx(0.28, 0.1));
            sink.cubic_to(tx(0.42, 0.04), tx(0.5, 0.2), tx(0.5, 0.28));
            sink.cubic_to(tx(0.5, 0.2), tx(0.58, 0.04), tx(0.72, 0.1));
            sink.cubic_to(tx(1.0, 0.22), tx(0.95, 0.62), (p0x, p0y));
            sink.close();
        }
        ShapeKind::Lightning => poly(
            &[
                (0.58, 0.0),
                (0.18, 0.55),
                (0.46, 0.55),
                (0.35, 1.0),
                (0.82, 0.42),
                (0.52, 0.42),
            ],
            true,
            sink,
        ),
        ShapeKind::Cross => poly(
            &[
                (0.34, 0.0),
                (0.66, 0.0),
                (0.66, 0.34),
                (1.0, 0.34),
                (1.0, 0.66),
                (0.66, 0.66),
                (0.66, 1.0),
                (0.34, 1.0),
                (0.34, 0.66),
                (0.0, 0.66),
                (0.0, 0.34),
                (0.34, 0.34),
            ],
            true,
            sink,
        ),
        ShapeKind::Checkmark => poly(
            &[
                (0.08, 0.56),
                (0.22, 0.42),
                (0.40, 0.62),
                (0.78, 0.16),
                (0.92, 0.30),
                (0.40, 0.88),
            ],
            true,
            sink,
        ),
        ShapeKind::XMark => poly(
            &[
                (0.18, 0.06),
                (0.50, 0.38),
                (0.82, 0.06),
                (0.94, 0.18),
                (0.62, 0.50),
                (0.94, 0.82),
                (0.82, 0.94),
                (0.50, 0.62),
                (0.18, 0.94),
                (0.06, 0.82),
                (0.38, 0.50),
                (0.06, 0.18),
            ],
            true,
            sink,
        ),
        ShapeKind::Prohibition => {
            // Outer circle + two inner D-shaped cutouts leaving a diagonal slash.
            trace_circle(0.50, 0.50, 0.46, 0.46, tx, sink);
            let r_in = 0.34;
            let gap = 0.22_f32; // angular half-gap for the diagonal bar
            let a_diag_br = std::f32::consts::FRAC_PI_4;
            let a_diag_tl = -3.0 * std::f32::consts::FRAC_PI_4;

            // Upper-right D cutout
            let a0 = a_diag_tl + gap;
            let a1 = a_diag_br - gap;
            let (a0_sin, a0_cos) = math::sin_cos_f32(a0);
            let (sx, sy) = tx(0.50 + r_in * a0_cos, 0.50 + r_in * a0_sin);
            sink.move_to(sx, sy);
            trace_arc((0.50, 0.50), r_in, (a0, a1), 3, tx, sink);
            sink.close();

            // Lower-left D cutout
            let b0 = a_diag_br + gap;
            let b1 = a_diag_tl + std::f32::consts::TAU - gap;
            let (b0_sin, b0_cos) = math::sin_cos_f32(b0);
            let (sx, sy) = tx(0.50 + r_in * b0_cos, 0.50 + r_in * b0_sin);
            sink.move_to(sx, sy);
            trace_arc((0.50, 0.50), r_in, (b0, b1), 3, tx, sink);
            sink.close();
        }
        ShapeKind::Warning => {
            // Warning triangle with exclamation bar and dot cutouts (RULE_EVENODD).
            poly(&[(0.50, 0.04), (0.96, 0.92), (0.04, 0.92)], true, sink);
            poly(
                &[(0.45, 0.30), (0.55, 0.30), (0.53, 0.64), (0.47, 0.64)],
                true,
                sink,
            );
            trace_circle(0.50, 0.77, 0.055, 0.055, tx, sink);
        }
        ShapeKind::CalloutRect => poly(
            &[
                (0.0, 0.0),
                (1.0, 0.0),
                (1.0, 0.72),
                (0.48, 0.72),
                (0.22, 1.0),
                (0.26, 0.72),
                (0.0, 0.72),
            ],
            true,
            sink,
        ),
        ShapeKind::CalloutOval => {
            let k = BEZIER_CIRCLE_KAPPA * 0.5;
            let (p0x, p0y) = tx(0.5, 0.0);
            sink.move_to(p0x, p0y);
            sink.cubic_to(tx(0.5 + k, 0.0), tx(1.0, 0.38 - k * 0.76), tx(1.0, 0.38));
            sink.cubic_to(tx(1.0, 0.38 + k * 0.76), tx(0.5 + k, 0.76), tx(0.46, 0.76));
            let tail = tx(0.22, 1.0);
            sink.line_to(tail.0, tail.1);
            let back = tx(0.30, 0.74);
            sink.line_to(back.0, back.1);
            sink.cubic_to(tx(0.10, 0.68), tx(0.0, 0.52), tx(0.0, 0.38));
            sink.cubic_to(tx(0.0, 0.38 - k * 0.76), tx(0.5 - k, 0.0), (p0x, p0y));
            sink.close();
        }
        ShapeKind::ThoughtCallout => {
            // Puffy cloud body in upper 70% + two trailing thought bubbles.
            let (sx, sy) = tx(0.24, 0.64);
            sink.move_to(sx, sy);
            sink.cubic_to(tx(0.04, 0.64), tx(0.02, 0.36), tx(0.18, 0.32));
            sink.cubic_to(tx(0.16, 0.12), tx(0.38, 0.04), tx(0.50, 0.14));
            sink.cubic_to(tx(0.62, 0.02), tx(0.86, 0.10), tx(0.84, 0.30));
            sink.cubic_to(tx(0.98, 0.34), tx(0.98, 0.62), tx(0.78, 0.64));
            sink.cubic_to(tx(0.72, 0.72), tx(0.54, 0.72), tx(0.48, 0.66));
            sink.cubic_to(tx(0.40, 0.72), tx(0.28, 0.70), (sx, sy));
            sink.close();
            trace_circle(0.30, 0.80, 0.075, 0.075, tx, sink);
            trace_circle(0.17, 0.92, 0.045, 0.045, tx, sink);
        }
        ShapeKind::Starburst => radial_polygon(
            32,
            |i| if i.is_multiple_of(2) { 0.48 } else { 0.35 },
            tx,
            sink,
        ),
        ShapeKind::CurlyBrace => {
            // Stylized left curly brace '{' as a closed ribbon.
            let (sx, sy) = tx(0.76, 0.04);
            sink.move_to(sx, sy);
            // Outer contour (top -> middle tip -> bottom)
            sink.cubic_to(tx(0.42, 0.04), tx(0.36, 0.14), tx(0.36, 0.28));
            sink.cubic_to(tx(0.36, 0.42), tx(0.30, 0.45), tx(0.14, 0.46));
            let p = tx(0.14, 0.54);
            sink.line_to(p.0, p.1);
            sink.cubic_to(tx(0.30, 0.55), tx(0.36, 0.58), tx(0.36, 0.72));
            sink.cubic_to(tx(0.36, 0.86), tx(0.42, 0.96), tx(0.76, 0.96));
            let p = tx(0.76, 0.86);
            sink.line_to(p.0, p.1);
            // Inner contour (bottom -> middle -> top)
            sink.cubic_to(tx(0.54, 0.86), tx(0.50, 0.80), tx(0.50, 0.68));
            sink.cubic_to(tx(0.50, 0.56), tx(0.44, 0.51), tx(0.32, 0.50));
            sink.cubic_to(tx(0.44, 0.49), tx(0.50, 0.44), tx(0.50, 0.32));
            sink.cubic_to(tx(0.50, 0.20), tx(0.54, 0.14), tx(0.76, 0.14));
            sink.close();
        }
        ShapeKind::Freeform => {}
    }
}
