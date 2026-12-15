//! Outline: the Paint.NET 5.2-compatible `Stylize > Outline` effect. Every
//! output pixel takes the disk of its `Thickness` radius around itself as a set
//! of samples and writes the inverted spread between the `Intensity` percentiles
//! of each channel, so a flat neighborhood stays white and only the variation
//! inside the disk is drawn as a dark line (tests 403–415).
//!
//! Pixels outside the document are never sampled, matching Paint.NET's handling
//! of the canvas edge, and the result's alpha is the neighborhood's
//! upper-percentile alpha.
//!
//! Each channel's 256-bin histogram is kept whole and slid one column per output
//! pixel, so a pixel costs O(`Thickness`) rather than O(`Thickness`²) — test
//! 408 runs at `Thickness = 70`, where the disk holds about 15,000 samples.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

/// Smallest `Thickness` the dialog offers.
const THICKNESS_MIN: i32 = 1;
/// Largest `Thickness` the dialog offers, and the halo of the render plan.
const THICKNESS_MAX: i32 = 70;
/// The `Thickness` of a fresh Outline dialog.
const THICKNESS_DEFAULT: i32 = 3;
/// Smallest `Intensity` the dialog offers.
const INTENSITY_MIN: i32 = 0;
/// Largest `Intensity` the dialog offers.
const INTENSITY_MAX: i32 = 100;
/// The `Intensity` of a fresh Outline dialog.
const INTENSITY_DEFAULT: i32 = 50;
/// Smallest `Quality` the dialog offers.
const QUALITY_MIN: i32 = 1;
/// Largest `Quality` the dialog offers.
const QUALITY_MAX: i32 = 9;
/// The `Quality` of a fresh Outline dialog.
const QUALITY_DEFAULT: i32 = 8;

#[derive(Default)]
pub struct Outline;

/// The `thickness` parameter: the disk radius, clamped to `[1, 70]`.
fn thickness(params: &Params) -> i32 {
    params
        .i32_or("thickness", THICKNESS_DEFAULT)
        .clamp(THICKNESS_MIN, THICKNESS_MAX)
}

/// The `intensity` parameter, clamped to `[0, 100]`.
fn intensity(params: &Params) -> u32 {
    params
        .i32_or("intensity", INTENSITY_DEFAULT)
        .clamp(INTENSITY_MIN, INTENSITY_MAX) as u32
}

/// The `quality` parameter, clamped to `[1, 9]`.
///
/// Paint.NET 5.2 renders `Quality = 1` with a fast, approximate percentile
/// lookup and the exact one from `Quality = 2` up. This plugin always runs the
/// exact 256-bin lookup, so it matches the references from `Quality = 2` up
/// (tests 403–412, 414, 415) and stays near `Quality = 1` (test 413, whose
/// measured mean is recorded in `crates/openpaintr-plugins/tests/effect_outline.rs`).
/// The value is read and clamped here so nothing outside `[1, 9]` reaches the
/// histogram path.
fn quality(params: &Params) -> i32 {
    params
        .i32_or("quality", QUALITY_DEFAULT)
        .clamp(QUALITY_MIN, QUALITY_MAX)
}

/// Half-width of every row of the disk of radius `radius`: the entry at
/// `ky + radius` holds the largest `kx >= 0` with
/// `4 * (kx² + ky²) <= (2 * radius + 1)²`, which is Paint.NET's disk test.
fn row_half_widths(radius: i32) -> Vec<i32> {
    let limit = (2 * radius + 1) * (2 * radius + 1);
    let mut widths = Vec::with_capacity((2 * radius + 1) as usize);
    for ky in -radius..=radius {
        let mut kx = radius;
        while 4 * (kx * kx + ky * ky) > limit {
            kx -= 1;
        }
        widths.push(kx);
    }
    widths
}

/// The 256-bin histogram of one output pixel's disk, and how many document
/// pixels hold it.
struct Histogram {
    bins: [[u32; 256]; 4],
    count: u32,
}

impl Histogram {
    fn new() -> Self {
        Self {
            bins: [[0; 256]; 4],
            count: 0,
        }
    }

    /// Adds one sample.
    fn insert(&mut self, pixel: [u8; 4]) {
        for (bins, bin) in self.bins.iter_mut().zip(pixel) {
            bins[usize::from(bin)] += 1;
        }
        self.count += 1;
    }

    /// Drops one sample that has left the disk.
    fn remove(&mut self, pixel: [u8; 4]) {
        for (bins, bin) in self.bins.iter_mut().zip(pixel) {
            let slot = &mut bins[usize::from(bin)];
            *slot = slot.saturating_sub(1);
        }
        self.count = self.count.saturating_sub(1);
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The output pixel of this histogram: the inverted spread between the
    /// `intensity` percentiles of every channel, and the upper-percentile alpha.
    ///
    /// A rank counts up from the lowest value: `p_lo` sits at
    /// `(100 - intensity) * (n - 1) / 200` and `p_hi` at `n - 1 - p_lo`, and each
    /// reads the first bin whose cumulative count passes it.
    fn outline(&self, intensity: u32) -> [u8; 4] {
        let last = u64::from(self.count) - 1;
        let rank_lo = u64::from(100_u32 - intensity) * last / 200;
        let rank_hi = last - rank_lo;
        let mut out = [0_u8; 4];
        for (index, (channel, bins)) in out.iter_mut().zip(self.bins.iter()).enumerate() {
            // The first bin whose cumulative count passes each rank, read from
            // the lowest value up. `rank_lo` never passes `rank_hi`, so one scan
            // up to `rank_hi` finds both.
            let mut cumulative = 0_u64;
            let mut low = 0_u8;
            let mut low_read = false;
            let mut high = 0_u8;
            for (bin, &count) in bins.iter().enumerate() {
                cumulative += u64::from(count);
                if !low_read && cumulative > rank_lo {
                    low = bin as u8;
                    low_read = true;
                }
                if cumulative > rank_hi {
                    high = bin as u8;
                    break;
                }
            }
            // The alpha keeps the upper percentile; the colors invert the spread
            // between the two percentiles, so a constant neighborhood maps to
            // white and the widest spread maps to black.
            *channel = if index == 3 {
                high
            } else {
                255_u8.saturating_sub(high.saturating_sub(low))
            };
        }
        out
    }
}

impl EffectPlugin for Outline {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            thickness(params) as u32,
            BorderMode::Transparent,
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
        let radius = thickness(params);
        let intensity = intensity(params);
        // Paint.NET 5.2 swaps in a fast approximation at `Quality = 1`; see
        // `quality` for what this plugin does about it.
        let _quality = quality(params);
        let widths = row_half_widths(radius);

        let doc_w = i64::from(ctx.doc_width);
        let doc_h = i64::from(ctx.doc_height);
        let origin_x = i64::from(src.origin_x());
        let origin_y = i64::from(src.origin_y());
        let out_w = dst.width() as usize;
        let out_h = dst.height() as usize;

        // Every row of the disk, as `(offset, half-width)`.
        let rows: Vec<(i64, i64)> = widths
            .iter()
            .enumerate()
            .map(|(index, &half)| (index as i64 - i64::from(radius), i64::from(half)))
            .collect();

        for y in 0..out_h {
            let center_y = origin_y + y as i64;
            let mut hist = Histogram::new();

            // The disk of the pixel at `x = 0` of this row.
            for &(ky, half) in rows.iter() {
                let py = center_y + ky;
                if py < 0 || py >= doc_h {
                    continue;
                }
                for kx in -half..=half {
                    let px = origin_x + kx;
                    if px < 0 || px >= doc_w {
                        continue;
                    }
                    hist.insert(src.rgba8((px - origin_x) as i32, (py - origin_y) as i32));
                }
            }

            for x in 0..out_w {
                let center_x = origin_x + x as i64;
                if x > 0 {
                    // Slide the disk one pixel right: the column that left on the
                    // left goes, the column that arrives on the right comes in.
                    for &(ky, half) in rows.iter() {
                        let py = center_y + ky;
                        if py < 0 || py >= doc_h {
                            continue;
                        }
                        let left = center_x - 1 - half;
                        if left >= 0 && left < doc_w {
                            hist.remove(
                                src.rgba8((left - origin_x) as i32, (py - origin_y) as i32),
                            );
                        }
                        let right = center_x + half;
                        if right >= 0 && right < doc_w {
                            hist.insert(
                                src.rgba8((right - origin_x) as i32, (py - origin_y) as i32),
                            );
                        }
                    }
                }

                let pixel = if hist.is_empty() {
                    // The disk holds no document pixel at all: keep the center.
                    src.rgba8(x as i32, y as i32)
                } else {
                    hist.outline(intensity)
                };
                dst.set_rgba8(x as u32, y as u32, pixel);
            }
        }
        Ok(())
    }
}

export_effect!(Outline);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;
    use openpdnr_plugin_sdk::{Value, wit};

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("outline", true)
            .int(
                "thickness",
                "param.thickness",
                THICKNESS_MIN,
                THICKNESS_MAX,
                THICKNESS_DEFAULT,
            )
            .int(
                "intensity",
                "param.intensity",
                INTENSITY_MIN,
                INTENSITY_MAX,
                INTENSITY_DEFAULT,
            )
            .int(
                "quality",
                "param.quality",
                QUALITY_MIN,
                QUALITY_MAX,
                QUALITY_DEFAULT,
            )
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
            "menu.outline",
            "param.intensity",
            "param.quality",
            "param.thickness",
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

    fn params_with(thickness: i32, intensity: i32, quality: i32) -> Params {
        let mut params = Params::new();
        params.set("thickness", Value::Int32(thickness));
        params.set("intensity", Value::Int32(intensity));
        params.set("quality", Value::Int32(quality));
        params
    }

    #[test]
    fn parameters_fall_back_to_their_defaults() {
        assert_eq!(thickness(&Params::new()), THICKNESS_DEFAULT);
        assert_eq!(intensity(&Params::new()), INTENSITY_DEFAULT as u32);
        assert_eq!(quality(&Params::new()), QUALITY_DEFAULT);

        // A wrong value type falls back too.
        let mut params = Params::new();
        params.set("thickness", Value::Float32(3.0));
        assert_eq!(thickness(&params), THICKNESS_DEFAULT);
        assert_eq!(intensity(&params), INTENSITY_DEFAULT as u32);
        assert_eq!(quality(&params), QUALITY_DEFAULT);
    }

    #[test]
    fn parameters_clamp_to_their_ranges() {
        assert_eq!(thickness(&params_with(0, 50, 8)), THICKNESS_MIN);
        assert_eq!(thickness(&params_with(-100, 50, 8)), THICKNESS_MIN);
        assert_eq!(thickness(&params_with(71, 50, 8)), THICKNESS_MAX);
        assert_eq!(thickness(&params_with(4, 50, 8)), 4);

        assert_eq!(intensity(&params_with(3, -5, 8)), 0);
        assert_eq!(intensity(&params_with(3, 250, 8)), 100);
        assert_eq!(intensity(&params_with(3, 67, 8)), 67);

        assert_eq!(quality(&params_with(3, 50, 0)), QUALITY_MIN);
        assert_eq!(quality(&params_with(3, 50, 99)), QUALITY_MAX);
        assert_eq!(quality(&params_with(3, 50, 1)), 1);
    }

    #[test]
    fn the_disk_of_a_thickness_is_the_paint_net_disk() {
        for radius in 1..=THICKNESS_MAX {
            let widths = row_half_widths(radius);
            assert_eq!(widths.len(), (2 * radius + 1) as usize);
            let limit = (2 * radius + 1) * (2 * radius + 1);

            let mut samples = 0_usize;
            for (index, &half) in widths.iter().enumerate() {
                let ky = index as i32 - radius;
                assert_eq!(half, widths[widths.len() - 1 - index], "asymmetry");
                assert!(4 * (half * half + ky * ky) <= limit, "disk overflow");
                if half < radius {
                    assert!(
                        4 * ((half + 1) * (half + 1) + ky * ky) > limit,
                        "disk not maximal"
                    );
                }
                // The row spans a contiguous run of columns.
                samples += (2 * half + 1) as usize;
            }
            assert!(samples > 0);
            assert_eq!(widths[radius as usize], radius, "the middle row is full");
        }
        assert_eq!(row_half_widths(3), vec![1, 2, 3, 3, 3, 2, 1]);
        assert_eq!(row_half_widths(1), vec![1, 1, 1]);
    }

    #[test]
    fn percentiles_read_the_documented_ranks() {
        // Four samples per channel: 0, 10, 200, 250.
        let mut hist = Histogram::new();
        for value in [0_u8, 10, 200, 250] {
            hist.insert([value, value, value, value]);
        }
        assert!(!hist.is_empty());

        // Intensity 50 reads rank 0 from the bottom and rank 3 from the top:
        // the whole spread, so R, G and B go to 255 - 250 and alpha to 250.
        assert_eq!(hist.outline(50), [5, 5, 5, 250]);
        // Intensity 100 leaves rank 0 at the bottom and rank 3 at the top as
        // well, because (100 - 100) * (n - 1) / 200 is still 0 here.
        assert_eq!(hist.outline(100), [5, 5, 5, 250]);
        // Intensity 0 narrows to ranks 1 and 2: 10 up to 200.
        assert_eq!(hist.outline(0), [255 - 190, 255 - 190, 255 - 190, 200]);
        // Intensity 25 lands on ranks 1 and 2: 10 up to 200.
        assert_eq!(hist.outline(25), [65, 65, 65, 200]);
        // Ranks are integers cut from (100 - intensity) * (n - 1) / 200, so on
        // four samples every intensity from 67 up reads rank 0 at the bottom.
        assert_eq!(hist.outline(75), hist.outline(50));

        // A constant neighborhood has no spread: white with its own alpha.
        let mut flat = Histogram::new();
        for _ in 0..7 {
            flat.insert([42, 99, 128, 200]);
        }
        for value in [0_u32, 25, 50, 75, 100] {
            assert_eq!(
                flat.outline(value),
                [255, 255, 255, 200],
                "intensity {value}"
            );
        }

        // An empty histogram holds nothing; `render_tile` keeps the center then.
        assert!(Histogram::new().is_empty());
    }

    fn context(width: u32, height: u32) -> OperationContext {
        OperationContext {
            doc_width: width,
            doc_height: height,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        }
    }

    /// A document, a tile of it at `origin`, and the output area inside it.
    #[derive(Clone, Copy)]
    struct TileCase {
        doc: (u32, u32),
        out_size: (u32, u32),
        origin: (u32, u32),
        halo: u32,
    }

    /// The naive per-pixel disk scan, with no sliding window, for comparison
    /// against `render_tile`.
    fn brute_force(
        case: TileCase,
        document: &[[u8; 4]],
        tile: &[[u8; 4]],
        radius: i32,
        intensity: u32,
    ) -> Vec<[u8; 4]> {
        let (doc, out_size, origin, halo) =
            (case.doc, case.out_size, case.origin, case.halo as i32);
        let tile_w = case.out_size.0 as usize + 2 * case.halo as usize;
        let widths = row_half_widths(radius);
        let mut out = Vec::with_capacity((out_size.0 * out_size.1) as usize);
        for y in 0..out_size.1 {
            for x in 0..out_size.0 {
                let gx = i64::from(origin.0) + i64::from(x);
                let gy = i64::from(origin.1) + i64::from(y);
                let mut bins = [[0_u32; 256]; 4];
                let mut count = 0_u32;
                for (index, &half) in widths.iter().enumerate() {
                    let ky = index as i64 - i64::from(radius);
                    for kx in -half..=half {
                        let px = gx + i64::from(kx);
                        let py = gy + ky;
                        if px < 0 || px >= i64::from(doc.0) || py < 0 || py >= i64::from(doc.1) {
                            continue;
                        }
                        let p = document[py as usize * doc.0 as usize + px as usize];
                        for (channel, value) in bins.iter_mut().zip(p) {
                            channel[usize::from(value)] += 1;
                        }
                        count += 1;
                    }
                }
                // With no document pixel in the disk, `render_tile` keeps the
                // tile's center pixel, which is the filler outside the canvas.
                let center = tile[(gy - i64::from(origin.1) + i64::from(halo)) as usize * tile_w
                    + (gx - i64::from(origin.0) + i64::from(halo)) as usize];
                out.push(if count == 0 {
                    center
                } else {
                    Histogram { bins, count }.outline(intensity)
                });
            }
        }
        out
    }

    /// Fills a tile buffer of `out_w x out_h` at `origin`, with `filler` outside
    /// the document and `document` inside it.
    fn tile_of(case: TileCase, document: &[[u8; 4]], filler: [u8; 4]) -> Vec<u8> {
        let (doc, out_size, origin, halo) = (case.doc, case.out_size, case.origin, case.halo);
        let tile_w = out_size.0 + 2 * halo;
        let tile_h = out_size.1 + 2 * halo;
        let mut tile = vec![filler; (tile_w * tile_h) as usize];
        for y in 0..tile_h as usize {
            for x in 0..tile_w as usize {
                let px = i64::from(origin.0) + x as i64 - i64::from(halo);
                let py = i64::from(origin.1) + y as i64 - i64::from(halo);
                if px >= 0 && py >= 0 && px < i64::from(doc.0) && py < i64::from(doc.1) {
                    tile[y * tile_w as usize + x] =
                        document[py as usize * doc.0 as usize + px as usize];
                }
            }
        }
        let mut bytes = Vec::with_capacity(tile.len() * 4);
        for pixel in &tile {
            bytes.extend_from_slice(pixel);
        }
        bytes
    }

    fn region_of(case: TileCase) -> wit::TileRegion {
        wit::TileRegion {
            out_x: case.origin.0,
            out_y: case.origin.1,
            out_w: case.out_size.0,
            out_h: case.out_size.1,
            halo: case.halo,
        }
    }

    fn params_of(thickness: i32, intensity: i32) -> Params {
        let mut params = Params::new();
        params.set("thickness", Value::Int32(thickness));
        params.set("intensity", Value::Int32(intensity));
        params.set("quality", Value::Int32(QUALITY_DEFAULT));
        params
    }

    fn as_pixels(bytes: &[u8]) -> Vec<[u8; 4]> {
        bytes.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()
    }

    #[test]
    fn sliding_histogram_matches_the_naive_disk_scan() {
        let plugin = Outline;
        // A small document with a hard edge, a gradient, and mixed alphas.
        let doc = (9_u32, 7_u32);
        let mut document = Vec::with_capacity((doc.0 * doc.1) as usize);
        for y in 0..doc.1 {
            for x in 0..doc.0 {
                let value = if x < 4 { 0_u8 } else { 255 };
                let alpha = 128 + ((x * 17 + y * 5) % 127) as u8;
                document.push([value, (x * 29 + y * 13) as u8, value ^ alpha, alpha]);
            }
        }
        // Tiles that start left of the document, run past its right edge, and
        // reach below its bottom, so the halo and the canvas edge are both hit.
        let cases: [TileCase; 3] = [
            TileCase {
                doc,
                out_size: (5, 4),
                origin: (2, 1),
                halo: 0,
            },
            TileCase {
                doc,
                out_size: (9, 7),
                origin: (0, 0),
                halo: 0,
            },
            TileCase {
                doc,
                out_size: (6, 6),
                origin: (6, 4),
                halo: 0,
            },
        ];
        let ctx = context(doc.0, doc.1);

        for &(radius, intensity) in &[
            (1_i32, 50_u32),
            (3, 0),
            (3, 67),
            (7, 100),
            (THICKNESS_MAX, 50),
            (THICKNESS_MAX, 23),
        ] {
            for case in cases.iter() {
                let case = TileCase {
                    halo: radius as u32,
                    ..*case
                };
                let tile: Vec<[u8; 4]> = tile_of(case, &document, [7, 9, 11, 13])
                    .chunks(4)
                    .map(|c| [c[0], c[1], c[2], c[3]])
                    .collect();
                let bytes: Vec<u8> = tile.iter().flat_map(|p| p.iter().copied()).collect();
                let view = TileView::from_wit(region_of(case), &bytes).expect("tile view");
                let mut dst = TileMut::new(
                    case.origin.0,
                    case.origin.1,
                    case.out_size.0,
                    case.out_size.1,
                );
                plugin
                    .render_tile(
                        &ctx,
                        &params_of(radius, intensity as i32),
                        None,
                        &view,
                        &mut dst,
                    )
                    .expect("render");

                let expected = brute_force(case, &document, &tile, radius, intensity);
                assert_eq!(
                    as_pixels(&dst.into_bytes()),
                    expected,
                    "thickness {radius}, intensity {intensity}, origin {:?}, size {:?}",
                    case.origin,
                    case.out_size
                );
                assert_eq!(
                    tile.len(),
                    ((case.out_size.0 + 2 * case.halo) * (case.out_size.1 + 2 * case.halo))
                        as usize
                );
            }
        }
    }

    #[test]
    fn the_plan_asks_for_the_thickness_as_its_halo() {
        let plugin = Outline;
        let ctx = context(32, 32);
        for (radius, expected) in [(1_i32, 1_u32), (3, 3), (70, 70)] {
            assert_eq!(
                plugin
                    .plan_render(&ctx, &params_with(radius, 50, 8))
                    .expect("plan"),
                RenderPlan::cpu_tiles(expected, BorderMode::Transparent, PixelFormat::Rgba8Unorm)
            );
        }
        // The plan's halo is exactly the widest disk this plugin reads.
        let params = params_with(THICKNESS_MAX, 50, QUALITY_DEFAULT);
        assert_eq!(
            plugin.plan_render(&ctx, &params).expect("plan").halo,
            THICKNESS_MAX as u32
        );
    }

    #[test]
    fn document_pixels_outside_the_canvas_are_never_sampled() {
        let plugin = Outline;
        // A transparent document with one opaque red pixel in its top-left
        // corner, and a loud filler everywhere the halo reaches past it.
        let doc = (8_u32, 8_u32);
        let mut document = vec![[0_u8; 4]; (doc.0 * doc.1) as usize];
        document[0] = [255, 0, 0, 255];
        let radius = 3_i32;
        let case = TileCase {
            doc,
            out_size: doc,
            origin: (0, 0),
            halo: radius as u32,
        };

        let rendered = |filler: [u8; 4]| -> Vec<[u8; 4]> {
            let bytes = tile_of(case, &document, filler);
            let view = TileView::from_wit(region_of(case), &bytes).expect("tile view");
            let mut dst = TileMut::new(0, 0, case.out_size.0, case.out_size.1);
            plugin
                .render_tile(
                    &context(doc.0, doc.1),
                    &params_of(radius, 50),
                    None,
                    &view,
                    &mut dst,
                )
                .expect("render");
            as_pixels(&dst.into_bytes())
        };

        let green = rendered([0, 255, 0, 255]);
        // The result never depends on the pixels outside the canvas.
        assert_eq!(green, rendered([255, 0, 255, 255]));

        // Every pixel whose disk holds no opaque document pixel comes out white
        // and fully transparent, so no green spread darkens a channel.
        for index in [7_usize, 56, 63] {
            assert_eq!(green[index], [255, 255, 255, 0], "pixel {index}");
        }
        // The corner pixel's disk holds the red pixel and transparent ones, and
        // its percentiles land inside the transparent run.
        assert_eq!(green[0], [255, 255, 255, 0]);

        // The same pixels with the canvas edge ignored would read the filler, so
        // the clipping is what keeps the corner clean.
        let tile: Vec<[u8; 4]> = tile_of(case, &document, [0, 255, 0, 255])
            .chunks(4)
            .map(|c| [c[0], c[1], c[2], c[3]])
            .collect();
        // The same scan with the whole tile treated as the document.
        let unclipped = brute_force(
            TileCase {
                doc: (
                    case.out_size.0 + 2 * case.halo,
                    case.out_size.1 + 2 * case.halo,
                ),
                ..case
            },
            &tile,
            &tile,
            radius,
            50,
        );
        assert_ne!(green, unclipped, "the edge test proves nothing");
    }
}
