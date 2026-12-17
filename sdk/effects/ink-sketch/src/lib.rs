//! Ink Sketch: Paint.NET 3.36's Ink Sketch recipe, fitted to the Paint.NET
//! 5.2 references 561–570, where every mean is under 0.5 levels.
//!
//! Coloring drives Glow's brightness and contrast: the image is blurred by a
//! Gaussian with `σ = 3` (Radius 6) in premultiplied sRGB, border mirrored,
//! takes the adjustment as the Brightness / Contrast adjustment does, and is
//! screened over the source. The ink layer, thresholded from the source with
//! a 5 × 5 kernel and carrying the source's alpha, is then darkened over
//! that glow.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct InkSketch;

/// The Glow layer's σ: Radius 6, so `σ = Radius / 2`.
const GLOW_SIGMA: f64 = 3.0;

fn halo(sigma: f64) -> u32 {
    math::ceil(3.0 * sigma) as u32
}

/// Normalized Gaussian weights from `−halo` to `halo`.
fn kernel(sigma: f64) -> Vec<f64> {
    let h = halo(sigma) as i32;
    let weights: Vec<f64> = (-h..=h)
        .map(|i| {
            let x = f64::from(i);
            math::exp(-(x * x) / (2.0 * sigma * sigma))
        })
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|w| w / sum).collect()
}

/// Paint.NET's Brightness / Contrast on one straight color: one shift for the
/// three channels from the Rec. 601 luma, ties rounded down.
fn brightness_contrast(rgb: [f64; 3], brightness: i32, contrast: i32) -> [f64; 3] {
    let l = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
    if contrast >= 100 {
        let v = if math::round(l) as i32 + brightness < 128 {
            0.0
        } else {
            255.0
        };
        return [v; 3];
    }
    let b = f64::from(brightness);
    let stretched = if contrast > 0 {
        (l + b - 127.5) * (100.0 / f64::from(100 - contrast)) + 127.5
    } else {
        (l - 127.5) * (f64::from(contrast + 100) / 100.0) + 127.5 + b
    };
    let shift = math::ceil(stretched - l - 0.5);
    rgb.map(|c| (c + shift).clamp(0.0, 255.0))
}

/// The ink kernel, rows from `dy = −2` to `+2`, columns from `dx = −2` to
/// `+2`. Its entries sum to 2.
const INK_KERNEL: [[i32; 5]; 5] = [
    [-1, -1, -1, -1, -1],
    [-1, -1, -1, -1, -1],
    [-1, -1, 30, -1, -1],
    [-1, -1, -1, -1, -1],
    [-1, -1, -5, -1, -1],
];

/// The ink value `d` over one 5 × 5 window of straight RGBA8 source pixels,
/// centered at index 12. A source pixel whose alpha is 0 counts as color
/// (0, 0, 0); each channel sum is clamped to 0..255.
fn ink_d(window: &[[u8; 4]; 25]) -> f64 {
    let mut sums = [0.0; 3];
    for (index, &[r, g, b, a]) in window.iter().enumerate() {
        let w = f64::from(INK_KERNEL[index / 5][index % 5]);
        let color = if a == 0 {
            [0.0; 3]
        } else {
            [f64::from(r), f64::from(g), f64::from(b)]
        };
        for c in 0..3 {
            sums[c] += w * color[c];
        }
    }
    let clamped = sums.map(|s| s.clamp(0.0, 255.0));
    math::round(0.299 * clamped[0] + 0.587 * clamped[1] + 0.114 * clamped[2])
}

/// The ink layer's color at `ink_outline`: white (1.0) when the ink value `d`
/// is above `ink_outline · 255 / 100`, black (0.0) otherwise.
fn ink_value(window: &[[u8; 4]; 25], outline: i32) -> f64 {
    if ink_d(window) > f64::from(outline) * 255.0 / 100.0 {
        1.0
    } else {
        0.0
    }
}

/// The Darken composite in straight sRGB 0..1: the top `(ct, at)` over the
/// backdrop `(cb, ab)`, as an RGBA8 pixel.
fn darken(ct: [f64; 3], at: f64, cb: [f64; 3], ab: f64) -> [u8; 4] {
    let ao = at + ab - at * ab;
    if ao <= 0.0 {
        return [0, 0, 0, 0];
    }
    let channel = |c: usize| {
        let co =
            at * (1.0 - ab) * ct[c] + ab * (1.0 - at) * cb[c] + at * ab * math::fmin(cb[c], ct[c]);
        math::round(co / ao * 255.0).clamp(0.0, 255.0) as u8
    };
    [
        channel(0),
        channel(1),
        channel(2),
        math::round(ao * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

impl EffectPlugin for InkSketch {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        // Glow's halo, ceil(3σ) with σ = 3; it also covers the 5 × 5 ink kernel.
        Ok(RenderPlan::cpu_tiles(
            halo(GLOW_SIGMA),
            BorderMode::Mirror,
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
        let outline = params.i32_or("ink_outline", 50).clamp(0, 99);
        let coloring = params.i32_or("coloring", 50).clamp(0, 100);
        // Coloring drives Glow's brightness and contrast.
        let adjustment = (50 - coloring) * 2;
        let h = halo(GLOW_SIGMA) as i32;
        let weights = kernel(GLOW_SIGMA);
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        // Horizontal pass over the rows the vertical pass needs, premultiplied.
        let rows = (out_h + 2 * h) as usize;
        let mut horizontal = vec![[0.0_f64; 4]; rows * out_w as usize];
        for (ri, y) in (-h..out_h + h).enumerate() {
            for x in 0..out_w {
                let mut acc = [0.0; 4];
                for (k, w) in weights.iter().enumerate() {
                    let [r, g, b, a] = src.rgba8(x + k as i32 - h, y);
                    let alpha = f64::from(a) / 255.0;
                    acc[0] += w * f64::from(r) * alpha;
                    acc[1] += w * f64::from(g) * alpha;
                    acc[2] += w * f64::from(b) * alpha;
                    acc[3] += w * alpha;
                }
                horizontal[ri * out_w as usize + x as usize] = acc;
            }
        }
        for y in 0..out_h {
            for x in 0..out_w {
                let mut acc = [0.0; 4];
                for (k, w) in weights.iter().enumerate() {
                    let px = horizontal[(y as usize + k) * out_w as usize + x as usize];
                    for c in 0..4 {
                        acc[c] += w * px[c];
                    }
                }
                // The blur, straight and rounded to 8 bits, then adjusted.
                let top_alpha = math::round(acc[3] * 255.0).clamp(0.0, 255.0) / 255.0;
                let top = if acc[3] > 0.0 {
                    let straight =
                        [0, 1, 2].map(|c| math::round(acc[c] / acc[3]).clamp(0.0, 255.0));
                    brightness_contrast(straight, adjustment, adjustment)
                } else {
                    [0.0; 3]
                };
                let [r, g, b, a] = src.rgba8(x, y);
                let bottom = [f64::from(r), f64::from(g), f64::from(b)];
                let bottom_alpha = f64::from(a) / 255.0;
                let alpha = bottom_alpha + top_alpha - bottom_alpha * top_alpha;
                // The Glow layer G: the adjusted blur screened over the source.
                let glow = if alpha <= 0.0 {
                    [0, 0, 0, 0]
                } else {
                    let channel = |c: usize| {
                        let (lo, hi) = (bottom[c] / 255.0, top[c] / 255.0);
                        let screen = 1.0 - (1.0 - lo) * (1.0 - hi);
                        let y = bottom_alpha * (1.0 - top_alpha) * lo
                            + top_alpha * (1.0 - bottom_alpha) * hi
                            + bottom_alpha * top_alpha * screen;
                        math::round(y / alpha * 255.0).clamp(0.0, 255.0) as u8
                    };
                    [
                        channel(0),
                        channel(1),
                        channel(2),
                        math::round(alpha * 255.0).clamp(0.0, 255.0) as u8,
                    ]
                };
                // The 5 × 5 ink window around this pixel, then the ink layer T
                // darkened over G.
                let mut window = [[0_u8; 4]; 25];
                for (dy, row) in window.chunks_mut(5).enumerate() {
                    for (column, pixel) in row.iter_mut().enumerate() {
                        *pixel = src.rgba8(x + column as i32 - 2, y + dy as i32 - 2);
                    }
                }
                let ct = ink_value(&window, outline);
                let at = f64::from(a) / 255.0;
                let backdrop = [
                    f64::from(glow[0]) / 255.0,
                    f64::from(glow[1]) / 255.0,
                    f64::from(glow[2]) / 255.0,
                ];
                let out = darken([ct; 3], at, backdrop, f64::from(glow[3]) / 255.0);
                dst.set_rgba8(x as u32, y as u32, out);
            }
        }
        Ok(())
    }
}

export_effect!(InkSketch);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("ink-sketch", true)
            .int("ink_outline", "param.ink_outline", 0, 99, 50)
            .int("coloring", "param.coloring", 0, 100, 50)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn kernel_sums_to_two() {
        assert_eq!(INK_KERNEL.iter().flatten().sum::<i32>(), 2);
    }

    #[test]
    fn flat_gray_area_is_inked_by_threshold() {
        let window = [[100_u8, 100, 100, 255]; 25];
        // Every channel sum is 2 · 100 = 200, so d = 200.
        assert_eq!(ink_d(&window), 200.0);

        // ink_outline 50: threshold 127.5, so T is white and the Darken
        // leaves the backdrop G.
        assert_eq!(ink_value(&window, 50), 1.0);
        let backdrop = [0.0, 0.5, 1.0];
        assert_eq!(darken([1.0; 3], 1.0, backdrop, 1.0), [0, 128, 255, 255]);

        // ink_outline 99: threshold 252.45, so T is black and the color is 0.
        assert_eq!(ink_value(&window, 99), 0.0);
        assert_eq!(darken([0.0; 3], 1.0, backdrop, 1.0), [0, 0, 0, 255]);
    }

    #[test]
    fn transparent_source_keeps_glow() {
        // The source alpha is 0, so at = 0: the result is G unchanged,
        // whichever color the ink layer carries.
        let backdrop = [0.25, 0.5, 0.75];
        let expected = [64, 128, 191, 128];
        assert_eq!(darken([1.0; 3], 0.0, backdrop, 0.5), expected);
        assert_eq!(darken([0.0; 3], 0.0, backdrop, 0.5), expected);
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
        let expected_keys = ["menu.ink_sketch", "param.coloring", "param.ink_outline"];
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
}
