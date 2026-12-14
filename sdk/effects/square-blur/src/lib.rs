//! Square Blur: separable linear-light box blur with premultiplied alpha
//! and Gamma Boost.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct SquareBlur;

/// The `radius` parameter, clamped to `[0.0, 300.0]`.
fn radius(params: &Params) -> f64 {
    let raw = params.f32_or("radius", 6.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 300.0))
    } else {
        6.0
    }
}

/// The `gamma_boost` parameter, clamped to `[-0.99, 2.0]`.
fn gamma_boost(params: &Params) -> f64 {
    let raw = params.f32_or("gamma_boost", 0.0);
    if raw.is_finite() {
        f64::from(raw.clamp(-0.99, 2.0))
    } else {
        0.0
    }
}

/// Half-width of the 1D box kernel: `0` when `radius <= 0.0`, otherwise `ceil(radius)`.
fn half_width(radius: f64) -> u32 {
    if radius <= 0.0 {
        0
    } else {
        math::ceil(radius) as u32
    }
}

/// Normalized 1D box kernel weights for `-h..=h`.
///
/// Interior taps carry weight `1.0`. When `radius` has a fractional part,
/// the two outermost taps `-h` and `+h` carry weight `radius - floor(radius)`.
/// All taps are normalized by their sum (`2.0 * radius + 1.0`).
fn box_kernel(radius: f64) -> Vec<f64> {
    let h = half_width(radius) as usize;
    if h == 0 {
        return vec![1.0];
    }
    let frac = radius - math::floor(radius);
    let edge_weight = if frac > 0.0 { frac } else { 1.0 };
    let mut weights = vec![1.0; 2 * h + 1];
    weights[0] = edge_weight;
    weights[2 * h] = edge_weight;
    let sum: f64 = weights.iter().sum();
    for w in &mut weights {
        *w /= sum;
    }
    weights
}

/// Builds the 256-entry sRGB-to-linear lookup table, applying `gamma_boost`
/// before premultiplication when non-zero.
fn srgb_to_linear_table(gamma_boost: f64) -> [f64; 256] {
    let mut table = [0.0; 256];
    let gamma_exp = 1.0 + gamma_boost;
    for (i, slot) in table.iter_mut().enumerate() {
        let c = (i as f64) / 255.0;
        let linear = if c <= 0.04045 {
            c / 12.92
        } else {
            math::pow((c + 0.055) / 1.055, 2.4)
        };
        *slot = if gamma_boost != 0.0 {
            math::pow(linear, gamma_exp)
        } else {
            linear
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

impl EffectPlugin for SquareBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let halo = half_width(radius(params));
        Ok(RenderPlan::cpu_tiles(
            halo,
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
        let radius = radius(params);
        let gamma_boost = gamma_boost(params);

        let out_w = dst.width() as usize;
        let out_h = dst.height() as usize;
        if out_w == 0 || out_h == 0 {
            return Ok(());
        }

        if radius <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let h = half_width(radius) as usize;
        let h_i32 = h as i32;
        let lut = srgb_to_linear_table(gamma_boost);

        let in_w = out_w + 2 * h;
        let in_h = out_h + 2 * h;
        let inv_gamma = if gamma_boost != 0.0 {
            1.0 / (1.0 + gamma_boost)
        } else {
            1.0
        };
        let write_pixel = |x: usize, y: usize, acc: [f64; 4], dst: &mut TileMut| {
            let a = acc[3];
            let rgb = if a > 0.0 {
                let mut out = [0_u8; 3];
                for c in 0..3 {
                    let mut v = (acc[c] / a).clamp(0.0, 1.0);
                    if gamma_boost != 0.0 {
                        v = math::pow(v, inv_gamma);
                    }
                    out[c] = linear_to_srgb_u8(v);
                }
                out
            } else {
                [0, 0, 0]
            };
            let out_a = math::round((a * 255.0).clamp(0.0, 255.0)) as u8;
            dst.set_rgba8(x as u32, y as u32, [rgb[0], rgb[1], rgb[2], out_a]);
        };

        // For small radii (`h <= 4`, at most 9 taps), direct separable
        // row-major convolution avoids prefix-sum overhead and matches the
        // exact floating-point kernel order bit-for-bit. For larger radii,
        // 48-bit fixed-point prefix sums run in O(1) per pixel independent of
        // radius (up to 65,535 px/axis without u64 overflow) with zero
        // floating-point cancellation across bright-to-dark transitions.
        if h <= 4 {
            let weights = box_kernel(radius);
            let mut row_buf = vec![[0.0_f64; 4]; in_w];
            let mut horiz = vec![[0.0_f64; 4]; out_w * in_h];
            for row_idx in 0..in_h {
                let sy = row_idx as i32 - h_i32;
                for (col_idx, slot) in row_buf.iter_mut().enumerate() {
                    let sx = col_idx as i32 - h_i32;
                    let [r, g, b, a] = src.rgba8(sx, sy);
                    let af = f64::from(a) / 255.0;
                    *slot = [
                        lut[usize::from(r)] * af,
                        lut[usize::from(g)] * af,
                        lut[usize::from(b)] * af,
                        af,
                    ];
                }
                let horiz_row = &mut horiz[row_idx * out_w..(row_idx + 1) * out_w];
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
            let mut row_acc = vec![[0.0_f64; 4]; out_w];
            for y in 0..out_h {
                row_acc.fill([0.0_f64; 4]);
                for (k, &w) in weights.iter().enumerate() {
                    let src_row = &horiz[(y + k) * out_w..(y + k + 1) * out_w];
                    for (d, s) in row_acc.iter_mut().zip(src_row.iter()) {
                        d[0] += s[0] * w;
                        d[1] += s[1] * w;
                        d[2] += s[2] * w;
                        d[3] += s[3] * w;
                    }
                }
                for (x, &acc) in row_acc.iter().enumerate() {
                    write_pixel(x, y, acc, dst);
                }
            }
            return Ok(());
        }

        let frac = radius - math::floor(radius);
        let is_int = frac == 0.0;
        let edge_weight = if is_int { 1.0 } else { frac };
        let norm = 2.0 * edge_weight + (2 * h - 1) as f64;
        let span = 2 * h;

        const FP_SCALE: f64 = (1_u64 << 48) as f64;
        const INV_FP_SCALE: f64 = 1.0 / FP_SCALE;
        let to_fp = |v: f64| math::round(v.clamp(0.0, 1.0) * FP_SCALE) as u64;

        // Horizontal pass via O(1)-per-pixel 1D prefix sums, accumulating
        // directly into row-major vertical prefix sums (and keeping `horiz`
        // only when fractional edge taps are needed in the vertical pass).
        let mut row_buf = vec![[0.0_f64; 4]; in_w];
        let mut h_prefix = vec![[0_u64; 4]; in_w + 1];
        let mut horiz = if is_int {
            Vec::new()
        } else {
            vec![[0.0_f64; 4]; out_w * in_h]
        };
        let mut v_prefix = vec![[0_u64; 4]; out_w * (in_h + 1)];

        for row_idx in 0..in_h {
            let sy = row_idx as i32 - h_i32;
            let mut running = [0_u64; 4];
            h_prefix[0] = running;
            for (col_idx, slot) in row_buf.iter_mut().enumerate() {
                let sx = col_idx as i32 - h_i32;
                let [r, g, b, a] = src.rgba8(sx, sy);
                let af = f64::from(a) / 255.0;
                let px = [
                    lut[usize::from(r)] * af,
                    lut[usize::from(g)] * af,
                    lut[usize::from(b)] * af,
                    af,
                ];
                *slot = px;
                running[0] = running[0].wrapping_add(to_fp(px[0]));
                running[1] = running[1].wrapping_add(to_fp(px[1]));
                running[2] = running[2].wrapping_add(to_fp(px[2]));
                running[3] = running[3].wrapping_add(to_fp(px[3]));
                h_prefix[col_idx + 1] = running;
            }

            let prev_v_start = row_idx * out_w;
            let next_v_start = (row_idx + 1) * out_w;
            if is_int {
                for x in 0..out_w {
                    let lo = h_prefix[x];
                    let hi = h_prefix[x + span + 1];
                    let hv = [
                        (hi[0].wrapping_sub(lo[0]) as f64 * INV_FP_SCALE) / norm,
                        (hi[1].wrapping_sub(lo[1]) as f64 * INV_FP_SCALE) / norm,
                        (hi[2].wrapping_sub(lo[2]) as f64 * INV_FP_SCALE) / norm,
                        (hi[3].wrapping_sub(lo[3]) as f64 * INV_FP_SCALE) / norm,
                    ];
                    let prev = v_prefix[prev_v_start + x];
                    v_prefix[next_v_start + x] = [
                        prev[0].wrapping_add(to_fp(hv[0])),
                        prev[1].wrapping_add(to_fp(hv[1])),
                        prev[2].wrapping_add(to_fp(hv[2])),
                        prev[3].wrapping_add(to_fp(hv[3])),
                    ];
                }
            } else {
                let horiz_row = &mut horiz[row_idx * out_w..(row_idx + 1) * out_w];
                for (x, out_px) in horiz_row.iter_mut().enumerate() {
                    let lo = h_prefix[x + 1];
                    let hi = h_prefix[x + span];
                    let e0 = row_buf[x];
                    let e1 = row_buf[x + span];
                    let hv = [
                        ((hi[0].wrapping_sub(lo[0]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[0] + e1[0]))
                            / norm,
                        ((hi[1].wrapping_sub(lo[1]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[1] + e1[1]))
                            / norm,
                        ((hi[2].wrapping_sub(lo[2]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[2] + e1[2]))
                            / norm,
                        ((hi[3].wrapping_sub(lo[3]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[3] + e1[3]))
                            / norm,
                    ];
                    *out_px = hv;
                    let prev = v_prefix[prev_v_start + x];
                    v_prefix[next_v_start + x] = [
                        prev[0].wrapping_add(to_fp(hv[0])),
                        prev[1].wrapping_add(to_fp(hv[1])),
                        prev[2].wrapping_add(to_fp(hv[2])),
                        prev[3].wrapping_add(to_fp(hv[3])),
                    ];
                }
            }
        }

        // Vertical pass via O(1)-per-pixel row-major prefix sums.
        for y in 0..out_h {
            let (lo_row, hi_row) = if is_int {
                (
                    &v_prefix[y * out_w..(y + 1) * out_w],
                    &v_prefix[(y + span + 1) * out_w..(y + span + 2) * out_w],
                )
            } else {
                (
                    &v_prefix[(y + 1) * out_w..(y + 2) * out_w],
                    &v_prefix[(y + span) * out_w..(y + span + 1) * out_w],
                )
            };
            for x in 0..out_w {
                let acc = if is_int {
                    [
                        (hi_row[x][0].wrapping_sub(lo_row[x][0]) as f64 * INV_FP_SCALE) / norm,
                        (hi_row[x][1].wrapping_sub(lo_row[x][1]) as f64 * INV_FP_SCALE) / norm,
                        (hi_row[x][2].wrapping_sub(lo_row[x][2]) as f64 * INV_FP_SCALE) / norm,
                        (hi_row[x][3].wrapping_sub(lo_row[x][3]) as f64 * INV_FP_SCALE) / norm,
                    ]
                } else {
                    let e0 = horiz[y * out_w + x];
                    let e1 = horiz[(y + span) * out_w + x];
                    [
                        ((hi_row[x][0].wrapping_sub(lo_row[x][0]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[0] + e1[0]))
                            / norm,
                        ((hi_row[x][1].wrapping_sub(lo_row[x][1]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[1] + e1[1]))
                            / norm,
                        ((hi_row[x][2].wrapping_sub(lo_row[x][2]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[2] + e1[2]))
                            / norm,
                        ((hi_row[x][3].wrapping_sub(lo_row[x][3]) as f64 * INV_FP_SCALE)
                            + edge_weight * (e0[3] + e1[3]))
                            / norm,
                    ]
                };
                write_pixel(x, y, acc, dst);
            }
        }

        Ok(())
    }
}

export_effect!(SquareBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("square-blur", true)
            .float("radius", "param.radius", 0.0, 300.0, 6.0)
            .float("gamma_boost", "param.gamma_boost", -0.99, 2.0, 0.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn half_width_and_kernel_properties() {
        assert_eq!(half_width(0.0), 0);
        assert_eq!(box_kernel(0.0), vec![1.0]);

        for r in [0.5, 1.0, 2.5, 6.0, 30.0] {
            let h = half_width(r) as usize;
            let weights = box_kernel(r);
            assert_eq!(weights.len(), 2 * h + 1, "kernel width for radius {r}");
            let sum: f64 = weights.iter().sum();
            assert!(
                (sum - 1.0).abs() <= 1e-12,
                "kernel sum {sum} differs from 1.0 for radius {r}"
            );
            for i in 0..weights.len() {
                assert_eq!(
                    weights[i],
                    weights[weights.len() - 1 - i],
                    "kernel asymmetry at index {i} for radius {r}"
                );
            }
        }

        let w25 = box_kernel(2.5);
        assert_eq!(w25.len(), 7);
        assert!((w25[0] - 0.5 / 6.0).abs() <= 1e-12);
        assert!((w25[1] - 1.0 / 6.0).abs() <= 1e-12);
        assert!((w25[6] - 0.5 / 6.0).abs() <= 1e-12);
    }

    #[test]
    fn prefix_sum_matches_naive_box_kernel_and_preserves_transparent_zeros() {
        let plugin = SquareBlur;
        for &(r, gb) in &[
            (2.5_f32, 0.0_f32),
            (6.0_f32, 0.0_f32),
            (5.5_f32, 0.0_f32),
            (7.25_f32, 0.5_f32),
        ] {
            let h = half_width(f64::from(r)) as usize;
            let out_w = 16_u32;
            let out_h = 16_u32;
            let in_w = out_w as usize + 2 * h;
            let in_h = out_h as usize + 2 * h;
            // Top half has vivid opaque/semi-transparent pixels; bottom half is pure transparent.
            let mut pixels = vec![0_u8; in_w * in_h * 4];
            for y in 0..in_h {
                for x in 0..in_w {
                    let i = (y * in_w + x) * 4;
                    if y < in_h / 2 {
                        pixels[i] = ((x * 29 + y * 13) % 256) as u8;
                        pixels[i + 1] = ((x * 7 + y * 37) % 256) as u8;
                        pixels[i + 2] = ((x * 19 + y * 11) % 256) as u8;
                        pixels[i + 3] = if (x + y) % 3 == 0 { 128 } else { 255 };
                    }
                }
            }
            let region = openpdnr_plugin_sdk::wit::TileRegion {
                out_x: 0,
                out_y: 0,
                out_w,
                out_h,
                halo: h as u32,
            };
            let view = TileView::from_wit(region, &pixels).expect("tile view");
            let ctx = OperationContext {
                doc_width: out_w,
                doc_height: out_h,
                primary: [0, 0, 0, 255],
                secondary: [255, 255, 255, 255],
                sel_bounds: None,
                seed: 0,
                dpi_x: 96.0,
                dpi_y: 96.0,
            };
            let mut params = Params::new();
            params.set("radius", openpdnr_plugin_sdk::Value::Float32(r));
            params.set("gamma_boost", openpdnr_plugin_sdk::Value::Float32(gb));

            let mut dst = TileMut::new(0, 0, out_w, out_h);
            plugin
                .render_tile(&ctx, &params, None, &view, &mut dst)
                .expect("render");
            let actual = dst.into_bytes();

            // Naive O(W*H*R) reference using `box_kernel`.
            let weights = box_kernel(f64::from(r));
            let lut = srgb_to_linear_table(f64::from(gb));
            let inv_gamma = if gb != 0.0 {
                1.0 / (1.0 + f64::from(gb))
            } else {
                1.0
            };
            let mut horiz = vec![[0.0_f64; 4]; out_w as usize * in_h];
            for row_idx in 0..in_h {
                let sy = row_idx as i32 - h as i32;
                for x in 0..out_w as usize {
                    let mut acc = [0.0_f64; 4];
                    for (k, &w) in weights.iter().enumerate() {
                        let [pr, pg, pb, pa] = view.rgba8(x as i32 + k as i32 - h as i32, sy);
                        let af = f64::from(pa) / 255.0;
                        acc[0] += lut[usize::from(pr)] * af * w;
                        acc[1] += lut[usize::from(pg)] * af * w;
                        acc[2] += lut[usize::from(pb)] * af * w;
                        acc[3] += af * w;
                    }
                    horiz[row_idx * out_w as usize + x] = acc;
                }
            }
            for y in 0..out_h as usize {
                for x in 0..out_w as usize {
                    let mut acc = [0.0_f64; 4];
                    for (k, &w) in weights.iter().enumerate() {
                        let p = horiz[(y + k) * out_w as usize + x];
                        for c in 0..4 {
                            acc[c] += p[c] * w;
                        }
                    }
                    let a = acc[3];
                    let rgb = if a > 0.0 {
                        let mut out = [0_u8; 3];
                        for c in 0..3 {
                            let mut v = (acc[c] / a).clamp(0.0, 1.0);
                            if gb != 0.0 {
                                v = math::pow(v, inv_gamma);
                            }
                            out[c] = linear_to_srgb_u8(v);
                        }
                        out
                    } else {
                        [0, 0, 0]
                    };
                    let expected = [
                        rgb[0],
                        rgb[1],
                        rgb[2],
                        math::round((a * 255.0).clamp(0.0, 255.0)) as u8,
                    ];
                    let off = (y * out_w as usize + x) * 4;
                    let got = &actual[off..off + 4];
                    if expected == [0, 0, 0, 0] {
                        assert_eq!(
                            got, &expected,
                            "transparent pixel drift at ({x}, {y}) for radius={r} gamma_boost={gb}"
                        );
                    } else {
                        for c in 0..4 {
                            assert!(
                                got[c].abs_diff(expected[c]) <= 1,
                                "mismatch at ({x}, {y}) ch {c} for radius={r} gamma_boost={gb}: got={got:?} expected={expected:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn srgb_round_trip() {
        let lut = srgb_to_linear_table(0.0);
        for byte in 0..=255_u8 {
            let round_tripped = linear_to_srgb_u8(lut[usize::from(byte)]);
            assert_eq!(round_tripped, byte, "sRGB round trip failed at {byte}");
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
        let expected_keys = ["menu.square_blur", "param.gamma_boost", "param.radius"];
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
