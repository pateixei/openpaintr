use super::render_settings::AaMode;
use std::ops::Range;

use emath::{Vec2, vec2};
use gfx::{
    dash::{
        DASH_COUNT, DASH_DASH, DASH_DASHDOT, DASH_DASHDOTDOT, DASH_DOT, DASH_SOLID, DStyle,
        LCAP_ARROW, LCAP_ARROW_FILLED, LCAP_FLAT, LCAP_ROUND, LCAP_SQUARE, dash_pattern,
        dash_stroke,
    },
    path::Path as GfxPath,
    raster::Raster,
    {JOIN_ROUND, RULE_EVENODD, RULE_NONZERO},
};
use openpaintr_core::Pixel;
use openpaintr_core::math;

use super::{
    drag::HandleDrag,
    geometry::Affine,
    gradient_tool::snap_if,
    paint::{self, Paint},
    selection::Bounds,
    selection::{Point, Selection},
    shape_paths, stroke_raster,
    tolerance::{FillPattern, StrokeBlend},
};

pub(super) fn trace_path(
    path: &mut GfxPath,
    pts: impl IntoIterator<Item = (f32, f32)>,
    closed: bool,
) {
    let mut iter = pts.into_iter();
    let Some((fx, fy)) = iter.next() else {
        return;
    };
    path.move_f(fx, fy);
    for (x, y) in iter {
        path.line_f(x, y);
    }
    if closed {
        path.close();
    }
}

fn stroke_style(thickness: u32, scale: f32, dash: u32, cap0: u32, cap1: u32) -> DStyle<'static> {
    DStyle {
        width: (f64::from(thickness.max(1)) * f64::from(scale)).max(0.2),
        pat: dash_pattern(dash),
        join: JOIN_ROUND,
        cap0,
        cap1,
        dcap: LCAP_FLAT,
        offset: 0.0,
        miter: 4.0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CurveKind {
    #[default]
    CubicBezier,
    Spline,
}

impl CurveKind {
    pub const ALL: [Self; 2] = [Self::CubicBezier, Self::Spline];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::CubicBezier => "bezier",
            Self::Spline => "spline",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DashPreset {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
    DashDotDot,
}

impl DashPreset {
    pub const ALL: [Self; 5] = [
        Self::Solid,
        Self::Dash,
        Self::Dot,
        Self::DashDot,
        Self::DashDotDot,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Solid => "solid-line",
            Self::Dash => "dashed-line",
            Self::Dot => "dotted-line",
            Self::DashDot => "dash-dot",
            Self::DashDotDot => "dash-dot-dot",
        }
    }

    pub fn code(self) -> u32 {
        match self {
            Self::Solid => DASH_SOLID,
            Self::Dash => DASH_DASH,
            Self::Dot => DASH_DOT,
            Self::DashDot => DASH_DASHDOT,
            Self::DashDotDot => DASH_DASHDOTDOT.min(DASH_COUNT - 1),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineCapStyle {
    Flat,
    #[default]
    Round,
    Square,
    Arrow,
    ArrowFilled,
}

impl LineCapStyle {
    pub const ALL: [Self; 5] = [
        Self::Flat,
        Self::Round,
        Self::Square,
        Self::Arrow,
        Self::ArrowFilled,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Flat => "flat-cap",
            Self::Round => "round-cap",
            Self::Square => "square-cap",
            Self::Arrow => "open-arrow",
            Self::ArrowFilled => "filled-arrow",
        }
    }

    pub fn code(self) -> u32 {
        match self {
            Self::Flat => LCAP_FLAT,
            Self::Round => LCAP_ROUND,
            Self::Square => LCAP_SQUARE,
            Self::Arrow => LCAP_ARROW,
            Self::ArrowFilled => LCAP_ARROW_FILLED,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeFillMode {
    Outline,
    Fill,
    #[default]
    Both,
}

impl ShapeFillMode {
    pub const ALL: [Self; 3] = [Self::Outline, Self::Fill, Self::Both];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Outline => "outline",
            Self::Fill => "fill",
            Self::Both => "outline-fill",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeFamily {
    Basic,
    Polygons,
    Arrows,
    Indicators,
    Symbols,
    Freeform,
}

impl ShapeFamily {
    pub const ALL: [Self; 6] = [
        Self::Basic,
        Self::Polygons,
        Self::Arrows,
        Self::Indicators,
        Self::Symbols,
        Self::Freeform,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Basic => "basic-shapes",
            Self::Polygons => "polygons-stars",
            Self::Arrows => "arrows",
            Self::Indicators => "indicators-pointers",
            Self::Symbols => "symbols-callouts",
            Self::Freeform => "freeform-v3",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeKind {
    #[default]
    Rectangle,
    RoundedRect,
    Ellipse,
    Diamond,
    Trapezoid,
    Parallelogram,
    Triangle,
    RightTriangle,
    Pentagon,
    Hexagon,
    Star4,
    Star5,
    Star6,
    ArrowRight,
    ArrowLeft,
    ArrowUp,
    ArrowDown,
    DoubleArrow,
    Chevron,
    CurvedArrow,
    BentArrow,
    UTurnArrow,
    PointingHand,
    PointerCursor,
    LocationPin,
    Target,
    Heart,
    Lightning,
    Cross,
    Checkmark,
    XMark,
    Prohibition,
    Warning,
    CalloutRect,
    CalloutOval,
    ThoughtCallout,
    Starburst,
    CurlyBrace,
    Freeform,
}

impl ShapeKind {
    pub const ALL: [Self; 39] = [
        Self::Rectangle,
        Self::RoundedRect,
        Self::Ellipse,
        Self::Diamond,
        Self::Trapezoid,
        Self::Parallelogram,
        Self::Triangle,
        Self::RightTriangle,
        Self::Pentagon,
        Self::Hexagon,
        Self::Star4,
        Self::Star5,
        Self::Star6,
        Self::ArrowRight,
        Self::ArrowLeft,
        Self::ArrowUp,
        Self::ArrowDown,
        Self::DoubleArrow,
        Self::Chevron,
        Self::CurvedArrow,
        Self::BentArrow,
        Self::UTurnArrow,
        Self::PointingHand,
        Self::PointerCursor,
        Self::LocationPin,
        Self::Target,
        Self::Heart,
        Self::Lightning,
        Self::Cross,
        Self::Checkmark,
        Self::XMark,
        Self::Prohibition,
        Self::Warning,
        Self::CalloutRect,
        Self::CalloutOval,
        Self::ThoughtCallout,
        Self::Starburst,
        Self::CurlyBrace,
        Self::Freeform,
    ];

    pub fn family(self) -> ShapeFamily {
        match self {
            Self::Rectangle
            | Self::RoundedRect
            | Self::Ellipse
            | Self::Diamond
            | Self::Trapezoid
            | Self::Parallelogram => ShapeFamily::Basic,
            Self::Triangle
            | Self::RightTriangle
            | Self::Pentagon
            | Self::Hexagon
            | Self::Star4
            | Self::Star5
            | Self::Star6 => ShapeFamily::Polygons,
            Self::ArrowRight
            | Self::ArrowLeft
            | Self::ArrowUp
            | Self::ArrowDown
            | Self::DoubleArrow
            | Self::Chevron
            | Self::CurvedArrow
            | Self::BentArrow
            | Self::UTurnArrow => ShapeFamily::Arrows,
            Self::PointingHand | Self::PointerCursor | Self::LocationPin | Self::Target => {
                ShapeFamily::Indicators
            }
            Self::Heart
            | Self::Lightning
            | Self::Cross
            | Self::Checkmark
            | Self::XMark
            | Self::Prohibition
            | Self::Warning
            | Self::CalloutRect
            | Self::CalloutOval
            | Self::ThoughtCallout
            | Self::Starburst
            | Self::CurlyBrace => ShapeFamily::Symbols,
            Self::Freeform => ShapeFamily::Freeform,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Rectangle => "rectangle",
            Self::RoundedRect => "rounded-rectangle",
            Self::Ellipse => "ellipse",
            Self::Diamond => "diamond",
            Self::Trapezoid => "trapezoid",
            Self::Parallelogram => "parallelogram",
            Self::Triangle => "triangle",
            Self::RightTriangle => "right-triangle",
            Self::Pentagon => "pentagon",
            Self::Hexagon => "hexagon",
            Self::Star4 => "star-four",
            Self::Star5 => "star-five",
            Self::Star6 => "star-six",
            Self::ArrowRight => "arrow-right",
            Self::ArrowLeft => "arrow-left",
            Self::ArrowUp => "arrow-up",
            Self::ArrowDown => "arrow-down",
            Self::DoubleArrow => "arrow-double",
            Self::Chevron => "chevron",
            Self::CurvedArrow => "curved-arrow",
            Self::BentArrow => "bent-arrow",
            Self::UTurnArrow => "u-turn-arrow",
            Self::PointingHand => "pointing-hand",
            Self::PointerCursor => "pointer-cursor",
            Self::LocationPin => "location-pin",
            Self::Target => "target",
            Self::Heart => "heart",
            Self::Lightning => "lightning",
            Self::Cross => "cross",
            Self::Checkmark => "check-mark",
            Self::XMark => "x-mark",
            Self::Prohibition => "prohibition",
            Self::Warning => "warning-triangle",
            Self::CalloutRect => "rect-callout",
            Self::CalloutOval => "oval-callout",
            Self::ThoughtCallout => "thought-callout",
            Self::Starburst => "starburst",
            Self::CurlyBrace => "curly-brace",
            Self::Freeform => "freeform",
        }
    }

    /// Flattened contours `(points, closed)` in normalized `[0, 1] x [0, 1]`
    /// coordinates for rendering a preview thumbnail of this shape.
    pub fn preview_polylines(self) -> Vec<(Vec<(f32, f32)>, bool)> {
        shape_paths::preview_polylines(self)
    }
}

/// A value per pixel, such as coverage, inside the bounding box of a path
/// clipped to the canvas, stored row by row.
pub struct CoverageMask<T> {
    columns: Range<u32>,
    rows: Range<u32>,
    data: Vec<T>,
}

impl<T: Copy + Default + PartialEq> CoverageMask<T> {
    /// An empty mask for `path`, whose coordinates are `scale` units per pixel.
    fn around(path: &mut GfxPath, scale: f32, size: Point) -> Self {
        let points = path.pts_mut();
        let range = |values: fn(&(f32, f32)) -> f32, limit: u32| {
            if points.is_empty() {
                return 0..0;
            }
            if points.iter().any(|point| !values(point).is_finite()) {
                return 0..limit;
            }
            let low = points.iter().map(values).fold(f32::INFINITY, f32::min);
            let high = points.iter().map(values).fold(f32::NEG_INFINITY, f32::max);
            // A pixel of margin: antialiasing spills past the outline.
            let clip = |value: f32| value.clamp(0.0, limit as f32) as u32;
            clip((low / scale).floor() - 1.0)..clip((high / scale).ceil() + 2.0)
        };
        let columns = range(|point| point.0, size.0);
        let rows = range(|point| point.1, size.1);
        let area = columns.len() * rows.len();
        Self {
            columns,
            rows,
            data: vec![T::default(); area],
        }
    }

    /// The stored values of row `y`, one for each of `self.columns`.
    fn row_mut(&mut self, y: u32) -> Option<&mut [T]> {
        if !self.rows.contains(&y) {
            return None;
        }
        let width = self.columns.len();
        let start = (y - self.rows.start) as usize * width;
        Some(&mut self.data[start..start + width])
    }

    /// The rectangle the mask covers, `None` if it is empty.
    pub fn bounds(&self) -> Option<Bounds> {
        (!self.data.is_empty()).then(|| {
            (
                (self.columns.start, self.rows.start),
                (self.columns.end - 1, self.rows.end - 1),
            )
        })
    }

    /// Every pixel with a value other than zero, row by row.
    pub fn pixels(&self) -> impl Iterator<Item = (Point, T)> + '_ {
        self.data
            .chunks_exact(self.columns.len().max(1))
            .zip(self.rows.clone())
            .flat_map(move |(row, y)| {
                row.iter()
                    .zip(self.columns.clone())
                    .filter(|(value, _)| **value != T::default())
                    .map(move |(&value, x)| ((x, y), value))
            })
    }

    /// One mask over all of `masks`, merging the values of shared pixels.
    pub fn combined(masks: Vec<Self>, merge: impl Fn(T, T) -> T) -> Self {
        let span = |range: fn(&Self) -> &Range<u32>| {
            let used = masks.iter().filter(|mask| !mask.data.is_empty()).map(range);
            let start = used.clone().map(|range| range.start).min().unwrap_or(0);
            start..used.map(|range| range.end).max().unwrap_or(0)
        };
        let columns = span(|mask| &mask.columns);
        let rows = span(|mask| &mask.rows);
        let mut all = Self {
            data: vec![T::default(); columns.len() * rows.len()],
            columns,
            rows,
        };
        for mask in &masks {
            let offset = (mask.columns.start.saturating_sub(all.columns.start)) as usize;
            let rows = mask.data.chunks_exact(mask.columns.len().max(1));
            for (row, y) in rows.zip(mask.rows.clone()) {
                if let Some(target) = all.row_mut(y) {
                    for (target, &value) in target[offset..].iter_mut().zip(row) {
                        *target = merge(*target, value);
                    }
                }
            }
        }
        all
    }

    /// Averages every `factor` x `factor` block of a finer mask, after
    /// converting each value to coverage.
    pub fn downsample(&self, factor: u32, convert: impl Fn(T) -> u8) -> CoverageMask<u8> {
        let shrink = |range: &Range<u32>| {
            if range.is_empty() {
                0..0
            } else {
                range.start / factor..range.end.div_ceil(factor)
            }
        };
        let columns = shrink(&self.columns);
        let rows = shrink(&self.rows);
        let mut sums = vec![0_u32; columns.len() * rows.len()];
        for ((x, y), value) in self.pixels() {
            let column = (x / factor - columns.start) as usize;
            let row = (y / factor - rows.start) as usize;
            sums[row * columns.len() + column] += u32::from(convert(value));
        }
        let samples = factor * factor;
        CoverageMask {
            data: sums
                .into_iter()
                .map(|sum| ((sum + samples / 2) / samples) as u8)
                .collect(),
            columns,
            rows,
        }
    }

    pub fn map<U>(self, convert: impl Fn(T) -> U) -> CoverageMask<U> {
        CoverageMask {
            columns: self.columns,
            rows: self.rows,
            data: self.data.into_iter().map(convert).collect(),
        }
    }
}

/// The 4 x 4 subsample bits of each pixel covered by a path in 4x coordinates.
pub fn rasterize_path_ssaa(path_4x: &mut GfxPath, rule: u32, size: Point) -> CoverageMask<u16> {
    let mut mask = CoverageMask::around(path_4x, 4.0, size);
    if size.0 == 0 || size.1 == 0 || path_4x.is_empty() {
        return mask;
    }
    let mut ras = Raster::default();
    path_4x.fill_lines(&mut ras);
    ras.fill_rows(
        [0, 0, (size.0 * 4) as i32, (size.1 * 4) as i32],
        rule,
        &mut |sub_y, sub_x, covs| {
            let sy = sub_y as u32;
            let py = sy >> 2;
            let bit_y = (sy & 3) * 4;
            let columns = mask.columns.clone();
            for (i, &cov) in covs.iter().enumerate() {
                if cov < 128 {
                    continue;
                }
                let sx = (sub_x + i as i32) as u32;
                let px = sx >> 2;
                if px < size.0 && py < size.1 {
                    debug_assert!(columns.contains(&px) && mask.rows.contains(&py));
                    let column = px.wrapping_sub(columns.start) as usize;
                    if let Some(slot) = mask.row_mut(py).and_then(|row| row.get_mut(column)) {
                        *slot |= 1u16 << (bit_y + (sx & 3));
                    }
                }
            }
        },
    );
    mask
}

/// The analytical coverage of each pixel covered by a path.
pub fn rasterize_path_analytical(
    path_1x: &mut GfxPath,
    rule: u32,
    size: Point,
) -> CoverageMask<u8> {
    let mut mask = CoverageMask::around(path_1x, 1.0, size);
    if size.0 == 0 || size.1 == 0 || path_1x.is_empty() {
        return mask;
    }
    let mut ras = Raster::default();
    path_1x.fill_lines(&mut ras);
    ras.fill_rows(
        [0, 0, size.0 as i32, size.1 as i32],
        rule,
        &mut |y, x, covs| {
            // The clip keeps spans on the canvas, and each row comes only once.
            let (Ok(y), Ok(x)) = (u32::try_from(y), u32::try_from(x)) else {
                return;
            };
            let columns = mask.columns.clone();
            let end = x + covs.len() as u32;
            debug_assert!(columns.start <= x && end <= columns.end);
            let Some(row) = mask.row_mut(y) else {
                debug_assert!(y >= size.1);
                return;
            };
            let (from, to) = (x.max(columns.start), end.min(columns.end));
            if from < to {
                row[(from - columns.start) as usize..(to - columns.start) as usize]
                    .copy_from_slice(&covs[(from - x) as usize..(to - x) as usize]);
            }
        },
    );
    mask
}

fn rasterize_path(path: &mut GfxPath, rule: u32, size: Point, aa_mode: AaMode) -> CoverageMask<u8> {
    match aa_mode {
        AaMode::Analytical => rasterize_path_analytical(path, rule, size),
        AaMode::Ssaa4x4 => rasterize_path_ssaa(path, rule, size).map(stroke_raster::mask16_to_u8),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCurveParams {
    pub kind: CurveKind,
    pub thickness: u32,
    pub dash: DashPreset,
    pub start_cap: LineCapStyle,
    pub end_cap: LineCapStyle,
    pub blend: StrokeBlend,
}

impl Default for LineCurveParams {
    fn default() -> Self {
        Self {
            kind: CurveKind::CubicBezier,
            thickness: 2,
            dash: DashPreset::Solid,
            start_cap: LineCapStyle::Flat,
            end_cap: LineCapStyle::Round,
            blend: StrokeBlend::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveGrip {
    Point(usize),
    Body,
}

#[derive(Clone)]
pub struct LineCurveSession {
    pub points: [Vec2; 4],
    pub color: Pixel,
    pub params: LineCurveParams,
    pub dragging: Option<HandleDrag<CurveGrip, [Vec2; 4]>>,
}

impl LineCurveSession {
    pub fn new(start: Vec2, end: Vec2, color: Pixel, mut params: LineCurveParams) -> Self {
        params.thickness = params.thickness.max(1);
        let p1 = start + (end - start) / 3.0;
        let p2 = start + (end - start) * (2.0 / 3.0);
        Self {
            points: [start, p1, p2, end],
            color,
            params,
            dragging: None,
        }
    }

    pub fn set_end(&mut self, start: Vec2, end: Vec2, constrain: bool) {
        let end = snap_if(start, end, constrain);
        self.points = [
            start,
            start + (end - start) / 3.0,
            start + (end - start) * (2.0 / 3.0),
            end,
        ];
    }

    pub fn nudge(&mut self, dx: f32, dy: f32) {
        let d = vec2(dx, dy);
        for p in &mut self.points {
            *p += d;
        }
    }

    pub fn render_preview(
        &self,
        base_layer: &[Pixel],
        size: Point,
        selection: Option<&Selection>,
        aa_mode: AaMode,
    ) -> Vec<Pixel> {
        let mut out = base_layer.to_vec();
        let paints = self.paints(size, aa_mode);
        paint::apply(&mut out, paint::whole(size), selection, &paints);
        out
    }

    /// What the line paints on the canvas.
    pub fn paints(&self, size: Point, aa_mode: AaMode) -> Vec<Paint<'_>> {
        let mut path = GfxPath::default();
        let scale = aa_mode.path_scale();
        if scale > 1.0 {
            path.set_tolerance(0.2 / scale);
        }
        let s = |v: Vec2| (v.x, v.y);
        let [p0, p1, p2, p3] = self.points;
        let (ax, ay) = s(p0);
        path.move_f(ax, ay);
        match self.params.kind {
            CurveKind::CubicBezier => {
                path.cubic_f(s(p1), s(p2), s(p3));
            }
            CurveKind::Spline => {
                // Catmull-Rom segments passing cleanly through all 4 control knots.
                let seg = |a: Vec2, b: Vec2, c: Vec2, d: Vec2, out_path: &mut GfxPath| {
                    let c1 = b + (c - a) / 6.0;
                    let c2 = c - (d - b) / 6.0;
                    out_path.cubic_f(s(c1), s(c2), s(c));
                };
                seg(p0, p0, p1, p2, &mut path);
                seg(p0, p1, p2, p3, &mut path);
                seg(p1, p2, p3, p3, &mut path);
            }
        }
        // Stroke in 1x canvas coordinates so arrow caps keep their true size under 4x4 SSAA.
        let style = stroke_style(
            self.params.thickness,
            1.0,
            self.params.dash.code(),
            self.params.start_cap.code(),
            self.params.end_cap.code(),
        );
        dash_stroke(&mut path, &style);
        if scale != 1.0 {
            for pt in path.pts_mut() {
                pt.0 *= scale;
                pt.1 *= scale;
            }
        }
        vec![Paint {
            coverage: rasterize_path(&mut path, RULE_NONZERO, size, aa_mode),
            color: Box::new(|_| self.color),
            blend: self.params.blend,
        }]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeParams {
    pub kind: ShapeKind,
    pub fill_mode: ShapeFillMode,
    pub thickness: u32,
    pub corner_radius: f32,
    pub pattern: FillPattern,
    pub blend: StrokeBlend,
}

impl Default for ShapeParams {
    fn default() -> Self {
        Self {
            kind: ShapeKind::Rectangle,
            fill_mode: ShapeFillMode::Both,
            thickness: 2,
            corner_radius: 8.0,
            pattern: FillPattern::Solid,
            blend: StrokeBlend::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShapeGrip {
    Corner(usize),
    Rotate,
    Body,
}

#[derive(Clone)]
pub struct ShapeSession {
    pub bounds: (Vec2, Vec2),
    pub affine: Affine,
    pub freeform_pts: Vec<Vec2>,
    pub outline_color: Pixel,
    pub fill_color: Pixel,
    pub params: ShapeParams,
    pub dragging: Option<HandleDrag<ShapeGrip, Affine>>,
}

impl ShapeSession {
    pub fn new(
        start: Vec2,
        end: Vec2,
        outline_color: Pixel,
        fill_color: Pixel,
        mut params: ShapeParams,
    ) -> Self {
        params.thickness = params.thickness.max(1);
        let min = vec2(start.x.min(end.x), start.y.min(end.y));
        let max = vec2(start.x.max(end.x), start.y.max(end.y));
        let center = (min + max) * 0.5;
        Self {
            bounds: (min, max),
            affine: Affine::centered_on((f64::from(center.x), f64::from(center.y))),
            freeform_pts: if params.kind == ShapeKind::Freeform {
                vec![start]
            } else {
                Vec::new()
            },
            outline_color,
            fill_color,
            params,
            dragging: None,
        }
    }

    pub fn set_creation_bounds(&mut self, anchor: Vec2, current: Vec2, constrain: bool) {
        if self.params.kind == ShapeKind::Freeform {
            if self.freeform_pts.last().is_none_or(|p| {
                let step = *p - current;
                math::hypot_f32(step.x, step.y) >= 1.5
            }) {
                self.freeform_pts.push(current);
            }
            return;
        }
        let mut end = current;
        if constrain {
            let d = current - anchor;
            let side = d.x.abs().max(d.y.abs());
            end = vec2(
                anchor.x + side * if d.x < 0.0 { -1.0 } else { 1.0 },
                anchor.y + side * if d.y < 0.0 { -1.0 } else { 1.0 },
            );
        }
        let min = vec2(anchor.x.min(end.x), anchor.y.min(end.y));
        let max = vec2(anchor.x.max(end.x), anchor.y.max(end.y));
        self.bounds = (min, max);
        let center = (min + max) * 0.5;
        self.affine.center = (f64::from(center.x), f64::from(center.y));
        self.affine.shift = (0.0, 0.0);
    }

    pub fn nudge(&mut self, dx: f32, dy: f32) {
        if self.params.kind == ShapeKind::Freeform {
            let d = vec2(dx, dy);
            for p in &mut self.freeform_pts {
                *p += d;
            }
        } else {
            self.affine.shift.0 += f64::from(dx);
            self.affine.shift.1 += f64::from(dy);
        }
    }

    pub fn render_preview(
        &self,
        base_layer: &[Pixel],
        size: Point,
        selection: Option<&Selection>,
        aa_mode: AaMode,
    ) -> Vec<Pixel> {
        let mut out = base_layer.to_vec();
        let paints = self.paints(size, aa_mode);
        paint::apply(&mut out, paint::whole(size), selection, &paints);
        out
    }

    /// What the shape paints on the canvas: its fill, then its outline.
    pub fn paints(&self, size: Point, aa_mode: AaMode) -> Vec<Paint<'_>> {
        let mut paints = Vec::new();
        let (min, max) = self.bounds;
        if self.params.kind != ShapeKind::Freeform
            && (max.x - min.x).abs() < 0.5
            && (max.y - min.y).abs() < 0.5
        {
            return paints;
        }
        if self.params.kind == ShapeKind::Freeform && self.freeform_pts.len() < 2 {
            return paints;
        }

        let scale = aa_mode.path_scale();
        let mut fill_path = shape_paths::build_gfx_path(
            self.params.kind,
            self.bounds,
            self.params.corner_radius,
            &self.freeform_pts,
            self.affine,
            scale,
        );
        let do_fill = matches!(
            self.params.fill_mode,
            ShapeFillMode::Fill | ShapeFillMode::Both
        ) && !(self.params.kind == ShapeKind::Freeform
            && self.freeform_pts.len() < 3);
        let do_outline = matches!(
            self.params.fill_mode,
            ShapeFillMode::Outline | ShapeFillMode::Both
        );

        if do_fill {
            let fill = rasterize_path(&mut fill_path, RULE_EVENODD, size, aa_mode);
            let fg = if self.params.fill_mode == ShapeFillMode::Fill {
                self.outline_color
            } else {
                self.fill_color
            };
            let bg = if self.params.fill_mode == ShapeFillMode::Fill {
                self.fill_color
            } else {
                self.outline_color
            };
            paints.push(Paint {
                coverage: fill,
                color: Box::new(move |pt| self.params.pattern.sample(pt.0, pt.1, fg, bg)),
                blend: self.params.blend,
            });
        }
        if do_outline {
            let style = stroke_style(
                self.params.thickness,
                scale,
                DASH_SOLID,
                LCAP_ROUND,
                LCAP_ROUND,
            );
            dash_stroke(&mut fill_path, &style);
            let stroke = rasterize_path(&mut fill_path, RULE_NONZERO, size, aa_mode);
            paints.push(Paint {
                coverage: stroke,
                color: Box::new(|_| self.outline_color),
                blend: self.params.blend,
            });
        }
        paints
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_shapes_rasterize_and_have_valid_preview_polylines() {
        let size = (48, 48);
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        for kind in ShapeKind::ALL {
            let contours = kind.preview_polylines();
            assert!(!contours.is_empty(), "{kind:?} must have preview contours");
            for (pts, _) in &contours {
                assert!(pts.len() >= 2, "{kind:?} contour must have >= 2 points");
                for &(x, y) in pts {
                    assert!(
                        (-0.05..=1.05).contains(&x) && (-0.05..=1.05).contains(&y),
                        "{kind:?} preview point ({x}, {y}) out of normalized bounds"
                    );
                }
            }
            if kind == ShapeKind::Freeform {
                continue;
            }
            let session = ShapeSession::new(
                vec2(4.0, 4.0),
                vec2(44.0, 44.0),
                Pixel([220, 40, 30, 255]),
                Pixel([30, 120, 220, 255]),
                ShapeParams {
                    kind,
                    fill_mode: ShapeFillMode::Both,
                    thickness: 2,
                    corner_radius: 6.0,
                    pattern: FillPattern::Solid,
                    blend: StrokeBlend::Normal,
                },
            );
            for mode in AaMode::ALL {
                let rendered = session.render_preview(&base, size, None, mode);
                assert!(
                    rendered.iter().any(|p| p.0[3] == 255),
                    "{kind:?} in {mode:?} produced no opaque pixels"
                );
                assert!(
                    rendered.iter().any(|p| (1..255).contains(&p.0[3])),
                    "{kind:?} in {mode:?} produced no antialiased edge pixels"
                );
            }
        }
    }

    #[test]
    fn line_and_shape_rasterize_with_aa_partial_alpha() {
        let size = (16, 16);
        let base = vec![Pixel::default(); 256];
        let mut line = LineCurveSession::new(
            vec2(1.0, 1.0),
            vec2(14.0, 13.0),
            Pixel([20, 90, 220, 255]),
            LineCurveParams {
                kind: CurveKind::CubicBezier,
                thickness: 2,
                dash: DashPreset::Dash,
                start_cap: LineCapStyle::Round,
                end_cap: LineCapStyle::ArrowFilled,
                blend: StrokeBlend::Normal,
            },
        );
        line.points[1] = vec2(2.0, 12.0);
        let shape = ShapeSession::new(
            vec2(1.0, 1.0),
            vec2(14.0, 14.0),
            Pixel([255, 0, 0, 255]),
            Pixel([0, 200, 0, 255]),
            ShapeParams {
                kind: ShapeKind::Star5,
                fill_mode: ShapeFillMode::Both,
                thickness: 2,
                corner_radius: 4.0,
                pattern: FillPattern::Checker,
                blend: StrokeBlend::Normal,
            },
        );
        for mode in AaMode::ALL {
            let rendered = line.render_preview(&base, size, None, mode);
            assert!(rendered.iter().any(|p| p.0[3] == 255));
            assert!(rendered.iter().any(|p| (1..255).contains(&p.0[3])));

            let rendered_shape = shape.render_preview(&base, size, None, mode);
            assert!(rendered_shape.iter().any(|p| p.0[3] > 0));
            assert!(rendered_shape.iter().any(|p| (1..255).contains(&p.0[3])));
        }
    }

    #[test]
    fn line_arrow_cap_size_matches_between_analytical_and_ssaa() {
        let size = (48, 32);
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        for thickness in [1, 2] {
            let line = LineCurveSession::new(
                vec2(8.0, 16.0),
                vec2(32.0, 16.0),
                Pixel([255, 0, 0, 255]),
                LineCurveParams {
                    kind: CurveKind::CubicBezier,
                    thickness,
                    dash: DashPreset::Solid,
                    start_cap: LineCapStyle::Flat,
                    end_cap: LineCapStyle::ArrowFilled,
                    blend: StrokeBlend::Normal,
                },
            );
            let span_of = |mode| {
                let pixels = line.render_preview(&base, size, None, mode);
                let mut min_y = size.1;
                let mut max_y = 0;
                for y in 0..size.1 {
                    for x in 0..size.0 {
                        if pixels[(y * size.0 + x) as usize].0[3] > 0 {
                            min_y = min_y.min(y);
                            max_y = max_y.max(y);
                        }
                    }
                }
                (min_y, max_y)
            };
            let (a0, a1) = span_of(AaMode::Analytical);
            let (s0, s1) = span_of(AaMode::Ssaa4x4);
            assert!(
                a0.abs_diff(s0) <= 1 && a1.abs_diff(s1) <= 1,
                "thickness {thickness} spans differ: Analytical=({a0}, {a1}) Ssaa=({s0}, {s1})"
            );
        }
    }
}
