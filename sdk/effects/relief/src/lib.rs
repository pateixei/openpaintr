//! Relief: a 3×3 directional emboss-style convolution fitted to Paint.NET 5.2's
//! `Stylize > Relief`. Its taps come from the angle `r` with a step of
//! `pi / 4`: every tap is `cos(r + k * pi / 4)` except the centre, which is
//! `1.0`. The convolution runs on all four straight RGBA8 channels — Paint.NET
//! convolves alpha like any other channel — and each sum is rounded and clamped
//! to `[0.0, 255.0]`.
//!
//! Verified bit-exact against Paint.NET 5.2 references: tests 396–402 (the
//! default 45°, the −180° and 180° extremes, and 90° on an antialiased image).

use core::f64::consts::FRAC_PI_4;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Relief;

/// The `angle` parameter in degrees, clamped to `[-180.0, 180.0]`, with `45.0`
/// as the fallback when the value is not finite.
fn angle(params: &Params) -> f64 {
    let raw = params.f32_or("angle", 45.0);
    if raw.is_finite() {
        f64::from(raw.clamp(-180.0, 180.0))
    } else {
        45.0
    }
}

/// The 3×3 kernel for `radians`, in row order `ky = -1, 0, +1` and column order
/// `kx = -1, 0, +1`.
fn kernel(radians: f64) -> [[f64; 3]; 3] {
    [
        [
            math::cos(radians + FRAC_PI_4),
            math::cos(radians + 2.0 * FRAC_PI_4),
            math::cos(radians + 3.0 * FRAC_PI_4),
        ],
        [
            math::cos(radians),
            1.0,
            math::cos(radians + 4.0 * FRAC_PI_4),
        ],
        [
            math::cos(radians - FRAC_PI_4),
            math::cos(radians - 2.0 * FRAC_PI_4),
            math::cos(radians - 3.0 * FRAC_PI_4),
        ],
    ]
}

impl EffectPlugin for Relief {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            1,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let kernel = kernel(angle(params).to_radians());
        let out_w = dst.width() as usize;
        let out_h = dst.height() as usize;

        for y in 0..out_h {
            for x in 0..out_w {
                let mut acc = [0.0_f64; 4];
                for ky in -1_i32..=1 {
                    for kx in -1_i32..=1 {
                        let px = src.rgba8(x as i32 + kx, y as i32 + ky);
                        let weight = kernel[(ky + 1) as usize][(kx + 1) as usize];
                        for (channel, sample) in acc.iter_mut().zip(px) {
                            *channel += weight * f64::from(sample);
                        }
                    }
                }
                let mut out = [0_u8; 4];
                for (channel, value) in out.iter_mut().zip(acc) {
                    *channel = math::round(value).clamp(0.0, 255.0) as u8;
                }
                dst.set_rgba8(x as u32, y as u32, out);
            }
        }
        Ok(())
    }
}

export_effect!(Relief);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    const CTX: OperationContext = OperationContext {
        doc_width: 3,
        doc_height: 1,
        primary: [0, 0, 0, 255],
        secondary: [255, 255, 255, 255],
        sel_bounds: None,
        seed: 0,
        dpi_x: 96.0,
        dpi_y: 96.0,
    };

    fn params_with_angle(value: f32) -> Params {
        let mut params = Params::new();
        params.set("angle", openpdnr_plugin_sdk::Value::Float32(value));
        params
    }

    /// The document's pixels expanded to `(w + 2) × (h + 2)` with a Clamp border.
    fn expanded(w: u32, h: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for y in -1_i64..(i64::from(h) + 1) {
            for x in -1_i64..(i64::from(w) + 1) {
                let sx = x.clamp(0, i64::from(w) - 1) as usize;
                let sy = y.clamp(0, i64::from(h) - 1) as usize;
                bytes.extend_from_slice(&pixels[sy * w as usize + sx]);
            }
        }
        bytes
    }

    fn tile(region_w: u32, region_h: u32, halo: u32, bytes: &[u8]) -> TileView<'_> {
        let region = openpdnr_plugin_sdk::wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: region_w,
            out_h: region_h,
            halo,
        };
        TileView::from_wit(region, bytes).expect("tile view")
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("relief", true)
            .angle("angle", "param.angle", 45.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn angle_defaults_clamps_and_rejects_non_finite() {
        assert_eq!(angle(&Params::new()), 45.0);
        for value in [0.0_f32, 45.0, -45.0, 180.0, -180.0] {
            assert_eq!(angle(&params_with_angle(value)), f64::from(value));
        }
        for value in [360.0_f32, 270.0, 1_000.0] {
            assert_eq!(angle(&params_with_angle(value)), 180.0);
        }
        for value in [-360.0_f32, -270.0, -1_000.0] {
            assert_eq!(angle(&params_with_angle(value)), -180.0);
        }
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(angle(&params_with_angle(value)), 45.0);
        }
    }

    #[test]
    fn kernel_taps_follow_the_angle() {
        // At 0° the taps are cos(k * pi / 4) with the centre fixed at 1.0.
        let k = kernel(0.0);
        let eighth = math::cos(FRAC_PI_4);
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-12, "{a} != {b}");
        close(k[0][0], eighth);
        close(k[0][1], 0.0);
        close(k[0][2], -eighth);
        close(k[1][0], 1.0);
        close(k[1][1], 1.0);
        close(k[1][2], -1.0);
        close(k[2][0], eighth);
        close(k[2][1], 0.0);
        close(k[2][2], -eighth);

        // Every tap stays within `[-1, 1]`, and the kernel of `r` equals the
        // kernel of `r` plus a whole turn.
        let quarter = f64::from(45.0_f32).to_radians();
        let plain = kernel(quarter);
        let full_turn = kernel(quarter + 2.0 * core::f64::consts::PI);
        for row in 0..3 {
            for col in 0..3 {
                assert!(plain[row][col].abs() <= 1.0);
                close(full_turn[row][col], plain[row][col]);
            }
        }

        // At 90° the taps are cos(90° + k * 45°): the column of the 0° kernel
        // becomes its row, and the zeros move to the centre row's flanks.
        let turned = kernel(f64::from(90.0_f32).to_radians());
        close(turned[0][0], -eighth);
        close(turned[0][1], -1.0);
        close(turned[0][2], -eighth);
        close(turned[1][0], 0.0);
        close(turned[1][1], 1.0);
        close(turned[1][2], 0.0);
        close(turned[2][0], eighth);
        close(turned[2][1], 1.0);
        close(turned[2][2], eighth);
    }

    /// The specification, written out once more over an expanded document.
    fn specified(image: &[[u8; 4]], w: u32, h: u32, degrees: f32) -> Vec<[u8; 4]> {
        let kernel = kernel(f64::from(degrees).to_radians());
        let mut out = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let mut acc = [0.0_f64; 4];
                for ky in -1_i32..=1 {
                    for kx in -1_i32..=1 {
                        let sx = (x + kx).clamp(0, w as i32 - 1) as usize;
                        let sy = (y + ky).clamp(0, h as i32 - 1) as usize;
                        for (channel, sample) in acc.iter_mut().zip(image[sy * w as usize + sx]) {
                            *channel +=
                                kernel[(ky + 1) as usize][(kx + 1) as usize] * f64::from(sample);
                        }
                    }
                }
                out.push(acc.map(|value| math::round(value).clamp(0.0, 255.0) as u8));
            }
        }
        out
    }

    #[test]
    fn render_tile_matches_the_specification() {
        let pixels: Vec<[u8; 4]> = vec![
            [10, 20, 30, 240],
            [200, 128, 64, 0],
            [0, 255, 128, 128],
            [255, 255, 255, 255],
        ];
        let (w, h) = (2_u32, 2_u32);
        let bytes = expanded(w, h, &pixels);
        let plugin = Relief;

        for degrees in [-180.0_f32, -90.0, 0.0, 45.0, 90.0, 180.0] {
            let view = tile(w, h, 1, &bytes);
            let mut dst = TileMut::new(0, 0, w, h);
            plugin
                .render_tile(&CTX, &params_with_angle(degrees), None, &view, &mut dst)
                .expect("render tile");
            let expected = specified(&pixels, w, h, degrees);
            let out = dst.into_bytes();
            for index in 0..expected.len() {
                assert_eq!(
                    &out[index * 4..index * 4 + 4],
                    &expected[index][..],
                    "angle {degrees}, pixel {index}"
                );
            }
        }
    }

    #[test]
    fn flat_image_convolves_to_its_own_value_plus_the_kernel_sum() {
        // A constant image of value `v` gives `round(v * sum(kernel))`, clamped.
        let value = [100_u8, 150, 200, 90];
        let pixels = [value; 9];
        let bytes = expanded(3, 3, &pixels);
        let kernel = kernel(f64::from(45.0_f32).to_radians());
        let sum: f64 = kernel.iter().flatten().sum();
        let expected: [u8; 4] =
            value.map(|v| math::round(f64::from(v) * sum).clamp(0.0, 255.0) as u8);

        let view = tile(3, 3, 1, &bytes);
        let mut dst = TileMut::new(0, 0, 3, 3);
        Relief
            .render_tile(&CTX, &params_with_angle(45.0), None, &view, &mut dst)
            .expect("render tile");
        let out = dst.into_bytes();
        for index in 0..9 {
            assert_eq!(&out[index * 4..index * 4 + 4], &expected[..]);
        }
    }

    #[test]
    fn plan_requests_a_one_pixel_clamped_halo() {
        let plan = Relief.plan_render(&CTX, &Params::new()).expect("plan");
        assert_eq!(plan.halo, 1);
        assert_eq!(plan.border, BorderMode::Clamp);
        assert_eq!(plan.format, PixelFormat::Rgba8Unorm);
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
        let expected_keys = ["menu.relief", "param.angle"];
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
}
