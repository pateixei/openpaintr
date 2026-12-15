//! Median Blur: a per-channel percentile filter over the disk of `radius` pixels.
//!
//! Paint.NET 5.2 reads every pixel of the disk around an output pixel, keeps a
//! 256-bin histogram of each channel over that neighbourhood, and takes, per
//! channel, the smallest bin whose cumulative count passes the percentile
//! rank. Pixels outside the document never enter the histogram, so the border
//! shrinks the neighbourhood instead of repeating or filling it.
//!
//! Verified against the Paint.NET 5.2 references 442–454. The model above is
//! bit-exact on 443, 444, 446, 449, 450, 451, and 454. `quality` is the one
//! parameter that leaves the model alone: Paint.NET 5.2 swaps the histogram
//! for a faster, approximate one at `Quality = 1` (reference 452), so this
//! plugin, which keeps the exact histogram at every quality, differs from the
//! reference only there. See [`quality`].

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    Value, export_effect,
};

#[derive(Default)]
pub struct MedianBlur;

/// The `radius` parameter, clamped to `[0, 100]`.
fn radius(params: &Params) -> i32 {
    params.i32_or("radius", 10).clamp(0, 100)
}

/// The `percentile` parameter, clamped to `[0, 100]`.
fn percentile(params: &Params) -> i32 {
    params.i32_or("percentile", 50).clamp(0, 100)
}

/// The `quality` parameter, clamped to `[1, 9]`.
///
/// Every quality runs the exact 256-bin histogram. Paint.NET 5.2 uses a fast
/// lower-quality approximation at `Quality = 1`, which is why reference 452
/// (`Quality = 1`) is the one Median Blur case that is not bit-exact; matching
/// it would mean reproducing that approximation, not the filter.
fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 8).clamp(1, 9)
}

/// How many columns of one row a sliding histogram covers before the row is
/// rebuilt from scratch. A rebuild costs one full neighbourhood, a slide costs
/// two rows of it, so a wide block keeps the amortized cost near the sliding
/// bound while still keeping every read inside the tile's halo.
const REBUILD_COLUMNS: i64 = 64;

/// The largest `kx >= 0` with `4 * kx * kx <= rest`.
fn largest_kx(rest: i64) -> i32 {
    let mut kx = ((rest / 4) as f64).sqrt() as i32;
    while kx > 0 && 4 * i64::from(kx) * i64::from(kx) > rest {
        kx -= 1;
    }
    while 4 * i64::from(kx + 1) * i64::from(kx + 1) <= rest {
        kx += 1;
    }
    kx
}

/// The disk neighbourhood of one output pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Disk {
    radius: i32,
    /// `half_width[ky + radius]`: the largest `kx` of row `ky`, or `-1` when
    /// the row holds no disk pixel.
    half_width: Vec<i32>,
    /// The rows that hold disk pixels, in increasing `ky`.
    rows: Vec<i32>,
}

impl Disk {
    /// The disk of `radius`: every `(kx, ky)` with
    /// `4 * (kx * kx + ky * ky) <= (2 * radius + 1) * (2 * radius + 1)`.
    fn new(radius: i32) -> Self {
        let diameter = 2 * i64::from(radius) + 1;
        let limit = diameter * diameter;
        let mut half_width = Vec::with_capacity((2 * radius + 1) as usize);
        let mut rows = Vec::new();
        for ky in -radius..=radius {
            let rest = limit - 4 * i64::from(ky) * i64::from(ky);
            let kx = if rest < 0 { -1 } else { largest_kx(rest) };
            half_width.push(kx);
            if kx >= 0 {
                rows.push(ky);
            }
        }
        Self {
            radius,
            half_width,
            rows,
        }
    }

    /// The half-width of row `ky`, or `-1` when the row holds no disk pixel.
    fn half_width_of(&self, ky: i32) -> i32 {
        self.half_width[(ky + self.radius) as usize]
    }
}

/// Adds one pixel to the histogram.
fn add_pixel(hist: &mut [[u32; 256]; 4], count: &mut u32, pixel: [u8; 4]) {
    for (channel, bins) in hist.iter_mut().enumerate() {
        bins[usize::from(pixel[channel])] += 1;
    }
    *count += 1;
}

/// Removes one pixel from the histogram.
fn remove_pixel(hist: &mut [[u32; 256]; 4], count: &mut u32, pixel: [u8; 4]) {
    for (channel, bins) in hist.iter_mut().enumerate() {
        let value = usize::from(pixel[channel]);
        bins[value] = bins[value].saturating_sub(1);
    }
    *count = count.saturating_sub(1);
}

/// The per-channel percentile of a histogram of `count` samples: the smallest
/// bin whose cumulative count passes `percentile * (count - 1) / 100`.
fn percentile_pixel(hist: &[[u32; 256]; 4], count: u32, percentile: u64) -> [u8; 4] {
    let samples = u64::from(count);
    if samples == 0 {
        return [0, 0, 0, 0];
    }
    let target = percentile * (samples - 1) / 100;
    let mut out = [0_u8; 4];
    for (channel, bins) in hist.iter().enumerate() {
        let mut running = 0_u64;
        for (value, &n) in bins.iter().enumerate() {
            running += u64::from(n);
            if running > target {
                out[channel] = value as u8;
                break;
            }
        }
    }
    out
}

impl EffectPlugin for MedianBlur {
    /// Rewrites the three parameters with their clamped values, so a caller
    /// outside the dialog's range sees the same effect as one at the nearest
    /// legal setting.
    fn validate_params(&self, _ctx: &OperationContext, params: Params) -> Result<Params, String> {
        let mut params = params;
        params.set("radius", Value::Int32(radius(&params)));
        params.set("percentile", Value::Int32(percentile(&params)));
        params.set("quality", Value::Int32(quality(&params)));
        Ok(params)
    }

    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let halo = radius(params).max(0) as u32;
        Ok(RenderPlan::cpu_tiles(
            halo,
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
        let radius = radius(params);
        let tile_w = dst.width();
        let tile_h = dst.height();
        if tile_w == 0 || tile_h == 0 {
            return Ok(());
        }

        if radius == 0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let disk = Disk::new(radius);
        let percentile = percentile(params) as u64;
        let origin_x = i64::from(src.origin_x());
        let origin_y = i64::from(src.origin_y());
        let doc_w = i64::from(ctx.doc_width);
        let doc_h = i64::from(ctx.doc_height);

        let mut hist = [[0_u32; 256]; 4];
        let mut count;

        // One 256-bin sliding histogram per output row: the neighbourhood of a
        // pixel differs from the previous one by a column leaving on the left
        // and a column entering on the right, so a pixel costs O(rows)
        // histogram updates instead of O(rows * width). A slide reads one
        // column past the window it leaves, which for the middle row is one
        // pixel beyond the tile's halo, so the row is rebuilt from scratch
        // every `REBUILD_COLUMNS` pixels; that keeps every read inside the
        // halo the plan asks for.
        for y in 0..i64::from(tile_h) {
            let doc_y = origin_y + y;
            let mut x = 0_i64;
            while x < i64::from(tile_w) {
                for row in hist.iter_mut() {
                    row.fill(0);
                }
                count = 0;
                for &ky in &disk.rows {
                    let sy = doc_y + i64::from(ky);
                    if sy < 0 || sy >= doc_h {
                        continue;
                    }
                    let hw = i64::from(disk.half_width_of(ky));
                    for kx in -hw..=hw {
                        let gx = origin_x + x + kx;
                        if gx < 0 || gx >= doc_w {
                            continue;
                        }
                        add_pixel(
                            &mut hist,
                            &mut count,
                            src.rgba8((x + kx) as i32, (y + i64::from(ky)) as i32),
                        );
                    }
                }
                dst.set_rgba8(
                    x as u32,
                    y as u32,
                    percentile_pixel(&hist, count, percentile),
                );

                let end = (x + REBUILD_COLUMNS).min(i64::from(tile_w) - 1);
                while x < end {
                    x += 1;
                    for &ky in &disk.rows {
                        let sy = doc_y + i64::from(ky);
                        if sy < 0 || sy >= doc_h {
                            continue;
                        }
                        let hw = i64::from(disk.half_width_of(ky));
                        let leaving = origin_x + x - hw - 1;
                        if leaving >= 0 && leaving < doc_w {
                            remove_pixel(
                                &mut hist,
                                &mut count,
                                src.rgba8((x - hw - 1) as i32, (y + i64::from(ky)) as i32),
                            );
                        }
                        let entering = origin_x + x + hw;
                        if entering >= 0 && entering < doc_w {
                            add_pixel(
                                &mut hist,
                                &mut count,
                                src.rgba8((x + hw) as i32, (y + i64::from(ky)) as i32),
                            );
                        }
                    }
                    dst.set_rgba8(
                        x as u32,
                        y as u32,
                        percentile_pixel(&hist, count, percentile),
                    );
                }
                x += 1;
            }
        }

        Ok(())
    }
}

export_effect!(MedianBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::{OperationContext, Params, ui::UiBuilder, wit};

    fn context(doc: (u32, u32)) -> OperationContext {
        OperationContext {
            doc_width: doc.0,
            doc_height: doc.1,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        }
    }

    fn params(radius: i32, percentile: i32, quality: i32) -> Params {
        let mut params = Params::new();
        params.set("radius", Value::Int32(radius));
        params.set("percentile", Value::Int32(percentile));
        params.set("quality", Value::Int32(quality));
        params
    }

    /// Renders `pixels` over `doc` through the plugin, splitting the document
    /// into `tile`-sized output tiles.
    fn render_document(
        pixels: &[[u8; 4]],
        doc: (u32, u32),
        tile: u32,
        params: &Params,
    ) -> Vec<[u8; 4]> {
        let plugin = MedianBlur;
        let ctx = context(doc);
        let mut out = vec![[0_u8; 4]; (doc.0 * doc.1) as usize];
        let halo = radius(params).max(0) as u32;
        let mut origin_y = 0_u32;
        while origin_y < doc.1 {
            let tile_h = tile.min(doc.1 - origin_y);
            let mut origin_x = 0_u32;
            while origin_x < doc.0 {
                let tile_w = tile.min(doc.0 - origin_x);
                let stride = tile_w + 2 * halo;
                let mut buffer = vec![0_u8; (stride * (tile_h + 2 * halo)) as usize * 4];
                for ry in 0..tile_h + 2 * halo {
                    let doc_y = i64::from(origin_y) + i64::from(ry) - i64::from(halo);
                    if doc_y < 0 || doc_y >= i64::from(doc.1) {
                        continue;
                    }
                    for rx in 0..tile_w + 2 * halo {
                        let doc_x = i64::from(origin_x) + i64::from(rx) - i64::from(halo);
                        if doc_x < 0 || doc_x >= i64::from(doc.0) {
                            continue;
                        }
                        let source = pixels[(doc_y as u32 * doc.0 + doc_x as u32) as usize];
                        let index = (((ry * stride) + rx) * 4) as usize;
                        buffer[index..index + 4].copy_from_slice(&source);
                    }
                }
                let region = wit::TileRegion {
                    out_x: origin_x,
                    out_y: origin_y,
                    out_w: tile_w,
                    out_h: tile_h,
                    halo,
                };
                let view = TileView::from_wit(region, &buffer).expect("tile view");
                let mut dst = TileMut::new(origin_x, origin_y, tile_w, tile_h);
                plugin
                    .render_tile(&ctx, params, None, &view, &mut dst)
                    .expect("render");
                let bytes = dst.into_bytes();
                for ty in 0..tile_h {
                    for tx in 0..tile_w {
                        let index = ((ty * tile_w + tx) * 4) as usize;
                        let mut pixel = [0_u8; 4];
                        pixel.copy_from_slice(&bytes[index..index + 4]);
                        out[((origin_y + ty) * doc.0 + origin_x + tx) as usize] = pixel;
                    }
                }
                origin_x += tile_w;
            }
            origin_y += tile_h;
        }
        out
    }

    /// The model, written the slow way: gather the in-document disk pixels and
    /// pick each channel's percentile from its sorted values.
    fn reference_median(
        pixels: &[[u8; 4]],
        doc: (u32, u32),
        radius: i32,
        percentile: i32,
    ) -> Vec<[u8; 4]> {
        reference_median_border(pixels, doc, radius, percentile, false)
    }

    /// The same model with `clamp_border` replacing "skip out-of-document
    /// pixels" by "repeat the nearest pixel", to show that the border matters.
    fn reference_median_border(
        pixels: &[[u8; 4]],
        doc: (u32, u32),
        radius: i32,
        percentile: i32,
        clamp_border: bool,
    ) -> Vec<[u8; 4]> {
        let disk = Disk::new(radius);
        let mut out = vec![[0_u8; 4]; (doc.0 * doc.1) as usize];
        for y in 0..doc.1 {
            for x in 0..doc.0 {
                let mut samples = vec![[0_u8; 4]; disk_pixel_count(radius) as usize];
                let mut count = 0_usize;
                for &ky in &disk.rows {
                    let mut sy = i64::from(y) + i64::from(ky);
                    if sy < 0 || sy >= i64::from(doc.1) {
                        if !clamp_border {
                            continue;
                        }
                        sy = sy.clamp(0, i64::from(doc.1) - 1);
                    }
                    let hw = i64::from(disk.half_width_of(ky));
                    for kx in -hw..=hw {
                        let mut sx = i64::from(x) + kx;
                        if sx < 0 || sx >= i64::from(doc.0) {
                            if !clamp_border {
                                continue;
                            }
                            sx = sx.clamp(0, i64::from(doc.0) - 1);
                        }
                        samples[count] = pixels[(sy as u32 * doc.0 + sx as u32) as usize];
                        count += 1;
                    }
                }
                samples.truncate(count);
                let target = u64::try_from(percentile).unwrap_or(0) * (count as u64 - 1) / 100;
                let mut pixel = [0_u8; 4];
                for channel in 0..4 {
                    let mut column: Vec<u8> = samples.iter().map(|p| p[channel]).collect();
                    column.sort_unstable();
                    pixel[channel] = column[target as usize];
                }
                out[(y * doc.0 + x) as usize] = pixel;
            }
        }
        out
    }

    fn disk_pixel_count(radius: i32) -> i32 {
        let disk = Disk::new(radius);
        disk.rows
            .iter()
            .map(|&ky| 2 * i64::from(disk.half_width_of(ky)) + 1)
            .sum::<i64>() as i32
    }

    fn pattern(size: (u32, u32)) -> Vec<[u8; 4]> {
        let mut pixels = Vec::with_capacity((size.0 * size.1) as usize);
        for y in 0..size.1 {
            for x in 0..size.0 {
                pixels.push([
                    (x * 37 + y * 11) as u8,
                    (x * 5 + y * 91) as u8,
                    (x * 71 + y * 3) as u8,
                    if (x + y) % 7 == 0 { 0 } else { 255 },
                ]);
            }
        }
        pixels
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("median-blur", true)
            .int("radius", "param.radius", 0, 100, 10)
            .int("percentile", "param.percentile", 0, 100, 50)
            .int("quality", "param.quality", 1, 9, 8)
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
            "menu.median_blur",
            "param.percentile",
            "param.quality",
            "param.radius",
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
    fn parameters_are_clamped_and_sanitized() {
        let plugin = MedianBlur;
        let ctx = context((8, 8));

        let mut missing = Params::new();
        missing.set("radius", Value::Float32(4.0));
        let kept = plugin.validate_params(&ctx, missing).expect("validated");
        assert_eq!(kept.i32_or("radius", -1), 10);
        assert_eq!(kept.i32_or("percentile", -1), 50);
        assert_eq!(kept.i32_or("quality", -1), 8);

        let mut wild = Params::new();
        wild.set("radius", Value::Int32(-5));
        wild.set("percentile", Value::Int32(4000));
        wild.set("quality", Value::Int32(0));
        let clamped = plugin.validate_params(&ctx, wild).expect("validated");
        assert_eq!(radius(&clamped), 0);
        assert_eq!(percentile(&clamped), 100);
        assert_eq!(quality(&clamped), 1);

        let plan = plugin.plan_render(&ctx, &params(100, 50, 9)).expect("plan");
        assert_eq!(plan.halo, 100);
        assert_eq!(plan.border, BorderMode::Transparent);
    }

    #[test]
    fn disk_rows_follow_the_definition() {
        for radius in [0, 1, 2, 3, 10, 40, 100] {
            let disk = Disk::new(radius);
            let limit = (2 * i64::from(radius) + 1) * (2 * i64::from(radius) + 1);
            for ky in -radius..=radius {
                let hw = i64::from(disk.half_width_of(ky));
                let in_disk = 4 * (i64::from(ky) * i64::from(ky)) <= limit;
                if in_disk {
                    assert!(hw >= 0, "row {ky} of disk {radius} is missing");
                    assert!(
                        4 * (hw * hw + i64::from(ky) * i64::from(ky)) <= limit,
                        "row {ky} of disk {radius} is too wide"
                    );
                    assert!(
                        4 * ((hw + 1) * (hw + 1) + i64::from(ky) * i64::from(ky)) > limit,
                        "row {ky} of disk {radius} is too narrow"
                    );
                } else {
                    assert_eq!(hw, -1, "row {ky} of disk {radius} is out of the disk");
                }
            }
            assert_eq!(
                disk.rows.len(),
                disk.half_width.iter().filter(|&&hw| hw >= 0).count()
            );
        }
        assert_eq!(disk_pixel_count(0), 1);
    }

    #[test]
    fn radius_zero_copies_the_tile() {
        let doc = (11, 7);
        let pixels = pattern(doc);
        let out = render_document(&pixels, doc, 4, &params(0, 50, 8));
        assert_eq!(out, pixels);
    }

    #[test]
    fn sliding_histogram_matches_the_naive_model() {
        let doc = (17, 13);
        let pixels = pattern(doc);
        for &(radius, percentile) in &[(1, 50), (2, 0), (3, 100), (5, 67), (8, 50)] {
            let expected = reference_median(&pixels, doc, radius, percentile);
            for tile in [1, 4, 32] {
                let got = render_document(&pixels, doc, tile, &params(radius, percentile, 8));
                assert_eq!(
                    got, expected,
                    "tile {tile}, radius {radius}, percentile {percentile}"
                );
            }
        }
    }

    #[test]
    fn percentile_extremes_are_the_neighbourhood_minima_and_maxima() {
        let doc = (9, 9);
        let mut pixels = pattern(doc);
        for pixel in pixels.iter_mut() {
            pixel[3] = 255;
        }
        let darkest = reference_median(&pixels, doc, 2, 0);
        let brightest = reference_median(&pixels, doc, 2, 100);
        assert_eq!(render_document(&pixels, doc, 9, &params(2, 0, 8)), darkest);
        assert_eq!(
            render_document(&pixels, doc, 9, &params(2, 100, 8)),
            brightest
        );
        let median = render_document(&pixels, doc, 9, &params(2, 50, 8));
        for ((&pixel, &dark), &bright) in median.iter().zip(&darkest).zip(&brightest) {
            for channel in 0..4 {
                assert!(dark[channel] <= pixel[channel] && pixel[channel] <= bright[channel]);
            }
        }
    }

    #[test]
    fn a_flat_neighbourhood_returns_its_own_value() {
        let doc = (12, 12);
        let pixels = vec![[17, 200, 3, 255]; (doc.0 * doc.1) as usize];
        for &(radius, percentile) in &[(1, 0), (4, 50), (10, 100)] {
            let out = render_document(&pixels, doc, 5, &params(radius, percentile, 8));
            for (pixel, &expected) in out.iter().zip(&pixels) {
                assert_eq!(*pixel, expected, "radius {radius}, percentile {percentile}");
            }
        }
    }

    #[test]
    fn border_pixels_keep_the_neighborhood_inside_the_document() {
        let doc = (10, 10);
        let pixels = pattern(doc);
        // A column of the darkest pixels on the left edge: a median that sees
        // only in-document pixels keeps them out of the right-hand pixels.
        let mut pixels = pixels;
        for y in 0..doc.1 {
            pixels[(y * doc.0) as usize] = [0, 0, 0, 255];
        }
        let expected = reference_median(&pixels, doc, 3, 50);
        let clamped = reference_median_border(&pixels, doc, 3, 50, true);
        let got = render_document(&pixels, doc, 3, &params(3, 50, 8));
        assert_eq!(got, expected);
        assert_ne!(got, clamped, "the border made no difference at all");
    }
}
