//! Halftone: document-anchored CMYK halftone screening fitted to the Paint.NET
//! 5.2 Halftone dialog.
//!
//! The screen is anchored to document coordinates: its origin is the document's
//! centre, its cells are `cell size` wide, and its axes are rotated by the
//! effect's angle plus the base angle of each plate (Cyan 15°, Magenta 75°,
//! Yellow 0°, Black 45°). Every tile therefore screens the same document
//! region, so no tile boundary shows.
//!
//! The source is composited over white paper in linear light, split into CMYK
//! (or into a single black plate in Monochrome mode) with the black generation
//! parameter, screened with a rotated N-rooks supersampling pattern at the
//! Quality setting, optionally blurred by Softness, and re-composited under the
//! original pixel's alpha.

use std::sync::Mutex;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};

/// Entries per side of each inverse-area table.
const TABLE_STEPS: usize = 1024;

/// Midpoint steps of the diamond pattern's area integral.
const COS_MIDPOINTS: usize = 64;

/// Bisection steps that invert a cell-area function.
const BISECTIONS: u32 = 48;

/// The luminance weights of the Monochrome plate.
const LUMA_R: f64 = 0.2126;
const LUMA_G: f64 = 0.7152;
const LUMA_B: f64 = 0.0722;

/// The largest circle radius that still fits the cell square.
const CIRCLE_MAX: f64 = core::f64::consts::FRAC_1_SQRT_2;

/// The axis ratio of the elliptical pattern, whose unclipped area stays
/// `PI * r^2` whatever the ratio.
const ELLIPSE_RATIO: f64 = 1.25;
/// The long axis of the elliptical pattern, `sqrt(ELLIPSE_RATIO)`.
fn ellipse_axis() -> f64 {
    math::sqrt(ELLIPSE_RATIO)
}

/// The screen patterns, in the order of the `pattern` parameter.
const PATTERN_COUNT: usize = 6;

/// The index of the black plate in [`screen_plates`].
const BLACK_PLATE: usize = 3;

#[derive(Default)]
pub struct Halftone;

/// The effect's parameters, clamped and derived once per tile.
#[derive(Clone, Copy)]
struct Settings {
    /// The screen pattern index, `0..PATTERN_COUNT`.
    pattern: usize,
    monochrome: bool,
    cell_size: f64,
    angle: f64,
    /// Black generation as a fraction of the pixel's ink.
    black_generation: f64,
    quality: usize,
    /// Softness's Gaussian sigma; `0.0` when Softness is `0`.
    sigma: f64,
    /// The half-width of the separable Gaussian kernel.
    blur_radius: i32,
}

/// The `cell_size` parameter in document pixels, clamped to `[2.0, 200.0]`.
fn cell_size(params: &Params) -> f64 {
    let raw = params.f32_or("cell_size", 8.0);
    if raw.is_finite() {
        f64::from(raw.clamp(2.0, 200.0))
    } else {
        8.0
    }
}

/// The `angle` parameter in degrees, clamped to `[-180.0, 180.0]`.
fn angle(params: &Params) -> f64 {
    let raw = params.f32_or("angle", 0.0);
    if raw.is_finite() {
        f64::from(raw.clamp(-180.0, 180.0))
    } else {
        0.0
    }
}

/// Reads every parameter with its clamp and derives Softness's sigma and the
/// Gaussian kernel's half-width.
fn settings(params: &Params) -> Settings {
    let cell = cell_size(params);
    let softness = params.i32_or("softness", 0).clamp(0, 100);
    let sigma = if softness > 0 {
        math::pow((softness as f64) / 100.0, 0.84) * (cell / 8.0) * 0.98
    } else {
        0.0
    };
    let blur_radius = if softness > 0 {
        (math::ceil(4.0 * sigma) as i32).max(1)
    } else {
        0
    };
    Settings {
        pattern: params.choice_or("pattern", 0).min(PATTERN_COUNT as u32 - 1) as usize,
        monochrome: params.bool_or("monochrome", false),
        cell_size: cell,
        angle: angle(params),
        black_generation: f64::from(params.i32_or("black_generation", 75).clamp(0, 100)) / 100.0,
        quality: params.i32_or("quality", 2).clamp(1, 8) as usize,
        sigma,
        blur_radius,
    }
}

/// The base screen angle in degrees of each plate.
fn plate_angle(plate: usize) -> f64 {
    match plate {
        0 => 15.0,
        1 => 75.0,
        2 => 0.0,
        _ => 45.0,
    }
}

/// One screened plate: its index and the rotation of its screen.
struct Plate {
    index: usize,
    cosine: f64,
    sine: f64,
}

/// The screened plates: the black plate alone in Monochrome mode, CMYK
/// otherwise, each rotated by the effect's angle and its own base angle.
fn screen_plates(angle: f64, monochrome: bool) -> Vec<Plate> {
    let indices: &[usize] = if monochrome {
        &[BLACK_PLATE]
    } else {
        &[0, 1, 2, BLACK_PLATE]
    };
    indices
        .iter()
        .map(|&index| {
            let rotation = -(plate_angle(index) + angle).to_radians();
            Plate {
                index,
                cosine: math::cos(rotation),
                sine: math::sin(rotation),
            }
        })
        .collect()
}

/// The ink of one plate at a linear-light pixel composited over white paper.
/// In Monochrome mode the black plate carries the pixel's whole luminance.
fn plate_ink(plate: usize, r: f64, g: f64, b: f64, black_generation: f64, monochrome: bool) -> f64 {
    if monochrome {
        let ink = 1.0 - (LUMA_R * r + LUMA_G * g + LUMA_B * b);
        return ink.clamp(0.0, 1.0);
    }
    let k = (1.0 - r.max(g).max(b)) * black_generation;
    let denominator = 1.0 - k;
    if denominator <= 1e-9 {
        return if plate == BLACK_PLATE { 1.0 } else { 0.0 };
    }
    let ink = match plate {
        0 => (1.0 - r - k) / denominator,
        1 => (1.0 - g - k) / denominator,
        2 => (1.0 - b - k) / denominator,
        _ => k,
    };
    ink.clamp(0.0, 1.0)
}

/// The area inside the cell square `[-0.5, 0.5]^2` covered by a circle of
/// radius `r` centred on the cell's centre.
fn circle_unit_sq_area(r: f64) -> f64 {
    if r <= 0.5 {
        core::f64::consts::PI * r * r
    } else if r >= CIRCLE_MAX {
        1.0
    } else {
        core::f64::consts::PI * r * r
            - 4.0 * (r * r * math::acos(0.5 / r) - 0.5 * math::sqrt(r * r - 0.25))
    }
}

/// The area inside the cell square `[-0.5, 0.5]^2` covered by the ellipse of
/// semi-axes `rx` and `ry`.
fn ellipse_unit_sq_area(rx: f64, ry: f64) -> f64 {
    if rx <= 0.0 || ry <= 0.0 {
        return 0.0;
    }
    let x_max = rx.min(0.5);
    let x_flat = if ry <= 0.5 {
        0.0
    } else {
        x_max.min(rx * math::sqrt((1.0 - (0.5 / ry) * (0.5 / ry)).max(0.0)))
    };
    let mut quarter = 0.5 * x_flat;
    if x_max > x_flat {
        let u1 = (x_flat / rx).min(1.0);
        let u2 = (x_max / rx).min(1.0);
        let arc = (math::asin(u2) + u2 * math::sqrt((1.0 - u2 * u2).max(0.0)))
            - (math::asin(u1) + u1 * math::sqrt((1.0 - u1 * u1).max(0.0)));
        quarter += 0.5 * rx * ry * arc;
    }
    4.0 * quarter
}

/// The cell coverage of the diamond screen at threshold `t` in `0.0..=0.5`, by
/// midpoint integration of the cell's cosine average.
fn cos_avg_area(t: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if t > 0.5 {
        return 1.0 - cos_avg_area(1.0 - t);
    }
    let c = 2.0 - 4.0 * t;
    let u_max = math::acos((c - 1.0).clamp(-1.0, 1.0)) / core::f64::consts::TAU;
    let step = u_max / COS_MIDPOINTS as f64;
    let mut sum = 0.0;
    for index in 0..COS_MIDPOINTS {
        let u = (index as f64 + 0.5) * step;
        sum += math::acos((c - math::cos(core::f64::consts::TAU * u)).clamp(-1.0, 1.0));
    }
    2.0 * sum * step / core::f64::consts::PI
}

/// The `x` in `lo..=hi` whose `area` is `target`, by bisection.
fn bisect(area: impl Fn(f64) -> f64, target: f64, lo: f64, hi: f64) -> f64 {
    let mut low = lo;
    let mut high = hi;
    for _ in 0..BISECTIONS {
        let mid = 0.5 * (low + high);
        if area(mid) < target {
            low = mid;
        } else {
            high = mid;
        }
    }
    0.5 * (low + high)
}

/// The circle radius whose circular cell coverage is `ink`.
fn inv_circle_area(ink: f64) -> f64 {
    if ink <= 0.0 {
        return 0.0;
    }
    if ink >= 1.0 {
        return CIRCLE_MAX;
    }
    if ink <= core::f64::consts::PI * 0.25 {
        return math::sqrt(ink / core::f64::consts::PI);
    }
    bisect(circle_unit_sq_area, ink, 0.5, CIRCLE_MAX)
}

/// The threshold whose diamond cell coverage is `ink`.
fn inv_cos_avg_area(ink: f64) -> f64 {
    if ink <= 0.0 {
        return 0.0;
    }
    if ink >= 1.0 {
        return 1.0;
    }
    if ink > 0.5 {
        return 1.0 - inv_cos_avg_area(1.0 - ink);
    }
    bisect(cos_avg_area, ink, 0.0, 0.5)
}

/// The radius whose elliptical cell coverage is `ink`.
fn inv_ellipse_area(ink: f64) -> f64 {
    if ink <= 0.0 {
        return 0.0;
    }
    if ink >= 1.0 {
        return 1.0;
    }
    bisect(
        |r| ellipse_unit_sq_area(r * ellipse_axis(), r / ellipse_axis()),
        ink,
        0.0,
        1.0,
    )
}

/// The screen patterns' inverse tables, [`TABLE_STEPS`] entries each over the
/// ink levels `0.0..=1.0`, so a render never inverts an area per pixel.
#[derive(Clone)]
struct Screen {
    circle: Vec<f64>,
    cos_avg: Vec<f64>,
    ellipse: Vec<f64>,
}

/// The tables of the render in progress. Hosts keep one worker per tile, so a
/// render builds each table once per worker instead of once per tile; they are
/// a pure function of their own constants, so caching cannot change the output.
static SCREEN: Mutex<Option<Screen>> = Mutex::new(None);

/// The inverse-area tables of every screen pattern, built once per worker.
fn screen() -> Screen {
    let mut cache = SCREEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(cached) = cache.as_ref() {
        return cached.clone();
    }
    let built = Screen::new();
    *cache = Some(built.clone());
    built
}

impl Screen {
    fn new() -> Self {
        let steps = TABLE_STEPS as f64;
        Self {
            circle: (0..=TABLE_STEPS)
                .map(|index| inv_circle_area(index as f64 / steps))
                .collect(),
            cos_avg: cos_avg_table(),
            ellipse: (0..=TABLE_STEPS)
                .map(|index| inv_ellipse_area(index as f64 / steps))
                .collect(),
        }
    }

    fn circle_radius(&self, ink: f64) -> f64 {
        let clamped = ink.clamp(0.0, 1.0);
        if clamped > 0.90 {
            return inv_circle_area(clamped);
        }
        interp_table(&self.circle, clamped)
    }

    fn cos_avg_threshold(&self, ink: f64) -> f64 {
        interp_table(&self.cos_avg, ink.clamp(0.0, 1.0))
    }

    fn ellipse_radius(&self, ink: f64) -> f64 {
        let clamped = ink.clamp(0.0, 1.0);
        if clamped > 0.90 {
            return inv_ellipse_area(clamped);
        }
        interp_table(&self.ellipse, clamped)
    }
}

/// Linearly interpolates an entry from a `0..=TABLE_STEPS` table.
fn interp_table(table: &[f64], ink: f64) -> f64 {
    let pos = ink * TABLE_STEPS as f64;
    let lo = (math::floor(pos) as usize).min(TABLE_STEPS);
    let hi = (lo + 1).min(TABLE_STEPS);
    let frac = pos - lo as f64;
    table[lo] + (table[hi] - table[lo]) * frac
}

/// Builds the diamond pattern's inverse table from anchors of the strictly
/// increasing [`inv_cos_avg_area`], interpolated in between, so a render never
/// bisects per pixel.
fn cos_avg_table() -> Vec<f64> {
    let stride = (TABLE_STEPS / 32).max(1);
    let steps = TABLE_STEPS as f64;
    let mut anchors: Vec<(usize, f64)> = Vec::new();
    let mut position = 0_usize;
    while position <= TABLE_STEPS {
        anchors.push((position, inv_cos_avg_area(position as f64 / steps)));
        position += stride;
    }
    if anchors.last().is_none_or(|(last, _)| *last < TABLE_STEPS) {
        anchors.push((TABLE_STEPS, inv_cos_avg_area(1.0)));
    }
    let mut table = vec![0.0_f64; TABLE_STEPS + 1];
    for anchor in 1..anchors.len() {
        let (from, low) = anchors[anchor - 1];
        let (to, high) = anchors[anchor];
        let span = (to - from) as f64;
        for (offset, slot) in table[from..=to].iter_mut().enumerate() {
            *slot = if span > 0.0 {
                low + (high - low) * (offset as f64 / span)
            } else {
                low
            };
        }
    }
    table
}

/// Whether the cell at fractional screen position `(fu, fv)` carries ink at the
/// cell's ink level `ink`, for one of the six patterns.
fn is_ink(pattern: usize, fu: f64, fv: f64, ink: f64, screen: &Screen) -> bool {
    match pattern.min(PATTERN_COUNT - 1) {
        0 => math::hypot(fu, fv) < screen.circle_radius(ink),
        1 => {
            0.5 - 0.25
                * (math::cos(core::f64::consts::TAU * fu) + math::cos(core::f64::consts::TAU * fv))
                < screen.cos_avg_threshold(ink)
        }
        2 => {
            math::sqrt((fu / ellipse_axis()).powi(2) + (fv * ellipse_axis()).powi(2))
                < screen.ellipse_radius(ink)
        }
        3 => fu.abs().max(fv.abs()) < 0.5 * math::sqrt(ink),
        4 => fu.abs().min(fv.abs()) < 0.5 * (1.0 - math::sqrt((1.0 - ink).max(0.0))),
        _ => fv.abs() < 0.5 * ink,
    }
}

/// The 256-entry IEC 61966-2-1 sRGB-to-linear lookup table.
fn srgb_to_linear_table() -> [f64; 256] {
    let mut table = [0.0_f64; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let c = index as f64 / 255.0;
        *slot = if c <= 0.04045 {
            c / 12.92
        } else {
            math::pow((c + 0.055) / 1.055, 2.4)
        };
    }
    table
}

/// Converts a linear-light channel value in `0.0..=1.0` back to an sRGB byte.
fn linear_to_srgb_u8(linear: f64) -> u8 {
    let value = linear.clamp(0.0, 1.0);
    let encoded = if value <= 0.0031308 {
        12.92 * value
    } else {
        1.055 * math::pow(value, 1.0 / 2.4) - 0.055
    };
    math::round((encoded * 255.0).clamp(0.0, 255.0)) as u8
}

/// One document pixel as linear light composited over white paper, with its
/// original alpha byte.
#[derive(Clone, Copy)]
struct Pixel {
    rgb: [f64; 3],
    alpha: u8,
}

/// The pixels one tile reads. Coordinates outside the fetched rectangle clamp
/// to its edge, so a tile's borders replicate the document's edge pixels.
struct SourcePixels {
    x0: i64,
    y0: i64,
    width: usize,
    height: usize,
    doc_width: u32,
    doc_height: u32,
    pixels: Vec<Pixel>,
}

impl SourcePixels {
    fn new(src: &TileView, rect: &SourceRect, doc: (u32, u32)) -> Self {
        let (doc_width, doc_height) = doc;
        let lut = srgb_to_linear_table();
        let width = usize::try_from(rect.width).unwrap_or(0);
        let height = usize::try_from(rect.height).unwrap_or(0);
        let mut pixels = vec![
            Pixel {
                rgb: [0.0; 3],
                alpha: 0,
            };
            width * height
        ];
        for row in 0..height {
            for column in 0..width {
                let x = i64::from(rect.x) + column as i64;
                let y = i64::from(rect.y) + row as i64;
                let [r, g, b, a] = src
                    .source(
                        i32::try_from(x).unwrap_or(i32::MIN),
                        i32::try_from(y).unwrap_or(i32::MIN),
                    )
                    .or_else(|| tile_pixel(src, x, y))
                    .unwrap_or([0, 0, 0, 0]);
                let alpha = (a as f64) / 255.0;
                pixels[row * width + column] = Pixel {
                    rgb: [
                        lut[usize::from(r)] * alpha + (1.0 - alpha),
                        lut[usize::from(g)] * alpha + (1.0 - alpha),
                        lut[usize::from(b)] * alpha + (1.0 - alpha),
                    ],
                    alpha: a,
                };
            }
        }
        Self {
            x0: i64::from(rect.x),
            y0: i64::from(rect.y),
            width,
            height,
            doc_width,
            doc_height,
            pixels,
        }
    }

    /// The pixel at document coordinates `(x, y)`, clamped to the document and
    /// to the fetched rectangle.
    fn pixel(&self, x: i64, y: i64) -> Pixel {
        if self.width == 0 || self.height == 0 {
            return Pixel {
                rgb: [1.0; 3],
                alpha: 0,
            };
        }
        let last_column = (self.width - 1) as i64;
        let last_row = (self.height - 1) as i64;
        let clamped_x = x.clamp(0, i64::from(self.doc_width.saturating_sub(1)));
        let clamped_y = y.clamp(0, i64::from(self.doc_height.saturating_sub(1)));
        let column = (clamped_x - self.x0).clamp(0, last_column).max(0) as usize;
        let row = (clamped_y - self.y0).clamp(0, last_row).max(0) as usize;
        self.pixels[row * self.width + column]
    }
}

/// The tile's own expanded input pixel at document coordinates `(x, y)`, used
/// when a declared source rectangle leaves a gap.
fn tile_pixel(src: &TileView, x: i64, y: i64) -> Option<[u8; 4]> {
    let column = x - i64::from(src.origin_x());
    let row = y - i64::from(src.origin_y());
    let halo = i64::from(src.halo());
    if column < -halo
        || column >= i64::from(src.width()) + halo
        || row < -halo
        || row >= i64::from(src.height()) + halo
    {
        return None;
    }
    Some(src.rgba8(column as i32, row as i32))
}

/// The rotated N-rooks offsets of a `quality * quality` supersampling screen.
fn rooks_offsets(quality: usize) -> Vec<(f64, f64)> {
    let side = quality as f64;
    let mut offsets = Vec::with_capacity(quality * quality);
    for row in 0..quality {
        for column in 0..quality {
            let dx = (column as f64 + ((quality - 1 - row) as f64 + 0.5) / side) / side;
            let dy = (row as f64 + (column as f64 + 0.5) / side) / side;
            offsets.push((dx, dy));
        }
    }
    offsets
}

/// The separable Gaussian weights of half-width `radius` and sigma `sigma`,
/// normalised to sum to 1.
fn gaussian_kernel(sigma: f64, radius: i32) -> Vec<f64> {
    let count = 2 * usize::try_from(radius).unwrap_or(0) + 1;
    let half = i64::from(radius);
    let mut weights = vec![0.0_f64; count];
    let mut total = 0.0_f64;
    for (index, weight) in weights.iter_mut().enumerate() {
        let offset = (index as i64 - half) as f64;
        let value = math::exp(-0.5 * math::pow(offset / sigma, 2.0));
        *weight = value;
        total += value;
    }
    for weight in &mut weights {
        *weight /= total;
    }
    weights
}

/// Blurs `values` separably with `kernel`, replicating at the buffer's edges.
fn gaussian_blur(values: &[f64], width: usize, height: usize, kernel: &[f64]) -> Vec<f64> {
    let radius = (kernel.len() as i64) / 2;
    let last_column = width as i64 - 1;
    let last_row = height as i64 - 1;
    let mut swept = vec![0.0_f64; width * height];
    for row in 0..height {
        for column in 0..width {
            let mut sum = 0.0_f64;
            for (index, &weight) in kernel.iter().enumerate() {
                let offset = index as i64 - radius;
                let x = (column as i64 + offset).clamp(0, last_column.max(0));
                sum += weight * values[row * width + x as usize];
            }
            swept[row * width + column] = sum;
        }
    }
    let mut blurred = vec![0.0_f64; width * height];
    for row in 0..height {
        for column in 0..width {
            let mut sum = 0.0_f64;
            for (index, &weight) in kernel.iter().enumerate() {
                let offset = index as i64 - radius;
                let y = (row as i64 + offset).clamp(0, last_row.max(0));
                sum += weight * swept[y as usize * width + column];
            }
            blurred[row * width + column] = sum;
        }
    }
    blurred
}

/// One output tile's working area, padded by the Softness blur on every side.
struct TileArea {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
    width: usize,
    height: usize,
    blur: usize,
}

impl TileArea {
    fn new(origin_x: u32, origin_y: u32, width: u32, height: u32, blur: i32) -> Self {
        let blur = usize::try_from(blur.max(0)).unwrap_or(0);
        let padding = blur as i64;
        Self {
            left: i64::from(origin_x) - padding,
            top: i64::from(origin_y) - padding,
            right: i64::from(origin_x) + width as i64 - 1 + padding,
            bottom: i64::from(origin_y) + height as i64 - 1 + padding,
            width: usize::try_from(width).unwrap_or(0),
            height: usize::try_from(height).unwrap_or(0),
            blur,
        }
    }

    fn padded_width(&self) -> usize {
        self.width + 2 * self.blur
    }

    fn padded_height(&self) -> usize {
        self.height + 2 * self.blur
    }

    /// The padded buffer index of padded column `column`, row `row`.
    fn index(&self, column: usize, row: usize) -> usize {
        row * self.padded_width() + column
    }
}

/// The document pixels the tile's rotated screen and blur reach into.
fn source_margin(settings: &Settings) -> i64 {
    let cell = math::ceil(settings.cell_size * 1.65) as i64;
    let blur = i64::from(settings.blur_radius.max(0));
    cell + blur + 4
}

/// The document rectangle a tile reads, clamped to the document.
fn source_rect(ctx: &OperationContext, settings: &Settings, area: &TileArea) -> SourceRect {
    let reach = source_margin(settings);
    let doc_width = i64::from(ctx.doc_width);
    let doc_height = i64::from(ctx.doc_height);
    let left = (area.left - reach).clamp(0, doc_width);
    let right = (area.right + reach).clamp(left, doc_width);
    let top = (area.top - reach).clamp(0, doc_height);
    let bottom = (area.bottom + reach).clamp(top, doc_height);
    SourceRect::new(
        i32::try_from(left).unwrap_or(0),
        i32::try_from(top).unwrap_or(0),
        u32::try_from(right - left).unwrap_or(0),
        u32::try_from(bottom - top).unwrap_or(0),
    )
}

/// Screens one plate over the tile's padded working area.
fn screen_plate(
    plate: &Plate,
    settings: &Settings,
    source: &SourcePixels,
    area: &TileArea,
    tables: &Screen,
) -> Vec<f64> {
    let offsets = rooks_offsets(settings.quality);
    let samples = offsets.len() as f64;
    let origin_x = f64::from(source.doc_width) * 0.5;
    let origin_y = f64::from(source.doc_height) * 0.5;
    let axis = ellipse_axis();
    let ellipse_max = math::hypot(0.5 / axis, 0.5 * axis);
    let mut values = vec![0.0_f64; area.padded_width() * area.padded_height()];
    for row in 0..area.padded_height() {
        let y = area.top + row as i64;
        for column in 0..area.padded_width() {
            let x = area.left + column as i64;
            let mut hits = 0_usize;
            for &(dx, dy) in &offsets {
                let rx = x as f64 + dx - origin_x;
                let ry = y as f64 + dy - origin_y;
                let u = (rx * plate.cosine + ry * plate.sine) / settings.cell_size;
                let v = (-rx * plate.sine + ry * plate.cosine) / settings.cell_size;
                let cu0 = math::round(u);
                let cv0 = math::round(v);
                if settings.pattern == 0 || settings.pattern == 2 {
                    let du = if u - cu0 >= 0.0 { 1.0 } else { -1.0 };
                    let dv = if v - cv0 >= 0.0 { 1.0 } else { -1.0 };
                    let mut hit = false;
                    for cu in [cu0, cu0 + du] {
                        for cv in [cv0, cv0 + dv] {
                            let fu = u - cu;
                            let fv = v - cv;
                            if settings.pattern == 0 && math::hypot(fu, fv) >= CIRCLE_MAX {
                                continue;
                            }
                            if settings.pattern == 2
                                && math::sqrt((fu / axis).powi(2) + (fv * axis).powi(2))
                                    >= ellipse_max
                            {
                                continue;
                            }
                            let cx = origin_x
                                + (cu * plate.cosine - cv * plate.sine) * settings.cell_size;
                            let cy = origin_y
                                + (cu * plate.sine + cv * plate.cosine) * settings.cell_size;
                            let sampled =
                                source.pixel(math::floor(cx) as i64, math::floor(cy) as i64);
                            let [r, g, b] = sampled.rgb;
                            let ink = plate_ink(
                                plate.index,
                                r,
                                g,
                                b,
                                settings.black_generation,
                                settings.monochrome,
                            );
                            if is_ink(settings.pattern, fu, fv, ink, tables) {
                                hit = true;
                                break;
                            }
                        }
                        if hit {
                            break;
                        }
                    }
                    if hit {
                        hits += 1;
                    }
                } else {
                    let fu = u - cu0;
                    let fv = v - cv0;
                    let cx =
                        origin_x + (cu0 * plate.cosine - cv0 * plate.sine) * settings.cell_size;
                    let cy =
                        origin_y + (cu0 * plate.sine + cv0 * plate.cosine) * settings.cell_size;
                    let sampled = source.pixel(math::floor(cx) as i64, math::floor(cy) as i64);
                    let [r, g, b] = sampled.rgb;
                    let ink = plate_ink(
                        plate.index,
                        r,
                        g,
                        b,
                        settings.black_generation,
                        settings.monochrome,
                    );
                    if is_ink(settings.pattern, fu, fv, ink, tables) {
                        hits += 1;
                    }
                }
            }
            values[area.index(column, row)] = hits as f64 / samples;
        }
    }
    values
}

/// Screens every plate of the tile's working area, blurred when Softness is on.
fn plate_values(settings: &Settings, source: &SourcePixels, area: &TileArea) -> Vec<Vec<f64>> {
    let tables = screen();
    let mut plates: Vec<Vec<f64>> = Vec::new();
    for plate in screen_plates(settings.angle, settings.monochrome) {
        plates.push(screen_plate(&plate, settings, source, area, &tables));
    }
    if settings.blur_radius > 0 {
        let kernel = gaussian_kernel(settings.sigma, settings.blur_radius);
        for values in &mut plates {
            *values = gaussian_blur(values, area.padded_width(), area.padded_height(), &kernel);
        }
    }
    plates
}

/// Recombines the screened plates under each pixel's original alpha.
fn write_output(
    settings: &Settings,
    source: &SourcePixels,
    area: &TileArea,
    plates: &[Vec<f64>],
    dst: &mut TileMut,
) {
    let black_plate = if settings.monochrome { 0 } else { BLACK_PLATE };
    for row in 0..area.height {
        for column in 0..area.width {
            let index = area.index(column + area.blur, row + area.blur);
            let under = 1.0 - plate_channel(plates, black_plate, index);
            let paper = if settings.monochrome {
                [under, under, under]
            } else {
                let cyan = plate_channel(plates, 0, index);
                let magenta = plate_channel(plates, 1, index);
                let yellow = plate_channel(plates, 2, index);
                [
                    (1.0 - cyan) * under,
                    (1.0 - magenta) * under,
                    (1.0 - yellow) * under,
                ]
            };
            let pixel = source.pixel(
                area.left + area.blur as i64 + column as i64,
                area.top + area.blur as i64 + row as i64,
            );
            if pixel.alpha == 0 {
                dst.set_rgba8(
                    u32::try_from(column).unwrap_or(0),
                    u32::try_from(row).unwrap_or(0),
                    [0, 0, 0, 0],
                );
                continue;
            }
            let alpha = f64::from(pixel.alpha) / 255.0;
            dst.set_rgba8(
                u32::try_from(column).unwrap_or(0),
                u32::try_from(row).unwrap_or(0),
                [
                    linear_to_srgb_u8((paper[0] - (1.0 - alpha)) / alpha),
                    linear_to_srgb_u8((paper[1] - (1.0 - alpha)) / alpha),
                    linear_to_srgb_u8((paper[2] - (1.0 - alpha)) / alpha),
                    pixel.alpha,
                ],
            );
        }
    }
}

/// One screened plate's ink at a padded buffer index.
fn plate_channel(plates: &[Vec<f64>], plate: usize, index: usize) -> f64 {
    plates
        .get(plate)
        .and_then(|values| values.get(index))
        .copied()
        .unwrap_or(0.0)
        .clamp(0.0, 1.0)
}

impl EffectPlugin for Halftone {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn source_regions(
        &self,
        ctx: &OperationContext,
        params: &Params,
        region: &TileRegion,
    ) -> Result<Vec<SourceRect>, String> {
        let settings = settings(params);
        let area = TileArea::new(region.x, region.y, region.width, region.height, 0);
        Ok(vec![source_rect(ctx, &settings, &area)])
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        if dst.width() == 0 || dst.height() == 0 || ctx.doc_width == 0 || ctx.doc_height == 0 {
            return Ok(());
        }
        let settings = settings(params);
        let area = TileArea::new(
            dst.origin_x(),
            dst.origin_y(),
            dst.width(),
            dst.height(),
            settings.blur_radius,
        );
        let rect = source_rect(ctx, &settings, &area);
        let source = SourcePixels::new(src, &rect, (ctx.doc_width, ctx.doc_height));
        let plates = plate_values(&settings, &source, &area);
        write_output(&settings, &source, &area, &plates, dst);
        Ok(())
    }
}

export_effect!(Halftone);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::{Params, Value, ui::UiBuilder, wit};

    fn catalog_keys(text: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(after_quote) = trimmed.strip_prefix('"')
                && let Some((key, _)) = after_quote.split_once("\":")
            {
                keys.push(key.to_owned());
            }
        }
        keys.sort();
        keys
    }

    const CATALOG_KEYS: [&str; 14] = [
        "menu.halftone",
        "option.crosshatch",
        "option.diamond",
        "option.dots",
        "option.ellipse",
        "option.lines",
        "option.square",
        "param.angle",
        "param.black_generation",
        "param.cell_size",
        "param.monochrome",
        "param.pattern",
        "param.quality",
        "param.softness",
    ];

    #[test]
    fn i18n_catalogs_have_matching_keys() {
        let catalogs = [
            ("en-us", include_str!("../i18n/en-us.json")),
            ("fr-fr", include_str!("../i18n/fr-fr.json")),
            ("es-es", include_str!("../i18n/es-es.json")),
            ("de-de", include_str!("../i18n/de-de.json")),
            ("pt-br", include_str!("../i18n/pt-br.json")),
            ("it-it", include_str!("../i18n/it-it.json")),
            ("ru-ru", include_str!("../i18n/ru-ru.json")),
            ("ar-sa", include_str!("../i18n/ar-sa.json")),
            ("zh-cn", include_str!("../i18n/zh-cn.json")),
            ("ja-jp", include_str!("../i18n/ja-jp.json")),
        ];
        for (lang, text) in catalogs {
            let keys = catalog_keys(text);
            assert_eq!(
                keys.iter().map(String::as_str).collect::<Vec<_>>(),
                CATALOG_KEYS,
                "catalog {lang} has mismatched keys"
            );
        }
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("halftone", true)
            .choice(
                "pattern",
                "param.pattern",
                0,
                &[
                    "option.dots",
                    "option.diamond",
                    "option.ellipse",
                    "option.square",
                    "option.crosshatch",
                    "option.lines",
                ],
            )
            .checkbox("monochrome", "param.monochrome", false)
            .float("cell_size", "param.cell_size", 2.0, 200.0, 8.0)
            .angle("angle", "param.angle", 0.0)
            .int("black_generation", "param.black_generation", 0, 100, 75)
            .int("softness", "param.softness", 0, 100, 0)
            .int("quality", "param.quality", 1, 8, 2)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    /// The share of a cell's samples a pattern fills at one ink level.
    fn coverage(pattern: usize, ink: f64, steps: usize) -> f64 {
        let tables = Screen::new();
        let mut hits = 0_usize;
        for row in 0..steps {
            let fv = ((row as f64) + 0.5) / (steps as f64) - 0.5;
            for column in 0..steps {
                let fu = ((column as f64) + 0.5) / (steps as f64) - 0.5;
                if is_ink(pattern, fu, fv, ink, &tables) {
                    hits += 1;
                }
            }
        }
        (hits as f64) / ((steps as f64) * (steps as f64))
    }

    #[test]
    fn every_pattern_fills_its_cell_in_proportion_to_ink() {
        let steps = 96;
        let mut previous = [0.0_f64; PATTERN_COUNT];
        for level in 0..=20_usize {
            let ink = (level as f64) / 20.0;
            for (pattern, last) in previous.iter_mut().enumerate() {
                let filled = coverage(pattern, ink, steps);
                assert!(
                    filled + 1e-9 >= *last,
                    "pattern {pattern} shrank at ink {ink}"
                );
                assert!(
                    (filled - ink).abs() <= 0.03,
                    "pattern {pattern} fills {filled} of its cell at ink {ink}"
                );
                *last = filled;
            }
        }
    }

    fn document(width: u32, height: u32) -> Vec<u8> {
        let mut pixels =
            vec![
                0_u8;
                usize::try_from(width).unwrap_or(0) * usize::try_from(height).unwrap_or(0) * 4
            ];
        for y in 0..height {
            for x in 0..width {
                let index = (usize::try_from(y).unwrap_or(0) * usize::try_from(width).unwrap_or(0)
                    + usize::try_from(x).unwrap_or(0))
                    * 4;
                pixels[index] = ((x * 9 + y * 5) % 256) as u8;
                pixels[index + 1] = ((x * 3 + y * 17) % 256) as u8;
                pixels[index + 2] = ((x * 13 + y * 29) % 256) as u8;
                pixels[index + 3] = if (x / 5 + y / 3) % 4 == 0 { 0 } else { 231 };
            }
        }
        pixels
    }

    fn solid(width: u32, height: u32, value: u8) -> Vec<u8> {
        let mut pixels =
            vec![
                value;
                usize::try_from(width).unwrap_or(0) * usize::try_from(height).unwrap_or(0) * 4
            ];
        for chunk in pixels.chunks_mut(4) {
            chunk[3] = 255;
        }
        pixels
    }

    fn parameters(pattern: u32, monochrome: bool, cell: f32, angle: f32) -> Params {
        let mut params = Params::new();
        params.set("pattern", Value::Choice(pattern));
        params.set("monochrome", Value::Boolean(monochrome));
        params.set("cell_size", Value::Float32(cell));
        params.set("angle", Value::Float32(angle));
        params.set("black_generation", Value::Int32(75));
        params.set("softness", Value::Int32(0));
        params.set("quality", Value::Int32(3));
        params
    }

    /// Parameters with Softness on, which pads the working area with a blur
    /// radius around the tile.
    fn soft_parameters(pattern: u32, cell: f32, softness: i32, quality: i32) -> Params {
        let mut params = parameters(pattern, false, cell, 20.0);
        params.set("softness", Value::Int32(softness));
        params.set("quality", Value::Int32(quality));
        params
    }

    /// Renders `document` as a grid of tiles, declaring every tile's source
    /// rectangles the way the host does.
    fn render(
        document: &[u8],
        width: usize,
        height: usize,
        columns: usize,
        rows: usize,
        params: &Params,
    ) -> Vec<u8> {
        let plugin = Halftone;
        let ctx = OperationContext {
            doc_width: width as u32,
            doc_height: height as u32,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 7,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let tile_width = width.div_ceil(columns.max(1));
        let tile_height = height.div_ceil(rows.max(1));
        let mut out = vec![0_u8; width * height * 4];
        for row in 0..rows.max(1) {
            for column in 0..columns.max(1) {
                let x0 = column * tile_width;
                let y0 = row * tile_height;
                if x0 >= width || y0 >= height {
                    continue;
                }
                let tile_w = tile_width.min(width - x0);
                let tile_h = tile_height.min(height - y0);
                let region = TileRegion {
                    x: x0 as u32,
                    y: y0 as u32,
                    width: tile_w as u32,
                    height: tile_h as u32,
                    halo: 0,
                };
                let rects = plugin
                    .source_regions(&ctx, params, &region)
                    .expect("source regions");
                let mut blocks = Vec::with_capacity(rects.len());
                for rect in &rects {
                    let mut pixels =
                        Vec::with_capacity(rect.width as usize * rect.height as usize * 4);
                    for y in rect.y..rect.y + rect.height as i32 {
                        for x in rect.x..rect.x + rect.width as i32 {
                            let index = (y as usize * width + x as usize) * 4;
                            pixels.extend_from_slice(&document[index..index + 4]);
                        }
                    }
                    blocks.push(wit::SourceBlock {
                        rect: wit::SourceRect {
                            x: rect.x,
                            y: rect.y,
                            w: rect.width,
                            h: rect.height,
                        },
                        pixels,
                    });
                }
                let mut tile = vec![0_u8; tile_w * tile_h * 4];
                for y in 0..tile_h {
                    for x in 0..tile_w {
                        let index = ((y0 + y) * width + (x0 + x)) * 4;
                        tile[y * tile_w * 4 + x * 4..][..4]
                            .copy_from_slice(&document[index..index + 4]);
                    }
                }
                let view = TileView::from_wit_with_sources(
                    wit::TileRegion {
                        out_x: region.x,
                        out_y: region.y,
                        out_w: region.width,
                        out_h: region.height,
                        halo: 0,
                    },
                    &tile,
                    &blocks,
                )
                .expect("tile view");
                let mut dst = TileMut::new(region.x, region.y, region.width, region.height);
                plugin
                    .render_tile(&ctx, params, None, &view, &mut dst)
                    .expect("render tile");
                let bytes = dst.into_bytes();
                for y in 0..tile_h {
                    let row = &bytes[y * tile_w * 4..(y + 1) * tile_w * 4];
                    let start = ((y0 + y) * width + x0) * 4;
                    out[start..start + row.len()].copy_from_slice(row);
                }
            }
        }
        out
    }

    #[test]
    fn source_regions_cover_the_tile_and_stay_inside_the_document() {
        let ctx = OperationContext {
            doc_width: 64,
            doc_height: 48,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 7,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let params = parameters(0, false, 12.0, 0.0);
        let region = TileRegion {
            x: 56,
            y: 40,
            width: 8,
            height: 8,
            halo: 0,
        };
        let rects = Halftone
            .source_regions(&ctx, &params, &region)
            .expect("source regions");
        assert_eq!(rects.len(), 1, "the screen is one rectangle");
        let rect = rects[0];
        assert!(i64::from(rect.x) + i64::from(rect.width) <= i64::from(ctx.doc_width));
        assert!(i64::from(rect.y) + i64::from(rect.height) <= i64::from(ctx.doc_height));
        let first_x = i32::try_from(region.x).unwrap_or(0);
        let first_y = i32::try_from(region.y).unwrap_or(0);
        assert!(rect.contains(first_x, first_y), "the tile's first pixel");
        let last_x = i32::try_from(region.x + region.width - 1).unwrap_or(0);
        let last_y = i32::try_from(region.y + region.height - 1).unwrap_or(0);
        assert!(rect.contains(last_x, last_y), "the tile's last pixel");

        let far = TileRegion {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
            halo: 0,
        };
        let rects = Halftone
            .source_regions(&ctx, &params, &far)
            .expect("source regions");
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].x, 0, "the screen is clamped to the document");
        assert_eq!(rects[0].y, 0);
    }

    #[test]
    fn split_tiles_render_exactly_like_one_tile() {
        let document = document(40, 30);
        let variants = [
            parameters(0, false, 8.0, 0.0),
            parameters(0, true, 6.0, 30.0),
            parameters(4, false, 12.0, -45.0),
            parameters(2, true, 10.0, 12.0),
            soft_parameters(1, 9.0, 35, 4),
        ];
        for (index, variant) in variants.iter().enumerate() {
            let single = render(&document, 40, 30, 1, 1, variant);
            let split = render(&document, 40, 30, 3, 2, variant);
            assert_eq!(single, split, "variant {index} differs across tile splits");
        }
    }

    #[test]
    fn rendering_keeps_alpha_and_clears_transparent_pixels() {
        let document = document(24, 16);
        let out = render(&document, 24, 16, 2, 2, &parameters(1, false, 8.0, 15.0));
        for (index, chunk) in out.as_chunks::<4>().0.iter().enumerate() {
            let alpha = document[index * 4 + 3];
            assert_eq!(chunk[3], alpha, "alpha changed at pixel {index}");
            if alpha == 0 {
                assert_eq!(
                    [chunk[0], chunk[1], chunk[2]],
                    [0, 0, 0],
                    "transparent pixel {index} is not clear"
                );
            }
        }
    }

    #[test]
    fn mid_grey_screens_a_mixture_of_ink_and_paper() {
        let grey = solid(32, 32, 128);
        let out = render(&grey, 32, 32, 2, 2, &parameters(0, true, 6.0, 0.0));
        let mut dark = 0_usize;
        let mut light = 0_usize;
        for chunk in out.as_chunks::<4>().0 {
            assert_eq!(chunk[3], 255, "opaque input lost its alpha");
            if chunk[0] < 128 {
                dark += 1;
            } else {
                light += 1;
            }
        }
        assert!(dark > 0, "no ink was screened");
        assert!(light > 0, "no paper was left");
    }

    #[test]
    fn monochrome_screens_black_to_full_ink_and_white_to_none() {
        let black = render(
            &solid(16, 16, 0),
            16,
            16,
            1,
            1,
            &parameters(0, true, 8.0, 0.0),
        );
        for chunk in black.as_chunks::<4>().0 {
            assert_eq!(
                *chunk,
                [0, 0, 0, 255],
                "a black document is not fully inked"
            );
        }
        let white = render(
            &solid(16, 16, 255),
            16,
            16,
            1,
            1,
            &parameters(0, true, 8.0, 0.0),
        );
        for chunk in white.as_chunks::<4>().0 {
            assert_eq!(
                *chunk,
                [255, 255, 255, 255],
                "a white document is not ink-free"
            );
        }
    }
}
