//! Pins the undo history and the Clone Stamp before architecture plan items
//! 3.1 and 3.4 change how history is stored and where cloning samples from.
//!
//! Random edit sequences check that every history position restores exactly the
//! document seen there, whatever the history stores.

use super::{
    super::{
        clipboard::Image,
        editor::StrokeSpec,
        geometry::{Affine, Orthogonal, Resampling},
        selection::{Selection, Shape},
        tolerance::{AlphaMatchMode, FillPattern},
    },
    *,
};

const SIZE: (u32, u32) = (83, 61);

/// 64-bit FNV-1a.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Hash(u64);

impl Hash {
    const EMPTY: Self = Self(0xcbf2_9ce4_8422_2325);

    fn bytes(&mut self, bytes: impl IntoIterator<Item = u8>) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
}

/// A deterministic generator.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(limit.max(1))) as u32
    }

    fn point(&mut self, size: (u32, u32)) -> (u32, u32) {
        (self.below(size.0), self.below(size.1))
    }

    fn color(&mut self) -> Pixel {
        let alpha = [0, 90, 255, 255][self.below(4) as usize];
        Pixel([
            self.below(256) as u8,
            self.below(256) as u8,
            self.below(256) as u8,
            alpha,
        ])
    }
}

/// Everything undo must restore: the layers and the selection.
fn state(editor: &Editor) -> Hash {
    let mut hash = Hash::EMPTY;
    let size = editor.document.dimensions();
    hash.bytes([size.0 as u8, size.1 as u8]);
    for layer in 0..editor.document.layer_count() {
        let data = editor.document.clone_layer_data(layer).expect("layer");
        hash.bytes(data.name.bytes());
        hash.bytes([u8::from(data.visible), data.opacity, data.blend.pdn_id()]);
        hash.bytes(data.pixels.iter().flat_map(|pixel| pixel.0));
    }
    match &editor.selection {
        None => hash.bytes([0]),
        Some(selection) => hash.bytes(
            (0..size.1)
                .flat_map(|y| (0..size.0).map(move |x| (x, y)))
                .map(|point| selection.coverage_u8(point)),
        ),
    }
    hash
}

/// A Clone Stamp stroke that copies the active layer as it is when it starts.
fn clone_spec(offset: (i64, i64), blend: StrokeBlend, hardness: u8, spacing: u8) -> StrokeSpec {
    StrokeSpec::Clone {
        offset,
        blend,
        hardness,
        spacing,
    }
}

fn stroke(editor: &mut Editor, random: &mut Random, spec: StrokeSpec) {
    let size = editor.document.dimensions();
    let width = 1 + random.below(17);
    let aa_mode = AaMode::ALL[random.below(2) as usize];
    editor.begin_stroke_with(spec, width, aa_mode);
    let points = if random.below(4) == 0 {
        1
    } else {
        2 + random.below(5)
    };
    for _ in 0..points {
        editor.draw_to(Some(random.point(size)));
    }
    editor.finish_stroke();
}

fn random_selection(editor: &Editor, random: &mut Random) -> io::Result<Selection> {
    let size = editor.document.dimensions();
    let (a, b) = (random.point(size), random.point(size));
    let min = (a.0.min(b.0), a.1.min(b.1));
    let max = (a.0.max(b.0), a.1.max(b.1));
    let aa_mode = AaMode::ALL[random.below(2) as usize];
    let mut selection = match random.below(3) {
        0 => Selection::new_with_aa(Shape::Rectangle, min, max, aa_mode),
        1 => Selection::new_with_aa(Shape::Ellipse, min, max, aa_mode),
        _ => Selection::lasso_with_aa(size, &[a, b, random.point(size)], aa_mode)?,
    };
    selection.inverted = random.below(5) == 0;
    Ok(selection)
}

/// One random edit. Returns its name, for failure messages.
fn edit(editor: &mut Editor, random: &mut Random) -> io::Result<&'static str> {
    let size = editor.document.dimensions();
    let layers = editor.document.layer_count();
    editor.selected = random.below(layers as u32) as usize;
    let blend = StrokeBlend::ALL[random.below(2) as usize];
    let pattern = FillPattern::ALL[random.below(8) as usize];
    Ok(match random.below(18) {
        0 | 1 => {
            let eraser = random.below(4) == 0;
            let spec = StrokeSpec::Paint {
                primary: random.color(),
                secondary: random.color(),
                pattern,
                blend,
                hardness: [100, 60][random.below(2) as usize],
                spacing: [15, 45][random.below(2) as usize],
                is_eraser: eraser,
            };
            stroke(editor, random, spec);
            "paint"
        }
        2 => {
            let seen = editor.sample_pixel(random.point(size), false);
            let spec = StrokeSpec::Recolor {
                target: seen,
                replacement: random.color(),
                tolerance_pct: random.below(60) as u8,
                alpha_mode: AlphaMatchMode::ALL[random.below(2) as usize],
                hardness: 100,
                spacing: 15,
            };
            stroke(editor, random, spec);
            "recolor"
        }
        3 => {
            let offset = (
                i64::from(random.below(13)) - 6,
                i64::from(random.below(13)) - 6,
            );
            let spec = clone_spec(offset, blend, 80, 15);
            stroke(editor, random, spec);
            "clone"
        }
        4 | 5 => {
            editor.bucket_fill(
                random.point(size),
                random.color(),
                random.color(),
                pattern,
                blend,
                random.below(50) as u8,
                AlphaMatchMode::ALL[random.below(2) as usize],
                random.below(2) == 0,
                random.below(3) == 0,
                AaMode::ALL[random.below(2) as usize],
            )?;
            "bucket"
        }
        6 | 7 => {
            // A preview that changes a few or all pixels of a rectangle.
            let mut pixels = editor
                .document
                .layer_pixels(editor.selected)
                .expect("layer")
                .to_vec();
            let (a, b) = (random.point(size), random.point(size));
            let step = [1, 1, 3, 9][random.below(4) as usize];
            let color = random.color();
            for y in a.1.min(b.1)..=a.1.max(b.1) {
                for x in a.0.min(b.0)..=a.0.max(b.0) {
                    if (x + y * 7) % step == 0 {
                        pixels[(y * size.0 + x) as usize] = color;
                    }
                }
            }
            editor.commit_layer_preview(pixels, "gradient")?;
            "preview"
        }
        8 => {
            editor.fill_selection(random.color(), "fill-selection")?;
            "fill selection"
        }
        9 => {
            if random.below(3) == 0 {
                editor.set_selection(None, "deselect");
            } else {
                let selection = random_selection(editor, random)?;
                editor.set_selection(Some(selection), "selection");
            }
            "select"
        }
        10 => {
            let transform = Affine {
                center: (f64::from(size.0) * 0.5, f64::from(size.1) * 0.5),
                shift: (
                    f64::from(random.below(21)) - 10.0,
                    f64::from(random.below(21)) - 10.0,
                ),
                scale: (0.5 + f64::from(random.below(4)) * 0.4, 1.0),
                degrees: f64::from(random.below(8)) * 22.5,
            };
            let method = Resampling::ALL[random.below(3) as usize];
            let use_selection = editor.selection.is_some() && random.below(2) == 0;
            editor.apply_transform(transform, method, use_selection, random.below(4) == 0)?;
            "transform"
        }
        11 => {
            let floating = Image {
                size: (7, 5),
                origin: random.point(size),
                pixels: (0..35).map(|_| random.color()).collect(),
            };
            let mut transform = Affine::centered(size);
            transform.shift = (f64::from(random.below(9)) - 4.0, 2.0);
            editor.commit_floating(&floating, transform, Resampling::Bilinear)?;
            "floating"
        }
        12 => {
            if random.below(2) == 0 {
                editor.cut_image()?;
                "cut"
            } else {
                let operations = [Orthogonal::FlipX, Orthogonal::FlipY, Orthogonal::HalfTurn];
                editor.orthogonal_layer(operations[random.below(3) as usize])?;
                "flip"
            }
        }
        13 if layers < 4 => {
            if random.below(2) == 0 {
                editor.add_layer()?;
            } else {
                editor.duplicate_layer(editor.selected)?;
            }
            "add layer"
        }
        14 if layers > 1 => {
            if random.below(2) == 0 {
                editor.delete_layer(editor.selected)?;
                "delete layer"
            } else {
                editor.merge_layer_down(1 + random.below(layers as u32 - 1) as usize)?;
                "merge"
            }
        }
        15 if layers > 1 => {
            let to = random.below(layers as u32) as usize;
            editor.move_layer(editor.selected, to, "move-layer")?;
            "move layer"
        }
        16 => {
            let before = editor
                .document
                .layer_properties(editor.selected)
                .expect("layer");
            editor.set_properties(
                editor.selected,
                LayerProps {
                    visible: true,
                    opacity: random.below(256) as u8,
                },
            )?;
            editor.record_properties(editor.selected, before);
            "properties"
        }
        _ => {
            editor.invert_selection();
            "invert selection"
        }
    })
}

#[test]
fn random_edit_sequences_undo_and_redo_exactly() -> io::Result<()> {
    let mut trace = Hash::EMPTY;
    // One line per step, printed if the result changes, to find where two
    // runs first differ.
    let mut steps = Vec::new();
    for seed in 1..=60_u64 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut editor = Editor::new(Document::new(SIZE.0, SIZE.1)?);
        // The state at each history position.
        let mut states = vec![state(&editor)];
        for step in 0..70 {
            let position = editor.undo_len();
            if random.below(7) == 0 {
                let target = random.below(states.len() as u32) as usize;
                editor.jump_to_state(target)?;
                assert_eq!(editor.undo_len(), target);
                assert_eq!(state(&editor), states[target], "seed {seed} jump {step}");
                trace.bytes(states[target].0.to_le_bytes());
                continue;
            }
            let name = edit(&mut editor, &mut random)?;
            let now = state(&editor);
            steps.push(format!("{seed} {step} {name} {:016x}", now.0));
            if editor.undo_len() == position {
                assert_eq!(
                    now, states[position],
                    "seed {seed} {step}: {name} unrecorded"
                );
            } else {
                assert_eq!(editor.undo_len(), position + 1, "{name}");
                states.truncate(position + 1);
                states.push(now);
            }
            trace.bytes(now.0.to_le_bytes());
            trace.bytes([editor.selected as u8, editor.undo_len() as u8]);
        }
        while editor.undo()? {
            let position = editor.undo_len();
            assert_eq!(
                state(&editor),
                states[position],
                "seed {seed} undo {position}"
            );
            trace.bytes([editor.selected as u8]);
        }
        while editor.redo()? {
            let position = editor.undo_len();
            assert_eq!(
                state(&editor),
                states[position],
                "seed {seed} redo {position}"
            );
            trace.bytes([editor.selected as u8]);
        }
        assert_eq!(editor.undo_len() + 1, states.len(), "seed {seed}");
    }
    // Updated for apply_u8 transparent pixel semantics, empty cut no-op skip, feather, transformed_mask AA, and Overwrite weight denominator.
    if trace.0 != 0xd721_77dd_7c2d_b938 {
        println!("{}", steps.join("\n"));
    }
    assert_eq!(
        trace.0, 0xd721_77dd_7c2d_b938,
        "behavior changed; actual: {:#018x}",
        trace.0
    );
    Ok(())
}

#[test]
fn clone_stamp_results_are_identical() -> io::Result<()> {
    let mut hash = Hash::EMPTY;
    let selection = Selection::new_with_aa(Shape::Ellipse, (5, 3), (70, 50), AaMode::Ssaa4x4);
    for aa_mode in AaMode::ALL {
        // Offsets from the destination to the source, most of them overlapping
        // the stroke itself.
        for offset in [
            (0, 0),
            (1, 0),
            (-1, -1),
            (4, 3),
            (-9, 2),
            (30, -20),
            (200, 0),
        ] {
            for (hardness, spacing) in [(100, 15), (100, 60), (40, 15)] {
                for blend in StrokeBlend::ALL {
                    for selected in [false, true] {
                        let mut editor = Editor::new(Document::new(SIZE.0, SIZE.1)?);
                        let pixels: Vec<Pixel> = (0..SIZE.0 * SIZE.1)
                            .map(|i| {
                                Pixel(i.wrapping_mul(2_654_435_761).rotate_left(5).to_le_bytes())
                            })
                            .collect();
                        editor.document.swap_layer_pixels(0, &mut pixels.into())?;
                        editor.selection = selected.then(|| selection.clone());
                        let spec = clone_spec(offset, blend, hardness, spacing);
                        editor.begin_stroke_with(spec, 13, aa_mode);
                        // The path crosses itself and revisits its sources.
                        for point in [(10, 10), (60, 40), (60, 10), (12, 42), (40, 25), (41, 25)] {
                            editor.draw_to(Some(point));
                        }
                        editor.finish_stroke();
                        hash.bytes(state(&editor).0.to_le_bytes());
                        if editor.undo()? {
                            hash.bytes(state(&editor).0.to_le_bytes());
                        }
                    }
                }
            }
        }
    }
    // Updated for soft_radial_coverage center symmetry and Overwrite weight denominator.
    assert_eq!(
        hash.0, 0x5ef2_efed_4c1f_3354,
        "behavior changed; actual: {:#018x}",
        hash.0
    );
    Ok(())
}
