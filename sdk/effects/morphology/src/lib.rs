//! Morphology: dilates or erodes the image with a rectangle (Paint.NET 5.2
//! references 491–503).
//!
//! Fitted to the references: each premultiplied channel, alpha included,
//! becomes its maximum (Dilate) or minimum (Erode) over a Width × Height
//! rectangle that spans `−⌊Width / 2⌋` to `Width − 1 − ⌊Width / 2⌋`, and the
//! same vertically. Outside the image counts as transparent, so Erode eats in
//! from the edges. Linked, checked by default, makes Height follow Width: the
//! references that change Width alone (495–500) show a square.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Morphology;

/// The rectangle's width and height, 1 to 100.
fn size(params: &Params) -> (i32, i32) {
    let width = params.i32_or("width", 5).clamp(1, 100);
    let height = if params.bool_or("linked", true) {
        width
    } else {
        params.i32_or("height", 5).clamp(1, 100)
    };
    (width, height)
}

fn dilate(params: &Params) -> bool {
    params.choice_or("mode", 1) == 1
}

/// The first offset of a window `n` wide; it ends at `start + n − 1`.
fn start(n: i32) -> i32 {
    -(n / 2)
}

impl EffectPlugin for Morphology {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let (w, h) = size(params);
        Ok(RenderPlan::cpu_tiles(
            (w / 2).max(h / 2) as u32,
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
        let (win_w, win_h) = size(params);
        let take_max = dilate(params);
        let pick = |a: f64, b: f64| if take_max { a.max(b) } else { a.min(b) };
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        let (x0, y0) = (start(win_w), start(win_h));
        // Rows of the expanded input that the vertical pass reads.
        let rows = y0..out_h + y0 + win_h - 1;
        // Horizontal pass: each needed row's extreme over the window's width.
        let mut horizontal = vec![[0.0_f64; 4]; (rows.len() * out_w as usize).max(1)];
        for (ri, y) in rows.clone().enumerate() {
            for x in 0..out_w {
                let mut acc = [if take_max {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }; 4];
                for dx in x0..x0 + win_w {
                    let [r, g, b, a] = src.rgba8(x + dx, y);
                    let alpha = f64::from(a) / 255.0;
                    let px = [
                        f64::from(r) * alpha,
                        f64::from(g) * alpha,
                        f64::from(b) * alpha,
                        alpha,
                    ];
                    for c in 0..4 {
                        acc[c] = pick(acc[c], px[c]);
                    }
                }
                horizontal[ri * out_w as usize + x as usize] = acc;
            }
        }
        for y in 0..out_h {
            for x in 0..out_w {
                let mut acc = [if take_max {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }; 4];
                for dy in 0..win_h {
                    let px = horizontal[(y + dy) as usize * out_w as usize + x as usize];
                    for c in 0..4 {
                        acc[c] = pick(acc[c], px[c]);
                    }
                }
                let alpha = acc[3];
                let a8 = math::round(alpha * 255.0) as u8;
                let out = if a8 == 0 {
                    [0, 0, 0, 0]
                } else {
                    let color = |v: f64| math::round(v / alpha).clamp(0.0, 255.0) as u8;
                    [color(acc[0]), color(acc[1]), color(acc[2]), a8]
                };
                dst.set_rgba8(x as u32, y as u32, out);
            }
        }
        Ok(())
    }
}

export_effect!(Morphology);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("morphology", true)
            .int("width", "param.width", 1, 100, 5)
            .int("height", "param.height", 1, 100, 5)
            .checkbox("linked", "param.linked", true)
            .choice("mode", "param.mode", 1, &["option.erode", "option.dilate"])
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn windows_span_their_size_and_fit_the_halo() {
        for n in 1..=100 {
            let first = start(n);
            let last = first + n - 1;
            assert_eq!(last - first + 1, n);
            assert!(-first <= n / 2 && last <= n / 2, "{n}");
        }
        assert_eq!((start(5), start(5) + 4), (-2, 2));
        assert_eq!((start(100), start(100) + 99), (-50, 49));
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
            "menu.morphology",
            "option.dilate",
            "option.erode",
            "param.height",
            "param.linked",
            "param.mode",
            "param.width",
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
}
