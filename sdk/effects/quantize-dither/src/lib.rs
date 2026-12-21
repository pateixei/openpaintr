//! Quantize / Dither: reduces a selection to a palette of at most `colors`
//! colors, then maps every pixel to its nearest palette entry with
//! Floyd–Steinberg error diffusion.
//!
//! The palette is built from fully opaque pixels, or from the kept pixels
//! when there are none (Paint.NET reference 766, exact). A pixel is kept when
//! its alpha reaches `transparency_threshold` and the selection covers it.
//! Octree merges the sparsest sibling leaves level by level, and Median Cut
//! splits the box with the most pixels at its median count. Each palette
//! entry is the linear-light mean of the pixels it stands for, converted back
//! to 8-bit sRGB.
//!
//! A tile returns one partial: a tag byte that names its histogram — the
//! opaque one, or the kept one when the tile holds no opaque pixel — then the
//! entry count and, per color, its difference from the color before it and its
//! pixel count, each an unsigned LEB128 varint. Colors merge to the weighted
//! mean of the bucket they share while the partial would take more than its
//! share of the host's partial budget, and `finish_reduction` merges the
//! histograms further while they hold more than `MAX_MERGED` colors, so the
//! plugin keeps its memory whatever the number of distinct colors of the
//! image. A merge replaces a color by the mean of the colors around it, so a
//! color that fills a bucket keeps its own value.
//!
//! It is a first model:
//! - Paint.NET 5.2 references 1128 and 1130 match exactly, and 771 (256
//!   colors, no dithering) matches with a mean of 6.2.
//! - Floyd–Steinberg at strength `dithering_level / 8` is a first choice; the
//!   error is diffused from the clamped value. It is not yet fitted.

use std::borrow::Cow;
use std::collections::BTreeMap;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

/// The Quantize / Dither effect.
#[derive(Default)]
pub struct QuantizeDither;

/// Pixel counts per packed sRGB color (`r << 16 | g << 8 | b`), in color order.
/// A `BTreeMap` keeps every merge independent of the order of the partials.
type Histogram = BTreeMap<u32, u64>;

/// The palette algorithm, from the `algorithm` choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Algorithm {
    Octree,
    MedianCut,
}

/// The parameters, each clamped to its range.
#[derive(Clone, Copy, Debug)]
struct Settings {
    algorithm: Algorithm,
    colors: usize,
    dithering_level: u32,
    transparency_threshold: u8,
}

impl Settings {
    /// Reads the parameters, clamping each one to its range.
    fn from_params(params: &Params) -> Self {
        let algorithm = if params.choice_or("algorithm", 0).min(1) == 1 {
            Algorithm::MedianCut
        } else {
            Algorithm::Octree
        };
        Self {
            algorithm,
            colors: params.i32_or("colors", 256).clamp(2, 256) as usize,
            dithering_level: params.i32_or("dithering_level", 7).clamp(0, 8) as u32,
            transparency_threshold: params.i32_or("transparency_threshold", 128).clamp(0, 255)
                as u8,
        }
    }
}

/// Splits a packed color into its red, green, and blue bytes.
fn unpack(rgb: u32) -> [u8; 3] {
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]
}

/// Packs red, green, and blue into one `u32`.
fn pack(r: u8, g: u8, b: u8) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// The first byte of a partial: it names the histogram that follows. A tile
/// with a fully opaque pixel sends its opaque histogram, and a tile with none
/// sends its kept histogram, because `finish_reduction` reads the kept one
/// only when the whole image holds no opaque pixel.
const TAG_OPAQUE: u8 = 1;
const TAG_KEPT: u8 = 0;

/// The longest a varint of a partial may be. Ten bytes carry 70 bits, and the
/// tenth byte of a `u64` varint holds at most one of them.
const MAX_VARINT_BYTES: usize = 10;

/// The bytes of partial results the host keeps across every tile of an image.
const MAX_PARTIALS: usize = 60 * 1024 * 1024;

/// The side of the host's tiles, in pixels.
const TILE_SIDE: usize = 256;

/// The smallest share of `MAX_PARTIALS` one tile keeps, however many tiles the
/// document has.
const MIN_PARTIAL: usize = 64;

/// The last bucket width a merge reaches, whether a tile's colors or a merged
/// histogram's.
const MAX_MERGE_BITS: u32 = 7;

/// The colors one merged histogram may hold. Each color costs an entry of the
/// two histograms and a leaf of the octree once the host has merged the
/// partials, which is far more than the few bytes the color takes on the wire,
/// so the bytes of the partials alone do not bound the memory of the plugin.
const MAX_MERGED: usize = 1024 * 1024;

/// Appends `value` as an unsigned LEB128 varint: 7 bits per byte, low bits
/// first, and the high bit set on every byte but the last.
fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Reads one unsigned LEB128 varint from the front of `bytes` and leaves the
/// rest of the input there. It reports an error rather than panicking when the
/// data ends inside the varint, when the varint runs past `MAX_VARINT_BYTES`,
/// or when it is above `u64`.
fn read_varint(bytes: &mut &[u8]) -> Result<u64, String> {
    let mut value = 0_u64;
    let mut shift = 0_u32;
    for _ in 0..MAX_VARINT_BYTES {
        let Some((byte, rest)) = bytes.split_first() else {
            return Err(String::from("a partial reduction ends inside a varint"));
        };
        *bytes = rest;
        let payload = u64::from(byte & 0x7F);
        // A varint of ten bytes carries 63 bits through the first nine, so the
        // tenth may hold one bit at most and a byte past it holds none.
        if (shift >= 64 && payload != 0) || (shift == 63 && payload > 1) {
            return Err(String::from("a varint of a partial reduction is above u64"));
        }
        value |= payload << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
    Err(String::from(
        "a varint of a partial reduction is longer than ten bytes",
    ))
}

/// Writes the entries of `hist` into `out`: the entry count, then, for each
/// entry in ascending color order, its difference from the previous color (the
/// color itself for the first entry) and its pixel count, each as a varint.
fn write_entries(out: &mut Vec<u8>, hist: &Histogram) -> Result<(), String> {
    let count = u64::try_from(hist.len())
        .map_err(|_| String::from("a tile holds more colors than a u64 counts"))?;
    write_varint(out, count);
    let mut previous = 0_u64;
    for (index, (&rgb, &pixels)) in hist.iter().enumerate() {
        let color = u64::from(rgb);
        write_varint(out, if index == 0 { color } else { color - previous });
        write_varint(out, pixels);
        previous = color;
    }
    Ok(())
}

/// The colors of the `bits`-wide buckets of `hist`, one per bucket that holds
/// a color: the count-weighted mean of the colors of the bucket, rounded to
/// the nearest integer, and the sum of their counts. The mean lies inside the
/// bucket it comes from, so two buckets never give the same color and no count
/// is lost. `bits` of 0 returns `hist` unchanged.
fn merge_colors(hist: &Histogram, bits: u32) -> Histogram {
    if bits == 0 {
        return hist.clone();
    }
    // Per bucket: the sums of its colors' channels and of their counts.
    let mut sums: BTreeMap<u32, ([u128; 3], u128)> = BTreeMap::new();
    for (&rgb, &pixels) in hist {
        let channels = unpack(rgb);
        let bucket = pack(
            channels[0] >> bits,
            channels[1] >> bits,
            channels[2] >> bits,
        );
        let entry = sums.entry(bucket).or_insert(([0_u128; 3], 0_u128));
        for (sum, channel) in entry.0.iter_mut().zip(channels) {
            *sum += u128::from(channel) * u128::from(pixels);
        }
        entry.1 += u128::from(pixels);
    }
    let mut out = Histogram::new();
    for (channels, count) in sums.into_values() {
        // (2 · Σ value · count + Σ count) / (2 · Σ count) is the mean rounded
        // to the nearest integer. It stays inside the bucket, so it fits a byte.
        let mean = channels.map(|sum| ((2 * sum + count) / (2 * count)).min(255_u128) as u8);
        out.insert(pack(mean[0], mean[1], mean[2]), count as u64);
    }
    out
}

/// Brings `hist` down to at most `MAX_MERGED` colors by merging it to coarser
/// buckets, and leaves the width reached in `bits`, so that a histogram merged
/// once never merges to a finer bucket later. The merging stops as soon as the
/// histogram holds at most half of `MAX_MERGED`, or at the last bucket width.
fn bound(hist: &mut Histogram, bits: &mut u32) {
    if hist.len() <= MAX_MERGED {
        return;
    }
    *bits = (*bits).max(1);
    *hist = merge_colors(hist, *bits);
    while hist.len() > MAX_MERGED / 2 && *bits < MAX_MERGE_BITS {
        *bits += 1;
        *hist = merge_colors(hist, *bits);
    }
}

/// The number of host tiles along one side of a document `extent` pixels long.
fn tiles_across(extent: u32) -> usize {
    let side = usize::try_from(extent).unwrap_or(usize::MAX);
    side.saturating_add(TILE_SIDE - 1)
        .checked_div(TILE_SIDE)
        .unwrap_or(1)
        .max(1)
}

/// The bytes of partials one tile of a document may send: its share of the
/// host's partial budget. It never falls below the smallest summary that
/// carries one color.
fn budget_of(ctx: &OperationContext) -> usize {
    let tiles = tiles_across(ctx.doc_width) * tiles_across(ctx.doc_height);
    (MAX_PARTIALS / tiles).max(MIN_PARTIAL)
}

/// The partial of one tile within `budget`: the tag byte, then the entries of
/// the opaque histogram when the tile holds a fully opaque pixel and of the
/// kept one when it holds none. While the encoding is longer than the tile's
/// byte budget, the colors merge to the means of their buckets, one bit width
/// at a time, until it fits or the bucket width reaches its last.
fn encode_tile(budget: usize, opaque: &Histogram, kept: &Histogram) -> Result<Vec<u8>, String> {
    let (tag, hist) = if opaque.is_empty() {
        (TAG_KEPT, kept)
    } else {
        (TAG_OPAQUE, opaque)
    };
    let mut bits = 0_u32;
    loop {
        // At width 0 no color merges, so the tile's own histogram is the summary.
        let merged = if bits == 0 {
            Cow::Borrowed(hist)
        } else {
            Cow::Owned(merge_colors(hist, bits))
        };
        let mut out = vec![tag];
        write_entries(&mut out, &merged)?;
        if out.len() <= budget || bits == MAX_MERGE_BITS {
            return Ok(out);
        }
        bits += 1;
    }
}

/// Adds one histogram to `hist`, as `write_entries` writes them: the entry
/// count, then the color differences and the pixel counts in ascending color
/// order.
fn read_histogram(hist: &mut Histogram, bytes: &mut &[u8]) -> Result<(), String> {
    let count = read_varint(bytes)?;
    let entries = usize::try_from(count)
        .map_err(|_| String::from("a partial reduction holds an implausible entry count"))?;
    let mut previous: Option<u64> = None;
    for _ in 0..entries {
        let delta = read_varint(bytes)?;
        let color = match previous {
            None => delta,
            Some(last) => last
                .checked_add(delta)
                .ok_or_else(|| String::from("the colors of a partial reduction do not fit"))?,
        };
        if color > 0xFF_FFFF {
            return Err(String::from(
                "a partial reduction holds a color outside 24 bits",
            ));
        }
        let rgb = color as u32;
        if previous.is_some_and(|last| u64::from(rgb) <= last) {
            return Err(String::from(
                "a partial reduction holds colors that are not ascending",
            ));
        }
        let pixels = read_varint(bytes)?;
        let total = hist.entry(rgb).or_insert(0);
        *total = total
            .checked_add(pixels)
            .ok_or_else(|| String::from("the histogram count overflows"))?;
        previous = Some(u64::from(rgb));
    }
    Ok(())
}

/// Reads a partial and drops its entries. A partial whose histogram the
/// palette does not use still costs every check `read_histogram` makes, without
/// keeping the colors it holds.
fn validate_partial(bytes: &[u8]) -> Result<(), String> {
    let mut scratch = Histogram::new();
    let mut other = Histogram::new();
    merge_partial(&mut scratch, &mut other, bytes)
}

/// Adds one partial to the merged histograms: its tag byte says whether the
/// entries that follow are the opaque or the kept histogram of a tile.
fn merge_partial(opaque: &mut Histogram, kept: &mut Histogram, bytes: &[u8]) -> Result<(), String> {
    let mut rest = bytes;
    let Some((tag, tail)) = rest.split_first() else {
        return Err(String::from("a partial reduction has no tag byte"));
    };
    rest = tail;
    let tag = *tag;
    match tag {
        TAG_OPAQUE => read_histogram(opaque, &mut rest)?,
        TAG_KEPT => read_histogram(kept, &mut rest)?,
        _ => {
            return Err(String::from("a partial reduction holds an unknown tag"));
        }
    }
    if !rest.is_empty() {
        return Err(String::from("a partial reduction holds trailing bytes"));
    }
    Ok(())
}

/// Serializes a palette as `u32 n` followed by `n` sRGB triples.
fn encode_palette(palette: &[[u8; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 3 * palette.len());
    out.extend_from_slice(&(palette.len() as u32).to_le_bytes());
    for color in palette {
        out.extend_from_slice(color);
    }
    out
}

/// Parses a palette written by `encode_palette`.
fn decode_palette(bytes: &[u8]) -> Result<Vec<[u8; 3]>, String> {
    let Some((count, body)) = bytes.split_first_chunk::<4>() else {
        return Err(String::from("the palette has no entry count"));
    };
    let n = u32::from_le_bytes(*count) as usize;
    let (triples, rest) = body.as_chunks::<3>();
    if !rest.is_empty() || triples.len() != n {
        return Err(String::from(
            "the palette length does not match its entry count",
        ));
    }
    Ok(triples.to_vec())
}

/// Linear light of each 8-bit sRGB value, by IEC 61966-2-1.
fn linear_lut() -> [f64; 256] {
    core::array::from_fn(|i| {
        let v = i as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            math::pow((v + 0.055) / 1.055, 2.4)
        }
    })
}

/// The 8-bit sRGB value of a linear-light value, rounded to the nearest integer.
fn linear_to_srgb(linear: f64) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * math::pow(v, 1.0 / 2.4) - 0.055
    };
    math::round(s * 255.0).clamp(0.0, 255.0) as u8
}

/// The pixel count and the summed linear colors of one octree node or box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Leaf {
    count: u64,
    linear_sum: [f64; 3],
}

impl Leaf {
    /// Adds the pixels and linear colors of `other`.
    fn absorb(&mut self, other: Leaf) {
        self.count += other.count;
        for (sum, add) in self.linear_sum.iter_mut().zip(other.linear_sum) {
            *sum += add;
        }
    }
}

/// The depth of a single color in the octree.
const LEAF_DEPTH: u8 = 8;

/// The 24-bit octree path of a color: eight octal digits, one per bit level,
/// most significant first.
fn octree_path(rgb: u32) -> u32 {
    let [r, g, b] = unpack(rgb);
    (0..8).rev().fold(0, |path, bit| {
        let digit = (((r >> bit) & 1) << 2) | (((g >> bit) & 1) << 1) | ((b >> bit) & 1);
        (path << 3) | u32::from(digit)
    })
}

/// Octree palette. Every color starts as a leaf at depth 8. While there are
/// more leaves than `colors`, the sibling groups at the deepest level merge
/// into their parents, smallest group first.
fn octree_palette(hist: &Histogram, colors: usize, lut: &[f64; 256]) -> Vec<[u8; 3]> {
    // Leaves keyed by (depth, path prefix): a leaf at depth d keeps its first d digits.
    let mut leaves: BTreeMap<(u8, u32), Leaf> = BTreeMap::new();
    for (&rgb, &count) in hist {
        let linear_sum = unpack(rgb).map(|c| lut[usize::from(c)] * count as f64);
        leaves.insert((LEAF_DEPTH, octree_path(rgb)), Leaf { count, linear_sum });
    }
    while leaves.len() > colors {
        let Some((&(depth, _), _)) = leaves.last_key_value() else {
            break;
        };
        if depth == 0 {
            break;
        }
        // The pixel total of each parent of a deepest leaf.
        let mut totals: BTreeMap<u32, u64> = BTreeMap::new();
        for (&(_, path), leaf) in leaves.range((depth, 0)..(depth + 1, 0)) {
            *totals.entry(path >> 3).or_insert(0) += leaf.count;
        }
        // Smallest total first; ties go to the lower parent key.
        let mut groups: Vec<(u64, u32)> = totals
            .into_iter()
            .map(|(parent, total)| (total, parent))
            .collect();
        groups.sort_unstable();
        for (_, parent) in groups {
            let mut merged = Leaf::default();
            for digit in 0..8 {
                if let Some(child) = leaves.remove(&(depth, (parent << 3) | digit)) {
                    merged.absorb(child);
                }
            }
            leaves
                .entry((depth - 1, parent))
                .or_default()
                .absorb(merged);
            if leaves.len() <= colors {
                break;
            }
        }
    }
    // Each leaf's linear mean, ordered by its position in the octree.
    let mut entries: Vec<(u32, [u8; 3])> = leaves
        .into_iter()
        .map(|((depth, path), leaf)| {
            let key = path << (3 * u32::from(LEAF_DEPTH - depth));
            let mean = leaf
                .linear_sum
                .map(|sum| linear_to_srgb(sum / leaf.count as f64));
            (key, mean)
        })
        .collect();
    entries.sort_unstable_by_key(|&(key, _)| key);
    entries.into_iter().map(|(_, color)| color).collect()
}

/// A median-cut box: its distinct colors with their pixel counts, and their total.
struct Cell {
    colors: Vec<(u32, u64)>,
    total: u64,
}

/// Median Cut palette. Boxes split until there are `colors` of them, or until
/// no box holds two distinct colors.
fn median_cut_palette(hist: &Histogram, colors: usize, lut: &[f64; 256]) -> Vec<[u8; 3]> {
    let all: Vec<(u32, u64)> = hist.iter().map(|(&rgb, &count)| (rgb, count)).collect();
    let total: u64 = all.iter().map(|&(_, count)| count).sum();
    let mut cells = vec![Cell { colors: all, total }];
    while cells.len() < colors {
        let Some(index) = largest_splittable(&cells) else {
            break;
        };
        let upper = split_cell(&mut cells[index]);
        cells.insert(index + 1, upper);
    }
    cells.iter().map(|cell| cell_mean(cell, lut)).collect()
}

/// The index of the box with the most pixels among those holding two or more
/// colors. The first such box wins a tie.
fn largest_splittable(cells: &[Cell]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (index, cell) in cells.iter().enumerate() {
        if cell.colors.len() > 1 && best.is_none_or(|b| cell.total > cells[b].total) {
            best = Some(index);
        }
    }
    best
}

/// Splits `cell` at the median pixel count along its widest channel. The lower
/// part stays in `cell`, and the upper part is returned.
fn split_cell(cell: &mut Cell) -> Cell {
    let channel = widest_channel(&cell.colors);
    cell.colors
        .sort_by_key(|&(rgb, _)| (unpack(rgb)[channel], rgb));
    let at = median_index(&cell.colors, cell.total);
    let colors = cell.colors.split_off(at);
    let total: u64 = colors.iter().map(|&(_, count)| count).sum();
    cell.total -= total;
    Cell { colors, total }
}

/// The channel (0 red, 1 green, 2 blue) with the largest sRGB range. The
/// earlier channel wins a tie.
fn widest_channel(colors: &[(u32, u64)]) -> usize {
    let mut best = 0;
    let mut best_range = -1_i32;
    for channel in 0..3 {
        let (low, high) = colors
            .iter()
            .fold((u8::MAX, u8::MIN), |(low, high), &(rgb, _)| {
                let value = unpack(rgb)[channel];
                (low.min(value), high.max(value))
            });
        let range = i32::from(high) - i32::from(low);
        if range > best_range {
            best = channel;
            best_range = range;
        }
    }
    best
}

/// Where the lower part ends: after the first color at which the running count
/// reaches half of `total`. Both parts keep at least one color.
fn median_index(colors: &[(u32, u64)], total: u64) -> usize {
    let mut running = 0;
    let mut index = colors.len();
    for (i, &(_, count)) in colors.iter().enumerate() {
        running += count;
        if 2 * running >= total {
            index = i + 1;
            break;
        }
    }
    index.clamp(1, colors.len() - 1)
}

/// The linear-light mean of a box's colors, as 8-bit sRGB.
fn cell_mean(cell: &Cell, lut: &[f64; 256]) -> [u8; 3] {
    let mut sum = [0.0_f64; 3];
    for &(rgb, count) in &cell.colors {
        for (slot, channel) in sum.iter_mut().zip(unpack(rgb)) {
            *slot += lut[usize::from(channel)] * count as f64;
        }
    }
    sum.map(|s| linear_to_srgb(s / cell.total as f64))
}

/// The palette of a histogram, with at most `settings.colors` entries.
fn build_palette(hist: &Histogram, settings: &Settings) -> Vec<[u8; 3]> {
    if hist.is_empty() {
        return Vec::new();
    }
    let lut = linear_lut();
    match settings.algorithm {
        Algorithm::Octree => octree_palette(hist, settings.colors, &lut),
        Algorithm::MedianCut => median_cut_palette(hist, settings.colors, &lut),
    }
}

/// The index of the palette entry nearest to `v`, with `v` clamped to 0..=255,
/// in squared sRGB distance. The lowest index wins a tie.
fn nearest(palette: &[[u8; 3]], v: [f64; 3]) -> usize {
    let target = v.map(|c| c.clamp(0.0, 255.0));
    let mut best = 0;
    let mut best_distance = f64::INFINITY;
    for (index, entry) in palette.iter().enumerate() {
        let distance: f64 = target
            .iter()
            .zip(entry)
            .map(|(t, &e)| {
                let d = t - f64::from(e);
                d * d
            })
            .sum();
        if distance < best_distance {
            best = index;
            best_distance = distance;
        }
    }
    best
}

/// Adds `weight` times `error` to the three error slots of column `x` in `row`.
fn add_error(row: &mut [f64], x: usize, error: [f64; 3], weight: f64) {
    for (slot, e) in row[x * 3..x * 3 + 3].iter_mut().zip(error) {
        *slot += e * weight;
    }
}

/// Reads a carry: little-endian `f64` values.
fn read_carry(bytes: &[u8]) -> Vec<f64> {
    // The caller has checked the length, so there is no remainder.
    let (values, _) = bytes.as_chunks::<8>();
    values
        .iter()
        .map(|&chunk| f64::from_le_bytes(chunk))
        .collect()
}

/// Writes error values as a carry: little-endian `f64` values.
fn write_carry(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl EffectPlugin for QuantizeDither {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_strips(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn reduce_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        src: &TileView,
        coverage: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        let threshold = Settings::from_params(params).transparency_threshold;
        let (width, height) = (src.width(), src.height());
        let pixels = width as usize * height as usize;
        if let Some(bytes) = coverage
            && bytes.len() != pixels
        {
            return Err(String::from("the coverage does not match the tile"));
        }
        // Two histograms: the fully opaque pixels that vote for the palette,
        // and every pixel the threshold keeps.
        let mut opaque = Histogram::new();
        let mut kept = Histogram::new();
        for y in 0..height {
            for x in 0..width {
                let index = y as usize * width as usize + x as usize;
                if coverage.is_some_and(|bytes| bytes[index] == 0) {
                    continue;
                }
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);
                if a >= threshold {
                    let rgb = pack(r, g, b);
                    *kept.entry(rgb).or_insert(0) += 1;
                    if a == 255 {
                        *opaque.entry(rgb).or_insert(0) += 1;
                    }
                }
            }
        }
        encode_tile(budget_of(ctx), &opaque, &kept)
    }

    fn finish_reduction(
        &self,
        _ctx: &OperationContext,
        params: &Params,
        partials: Vec<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let settings = Settings::from_params(params);
        let mut opaque = Histogram::new();
        let mut kept = Histogram::new();
        let mut opaque_bits = 0_u32;
        let mut kept_bits = 0_u32;
        // The partials are consumed as they are read, so each one is dropped as
        // soon as its entries are added.
        for partial in partials {
            // Once a tile holds an opaque pixel, the palette comes from the
            // opaque pixels alone: the entries of a later partial tagged with
            // the kept histogram are read to check them and then dropped, and
            // `kept` is freed. An opaque partial is merged all the same.
            let opaque_part = partial.first().is_some_and(|tag| *tag == TAG_OPAQUE);
            if opaque.is_empty() || opaque_part {
                merge_partial(&mut opaque, &mut kept, &partial)?;
                bound(&mut opaque, &mut opaque_bits);
                bound(&mut kept, &mut kept_bits);
            } else {
                validate_partial(&partial)?;
            }
            if !opaque.is_empty() {
                // The kept histogram is free once the opaque pixels vote.
                kept.clear();
            }
        }
        // The opaque pixels vote for the palette; when there are none, the
        // kept pixels stand in for them, and an empty palette comes out when
        // both are empty. The histogram that is not used is freed before the
        // palette is built, so it does not sit in memory next to it.
        let palette = if opaque.is_empty() {
            drop(opaque);
            build_palette(&kept, &settings)
        } else {
            drop(kept);
            build_palette(&opaque, &settings)
        };
        Ok(encode_palette(&palette))
    }

    fn render_strip(
        &self,
        _ctx: &OperationContext,
        params: &Params,
        reduction: Option<&[u8]>,
        src: &TileView,
        carry: Option<&[u8]>,
        dst: &mut TileMut,
    ) -> Result<Vec<u8>, String> {
        let settings = Settings::from_params(params);
        let reduction =
            reduction.ok_or_else(|| String::from("the palette reduction is missing"))?;
        let palette = decode_palette(reduction)?;
        let (width, height) = (dst.width(), dst.height());
        if src.width() != width || src.height() != height {
            return Err(String::from("the strip input and output differ in size"));
        }
        let row_len = width as usize * 3;
        // `cur` is the error of the row being written, `next` the error of the row below it.
        let mut cur = match carry {
            Some(bytes) if bytes.len() == row_len * 8 => read_carry(bytes),
            Some(_) => return Err(String::from("the carry does not match the strip width")),
            None => vec![0.0; row_len],
        };
        let mut next = vec![0.0; row_len];
        let level = f64::from(settings.dithering_level) / 8.0;
        let threshold = settings.transparency_threshold;
        // Error lands only on opaque-enough pixels. The row below the strip is
        // not visible here, so its error is carried anyway, and the next strip
        // skips those pixels when it writes them.
        let accepts = |x: u32, y: u32| y >= height || src.rgba8(x as i32, y as i32)[3] >= threshold;

        for y in 0..height {
            for x in 0..width {
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);
                if palette.is_empty() || a < threshold {
                    dst.set_rgba8(x, y, [0, 0, 0, 0]);
                    continue;
                }
                let column = x as usize;
                let value = [
                    f64::from(r) + cur[column * 3],
                    f64::from(g) + cur[column * 3 + 1],
                    f64::from(b) + cur[column * 3 + 2],
                ];
                let chosen = palette[nearest(&palette, value)];
                dst.set_rgba8(x, y, [chosen[0], chosen[1], chosen[2], 255]);
                if settings.dithering_level > 0 {
                    // The error comes from the clamped value, so it stays bounded.
                    let error: [f64; 3] = core::array::from_fn(|c| {
                        (value[c].clamp(0.0, 255.0) - f64::from(chosen[c])) * level
                    });
                    // Floyd–Steinberg: 7/16 to the right, and 3/16, 5/16, 1/16 to the row below.
                    if x + 1 < width && accepts(x + 1, y) {
                        add_error(&mut cur, column + 1, error, 7.0 / 16.0);
                    }
                    if x > 0 && accepts(x - 1, y + 1) {
                        add_error(&mut next, column - 1, error, 3.0 / 16.0);
                    }
                    if accepts(x, y + 1) {
                        add_error(&mut next, column, error, 5.0 / 16.0);
                    }
                    if x + 1 < width && accepts(x + 1, y + 1) {
                        add_error(&mut next, column + 1, error, 1.0 / 16.0);
                    }
                }
            }
            // The row below becomes the current row, and the finished row is cleared.
            std::mem::swap(&mut cur, &mut next);
            next.fill(0.0);
        }
        Ok(write_carry(&cur))
    }
}

export_effect!(QuantizeDither);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::{Value, ui::UiBuilder, wit};

    fn ctx() -> OperationContext {
        OperationContext {
            doc_width: 16,
            doc_height: 16,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        }
    }

    fn params(colors: i32, algorithm: u32, level: i32, threshold: i32) -> Params {
        let mut p = Params::new();
        p.set("algorithm", Value::Choice(algorithm));
        p.set("colors", Value::Int32(colors));
        p.set("dithering_level", Value::Int32(level));
        p.set("transparency_threshold", Value::Int32(threshold));
        p
    }

    /// A `width` × `height` tile whose first row is `y0` in the document.
    fn view(y0: u32, width: u32, height: u32, bytes: &[u8]) -> TileView<'_> {
        let region = wit::TileRegion {
            out_x: 0,
            out_y: y0,
            out_w: width,
            out_h: height,
            halo: 0,
        };
        TileView::from_wit(region, bytes).expect("the bytes match the tile")
    }

    /// The partial that `reduce_tile` writes for a tile.
    fn reduce(
        bytes: &[u8],
        width: u32,
        height: u32,
        coverage: Option<&[u8]>,
        p: &Params,
    ) -> Vec<u8> {
        let src = view(0, width, height, bytes);
        QuantizeDither
            .reduce_tile(&ctx(), p, &src, coverage)
            .expect("the tile reduces")
    }

    /// The palette that `finish_reduction` builds from `partials`.
    fn palette_of(partials: Vec<Vec<u8>>, p: &Params) -> Vec<[u8; 3]> {
        let bytes = QuantizeDither
            .finish_reduction(&ctx(), p, partials)
            .expect("the reduction finishes");
        decode_palette(&bytes).expect("the palette decodes")
    }

    /// Renders rows `y0..y0 + height` of `image` as one strip. Returns its
    /// pixels and the carry for the strip below.
    fn strip(
        image: &[u8],
        width: u32,
        y0: u32,
        height: u32,
        palette: &[u8],
        p: &Params,
        carry: Option<&[u8]>,
    ) -> (Vec<u8>, Vec<u8>) {
        let start = (y0 * width * 4) as usize;
        let end = start + (width * height * 4) as usize;
        let src = view(y0, width, height, &image[start..end]);
        let mut dst = TileMut::new(0, y0, width, height);
        let next = QuantizeDither
            .render_strip(&ctx(), p, Some(palette), &src, carry, &mut dst)
            .expect("the strip renders");
        (dst.into_bytes(), next)
    }

    /// One row of 256 opaque gray pixels, from black to white.
    fn gray_ramp() -> Vec<u8> {
        (0..=255_u8).flat_map(|v| [v, v, v, 255]).collect()
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("quantize-dither", true)
            .choice(
                "algorithm",
                "param.algorithm",
                0,
                &["option.octree", "option.median_cut"],
            )
            .int("colors", "param.colors", 2, 256, 256)
            .int("dithering_level", "param.dithering_level", 0, 8, 7)
            .int(
                "transparency_threshold",
                "param.transparency_threshold",
                0,
                255,
                128,
            )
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
            "menu.quantize_dither",
            "option.median_cut",
            "option.octree",
            "param.algorithm",
            "param.colors",
            "param.dithering_level",
            "param.transparency_threshold",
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
    fn octree_gray_ramp_gives_the_reference_levels() {
        let p = params(4, 0, 7, 128);
        let palette = palette_of(vec![reduce(&gray_ramp(), 256, 1, None, &p)], &p);
        assert_eq!(palette.len(), 4);
        for (entry, expected) in palette.iter().zip([36_i32, 98, 161, 225]) {
            for &channel in entry {
                assert!(
                    (i32::from(channel) - expected).abs() <= 1,
                    "{channel} is not within 1 of {expected}"
                );
            }
        }
    }

    #[test]
    fn median_cut_keeps_three_colors_exactly() {
        let colors = [[0, 0, 0], [200, 60, 40], [255, 255, 255]];
        let tile: Vec<u8> = colors
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255].repeat(10))
            .collect();
        let p = params(8, 1, 7, 128);
        let palette = palette_of(vec![reduce(&tile, 30, 1, None, &p)], &p);
        assert_eq!(palette, vec![[0, 0, 0], [200, 60, 40], [255, 255, 255]]);
    }

    /// A histogram over four colors with the counts 1, 127, 128, and 65536,
    /// which take one, one, two, and three varint bytes.
    fn counted_histogram() -> Histogram {
        [1_u64, 127, 128, 65_536]
            .into_iter()
            .enumerate()
            .map(|(index, count)| {
                (
                    pack(index as u8, (index * 40) as u8, 200 - (index * 30) as u8),
                    count,
                )
            })
            .collect()
    }

    /// The bytes of `value` as one unsigned LEB128 varint.
    fn varint(value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        write_varint(&mut out, value);
        out
    }

    /// A 256 × 256 tile where nearly every pixel has its own color.
    fn noise_tile() -> Vec<u8> {
        (0..256_u32 * 256)
            .flat_map(|i| {
                let mut x = u64::from(i).wrapping_add(0x9E37_79B9_7F4A_7C15);
                x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                let [r, g, b, ..] = (x ^ (x >> 31)).to_le_bytes();
                [r, g, b, 255]
            })
            .collect()
    }

    /// The partial that holds `hist` under `tag`.
    fn partial(tag: u8, hist: &Histogram) -> Vec<u8> {
        let mut out = vec![tag];
        write_entries(&mut out, hist).expect("the entries encode");
        out
    }

    /// Adds one partial to two empty histograms and returns what they hold.
    fn decode(bytes: &[u8]) -> Result<(Histogram, Histogram), String> {
        let mut opaque = Histogram::new();
        let mut kept = Histogram::new();
        merge_partial(&mut opaque, &mut kept, bytes)?;
        Ok((opaque, kept))
    }

    #[test]
    fn varints_round_trip_their_byte_boundaries() {
        for value in [0_u64, 1, 127, 128, 16_383, 16_384, u64::MAX] {
            let bytes = varint(value);
            let mut rest = bytes.as_slice();
            assert_eq!(read_varint(&mut rest).expect("the varint decodes"), value);
            assert!(rest.is_empty(), "the varint of {value} leaves bytes");
        }
        // One byte up to 127, two up to 16383, three up to 2097151, and so on.
        assert_eq!(varint(127).len(), 1);
        assert_eq!(varint(128).len(), 2);
        assert_eq!(varint(u64::MAX).len(), MAX_VARINT_BYTES);
    }

    #[test]
    fn a_histogram_round_trips_through_a_partial() {
        let hist = counted_histogram();
        let bytes = partial(TAG_OPAQUE, &hist);
        assert_eq!(bytes[0], TAG_OPAQUE);
        let (opaque, kept) = decode(&bytes).expect("the partial decodes");
        assert_eq!(opaque, hist);
        assert!(
            kept.is_empty(),
            "a tagged opaque partial fills the kept one"
        );
        // The entries hold the color differences and the counts, in color order.
        let mut rest = &bytes[1..];
        assert_eq!(read_varint(&mut rest).expect("the count decodes"), 4);
        let mut previous = 0_u64;
        for (index, (&rgb, &count)) in hist.iter().enumerate() {
            let color = u64::from(rgb);
            let expected = if index == 0 { color } else { color - previous };
            assert_eq!(read_varint(&mut rest).expect("the color decodes"), expected);
            assert_eq!(read_varint(&mut rest).expect("the count decodes"), count);
            previous = color;
        }
        assert!(rest.is_empty(), "entries are left over");
    }

    #[test]
    fn a_tile_sends_the_opaque_histogram_when_it_has_an_opaque_pixel() {
        let p = params(256, 0, 7, 128);
        let red = pack(10, 20, 30);
        let blue = pack(1, 2, 3);
        // A tile with one opaque pixel and one kept one holds both colors in
        // its opaque histogram for the opaque pixel only, and is tagged 1.
        let mixed: Vec<u8> = [[10, 20, 30, 255], [1, 2, 3, 200]]
            .into_iter()
            .flatten()
            .collect();
        let first = reduce(&mixed, 2, 1, None, &p);
        let mut opaque = Histogram::new();
        opaque.insert(red, 1);
        let mut kept = Histogram::new();
        kept.insert(red, 1);
        kept.insert(blue, 1);
        assert_eq!(first, partial(TAG_OPAQUE, &opaque));
        // A tile with no opaque pixel sends its kept histogram, tagged 0.
        let soft: Vec<u8> = [[1, 2, 3, 200], [1, 2, 3, 254]]
            .into_iter()
            .flatten()
            .collect();
        let second = reduce(&soft, 2, 1, None, &p);
        let mut soft_kept = Histogram::new();
        soft_kept.insert(blue, 2);
        assert_eq!(second, partial(TAG_KEPT, &soft_kept));
        // Both decode into the histogram they name, and nothing else.
        assert_eq!(
            decode(&first).expect("the first decodes"),
            (opaque, Histogram::new())
        );
        assert_eq!(
            decode(&second).expect("the second decodes"),
            (Histogram::new(), soft_kept)
        );
    }

    #[test]
    fn reduction_round_trips_and_merges_in_any_order() {
        let p = params(256, 0, 7, 128);
        // Coverage 0 skips the second pixel, and alpha 0 skips the last one.
        let tile: Vec<u8> = [
            [10, 20, 30, 255],
            [10, 20, 30, 255],
            [200, 0, 0, 255],
            [9, 9, 9, 0],
        ]
        .into_iter()
        .flatten()
        .collect();
        let first = reduce(&tile, 2, 2, Some(&[1, 0, 1, 1]), &p);
        let mut expected = Histogram::new();
        expected.insert(pack(10, 20, 30), 1);
        expected.insert(pack(200, 0, 0), 1);
        // Every kept pixel is opaque here, so the tile sends its opaque
        // histogram, tagged 1.
        assert_eq!(first, partial(TAG_OPAQUE, &expected));
        let (decoded, decoded_kept) = decode(&first).expect("the partial decodes");
        assert_eq!(decoded, expected);
        assert!(decoded_kept.is_empty());

        let second = reduce(&[10, 20, 30, 255].repeat(3), 1, 3, None, &p);
        let empty = reduce(&[0, 0, 0, 0], 1, 1, None, &p);
        let forward = palette_of(vec![first.clone(), second.clone(), empty.clone()], &p);
        let backward = palette_of(vec![empty, second, first], &p);
        assert_eq!(forward, backward);
        assert_eq!(forward, vec![[10, 20, 30], [200, 0, 0]]);
        assert_eq!(
            QuantizeDither
                .finish_reduction(&ctx(), &p, Vec::new())
                .expect("an empty reduction finishes"),
            vec![0, 0, 0, 0]
        );
    }

    #[test]
    fn a_partial_without_a_tag_byte_is_refused() {
        let error = decode(&[]).expect_err("an empty partial is refused");
        assert!(error.contains("tag"), "{error}");
    }

    #[test]
    fn a_partial_with_an_unknown_tag_is_refused() {
        let bytes = partial(TAG_OPAQUE, &counted_histogram());
        let mut unknown = bytes.clone();
        unknown[0] = 2;
        let error = decode(&unknown).expect_err("an unknown tag is refused");
        assert!(error.contains("tag"), "{error}");
    }

    #[test]
    fn a_partial_with_trailing_bytes_is_refused() {
        let mut bytes = partial(TAG_OPAQUE, &counted_histogram());
        bytes.push(0);
        let error = decode(&bytes).expect_err("trailing bytes are refused");
        assert!(error.contains("trailing"), "{error}");
    }

    #[test]
    fn a_truncated_partial_is_refused() {
        let bytes = partial(TAG_OPAQUE, &counted_histogram());
        for end in 0..bytes.len() {
            let error = decode(&bytes[..end]).expect_err("a short partial is refused");
            assert!(
                error.contains("varint") || error.contains("tag"),
                "the first {end} bytes: {error}"
            );
        }
    }

    #[test]
    fn a_varint_longer_than_ten_bytes_is_refused() {
        let mut bytes = vec![TAG_OPAQUE];
        bytes.extend(core::iter::repeat_n(0x80_u8, MAX_VARINT_BYTES + 1));
        let error = decode(&bytes).expect_err("a long varint is refused");
        assert!(error.contains("ten bytes"), "{error}");
    }

    #[test]
    fn a_varint_above_u64_is_refused() {
        let mut bytes = vec![TAG_OPAQUE];
        bytes.extend(core::iter::repeat_n(0x80_u8, MAX_VARINT_BYTES - 1));
        // The tenth byte of a u64 varint may hold one bit at most.
        bytes.push(0x80 | 0x02);
        let error = decode(&bytes).expect_err("a varint above u64 is refused");
        assert!(error.contains("u64"), "{error}");
    }

    #[test]
    fn a_color_outside_24_bits_is_refused() {
        let bytes = [vec![TAG_OPAQUE], varint(1), varint(0x0100_0000), varint(1)].concat();
        let error = decode(&bytes).expect_err("a wide color is refused");
        assert!(error.contains("24 bits"), "{error}");
    }

    #[test]
    fn colors_that_are_not_ascending_are_refused() {
        let red = pack(200, 0, 0);
        let bytes = [
            vec![TAG_OPAQUE],
            varint(2),
            varint(u64::from(red)),
            varint(1),
            // The same color again: the difference is 0, not ascending.
            varint(0),
            varint(1),
        ]
        .concat();
        let error = decode(&bytes).expect_err("a repeated color is refused");
        assert!(error.contains("ascending"), "{error}");
    }

    /// A count that asks for more entries than the partial holds is refused
    /// where the entries run out, whatever the width of `usize`.
    #[test]
    fn an_entry_count_beyond_the_partial_is_refused() {
        let bytes = [vec![TAG_OPAQUE], varint(1_u64 << 40)].concat();
        let error = decode(&bytes).expect_err("a count without entries is refused");
        assert!(
            error.contains("varint") || error.contains("entry count"),
            "{error}"
        );
    }

    #[test]
    fn a_count_that_overflows_the_histogram_is_refused() {
        let blue = pack(1, 2, 3);
        let first = [
            vec![TAG_OPAQUE],
            varint(1),
            varint(u64::from(blue)),
            varint(u64::MAX),
        ]
        .concat();
        let second = [
            vec![TAG_OPAQUE],
            varint(1),
            varint(u64::from(blue)),
            varint(1),
        ]
        .concat();
        let error = decode(&first)
            .and_then(|(mut opaque, mut kept)| merge_partial(&mut opaque, &mut kept, &second))
            .expect_err("an overflowing count is refused");
        assert!(error.contains("overflows"), "{error}");
    }

    /// A document of 65536 × 65536 pixels holds 65536 tiles, so each one keeps
    /// a share of `MAX_PARTIALS` far below the size of an exact histogram.
    #[test]
    fn a_full_tile_of_distinct_colors_stays_within_its_budget() {
        let ctx = OperationContext {
            doc_width: 65_536,
            doc_height: 65_536,
            ..ctx()
        };
        let budget = budget_of(&ctx);
        assert_eq!(budget, MAX_PARTIALS / 65_536);
        let tile = noise_tile();
        let p = params(256, 0, 7, 128);
        let src = view(0, 256, 256, tile.as_slice());
        let bytes = QuantizeDither
            .reduce_tile(&ctx, &p, &src, None)
            .expect("the tile reduces");
        assert!(
            bytes.len() <= budget,
            "the partial takes {} bytes and the budget is {}",
            bytes.len(),
            budget
        );
        // The colors merged to the means of their buckets to get there, and
        // every pixel of the tile is counted once.
        let (opaque, _) = decode(&bytes).expect("the merged partial decodes");
        assert!(opaque.len() < 65_536, "nothing merged");
        assert_eq!(
            opaque.values().sum::<u64>(),
            65_536,
            "the merged counts lost pixels"
        );
    }

    /// A document of 4000 × 3000 pixels holds 192 tiles, and a tile of random
    /// colors merges them to stay within its byte budget.
    #[test]
    fn a_detailed_tile_of_a_large_document_merges_its_colors() {
        let ctx = OperationContext {
            doc_width: 4000,
            doc_height: 3000,
            ..ctx()
        };
        let budget = budget_of(&ctx);
        assert_eq!(budget, MAX_PARTIALS / 192);
        let p = params(8, 0, 7, 128);
        let tile = noise_tile();
        let src = view(0, 256, 256, &tile);
        let bytes = QuantizeDither
            .reduce_tile(&ctx, &p, &src, None)
            .expect("the tile reduces");
        let (opaque, _) = decode(&bytes).expect("the partial decodes");
        assert!(bytes.len() <= budget, "the partial is too long");
        assert!(opaque.len() < 65_536, "nothing merged");
        assert_eq!(opaque.values().sum::<u64>(), 65_536, "counts lost pixels");
    }

    /// A merge replaces the colors of a bucket by their weighted mean, so a
    /// color that fills the bucket keeps its own value.
    #[test]
    fn merging_keeps_the_weighted_mean_of_a_bucket() {
        let white = pack(255, 255, 255);
        let near_white = pack(254, 254, 254);
        let hist: Histogram = [(white, 100_u64), (near_white, 1)].into_iter().collect();
        for bits in 1..=MAX_MERGE_BITS {
            let merged = merge_colors(&hist, bits);
            assert_eq!(
                merged,
                [(white, 101_u64)].into_iter().collect(),
                "{bits} bits do not keep white"
            );
        }
        assert_eq!(merge_colors(&hist, 0), hist, "0 bits merges");
    }

    /// `bound` brings a histogram over `MAX_MERGED` colors down to at most
    /// `MAX_MERGED`, without losing a count, and leaves the width it reached.
    #[test]
    fn bound_leaves_at_most_max_merged_colors() {
        // Each color holds `i` over 24 bits, so they are all distinct and the
        // histogram holds more than `MAX_MERGED` of them.
        let mut hist: Histogram = (0..=(MAX_MERGED + 512) as u32)
            .map(|i| {
                (
                    pack((i & 0xFF) as u8, ((i >> 8) & 0xFF) as u8, (i >> 16) as u8),
                    u64::from(i % 7) + 1,
                )
            })
            .collect();
        assert_eq!(hist.len(), MAX_MERGED + 513);
        let total: u64 = hist.values().sum();
        let mut bits = 0_u32;
        bound(&mut hist, &mut bits);
        assert!(hist.len() <= MAX_MERGED, "{} colors remain", hist.len());
        assert!(bits >= 1, "the width was not raised");
        assert_eq!(hist.values().sum::<u64>(), total, "counts were lost");
        // A histogram within the bound is left as it is.
        let mut small: Histogram = [(pack(1, 2, 3), 5_u64)].into_iter().collect();
        let mut small_bits = 4_u32;
        bound(&mut small, &mut small_bits);
        assert_eq!(small, [(pack(1, 2, 3), 5_u64)].into_iter().collect());
        assert_eq!(small_bits, 4);
    }

    /// Every tile of a small document keeps the whole share, so no color merges.
    #[test]
    fn a_small_document_keeps_every_color() {
        let tile: Vec<u8> = (0..256_u32)
            .flat_map(|i| {
                let [r, g, b] = unpack(pack(0, (i >> 8) as u8, i as u8));
                [r, g, b, 255]
            })
            .collect();
        let p = params(256, 0, 7, 128);
        let src = view(0, 16, 16, &tile[..16 * 16 * 4]);
        let bytes = QuantizeDither
            .reduce_tile(&ctx(), &p, &src, None)
            .expect("the tile reduces");
        let (opaque, _) = decode(&bytes).expect("the partial decodes");
        assert_eq!(opaque.len(), 16 * 16);
    }

    #[test]
    fn palette_ignores_partially_transparent_pixels() {
        let tile: Vec<u8> = [[220, 40, 30, 255], [30, 60, 220, 128]]
            .into_iter()
            .flat_map(|px| [px; 10])
            .flatten()
            .collect();
        let p = params(256, 0, 0, 128);
        let palette = palette_of(vec![reduce(&tile, 20, 1, None, &p)], &p);
        assert_eq!(palette, vec![[220, 40, 30]]);
        let (out, _) = strip(&tile, 20, 0, 1, &encode_palette(&palette), &p, None);
        let (pixels, _) = out.as_chunks::<4>();
        for &pixel in pixels {
            assert_eq!(pixel, [220, 40, 30, 255]);
        }
    }

    #[test]
    fn palette_falls_back_to_kept_pixels_without_opaque_ones() {
        let tile: Vec<u8> = [[200, 50, 50, 200], [50, 50, 200, 200]]
            .into_iter()
            .flat_map(|px| [px; 5])
            .flatten()
            .collect();
        let p = params(256, 0, 0, 128);
        let palette = palette_of(vec![reduce(&tile, 10, 1, None, &p)], &p);
        assert_eq!(palette.len(), 2);
        assert!(palette.contains(&[200, 50, 50]));
        assert!(palette.contains(&[50, 50, 200]));
    }

    #[test]
    fn plain_mapping_moves_at_the_reference_boundaries() {
        let palette = encode_palette(&[[36; 3], [98; 3], [161; 3], [225; 3]]);
        let (out, _) = strip(&gray_ramp(), 256, 0, 1, &palette, &params(4, 0, 0, 0), None);
        let level = |v: usize| out[v * 4];
        assert_eq!((level(67), level(68)), (36, 98));
        assert_eq!((level(129), level(130)), (98, 161));
        assert_eq!((level(193), level(194)), (161, 225));
    }

    #[test]
    fn strips_carry_the_error_across_their_boundary() {
        let (width, height) = (9_u32, 7_u32);
        let image: Vec<u8> = (0..width * height)
            .flat_map(|i| {
                let alpha = [0, 100, 128, 200, 255][(i % 5) as usize];
                [
                    (i * 37 % 256) as u8,
                    (i * 91 % 256) as u8,
                    (i * 17 % 256) as u8,
                    alpha,
                ]
            })
            .collect();
        let palette = encode_palette(&[
            [0, 0, 0],
            [255, 255, 255],
            [128, 64, 32],
            [200, 200, 40],
            [30, 120, 220],
        ]);
        let p = params(5, 1, 7, 128);
        let (whole, _) = strip(&image, width, 0, height, &palette, &p, None);
        let (top, carry) = strip(&image, width, 0, 4, &palette, &p, None);
        let (bottom, _) = strip(&image, width, 4, 3, &palette, &p, Some(carry.as_slice()));
        assert_eq!([top, bottom].concat(), whole);
    }

    #[test]
    fn error_stays_bounded_at_level_eight() {
        let tile: Vec<u8> = (0..400).flat_map(|_| [0_u8, 0, 0, 255]).collect();
        let palette = encode_palette(&[[36, 36, 36], [225, 225, 225]]);
        let p = params(256, 0, 8, 128);
        let (out, carry) = strip(&tile, 400, 0, 1, &palette, &p, None);
        let (pixels, _) = out.as_chunks::<4>();
        for &pixel in pixels {
            assert_eq!(pixel, [36, 36, 36, 255]);
        }
        let errors = read_carry(&carry);
        assert_eq!(errors.len(), 400 * 3);
        for &e in &errors {
            assert!(e.is_finite(), "the carried error is not finite");
            assert!(e.abs() <= 300.0, "the carried error exceeds ±300");
        }
    }
}
