use std::{io, ops::Range};

use openpaintr_core::math;
use openpaintr_core::{BlendMode, Document, Pixel};

use super::{
    engine_messages::{EMPTY_SELECTION, failed},
    selection::{Point, Selection, bounds_size},
    stroke_raster::SSAA_OFFSETS_UNIT,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resampling {
    #[default]
    Nearest,
    Antialiased,
    Bilinear,
}

impl Resampling {
    pub const ALL: [Self; 3] = [Self::Nearest, Self::Antialiased, Self::Bilinear];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Antialiased => "nearest-aa",
            Self::Bilinear => "bilinear",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orthogonal {
    FlipX,
    FlipY,
    Clockwise,
    Counterclockwise,
    HalfTurn,
}

impl Orthogonal {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::FlipX => "flip-horizontal",
            Self::FlipY => "flip-vertical",
            Self::Clockwise => "rotate-clockwise",
            Self::Counterclockwise => "rotate-counterclockwise",
            Self::HalfTurn => "rotate-half",
        }
    }

    pub fn size(self, size: Point) -> Point {
        match self {
            Self::Clockwise | Self::Counterclockwise => (size.1, size.0),
            _ => size,
        }
    }

    pub fn source(self, size: Point, (x, y): Point) -> Point {
        match self {
            Self::FlipX => (size.0 - 1 - x, y),
            Self::FlipY => (x, size.1 - 1 - y),
            Self::Clockwise => (y, size.1 - 1 - x),
            Self::Counterclockwise => (size.0 - 1 - y, x),
            Self::HalfTurn => (size.0 - 1 - x, size.1 - 1 - y),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub center: (f64, f64),
    pub shift: (f64, f64),
    pub scale: (f64, f64),
    pub degrees: f64,
}

impl Affine {
    pub fn centered(size: Point) -> Self {
        Self::centered_on((f64::from(size.0) * 0.5, f64::from(size.1) * 0.5))
    }

    pub fn centered_on(center: (f64, f64)) -> Self {
        Self {
            center,
            shift: (0.0, 0.0),
            scale: (1.0, 1.0),
            degrees: 0.0,
        }
    }

    pub fn world_center(self) -> (f64, f64) {
        (self.center.0 + self.shift.0, self.center.1 + self.shift.1)
    }

    pub fn rotate_from_drag(self, origin: (f64, f64), current: (f64, f64), snap_15: bool) -> Self {
        let center = self.world_center();
        let a0 = math::atan2(origin.1 - center.1, origin.0 - center.0);
        let a1 = math::atan2(current.1 - center.1, current.0 - center.0);
        let mut deg = (a1 - a0).to_degrees();
        if snap_15 {
            deg = (deg / 15.0).round() * 15.0;
        }
        Self {
            degrees: self.degrees + deg,
            ..self
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn scale_from_anchor(
        self,
        origin: (f64, f64),
        current: (f64, f64),
        opp_local: (f64, f64),
        scale_x: bool,
        scale_y: bool,
        centered: bool,
        proportional: bool,
        min_scale: f64,
    ) -> Self {
        let opp_world = self.forward(opp_local);
        let pivot = if centered {
            self.world_center()
        } else {
            opp_world
        };
        let (sin, cos) = math::sin_cos(-self.degrees.to_radians());
        let rot = |pt: (f64, f64)| {
            let dx = pt.0 - pivot.0;
            let dy = pt.1 - pivot.1;
            (dx * cos - dy * sin, dx * sin + dy * cos)
        };
        let from = rot(origin);
        let to = rot(current);
        let ratio = |f: f64, t: f64| if f.abs() < 0.01 { 1.0 } else { t / f };
        let mut rx = if scale_x { ratio(from.0, to.0) } else { 1.0 };
        let mut ry = if scale_y { ratio(from.1, to.1) } else { 1.0 };
        if proportional {
            if (rx - 1.0).abs() > (ry - 1.0).abs() {
                ry = rx;
            } else {
                rx = ry;
            }
        }
        let scale = (
            (self.scale.0 * rx).clamp(min_scale, 32.0),
            (self.scale.1 * ry).clamp(min_scale, 32.0),
        );
        let mut out = Self { scale, ..self };
        if !centered {
            let temp_opp = out.forward(opp_local);
            out.shift = (
                self.shift.0 + (opp_world.0 - temp_opp.0),
                self.shift.1 + (opp_world.1 - temp_opp.1),
            );
        }
        out
    }

    /// The transform with its rotation computed once, for use on many points.
    pub fn prepared(self) -> PreparedAffine {
        let (sin, cos) = math::sin_cos(self.degrees.to_radians());
        PreparedAffine {
            affine: self,
            sin,
            cos,
            unit_scale: self.scale == (1.0, 1.0),
        }
    }

    pub fn inverse(self, point: (f64, f64)) -> (f64, f64) {
        self.prepared().inverse(point)
    }

    pub fn forward(self, point: (f64, f64)) -> (f64, f64) {
        self.prepared().forward(point)
    }

    pub fn is_identity(self) -> bool {
        self.shift == (0.0, 0.0) && self.scale == (1.0, 1.0) && self.degrees == 0.0
    }
}

/// An [`Affine`] and the sine and cosine of its rotation.
#[derive(Clone, Copy, Debug)]
pub struct PreparedAffine {
    affine: Affine,
    sin: f64,
    cos: f64,
    unit_scale: bool,
}

impl PreparedAffine {
    #[inline]
    pub fn inverse(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let Self {
            affine,
            sin,
            cos,
            unit_scale,
        } = *self;
        if affine.scale.0 == 0.0 || affine.scale.1 == 0.0 {
            return (f64::INFINITY, f64::INFINITY);
        }
        let x = x - affine.center.0 - affine.shift.0;
        let y = y - affine.center.1 - affine.shift.1;
        if unit_scale {
            return (
                x * cos + y * sin + affine.center.0,
                -x * sin + y * cos + affine.center.1,
            );
        }
        (
            (x * cos + y * sin) / affine.scale.0 + affine.center.0,
            (-x * sin + y * cos) / affine.scale.1 + affine.center.1,
        )
    }

    pub fn forward(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let Self {
            affine, sin, cos, ..
        } = *self;
        let x = (x - affine.center.0) * affine.scale.0;
        let y = (y - affine.center.1) * affine.scale.1;
        (
            x * cos - y * sin + affine.center.0 + affine.shift.0,
            x * sin + y * cos + affine.center.1 + affine.shift.1,
        )
    }

    /// The canvas pixels that resampling `source` can reach: every other pixel
    /// resamples to transparency with any [`Resampling`] method.
    pub fn destination(&self, source: Area, canvas: Point) -> PixelRange {
        let everything = PixelRange {
            x: 0..canvas.0,
            y: 0..canvas.1,
        };
        let Area { min, max } = source;
        // A collapsed axis has no meaningful inverse: leave nothing out.
        if self.affine.scale.0 == 0.0 || self.affine.scale.1 == 0.0 {
            return everything;
        }
        // Bilinear sampling reaches half a source pixel past the content; the
        // full pixel also absorbs rounding.
        let corners = [
            (min.0 - 1.0, min.1 - 1.0),
            (max.0 + 1.0, min.1 - 1.0),
            (min.0 - 1.0, max.1 + 1.0),
            (max.0 + 1.0, max.1 + 1.0),
        ]
        .map(|corner| self.forward(corner));
        if corners
            .iter()
            .any(|(x, y)| !x.is_finite() || !y.is_finite())
        {
            return everything;
        }
        // One more destination pixel covers the supersampling offsets.
        let range = |values: [f64; 4], limit: u32| {
            let low = values.into_iter().fold(f64::INFINITY, f64::min).floor() - 1.0;
            let high = values.into_iter().fold(f64::NEG_INFINITY, f64::max).ceil() + 1.0;
            let clip = |value: f64| value.clamp(0.0, f64::from(limit)) as u32;
            clip(low)..clip(high)
        };
        PixelRange {
            x: range(corners.map(|corner| corner.0), canvas.0),
            y: range(corners.map(|corner| corner.1), canvas.1),
        }
    }
}

/// A rectangle in continuous pixel coordinates, `max` excluded.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub min: (f64, f64),
    pub max: (f64, f64),
}

impl Area {
    pub fn new(origin: (u32, u32), size: Point) -> Self {
        let min = (f64::from(origin.0), f64::from(origin.1));
        Self {
            min,
            max: (min.0 + f64::from(size.0), min.1 + f64::from(size.1)),
        }
    }
}

/// Columns and rows of the canvas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelRange {
    pub x: Range<u32>,
    pub y: Range<u32>,
}

pub fn pixel_checked(source: &[Pixel], size: Point, x: i64, y: i64) -> Option<Pixel> {
    if x < 0 || y < 0 || x >= i64::from(size.0) || y >= i64::from(size.1) {
        return None;
    }
    Some(source[y as usize * size.0 as usize + x as usize])
}

pub fn pixel(source: &[Pixel], size: Point, x: i64, y: i64) -> Pixel {
    pixel_checked(source, size, x, y).unwrap_or_default()
}

/// Inline replacement for `value.floor() as i64` on finite pixel coordinates,
/// avoiding a `libm::floor` call per tap on baseline x86_64.
#[inline]
fn floor_i64(value: f64) -> i64 {
    // IEEE-754 f64 values with |value| >= 2^52 have no fractional bits.
    if value.abs() >= 4_503_599_627_370_496.0 {
        return value as i64;
    }
    let trunc = value as i64;
    trunc - i64::from(value < trunc as f64)
}

/// Inline replacement for `value.round() as u8` for values in `[0.0, 255.0]`,
/// bit-identical to `f64::round` without invoking `libm::round`.
#[inline]
fn round_u8(value: f64) -> u8 {
    if value <= 0.0 {
        return 0;
    }
    if value >= 255.0 {
        return 255;
    }
    let n = value as u8;
    n + u8::from(value - f64::from(n) >= 0.5)
}

#[inline]
pub fn resample(
    at: impl Fn(i64, i64) -> Pixel,
    inverse: impl Fn((f64, f64)) -> (f64, f64),
    point: Point,
    method: Resampling,
) -> Pixel {
    let (x, y) = (f64::from(point.0), f64::from(point.1));
    let nearest = |position| {
        let (sx, sy) = inverse(position);
        if !sx.is_finite() || !sy.is_finite() {
            return Pixel::default();
        }
        at(floor_i64(sx), floor_i64(sy))
    };
    match method {
        Resampling::Nearest => nearest((x + 0.5, y + 0.5)),
        Resampling::Antialiased => {
            let mut samples = [(Pixel::default(), 1.0 / 16.0); 16];
            for (index, sample) in samples.iter_mut().enumerate() {
                sample.0 = nearest((
                    x + SSAA_OFFSETS_UNIT[index % 4],
                    y + SSAA_OFFSETS_UNIT[index / 4],
                ));
            }
            weighted(samples)
        }
        Resampling::Bilinear => {
            let (sx, sy) = inverse((x + 0.5, y + 0.5));
            if !sx.is_finite() || !sy.is_finite() {
                return Pixel::default();
            }
            let (sx, sy) = (sx - 0.5, sy - 0.5);
            let (left, top) = (floor_i64(sx), floor_i64(sy));
            let (dx, dy) = (sx - left as f64, sy - top as f64);
            let p00 = at(left, top);
            let p10 = at(left.saturating_add(1), top);
            let p01 = at(left, top.saturating_add(1));
            let p11 = at(left.saturating_add(1), top.saturating_add(1));
            if (p00.0[3] | p10.0[3] | p01.0[3] | p11.0[3]) == 0 {
                return Pixel::default();
            }
            if p00 == p10 && p00 == p01 && p00 == p11 {
                return p00;
            }
            let w00 = (1.0 - dx) * (1.0 - dy);
            let w10 = dx * (1.0 - dy);
            let w01 = (1.0 - dx) * dy;
            let w11 = dx * dy;
            if (p00.0[3] & p10.0[3] & p01.0[3] & p11.0[3]) == 255 {
                let r = f64::from(p00.0[0]) * w00
                    + f64::from(p10.0[0]) * w10
                    + f64::from(p01.0[0]) * w01
                    + f64::from(p11.0[0]) * w11;
                let g = f64::from(p00.0[1]) * w00
                    + f64::from(p10.0[1]) * w10
                    + f64::from(p01.0[1]) * w01
                    + f64::from(p11.0[1]) * w11;
                let b = f64::from(p00.0[2]) * w00
                    + f64::from(p10.0[2]) * w10
                    + f64::from(p01.0[2]) * w01
                    + f64::from(p11.0[2]) * w11;
                return Pixel([round_u8(r), round_u8(g), round_u8(b), 255]);
            }
            weighted([(p00, w00), (p10, w10), (p01, w01), (p11, w11)])
        }
    }
}

#[inline]
fn weighted<const N: usize>(samples: [(Pixel, f64); N]) -> Pixel {
    let mut rgba = [0.0; 4];
    for (Pixel([r, g, b, a]), weight) in samples {
        let opacity = f64::from(a) * weight;
        for (channel, value) in rgba[..3].iter_mut().zip([r, g, b]) {
            *channel += f64::from(value) * opacity;
        }
        rgba[3] += opacity;
    }
    let out_a = round_u8(rgba[3]);
    if out_a == 0 {
        return Pixel::default();
    }
    Pixel([
        round_u8(rgba[0] / rgba[3]),
        round_u8(rgba[1] / rgba[3]),
        round_u8(rgba[2] / rgba[3]),
        out_a,
    ])
}

pub fn resize(document: &Document, size: Point, method: Resampling) -> io::Result<Document> {
    let old = document.dimensions();
    let inverse = |(x, y): (f64, f64)| {
        (
            x * f64::from(old.0) / f64::from(size.0),
            y * f64::from(old.1) / f64::from(size.1),
        )
    };
    document.remap(size.0, size.1, |source, x, y| {
        resample(
            |x, y| {
                pixel(
                    source,
                    old,
                    x.clamp(0, i64::from(old.0) - 1),
                    y.clamp(0, i64::from(old.1) - 1),
                )
            },
            inverse,
            (x, y),
            method,
        )
    })
}

pub fn canvas_size(document: &Document, size: Point, offset: (i64, i64)) -> io::Result<Document> {
    let old = document.dimensions();
    document.remap(size.0, size.1, |source, x, y| {
        pixel(
            source,
            old,
            i64::from(x) - offset.0,
            i64::from(y) - offset.1,
        )
    })
}

pub fn orthogonal(document: &Document, operation: Orthogonal) -> io::Result<Document> {
    let old = document.dimensions();
    let size = operation.size(old);
    document.remap(size.0, size.1, |source, x, y| {
        let (x, y) = operation.source(old, (x, y));
        pixel(source, old, i64::from(x), i64::from(y))
    })
}

/// Crops `document` to the bounds of `selection`, clearing pixels outside it.
pub fn crop(document: &Document, selection: &Selection) -> io::Result<Document> {
    let dimensions = document.dimensions();
    let bounds = selection
        .bounds(dimensions)
        .ok_or_else(|| failed(EMPTY_SELECTION))?;
    let size = bounds_size(bounds);
    document.remap(size.0, size.1, |source, x, y| {
        selection.mask_pixel(source, dimensions, (bounds.0.0 + x, bounds.0.1 + y))
    })
}

/// The visible layers merged into one layer called `name`.
pub fn flatten(document: &Document, name: &str) -> io::Result<Document> {
    let mut flattened = document.flattened()?;
    flattened.set_layer_name(0, name)?;
    Ok(flattened)
}

/// A document with only the pixels of `layer`, as they are stored: its
/// visibility, opacity, and blend mode do not change them.
pub fn isolate_layer(document: &Document, layer: usize) -> io::Result<Document> {
    let mut data = document.clone_layer_data(layer)?;
    data.visible = true;
    data.opacity = 255;
    data.blend = BlendMode::Normal;
    document.with_only_layer(data)
}

/// The size with `value` as its width and the proportions of `original`, with
/// neither side over `limit`.
pub fn constrained_size(value: u32, original: Point, limit: u32) -> Point {
    if limit == 0 {
        return (1, 1);
    }
    let value = value.clamp(1, limit);
    if original.0 == 0 || original.1 == 0 {
        return (value, value);
    }
    let ratio = f64::from(original.1) / f64::from(original.0);
    let width = f64::from(value).min(f64::from(limit) / ratio);
    (
        (width.round() as u32).clamp(1, limit),
        ((width * ratio).round() as u32).clamp(1, limit),
    )
}

/// Where the old canvas goes inside one of a new `size`. Each part of `anchor`
/// is 0 for the start, 1 for the middle, and 2 for the end.
pub fn anchor_offset(original: Point, size: Point, anchor: (i64, i64)) -> (i64, i64) {
    let offset = |old, new, anchor| {
        let delta = i64::from(new) - i64::from(old);
        match anchor {
            0 => 0,
            1 => delta.div_euclid(2),
            _ => delta,
        }
    };
    (
        offset(original.0, size.0, anchor.0),
        offset(original.1, size.1, anchor.1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use openpaintr_core::LayerProps;

    #[test]
    fn resizing_and_rotating_keep_layer_properties_and_alpha() -> io::Result<()> {
        let mut document = Document::new(3, 2)?;
        let layer = document.add_layer("Oculta")?;
        document.set_layer_properties(
            layer,
            LayerProps {
                visible: false,
                opacity: 127,
            },
        )?;
        let red = Pixel([200, 0, 0, 113]);
        document.set_pixel(layer, 0, 1, red)?;
        let rotated = orthogonal(&document, Orthogonal::Clockwise)?;
        assert_eq!(rotated.dimensions(), (2, 3));
        assert_eq!(rotated.layer_name(layer), Some("Oculta"));
        assert_eq!(
            rotated.layer_properties(layer),
            Some(LayerProps {
                visible: false,
                opacity: 127
            })
        );
        assert_eq!(rotated.pixel(layer, 0, 0), Some(red));
        assert_eq!(
            orthogonal(&rotated, Orthogonal::Counterclockwise)?.layer_pixels(layer),
            document.layer_pixels(layer)
        );
        let resized = resize(&rotated, (4, 6), Resampling::Nearest)?;
        assert_eq!(resized.pixel(layer, 1, 1), Some(red));
        assert_eq!(resized.pixel(layer, 2, 0), Some(Pixel::default()));
        Ok(())
    }

    #[test]
    fn destination_covers_every_pixel_that_resampling_reaches() {
        let canvas = (31, 23);
        let (source_size, origin) = ((6, 4), (12, 9));
        let source = vec![Pixel([255, 255, 255, 255]); 24];
        for step in 0..240_u32 {
            let affine = Affine {
                center: (15.0, 11.0),
                shift: (f64::from(step % 9) - 4.0, f64::from(step % 7) * 0.5),
                scale: (0.1 + f64::from(step % 5), 0.2 + f64::from(step % 4) * 1.5),
                degrees: f64::from(step) * 7.3,
            };
            let prepared = affine.prepared();
            let range = prepared.destination(Area::new(origin, source_size), canvas);
            for method in Resampling::ALL {
                for y in 0..canvas.1 {
                    for x in 0..canvas.0 {
                        let result = resample(
                            |x, y| {
                                pixel(
                                    &source,
                                    source_size,
                                    x - i64::from(origin.0),
                                    y - i64::from(origin.1),
                                )
                            },
                            |point| prepared.inverse(point),
                            (x, y),
                            method,
                        );
                        if result != Pixel::default() {
                            assert!(
                                range.x.contains(&x) && range.y.contains(&y),
                                "{affine:?} {method:?} ({x}, {y}) outside {range:?}"
                            );
                        }
                    }
                }
            }
        }
        // Content far off the canvas leaves nothing to sample.
        let mut away = Affine::centered(canvas);
        away.shift = (500.0, 0.0);
        let range = away
            .prepared()
            .destination(Area::new(origin, source_size), canvas);
        assert!(range.x.is_empty());
    }

    #[test]
    fn interpolation_uses_premultiplied_coverage_and_canvas_clips() -> io::Result<()> {
        let red = Pixel([200, 0, 0, 255]);
        let mut document = Document::new(1, 1)?;
        document.set_pixel(0, 0, 0, red)?;
        let padded = canvas_size(&document, (3, 2), (2, 1))?;
        assert_eq!(padded.pixel(0, 0, 0), Some(Pixel::default()));
        assert_eq!(padded.pixel(0, 2, 1), Some(red));
        let clipped = canvas_size(&padded, (1, 1), (-2, -1))?;
        assert_eq!(clipped.pixel(0, 0, 0), Some(red));
        for method in [Resampling::Antialiased, Resampling::Bilinear] {
            let value = resample(
                |x, y| pixel(&[red], (1, 1), x, y),
                |(x, y)| (x - 0.5, y),
                (0, 0),
                method,
            );
            assert_eq!(value, Pixel([200, 0, 0, 128]));
        }
        Ok(())
    }

    #[test]
    fn anchor_and_aspect_ratio_cover_shrink_and_texture_limit() {
        assert_eq!(anchor_offset((8, 6), (3, 9), (0, 2)), (0, 3));
        assert_eq!(anchor_offset((8, 6), (3, 9), (1, 1)), (-3, 1));
        assert_eq!(constrained_size(100, (1, 4), 128), (32, 128));
        assert_eq!(constrained_size(16, (32, 8), 128), (16, 4));
    }

    #[test]
    fn zero_scale_inverse_does_not_sample_origin_pixel() {
        let mut affine = Affine::centered((8, 8));
        affine.scale = (0.0, 0.0);
        let prepared = affine.prepared();
        let (sx, sy) = prepared.inverse((4.0, 4.0));
        assert!(!sx.is_finite() && !sy.is_finite());
        let red = Pixel([255, 0, 0, 255]);
        for method in Resampling::ALL {
            let sampled = resample(
                |x, y| pixel(&[red], (1, 1), x, y),
                |pt| prepared.inverse(pt),
                (0, 0),
                method,
            );
            assert_eq!(
                sampled,
                Pixel::default(),
                "non-finite inverse must return transparent in {method:?}"
            );
        }
    }

    #[test]
    fn inline_floor_and_round_match_stdlib_across_edge_values() {
        for v in [
            -1e20_f64,
            -4_503_599_627_370_497.0,
            -3.7,
            -3.0,
            -0.0001,
            -0.0,
            0.0,
            0.499_999_999_999_999_94,
            0.5,
            3.0,
            3.7,
            4_503_599_627_370_497.0,
            1e20,
        ] {
            assert_eq!(floor_i64(v), v.floor() as i64, "floor_i64({v})");
        }
        for v in [
            -1.0_f64,
            0.0,
            0.499_999_999_999_999_94,
            0.5,
            127.4999,
            127.5,
            254.499_999_999_999_97,
            254.5,
            255.0,
            260.0,
        ] {
            assert_eq!(
                round_u8(v),
                v.clamp(0.0, 255.0).round() as u8,
                "round_u8({v})"
            );
        }
        // Opaque Bilinear fast path matches `weighted` on a non-uniform 2x2 patch.
        let patch = [
            Pixel([10, 40, 200, 255]),
            Pixel([250, 80, 20, 255]),
            Pixel([60, 220, 140, 255]),
            Pixel([180, 120, 90, 255]),
        ];
        for (dx, dy) in [(0.25, 0.75), (0.5, 0.5), (0.13, 0.87)] {
            let fast = resample(
                |x, y| pixel(&patch, (2, 2), x, y),
                |_| (0.5 + dx, 0.5 + dy),
                (0, 0),
                Resampling::Bilinear,
            );
            let reference = weighted([
                (patch[0], (1.0 - dx) * (1.0 - dy)),
                (patch[1], dx * (1.0 - dy)),
                (patch[2], (1.0 - dx) * dy),
                (patch[3], dx * dy),
            ]);
            assert_eq!(fast, reference, "dx={dx}, dy={dy}");
        }
        // Uniform colored transparent patch must canonicalize to Pixel::default()
        // just like `weighted`, never leaking hidden RGB.
        let hidden_rgb = [Pixel([255, 0, 0, 0]); 4];
        assert_eq!(
            resample(
                |x, y| pixel(&hidden_rgb, (2, 2), x, y),
                |_| (0.75, 0.75),
                (0, 0),
                Resampling::Bilinear,
            ),
            Pixel::default()
        );
    }
}
