//! The built-in color conversions against LittleCMS.
//!
//! `scripts/make_profile_references.py` converts a grid of colors between every
//! pair of the four built-in spaces with LittleCMS (through Pillow) and writes
//! the results to `tests/fixtures/profiles`. The conversions of OpenPaintR must
//! stay within two levels of them (Color and metadata, acceptance criteria).
//!
//! The fixture holds the profiles themselves, so that LittleCMS reads the same
//! bytes. `write_built_in_profiles` rewrites them and is run by hand.

use std::{fs, io, path::PathBuf};

use openpaintr_core::{BuiltinProfile, Pixel, ProfileTransform};

/// The colors of the grid, per channel: 17 levels from 0 to 255.
const STEPS: usize = 17;

const NAMES: [(BuiltinProfile, &str); 4] = [
    (BuiltinProfile::Srgb, "srgb"),
    (BuiltinProfile::AdobeRgb, "adobe-rgb"),
    (BuiltinProfile::DisplayP3, "display-p3"),
    (BuiltinProfile::ProPhotoRgb, "prophoto-rgb"),
];

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/profiles")
}

fn grid() -> Vec<Pixel> {
    let level = |step: usize| (step as f64 * 255.0 / (STEPS - 1) as f64).round() as u8;
    (0..STEPS * STEPS * STEPS)
        .map(|i| {
            Pixel([
                level(i / (STEPS * STEPS)),
                level(i / STEPS % STEPS),
                level(i % STEPS),
                255,
            ])
        })
        .collect()
}

#[test]
#[ignore = "rewrites the fixture; run by hand before the script"]
fn write_built_in_profiles() -> io::Result<()> {
    fs::create_dir_all(folder())?;
    for (profile, name) in NAMES {
        fs::write(folder().join(format!("{name}.icc")), profile.bytes())?;
    }
    Ok(())
}

#[test]
fn the_fixture_holds_the_built_in_profiles() -> io::Result<()> {
    for (profile, name) in NAMES {
        let stored = fs::read(folder().join(format!("{name}.icc")))?;
        assert_eq!(
            stored,
            profile.bytes(),
            "{name}: rerun write_built_in_profiles"
        );
    }
    Ok(())
}

#[test]
fn conversions_among_the_built_in_spaces_match_littlecms_within_two_levels() -> io::Result<()> {
    let reference = fs::read(folder().join("littlecms.rgb"))?;
    let grid = grid();
    let mut offset = 0;
    let mut worst = 0;
    for (from, from_name) in NAMES {
        for (to, to_name) in NAMES {
            if from == to {
                continue;
            }
            let transform = ProfileTransform::new(from.bytes(), to.bytes(), false)?;
            let mut pixels = grid.clone();
            transform.apply(&mut pixels, STEPS);
            for (index, pixel) in pixels.iter().enumerate() {
                let expected = &reference[offset + index * 3..offset + index * 3 + 3];
                for channel in 0..3 {
                    let difference = pixel.0[channel].abs_diff(expected[channel]);
                    worst = worst.max(difference);
                    assert!(
                        difference <= 2,
                        "{from_name} to {to_name}, {:?}: {pixel:?} against {expected:?}",
                        grid[index]
                    );
                }
            }
            offset += grid.len() * 3;
        }
    }
    assert_eq!(
        offset,
        reference.len(),
        "the reference holds 12 conversions"
    );
    eprintln!("the largest difference from LittleCMS: {worst} levels");
    Ok(())
}
