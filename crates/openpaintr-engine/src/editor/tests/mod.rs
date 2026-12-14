use std::io;

use openpaintr_core::{BlendMode, Document, LayerData, LayerProps, Pixel};

use super::{Editor, Storage};
use crate::{
    floating::Image,
    geometry::{Affine, Resampling},
    render_settings::AaMode,
    selection::{Point, Selection, Shape},
    tolerance::{AlphaMatchMode, FillPattern, StrokeBlend},
};

fn fill_exact(editor: &mut Editor, seed: Point, color: Pixel) -> io::Result<bool> {
    fill_exact_with_aa(editor, seed, color, AaMode::default())
}

fn fill_exact_with_aa(
    editor: &mut Editor,
    seed: Point,
    color: Pixel,
    aa_mode: AaMode,
) -> io::Result<bool> {
    editor.bucket_fill(
        seed,
        color,
        Pixel::default(),
        FillPattern::Solid,
        StrokeBlend::Overwrite,
        0,
        AlphaMatchMode::Premultiplied,
        true,
        false,
        aa_mode,
    )
}

fn assert_pixels_within(actual: &[Pixel], expected: &[Pixel], width: usize, tol: u8, label: &str) {
    for (i, (&actual, &expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            actual
                .0
                .iter()
                .zip(expected.0)
                .all(|(&a, b)| a.abs_diff(b) <= tol),
            "{label} pixel {},{}: actual {actual:?} vs expected {expected:?}",
            i % width,
            i / width
        );
    }
}

fn assert_pdn_roundtrip_layer0(doc: &Document, expected: &[Pixel]) -> io::Result<()> {
    let mut bytes = Vec::new();
    doc.write_pdn(&mut bytes)?;
    assert_eq!(
        Document::read_pdn(bytes.as_slice())?
            .layer_pixels(0)
            .unwrap(),
        expected
    );
    Ok(())
}

/// Pins the undo contents of a merge, whose blending architecture plan
/// item 2.1 rewrites.
/// Memory a mask needs, from its coverage alone: a 64 x 64 tile for every
/// block that is neither empty nor full.
fn mixed_tile_bytes(selection: &Selection, size: Point) -> usize {
    let mut tiles = 0;
    for top in (0..size.1).step_by(64) {
        for left in (0..size.0).step_by(64) {
            let (mut empty, mut full) = (true, true);
            for y in top..(top + 64).min(size.1) {
                for x in left..(left + 64).min(size.0) {
                    let coverage = selection.coverage_u8((x, y));
                    empty &= coverage == 0;
                    full &= coverage == 255;
                }
            }
            tiles += usize::from(!empty && !full);
        }
    }
    tiles * 4096
}

#[test]
fn history_accounts_for_selection_masks() -> io::Result<()> {
    let size = (2048, 1536);
    let mut editor = Editor::new(Document::new(size.0, size.1)?);
    let mut expected = 0;
    for step in 0..8_u32 {
        let selection = Selection::lasso_with_aa(
            size,
            &[
                (step * 40, 20),
                (2000, 100 + step * 90),
                (1500 - step * 100, 1500),
                (50, 900),
            ],
            AaMode::Ssaa4x4,
        )?
        .feather_with_aa(size, (step * 7) as u8, AaMode::Ssaa4x4)?;
        expected += mixed_tile_bytes(&selection, size);
        editor.set_selection(Some(selection), "selection");
    }
    // Entries that keep the selection add nothing.
    editor.add_layer()?;
    editor.set_selection(None, "deselect");
    let layer = (size.0 * size.1) as usize * 4;
    let reported = editor.undo_bytes();
    assert!(reported > expected / 2 && expected > 1_000_000);
    // The added layer's entry holds no pixels while it is applied.
    assert!(
        reported.abs_diff(expected) * 10 <= expected,
        "reported {reported}, measured {expected}, layer {layer}"
    );
    Ok(())
}

#[test]
fn history_stores_only_what_a_change_needs() -> io::Result<()> {
    let size = (2560_u32, 1440_u32);
    let mut editor = Editor::new(Document::new(size.0, size.1)?);
    let blank = editor.document.layer_pixels(0).expect("layer").to_vec();

    // A change to every pixel keeps one copy of the layer.
    let gradient: Vec<Pixel> = (0..size.0 * size.1)
        .map(|i| Pixel([(i % 251) as u8, (i / size.0) as u8, 90, 255]))
        .collect();
    editor.commit_layer_preview(gradient.clone(), "gradient")?;
    assert!(editor.last_undo_entry_bytes().expect("entry") <= 14_800_000);
    assert!(editor.undo()?);
    assert_eq!(editor.document.layer_pixels(0).expect("layer"), blank);
    assert!(editor.redo()?);
    assert_eq!(editor.document.layer_pixels(0).expect("layer"), gradient);

    // A bucket fill of a small square keeps only the square.
    let mut editor = Editor::new(Document::new(size.0, size.1)?);
    let black = Pixel([0, 0, 0, 255]);
    for y in 700..720 {
        for x in 1200..1220 {
            editor.document.set_pixel(0, x, y, black)?;
        }
    }
    let before = editor.document.layer_pixels(0).expect("layer").to_vec();
    assert!(fill_exact(
        &mut editor,
        (1210, 710),
        Pixel([200, 0, 0, 255])
    )?);
    assert!(editor.last_undo_entry_bytes().expect("entry") <= 4096);
    let after = editor.document.layer_pixels(0).expect("layer").to_vec();
    assert_ne!(after, before);
    assert!(editor.undo()?);
    assert_eq!(editor.document.layer_pixels(0).expect("layer"), before);
    assert!(editor.redo()?);
    assert_eq!(editor.document.layer_pixels(0).expect("layer"), after);

    // A sparse change keeps its pixels, not the area around them.
    let mut sparse = after.clone();
    for index in [0, sparse.len() - 1] {
        sparse[index] = black;
    }
    editor.commit_layer_preview(sparse, "gradient")?;
    assert!(editor.last_undo_entry_bytes().expect("entry") <= 128);
    Ok(())
}

#[test]
fn storage_follows_the_density_and_size_of_a_change() {
    let canvas = (100, 100);
    let rect = ((10, 10), (29, 29));
    // A quarter of the box is the threshold between sparse and dense.
    assert_eq!(Storage::for_change(99, rect, canvas), Storage::Sparse);
    assert_eq!(Storage::for_change(100, rect, canvas), Storage::Rect);
    let most = ((0, 0), (99, 89));
    assert_eq!(Storage::for_change(9000, most, canvas), Storage::Layer);
    let less = ((0, 0), (99, 88));
    assert_eq!(Storage::for_change(8900, less, canvas), Storage::Rect);
    assert_eq!(Storage::for_change(10, most, canvas), Storage::Sparse);
}

#[test]
fn merge_undo_and_redo_restore_both_layers_byte_for_byte() -> io::Result<()> {
    for (visible, opacity) in [(true, 255), (true, 101), (false, 77)] {
        let mut editor = Editor::new(Document::new(19, 11)?);
        editor.add_layer()?;
        for (layer, step) in [(0, 37_u32), (1, 91)] {
            let pixels: Vec<Pixel> = (0..19 * 11_u32)
                .map(|i| Pixel((i * step).wrapping_mul(2_654_435_761).to_le_bytes()))
                .collect();
            editor
                .document
                .swap_layer_pixels(layer, &mut pixels.into())?;
        }
        editor
            .document
            .set_layer_properties(0, LayerProps { visible, opacity })?;
        editor.document.set_layer_blend_mode(1, BlendMode::ALL[7])?;
        editor.document.set_layer_properties(
            1,
            LayerProps {
                visible: true,
                opacity: 180,
            },
        )?;
        let layers = |editor: &Editor| -> io::Result<Vec<LayerData>> {
            (0..editor.document.layer_count())
                .map(|layer| editor.document.clone_layer_data(layer))
                .collect()
        };
        let before = layers(&editor)?;
        let composite = editor.document.composite()?;

        editor.merge_layer_down(1)?;
        let merged = layers(&editor)?;
        assert_eq!(merged.len(), 1);
        // Two 19 x 11 layers of four bytes per pixel, plus the entry.
        assert_eq!(editor.last_undo_entry_bytes(), Some(19 * 11 * 4 * 2 + 128));
        for _ in 0..2 {
            assert!(editor.undo()?);
            assert_eq!(layers(&editor)?, before);
            assert_eq!(editor.document.composite()?, composite);
            assert!(editor.redo()?);
            assert_eq!(layers(&editor)?, merged);
        }
    }
    Ok(())
}

#[test]
fn bucket_fills_only_the_active_layer_and_preserves_selection_coverage() -> io::Result<()> {
    let red = Pixel([243, 70, 40, 255]);
    let blue = Pixel([20, 90, 180, 177]);
    let mut editor = Editor::new(Document::new(9, 9)?);
    editor.document.fill_layer(0, red)?;
    editor.add_layer()?;
    assert!(fill_exact(&mut editor, (4, 4), blue)?);
    assert!(!fill_exact(&mut editor, (4, 4), blue)?);
    assert_eq!(editor.document.pixel(0, 4, 4), Some(red));
    assert_eq!(editor.document.pixel(1, 0, 0), Some(blue));
    assert!(editor.undo()?);
    let selection = Selection::new(Shape::Ellipse, (2, 2), (6, 6));
    editor.set_selection(Some(selection.clone()), "Elipse");

    assert!(fill_exact(&mut editor, (4, 4), blue)?);
    assert_eq!(editor.document.pixel(1, 4, 4), Some(blue));
    assert_eq!(editor.document.pixel(1, 0, 0), Some(Pixel::default()));
    let edge = editor.document.pixel(1, 2, 2).unwrap();
    assert!((1..blue.0[3]).contains(&edge.0[3]));
    assert!(editor.undo()?);
    assert_eq!(editor.selection, Some(selection));
    assert_eq!(editor.document.pixel(1, 4, 4), Some(Pixel::default()));
    assert!(editor.redo()?);
    assert_eq!(editor.document.pixel(1, 2, 2), Some(edge));
    Ok(())
}

#[test]
fn bucket_replaces_background_in_an_antialiased_border_and_keeps_both_sides_separate()
-> io::Result<()> {
    let green = Pixel([50, 220, 75, 255]);
    let orange = Pixel([255, 130, 16, 255]);
    let blue = Pixel([10, 40, 240, 255]);
    let stroke_over = |bg: Pixel, mode: AaMode| -> io::Result<Editor> {
        let mut ed = Editor::new(Document::new(12, 8)?);
        ed.document.fill_layer(0, bg)?;
        ed.begin_stroke_with_aa(orange, 4, mode);
        ed.draw_to(Some((4, 0)));
        ed.draw_to(Some((8, 7)));
        ed.finish_stroke();
        Ok(ed)
    };
    for mode in AaMode::ALL {
        let mut editor = stroke_over(green, mode)?;
        // Compare against the same geometry rendered directly over blue.
        let on_blue = stroke_over(blue, mode)?;
        let before = editor.document.layer_pixels(0).unwrap().to_vec();

        assert!(fill_exact_with_aa(&mut editor, (0, 3), blue, mode)?);
        assert_eq!(editor.document.pixel(0, 0, 3), Some(blue));
        assert_eq!(editor.document.pixel(0, 11, 3), Some(green));
        assert_eq!(editor.document.pixel(0, 5, 3), Some(orange));
        let mut mixed = 0;
        let mut expected = before.clone();
        for y in 0..8 {
            let mut before_solid_line = true;
            for x in 0..12 {
                let i = y * 12 + x;
                if before[i] == orange {
                    before_solid_line = false;
                }
                if before_solid_line {
                    expected[i] = on_blue.document.pixel(0, x as u32, y as u32).unwrap();
                    mixed += usize::from(expected[i] != blue);
                }
            }
        }
        assert!(mixed > 0);
        let tol = if mode == AaMode::Ssaa4x4 { 0 } else { 2 };
        assert_pixels_within(
            editor.document.layer_pixels(0).unwrap(),
            &expected,
            12,
            tol,
            &format!("mode {mode:?}"),
        );
        assert!(editor.undo()?);
        assert_eq!(editor.document.layer_pixels(0).unwrap(), before);
        assert!(editor.redo()?);
        assert_pixels_within(
            editor.document.layer_pixels(0).unwrap(),
            &expected,
            12,
            tol,
            &format!("mode {mode:?} redo"),
        );
    }
    Ok(())
}

#[test]
fn bucket_respects_color_barriers_and_never_jumps_to_a_diagonal_neighbor() -> io::Result<()> {
    let white = Pixel([255, 255, 255, 255]);
    let black = Pixel([0, 0, 0, 255]);
    let color = Pixel([103, 75, 195, 255]);
    let mut editor = Editor::new(Document::new(7, 5)?);
    editor.document.fill_layer(0, white)?;
    for y in 0..5 {
        editor.document.set_pixel(0, 3, y, black)?;
    }
    assert!(fill_exact(&mut editor, (1, 2), color)?);
    for y in 0..5 {
        for x in 0..7 {
            let expected = match x {
                0..=2 => color,
                3 => black,
                _ => white,
            };
            assert_eq!(editor.document.pixel(0, x, y), Some(expected));
        }
    }
    assert!(editor.undo()?);
    assert_eq!(editor.document.pixel(0, 1, 2), Some(white));
    assert!(editor.redo()?);
    assert_eq!(editor.document.pixel(0, 5, 2), Some(white));

    let mut editor = Editor::new(Document::new(2, 2)?);
    editor.document.fill_layer(0, black)?;
    editor.document.set_pixel(0, 0, 0, white)?;
    editor.document.set_pixel(0, 1, 1, white)?;
    assert!(fill_exact(&mut editor, (0, 0), color)?);
    assert_eq!(editor.document.pixel(0, 1, 1), Some(white));
    Ok(())
}

#[test]
fn irregular_copy_paste_and_mask_and_pixel_transforms_are_independent() -> io::Result<()> {
    let mut source = Editor::new(Document::new(8, 8)?);
    let red = Pixel([244, 12, 23, 255]);
    source.document.fill_layer(0, red)?;
    let lasso = Selection::lasso((8, 8), &[(1, 1), (6, 1), (1, 6)])?;
    source.set_selection(Some(lasso.clone()), "Laço");
    let source_image = source.copy_image(true)?;
    assert!(source_image.pixels.contains(&red));
    assert!(source_image.pixels.contains(&Pixel::default()));

    let mut destination = Editor::new(Document::new(8, 8)?);
    destination.paste_into_new_layer(source_image)?;
    assert_eq!(destination.document.pixel(1, 2, 2), Some(red));
    assert_eq!(destination.document.pixel(1, 4, 4), Some(Pixel::default()));
    assert!(destination.undo()?);
    assert_eq!(destination.document.layer_count(), 1);
    assert!(destination.redo()?);
    destination.set_selection(Some(lasso.clone()), "Laço");
    destination.mark_saved();
    let mut transform = Affine::centered((8, 8));
    transform.shift = (2.0, 0.0);
    destination.transform_mask(transform)?;
    assert!(!destination.has_unsaved_edits());
    assert!(destination.selection.as_ref().unwrap().contains((4, 2)));
    assert_eq!(destination.document.pixel(1, 2, 2), Some(red));
    assert!(destination.undo()?);
    assert_eq!(destination.selection, Some(lasso));
    destination.apply_transform(transform, Resampling::Nearest, true, false)?;
    assert_eq!(destination.document.pixel(1, 2, 2), Some(Pixel::default()));
    assert_eq!(destination.document.pixel(1, 4, 2), Some(red));
    assert!(destination.has_unsaved_edits());
    assert!(destination.undo()?);
    assert_eq!(destination.document.pixel(1, 2, 2), Some(red));
    assert!(!destination.has_unsaved_edits());
    Ok(())
}

#[test]
fn selection_clips_paint_and_undo_preserves_the_saved_revision() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(8, 8)?);
    let selected = Selection::new(Shape::Rectangle, (5, 5), (2, 2));
    let color = Pixel([200, 40, 70, 255]);
    editor.set_selection(Some(selected.clone()), "Seleção retangular");
    assert!(!editor.has_unsaved_edits());

    editor.begin_stroke(color, 1);
    editor.draw_to(Some((0, 3)));
    editor.draw_to(Some((7, 3)));
    editor.finish_stroke();
    assert_eq!(editor.document.pixel(0, 1, 3), Some(Pixel::default()));
    assert_eq!(editor.document.pixel(0, 2, 3), Some(color));
    assert_eq!(editor.document.pixel(0, 5, 3), Some(color));
    assert_eq!(editor.document.pixel(0, 6, 3), Some(Pixel::default()));
    assert!(editor.has_unsaved_edits());

    assert!(editor.undo()?);
    assert_eq!(editor.selection, Some(selected));
    assert!(!editor.has_unsaved_edits());
    assert!(editor.undo()?);
    assert_eq!(editor.selection, None);
    assert!(!editor.has_unsaved_edits());
    assert!(editor.redo()?);
    assert!(editor.redo()?);
    assert_eq!(editor.document.pixel(0, 2, 3), Some(color));
    Ok(())
}

#[test]
fn inverted_ellipse_fill_and_delete_touch_only_the_selected_side() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(5, 5)?);
    let color = Pixel([30, 90, 160, 255]);
    editor.set_selection(
        Some(Selection::new(Shape::Ellipse, (0, 0), (4, 4))),
        "Elipse",
    );
    editor.invert_selection();
    assert!(editor.fill_selection(color, "Preencher seleção")?);
    let edge = editor.document.pixel(0, 0, 0).unwrap();
    assert_eq!(&edge.0[..3], &color.0[..3]);
    assert!((1..255).contains(&edge.0[3]));
    assert_eq!(editor.document.pixel(0, 2, 2), Some(Pixel::default()));
    assert!(editor.erase_selection("Apagar seleção")?);
    let erased = editor.document.pixel(0, 0, 0).unwrap();
    assert!(erased.0[3] < edge.0[3]);
    assert!(editor.undo()?);
    assert_eq!(editor.document.pixel(0, 0, 0), Some(edge));
    Ok(())
}

#[test]
fn saved_revision_survives_undo_and_redo_but_not_a_new_branch() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(2, 2)?);
    assert!(!editor.has_unsaved_edits());
    editor.add_layer()?;
    assert!(editor.has_unsaved_edits());
    editor.mark_saved();
    assert!(!editor.has_unsaved_edits());
    assert!(editor.undo()?);
    assert!(editor.has_unsaved_edits());
    assert!(editor.redo()?);
    assert!(!editor.has_unsaved_edits());
    assert!(editor.undo()?);
    editor.add_layer()?;
    assert!(editor.has_unsaved_edits());
    Ok(())
}

#[test]
fn history_restores_pixels_and_layer_order() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(10, 10)?);
    let red = Pixel([255, 0, 0, 255]);
    editor.add_layer()?;
    editor.begin_stroke(red, 1);
    editor.draw_to(Some((1, 2)));
    editor.draw_to(Some((7, 2)));
    editor.finish_stroke();
    editor.set_properties(
        1,
        LayerProps {
            visible: false,
            opacity: 128,
        },
    )?;
    editor.record_properties(
        1,
        LayerProps {
            visible: true,
            opacity: 255,
        },
    );

    assert_eq!(editor.history().count(), 3);
    assert_eq!(editor.document.pixel(1, 4, 2), Some(red));
    assert!(editor.undo()?);
    assert_eq!(
        editor.document.layer_properties(1),
        Some(LayerProps {
            visible: true,
            opacity: 255
        })
    );
    assert!(editor.undo()?);
    assert_eq!(editor.document.pixel(1, 4, 2), Some(Pixel::default()));
    assert!(editor.undo()?);
    assert_eq!(editor.document.layer_count(), 1);
    assert!(editor.redo()?);
    assert!(editor.redo()?);
    assert!(editor.redo()?);
    assert_eq!(editor.document.pixel(1, 4, 2), Some(red));
    assert_eq!(
        editor.document.layer_properties(1),
        Some(LayerProps {
            visible: false,
            opacity: 128
        })
    );
    Ok(())
}

#[test]
fn layer_structural_history_and_jump_to_state_are_reversible() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(4, 4)?);
    editor.document.fill_layer(0, Pixel([10, 20, 30, 255]))?;
    editor.add_layer()?;
    editor.document.fill_layer(1, Pixel([200, 50, 50, 128]))?;
    editor.duplicate_layer(0)?;
    assert_eq!(editor.document.layer_count(), 3);
    assert_eq!(editor.selected, 1);

    editor.move_layer(1, 2, "Mover camada para o topo")?;
    assert_eq!(editor.document.layer_name(2), Some("Background (copy)"));

    let before = editor.document.layer_meta(2).unwrap();
    let mut next = before.clone();
    next.name = "Renomeada".into();
    next.blend = BlendMode::Multiply;
    editor.set_layer_meta(2, next)?;
    editor.record_layer_meta(2, before, "Propriedades da camada");

    editor.merge_layer_down(2)?;
    assert_eq!(editor.document.layer_count(), 2);

    let total_states = editor.undo_len();
    assert!(editor.jump_to_state(0)?);
    assert_eq!(editor.document.layer_count(), 1);
    assert!(editor.jump_to_state(total_states)?);
    assert_eq!(editor.document.layer_count(), 2);
    editor.delete_layer(1)?;
    assert_eq!(editor.document.layer_count(), 1);
    assert!(editor.undo()?);
    assert_eq!(editor.document.layer_count(), 2);
    Ok(())
}

#[test]
fn diagonal_stroke_saves_partial_alpha_and_retracing_keeps_coverage() -> io::Result<()> {
    for mode in AaMode::ALL {
        let mut editor = Editor::new(Document::new(12, 12)?);
        let color = Pixel([103, 75, 195, 255]);
        editor.begin_stroke_with_aa(color, 5, mode);
        editor.draw_to(Some((2, 2)));
        editor.draw_to(Some((9, 9)));
        let pixels = editor.document.layer_pixels(0).unwrap().to_vec();
        assert!(pixels.iter().any(|pixel| (1..255).contains(&pixel.0[3])));
        assert_eq!(editor.document.pixel(0, 5, 5), Some(color));
        assert!(!editor.draw_to(Some((2, 2))));
        editor.finish_stroke();
        assert!(editor.undo()?);
        assert_eq!(editor.document.pixel(0, 5, 5), Some(Pixel::default()));
        assert!(editor.redo()?);
        assert_eq!(editor.document.layer_pixels(0).unwrap(), pixels);
        assert_pdn_roundtrip_layer0(&editor.document, &pixels)?;
    }
    Ok(())
}

#[test]
fn diagonal_1px_stroke_uses_aa_and_selection_normalization_works() -> io::Result<()> {
    for mode in AaMode::ALL {
        let mut editor = Editor::new(Document::new(12, 12)?);
        let color = Pixel([40, 120, 220, 255]);
        editor.begin_stroke_with_aa(color, 1, mode);
        editor.draw_to(Some((1, 1)));
        editor.draw_to(Some((8, 8)));
        editor.finish_stroke();
        let pixels = editor.document.layer_pixels(0).unwrap().to_vec();
        assert!(pixels.iter().any(|p| (1..255).contains(&p.0[3])));
        assert_pdn_roundtrip_layer0(&editor.document, &pixels)?;

        editor.select_all();
        editor.invert_selection();
        assert_eq!(editor.selection, None);
        editor.invert_selection();
        assert!(editor.selection.is_some());
        assert!(editor.undo_bytes() > 0);
    }
    Ok(())
}

#[test]
fn erasing_preserves_undo_and_replaces_the_redo_branch() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(2, 2)?);
    let blue = Pixel([0, 0, 255, 255]);
    editor.begin_stroke(blue, 1);
    editor.draw_to(Some((0, 0)));
    editor.draw_to(Some((1, 0)));
    editor.finish_stroke();
    let original = editor.document.pixel(0, 0, 0).unwrap();
    let neighbor = editor.document.pixel(0, 1, 0).unwrap();
    editor.add_layer()?;
    assert!(editor.undo()?);
    assert!(editor.can_redo());

    editor.begin_stroke(Pixel::default(), 1);
    editor.draw_to(Some((0, 0)));
    editor.finish_stroke();
    assert!(!editor.can_redo());
    let erased = editor.document.pixel(0, 0, 0).unwrap();
    assert_eq!(&erased.0[..3], &blue.0[..3]);
    assert!((1..original.0[3]).contains(&erased.0[3]));
    assert_eq!(editor.document.pixel(0, 1, 0), Some(neighbor));
    assert!(editor.undo()?);
    assert_eq!(editor.document.pixel(0, 0, 0), Some(original));
    Ok(())
}

#[test]
fn paste_into_new_layer_expanding_resizes_and_undoes_in_one_step() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(8, 6)?);
    let red = Pixel([220, 20, 20, 255]);
    let green = Pixel([20, 200, 40, 255]);
    editor.document.set_pixel(0, 1, 1, red)?;

    let pasted = Image {
        size: (14, 10),
        pixels: vec![green; 14 * 10],
        origin: (0, 0),
    };
    let merged = editor.paste_cut_into_new_layer_expanding(pasted, None, true)?;
    assert!(!merged);
    assert_eq!(editor.document.dimensions(), (14, 10));
    assert_eq!(editor.document.layer_count(), 2);
    assert_eq!(editor.selected, 1);
    assert_eq!(editor.document.pixel(0, 1, 1), Some(red));
    assert_eq!(editor.document.pixel(1, 13, 9), Some(green));

    assert!(editor.undo()?);
    assert_eq!(editor.document.dimensions(), (8, 6));
    assert_eq!(editor.document.layer_count(), 1);
    assert_eq!(editor.document.pixel(0, 1, 1), Some(red));
    Ok(())
}

#[test]
fn erase_selection_clears_alpha_drop_oldest_redo_and_clear_restoring() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(8, 8)?);
    let red = Pixel([200, 10, 10, 255]);
    editor.document.fill_layer(0, red)?;
    let feathered = Selection::new(Shape::Rectangle, (0, 0), (3, 3)).feather_with_aa(
        (8, 8),
        100,
        AaMode::Analytical,
    )?;
    let partial = (0..8)
        .flat_map(|y| (0..8).map(move |x| (x, y)))
        .find(|&pt| (1..255).contains(&feathered.coverage_u8(pt)))
        .expect("partial coverage pixel");
    editor.set_selection(Some(feathered), "select");

    assert!(editor.erase_selection("erase")?);
    assert_eq!(editor.document.pixel(0, 0, 0), Some(Pixel::default()));
    let erased_partial = editor.document.pixel(0, partial.0, partial.1).unwrap();
    assert!(erased_partial.0[3] < 255);

    editor.add_layer()?;
    assert!(editor.undo()?);
    assert!(editor.can_redo());
    assert!(editor.drop_oldest_redo().is_some());
    assert!(!editor.can_redo());

    let cut = Image {
        size: (8, 8),
        pixels: vec![Pixel::default(); 64],
        origin: (0, 0),
    };
    let stamp = editor.document.layer_revision(editor.selected).unwrap();
    editor.restore_cut(&cut, Some(stamp));
    assert!(editor.restoring.is_some());
    editor.clear_restoring();
    assert!(editor.restoring.is_none());
    Ok(())
}

#[test]
fn cut_image_on_empty_layer_creates_no_history_and_transform_mask_preserves_aa() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(16, 16)?);
    assert!(!editor.cut_image()?);
    assert_eq!(editor.undo_len(), 0);

    for mode in AaMode::ALL {
        let rect = Selection::new_with_aa(Shape::Rectangle, (3, 3), (12, 12), mode);
        editor.set_selection(Some(rect.clone()), "select");
        let before_undo = editor.undo_len();
        let mut id = Affine::centered((16, 16));
        editor.transform_mask(id)?;
        assert_eq!(editor.undo_len(), before_undo);
        assert_eq!(editor.selection.as_ref(), Some(&rect));

        id.degrees = 20.0;
        editor.transform_mask(id)?;
        let rotated = editor.selection.as_ref().expect("selection");
        assert_eq!(rotated.aa_mode, mode);
        let mut has_partial = false;
        for y in 0..16 {
            for x in 0..16 {
                if (1..255).contains(&rotated.coverage_u8((x, y))) {
                    has_partial = true;
                }
            }
        }
        assert!(
            has_partial,
            "expected AA edge pixels on rotated mask in {mode:?}"
        );

        let original = Selection::new_with_aa(Shape::Ellipse, (2, 2), (10, 10), mode);
        editor.set_selection(Some(original.clone()), "select");
        let mut shift = Affine::centered((16, 16));
        shift.shift = (2.0, 3.0);
        editor.transform_mask(shift)?;
        let shifted = editor.selection.as_ref().expect("shifted");
        assert_eq!(shifted.coverage_u8((4, 5)), original.coverage_u8((2, 2)));
        assert_eq!(shifted.coverage_u8((3, 5)), original.coverage_u8((1, 2)));
    }
    Ok(())
}

#[test]
fn edit_selection_preserves_storage_modes_and_roundtrips_undo_redo() -> io::Result<()> {
    let mut editor = Editor::new(Document::new(20, 20)?);
    let color = Pixel([120, 80, 40, 255]);
    // 1. Layer storage (>= 90% of canvas changed)
    editor.select_all();
    assert!(editor.fill_selection(color, "fill")?);
    assert!(editor.active_pixels()?.iter().all(|&p| p == color));
    let after_fill = editor.active_pixels()?.to_vec();
    assert!(editor.undo()?);
    assert!(
        editor
            .active_pixels()?
            .iter()
            .all(|&p| p == Pixel::default())
    );
    assert!(editor.redo()?);
    assert_eq!(editor.active_pixels()?, after_fill.as_slice());

    // 2. Rect storage (dense sub-rectangle < 90% of canvas)
    editor.set_selection(
        Some(Selection::new(Shape::Rectangle, (2, 2), (9, 9))),
        "rect",
    );
    assert!(editor.erase_selection("erase")?);
    assert_eq!(editor.document.pixel(0, 5, 5), Some(Pixel::default()));
    assert_eq!(editor.document.pixel(0, 0, 0), Some(color));
    assert!(editor.undo()?);
    assert_eq!(editor.document.pixel(0, 5, 5), Some(color));
    assert!(editor.redo()?);
    assert_eq!(editor.document.pixel(0, 5, 5), Some(Pixel::default()));

    // 3. Sparse storage (a handful of pixels across a wide bounding box)
    let mut mask_sel = Selection::new(Shape::Rectangle, (0, 0), (0, 0));
    mask_sel = mask_sel.combine(
        Some(&Selection::new(Shape::Rectangle, (19, 19), (19, 19))),
        (20, 20),
        crate::selection::Combine::Add,
    )?;
    editor.set_selection(Some(mask_sel), "sparse");
    let before_bytes = editor.undo_bytes();
    assert!(editor.erase_selection("erase-sparse")?);
    // Sparse entry for 2 pixels uses far less memory than a 20x20 rect (1600 B).
    assert!(editor.undo_bytes() - before_bytes < 400);
    assert_eq!(editor.document.pixel(0, 0, 0), Some(Pixel::default()));
    assert_eq!(editor.document.pixel(0, 19, 19), Some(Pixel::default()));
    assert_eq!(editor.document.pixel(0, 1, 1), Some(color));
    assert!(editor.undo()?);
    assert_eq!(editor.document.pixel(0, 0, 0), Some(color));
    assert_eq!(editor.document.pixel(0, 19, 19), Some(color));
    Ok(())
}
