//! Curves: a natural cubic spline through control points maps the tones of a
//! picture. Paint.NET 5.2 applies it in two ways: to each selected color
//! channel through a table, or to each pixel's luminosity, which moves the
//! color as a whole and then brings any channel that left the range back into
//! it. The arithmetic is plain double precision, so every system computes the
//! same bits.

use std::io;

use openpaintr_core::{CancelToken, Pixel};

use super::{
    host::{OperationContext, TileView},
    registry::{Operation, OperationDescriptor},
    schema::{ControlKind, ControlSpec, CurvePoints, ParamBag, ParamValue, UiNode, UiSchema},
};
use crate::engine_messages::{INVALID_PARAMETER, invalid_input};

const CHANNELS: [&str; 3] = ["red", "green", "blue"];
const RGB_TABLE_BYTES: usize = 3 * 256;

/// The weights of the red, green, and blue channels in a pixel's luminosity.
const LUMINOSITY_WEIGHTS: [f64; 3] = [0.299, 0.587, 0.114];

/// Which channels the curve changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveMode {
    /// The curve maps each pixel's luminosity, and the color moves with it.
    Luminosity,
    /// The curve maps each selected color channel on its own.
    Rgb { red: bool, green: bool, blue: bool },
}

/// A curve through control points `(x, y)`, with every coordinate from 0 to
/// 255, sorted by x.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    points: Vec<(f64, f64)>,
    /// The spline's second derivative at each point, zero at both ends.
    seconds: Vec<f64>,
}

impl Curve {
    /// The curve through `points`, which must be at least two, sorted by x with
    /// x strictly increasing, and with every coordinate from 0 to 255. `None`
    /// for anything else.
    pub fn new(points: &[(f64, f64)]) -> Option<Self> {
        let in_range = |value: f64| (0.0..=255.0).contains(&value);
        let valid = points.len() >= 2
            && points.iter().all(|&(x, y)| in_range(x) && in_range(y))
            && points.windows(2).all(|pair| pair[0].0 < pair[1].0);
        valid.then(|| Self {
            points: points.to_vec(),
            seconds: natural_second_derivatives(points),
        })
    }

    /// Converts the immutable integer representation to the low-level spline.
    pub fn from_points(points: &CurvePoints) -> Option<Self> {
        let points: Vec<(f64, f64)> = points
            .points()
            .iter()
            .map(|&(x, y)| (f64::from(x), f64::from(y)))
            .collect();
        Self::new(&points)
    }

    /// The spline's value at `x`. Beyond the first and the last point, the
    /// curve continues at the height of the nearest of them.
    pub fn eval(&self, x: f64) -> f64 {
        let last = self.points.len() - 1;
        let x = x.clamp(self.points[0].0, self.points[last].0);
        // The segment from point `i` to point `i + 1` that holds `x`.
        let i = self
            .points
            .partition_point(|&(px, _)| px <= x)
            .saturating_sub(1)
            .min(last - 1);
        let ((x0, y0), (x1, y1)) = (self.points[i], self.points[i + 1]);
        let (second0, second1) = (self.seconds[i], self.seconds[i + 1]);
        let width = x1 - x0;
        // Each end's weight is 1 at its own point and 0 at the other.
        let start = (x1 - x) / width;
        let end = (x - x0) / width;
        let curvature =
            (start * start * start - start) * second0 + (end * end * end - end) * second1;
        y0 * start + y1 * end + curvature * width * width / 6.0
    }

    /// The curve as a lookup table: `table[v]` is the value for `v`, rounded
    /// half away from zero and kept in range.
    pub fn table(&self) -> [u8; 256] {
        std::array::from_fn(|value| self.eval(value as f64).round().clamp(0.0, 255.0) as u8)
    }
}

/// Applies three independent curves to straight pixels in RGB mode. Each
/// channel gets its own lookup table, computed once for this pixel slice.
pub fn apply_curves_rgb(pixels: &mut [Pixel], curves: &[Curve; 3]) {
    let tables = std::array::from_fn(|channel| curves[channel].table());
    apply_rgb_tables(pixels, &tables);
}

pub(crate) fn apply_rgb_tables(pixels: &mut [Pixel], tables: &[[u8; 256]; 3]) {
    for pixel in pixels {
        for channel in 0..3 {
            pixel.0[channel] = tables[channel][usize::from(pixel.0[channel])];
        }
    }
}

/// Applies `curve` to straight (not premultiplied) pixels in `mode`. Alpha is
/// never changed.
pub fn apply_curves(pixels: &mut [Pixel], curve: &Curve, mode: CurveMode) {
    match mode {
        CurveMode::Rgb { red, green, blue } => {
            let table = curve.table();
            for pixel in pixels {
                for (channel, selected) in pixel.0[..3].iter_mut().zip([red, green, blue]) {
                    if selected {
                        *channel = table[usize::from(*channel)];
                    }
                }
            }
        }
        CurveMode::Luminosity => {
            for pixel in pixels {
                *pixel = luminosity_pixel(*pixel, curve);
            }
        }
    }
}

/// The pixel with its luminosity moved to the height the curve gives it, and
/// its color brought back into range by [`clip_color`].
pub(super) fn luminosity_pixel(pixel: Pixel, curve: &Curve) -> Pixel {
    let [r, g, b, alpha] = pixel.0;
    let color = [r, g, b].map(|channel| f64::from(channel) / 255.0);
    let lum = luminosity(color);
    // The curve's height at this luminosity, as a fraction of the full range.
    let target = (curve.eval(lum * 255.0) / 255.0).clamp(0.0, 1.0);
    let shifted = color.map(|channel| channel + (target - lum));
    let [r, g, b] = clip_color(shifted).map(to_byte);
    Pixel([r, g, b, alpha])
}

/// A channel from 0 to 1 as a byte.
fn to_byte(channel: f64) -> u8 {
    (channel * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The luminosity of a color, from its channels weighted by
/// [`LUMINOSITY_WEIGHTS`].
fn luminosity(color: [f64; 3]) -> f64 {
    let [red, green, blue] = LUMINOSITY_WEIGHTS;
    red * color[0] + green * color[1] + blue * color[2]
}

/// The W3C compositing spec's ClipColor. A channel below zero pulls the color
/// toward its luminosity until that channel reaches zero, and then a channel
/// above one pulls it the same way until that channel reaches one. Both steps
/// keep the luminosity. A step whose divisor is zero leaves the color as it is.
fn clip_color(color: [f64; 3]) -> [f64; 3] {
    let lum = luminosity(color);
    let mut clipped = color;
    let low = clipped.into_iter().fold(f64::INFINITY, f64::min);
    if low < 0.0 && lum > low {
        clipped = clipped.map(|channel| lum + (channel - lum) * lum / (lum - low));
    }
    let high = clipped.into_iter().fold(f64::NEG_INFINITY, f64::max);
    if high > 1.0 && high > lum {
        clipped = clipped.map(|channel| lum + (channel - lum) * (1.0 - lum) / (high - lum));
    }
    clipped
}

/// The second derivatives of the natural cubic spline through `points`, which
/// are zero at both ends. Continuity of the first derivative gives one equation
/// for each interior point, a tridiagonal system that the Thomas algorithm
/// solves. The system is diagonally dominant, so no pivoting is needed.
fn natural_second_derivatives(points: &[(f64, f64)]) -> Vec<f64> {
    let n = points.len();
    let mut seconds = vec![0.0; n];
    if n < 3 {
        return seconds;
    }
    let widths: Vec<f64> = points
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].0)
        .collect();
    let slopes: Vec<f64> = points
        .windows(2)
        .zip(&widths)
        .map(|(pair, width)| (pair[1].1 - pair[0].1) / width)
        .collect();
    // Row `r` is the equation of the interior point `r + 1`, whose unknown is
    // `seconds[r + 1]`. Each row keeps its upper coefficient and right side
    // after the elimination of the rows above it.
    let rows = n - 2;
    let mut upper = vec![0.0; rows];
    let mut right = vec![0.0; rows];
    for r in 0..rows {
        let lower = if r == 0 { 0.0 } else { widths[r] };
        let next = if r + 1 == rows { 0.0 } else { widths[r + 1] };
        let diagonal = 2.0 * (widths[r] + widths[r + 1]);
        let value = 6.0 * (slopes[r + 1] - slopes[r]);
        let (above_upper, above_right) = if r == 0 {
            (0.0, 0.0)
        } else {
            (upper[r - 1], right[r - 1])
        };
        let pivot = diagonal - lower * above_upper;
        upper[r] = next / pivot;
        right[r] = (value - lower * above_right) / pivot;
    }
    // Back substitution, from the last interior point to the first.
    let mut below = 0.0;
    for r in (0..rows).rev() {
        below = right[r] - upper[r] * below;
        seconds[r + 1] = below;
    }
    seconds
}

/// The five native Curves parameters. Channel selection is interface state,
/// not part of the operation's parameter bag.
pub(super) fn schema() -> UiSchema {
    let mut nodes = vec![UiNode::Control(ControlSpec {
        key: "mode".into(),
        label_key: "curves-mode".into(),
        enabled_if: None,
        kind: ControlKind::Choice {
            default: 0,
            option_keys: vec!["luminosity".into(), "rgb".into()],
        },
    })];
    nodes.push(UiNode::Control(ControlSpec {
        key: "luminosity".into(),
        label_key: "curves-luminosity".into(),
        enabled_if: None,
        kind: ControlKind::Curve {
            default: CurvePoints::default(),
        },
    }));
    nodes.extend(CHANNELS.iter().map(|channel| {
        UiNode::Control(ControlSpec {
            key: (*channel).into(),
            label_key: (*channel).into(),
            enabled_if: None,
            kind: ControlKind::Curve {
                default: CurvePoints::default(),
            },
        })
    }));
    UiSchema { nodes }
}

pub(super) struct Curves {
    pub(super) descriptor: OperationDescriptor,
    pub(super) schema: UiSchema,
}

fn read_curve(params: &ParamBag, key: &str) -> Option<Curve> {
    match params.get_ref(key)? {
        ParamValue::Curve(points) => Curve::from_points(points),
        _ => None,
    }
}

fn read(params: &ParamBag) -> Option<(u32, [Curve; 4])> {
    let mode = match params.get_ref("mode")? {
        ParamValue::Choice(mode) => *mode,
        _ => return None,
    };
    Some((
        mode,
        [
            read_curve(params, "luminosity")?,
            read_curve(params, "red")?,
            read_curve(params, "green")?,
            read_curve(params, "blue")?,
        ],
    ))
}

fn invalid_parameters() -> io::Error {
    invalid_input(INVALID_PARAMETER)
}

impl Operation for Curves {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn precompute(&self, _: &OperationContext, params: &ParamBag) -> io::Result<Option<Vec<u8>>> {
        let (mode, curves) = read(params).ok_or_else(invalid_parameters)?;
        match mode {
            0 => Ok(None),
            1 => {
                let tables: [[u8; 256]; 3] =
                    std::array::from_fn(|channel| curves[channel + 1].table());
                Ok(Some(tables.concat()))
            }
            _ => Err(invalid_parameters()),
        }
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        params: &ParamBag,
        reduction: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        let (mode, curves) = read(params).ok_or_else(invalid_parameters)?;
        for (out, &pixel) in out.iter_mut().zip(src.pixels) {
            *out = pixel;
        }
        match mode {
            0 => {
                for pixel in out {
                    *pixel = luminosity_pixel(*pixel, &curves[0]);
                }
                Ok(())
            }
            1 => {
                let fallback;
                let tables = match reduction.filter(|bytes| bytes.len() == RGB_TABLE_BYTES) {
                    Some(bytes) => {
                        fallback = [
                            <[u8; 256]>::try_from(&bytes[0..256]).expect("red table"),
                            <[u8; 256]>::try_from(&bytes[256..512]).expect("green table"),
                            <[u8; 256]>::try_from(&bytes[512..768]).expect("blue table"),
                        ];
                        &fallback
                    }
                    None => {
                        fallback = std::array::from_fn(|channel| curves[channel + 1].table());
                        &fallback
                    }
                };
                apply_rgb_tables(out, tables);
                Ok(())
            }
            _ => Err(invalid_parameters()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operations::adjustments::tests::fixture;

    /// The identity curve: the diagonal from (0, 0) to (255, 255).
    fn identity() -> Curve {
        Curve::new(&[(0.0, 0.0), (255.0, 255.0)]).expect("two points")
    }

    fn assert_close(got: f64, want: f64, tolerance: f64) {
        assert!(
            (got - want).abs() <= tolerance,
            "{got} is not {want} within {tolerance}"
        );
    }

    /// The largest and the mean difference of the color channels of `got` from
    /// `want`, which must have the same alpha. With `opaque_only`, only the
    /// pixels that are not fully transparent in `want` are compared, since the
    /// file gives those pixels arbitrary color.
    fn color_difference(got: &[Pixel], want: &[Pixel], opaque_only: bool) -> (u8, f64) {
        assert_eq!(got.len(), want.len(), "size");
        let mut max = 0;
        let mut sum = 0_u64;
        let mut count = 0_u64;
        for (index, (got, want)) in got.iter().zip(want).enumerate() {
            assert_eq!(got.0[3], want.0[3], "alpha of pixel {index}");
            if opaque_only && want.0[3] == 0 {
                continue;
            }
            for (a, b) in got.0[..3].iter().zip(&want.0[..3]) {
                let difference = a.abs_diff(*b);
                max = max.max(difference);
                sum += u64::from(difference);
                count += 1;
            }
        }
        (max, sum as f64 / count as f64)
    }

    /// Applies `points` in `mode` to the fixture `source`, and compares the
    /// result with the Paint.NET 5.2 file `reference`. The largest color
    /// difference may not exceed `max`, and the mean may not exceed `mean`.
    fn check_against_paint_net(
        source: &str,
        reference: &str,
        points: &[(f64, f64)],
        mode: CurveMode,
        max: u8,
        mean: f64,
        opaque_only: bool,
    ) {
        let curve = Curve::new(points).expect("valid curve");
        let mut pixels = fixture(source);
        apply_curves(&mut pixels, &curve, mode);
        let (got_max, got_mean) = color_difference(&pixels, &fixture(reference), opaque_only);
        println!("{reference}: max {got_max}, mean {got_mean:.6}");
        assert!(
            got_max <= max,
            "{reference}: largest difference {got_max} is over {max}"
        );
        assert!(
            got_mean <= mean,
            "{reference}: mean difference {got_mean} is over {mean}"
        );
    }

    #[test]
    fn two_points_make_a_straight_line() {
        let curve = Curve::new(&[(10.0, 20.0), (210.0, 220.0)]).expect("two points");
        for x in [10.0, 10.5, 60.0, 110.0, 179.25, 210.0] {
            assert_close(curve.eval(x), 20.0 + (x - 10.0), 1e-12);
        }
        // Beyond the end points, the curve holds their heights.
        assert_close(curve.eval(0.0), 20.0, 0.0);
        assert_close(curve.eval(255.0), 220.0, 0.0);
    }

    #[test]
    fn the_spline_passes_through_every_control_point() {
        let points = [
            (0.0, 0.0),
            (40.0, 200.0),
            (128.0, 64.0),
            (200.0, 30.0),
            (255.0, 255.0),
        ];
        let curve = Curve::new(&points).expect("valid");
        for (x, y) in points {
            assert_close(curve.eval(x), y, 1e-9);
        }
    }

    /// The natural spline through (0, 0), (128, 64), and (255, 255) has second
    /// derivative 3/254 at 128 and zero at both ends, which gives 2528/127 at
    /// x = 64, that is 19.905511811023622. Exact rational arithmetic gives this
    /// value, as does scipy's CubicSpline with bc_type='natural', since it is the
    /// same spline.
    #[test]
    fn the_natural_spline_has_its_exact_value_between_points() {
        let curve = Curve::new(&[(0.0, 0.0), (128.0, 64.0), (255.0, 255.0)]).expect("valid");
        assert_close(curve.eval(64.0), 2528.0 / 127.0, 1e-9);
    }

    /// The natural spline through five points has three interior second
    /// derivatives, which the tridiagonal solve couples. These values are exact
    /// rational results, rounded to double precision.
    #[test]
    fn longer_curves_match_their_exact_values() {
        let curve = Curve::new(&[
            (0.0, 0.0),
            (40.0, 200.0),
            (128.0, 64.0),
            (200.0, 30.0),
            (255.0, 255.0),
        ])
        .expect("valid");
        for (x, want) in [
            (20.0, 116.89520594211805),
            (90.0, 176.87786333951445),
            (150.0, 16.832814794513133),
            (230.0, 135.45938262414185),
        ] {
            assert_close(curve.eval(x), want, 1e-9);
        }
    }

    #[test]
    fn the_table_is_the_rounded_spline() {
        let curve = Curve::new(&[(0.0, 0.0), (128.0, 64.0), (255.0, 255.0)]).expect("valid");
        let table = curve.table();
        assert_eq!(table[1], 0); // 0.248 rounds down.
        assert_eq!(table[64], 20); // 19.906 rounds up.
        assert_eq!(table[127], 63); // 63.002 rounds down.
        assert_eq!(table[200], 161); // 161.112 rounds down.
        assert_eq!(table[255], 255);
    }

    #[test]
    fn invalid_curves_are_rejected() {
        let invalid: [&[(f64, f64)]; 8] = [
            &[],
            &[(0.0, 0.0)],
            &[(10.0, 0.0), (5.0, 0.0)],
            &[(5.0, 0.0), (5.0, 9.0)],
            &[(0.0, -1.0), (255.0, 255.0)],
            &[(0.0, 0.0), (255.0, 256.0)],
            &[(0.0, 0.0), (256.0, 255.0)],
            &[(0.0, f64::NAN), (255.0, 255.0)],
        ];
        for points in invalid {
            assert!(Curve::new(points).is_none(), "{points:?} is valid");
        }
        assert!(Curve::new(&[(0.0, 255.0), (255.0, 0.0)]).is_some());
    }

    #[test]
    fn the_identity_curve_changes_nothing_in_luminosity_mode() {
        let mut pixels: Vec<Pixel> = (0..=255).map(|v| Pixel([v, v, v, 255])).collect();
        pixels.extend(
            (0..=255)
                .step_by(5)
                .map(|r| Pixel([r, 255 - r, r / 3, 200])),
        );
        let before = pixels.clone();
        apply_curves(&mut pixels, &identity(), CurveMode::Luminosity);
        assert_eq!(pixels, before);
    }

    #[test]
    fn gray_pixels_stay_gray_under_a_luminosity_curve() {
        let curve = Curve::new(&[(0.0, 40.0), (100.0, 230.0), (255.0, 90.0)]).expect("valid");
        let mut pixels: Vec<Pixel> = (0..=255).map(|v| Pixel([v, v, v, 255])).collect();
        apply_curves(&mut pixels, &curve, CurveMode::Luminosity);
        for pixel in pixels {
            assert!(
                pixel.0[0] == pixel.0[1] && pixel.0[1] == pixel.0[2],
                "{pixel:?}"
            );
        }
    }

    #[test]
    fn alpha_is_never_changed() {
        let invert = Curve::new(&[(0.0, 255.0), (255.0, 0.0)]).expect("valid");
        let source: Vec<Pixel> = (0..=255)
            .step_by(3)
            .map(|v| Pixel([v, 255 - v, 40, v]))
            .collect();
        let all = CurveMode::Rgb {
            red: true,
            green: true,
            blue: true,
        };
        for mode in [CurveMode::Luminosity, all] {
            let mut pixels = source.clone();
            apply_curves(&mut pixels, &invert, mode);
            assert!(
                pixels
                    .iter()
                    .zip(&source)
                    .all(|(got, want)| got.0[3] == want.0[3]),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn rgb_mode_changes_only_the_selected_channels() {
        let invert = Curve::new(&[(0.0, 255.0), (255.0, 0.0)]).expect("valid");
        let mut pixels = vec![Pixel([10, 20, 30, 40])];
        let mode = CurveMode::Rgb {
            red: true,
            green: false,
            blue: true,
        };
        apply_curves(&mut pixels, &invert, mode);
        assert_eq!(pixels, [Pixel([245, 20, 225, 40])]);
    }

    /// A pixel pushed past full luminosity clips to white, and one pushed below
    /// zero clips to black, with nothing beyond the range.
    #[test]
    fn luminosity_clips_to_white_and_to_black() {
        let white = Curve::new(&[(0.0, 255.0), (255.0, 255.0)]).expect("valid");
        let black = Curve::new(&[(0.0, 0.0), (255.0, 0.0)]).expect("valid");
        let mut pixels = vec![Pixel([0, 0, 255, 255])];
        apply_curves(&mut pixels, &white, CurveMode::Luminosity);
        assert_eq!(pixels, [Pixel([255, 255, 255, 255])]);
        let mut pixels = vec![Pixel([0, 0, 255, 255])];
        apply_curves(&mut pixels, &black, CurveMode::Luminosity);
        assert_eq!(pixels, [Pixel([0, 0, 0, 255])]);
    }

    /// Clipping keeps the luminosity that the curve gives, to within the
    /// rounding of the three channels, which is at most half a level.
    #[test]
    fn luminosity_mode_places_the_luminosity_on_the_curve() {
        let curve = Curve::new(&[(0.0, 0.0), (128.0, 200.0), (255.0, 255.0)]).expect("valid");
        let steps = (0..=255).step_by(51);
        for r in steps.clone() {
            for g in steps.clone() {
                for b in steps.clone() {
                    let mut pixels = vec![Pixel([r, g, b, 255])];
                    apply_curves(&mut pixels, &curve, CurveMode::Luminosity);
                    let lum = luminosity([r, g, b].map(|c| f64::from(c) / 255.0));
                    let target = (curve.eval(lum * 255.0) / 255.0).clamp(0.0, 1.0);
                    let [or, og, ob, _] = pixels[0].0;
                    let out = luminosity([or, og, ob].map(|c| f64::from(c) / 255.0));
                    assert!(
                        (out - target).abs() <= 0.5 / 255.0 + 1e-9,
                        "({r}, {g}, {b}) -> ({or}, {og}, {ob}): {out} is not {target}"
                    );
                }
            }
        }
    }

    /// Luminosity mode on cube.png within one level and a mean of 0.02.
    #[test]
    fn luminosity_curves_match_paint_net_within_one_level() {
        let cases: [(&str, &[(f64, f64)]); 4] = [
            (
                "curves-lum-128-64-cube-pdn52.png",
                &[(0.0, 0.0), (128.0, 64.0), (255.0, 255.0)],
            ),
            (
                "curves-lum-128-192-cube-pdn52.png",
                &[(0.0, 0.0), (128.0, 192.0), (255.0, 255.0)],
            ),
            (
                "curves-lum-s-cube-pdn52.png",
                &[(0.0, 0.0), (64.0, 128.0), (192.0, 128.0), (255.0, 255.0)],
            ),
            (
                "curves-lum-invert-cube-pdn52.png",
                &[(0.0, 255.0), (255.0, 0.0)],
            ),
        ];
        for (reference, points) in cases {
            check_against_paint_net(
                "cube.png",
                reference,
                points,
                CurveMode::Luminosity,
                1,
                0.02,
                false,
            );
        }
    }

    /// The RGB curves on cube.png match Paint.NET 5.2 exactly.
    #[test]
    fn rgb_curves_match_paint_net_exactly() {
        let all = CurveMode::Rgb {
            red: true,
            green: true,
            blue: true,
        };
        let red_only = CurveMode::Rgb {
            red: true,
            green: false,
            blue: false,
        };
        let blue_only = CurveMode::Rgb {
            red: false,
            green: false,
            blue: true,
        };
        type Case<'a> = (&'a str, &'a [(f64, f64)], CurveMode);
        let cases: [Case<'_>; 3] = [
            (
                "curves-rgb-128-64-cube-pdn52.png",
                &[(0.0, 0.0), (128.0, 64.0), (255.0, 255.0)],
                all,
            ),
            (
                "curves-rgb-r-only-cube-pdn52.png",
                &[(0.0, 32.0), (255.0, 224.0)],
                red_only,
            ),
            (
                "curves-rgb-b-only-cube-pdn52.png",
                &[(0.0, 0.0), (64.0, 192.0), (255.0, 255.0)],
                blue_only,
            ),
        ];
        for (reference, points, mode) in cases {
            check_against_paint_net("cube.png", reference, points, mode, 0, 0.0, false);
        }
    }

    /// Luminosity mode on alpha.png within one level and a mean of 0.02, with
    /// color compared only where the file is not fully transparent.
    #[test]
    fn luminosity_curve_matches_paint_net_on_partly_transparent_pixels() {
        check_against_paint_net(
            "alpha.png",
            "curves-lum-128-64-alpha-pdn52.png",
            &[(0.0, 0.0), (128.0, 64.0), (255.0, 255.0)],
            CurveMode::Luminosity,
            1,
            0.02,
            true,
        );
    }
}

#[cfg(test)]
mod native_tests {
    use super::*;
    use crate::operations::{DialogKind, NativeDialog, Registry};

    #[test]
    fn rgb_curves_have_independent_lookup_tables() {
        let red = Curve::new(&[(0.0, 255.0), (255.0, 0.0)]).expect("invert");
        let green = Curve::new(&[(0.0, 0.0), (255.0, 255.0)]).expect("identity");
        let blue = Curve::new(&[(0.0, 40.0), (255.0, 200.0)]).expect("blue");
        let mut pixels = vec![Pixel([10, 20, 30, 40])];
        apply_curves_rgb(&mut pixels, &[red, green, blue]);
        assert_eq!(pixels, [Pixel([245, 20, 59, 40])]);
    }

    #[test]
    fn curves_are_registered_with_five_parameters_and_default_shortcuts() {
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.curves").expect("registered");
        let descriptor = entry.descriptor();
        assert_eq!(descriptor.order, 35);
        assert_eq!(descriptor.dialog, DialogKind::Native(NativeDialog::Curves));
        assert_eq!(
            descriptor.shortcut_action.as_deref(),
            Some("adjustments.curves")
        );
        assert_eq!(descriptor.shortcuts.paint_net[0].as_ref(), "Ctrl+Shift+M");
        assert_eq!(descriptor.shortcuts.adobe[0].as_ref(), "Ctrl+M");
        let keys: Vec<_> = entry
            .schema()
            .controls()
            .map(|control| control.key.as_ref())
            .collect();
        assert_eq!(keys, ["mode", "luminosity", "red", "green", "blue"]);
        assert!(entry.schema().check().is_ok());
    }
}
