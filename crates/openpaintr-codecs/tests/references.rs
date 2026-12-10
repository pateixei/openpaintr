//! Every readable format opens its reference images with the expected pixels.
//! The images come from another implementation; see
//! `scripts/make_image_fixtures.py`.

use std::{
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
};

use openpaintr_codecs::{CancelToken, Job, Registry};

/// How far a channel may be from the expected value, for lossy formats.
fn tolerance(name: &str) -> u8 {
    match name {
        // Decoders of JPEG may round differently.
        _ if name.ends_with(".jpg") || name == "rgb-jpeg.tif" => 2,
        // Decoders of block compression round its interpolated colors
        // differently; Paint.NET's own files match exactly.
        _ if name.starts_with("dxt") && name.ends_with(".dds") => 1,
        // Paint.NET's and JFLib's JPEG XL decoders round differently.
        _ if name.ends_with(".jxl") => 1,
        // Palettes and deep samples are reduced to 8 bits.
        "palette.tif" | "gray16.tif" => 1,
        _ => 0,
    }
}

/// Formats whose references are elsewhere: PDN files from Paint.NET are checked
/// by the core's compatibility tests.
const COVERED_ELSEWHERE: &[&str] = &["openpaintr.pdn"];

fn fixtures(extension: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/images")
        .join(extension)
}

#[test]
fn reference_images_open_with_their_pixels() -> io::Result<()> {
    let registry = Registry::builtin();
    for codec in registry.readable() {
        let format = codec.format();
        if COVERED_ELSEWHERE.contains(&format.id) {
            continue;
        }
        let folder = fixtures(format.extensions[0]);
        let mut images: Vec<_> = fs::read_dir(&folder)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<_>>()?;
        images.retain(|path| path.extension().is_some_and(|ext| ext != "rgba"));
        images.sort();
        assert!(!images.is_empty(), "{} has no reference image", format.id);
        for path in images {
            let name = path
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned();
            let expected = fs::read(folder.join(format!("{name}.rgba")))?;
            let side = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| expected[at + i]));
            let cancel = CancelToken::new();
            let extension = path.extension().and_then(|ext| ext.to_str());
            let (found, decoded) = registry
                .decode(
                    &mut Cursor::new(fs::read(&path)?),
                    extension,
                    &Job::new(&cancel),
                )
                .map_err(|error| io::Error::new(error.kind(), format!("{name}: {error}")))?;
            assert_eq!(found.format().id, format.id, "{name}");
            let document = decoded.document;
            assert_eq!(document.dimensions(), (side(0), side(4)), "{name}");
            let pixels = document.composite()?;
            let limit = tolerance(&name);
            for (index, (pixel, wanted)) in pixels
                .iter()
                .zip(expected[8..].as_chunks::<4>().0)
                .enumerate()
            {
                // The color of a transparent pixel is not seen.
                let close = (pixel.0[3] == 0 && wanted[3] == 0)
                    || pixel
                        .0
                        .iter()
                        .zip(wanted)
                        .all(|(&a, &b)| a.abs_diff(b) <= limit);
                assert!(close, "{name} pixel {index}: {:?} != {wanted:?}", pixel.0);
            }
        }
    }
    Ok(())
}
