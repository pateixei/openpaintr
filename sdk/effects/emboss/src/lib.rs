//! Emboss: the Paint.NET 5.2 `Stylize > Emboss` built-in effect.
//!
//! A 3x3 directional convolution weighted by the emboss angle. Every output
//! pixel keeps the source alpha bit-for-bit; a fully transparent source pixel
//! becomes the neutral grey `[128, 128, 128, 0]`. Otherwise the convolution
//! sums each neighbour's Rec.601 luma divided by the square of its alpha
//! fraction (undoing the darkening of partial transparency), scaled by the
//! centre alpha fraction and offset by 128, then clamped to `0..=255`.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Emboss;

const LUMA_R: f64 = 0.299;
const LUMA_G: f64 = 0.587;
const LUMA_B: f64 = 0.114;
/// The quarter turn between neighbouring emboss kernel weights.
const QUARTER_TURN: f64 = core::f64::consts::FRAC_PI_4;

/// The `angle` parameter in radians. A missing, non-finite, or out-of-range
/// value falls back inside `[0.0, 360.0]` degrees.
fn angle_radians(params: &Params) -> f64 {
    let raw = params.f32_or("angle", 0.0);
    if !raw.is_finite() {
        return 0.0;
    }
    f64::from(raw.clamp(0.0, 360.0)).to_radians()
}

/// The 3x3 emboss kernel at `r` radians, indexed `[row][column]` with the
/// row above first: `[cos(r+45°), cos(r+90°), cos(r+135°)]`, then
/// `[cos(r), 0, cos(r+180°)]`, then `[cos(r-45°), cos(r-90°), cos(r-135°)]`.
fn emboss_kernel(r: f64) -> [[f64; 3]; 3] {
    [
        [
            math::cos(r + QUARTER_TURN),
            math::cos(r + 2.0 * QUARTER_TURN),
            math::cos(r + 3.0 * QUARTER_TURN),
        ],
        [math::cos(r), 0.0, math::cos(r + 4.0 * QUARTER_TURN)],
        [
            math::cos(r - QUARTER_TURN),
            math::cos(r - 2.0 * QUARTER_TURN),
            math::cos(r - 3.0 * QUARTER_TURN),
        ],
    ]
}

/// One neighbour sample: its Rec.601 luma divided by the square of its alpha
/// fraction, or `0.0` when its alpha is zero.
fn sample(rgba: [u8; 4]) -> f64 {
    let [r, g, b, a] = rgba;
    if a == 0 {
        0.0
    } else {
        let af = f64::from(a) / 255.0;
        (LUMA_R * f64::from(r) + LUMA_G * f64::from(g) + LUMA_B * f64::from(b)) / (af * af)
    }
}

impl EffectPlugin for Emboss {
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
        let kernel = emboss_kernel(angle_radians(params));
        let out_w = dst.width() as usize;
        let out_h = dst.height() as usize;

        for y in 0..out_h {
            for x in 0..out_w {
                let center = src.rgba8(x as i32, y as i32);
                let a0 = center[3];
                let pixel = if a0 == 0 {
                    [128, 128, 128, 0]
                } else {
                    let mut sum = 0.0;
                    for (ky, row) in kernel.iter().enumerate() {
                        let sy = y as i32 + ky as i32 - 1;
                        for (kx, &weight) in row.iter().enumerate() {
                            let sx = x as i32 + kx as i32 - 1;
                            sum += weight * sample(src.rgba8(sx, sy));
                        }
                    }
                    let v =
                        math::round(128.0 + sum * (f64::from(a0) / 255.0)).clamp(0.0, 255.0) as u8;
                    [v, v, v, a0]
                };
                dst.set_rgba8(x as u32, y as u32, pixel);
            }
        }
        Ok(())
    }
}

export_effect!(Emboss);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    /// Renders the full `w × h` tile at the origin of a `w × h` document,
    /// reading the extended `(w+2) × (h+2)` halo input from `pixels`.
    fn render(w: u32, h: u32, pixels: &[u8], angle: f32) -> Vec<u8> {
        let region = openpdnr_plugin_sdk::wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: w,
            out_h: h,
            halo: 1,
        };
        let view = TileView::from_wit(region, pixels).expect("tile view");
        let ctx = OperationContext {
            doc_width: w,
            doc_height: h,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let mut params = Params::new();
        params.set("angle", openpdnr_plugin_sdk::Value::Float32(angle));
        let mut dst = TileMut::new(0, 0, w, h);
        Emboss
            .render_tile(&ctx, &params, None, &view, &mut dst)
            .expect("render");
        dst.into_bytes()
    }

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            pixels.extend_from_slice(&rgba);
        }
        pixels
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("emboss", true)
            .float("angle", "param.angle", 0.0, 360.0, 0.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn i18n_catalogs_have_matching_keys() {
        let expected_keys = ["menu.emboss", "param.angle"];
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
            assert_eq!(keys, expected_keys, "catalog {lang} has mismatched keys");
        }
    }

    #[test]
    fn kernel_at_zero_angle_matches_the_paint_net_weights() {
        let kernel = emboss_kernel(0.0);
        let root = 2.0_f64.sqrt() / 2.0;
        assert!((kernel[0][0] - root).abs() < 1e-12);
        assert!(kernel[0][1].abs() < 1e-12);
        assert!((kernel[0][2] + root).abs() < 1e-12);
        assert_eq!(kernel[1], [1.0, 0.0, -1.0]);
        assert!((kernel[2][0] - root).abs() < 1e-12);
        assert!(kernel[2][1].abs() < 1e-12);
        assert!((kernel[2][2] + root).abs() < 1e-12);
    }

    #[test]
    fn kernel_at_180_negates_the_kernel_at_zero() {
        let zero = emboss_kernel(0.0);
        let half = emboss_kernel(180.0_f64.to_radians());
        for row in 0..3 {
            for col in 0..3 {
                assert!((zero[row][col] + half[row][col]).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn angle_clamps_and_falls_back() {
        let mut params = Params::new();
        assert_eq!(angle_radians(&params), 0.0);
        params.set("angle", openpdnr_plugin_sdk::Value::Float32(f32::NAN));
        assert_eq!(angle_radians(&params), 0.0);
        params.set("angle", openpdnr_plugin_sdk::Value::Float32(720.0));
        assert!((angle_radians(&params) - 360.0_f64.to_radians()).abs() < 1e-12);
        params.set("angle", openpdnr_plugin_sdk::Value::Float32(-90.0));
        assert_eq!(angle_radians(&params), 0.0);
    }

    #[test]
    fn transparent_pixels_become_neutral_grey() {
        // A 3x3 document tile; the whole halo-included input is transparent.
        let pixels = solid(5, 5, [200, 100, 50, 0]);
        let out = render(3, 3, &pixels, 0.0);
        for i in 0..9 {
            let px = [out[i * 4], out[i * 4 + 1], out[i * 4 + 2], out[i * 4 + 3]];
            assert_eq!(px, [128, 128, 128, 0], "pixel {i}");
        }
    }

    #[test]
    fn flat_opaque_input_stays_at_neutral_grey() {
        let pixels = solid(5, 5, [90, 140, 200, 255]);
        let out = render(3, 3, &pixels, 0.0);
        for i in 0..9 {
            let px = [out[i * 4], out[i * 4 + 1], out[i * 4 + 2], out[i * 4 + 3]];
            // Every neighbour has the same luma, and the zero-angle kernel's
            // weights sum to zero, so the effect pixel stays at 128.
            assert_eq!(px, [128, 128, 128, 255], "pixel {i}");
        }
    }

    #[test]
    fn output_keeps_source_alpha_on_a_gradient() {
        let w = 7_u32;
        let h = 5_u32;
        let mut pixels = Vec::with_capacity(((w + 2) * (h + 2) * 4) as usize);
        for y in 0..(h + 2) {
            for x in 0..(w + 2) {
                let a = ((x * 13 + y * 29) % 256) as u8;
                pixels.push((x * 7) as u8);
                pixels.push((y * 11) as u8);
                pixels.push(((x + y) * 5) as u8);
                pixels.push(a);
            }
        }
        let out = render(w, h, &pixels, 135.0);
        for y in 0..h {
            for x in 0..w {
                let idx = ((y + 1) * (w + 2) + x + 1) as usize * 4;
                let oi = (y * w + x) as usize * 4;
                assert_eq!(out[oi + 3], pixels[idx + 3]);
                assert_eq!(out[oi], out[oi + 1]);
                assert_eq!(out[oi], out[oi + 2]);
            }
        }
    }

    #[test]
    fn gradient_matches_an_independent_reference() {
        let w = 6_u32;
        let h = 6_u32;
        let iw = (w + 2) as usize;
        let ih = (h + 2) as usize;
        let mut pixels = vec![0_u8; iw * ih * 4];
        for y in 0..ih {
            for x in 0..iw {
                let i = (y * iw + x) * 4;
                pixels[i] = ((x * 37 + 11) % 256) as u8;
                pixels[i + 1] = ((y * 53 + 7) % 256) as u8;
                pixels[i + 2] = ((x * 17 + y * 23) % 256) as u8;
                pixels[i + 3] = ((x * 11 + y * 3) % 251) as u8;
            }
        }

        let angle = 210.0_f64;
        let r = angle.to_radians();
        let kernel = [
            [
                math::cos(r + QUARTER_TURN),
                math::cos(r + 2.0 * QUARTER_TURN),
                math::cos(r + 3.0 * QUARTER_TURN),
            ],
            [math::cos(r), 0.0, math::cos(r + 4.0 * QUARTER_TURN)],
            [
                math::cos(r - QUARTER_TURN),
                math::cos(r - 2.0 * QUARTER_TURN),
                math::cos(r - 3.0 * QUARTER_TURN),
            ],
        ];

        let out = render(w, h, &pixels, angle as f32);
        for y in 0..h {
            for x in 0..w {
                let cx = (x + 1) as usize;
                let cy = (y + 1) as usize;
                let ci = (cy * iw + cx) * 4;
                let a0 = pixels[ci + 3];
                let expected = if a0 == 0 {
                    [128, 128, 128, 0]
                } else {
                    let mut sum = 0.0;
                    for (ky, row) in kernel.iter().enumerate() {
                        for (kx, &weight) in row.iter().enumerate() {
                            let sx = cx as i32 + kx as i32 - 1;
                            let sy = cy as i32 + ky as i32 - 1;
                            let i = (sy as usize * iw + sx as usize) * 4;
                            let [nr, ng, nb, na] =
                                [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]];
                            if na != 0 {
                                let af = f64::from(na) / 255.0;
                                sum += weight
                                    * (0.299 * f64::from(nr)
                                        + 0.587 * f64::from(ng)
                                        + 0.114 * f64::from(nb))
                                    / (af * af);
                            }
                        }
                    }
                    let v =
                        math::round(128.0 + sum * (f64::from(a0) / 255.0)).clamp(0.0, 255.0) as u8;
                    [v, v, v, a0]
                };
                let oi = (y * w + x) as usize * 4;
                assert_eq!(
                    [out[oi], out[oi + 1], out[oi + 2], out[oi + 3]],
                    expected,
                    "pixel ({x}, {y})"
                );
            }
        }
    }
}
