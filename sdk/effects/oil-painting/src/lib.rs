//! Oil Painting: each pixel takes the mean color of the most common
//! brightness in its brush (Paint.NET 5.2 references 514–524).
//!
//! Each pixel in the brush (a disk of radius `Brush size + 0.5`, or a square,
//! with the border clamped) falls into one of `n` levels by its Rec. 601
//! intensity in linear light (IEC 61966-2-1), `⌊n·I⌋`. The output is the mean
//! linear color and the mean alpha of the level that holds the most pixels,
//! the lowest on a tie. `n` is 3, 11, 50 and 255 at Granularity 0.01, 0.05,
//! 0.2 and 1 (references 521, 1084, 1083 and 522) and is interpolated
//! linearly between them.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct OilPainting;

/// The `brush_size` parameter, 1 to 50 (default 10).
fn brush(params: &Params) -> u32 {
    params.i32_or("brush_size", 10).clamp(1, 50) as u32
}

/// The number of intensity levels for Granularity 0.01 to 1 (default 0.2):
/// the measured counts, interpolated linearly and rounded.
fn levels(params: &Params) -> usize {
    const MEASURED: [(f64, f64); 4] = [(0.01, 3.0), (0.05, 11.0), (0.2, 50.0), (1.0, 255.0)];
    let g = params.f32_or("granularity", 0.2);
    let g = if g.is_finite() { f64::from(g) } else { 0.2 }.clamp(0.01, 1.0);
    let n = MEASURED
        .windows(2)
        .find(|pair| g <= pair[1].0)
        .map_or(255.0, |pair| {
            let ((g0, n0), (g1, n1)) = (pair[0], pair[1]);
            n0 + (n1 - n0) * (g - g0) / (g1 - g0)
        });
    (math::round(n) as usize).max(1)
}

/// The fixed-point scale of linear colors, so sums add and remove exactly.
const ONE: f64 = (1u64 << 24) as f64;

/// Linear light of each 8-bit sRGB value, in units of `1 / ONE`.
fn linear_lut() -> [u64; 256] {
    core::array::from_fn(|i| {
        let v = i as f64 / 255.0;
        let linear = if v <= 0.04045 {
            v / 12.92
        } else {
            math::pow((v + 0.055) / 1.055, 2.4)
        };
        math::round(linear * ONE) as u64
    })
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

/// The half-width of each row of the brush, from `−radius` to `radius`.
fn half_widths(radius: u32, square: bool) -> Vec<u32> {
    let r = f64::from(radius) + 0.5;
    (-(radius as i32)..=radius as i32)
        .map(|dy| {
            if square {
                radius
            } else {
                let dy = f64::from(dy);
                math::floor(math::sqrt(r * r - dy * dy)) as u32
            }
        })
        .collect()
}

/// The pixel counts and color sums of each intensity level in the window.
struct Levels {
    count: Vec<u32>,
    /// Linear colors (fixed point) and 8-bit alpha.
    sums: Vec<[u64; 4]>,
    levels: usize,
    lut: [u64; 256],
}

impl Levels {
    fn new(levels: usize) -> Self {
        Self {
            count: vec![0; levels],
            sums: vec![[0; 4]; levels],
            levels,
            lut: linear_lut(),
        }
    }

    /// The pixel's linear color and alpha, as summed.
    fn values(&self, [r, g, b, a]: [u8; 4]) -> [u64; 4] {
        let lut = &self.lut;
        [
            lut[usize::from(r)],
            lut[usize::from(g)],
            lut[usize::from(b)],
            u64::from(a),
        ]
    }

    fn level(&self, v: [u64; 4]) -> usize {
        let intensity = (0.299 * v[0] as f64 + 0.587 * v[1] as f64 + 0.114 * v[2] as f64) / ONE;
        (math::floor(intensity * self.levels as f64).max(0.0) as usize).min(self.levels - 1)
    }

    fn add(&mut self, px: [u8; 4]) {
        let v = self.values(px);
        let k = self.level(v);
        self.count[k] += 1;
        for (sum, v) in self.sums[k].iter_mut().zip(v) {
            *sum += v;
        }
    }

    fn remove(&mut self, px: [u8; 4]) {
        let v = self.values(px);
        let k = self.level(v);
        self.count[k] -= 1;
        for (sum, v) in self.sums[k].iter_mut().zip(v) {
            *sum -= v;
        }
    }

    fn mode_color(&self) -> [u8; 4] {
        let mut best = 0;
        for k in 1..self.levels {
            if self.count[k] > self.count[best] {
                best = k;
            }
        }
        let n = f64::from(self.count[best].max(1));
        let [r, g, b, a] = self.sums[best];
        let color = |s: u64| linear_to_srgb_u8(s as f64 / n / ONE);
        let alpha = math::round(a as f64 / n).clamp(0.0, 255.0) as u8;
        [color(r), color(g), color(b), alpha]
    }
}

impl EffectPlugin for OilPainting {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            brush(params),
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
        let radius = brush(params);
        let square = params.choice_or("kernel_shape", 0) == 1;
        let widths = half_widths(radius, square);
        let r = radius as i32;
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        for y in 0..out_h {
            let mut window = Levels::new(levels(params));
            for (row, &half) in widths.iter().enumerate() {
                let sy = y + row as i32 - r;
                for sx in -(half as i32)..=half as i32 {
                    window.add(src.rgba8(sx, sy));
                }
            }
            for x in 0..out_w {
                if x > 0 {
                    for (row, &half) in widths.iter().enumerate() {
                        let sy = y + row as i32 - r;
                        let half = half as i32;
                        window.remove(src.rgba8(x - 1 - half, sy));
                        window.add(src.rgba8(x + half, sy));
                    }
                }
                dst.set_rgba8(x as u32, y as u32, window.mode_color());
            }
        }
        Ok(())
    }
}

export_effect!(OilPainting);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("oil-painting", true)
            .int("brush_size", "param.brush_size", 1, 50, 10)
            .float("granularity", "param.granularity", 0.01, 1.0, 0.2)
            .choice(
                "kernel_shape",
                "param.kernel_shape",
                0,
                &["option.circle", "option.square"],
            )
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_most_common_level_wins() {
        let mut window = Levels::new(50);
        window.add([10, 10, 10, 255]);
        // 204 and 206 share a level of 50 in linear light; their linear
        // mean is 205.
        window.add([204, 204, 204, 255]);
        window.add([206, 206, 206, 255]);
        assert_eq!(window.mode_color(), [205, 205, 205, 255]);
        // A tie goes to the lower level.
        window.remove([206, 206, 206, 255]);
        assert_eq!(window.mode_color(), [10, 10, 10, 255]);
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
            "menu.oil_painting",
            "option.circle",
            "option.square",
            "param.brush_size",
            "param.granularity",
            "param.kernel_shape",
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
