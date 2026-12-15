//! Fragment Blur: `Fragment Count` copies of the picture, each shifted by an
//! integer offset on a ring of radius `Distance` and rotated by `Rotation`,
//! averaged in linear light with premultiplied alpha over a transparent border.
//!
//! The model is fitted to the Paint.NET 5.2 references (tests 431-441 of
//! `tests/fixtures/effects/`): a copy whose offset leaves the document is
//! dropped rather than clamped, the accumulated alpha is the mean of the
//! copies that stayed inside, and the color is the alpha-weighted mean of the
//! linear-light channels divided back by the accumulated alpha.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

/// The `fragment_count` limits of the Paint.NET 5.2 dialog.
const MIN_COUNT: i32 = 2;
const MAX_COUNT: i32 = 200;
const DEFAULT_COUNT: i32 = 4;

/// The `distance` limits of the Paint.NET 5.2 dialog, in pixels.
const MIN_DISTANCE: i32 = 0;
const MAX_DISTANCE: i32 = 400;
const DEFAULT_DISTANCE: i32 = 8;

/// The `rotation` limits of the Paint.NET 5.2 dialog, in degrees.
const MAX_ROTATION: f32 = 360.0;
const DEFAULT_ROTATION: f32 = 0.0;

#[derive(Default)]
pub struct FragmentBlur;

/// The `fragment_count` parameter, an integer clamped to `[2, 200]`.
fn fragment_count(params: &Params) -> usize {
    params
        .i32_or("fragment_count", DEFAULT_COUNT)
        .clamp(MIN_COUNT, MAX_COUNT) as usize
}

/// The `distance` parameter, an integer clamped to `[0, 400]`.
fn distance(params: &Params) -> i32 {
    params
        .i32_or("distance", DEFAULT_DISTANCE)
        .clamp(MIN_DISTANCE, MAX_DISTANCE)
}

/// The `rotation` parameter in degrees, clamped to `[0.0, 360.0]`, with the
/// default when the host sent a value that is not a finite number.
fn rotation(params: &Params) -> f32 {
    let raw = params.f32_or("rotation", DEFAULT_ROTATION);
    if raw.is_finite() {
        raw.clamp(0.0, MAX_ROTATION)
    } else {
        DEFAULT_ROTATION
    }
}

/// The `count` integer offsets of the ring of radius `distance`: offset `i`
/// sits at angle `rotation + i * 360 / count` degrees, measured counter-
/// clockwise from the +x axis, with `y` growing downwards.
///
/// `abs(dx)` and `abs(dy)` never exceed `distance`, so the plan's halo covers
/// every offset of every pixel.
fn offsets(count: usize, dist: i32, rotation_deg: f32) -> Vec<(i32, i32)> {
    let step = 2.0 * core::f64::consts::PI / count as f64;
    let start = f64::from(rotation_deg) * (core::f64::consts::PI / 180.0);
    let radius = f64::from(dist);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let angle = start + (i as f64) * step;
        out.push((
            math::round(radius * math::cos(angle)) as i32,
            math::round(-radius * math::sin(angle)) as i32,
        ));
    }
    out
}

/// Builds the 256-entry sRGB-to-linear lookup table of IEC 61966-2-1.
fn srgb_to_linear_table() -> [f64; 256] {
    let mut table = [0.0; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let c = (index as f64) / 255.0;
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
    let l = linear.clamp(0.0, 1.0);
    let c = if l <= 0.0031308 {
        12.92 * l
    } else {
        1.055 * math::pow(l, 1.0 / 2.4) - 0.055
    };
    math::round((c * 255.0).clamp(0.0, 255.0)) as u8
}

/// Writes one output pixel from its accumulation.
fn write_pixel(dst: &mut TileMut, x: u32, y: u32, acc: [f64; 4], hits: u32) {
    let (sr, sg, sb, sa) = (acc[0], acc[1], acc[2], acc[3]);
    let out = if hits == 0 || sa <= 0.0 {
        [0, 0, 0, 0]
    } else {
        [
            linear_to_srgb_u8(sr / sa),
            linear_to_srgb_u8(sg / sa),
            linear_to_srgb_u8(sb / sa),
            math::round((sa / f64::from(hits)) * 255.0).clamp(0.0, 255.0) as u8,
        ]
    };
    dst.set_rgba8(x, y, out);
}

impl EffectPlugin for FragmentBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            distance(params) as u32,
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
        let taps = offsets(fragment_count(params), distance(params), rotation(params));
        let lut = srgb_to_linear_table();

        let doc_w = i64::from(ctx.doc_width);
        let doc_h = i64::from(ctx.doc_height);
        let origin_x = i64::from(src.origin_x());
        let origin_y = i64::from(src.origin_y());

        for y in 0..dst.height() {
            let doc_y = origin_y + i64::from(y);
            for x in 0..dst.width() {
                let doc_x = origin_x + i64::from(x);
                let mut acc = [0.0_f64; 4];
                let mut hits = 0_u32;
                for &(dx, dy) in &taps {
                    let sx = doc_x + i64::from(dx);
                    let sy = doc_y + i64::from(dy);
                    if sx < 0 || sx >= doc_w || sy < 0 || sy >= doc_h {
                        continue;
                    }
                    let tap_x = (i64::from(x) + i64::from(dx)) as i32;
                    let tap_y = (i64::from(y) + i64::from(dy)) as i32;
                    let p = src.rgba8(tap_x, tap_y);
                    let af = f64::from(p[3]) / 255.0;
                    acc[0] += lut[usize::from(p[0])] * af;
                    acc[1] += lut[usize::from(p[1])] * af;
                    acc[2] += lut[usize::from(p[2])] * af;
                    acc[3] += af;
                    hits += 1;
                }
                write_pixel(dst, x, y, acc, hits);
            }
        }

        Ok(())
    }
}

export_effect!(FragmentBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;
    use openpdnr_plugin_sdk::{OperationContext, Value, wit};

    fn context(width: u32, height: u32) -> OperationContext {
        OperationContext {
            doc_width: width,
            doc_height: height,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        }
    }

    fn params(count: i32, dist: i32, rot: f32) -> Params {
        let mut params = Params::new();
        params.set("fragment_count", Value::Int32(count));
        params.set("distance", Value::Int32(dist));
        params.set("rotation", Value::Float32(rot));
        params
    }

    /// A sentinel the tests fill the halo with, so that a read outside the
    /// document cannot pass unnoticed.
    const SENTINEL: [u8; 4] = [0xAB, 0xCD, 0xEF, 0x01];

    /// Renders one whole picture as a single tile at the document origin, with
    /// the halo filled from the picture inside the document and with
    /// `SENTINEL` outside it.
    fn render(width: u32, height: u32, pixels: &[u8], count: i32, dist: i32, rot: f32) -> Vec<u8> {
        let halo = dist.max(0) as u32;
        let side_w = width + 2 * halo;
        let side_h = height + 2 * halo;
        let mut padded = vec![0_u8; side_w as usize * side_h as usize * 4];
        for ty in 0..side_h {
            for tx in 0..side_w {
                let index = (ty as usize * side_w as usize + tx as usize) * 4;
                let inside = tx >= halo && ty >= halo && tx - halo < width && ty - halo < height;
                if inside {
                    let source = ((ty - halo) as usize * width as usize + (tx - halo) as usize) * 4;
                    padded[index..index + 4].copy_from_slice(&pixels[source..source + 4]);
                } else {
                    padded[index..index + 4].copy_from_slice(&SENTINEL);
                }
            }
        }
        let region = wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: width,
            out_h: height,
            halo,
        };
        let view = TileView::from_wit(region, &padded).expect("tile view");
        let mut dst = TileMut::new(0, 0, width, height);
        FragmentBlur
            .render_tile(
                &context(width, height),
                &params(count, dist, rot),
                None,
                &view,
                &mut dst,
            )
            .expect("render");
        dst.into_bytes()
    }

    /// A synthetic picture: opaque and semi-transparent blocks with varied
    /// colors, over a transparent background.
    fn picture(width: usize, height: usize) -> Vec<u8> {
        let mut pixels = vec![0_u8; width * height * 4];
        for y in 0..height {
            for x in 0..width {
                let index = (y * width + x) * 4;
                if (x / 5 + y / 4) % 2 == 0 {
                    pixels[index] = ((x * 29 + y * 13) % 256) as u8;
                    pixels[index + 1] = ((x * 7 + y * 37) % 256) as u8;
                    pixels[index + 2] = ((x * 19 + y * 11) % 256) as u8;
                    pixels[index + 3] = if (x + y) % 3 == 0 { 137 } else { 255 };
                }
            }
        }
        pixels
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("fragment-blur", true)
            .int(
                "fragment_count",
                "param.fragment_count",
                MIN_COUNT,
                MAX_COUNT,
                DEFAULT_COUNT,
            )
            .int(
                "distance",
                "param.distance",
                MIN_DISTANCE,
                MAX_DISTANCE,
                DEFAULT_DISTANCE,
            )
            .float(
                "rotation",
                "param.rotation",
                0.0,
                MAX_ROTATION,
                DEFAULT_ROTATION,
            )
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
        let expected_keys = [
            "menu.fragment_blur",
            "param.distance",
            "param.fragment_count",
            "param.rotation",
        ];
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
            let keys = json_object_keys(text);
            assert_eq!(
                keys.iter().map(String::as_str).collect::<Vec<_>>(),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }

    #[test]
    fn parameters_fall_back_to_defaults_and_clamp() {
        let empty = Params::new();
        assert_eq!(fragment_count(&empty), 4);
        assert_eq!(distance(&empty), 8);
        assert_eq!(rotation(&empty), 0.0);

        let wrong_type = Params::new();
        assert_eq!(fragment_count(&wrong_type), 4);

        assert_eq!(fragment_count(&params(1, 8, 0.0)), 2);
        assert_eq!(fragment_count(&params(5000, 8, 0.0)), 200);
        assert_eq!(fragment_count(&params(69, 8, 0.0)), 69);
        assert_eq!(distance(&params(4, -3, 0.0)), 0);
        assert_eq!(distance(&params(4, 9_000, 0.0)), 400);
        assert_eq!(rotation(&params(4, 8, -45.0)), 0.0);
        assert_eq!(rotation(&params(4, 8, 800.0)), 360.0);
        assert_eq!(rotation(&params(4, 8, f32::NAN)), 0.0);
        assert_eq!(rotation(&params(4, 8, f32::INFINITY)), 0.0);

        // A float sent for an integer control falls back to the default.
        let mut mixed = Params::new();
        mixed.set("fragment_count", Value::Float32(7.0));
        mixed.set("distance", Value::Float32(8.0));
        assert_eq!(fragment_count(&mixed), 4);
        assert_eq!(distance(&mixed), 8);
    }

    #[test]
    fn offsets_lie_on_a_ring_within_the_distance() {
        for (count, dist, rot) in [
            (2_usize, 8_i32, 0.0_f32),
            (4, 8, 0.0),
            (4, 8, 90.0),
            (69, 139, 12.5),
            (200, 400, 359.0),
            (4, 0, 45.0),
        ] {
            let taps = offsets(count, dist, rot);
            assert_eq!(taps.len(), count);
            for &(dx, dy) in &taps {
                assert!(
                    dx.abs() <= dist && dy.abs() <= dist,
                    "offset ({dx}, {dy}) leaves the {dist} pixel ring"
                );
            }
            if dist == 0 {
                assert!(taps.iter().all(|&(dx, dy)| dx == 0 && dy == 0));
                continue;
            }
            // The first offset sits at `rot` degrees, measured clockwise from
            // +x because `dy` grows downwards.
            let start_angle = f64::from(rot) * (core::f64::consts::PI / 180.0);
            let first = taps[0];
            assert!(
                (f64::from(first.0) - f64::from(dist) * math::cos(start_angle)).abs() <= 0.5,
                "first offset x {first:?} is not at {rot} degrees"
            );
            assert!(
                (f64::from(first.1) + f64::from(dist) * math::sin(start_angle)).abs() <= 0.5,
                "first offset y {first:?} is not at {rot} degrees"
            );
            // Every offset sits on the ring's radius, up to integer rounding.
            for &(dx, dy) in &taps {
                let radius = math::hypot(f64::from(dx), f64::from(dy));
                assert!(
                    (radius - f64::from(dist)).abs() <= 1.0,
                    "offset ({dx}, {dy}) is not on the ring of radius {dist}"
                );
            }
        }

        // Opposite fragments of an even ring cancel each other, within rounding.
        let taps = offsets(6, 137, 20.0);
        for i in 0..3 {
            let (ax, ay) = taps[i];
            let (bx, by) = taps[i + 3];
            assert!(
                (ax + bx).abs() <= 1,
                "offsets {ax} and {bx} are not opposite"
            );
            assert!(
                (ay + by).abs() <= 1,
                "offsets {ay} and {by} are not opposite"
            );
        }
    }

    #[test]
    fn srgb_round_trip() {
        let lut = srgb_to_linear_table();
        assert_eq!(lut[0], 0.0);
        assert!((lut[255] - 1.0).abs() <= f64::EPSILON);
        for byte in 0..=255_u8 {
            let round_tripped = linear_to_srgb_u8(lut[usize::from(byte)]);
            assert_eq!(round_tripped, byte, "sRGB round trip failed at {byte}");
        }
    }

    #[test]
    fn zero_distance_repeats_the_picture() {
        let (w, h) = (17_usize, 11_usize);
        let pixels = picture(w, h);
        let expected = picture(w, h);
        for (count, rot) in [(2_i32, 0.0_f32), (4, 33.0), (69, 180.0), (200, 359.5)] {
            let out = render(w as u32, h as u32, &pixels, count, 0, rot);
            assert_eq!(out.len(), pixels.len());
            for index in 0..pixels.len() {
                assert_eq!(
                    out[index], expected[index],
                    "distance 0 changed byte {index} at count {count}, rotation {rot}"
                );
            }
        }
    }

    #[test]
    fn fragments_off_the_document_are_dropped() {
        let pixels = picture(3, 3);
        // With a distance of 8 on a 3 x 3 document, every fragment of every
        // pixel lands outside the document, so nothing is accumulated.
        let out = render(3, 3, &pixels, 4, 8, 0.0);
        assert!(
            out.iter().all(|&byte| byte == 0),
            "expected a fully transparent result"
        );
    }

    #[test]
    fn tiling_is_exact_in_document_coordinates() {
        let (w, h) = (24_u32, 16_u32);
        let pixels = picture(w as usize, h as usize);
        let ctx = context(w, h);
        let split_x = w / 2;
        let split_y = h / 2;

        for &(count, dist, rot) in &[
            (4_i32, 8_i32, 0.0_f32),
            (4, 8, 137.0),
            (69, 3, 25.0),
            (200, 400, 300.0),
            (2, 1, 0.0),
            (4, 0, 90.0),
        ] {
            let whole = render(w, h, &pixels, count, dist, rot);
            let halo = dist.max(0) as u32;

            for &(ox, oy, tw, th) in &[
                (0_u32, 0_u32, split_x, split_y),
                (split_x, 0_u32, w - split_x, split_y),
                (0_u32, split_y, split_x, h - split_y),
                (split_x, split_y, w - split_x, h - split_y),
            ] {
                // The halo holds the document pixels it covers and a sentinel
                // elsewhere, so a tile that read outside the document would
                // differ from the single-tile render.
                let side_w = tw + 2 * halo;
                let side_h = th + 2 * halo;
                let mut tile_pixels = vec![0_u8; side_w as usize * side_h as usize * 4];
                for ty in 0..side_h {
                    for tx in 0..side_w {
                        let doc_x = i64::from(ox) + i64::from(tx) - i64::from(halo);
                        let doc_y = i64::from(oy) + i64::from(ty) - i64::from(halo);
                        let index = (ty as usize * side_w as usize + tx as usize) * 4;
                        if doc_x >= 0 && doc_y >= 0 && doc_x < i64::from(w) && doc_y < i64::from(h)
                        {
                            let source = (doc_y as usize * w as usize + doc_x as usize) * 4;
                            tile_pixels[index..index + 4]
                                .copy_from_slice(&pixels[source..source + 4]);
                        } else {
                            tile_pixels[index] = 0xAB;
                            tile_pixels[index + 1] = 0xCD;
                            tile_pixels[index + 2] = 0xEF;
                        }
                    }
                }

                let region = wit::TileRegion {
                    out_x: ox,
                    out_y: oy,
                    out_w: tw,
                    out_h: th,
                    halo,
                };
                let view = TileView::from_wit(region, &tile_pixels).expect("tile view");
                let mut dst = TileMut::new(ox, oy, tw, th);
                FragmentBlur
                    .render_tile(&ctx, &params(count, dist, rot), None, &view, &mut dst)
                    .expect("render tile");
                let tile_out = dst.into_bytes();

                for ty in 0..th {
                    for tx in 0..tw {
                        let doc_x = i64::from(ox) + i64::from(tx);
                        let doc_y = i64::from(oy) + i64::from(ty);
                        let expected_at = (doc_y as usize * w as usize + doc_x as usize) * 4;
                        let tile_at = (ty as usize * tw as usize + tx as usize) * 4;
                        assert_eq!(
                            &tile_out[tile_at..tile_at + 4],
                            &whole[expected_at..expected_at + 4],
                            "tile at ({ox}, {oy}) differs at ({doc_x}, {doc_y}) for count {count}, distance {dist}, rotation {rot}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rendering_is_deterministic_and_covers_the_halo() {
        let (w, h) = (12_u32, 9_u32);
        let pixels = picture(w as usize, h as usize);
        let first = render(w, h, &pixels, 4, 8, 0.0);
        let second = render(w, h, &pixels, 4, 8, 0.0);
        assert_eq!(first, second, "two renders of one picture differ");
        assert_ne!(
            first, pixels,
            "the default settings leave the picture untouched"
        );
        assert_eq!(first.len(), pixels.len());
    }
}
