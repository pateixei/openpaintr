//! Pins results on images large enough to be split among threads before
//! architecture plan item 4.4 does so. Run it with different
//! `RAYON_NUM_THREADS` values to compare thread counts.

use super::{
    super::{
        geometry::{Affine, Resampling},
        gradient_tool::{GradientChannelMode, GradientParams, GradientSession, GradientShape},
        selection::{Combine, Selection},
        tolerance::{AlphaMatchMode, FillPattern},
    },
    *,
};

const SIZE: (u32, u32) = (601, 433);

/// 64-bit FNV-1a.
struct Hash(u64);

impl Hash {
    fn bytes(&mut self, bytes: impl IntoIterator<Item = u8>) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn pixels(&mut self, pixels: &[Pixel]) {
        self.bytes(pixels.iter().flat_map(|pixel| pixel.0));
    }

    fn selection(&mut self, selection: &Selection) {
        self.bytes(
            (0..SIZE.1)
                .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
                .map(|point| selection.coverage_u8(point)),
        );
    }
}

/// Blocks of a few similar colors over noise.
fn pixels(seed: u32) -> Vec<Pixel> {
    (0..SIZE.0 * SIZE.1)
        .map(|i| {
            let (x, y) = (i % SIZE.0, i / SIZE.0);
            let block = (x / 97 + y / 61 * 3 + seed) % 5;
            if block < 3 {
                Pixel([40 + block as u8 * 3, 90, (x % 7) as u8, 255])
            } else {
                Pixel(
                    (i.wrapping_add(seed * 7919))
                        .wrapping_mul(2_654_435_761)
                        .rotate_left(seed + 3)
                        .to_le_bytes(),
                )
            }
        })
        .collect()
}

#[test]
fn large_images_give_identical_results() -> io::Result<()> {
    let mut hash = Hash(0xcbf2_9ce4_8422_2325);
    let mut editor = Editor::new(Document::new(SIZE.0, SIZE.1)?);
    for layer in 0..5_u8 {
        if layer > 0 {
            editor.document.add_layer("Layer")?;
        }
        let content = pixels(u32::from(layer));
        editor
            .document
            .swap_layer_pixels(usize::from(layer), &mut content.into())?;
        editor.document.set_layer_blend_mode(
            usize::from(layer),
            BlendMode::ALL[usize::from((layer * 5) % 14)],
        )?;
        editor.document.set_layer_properties(
            usize::from(layer),
            LayerProps {
                visible: true,
                opacity: 255 - layer * 30,
            },
        )?;
    }
    editor.selected = 2;

    // Composites, whole and partial, with and without an override.
    hash.pixels(&editor.document.composite()?);
    hash.pixels(&editor.document.composite_rect((13, 7), (590, 401))?);
    let mut cache = openpaintr_core::CompositeCache::default();
    let replacement = pixels(11);
    hash.pixels(&editor.document.composite_with_override(
        (0, 0),
        (SIZE.0 - 1, SIZE.1 - 1),
        2,
        &replacement,
        &mut cache,
    )?);
    let (width, height, thumbnail) = editor.document.composite_thumbnail(256)?;
    hash.bytes([width as u8, height as u8]);
    hash.pixels(&thumbnail);

    let outline = Selection::lasso_with_aa(
        SIZE,
        &[(20, 30), (560, 80), (300, 400), (250, 120), (40, 380)],
        AaMode::Ssaa4x4,
    )?;
    for percent in [3, 25, 100] {
        for aa_mode in AaMode::ALL {
            let feathered = outline.clone().feather_with_aa(SIZE, percent, aa_mode)?;
            hash.selection(&feathered);
        }
    }
    let feathered = outline.feather_with_aa(SIZE, 10, AaMode::Analytical)?;

    for selected in [false, true] {
        editor.selection = selected.then(|| feathered.clone());
        let mut transform = Affine::centered(SIZE);
        transform.shift = (23.5, -17.0);
        transform.scale = (1.3, 0.8);
        transform.degrees = 33.0;
        for method in Resampling::ALL {
            hash.pixels(&editor.transform_pixels(transform, method, selected, false)?);
        }
        for shape in [
            GradientShape::Linear,
            GradientShape::Conical,
            GradientShape::Radial,
        ] {
            for channel_mode in [
                GradientChannelMode::Colors,
                GradientChannelMode::Transparency,
            ] {
                let gradient = GradientSession::new(
                    vec2(50.0, 60.0),
                    vec2(420.0, 300.0),
                    Pixel([200, 40, 40, 220]),
                    Pixel([40, 40, 200, 50]),
                    false,
                    GradientParams {
                        shape,
                        channel_mode,
                        dither: true,
                        ..GradientParams::default()
                    },
                );
                let source = editor.document.layer_pixels(2).expect("layer");
                hash.pixels(&gradient.render_preview(source, SIZE, editor.selection.as_ref()));
            }
        }
        for contiguous in [false, true] {
            for composite in [false, true] {
                editor.bucket_fill(
                    (100, 100),
                    Pixel([250, 200, 0, 180]),
                    Pixel([0, 0, 0, 255]),
                    FillPattern::ALL[3],
                    StrokeBlend::Normal,
                    12,
                    AlphaMatchMode::Premultiplied,
                    contiguous,
                    composite,
                    AaMode::Ssaa4x4,
                )?;
                hash.pixels(editor.document.layer_pixels(2).expect("layer"));
                editor.undo()?;
            }
            let source = editor.sample_buffer(false)?;
            let wand = Selection::wand(
                SIZE,
                (100, 100),
                8,
                AlphaMatchMode::Straight,
                contiguous,
                |(x, y)| source[(y * SIZE.0 + x) as usize],
            )?;
            hash.selection(&wand);
            let combined = wand.combine(Some(&feathered), SIZE, Combine::ALL[2])?;
            hash.selection(&combined);
        }
    }
    // Updated for feather edge preservation and canvas-space gradient Bayer dithering under SSAA.
    assert_eq!(
        hash.0, 0xed41_a00a_82bd_4208,
        "behavior changed; actual: {:#018x}",
        hash.0
    );
    Ok(())
}
