//! Vignette: radial darkening in linear light with a `cos(t^2 * pi/2)^4`
//! falloff curve relative to `radius * max(width, height)` around
//! `((1 + cx) * width / 2, (1 + cy) * height / 2)`, fitted to Paint.NET 5.2
//! references (tests 301-311; 1015 shows the longer side on a 200 × 160 image).

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Vignette;

fn center(params: &Params) -> (f64, f64) {
    let (raw_x, raw_y) = params.pair_or("center", (0.0, 0.0));
    let cx = if raw_x.is_finite() {
        f64::from(raw_x.clamp(-1.0, 1.0))
    } else {
        0.0
    };
    let cy = if raw_y.is_finite() {
        f64::from(raw_y.clamp(-1.0, 1.0))
    } else {
        0.0
    };
    (cx, cy)
}

fn radius(params: &Params) -> f64 {
    let raw = params.f32_or("radius", 0.5);
    if raw.is_finite() {
        f64::from(raw.clamp(0.1, 4.0))
    } else {
        0.5
    }
}

fn strength(params: &Params) -> f64 {
    let raw = params.f32_or("strength", 1.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 1.0))
    } else {
        1.0
    }
}

fn srgb_to_linear_lut() -> [f64; 256] {
    let mut lut = [0.0_f64; 256];
    let mut i = 0;
    while i < 256 {
        let v = (i as f64) / 255.0;
        lut[i] = if v <= 0.04045 {
            v / 12.92
        } else {
            math::pow((v + 0.055) / 1.055, 2.4)
        };
        i += 1;
    }
    lut
}

fn linear_to_srgb_u8(linear: f64) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * math::pow(v, 1.0 / 2.4) - 0.055
    };
    math::round(s * 255.0).clamp(0.0, 255.0) as u8
}

impl EffectPlugin for Vignette {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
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
        let strength = strength(params);
        if strength <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let (cx, cy) = center(params);
        let radius = radius(params);
        let w = f64::from(ctx.doc_width);
        let h = f64::from(ctx.doc_height);
        let center_x = (1.0 + cx) * w * 0.5;
        let center_y = (1.0 + cy) * h * 0.5;
        let max_r = radius * w.max(h);
        if max_r <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }
        let inv_max_r_sq = 1.0 / (max_r * max_r);
        let min_factor = 1.0 - strength;
        let lut = srgb_to_linear_lut();

        for y in 0..dst.height() {
            let gy = f64::from(dst.origin_y() + y) + 0.5;
            let dy = gy - center_y;
            let dy_sq = dy * dy;
            for x in 0..dst.width() {
                let gx = f64::from(dst.origin_x() + x) + 0.5;
                let dx = gx - center_x;
                let px = src.rgba8(x as i32, y as i32);

                let d_sq = dx * dx + dy_sq;
                if d_sq <= 0.0 {
                    dst.set_rgba8(x, y, px);
                    continue;
                }

                let t_sq = d_sq * inv_max_r_sq;
                let factor = if t_sq >= 1.0 {
                    min_factor
                } else {
                    let c = math::cos(t_sq * core::f64::consts::FRAC_PI_2);
                    let c2 = c * c;
                    let falloff = c2 * c2;
                    1.0 - strength * (1.0 - falloff)
                };

                let nr = linear_to_srgb_u8(lut[usize::from(px[0])] * factor);
                let ng = linear_to_srgb_u8(lut[usize::from(px[1])] * factor);
                let nb = linear_to_srgb_u8(lut[usize::from(px[2])] * factor);
                dst.set_rgba8(x, y, [nr, ng, nb, px[3]]);
            }
        }

        Ok(())
    }
}

export_effect!(Vignette);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("vignette", true)
            .center_offset("center", "param.center", 0.0, 0.0)
            .float("radius", "param.radius", 0.1, 4.0, 0.5)
            .float("strength", "param.strength", 0.0, 1.0, 1.0)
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
            "menu.vignette",
            "param.center",
            "param.radius",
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

    #[test]
    fn strength_zero_and_center_pixel_preserve_input() {
        let plugin = Vignette;
        let ctx = OperationContext {
            doc_width: 3,
            doc_height: 3,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let pixels = [200_u8, 100, 50, 255].repeat(9);
        let region = openpdnr_plugin_sdk::wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: 3,
            out_h: 3,
            halo: 0,
        };
        let view = TileView::from_wit(region, &pixels).expect("tile view");

        let mut params_zero = Params::new();
        params_zero.set("strength", openpdnr_plugin_sdk::Value::Float32(0.0));
        let mut dst_zero = TileMut::new(0, 0, 3, 3);
        plugin
            .render_tile(&ctx, &params_zero, None, &view, &mut dst_zero)
            .expect("render strength=0");
        assert_eq!(dst_zero.into_bytes(), pixels);

        let params_default = Params::new();
        let mut dst_default = TileMut::new(0, 0, 3, 3);
        plugin
            .render_tile(&ctx, &params_default, None, &view, &mut dst_default)
            .expect("render default");
        let out = dst_default.into_bytes();
        // Center pixel (1, 1) has dx=0, dy=0 -> unchanged.
        assert_eq!(&out[4 * 4..4 * 5], &[200, 100, 50, 255]);
        // Corner pixel (0, 0) is darkened.
        assert!(out[0] < 200);
    }
}
