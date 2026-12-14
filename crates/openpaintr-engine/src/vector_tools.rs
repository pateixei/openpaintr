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
    {JOIN_MITER, JOIN_ROUND, RULE_EVENODD, RULE_NONZERO},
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

fn stroke_style(
    thickness: u32,
    scale: f32,
    dash: u32,
    join: u32,
    cap0: u32,
    cap1: u32,
) -> DStyle<'static> {
    DStyle {
        width: (f64::from(thickness.max(1)) * f64::from(scale)).max(0.2),
        pat: dash_pattern(dash),
        join,
        cap0,
        cap1,
        dcap: LCAP_FLAT,
        offset: 0.0,
        miter: 4.0,
    }
}

/// Blends the non-overlapping fill, stroke-over-fill overlap, and stroke-only
/// subpixel weights into a single combined foreground pixel over total weight
/// `f_only + overlap + s_only`, honoring `blend` (`Normal` composites outline
/// over fill in the overlap region; `Overwrite` replaces fill with outline).
fn composite_fill_and_outline_weights(
    fill_px: Pixel,
    outline_px: Pixel,
    f_only: u32,
    overlap: u32,
    s_only: u32,
    blend: StrokeBlend,
) -> Pixel {
    let total = f_only + overlap + s_only;
    if total == 0 {
        return Pixel::default();
    }
    if overlap == 0 && s_only == 0 {
        return fill_px;
    }
    if f_only == 0 && (overlap == 0 || blend == StrokeBlend::Overwrite || outline_px.0[3] == 255) {
        return if outline_px.0[3] == 0 {
            Pixel::default()
        } else {
            outline_px
        };
    }
    let over_px = if overlap > 0 {
        match blend {
            StrokeBlend::Normal => stroke_raster::apply_u8(outline_px, fill_px, 255),
            StrokeBlend::Overwrite => {
                if outline_px.0[3] == 0 {
                    Pixel::default()
                } else {
                    outline_px
                }
            }
        }
    } else {
        Pixel::default()
    };
    let fa = u32::from(fill_px.0[3]);
    let oa = u32::from(over_px.0[3]);
    let sa = u32::from(outline_px.0[3]);
    let sum_a = f_only * fa + overlap * oa + s_only * sa;
    let out_a = ((sum_a + total / 2) / total).min(255) as u8;
    if out_a == 0 {
        return Pixel::default();
    }
    let half = sum_a / 2;
    let mut out = [0_u8; 4];
    for ch in 0..3 {
        let sum_c = f_only * u32::from(fill_px.0[ch]) * fa
            + overlap * u32::from(over_px.0[ch]) * oa
            + s_only * u32::from(outline_px.0[ch]) * sa;
        out[ch] = ((sum_c + half) / sum_a).min(255) as u8;
    }
    out[3] = out_a;
    Pixel(out)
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

    pub fn stroke_join(self) -> u32 {
        match self {
            Self::RoundedRect
            | Self::Ellipse
            | Self::CurvedArrow
            | Self::UTurnArrow
            | Self::PointingHand
            | Self::LocationPin
            | Self::Target
            | Self::Heart
            | Self::Prohibition
            | Self::CalloutOval
            | Self::ThoughtCallout
            | Self::CurlyBrace
            | Self::Freeform => JOIN_ROUND,
            _ => JOIN_MITER,
        }
    }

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
    fn empty() -> Self {
        Self {
            columns: 0..0,
            rows: 0..0,
            data: Vec::new(),
        }
    }

    fn allocated(columns: Range<u32>, rows: Range<u32>) -> Self {
        let Some(area) = columns.len().checked_mul(rows.len()) else {
            return Self::empty();
        };
        if area == 0 {
            return Self::empty();
        }
        match openpaintr_core::try_vec_filled(area, T::default()) {
            Ok(data) => Self {
                columns,
                rows,
                data,
            },
            Err(_) => Self::empty(),
        }
    }

    /// An empty mask for `path`, whose coordinates are `scale` units per pixel.
    fn around(path: &mut GfxPath, scale: f32, size: Point) -> Self {
        if size.0 == 0 || size.1 == 0 {
            return Self::empty();
        }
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
        Self::allocated(columns, rows)
    }

    /// The stored value at `(x, y)`, or `T::default()` outside the mask bounds.
    pub fn get(&self, (x, y): Point) -> T {
        if !self.columns.contains(&x) || !self.rows.contains(&y) {
            return T::default();
        }
        let width = self.columns.len();
        let index = (y - self.rows.start) as usize * width + (x - self.columns.start) as usize;
        self.data[index]
    }

    /// Sets the stored value at `(x, y)` if it lies within the mask bounds.
    fn set(&mut self, (x, y): Point, value: T) {
        if !self.columns.contains(&x) || !self.rows.contains(&y) {
            return;
        }
        let width = self.columns.len();
        let index = (y - self.rows.start) as usize * width + (x - self.columns.start) as usize;
        self.data[index] = value;
    }

    /// Combines two masks without cloning either input into a new mask.
    pub fn union_with<U: Copy + Default + PartialEq>(
        &self,
        other: &Self,
        merge: impl Fn(T, T) -> U,
    ) -> CoverageMask<U> {
        let span =
            |a: &Range<u32>, b: &Range<u32>| match (self.data.is_empty(), other.data.is_empty()) {
                (true, true) => 0..0,
                (false, true) => a.clone(),
                (true, false) => b.clone(),
                (false, false) => a.start.min(b.start)..a.end.max(b.end),
            };
        let columns = span(&self.columns, &other.columns);
        let rows = span(&self.rows, &other.rows);
        let mut out = CoverageMask::<U>::allocated(columns.clone(), rows.clone());
        if out.data.is_empty() {
            return out;
        }
        let width = columns.len();
        for y in rows {
            let row_start = (y - out.rows.start) as usize * width;
            for x in columns.clone() {
                let a = self.get((x, y));
                let b = other.get((x, y));
                if a != T::default() || b != T::default() {
                    out.data[row_start + (x - columns.start) as usize] = merge(a, b);
                }
            }
        }
        out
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
        let mut all = Self::allocated(columns, rows);
        if all.data.is_empty() {
            return all;
        }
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
        let Some(area) = columns.len().checked_mul(rows.len()) else {
            return CoverageMask::empty();
        };
        let Ok(mut sums) = openpaintr_core::try_vec_filled(area, 0_u32) else {
            return CoverageMask::empty();
        };
        for ((x, y), value) in self.pixels() {
            let column = (x / factor - columns.start) as usize;
            let row = (y / factor - rows.start) as usize;
            sums[row * columns.len() + column] += u32::from(convert(value));
        }
        let samples = factor * factor;
        let Ok(mut data) = openpaintr_core::try_vec_with_capacity(area) else {
            return CoverageMask::empty();
        };
        for sum in sums {
            data.push(((sum + samples / 2) / samples) as u8);
        }
        CoverageMask {
            data,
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
    if size.0 == 0 || size.1 == 0 || path_4x.is_empty() || mask.data.is_empty() {
        return mask;
    }
    let mut ras = Raster::default();
    path_4x.fill_lines(&mut ras);
    ras.fill_rows(
        [
            0,
            0,
            size.0.saturating_mul(4).min(i32::MAX as u32) as i32,
            size.1.saturating_mul(4).min(i32::MAX as u32) as i32,
        ],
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
    if size.0 == 0 || size.1 == 0 || path_1x.is_empty() || mask.data.is_empty() {
        return mask;
    }
    let mut ras = Raster::default();
    path_1x.fill_lines(&mut ras);
    ras.fill_rows(
        [
            0,
            0,
            size.0.min(i32::MAX as u32) as i32,
            size.1.min(i32::MAX as u32) as i32,
        ],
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

/// Compact row-indexed (CSR) storage for ambiguous boundary pixels (`0 < f < 255`
/// and `0 < s < 255`), avoiding per-row heap allocations and `HashMap` hashing.
#[derive(Default)]
struct AmbiguousRows {
    y_start: u32,
    y_end: u32,
    max_non_empty_y: u32,
    row_offsets: Vec<u32>,
    xs: Vec<u32>,
    weights: Vec<[u16; 3]>,
}

impl AmbiguousRows {
    fn collect(fill: &CoverageMask<u8>, stroke: &CoverageMask<u8>) -> Self {
        let Some(((_, y_start), (_, y_last))) = stroke.bounds() else {
            return Self::default();
        };
        let y_end = y_last.saturating_add(1);
        let num_rows = (y_end - y_start) as usize;
        let Ok(mut row_offsets) = openpaintr_core::try_vec_filled(num_rows + 1, 0_u32) else {
            return Self::default();
        };
        let mut xs = Vec::new();
        let mut max_non_empty_y = y_start;
        // `stroke.pixels()` yields ascending `y` and ascending `x` within each row,
        // keeping every row slice of `xs` sorted for `partition_point` / `binary_search`.
        for (pt, s) in stroke.pixels() {
            if (1..255).contains(&s) {
                let f = fill.get(pt);
                if (1..255).contains(&f) {
                    if xs.try_reserve(1).is_err() {
                        return Self::default();
                    }
                    xs.push(pt.0);
                    let row_idx = (pt.1 - y_start) as usize;
                    row_offsets[row_idx + 1] += 1;
                    max_non_empty_y = pt.1;
                }
            }
        }
        if xs.is_empty() {
            return Self::default();
        }
        for i in 1..row_offsets.len() {
            row_offsets[i] += row_offsets[i - 1];
        }
        Self {
            y_start,
            y_end,
            max_non_empty_y,
            row_offsets,
            xs,
            weights: Vec::new(),
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.xs.is_empty()
    }

    #[inline]
    fn row_range(&self, py: u32) -> Range<usize> {
        if py < self.y_start || py >= self.y_end {
            return 0..0;
        }
        let idx = (py - self.y_start) as usize;
        self.row_offsets[idx] as usize..self.row_offsets[idx + 1] as usize
    }

    #[inline]
    fn get_weights(&self, (x, y): Point) -> Option<[u16; 3]> {
        if self.weights.is_empty() {
            return None;
        }
        let range = self.row_range(y);
        let pos = self.xs[range.clone()].binary_search(&x).ok()?;
        Some(self.weights[range.start + pos])
    }
}

/// Samples 4x4 analytical subpixel coverages only for the sparse pixels indexed
/// in `rows`.
fn sample_subpixels_4x(
    path_4x: &mut GfxPath,
    rule: u32,
    size: Point,
    rows: &AmbiguousRows,
) -> Option<Vec<[u8; 16]>> {
    if size.0 == 0 || size.1 == 0 || path_4x.is_empty() || rows.is_empty() {
        return None;
    }
    let mut out = openpaintr_core::try_vec_filled(rows.xs.len(), [0_u8; 16]).ok()?;
    let mut ras = Raster::default();
    path_4x.fill_lines(&mut ras);
    let clip_y = rows
        .max_non_empty_y
        .saturating_add(1)
        .min(size.1)
        .saturating_mul(4)
        .min(i32::MAX as u32) as i32;
    ras.fill_rows(
        [
            0,
            0,
            size.0.saturating_mul(4).min(i32::MAX as u32) as i32,
            clip_y,
        ],
        rule,
        &mut |sub_y, sub_x, covs| {
            if covs.is_empty() {
                return;
            }
            let (Ok(sy), Ok(sx0)) = (u32::try_from(sub_y), u32::try_from(sub_x)) else {
                return;
            };
            let py = sy >> 2;
            let range = rows.row_range(py);
            if range.is_empty() {
                return;
            }
            let row_xs = &rows.xs[range.clone()];
            let sx_end = sx0.saturating_add(covs.len() as u32);
            let px_start = sx0 >> 2;
            let px_end = (sx_end - 1) >> 2;
            let sub_row = ((sy & 3) * 4) as usize;
            let start = row_xs.partition_point(|&x| x < px_start);
            for (offset, &px) in row_xs[start..].iter().enumerate() {
                if px > px_end {
                    break;
                }
                let slot = range.start + start + offset;
                let p_sx0 = px << 2;
                let from = p_sx0.max(sx0);
                let to = (p_sx0 + 4).min(sx_end);
                for sx in from..to {
                    out[slot][sub_row + (sx & 3) as usize] = covs[(sx - sx0) as usize];
                }
            }
        },
    );
    Some(out)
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
        if size.0 == 0 || size.1 == 0 {
            return out;
        }
        let paints = self.paints(size, aa_mode);
        paint::apply(&mut out, paint::whole(size), selection, &paints);
        out
    }

    /// What the line paints on the canvas.
    pub fn paints(&self, size: Point, aa_mode: AaMode) -> Vec<Paint<'_>> {
        let mut path = GfxPath::default();
        let scale = aa_mode.path_scale();
        path.set_tolerance(shape_paths::CURVE_TOLERANCE_PX);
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
            JOIN_ROUND,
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
        if size.0 == 0 || size.1 == 0 {
            return out;
        }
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

        let join = self.params.kind.stroke_join();
        if do_fill && do_outline {
            let fg = self.fill_color;
            let bg = self.outline_color;
            let outline = self.outline_color;
            let pattern = self.params.pattern;
            let style = stroke_style(
                self.params.thickness,
                scale,
                DASH_SOLID,
                join,
                LCAP_ROUND,
                LCAP_ROUND,
            );
            let blend = self.params.blend;
            match aa_mode {
                AaMode::Analytical => {
                    let fill = rasterize_path_analytical(&mut fill_path, RULE_EVENODD, size);
                    dash_stroke(&mut fill_path, &style);
                    let stroke = rasterize_path_analytical(&mut fill_path, RULE_NONZERO, size);
                    let mut union = fill.union_with(&stroke, u8::max);

                    // Pixels where both fill and stroke have partial coverage cannot
                    // be partitioned from scalar `(f, s)` alone without alpha holes
                    // or fill bleed. Refine only that sparse boundary set using 4x
                    // analytical subpixels (at 4x, stroke half-width >= 2.0 > sqrt(2),
                    // so per-subpixel `max(f, s)` is geometrically exact).
                    let mut rows = AmbiguousRows::collect(&fill, &stroke);
                    if !rows.is_empty() {
                        let mut path_4x = shape_paths::build_gfx_path(
                            self.params.kind,
                            self.bounds,
                            self.params.corner_radius,
                            &self.freeform_pts,
                            self.affine,
                            4.0,
                        );
                        let style_4x = stroke_style(
                            self.params.thickness,
                            4.0,
                            DASH_SOLID,
                            join,
                            LCAP_ROUND,
                            LCAP_ROUND,
                        );
                        if let Some(fill_subs) =
                            sample_subpixels_4x(&mut path_4x, RULE_EVENODD, size, &rows)
                        {
                            dash_stroke(&mut path_4x, &style_4x);
                            if let Some(stroke_subs) =
                                sample_subpixels_4x(&mut path_4x, RULE_NONZERO, size, &rows)
                                && let Ok(mut weights) =
                                    openpaintr_core::try_vec_filled(rows.xs.len(), [0_u16; 3])
                            {
                                for row_idx in 0..(rows.y_end - rows.y_start) as usize {
                                    let py = rows.y_start + row_idx as u32;
                                    let start = rows.row_offsets[row_idx] as usize;
                                    let end = rows.row_offsets[row_idx + 1] as usize;
                                    for slot in start..end {
                                        let pt = (rows.xs[slot], py);
                                        let mut f_only = 0_u32;
                                        let mut overlap = 0_u32;
                                        let mut s_only = 0_u32;
                                        for k in 0..16 {
                                            let fs = u32::from(fill_subs[slot][k]);
                                            let ss = u32::from(stroke_subs[slot][k]);
                                            f_only += fs.saturating_sub(ss);
                                            overlap += fs.min(ss);
                                            s_only += ss.saturating_sub(fs);
                                        }
                                        let u =
                                            ((f_only + overlap + s_only + 8) / 16).min(255) as u8;
                                        union.set(pt, u);
                                        weights[slot] =
                                            [f_only as u16, overlap as u16, s_only as u16];
                                    }
                                }
                                rows.weights = weights;
                            }
                        }
                    }

                    paints.push(Paint {
                        coverage: union,
                        color: Box::new(move |pt| {
                            let f = fill.get(pt);
                            let s = stroke.get(pt);
                            if f == 0 {
                                outline
                            } else {
                                let fill_px = pattern.sample(pt.0, pt.1, fg, bg);
                                if s == 0 {
                                    fill_px
                                } else {
                                    let (f_only, overlap, s_only) = if (1..255).contains(&f)
                                        && (1..255).contains(&s)
                                        && let Some([fo, ov, so]) = rows.get_weights(pt)
                                    {
                                        (u32::from(fo), u32::from(ov), u32::from(so))
                                    } else {
                                        let f = u32::from(f);
                                        let s = u32::from(s);
                                        (f.saturating_sub(s), f.min(s), s.saturating_sub(f))
                                    };
                                    composite_fill_and_outline_weights(
                                        fill_px, outline, f_only, overlap, s_only, blend,
                                    )
                                }
                            }
                        }),
                        blend,
                    });
                }
                AaMode::Ssaa4x4 => {
                    let fill_bits = rasterize_path_ssaa(&mut fill_path, RULE_EVENODD, size);
                    dash_stroke(&mut fill_path, &style);
                    let stroke_bits = rasterize_path_ssaa(&mut fill_path, RULE_NONZERO, size);
                    let union = fill_bits
                        .union_with(&stroke_bits, |f, s| stroke_raster::mask16_to_u8(f | s));
                    paints.push(Paint {
                        coverage: union,
                        color: Box::new(move |pt| {
                            let fb = fill_bits.get(pt);
                            let sb = stroke_bits.get(pt);
                            if fb == 0 {
                                outline
                            } else {
                                let fill_px = pattern.sample(pt.0, pt.1, fg, bg);
                                if sb == 0 {
                                    fill_px
                                } else {
                                    composite_fill_and_outline_weights(
                                        fill_px,
                                        outline,
                                        (fb & !sb).count_ones(),
                                        (fb & sb).count_ones(),
                                        (sb & !fb).count_ones(),
                                        blend,
                                    )
                                }
                            }
                        }),
                        blend,
                    });
                }
            }
            return paints;
        }

        if do_fill {
            let fill = rasterize_path(&mut fill_path, RULE_EVENODD, size, aa_mode);
            let fg = self.outline_color;
            let bg = self.fill_color;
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
                join,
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
            let mut session = ShapeSession::new(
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
            // Axis-aligned integer mitered rectangles have crisp pixel-aligned
            // edges by design; nudge slightly off-integer so every shape tests
            // partial-alpha antialiasing on its boundary.
            if kind == ShapeKind::Rectangle {
                session.bounds = (vec2(4.25, 4.25), vec2(43.75, 43.75));
            }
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
    fn shape_both_mode_eliminates_fill_bleed_and_preserves_opaque_interior() {
        let size = (64, 64);
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        let outline = Pixel([255, 0, 0, 255]);
        let fill = Pixel([0, 0, 255, 255]);

        // 1. Ellipse with thickness 2 (> sqrt(2) pixel diagonal): no partial-alpha
        // outer pixel can touch the inner blue fill, so B == 0 on every partial pixel.
        let thick_ellipse = ShapeSession::new(
            vec2(8.0, 8.0),
            vec2(56.0, 56.0),
            outline,
            fill,
            ShapeParams {
                kind: ShapeKind::Ellipse,
                fill_mode: ShapeFillMode::Both,
                thickness: 2,
                corner_radius: 0.0,
                pattern: FillPattern::Solid,
                blend: StrokeBlend::Normal,
            },
        );
        for mode in AaMode::ALL {
            let rendered = thick_ellipse.render_preview(&base, size, None, mode);
            let mut checked_outer = 0_usize;
            for px in &rendered {
                if (1..255).contains(&px.0[3]) {
                    checked_outer += 1;
                    assert_eq!(
                        px.0[2], 0,
                        "fill bled outside opaque 2px outline in {mode:?}: {px:?}"
                    );
                }
            }
            assert!(
                checked_outer > 20,
                "expected outer antialiased boundary pixels in {mode:?}"
            );
        }

        // 2. Ellipse with thickness 1: pixels completely inside the union
        // (radius <= 24.5 from center (32, 32)) must stay fully opaque (alpha == 255)
        // with zero alpha holes, while outer pixels beyond the inner stroke edge
        // (closest corner dist >= 23.5) must never bleed blue fill.
        let thin_ellipse = ShapeSession::new(
            vec2(8.0, 8.0),
            vec2(56.0, 56.0),
            outline,
            fill,
            ShapeParams {
                kind: ShapeKind::Ellipse,
                fill_mode: ShapeFillMode::Both,
                thickness: 1,
                corner_radius: 0.0,
                pattern: FillPattern::Solid,
                blend: StrokeBlend::Normal,
            },
        );
        for mode in AaMode::ALL {
            let rendered = thin_ellipse.render_preview(&base, size, None, mode);
            assert_eq!(rendered[(32 * size.0 + 32) as usize], fill);
            // Explicitly pin representative ambiguous pixels completely inside
            // the 24.5px outer stroke radius (e.g. (28, 8) has farthest corner
            // at radius sqrt(4^2 + 24^2) = 24.33 < 24.5).
            for (x, y) in [(28_u32, 8_u32), (8, 28), (35, 8), (55, 28)] {
                let px = rendered[(y * size.0 + x) as usize];
                assert_eq!(
                    px.0[3], 255,
                    "alpha hole at ({x}, {y}) on 1px ellipse in {mode:?}: {px:?}"
                );
            }
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let px = rendered[(y * size.0 + x) as usize];
                    let dx0 = (32.0_f32 - x as f32).abs();
                    let dx1 = (32.0_f32 - (x + 1) as f32).abs();
                    let dy0 = (32.0_f32 - y as f32).abs();
                    let dy1 = (32.0_f32 - (y + 1) as f32).abs();
                    // Farthest corner of pixel [x, x+1] x [y, y+1] from center (32, 32).
                    let max_dx = dx0.max(dx1);
                    let max_dy = dy0.max(dy1);
                    if max_dx * max_dx + max_dy * max_dy <= 24.4 * 24.4 {
                        assert_eq!(
                            px.0[3], 255,
                            "alpha hole at interior pixel ({x}, {y}) on 1px ellipse in {mode:?}: {px:?}"
                        );
                    }
                    // Closest corner of pixel [x, x+1] x [y, y+1] to center (32, 32).
                    let min_dx = if (x..=x + 1).contains(&32) {
                        0.0
                    } else {
                        dx0.min(dx1)
                    };
                    let min_dy = if (y..=y + 1).contains(&32) {
                        0.0
                    } else {
                        dy0.min(dy1)
                    };
                    if min_dx * min_dx + min_dy * min_dy >= 23.55 * 23.55 {
                        assert_eq!(
                            px.0[2], 0,
                            "fill bled into strictly outer pixel ({x}, {y}) in {mode:?}: {px:?}"
                        );
                    }
                }
            }
        }

        // 3. Fractional-coordinate 1px rectangle at x = 10.25: stroke covers
        // [9.75, 10.75] and fill covers [10.25, 30.25], so pixel x = 10 is
        // 100% covered (75% red stroke + 25% blue fill, alpha == 255).
        let frac_rect = ShapeSession::new(
            vec2(10.25, 10.25),
            vec2(30.25, 30.25),
            outline,
            fill,
            ShapeParams {
                kind: ShapeKind::Rectangle,
                fill_mode: ShapeFillMode::Both,
                thickness: 1,
                corner_radius: 0.0,
                pattern: FillPattern::Solid,
                blend: StrokeBlend::Normal,
            },
        );
        for mode in AaMode::ALL {
            let rendered = frac_rect.render_preview(&base, size, None, mode);
            let edge_px = rendered[(20 * size.0 + 10) as usize];
            assert_eq!(
                edge_px.0[3], 255,
                "fractional 1px rect edge pixel (10, 20) had alpha hole in {mode:?}: {edge_px:?}"
            );
            assert!(
                (186..=196).contains(&edge_px.0[0]) && (59..=69).contains(&edge_px.0[2]),
                "expected ~75% red / ~25% blue at (10, 20) in {mode:?}, got {edge_px:?}"
            );
        }
    }

    #[test]
    fn shape_both_overwrite_is_uniform_across_inner_and_outer_stroke_halves() {
        let size = (40, 40);
        let fill = Pixel([0, 0, 255, 255]);
        let base = vec![Pixel([0, 255, 0, 255]); (size.0 * size.1) as usize];

        for outline in [Pixel([255, 0, 0, 128]), Pixel([0, 0, 0, 0])] {
            let session = ShapeSession::new(
                vec2(10.0, 10.0),
                vec2(30.0, 30.0),
                outline,
                fill,
                ShapeParams {
                    kind: ShapeKind::Rectangle,
                    fill_mode: ShapeFillMode::Both,
                    thickness: 4,
                    corner_radius: 0.0,
                    pattern: FillPattern::Solid,
                    blend: StrokeBlend::Overwrite,
                },
            );
            for mode in AaMode::ALL {
                let rendered = session.render_preview(&base, size, None, mode);
                // Top edge stroke covers y in [8, 12): outer half (y=8,9) is stroke-only,
                // inner half (y=10,11) overlaps fill. In Overwrite mode both halves must
                // equal `outline` identically.
                let outer_half = rendered[(8 * size.0 + 20) as usize];
                let inner_half = rendered[(10 * size.0 + 20) as usize];
                assert_eq!(
                    outer_half, outline,
                    "outer stroke half mismatch in {mode:?} for outline {outline:?}"
                );
                assert_eq!(
                    inner_half, outline,
                    "inner stroke half leaked fill in Overwrite mode ({mode:?}) for outline {outline:?}"
                );
                assert_eq!(rendered[(20 * size.0 + 20) as usize], fill);
            }
        }
    }

    #[test]
    fn freeform_centripetal_catmull_rom_avoids_closing_chord_overshoot() {
        // Semicircle sampled densely along the arc (small chords) closed back
        // by a single long chord along y = 60, plus a duplicate consecutive point.
        let mut pts = Vec::new();
        for i in 0..=16 {
            let angle = std::f32::consts::PI * (i as f32 / 16.0);
            let p = vec2(80.0 - 60.0 * angle.cos(), 60.0 - 40.0 * angle.sin());
            pts.push(p);
            if i == 8 {
                pts.push(p); // duplicate point must not divide by zero
            }
        }
        let mut session = ShapeSession::new(
            vec2(20.0, 20.0),
            vec2(140.0, 60.0),
            Pixel([255, 0, 0, 255]),
            Pixel([0, 0, 255, 255]),
            ShapeParams {
                kind: ShapeKind::Freeform,
                fill_mode: ShapeFillMode::Both,
                thickness: 2,
                corner_radius: 0.0,
                pattern: FillPattern::Solid,
                blend: StrokeBlend::Normal,
            },
        );
        session.freeform_pts = pts;
        let size = (160, 120);
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        let rendered = session.render_preview(&base, size, None, AaMode::Analytical);
        // With uniform Catmull-Rom, the long closing chord creates huge overshoot
        // loops extending far below y = 65; centripetal Catmull-Rom stays tightly
        // bounded near the closing chord y = 60 (plus 1px stroke half-width + AA).
        let max_y = rendered
            .iter()
            .enumerate()
            .filter(|(_, px)| px.0[3] > 0)
            .map(|(idx, _)| idx as u32 / size.0)
            .max()
            .expect("freeform must render pixels");
        assert!(
            max_y <= 68,
            "centripetal Catmull-Rom overshot closing chord: max painted y = {max_y}"
        );
    }

    #[test]
    fn mitered_integer_rectangle_has_crisp_square_corners() {
        let size = (32, 32);
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        let outline = Pixel([255, 0, 0, 255]);
        let fill = Pixel([0, 255, 0, 255]);
        let session = ShapeSession::new(
            vec2(6.0, 6.0),
            vec2(26.0, 26.0),
            outline,
            fill,
            ShapeParams {
                kind: ShapeKind::Rectangle,
                fill_mode: ShapeFillMode::Both,
                thickness: 4,
                corner_radius: 0.0,
                pattern: FillPattern::Solid,
                blend: StrokeBlend::Normal,
            },
        );
        let rendered = session.render_preview(&base, size, None, AaMode::Analytical);
        // Outer corners at (4, 4) and (27, 27) are solid opaque outline (square miter).
        assert_eq!(rendered[(4 * size.0 + 4) as usize], outline);
        assert_eq!(rendered[(27 * size.0 + 27) as usize], outline);
        // Immediately outside the mitered corner is completely transparent.
        assert_eq!(rendered[(3 * size.0 + 3) as usize].0[3], 0);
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

    #[test]
    fn zero_dimension_render_preview_returns_empty_without_panicking() {
        let line = LineCurveSession::new(
            vec2(0.0, 0.0),
            vec2(4.0, 4.0),
            Pixel([255, 0, 0, 255]),
            LineCurveParams::default(),
        );
        assert!(
            line.render_preview(&[], (0, 0), None, AaMode::Analytical)
                .is_empty()
        );

        let shape = ShapeSession::new(
            vec2(0.0, 0.0),
            vec2(4.0, 4.0),
            Pixel([255, 0, 0, 255]),
            Pixel([0, 0, 255, 255]),
            ShapeParams::default(),
        );
        assert!(
            shape
                .render_preview(&[], (0, 0), None, AaMode::Analytical)
                .is_empty()
        );
    }

    #[test]
    fn coverage_mask_handles_off_canvas_and_overflow_bounds_without_panicking() {
        let mut off_canvas = GfxPath::default();
        off_canvas.move_f(500.0, 500.0);
        off_canvas.line_f(520.0, 500.0);
        off_canvas.line_f(520.0, 520.0);
        off_canvas.close();
        assert!(
            rasterize_path_analytical(&mut off_canvas, RULE_NONZERO, (16, 16))
                .bounds()
                .is_none()
        );
        assert!(
            rasterize_path_ssaa(&mut off_canvas, RULE_NONZERO, (16, 16))
                .bounds()
                .is_none()
        );

        let overflow = CoverageMask::<u8>::allocated(0..u32::MAX, 0..u32::MAX);
        assert!(overflow.bounds().is_none());
        assert!(overflow.downsample(2, |v| v).bounds().is_none());
    }
}
