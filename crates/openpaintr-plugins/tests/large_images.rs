//! Effects that read far from each pixel, or keep data for every tile, on
//! photographs of 12 megapixels: they must stay within the host's limits
//! instead of stopping with an error.

mod kernel;
mod reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{ParamBag, ParamValue, apply},
    selection::{Selection, Shape},
};

const SIZE: (u32, u32) = (4000, 3000);

/// An opaque image where almost every pixel has its own color.
fn noise() -> Vec<Pixel> {
    (0..u64::from(SIZE.0) * u64::from(SIZE.1))
        .map(|i| {
            let mut x = i.wrapping_add(0x9e37_79b9_7f4a_7c15);
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^= x >> 31;
            let [r, g, b, ..] = x.to_le_bytes();
            Pixel([r, g, b, 255])
        })
        .collect()
}

fn run(
    package: &str,
    values: &[(&str, ParamValue)],
    selection: Option<&Selection>,
) -> io::Result<()> {
    let loaded = kernel::load(package)?;
    let mut bag = ParamBag::new();
    for (key, value) in values {
        bag.set((*key).to_owned(), value.clone());
    }
    let input = noise();
    let output = apply(
        loaded.op.as_ref(),
        kernel::context(SIZE, selection),
        &bag,
        &input,
        selection,
        &CancelToken::new(),
    )
    .map_err(|error| io::Error::other(format!("{package} {values:?}: {error}")))?;
    assert_eq!(output.len(), input.len());
    assert!(output != input, "{package} changed nothing");
    Ok(())
}

/// A few pixels far from the center, where the paths are longest.
fn corner() -> Selection {
    Selection::new(Shape::Rectangle, (3900, 2900), (3964, 2932))
}

#[test]
fn radial_blur_renders_a_12_megapixel_image_at_every_angle() -> io::Result<()> {
    for angle in [120.0, 180.0, 360.0] {
        run(
            "radial-blur",
            &[("angle", ParamValue::Float(angle))],
            Some(&corner()),
        )?;
    }
    Ok(())
}

#[test]
fn zoom_blur_renders_a_12_megapixel_image_from_a_far_center() -> io::Result<()> {
    for distance in [0.25, 4.0] {
        run(
            "zoom-blur",
            &[
                ("distance", ParamValue::Float(distance)),
                ("center_x", ParamValue::Float(-1.0)),
                ("center_y", ParamValue::Float(-1.0)),
            ],
            Some(&corner()),
        )?;
    }
    Ok(())
}

#[test]
fn quantize_dither_reduces_a_12_megapixel_image_of_distinct_colors() -> io::Result<()> {
    run("quantize-dither", &[("colors", ParamValue::Int(8))], None)
}

/// Runs Quantize / Dither without dithering on a square image of `side` pixels.
fn quantize(
    side: u32,
    algorithm: u32,
    colors: i32,
    color: impl Fn(u32, u32) -> [u8; 3],
) -> io::Result<(Vec<Pixel>, Vec<Pixel>)> {
    let loaded = kernel::load("quantize-dither")?;
    let mut bag = ParamBag::new();
    for (key, value) in [
        ("algorithm", ParamValue::Choice(algorithm)),
        ("colors", ParamValue::Int(colors)),
        ("dithering_level", ParamValue::Int(0)),
    ] {
        bag.set(key.to_owned(), value);
    }
    let input: Vec<Pixel> = (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .map(|(x, y)| {
            let [r, g, b] = color(x, y);
            Pixel([r, g, b, 255])
        })
        .collect();
    let output = apply(
        loaded.op.as_ref(),
        kernel::context((side, side), None),
        &bag,
        &input,
        None,
        &CancelToken::new(),
    )?;
    Ok((input, output))
}

/// Every one of the 16.7 million colors, once: 65,536 in each tile.
#[test]
fn quantize_dither_holds_every_color_in_memory() -> io::Result<()> {
    for algorithm in [0, 1] {
        let (_, output) = quantize(4096, algorithm, 8, |x, y| {
            [x as u8, y as u8, ((y / 256) * 16 + x / 256) as u8]
        })
        .map_err(|error| io::Error::other(format!("algorithm {algorithm}: {error}")))?;
        let mut used: Vec<Pixel> = output;
        used.sort_unstable_by_key(|pixel| pixel.0);
        used.dedup();
        assert!((2..=8).contains(&used.len()), "{} colors", used.len());
    }
    Ok(())
}

/// Merging similar colors must not shift a color that fills half the image.
#[test]
fn quantize_dither_keeps_white_on_a_large_detailed_image() -> io::Result<()> {
    let (input, output) = quantize(4096, 0, 16, |x, y| {
        if (x + y) % 2 == 0 {
            return [255; 3];
        }
        let mut h = u64::from(y * 4096 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h = (h ^ (h >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h ^= h >> 32;
        let [r, g, b, ..] = h.to_le_bytes();
        [r / 2, g / 2, b / 2]
    })?;
    for (before, after) in input.iter().zip(&output) {
        if before.0 == [255; 4] {
            assert_eq!(after.0, [255; 4]);
        }
    }
    Ok(())
}
