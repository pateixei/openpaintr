//! Soften Portrait: a blurred, warmed copy laid over a grayscale base with the
//! Overlay blend (Paint.NET 5.2 references 1110–1112).
//!
//! This is a first model fitted to Paint.NET 5.2. References 1110–1112 match
//! within a mean of 0.7 levels, and Warmth 0 on `source.png` matches within 0.4
//! levels. Warmth on saturated colors is approximate, with means of up to
//! 9.8 levels.
//!
//! The recipe works on sRGB-encoded values in `[0, 1]` (each byte divided by
//! 255), with no linearization. For a pixel with straight color `x = (r, g, b)`
//! and alpha `a`:
//!
//! 1. **Blurred layer.** The premultiplied color `a·x` and the alpha `a` are
//!    blurred by a separable Gaussian with `σ = 1.4 · Softness` over
//!    `R = ceil(3σ)` pixels, with the border clamped. The blurred color is
//!    divided by the blurred alpha `ab`, and is zero where `ab` is zero. At
//!    Softness 0 there is no blur: `xb = x` and `ab = a`.
//! 2. **Top layer.** `t = xb`, with red multiplied by `1 + Warmth/100` and blue
//!    by `1 − Warmth/100`. Then `Lighting · 0.0045` is added to all three
//!    channels, and each is clamped to `[0, 1]`.
//! 3. **Base layer.** `d = 0.299 r + 0.587 g + 0.114 b`, from the unblurred `x`,
//!    is the same in all three channels, with alpha `a`.
//! 4. **Overlay.** Per channel, `ov(d, t) = 2 d t` when `d < 0.5`, and otherwise
//!    `1 − 2 (1 − d)(1 − t)`.
//! 5. **Compositing.** The top layer `(t, ab)` goes over the base `(d, a)`:
//!    `ar = ab + a (1 − ab)` and
//!    `c = ((1 − ab) a d + (1 − a) ab t + ab a ov(d, t)) / ar`.
//!    The output is `round(c · 255)` per channel and `round(ar · 255)` for
//!    alpha, or `[0, 0, 0, 0]` where `ar` is zero. The output alpha can exceed
//!    the source's. That is intended and matches Paint.NET.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct SoftenPortrait;

/// `value` as `f64`, or `default` when `value` is not finite.
fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

/// The `softness` parameter, from 0 to 10 (default 5).
fn softness(params: &Params) -> f64 {
    finite_or(params.f32_or("softness", 5.0), 5.0).clamp(0.0, 10.0)
}

/// The `lighting` parameter, from -20 to 20 (default 0).
fn lighting(params: &Params) -> i32 {
    params.i32_or("lighting", 0).clamp(-20, 20)
}

/// The `warmth` parameter, from 0 to 20 (default 10).
fn warmth(params: &Params) -> i32 {
    params.i32_or("warmth", 10).clamp(0, 20)
}

/// The Gaussian's σ: `1.4 · Softness`.
fn sigma(softness: f64) -> f64 {
    1.4 * softness
}

/// The blur's reach `R = ceil(3σ)` in pixels, which is the halo. Zero without a blur.
fn halo(sigma: f64) -> u32 {
    math::ceil(3.0 * sigma) as u32
}

/// Normalized Gaussian weights for offsets `-R..=R`, or `[1]` without a blur.
fn kernel(sigma: f64) -> Vec<f64> {
    let r = halo(sigma) as i32;
    if r == 0 {
        return vec![1.0];
    }
    let two_sigma_sq = 2.0 * sigma * sigma;
    let weights: Vec<f64> = (-r..=r)
        .map(|k| {
            // exp(0) is exactly 1. Taking it directly also avoids 0 / 0 when
            // `two_sigma_sq` underflows to zero for a tiny softness.
            if k == 0 {
                1.0
            } else {
                let k = f64::from(k);
                math::exp(-(k * k) / two_sigma_sq)
            }
        })
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|w| w / sum).collect()
}

/// A pixel as straight values in `[0, 1]`: `[r, g, b, a]`.
fn straight([r, g, b, a]: [u8; 4]) -> [f64; 4] {
    [r, g, b, a].map(|c| f64::from(c) / 255.0)
}

/// A pixel as premultiplied values in `[0, 1]`: `[a·r, a·g, a·b, a]`.
fn premultiplied(pixel: [u8; 4]) -> [f64; 4] {
    let [r, g, b, a] = straight(pixel);
    [a * r, a * g, a * b, a]
}

/// Adds `weight · value` to the four running sums.
fn add_scaled(sums: &mut [f64; 4], value: [f64; 4], weight: f64) {
    for (sum, v) in sums.iter_mut().zip(value) {
        *sum += weight * v;
    }
}

/// The horizontal pass of the blur. For the rows `-r` to `out_h + r - 1`, it
/// gives the weighted premultiplied sums of every output column, row by row.
fn horizontal_pass(
    src: &TileView,
    weights: &[f64],
    r: i32,
    out_w: i32,
    out_h: i32,
) -> Vec<[f64; 4]> {
    let row = out_w as usize;
    // `line[i]` holds the premultiplied source pixel at column `i - r`.
    let mut line = vec![[0.0_f64; 4]; row + 2 * r as usize];
    let mut rows = vec![[0.0_f64; 4]; (out_h + 2 * r) as usize * row];
    for (ri, y) in (-r..out_h + r).enumerate() {
        for (i, px) in line.iter_mut().enumerate() {
            *px = premultiplied(src.rgba8(i as i32 - r, y));
        }
        for (x, out) in rows[ri * row..(ri + 1) * row].iter_mut().enumerate() {
            let mut sums = [0.0_f64; 4];
            for (k, &w) in weights.iter().enumerate() {
                add_scaled(&mut sums, line[x + k], w);
            }
            *out = sums;
        }
    }
    rows
}

/// Divides the blurred premultiplied sums by the blurred alpha, giving
/// `[xb, ab]`. Where the blurred alpha is zero, the color is zero.
fn unpremultiply(sums: [f64; 4]) -> [f64; 4] {
    let ab = sums[3];
    if ab > 0.0 {
        [sums[0] / ab, sums[1] / ab, sums[2] / ab, ab]
    } else {
        [0.0, 0.0, 0.0, ab]
    }
}

/// The top layer's color from the blurred color `xb`. Warmth scales red up and
/// blue down, then Lighting is added to every channel. Each is clamped to `[0, 1]`.
fn top_color(xb: [f64; 3], warmth: i32, lighting: i32) -> [f64; 3] {
    let w = f64::from(warmth) / 100.0;
    let offset = f64::from(lighting) * 0.0045;
    [
        (xb[0] * (1.0 + w) + offset).clamp(0.0, 1.0),
        (xb[1] + offset).clamp(0.0, 1.0),
        (xb[2] * (1.0 - w) + offset).clamp(0.0, 1.0),
    ]
}

/// The Overlay blend of one channel, with base `d` and top `t`.
fn overlay(d: f64, t: f64) -> f64 {
    if d < 0.5 {
        2.0 * d * t
    } else {
        1.0 - 2.0 * (1.0 - d) * (1.0 - t)
    }
}

/// `round(clamp(v) · 255)` as a byte.
fn to_byte(v: f64) -> u8 {
    math::round(v.clamp(0.0, 1.0) * 255.0) as u8
}

/// One output pixel. The base comes from the unblurred `source`, and the top
/// layer `top` (`[xb, ab]`) is composited over it: steps 3 to 5 of the recipe.
fn composite(source: [u8; 4], top: [f64; 4], warmth: i32, lighting: i32) -> [u8; 4] {
    let [r, g, b, a] = straight(source);
    let d = 0.299 * r + 0.587 * g + 0.114 * b;
    let ab = top[3];
    let t = top_color([top[0], top[1], top[2]], warmth, lighting);
    let ar = ab + a * (1.0 - ab);
    if ar <= 0.0 {
        return [0, 0, 0, 0];
    }
    let channel = |tc: f64| {
        to_byte(((1.0 - ab) * a * d + (1.0 - a) * ab * tc + ab * a * overlay(d, tc)) / ar)
    };
    [channel(t[0]), channel(t[1]), channel(t[2]), to_byte(ar)]
}

impl EffectPlugin for SoftenPortrait {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            halo(sigma(softness(params))),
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
        let sigma = sigma(softness(params));
        let r = halo(sigma) as i32;
        let weights = kernel(sigma);
        let (warmth, lighting) = (warmth(params), lighting(params));
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        let row = out_w as usize;
        let horizontal = if r > 0 {
            horizontal_pass(src, &weights, r, out_w, out_h)
        } else {
            Vec::new()
        };
        for y in 0..out_h {
            for x in 0..out_w {
                let source = src.rgba8(x, y);
                let top = if r == 0 {
                    straight(source)
                } else {
                    // Vertical pass: the weighted sum down the column.
                    let mut sums = [0.0_f64; 4];
                    for (k, &w) in weights.iter().enumerate() {
                        add_scaled(
                            &mut sums,
                            horizontal[(y as usize + k) * row + x as usize],
                            w,
                        );
                    }
                    unpremultiply(sums)
                };
                dst.set_rgba8(x as u32, y as u32, composite(source, top, warmth, lighting));
            }
        }
        Ok(())
    }
}

export_effect!(SoftenPortrait);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::{Value, ui::UiBuilder, wit};

    /// Parameters with the given softness, lighting, and warmth.
    fn settings(softness: f32, lighting: i32, warmth: i32) -> Params {
        let mut params = Params::new();
        params.set("softness", Value::Float32(softness));
        params.set("lighting", Value::Int32(lighting));
        params.set("warmth", Value::Int32(warmth));
        params
    }

    /// Renders a `width × height` image as one tile. The halo is filled with the
    /// edge pixels (the Clamp border), as the host does at the document's edges.
    fn render(params: &Params, width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let ctx = OperationContext {
            doc_width: width,
            doc_height: height,
            primary: [0; 4],
            secondary: [0; 4],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let reach = SoftenPortrait.plan_render(&ctx, params).unwrap().halo as i64;
        let (w, h) = (i64::from(width), i64::from(height));
        let mut padded = Vec::new();
        for y in -reach..h + reach {
            for x in -reach..w + reach {
                let index = (y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize * 4;
                padded.extend_from_slice(&pixels[index..index + 4]);
            }
        }
        let region = wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: width,
            out_h: height,
            halo: reach as u32,
        };
        let src = TileView::from_wit(region, &padded).unwrap();
        let mut dst = TileMut::new(0, 0, width, height);
        SoftenPortrait
            .render_tile(&ctx, params, None, &src, &mut dst)
            .unwrap();
        dst.into_bytes()
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("soften-portrait", true)
            .float("softness", "param.softness", 0.0, 10.0, 5.0)
            .int("lighting", "param.lighting", -20, 20, 0)
            .int("warmth", "param.warmth", 0, 20, 10)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    fn json_object_keys(text: &str) -> Vec<String> {
        let mut keys: Vec<String> = text
            .lines()
            .filter_map(|line| {
                let after_quote = line.trim().strip_prefix('"')?;
                let (key, _) = after_quote.split_once("\":")?;
                Some(key.to_owned())
            })
            .collect();
        keys.sort();
        keys
    }

    #[test]
    fn i18n_catalogs_have_matching_keys() {
        let expected_keys = [
            "menu.soften_portrait",
            "param.lighting",
            "param.softness",
            "param.warmth",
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
            assert_eq!(
                json_object_keys(text),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }

    #[test]
    fn an_opaque_color_matches_paint_net_reference_1112() {
        // Pure overlay arithmetic: no blur (Softness 0), Lighting +20, Warmth 0.
        let out = render(&settings(0.0, 20, 0), 1, 1, &[200, 60, 40, 255]);
        assert_eq!(out, [174, 65, 49, 255]);
    }

    #[test]
    fn a_gray_is_the_overlay_of_itself() {
        // Without warmth or lighting, an opaque gray v gives overlay(v, v).
        for (v, expected) in [(0_u8, 0_u8), (64, 32), (192, 224), (255, 255)] {
            let out = render(&settings(0.0, 0, 0), 1, 1, &[v, v, v, 255]);
            assert!(
                out[..3].iter().all(|&c| c.abs_diff(expected) <= 1),
                "gray {v} gave {out:?}"
            );
            assert_eq!(out[3], 255);
        }
    }

    #[test]
    fn the_halo_is_three_sigma_and_matches_the_manifest() {
        assert_eq!(halo(sigma(0.0)), 0);
        assert_eq!(halo(sigma(5.0)), 21);
        // The manifest's max_halo_px is 42, which is the halo at Softness 10.
        assert_eq!(halo(sigma(10.0)), 42);
        let weights = kernel(sigma(5.0));
        assert_eq!(weights.len(), 43);
        assert!((weights.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert_eq!(kernel(sigma(0.0)), vec![1.0]);
    }

    #[test]
    fn opaque_pixels_stay_opaque_and_alpha_can_grow() {
        // One opaque pixel among transparent ones: it stays opaque, and its
        // transparent neighbors gain alpha from the blur.
        let mut row = vec![0_u8; 9 * 4];
        row[16..20].copy_from_slice(&[200, 60, 40, 255]);
        let out = render(&settings(5.0, 0, 10), 9, 1, &row);
        assert_eq!(out[16 + 3], 255);
        assert!(out[12 + 3] > 0 && out[20 + 3] > 0);
    }

    #[test]
    fn transparent_pixels_stay_transparent() {
        let out = render(&settings(5.0, 10, 10), 3, 3, &[0_u8; 36]);
        assert_eq!(out, [0_u8; 36]);
    }

    #[test]
    fn the_separable_blur_matches_a_direct_two_dimensional_blur() {
        // A 7 × 5 image of varied colors and alphas, blurred at Softness 1.
        let (w, h) = (7_i64, 5_i64);
        let pixels: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let v = (i * 37 % 256) as u8;
                [v, 255 - v, (i * 91 % 256) as u8, (i * 53 % 256) as u8]
            })
            .collect();
        let at = |x: i64, y: i64| -> [u8; 4] {
            let i = ((y * w + x) * 4) as usize;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        let sigma = sigma(1.0);
        let weights = kernel(sigma);
        let reach = halo(sigma) as i64;
        let out = render(&settings(1.0, 0, 10), w as u32, h as u32, &pixels);
        for y in 0..h {
            for x in 0..w {
                // Sum the premultiplied neighborhood directly, with the border clamped.
                let mut sums = [0.0_f64; 4];
                for (j, &wy) in weights.iter().enumerate() {
                    for (i, &wx) in weights.iter().enumerate() {
                        let sx = (x + i as i64 - reach).clamp(0, w - 1);
                        let sy = (y + j as i64 - reach).clamp(0, h - 1);
                        add_scaled(&mut sums, premultiplied(at(sx, sy)), wx * wy);
                    }
                }
                let expected = composite(at(x, y), unpremultiply(sums), 10, 0);
                let index = ((y * w + x) * 4) as usize;
                for (c, &e) in expected.iter().enumerate() {
                    let got = out[index + c];
                    assert!(
                        got.abs_diff(e) <= 1,
                        "pixel ({x}, {y}) channel {c}: {got} vs {e}"
                    );
                }
            }
        }
    }

    #[test]
    fn warmth_and_lighting_shape_the_top_layer() {
        // Warmth scales red by 1 + W/100 and blue by 1 − W/100, and keeps green.
        let warm = top_color([0.5, 0.5, 0.5], 20, 0);
        assert!((warm[0] - 0.6).abs() < 1e-12);
        assert!((warm[1] - 0.5).abs() < 1e-12);
        assert!((warm[2] - 0.4).abs() < 1e-12);
        // Lighting adds 0.0045 per step to every channel; the result is clamped.
        let lit = top_color([0.5, 0.5, 0.5], 0, 20);
        assert!((lit[0] - 0.59).abs() < 1e-12);
        assert_eq!(top_color([0.95; 3], 0, 20), [1.0; 3]);
    }

    #[test]
    fn parameters_are_clamped_and_non_finite_values_take_the_default() {
        let mut params = Params::new();
        params.set("softness", Value::Float32(f32::NAN));
        assert_eq!(softness(&params), 5.0);
        params.set("softness", Value::Float32(99.0));
        assert_eq!(softness(&params), 10.0);
        params.set("softness", Value::Float32(-3.0));
        assert_eq!(softness(&params), 0.0);
        params.set("lighting", Value::Int32(50));
        assert_eq!(lighting(&params), 20);
        params.set("warmth", Value::Int32(-7));
        assert_eq!(warmth(&params), 0);
        assert_eq!(lighting(&Params::new()), 0);
        assert_eq!(warmth(&Params::new()), 10);
    }
}
