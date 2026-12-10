//! Edge Detect: optional premultiplied sRGB Gaussian pre-blur followed by
//! Sobel or Prewitt gradient-squared edge detection (Direct2D EdgeDetection
//! model fitted to Paint.NET 5.2 references). With Overlay Edges, the edge
//! image is subtracted from the source in straight sRGB and the source's alpha
//! is kept (tests 777–779 and 784).

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct EdgeDetect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Algorithm {
    Sobel,
    /// Same unnormalized `strength * (gx^2 + gy^2)` scaling as Sobel
    /// (tests 780–783).
    Prewitt,
}

/// The `overlay_edges` check box (default off).
fn overlay_edges(params: &Params) -> bool {
    params.bool_or("overlay_edges", false)
}

/// The `strength` parameter, clamped to `[0.0, 1.0]`.
fn strength(params: &Params) -> f64 {
    let raw = params.f32_or("strength", 0.5);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 1.0))
    } else {
        0.5
    }
}

/// The `blurring` parameter, clamped to `[0.0, 10.0]`.
fn blurring(params: &Params) -> f64 {
    let raw = params.f32_or("blurring", 0.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 10.0))
    } else {
        0.0
    }
}

/// The `algorithm` choice: `0` = Sobel, `1` = Prewitt (default Sobel).
fn algorithm(params: &Params) -> Algorithm {
    match params.choice_or("algorithm", 0) {
        1 => Algorithm::Prewitt,
        _ => Algorithm::Sobel,
    }
}

/// Half-width of the 1D pre-blur kernel: `0` when `blurring <= 0.0`, otherwise
/// `ceil(3.0 * blurring).max(1)` (matching Direct2D's `sigma = blurring`
/// truncated at 3 sigma).
fn blur_half(blurring: f64) -> u32 {
    if blurring <= 0.0 {
        0
    } else {
        (math::ceil(3.0 * blurring) as u32).max(1)
    }
}

/// Normalized 1D Gaussian weights with `sigma = blurring` for `-h..=h`.
fn blur_kernel(blurring: f64) -> Vec<f64> {
    let h = blur_half(blurring) as i32;
    if h == 0 {
        return vec![1.0];
    }
    let two_sigma_sq = 2.0 * blurring * blurring;
    let mut weights = Vec::with_capacity((2 * h + 1) as usize);
    let mut sum = 0.0;
    for i in -h..=h {
        let d = f64::from(i);
        let w = math::exp(-(d * d) / two_sigma_sq);
        weights.push(w);
        sum += w;
    }
    for w in &mut weights {
        *w /= sum;
    }
    weights
}

/// Prepares the `(out_w + 2) × (out_h + 2)` sRGB `[0.0..=1.0]` stage buffer
/// covering `-1..=out_w` and `-1..=out_h` around the output tile.
fn prepare_stage(src: &TileView, out_w: usize, out_h: usize, blur_sigma: f64) -> Vec<[f64; 3]> {
    let stage_w = out_w + 2;
    let stage_h = out_h + 2;

    if blur_sigma <= 0.0 {
        let mut stage = Vec::with_capacity(stage_w * stage_h);
        for sy in -1..=(out_h as i32) {
            for sx in -1..=(out_w as i32) {
                let [r, g, b, a] = src.rgba8(sx, sy);
                if a == 0 {
                    // Direct2D converts premultiplied-alpha pixels to straight sRGB
                    // with 0 alpha mapped to 0 RGB before computing gradients.
                    stage.push([0.0, 0.0, 0.0]);
                } else {
                    stage.push([
                        f64::from(r) / 255.0,
                        f64::from(g) / 255.0,
                        f64::from(b) / 255.0,
                    ]);
                }
            }
        }
        return stage;
    }

    let bh = blur_half(blur_sigma) as usize;
    let offset = (bh + 1) as i32;
    let weights = blur_kernel(blur_sigma);
    let in_w = stage_w + 2 * bh;
    let in_h = stage_h + 2 * bh;

    let mut row_buf = vec![[0.0_f64; 4]; in_w];
    let mut horiz = vec![[0.0_f64; 4]; stage_w * in_h];
    for row_idx in 0..in_h {
        let sy = row_idx as i32 - offset;
        for (col_idx, slot) in row_buf.iter_mut().enumerate() {
            let sx = col_idx as i32 - offset;
            let [r, g, b, a] = src.rgba8(sx, sy);
            let af = f64::from(a) / 255.0;
            *slot = [
                (f64::from(r) / 255.0) * af,
                (f64::from(g) / 255.0) * af,
                (f64::from(b) / 255.0) * af,
                af,
            ];
        }
        let horiz_row = &mut horiz[row_idx * stage_w..(row_idx + 1) * stage_w];
        for (x, out_px) in horiz_row.iter_mut().enumerate() {
            let mut acc = [0.0_f64; 4];
            for (k, &w) in weights.iter().enumerate() {
                let p = row_buf[x + k];
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
            *out_px = acc;
        }
    }

    let mut stage = vec![[0.0_f64; 3]; stage_w * stage_h];
    for y in 0..stage_h {
        for x in 0..stage_w {
            let mut acc = [0.0_f64; 4];
            for (k, &w) in weights.iter().enumerate() {
                let p = horiz[(y + k) * stage_w + x];
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
            let a = acc[3];
            stage[y * stage_w + x] = if a > 0.0 {
                [
                    (acc[0] / a).clamp(0.0, 1.0),
                    (acc[1] / a).clamp(0.0, 1.0),
                    (acc[2] / a).clamp(0.0, 1.0),
                ]
            } else {
                [0.0, 0.0, 0.0]
            };
        }
    }
    stage
}

impl EffectPlugin for EdgeDetect {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let s = strength(params);
        let halo = if s <= 0.0 {
            0
        } else {
            blur_half(blurring(params)) + 1
        };
        Ok(RenderPlan::cpu_tiles(
            halo,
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
        let s = strength(params);
        let overlay = overlay_edges(params);
        if s <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    let px = if overlay {
                        src.rgba8(x as i32, y as i32)
                    } else {
                        [0, 0, 0, 255]
                    };
                    dst.set_rgba8(x, y, px);
                }
            }
            return Ok(());
        }

        let blur_sigma = blurring(params);
        let algo = algorithm(params);
        let out_w = dst.width() as usize;
        let out_h = dst.height() as usize;
        let stage_w = out_w + 2;
        let stage = prepare_stage(src, out_w, out_h, blur_sigma);

        for y in 0..out_h {
            let r0 = y * stage_w;
            let r1 = (y + 1) * stage_w;
            let r2 = (y + 2) * stage_w;
            for x in 0..out_w {
                let p00 = stage[r0 + x];
                let p10 = stage[r0 + x + 1];
                let p20 = stage[r0 + x + 2];
                let p01 = stage[r1 + x];
                let p21 = stage[r1 + x + 2];
                let p02 = stage[r2 + x];
                let p12 = stage[r2 + x + 1];
                let p22 = stage[r2 + x + 2];

                let mut rgb = [0_u8; 3];
                for (c, out_c) in rgb.iter_mut().enumerate() {
                    let (gx, gy) = match algo {
                        Algorithm::Sobel => (
                            -p00[c] + p20[c] - 2.0 * p01[c] + 2.0 * p21[c] - p02[c] + p22[c],
                            -p00[c] - 2.0 * p10[c] - p20[c] + p02[c] + 2.0 * p12[c] + p22[c],
                        ),
                        Algorithm::Prewitt => (
                            -p00[c] + p20[c] - p01[c] + p21[c] - p02[c] + p22[c],
                            -p00[c] - p10[c] - p20[c] + p02[c] + p12[c] + p22[c],
                        ),
                    };
                    let val = (s * (gx * gx + gy * gy)).clamp(0.0, 1.0);
                    *out_c = math::round(val * 255.0) as u8;
                }
                let px = if overlay {
                    let [r, g, b, a] = src.rgba8(x as i32, y as i32);
                    [
                        r.saturating_sub(rgb[0]),
                        g.saturating_sub(rgb[1]),
                        b.saturating_sub(rgb[2]),
                        a,
                    ]
                } else {
                    [rgb[0], rgb[1], rgb[2], 255]
                };
                dst.set_rgba8(x as u32, y as u32, px);
            }
        }
        Ok(())
    }
}

export_effect!(EdgeDetect);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("edge-detect", true)
            .float("strength", "param.strength", 0.0, 1.0, 0.5)
            .float("blurring", "param.blurring", 0.0, 10.0, 0.0)
            .choice(
                "algorithm",
                "param.algorithm",
                0,
                &["option.sobel", "option.prewitt"],
            )
            .checkbox("overlay_edges", "param.overlay_edges", false)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn blur_kernel_properties() {
        assert_eq!(blur_half(0.0), 0);
        assert_eq!(blur_kernel(0.0), vec![1.0]);
        assert_eq!(blur_half(1.0), 3);
        assert_eq!(blur_half(10.0), 30);

        for r in [0.5, 1.0, 2.5, 5.0, 10.0] {
            let weights = blur_kernel(r);
            let h = blur_half(r) as usize;
            assert_eq!(weights.len(), 2 * h + 1);
            let sum: f64 = weights.iter().sum();
            assert!((sum - 1.0).abs() <= 1e-12, "sum={sum} for r={r}");
            for i in 0..weights.len() {
                assert_eq!(weights[i], weights[weights.len() - 1 - i]);
            }
        }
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
            "menu.edge_detect",
            "option.prewitt",
            "option.sobel",
            "param.algorithm",
            "param.blurring",
            "param.overlay_edges",
            "param.strength",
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
}
