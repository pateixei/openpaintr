//! Surface Blur: a bilateral disk filter fitted to the Paint.NET 5.2
//! references (tests 455-464). Each of the four channels is averaged on its
//! own over every pixel within `radius` of the center, weighted by
//! `max(0, 1 - |difference| / (2.5 * threshold))` on that channel. Pixels
//! outside the document take part in neither the numerator nor the denominator,
//! so the border needs no fill.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct SurfaceBlur;

/// Limits of the `radius` slider in Paint.NET's dialog.
const RADIUS_MIN: i32 = 1;
const RADIUS_MAX: i32 = 50;
const RADIUS_DEFAULT: i32 = 6;

/// Limits of the `threshold` slider in Paint.NET's dialog.
const THRESHOLD_MIN: i32 = 1;
const THRESHOLD_MAX: i32 = 100;
const THRESHOLD_DEFAULT: i32 = 15;

/// The `radius` parameter, as an integer in `[1, 50]`. A missing value or one
/// that is not an integer falls back to the default.
fn radius(params: &Params) -> i32 {
    params
        .i32_or("radius", RADIUS_DEFAULT)
        .clamp(RADIUS_MIN, RADIUS_MAX)
}

/// The `threshold` parameter, as an integer in `[1, 100]`. A missing value or
/// one that is not an integer falls back to the default.
fn threshold(params: &Params) -> i32 {
    params
        .i32_or("threshold", THRESHOLD_DEFAULT)
        .clamp(THRESHOLD_MIN, THRESHOLD_MAX)
}

/// The floor of the square root of `value`.
fn int_sqrt(value: u64) -> u64 {
    if value == 0 {
        return 0;
    }
    let mut root = value;
    let mut guess = value.div_ceil(2);
    while guess < root {
        root = guess;
        guess = (guess + value / guess) / 2;
    }
    root
}

/// The half-width of every row of the disk of `radius`, one entry per `ky` from
/// `-radius` to `radius`: the largest `dx >= 0` with
/// `4 * (dx * dx + ky * ky) <= (2 * radius + 1) * (2 * radius + 1)`.
///
/// That integer form is the exact square of Paint.NET's own test
/// `(kx as f64).hypot(ky as f64) <= radius as f64 + 0.5` scaled by four, so the
/// disk holds no pixel the test would refuse and none it would accept is missing.
fn row_half_widths(radius: i32) -> Vec<u32> {
    let side = i64::from(2 * radius + 1);
    let limit = (side * side) as u64;
    let mut widths = Vec::with_capacity(2 * radius as usize + 1);
    for ky in -radius..=radius {
        let dy = i64::from(ky) * i64::from(ky);
        let rest = limit.saturating_sub(4 * (dy as u64));
        let half = if rest == 0 { 0 } else { int_sqrt(rest / 4) };
        widths.push(half.min(radius as u64) as u32);
    }
    widths
}

/// The 256-entry range weight table: entry `d` is the weight of a neighbor whose
/// channel differs from the center's by `d`.
fn weight_lut(threshold: i32) -> [f32; 256] {
    let scale = 2.5 * threshold as f32;
    let mut lut = [0.0_f32; 256];
    for (difference, slot) in lut.iter_mut().enumerate() {
        *slot = (1.0 - difference as f32 / scale).max(0.0);
    }
    lut
}

impl EffectPlugin for SurfaceBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            radius(params) as u32,
            BorderMode::Transparent,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let out_w = dst.width();
        let out_h = dst.height();
        if out_w == 0 || out_h == 0 {
            return Ok(());
        }

        let radius = radius(params);
        let widths = row_half_widths(radius);
        let lut = weight_lut(threshold(params));

        // Document coordinates of the tile's top-left output pixel, and the
        // document's extent. Every neighbor offset is clamped to `[0, doc) x
        // [0, doc)`, so pixels outside the document never enter the sums.
        let origin_x = i64::from(src.origin_x());
        let origin_y = i64::from(src.origin_y());
        let doc_w = i64::from(ctx.doc_width);
        let doc_h = i64::from(ctx.doc_height);
        let r = i64::from(radius);
        let rows = widths.len() as i64;

        let mut out = [0_u8; 4];
        for y in 0..out_h {
            let gy = origin_y + i64::from(y);
            // Rows of the disk that land inside the document: `row` is `ky + radius`,
            // and `sy = gy + ky` must stay in `[0, doc_height)`.
            let first_row = (r - gy).max(0).min(rows - 1);
            let last_row = (r + doc_h - 1 - gy).min(rows - 1);
            if first_row > last_row {
                continue;
            }

            for x in 0..out_w {
                let gx = origin_x + i64::from(x);
                let center = src.rgba8(x as i32, y as i32);
                let mut num = [0.0_f32; 4];
                let mut den = [0.0_f32; 4];

                for row in first_row..=last_row {
                    let ky = row - r;
                    let sy = y as i32 + ky as i32;
                    let half = i64::from(widths[row as usize]);
                    let kx_lo = (-half).max(-gx);
                    let kx_hi = half.min(doc_w - 1 - gx);

                    for kx in kx_lo..=kx_hi {
                        let [nr, ng, nb, na] = src.rgba8(x as i32 + kx as i32, sy);

                        let wr = lut[usize::from(nr.abs_diff(center[0]))];
                        num[0] += wr * f32::from(nr);
                        den[0] += wr;

                        let wg = lut[usize::from(ng.abs_diff(center[1]))];
                        num[1] += wg * f32::from(ng);
                        den[1] += wg;

                        let wb = lut[usize::from(nb.abs_diff(center[2]))];
                        num[2] += wb * f32::from(nb);
                        den[2] += wb;

                        let wa = lut[usize::from(na.abs_diff(center[3]))];
                        num[3] += wa * f32::from(na);
                        den[3] += wa;
                    }
                }

                for channel in 0..4 {
                    out[channel] = if den[channel] > 0.0 {
                        math::round(f64::from(num[channel] / den[channel])).clamp(0.0, 255.0) as u8
                    } else {
                        center[channel]
                    };
                }
                dst.set_rgba8(x, y, out);
            }
        }

        Ok(())
    }
}

export_effect!(SurfaceBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;
    use openpdnr_plugin_sdk::{OperationContext, Value, wit};

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("surface-blur", true)
            .int("radius", "param.radius", 1, 50, 6)
            .int("threshold", "param.threshold", 1, 100, 15)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    fn json_object_keys(text: &str) -> Vec<String> {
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

    #[test]
    fn i18n_catalogs_have_matching_keys() {
        let expected_keys = ["menu.surface_blur", "param.radius", "param.threshold"];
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
        assert_eq!(catalogs.len(), 10);
        for (lang, text) in catalogs {
            let keys = json_object_keys(text);
            assert_eq!(
                keys.iter().map(String::as_str).collect::<Vec<_>>(),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }

    #[test]
    fn int_sqrt_is_the_exact_floor() {
        for value in 0..10_000_u64 {
            let root = int_sqrt(value);
            assert!(root * root <= value, "sqrt({value}) is above its square");
            assert!(
                (root + 1).saturating_mul(root + 1) > value,
                "sqrt({value}) = {root} leaves room for a larger root"
            );
        }
        assert_eq!(int_sqrt(0), 0);
        assert_eq!(int_sqrt(1), 1);
        assert_eq!(int_sqrt(24), 4);
        assert_eq!(int_sqrt(1_u64 << 40), 1 << 20);
    }

    #[test]
    fn row_half_widths_match_paint_nets_disk_test() {
        for radius in 1..=50_i32 {
            let widths = row_half_widths(radius);
            assert_eq!(widths.len(), 2 * radius as usize + 1);
            for (index, &half) in widths.iter().enumerate() {
                let ky = index as i32 - radius;
                let inside =
                    |kx: i32| f64::from(kx).hypot(f64::from(ky)) <= f64::from(radius) + 0.5;
                assert!(
                    inside(half as i32),
                    "radius {radius}: (±{half}, {ky}) is inside the disk but missing"
                );
                assert!(
                    !inside(half as i32 + 1),
                    "radius {radius}: (±{}, {ky}) is outside the disk but included",
                    half as i32 + 1
                );
                assert_eq!(
                    widths[widths.len() - 1 - index],
                    half,
                    "row {ky} is not symmetric"
                );
            }
            // The center row is among the widest, and rows narrow outwards.
            let widest = *widths.iter().max().expect("a disk has rows");
            assert_eq!(
                widths[widths.len() / 2],
                widest,
                "radius {radius}: the center row is not the widest"
            );
        }
    }

    #[test]
    fn weight_lut_falls_to_zero_at_the_threshold_span() {
        for threshold in [1, 15, 43, 100] {
            let lut = weight_lut(threshold);
            assert_eq!(lut[0], 1.0, "a neighbor equal to the center has weight 1");
            let span = 2.5 * threshold as f32;
            for difference in 1..256_usize {
                assert!(
                    lut[difference] <= lut[difference - 1],
                    "weight table rises at difference {difference} for threshold {threshold}"
                );
                if difference as f32 >= span {
                    assert_eq!(
                        lut[difference], 0.0,
                        "difference {difference} keeps a weight"
                    );
                }
            }
        }
    }

    #[test]
    fn parameters_fall_back_and_clamp() {
        let mut params = Params::new();
        assert_eq!(radius(&params), RADIUS_DEFAULT);
        assert_eq!(threshold(&params), THRESHOLD_DEFAULT);

        params.set("radius", Value::Int32(0));
        params.set("threshold", Value::Int32(0));
        assert_eq!(radius(&params), RADIUS_MIN);
        assert_eq!(threshold(&params), THRESHOLD_MIN);

        params.set("radius", Value::Int32(i32::MAX));
        params.set("threshold", Value::Int32(i32::MIN));
        assert_eq!(radius(&params), RADIUS_MAX);
        assert_eq!(threshold(&params), THRESHOLD_MIN);

        // A float where the dialog has an integer slider falls back to the default.
        let mut wrong_type = Params::new();
        wrong_type.set("radius", Value::Float32(12.5));
        wrong_type.set("threshold", Value::Float32(f32::NAN));
        assert_eq!(radius(&wrong_type), RADIUS_DEFAULT);
        assert_eq!(threshold(&wrong_type), THRESHOLD_DEFAULT);
    }

    /// The whole-image reference: for every pixel, average each channel on its
    /// own over the disk neighbors that lie inside the document.
    fn reference(
        doc_w: u32,
        doc_h: u32,
        pixels: &[[u8; 4]],
        origin: (i32, i32),
        size: (u32, u32),
        radius: i32,
        threshold: i32,
    ) -> Vec<[u8; 4]> {
        let lut = weight_lut(threshold);
        let widths = row_half_widths(radius);
        let mut out = Vec::with_capacity(size.0 as usize * size.1 as usize);
        for y in 0..size.1 {
            for x in 0..size.0 {
                let gx = i64::from(origin.0) + i64::from(x);
                let gy = i64::from(origin.1) + i64::from(y);
                // A center outside the document reads the transparent zero the
                // host would put there, so nothing contributes to its sums.
                let center = if gx < 0 || gy < 0 || gx >= i64::from(doc_w) || gy >= i64::from(doc_h)
                {
                    [0, 0, 0, 0]
                } else {
                    pixels[gy as usize * doc_w as usize + gx as usize]
                };
                let mut num = [0.0_f32; 4];
                let mut den = [0.0_f32; 4];
                for ky in -radius..=radius {
                    let sy = gy + i64::from(ky);
                    if sy < 0 || sy >= i64::from(doc_h) {
                        continue;
                    }
                    let half = i64::from(widths[(ky + radius) as usize]);
                    for kx in -half..=half {
                        let sx = gx + kx;
                        if sx < 0 || sx >= i64::from(doc_w) {
                            continue;
                        }
                        let neighbor = pixels[sy as usize * doc_w as usize + sx as usize];
                        for channel in 0..4 {
                            let weight =
                                lut[usize::from(neighbor[channel].abs_diff(center[channel]))];
                            num[channel] += weight * f32::from(neighbor[channel]);
                            den[channel] += weight;
                        }
                    }
                }
                let mut pixel = [0_u8; 4];
                for channel in 0..4 {
                    pixel[channel] = if den[channel] > 0.0 {
                        math::round(f64::from(num[channel] / den[channel])).clamp(0.0, 255.0) as u8
                    } else {
                        center[channel]
                    };
                }
                out.push(pixel);
            }
        }
        out
    }

    fn pixels_of(w: usize, h: usize) -> Vec<[u8; 4]> {
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                pixels.push([
                    ((x * 37 + y * 11) % 256) as u8,
                    ((x * 13 + y * 91) % 256) as u8,
                    ((x * 71 + y * 5) % 256) as u8,
                    if (x + 2 * y) % 5 == 0 { 90 } else { 255 },
                ]);
            }
        }
        pixels
    }

    /// The tile's input: its output area plus halo, gathered from the document,
    /// with every pixel outside the document written as transparent zero.
    fn tile_pixels(
        doc_size: (u32, u32),
        image: &[[u8; 4]],
        origin: (u32, u32),
        size: (u32, u32),
        halo: u32,
    ) -> Vec<u8> {
        let (doc_w, doc_h) = doc_size;
        let stride = size.0 + 2 * halo;
        let mut out = vec![0_u8; (stride as usize * (size.1 + 2 * halo) as usize) * 4];
        for y in 0..size.1 + 2 * halo {
            for x in 0..stride {
                let gx = i64::from(origin.0) + i64::from(x) - i64::from(halo);
                let gy = i64::from(origin.1) + i64::from(y) - i64::from(halo);
                if gx < 0 || gy < 0 || gx >= i64::from(doc_w) || gy >= i64::from(doc_h) {
                    continue;
                }
                let pixel = image[gy as usize * doc_w as usize + gx as usize];
                let index = (y as usize * stride as usize + x as usize) * 4;
                out[index..index + 4].copy_from_slice(&pixel);
            }
        }
        out
    }

    #[test]
    fn render_tile_matches_the_reference_at_the_document_edges() {
        let plugin = SurfaceBlur;
        let (doc_w, doc_h) = (24_usize, 18_usize);
        let image = pixels_of(doc_w, doc_h);

        for &(radius, threshold_value) in &[(1_i32, 1_i32), (6, 15), (12, 43), (18, 100)] {
            let halo = radius as u32;
            // One tile filling the document, one whose output area runs past the
            // right and bottom edges, and one small tile inside it, so every
            // clamp is exercised.
            for &(ox, oy, w, h) in &[
                (0_u32, 0_u32, 24_u32, 18_u32),
                (6, 4, 24, 18),
                (4, 3, 12, 9),
            ] {
                let flat =
                    tile_pixels((doc_w as u32, doc_h as u32), &image, (ox, oy), (w, h), halo);
                let region = wit::TileRegion {
                    out_x: ox,
                    out_y: oy,
                    out_w: w,
                    out_h: h,
                    halo,
                };
                let view = TileView::from_wit(region, &flat).expect("tile view");
                let ctx = OperationContext {
                    doc_width: doc_w as u32,
                    doc_height: doc_h as u32,
                    primary: [0, 0, 0, 255],
                    secondary: [255, 255, 255, 255],
                    sel_bounds: None,
                    seed: 0,
                    dpi_x: 96.0,
                    dpi_y: 96.0,
                };
                let mut params = Params::new();
                params.set("radius", Value::Int32(radius));
                params.set("threshold", Value::Int32(threshold_value));

                let mut dst = TileMut::new(ox, oy, w, h);
                plugin
                    .render_tile(&ctx, &params, None, &view, &mut dst)
                    .expect("render");
                let actual: Vec<[u8; 4]> = dst
                    .into_bytes()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| [c[0], c[1], c[2], c[3]])
                    .collect();
                let expected = reference(
                    doc_w as u32,
                    doc_h as u32,
                    &image,
                    (ox as i32, oy as i32),
                    (w, h),
                    radius,
                    threshold_value,
                );
                let first = actual
                    .iter()
                    .zip(expected.iter())
                    .position(|(got, want)| got != want);
                match first {
                    None => {}
                    Some(index) => panic!(
                        "radius {radius}, threshold {threshold_value} at ({ox}, {oy}) {w}x{h}: pixel {index} ({} , {}) got {:?}, expected {:?}",
                        index % w as usize,
                        index / w as usize,
                        actual[index],
                        expected[index]
                    ),
                }
            }
        }
    }

    #[test]
    fn an_empty_tile_writes_nothing() {
        let plugin = SurfaceBlur;
        let halo_pixels = vec![0_u8; 12 * 12 * 4];
        let view = TileView::from_wit(
            wit::TileRegion {
                out_x: 0,
                out_y: 0,
                out_w: 0,
                out_h: 0,
                halo: 6,
            },
            &halo_pixels,
        )
        .expect("empty tile view");
        let ctx = OperationContext {
            doc_width: 0,
            doc_height: 0,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let mut dst = TileMut::new(0, 0, 0, 0);
        plugin
            .render_tile(&ctx, &Params::new(), None, &view, &mut dst)
            .expect("empty render");
        assert!(dst.into_bytes().is_empty());
    }

    #[test]
    fn plan_asks_for_a_radius_wide_halo_and_no_border_fill() {
        let plugin = SurfaceBlur;
        let ctx = OperationContext {
            doc_width: 64,
            doc_height: 64,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let mut params = Params::new();
        params.set("radius", Value::Int32(50));
        let plan = plugin.plan_render(&ctx, &params).expect("plan");
        assert_eq!(plan.halo, 50);
        assert_eq!(plan.border, BorderMode::Transparent);
        assert_eq!(plan.format, PixelFormat::Rgba8Unorm);
    }
}
