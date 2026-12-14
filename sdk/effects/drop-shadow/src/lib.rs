//! Drop Shadow: offsets and blurs the input layer's alpha (Paint.NET Gaussian
//! Blur Quality 3 model with `BorderMode::Transparent`) and composites the input
//! over the shadow in linear-light premultiplied alpha.
//!
//! Verified against Paint.NET 5.2 references: tests 120–125 (opaque black
//! shadow) and 797–800 (only the shadow, a blue shadow, the largest radius and
//! distance, another opacity and angle). Paint.NET's Color control has no
//! alpha field, so a semi-transparent color has no reference.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct DropShadow;

/// The `shadow_radius` parameter, clamped to `[0.0, 100.0]`.
fn shadow_radius(params: &Params) -> f64 {
    let raw = params.f32_or("shadow_radius", 10.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 100.0))
    } else {
        10.0
    }
}

/// The `distance` parameter, clamped to `[0.0, 100.0]`.
fn distance(params: &Params) -> f64 {
    let raw = params.f32_or("distance", 10.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 100.0))
    } else {
        10.0
    }
}

/// The `angle` parameter in degrees, clamped to `[-180.0, 180.0]`.
fn angle(params: &Params) -> f64 {
    let raw = params.f32_or("angle", -45.0);
    if raw.is_finite() {
        f64::from(raw.clamp(-180.0, 180.0))
    } else {
        -45.0
    }
}

/// The `opacity` parameter, clamped to `[0.0, 1.0]`.
fn opacity(params: &Params) -> f64 {
    let raw = params.f32_or("opacity", 0.75);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 1.0))
    } else {
        0.75
    }
}

fn color(params: &Params) -> [u8; 4] {
    params.color_or("color", [0, 0, 0, 255])
}

fn only_shadow(params: &Params) -> bool {
    params.bool_or("only_shadow", false)
}

/// Paint.NET Gaussian Blur Quality 3 kernel half-width: `0` when `radius <= 0.0`,
/// otherwise the largest odd integer not above `ceil(radius)`.
fn half_width(radius: f64) -> u32 {
    if radius <= 0.0 {
        return 0;
    }
    let ceil_r = math::ceil(radius) as u32;
    if ceil_r.is_multiple_of(2) {
        ceil_r - 1
    } else {
        ceil_r
    }
}

/// Whether Paint.NET evaluates each pass only at even document coordinates and
/// linearly interpolates odd ones (Gaussian Blur Quality 3: `radius >= 7.0`).
fn decimated(radius: f64) -> bool {
    radius >= 7.0
}

/// Normalized 1D Gaussian kernel weights for `-h..=h` (`sigma = radius / 3`).
fn gaussian_kernel(radius: f64) -> Vec<f64> {
    let h = half_width(radius) as i32;
    if h == 0 {
        return vec![1.0];
    }
    let sigma = radius / 3.0;
    let two_sigma_sq = 2.0 * sigma * sigma;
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

/// Builds the 256-entry IEC 61966-2-1 sRGB-to-linear lookup table.
fn srgb_to_linear_table() -> [f64; 256] {
    let mut table = [0.0_f64; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let c = (i as f64) / 255.0;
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

/// Computes the blurred alpha grid over document coordinates `[bx_min..=bx_max] x
/// [by_min..=by_max]` using Paint.NET Gaussian Blur Quality 3 with transparent
/// borders (as provided by the tile's `BorderMode::Transparent` halo).
#[allow(clippy::too_many_arguments)]
fn compute_blurred_alpha(
    src: &TileView,
    ox: i64,
    oy: i64,
    bx_min: i64,
    bx_max: i64,
    by_min: i64,
    by_max: i64,
    radius: f64,
) -> Vec<f64> {
    let bw = (bx_max - bx_min + 1) as usize;
    let bh = (by_max - by_min + 1) as usize;

    if radius <= 0.0 {
        let mut out = Vec::with_capacity(bw * bh);
        for by in by_min..=by_max {
            let ly = (by - oy) as i32;
            for bx in bx_min..=bx_max {
                let lx = (bx - ox) as i32;
                out.push(f64::from(src.rgba8(lx, ly)[3]) / 255.0);
            }
        }
        return out;
    }

    let h = i64::from(half_width(radius));
    let dec = decimated(radius);
    let weights = gaussian_kernel(radius);

    let (ev_x_min, ev_x_max) = if dec {
        (bx_min & !1, (bx_max + 1) & !1)
    } else {
        (bx_min, bx_max)
    };
    let (ev_y_min, ev_y_max) = if dec {
        (by_min & !1, (by_max + 1) & !1)
    } else {
        (by_min, by_max)
    };

    let hx_min = ev_x_min - h;
    let hx_max = ev_x_max + h;
    let row_len = (hx_max - hx_min + 1) as usize;

    let hy_min = ev_y_min - h;
    let hy_max = ev_y_max + h;
    let num_h_rows = (hy_max - hy_min + 1) as usize;

    let mut row_alpha = vec![0.0_f64; row_len];
    let mut ev_x_buf = if dec {
        vec![0.0_f64; ((ev_x_max - ev_x_min) / 2 + 1) as usize]
    } else {
        Vec::new()
    };
    let mut horiz = vec![0.0_f64; num_h_rows * bw];

    for (row_idx, sy) in (hy_min..=hy_max).enumerate() {
        let ly = (sy - oy) as i32;
        for (col_idx, sx) in (hx_min..=hx_max).enumerate() {
            let lx = (sx - ox) as i32;
            row_alpha[col_idx] = f64::from(src.rgba8(lx, ly)[3]) / 255.0;
        }
        let h_row = &mut horiz[row_idx * bw..(row_idx + 1) * bw];
        if dec {
            for (slot, doc_x) in ev_x_buf.iter_mut().zip((ev_x_min..=ev_x_max).step_by(2)) {
                let start = (doc_x - h - hx_min) as usize;
                let mut acc = 0.0;
                for (k, &w) in weights.iter().enumerate() {
                    acc += row_alpha[start + k] * w;
                }
                *slot = acc;
            }
            for (i, bx) in (bx_min..=bx_max).enumerate() {
                h_row[i] = if (bx & 1) == 0 {
                    ev_x_buf[((bx - ev_x_min) >> 1) as usize]
                } else {
                    let lo = ev_x_buf[((bx - 1 - ev_x_min) >> 1) as usize];
                    let hi = ev_x_buf[((bx + 1 - ev_x_min) >> 1) as usize];
                    0.5 * (lo + hi)
                };
            }
        } else {
            for (i, bx) in (bx_min..=bx_max).enumerate() {
                let start = (bx - h - hx_min) as usize;
                let mut acc = 0.0;
                for (k, &w) in weights.iter().enumerate() {
                    acc += row_alpha[start + k] * w;
                }
                h_row[i] = acc;
            }
        }
    }

    let mut out = vec![0.0_f64; bw * bh];
    if dec {
        let ev_y_count = ((ev_y_max - ev_y_min) / 2 + 1) as usize;
        let mut ev_y_buf = vec![0.0_f64; ev_y_count * bw];
        for (ev_idx, doc_y) in (ev_y_min..=ev_y_max).step_by(2).enumerate() {
            let row_start = (doc_y - h - hy_min) as usize;
            let dst_row = &mut ev_y_buf[ev_idx * bw..(ev_idx + 1) * bw];
            for (k, &w) in weights.iter().enumerate() {
                let src_row = &horiz[(row_start + k) * bw..(row_start + k + 1) * bw];
                for (d, &s) in dst_row.iter_mut().zip(src_row.iter()) {
                    *d += s * w;
                }
            }
        }
        for (i, by) in (by_min..=by_max).enumerate() {
            let dst_row = &mut out[i * bw..(i + 1) * bw];
            if (by & 1) == 0 {
                let idx = ((by - ev_y_min) >> 1) as usize;
                dst_row.copy_from_slice(&ev_y_buf[idx * bw..(idx + 1) * bw]);
            } else {
                let lo_idx = ((by - 1 - ev_y_min) >> 1) as usize;
                let hi_idx = ((by + 1 - ev_y_min) >> 1) as usize;
                let lo_row = &ev_y_buf[lo_idx * bw..(lo_idx + 1) * bw];
                let hi_row = &ev_y_buf[hi_idx * bw..(hi_idx + 1) * bw];
                for ((d, &lo), &hi) in dst_row.iter_mut().zip(lo_row.iter()).zip(hi_row.iter()) {
                    *d = 0.5 * (lo + hi);
                }
            }
        }
    } else {
        for (i, by) in (by_min..=by_max).enumerate() {
            let row_start = (by - h - hy_min) as usize;
            let dst_row = &mut out[i * bw..(i + 1) * bw];
            for (k, &w) in weights.iter().enumerate() {
                let src_row = &horiz[(row_start + k) * bw..(row_start + k + 1) * bw];
                for (d, &s) in dst_row.iter_mut().zip(src_row.iter()) {
                    *d += s * w;
                }
            }
        }
    }

    out
}

impl EffectPlugin for DropShadow {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let opac = opacity(params);
        let col = color(params);
        if opac <= 0.0 || col[3] == 0 {
            return Ok(RenderPlan::cpu_tiles(
                0,
                BorderMode::Transparent,
                PixelFormat::Rgba8Unorm,
            ));
        }
        let dist = distance(params);
        let rad = shadow_radius(params);
        let shift_pad = if dist > 0.0 {
            math::ceil(dist) as u32 + 1
        } else {
            0
        };
        let halo = shift_pad + half_width(rad) + u32::from(decimated(rad));
        Ok(RenderPlan::cpu_tiles(
            halo,
            BorderMode::Transparent,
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
        if dst.width() == 0 || dst.height() == 0 {
            return Ok(());
        }

        let rad = shadow_radius(params);
        let dist = distance(params);
        let ang = angle(params);
        let opac = opacity(params);
        let col = color(params);
        let shadow_only = only_shadow(params);

        let alpha_scale = opac * (f64::from(col[3]) / 255.0);
        if alpha_scale <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    let px = if shadow_only {
                        [0, 0, 0, 0]
                    } else {
                        src.rgba8(x as i32, y as i32)
                    };
                    dst.set_rgba8(x, y, px);
                }
            }
            return Ok(());
        }

        let ox = i64::from(dst.origin_x());
        let oy = i64::from(dst.origin_y());
        let tw = i64::from(dst.width());
        let th = i64::from(dst.height());

        let theta = ang * core::f64::consts::PI / 180.0;
        let dx = dist * math::cos(theta);
        let dy = -dist * math::sin(theta);

        let (bx_min, bx_max, by_min, by_max) = if dist == 0.0 {
            (ox, ox + tw - 1, oy, oy + th - 1)
        } else {
            (
                math::floor(ox as f64 - dx) as i64,
                math::floor((ox + tw - 1) as f64 - dx) as i64 + 1,
                math::floor(oy as f64 - dy) as i64,
                math::floor((oy + th - 1) as f64 - dy) as i64 + 1,
            )
        };
        let bw = (bx_max - bx_min + 1) as usize;
        let blurred = compute_blurred_alpha(src, ox, oy, bx_min, bx_max, by_min, by_max, rad);

        let lut = srgb_to_linear_table();
        let sc = [
            lut[usize::from(col[0])],
            lut[usize::from(col[1])],
            lut[usize::from(col[2])],
        ];

        for y in 0..dst.height() {
            let doc_y = oy + i64::from(y);
            let sy = doc_y as f64 - dy;
            let iy = math::floor(sy) as i64;
            let fy = sy - iy as f64;
            let ry = (iy - by_min) as usize;

            for x in 0..dst.width() {
                let sh = if dist == 0.0 {
                    blurred[(y as usize) * bw + (x as usize)]
                } else {
                    let doc_x = ox + i64::from(x);
                    let sx = doc_x as f64 - dx;
                    let ix = math::floor(sx) as i64;
                    let fx = sx - ix as f64;
                    let rx = (ix - bx_min) as usize;
                    let s00 = blurred[ry * bw + rx];
                    let s10 = blurred[ry * bw + rx + 1];
                    let s01 = blurred[(ry + 1) * bw + rx];
                    let s11 = blurred[(ry + 1) * bw + rx + 1];
                    s00 * (1.0 - fx) * (1.0 - fy)
                        + s10 * fx * (1.0 - fy)
                        + s01 * (1.0 - fx) * fy
                        + s11 * fx * fy
                };

                let sa = (sh * alpha_scale).clamp(0.0, 1.0);
                if shadow_only {
                    let out_a = math::round(sa * 255.0) as u8;
                    let px = if out_a == 0 {
                        [0, 0, 0, 0]
                    } else {
                        [col[0], col[1], col[2], out_a]
                    };
                    dst.set_rgba8(x, y, px);
                } else {
                    let [r, g, b, a] = src.rgba8(x as i32, y as i32);
                    if a == 255 {
                        dst.set_rgba8(x, y, [r, g, b, 255]);
                    } else if sa == 0.0 {
                        let px = if a == 0 { [0, 0, 0, 0] } else { [r, g, b, a] };
                        dst.set_rgba8(x, y, px);
                    } else if a == 0 {
                        let px = if sa > 1e-12 {
                            [col[0], col[1], col[2], math::round(sa * 255.0) as u8]
                        } else {
                            [0, 0, 0, 0]
                        };
                        dst.set_rgba8(x, y, px);
                    } else {
                        let af = f64::from(a) / 255.0;
                        let out_a = (af + sa * (1.0 - af)).clamp(0.0, 1.0);
                        let out_a_u8 = math::round(out_a * 255.0) as u8;
                        if out_a > 1e-12 {
                            let sh_contrib = sa * (1.0 - af);
                            let ro = linear_to_srgb_u8(
                                (lut[usize::from(r)] * af + sc[0] * sh_contrib) / out_a,
                            );
                            let go = linear_to_srgb_u8(
                                (lut[usize::from(g)] * af + sc[1] * sh_contrib) / out_a,
                            );
                            let bo = linear_to_srgb_u8(
                                (lut[usize::from(b)] * af + sc[2] * sh_contrib) / out_a,
                            );
                            dst.set_rgba8(x, y, [ro, go, bo, out_a_u8]);
                        } else {
                            dst.set_rgba8(x, y, [0, 0, 0, 0]);
                        }
                    }
                }
            }
        }

        Ok(())
    }
}

export_effect!(DropShadow);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("drop-shadow", true)
            .float("shadow_radius", "param.shadow_radius", 0.0, 100.0, 10.0)
            .float("distance", "param.distance", 0.0, 100.0, 10.0)
            .angle("angle", "param.angle", -45.0)
            .float("opacity", "param.opacity", 0.0, 1.0, 0.75)
            .color("color", "param.color", [0, 0, 0, 255], true)
            .checkbox("only_shadow", "param.only_shadow", false)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn half_width_and_kernel_properties() {
        assert_eq!(half_width(0.0), 0);
        assert_eq!(half_width(1.0), 1);
        assert_eq!(half_width(2.0), 1);
        assert_eq!(half_width(10.0), 9);
        assert_eq!(half_width(100.0), 99);
        assert_eq!(gaussian_kernel(0.0), vec![1.0]);

        for r in [0.5, 1.0, 5.0, 10.0, 25.0] {
            let weights = gaussian_kernel(r);
            let h = half_width(r) as usize;
            assert_eq!(weights.len(), 2 * h + 1);
            let sum: f64 = weights.iter().sum();
            assert!((sum - 1.0).abs() <= 1e-12, "sum={sum} at r={r}");
            for i in 0..weights.len() {
                assert_eq!(weights[i], weights[weights.len() - 1 - i]);
            }
        }
    }

    #[test]
    fn srgb_round_trip() {
        let lut = srgb_to_linear_table();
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
        let expected_keys = [
            "menu.drop_shadow",
            "param.angle",
            "param.color",
            "param.distance",
            "param.only_shadow",
            "param.opacity",
            "param.shadow_radius",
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
