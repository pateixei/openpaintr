//! Cutting with partly covered pixels and pasting the piece back at its place
//! gives the picture from before the cut.

use std::io;

use openpaintr_core::{BlendMode, Document, LayerProps, Pixel};
use openpaintr_engine::{
    editor::Editor,
    floating::Image,
    geometry::{Affine, Resampling},
    selection::Selection,
};

const SIZE: (u32, u32) = (16, 12);

/// Every coverage from none to full, along the rows.
fn soft() -> io::Result<Selection> {
    Selection::from_coverage(SIZE, |(x, y)| ((x + y * SIZE.0) * 255 / 191) as u8)
}

fn editor(alpha: u8) -> io::Result<Editor> {
    let pixels = (0..SIZE.0 * SIZE.1)
        .map(|i| Pixel([i as u8, 255 - i as u8, 90, alpha]))
        .collect();
    let document = Document::from_pixels(SIZE.0, SIZE.1, pixels, None)?;
    let mut editor = Editor::new(document);
    editor.selection = Some(soft()?);
    Ok(editor)
}

fn identity() -> Affine {
    Affine::centered(SIZE)
}

#[test]
fn a_new_layer_restores_the_picture_in_merge_mode() -> io::Result<()> {
    for alpha in [255, 200, 1] {
        let mut editor = editor(alpha)?;
        let before = editor.document.composite()?;
        assert!(editor.has_soft_selection());
        let piece = editor.copy_image(false)?;
        editor.cut_image()?;
        let cut = editor.document.layer_revision(0);
        let holed = editor.document.composite()?;
        assert_ne!(holed, before);

        assert!(editor.paste_cut_into_new_layer(piece, cut)?, "{alpha}");
        // Under the layer cut from, a hidden one keeps the edge.
        assert_eq!(editor.document.layer_count(), 3);
        assert_eq!(editor.selected, 2);
        assert_eq!(editor.document.layer_blend_mode(2), Some(BlendMode::Merge));
        assert!(!editor.document.layer_meta(0).expect("edge").visible);
        assert_eq!(editor.document.composite()?, before, "{alpha}");
        // Almost transparent pixels round alike in both modes.
        if alpha > 1 {
            shown_in_normal(&editor.document, &before, if alpha == 255 { 0 } else { 2 })?;
        }
        editor.undo()?;
        assert_eq!(editor.document.composite()?, holed);
        editor.redo()?;
        assert_eq!(editor.document.composite()?, before);
        assert_eq!(editor.document.layer_count(), 3);
        editor.merge_layer_down(2)?;
        assert_eq!(editor.document.layer_pixels(1), Some(&before[..]));
    }
    Ok(())
}

/// As a program without the Merge mode shows the document once the edge is
/// shown: within `off` levels of `before`.
fn shown_in_normal(document: &Document, before: &[Pixel], off: u8) -> io::Result<()> {
    let mut other = document.snapshot()?;
    other.set_layer_blend_mode(2, BlendMode::Normal)?;
    assert_ne!(other.composite()?, before, "the halo, with the edge hidden");
    other.set_layer_properties(
        0,
        LayerProps {
            visible: true,
            opacity: 255,
        },
    )?;
    for (found, wanted) in other.composite()?.iter().zip(before) {
        for (a, b) in found.0.iter().zip(wanted.0) {
            assert!(a.abs_diff(b) <= off, "{found:?} {wanted:?}");
        }
    }
    Ok(())
}

#[test]
fn pasting_into_an_empty_layer_or_back_into_the_same_one_restores_it() -> io::Result<()> {
    for same_layer in [false, true] {
        let mut editor = editor(255)?;
        let before = editor.document.composite()?;
        let piece = editor.copy_image(false)?;
        editor.cut_image()?;
        let cut = editor.document.layer_revision(0);
        if !same_layer {
            editor.add_layer()?;
        }
        let holed = editor.document.composite()?;
        editor.restore_cut(&piece, cut);
        let layer = editor.selected;
        let preview = editor.preview_floating(&piece, identity(), Resampling::Bilinear)?;
        let blend = editor.floating_blend(&piece, identity());
        assert_eq!(blend, (!same_layer).then_some(BlendMode::Merge));

        editor.commit_floating(&piece, identity(), Resampling::Bilinear)?;
        // A layer pasted into moves up by the edge added under the source.
        let committed = editor.selected;
        assert_eq!(committed, layer + usize::from(!same_layer));
        assert_eq!(
            editor.document.layer_count(),
            if same_layer { 1 } else { 3 }
        );
        assert_eq!(editor.document.layer_pixels(committed), Some(&preview[..]));
        assert_eq!(editor.document.composite()?, before, "{same_layer}");
        editor.undo()?;
        assert_eq!(editor.document.composite()?, holed);
        assert_eq!(
            editor.document.layer_blend_mode(layer),
            Some(BlendMode::Normal)
        );
        editor.redo()?;
        assert_eq!(editor.document.composite()?, before);
    }
    Ok(())
}

#[test]
fn nothing_changes_where_merge_would_not_restore_the_picture() -> io::Result<()> {
    // Without the mark of a cut, such as after Copy.
    let mut copied = editor(255)?;
    let piece = copied.copy_image(false)?;
    assert!(!copied.paste_cut_into_new_layer(piece, None)?);

    // The layer cut from changed since.
    let mut changed = editor(255)?;
    let piece = changed.copy_image(false)?;
    changed.cut_image()?;
    let cut = changed.document.layer_revision(0);
    changed.document.set_pixel(0, 0, 0, Pixel([1, 2, 3, 255]))?;
    assert!(!changed.paste_cut_into_new_layer(piece, cut)?);

    // Something shows under the hole, or between it and the piece.
    for below in [true, false] {
        let mut layered = editor(255)?;
        if below {
            layered.document.insert_blank_layer(0, "Under")?;
            layered.document.fill_layer(0, Pixel([9, 9, 9, 255]))?;
            layered.selected = 1;
        } else {
            layered.document.add_layer("Between")?;
            layered.document.fill_layer(1, Pixel([9, 9, 9, 255]))?;
        }
        let source = layered.selected;
        let piece = layered.copy_image(false)?;
        layered.cut_image()?;
        let cut = layered.document.layer_revision(source);
        assert!(!layered.paste_cut_into_new_layer(piece, cut)?, "{below}");
    }

    // Moved before it is committed.
    let mut moved = editor(255)?;
    let piece = moved.copy_image(false)?;
    moved.cut_image()?;
    let cut = moved.document.layer_revision(0);
    moved.add_layer()?;
    moved.restore_cut(&piece, cut);
    let mut shifted = identity();
    shifted.shift = (1.0, 0.0);
    assert_eq!(moved.floating_blend(&piece, shifted), None);
    moved.commit_floating(&piece, shifted, Resampling::Bilinear)?;
    assert_eq!(moved.document.layer_blend_mode(1), Some(BlendMode::Normal));
    Ok(())
}

#[test]
fn a_selection_without_partly_covered_pixels_is_not_soft() -> io::Result<()> {
    let mut editor = editor(255)?;
    editor.selection = Some(Selection::from_coverage(
        SIZE,
        |(x, _)| {
            if x < 4 { 255 } else { 0 }
        },
    )?);
    assert!(!editor.has_soft_selection());
    Ok(())
}

/// A feathered disc around the column `cx`.
fn disc(cx: f64) -> io::Result<Selection> {
    Selection::from_coverage(SIZE, move |(x, y)| {
        let d = ((f64::from(x) - cx).powi(2) + (f64::from(y) - 6.0).powi(2)).sqrt();
        (((5.0 - d) / 4.0).clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

/// Cuts `selection` from the layer named Background onto a new layer.
fn cut_out(editor: &mut Editor, selection: Selection) -> io::Result<bool> {
    let source = (0..editor.document.layer_count())
        .find(|&layer| editor.document.layer_name(layer) == Some("Background"))
        .expect("source");
    editor.selected = source;
    editor.selection = Some(selection);
    let piece = editor.copy_image(false)?;
    editor.cut_image()?;
    let cut = editor.document.layer_revision(source);
    editor.paste_cut_into_new_layer(piece, cut)
}

/// The most a channel of what a program without the Merge mode shows, with the
/// edges visible, differs from `before`.
fn normal_difference(document: &Document, before: &[Pixel]) -> io::Result<u8> {
    let mut other = document.snapshot()?;
    for layer in 0..other.layer_count() {
        // Asked of the document: a change ends the mark.
        other.set_layer_blend_mode(layer, BlendMode::Normal)?;
        if document.is_cut_edge(layer) {
            let shown = LayerProps {
                visible: true,
                opacity: 255,
            };
            other.set_layer_properties(layer, shown)?;
        }
    }
    Ok(other
        .composite()?
        .iter()
        .zip(before)
        .flat_map(|(a, b)| a.0.iter().zip(b.0).map(|(&a, b)| a.abs_diff(b)))
        .max()
        .unwrap_or(0))
}

#[test]
fn many_cuts_of_a_layer_share_one_edge() -> io::Result<()> {
    // Apart, and over one another.
    for (columns, alpha, off) in [
        ([2.0, 8.0, 13.0], 255, 0),
        ([6.0, 8.0, 10.0], 255, 0),
        ([6.0, 8.0, 10.0], 180, 3),
    ] {
        let mut editor = editor(alpha)?;
        editor.selection = None;
        let before = editor.document.composite()?;
        let mut states = vec![before.clone()];
        for (index, column) in columns.into_iter().enumerate() {
            assert!(cut_out(&mut editor, disc(column)?)?, "{index} {columns:?}");
            let document = &editor.document;
            assert_eq!(
                document.layer_count(),
                index + 3,
                "one edge, and the pieces"
            );
            assert!(document.is_cut_edge(0) && !document.is_cut_edge(1));
            assert_eq!(
                document.layer_name(index + 2),
                Some(&*format!("Layer {}", index + 3))
            );
            let found = document.composite()?;
            let worst = found
                .iter()
                .zip(&before)
                .flat_map(|(a, b)| a.0.iter().zip(b.0).map(|(&a, b)| a.abs_diff(b)))
                .max();
            assert!(worst <= Some(off), "{worst:?} {columns:?} {alpha}");
            let normal = normal_difference(document, &before)?;
            assert!(normal <= off, "{normal} {columns:?} {alpha}");
            states.push(found);
        }
        // Reopened, the edge is still known as such.
        let mut file = Vec::new();
        editor.document.write_pdn(&mut file)?;
        let read = Document::read_pdn(&file[..])?;
        assert!(read.is_cut_edge(0));
        assert_eq!(read.composite()?, states[3]);

        let edge = editor.document.layer_pixels(0).expect("edge").to_vec();
        // Each paste undoes with what it added to the edge; each cut and its
        // selection are entries of their own.
        editor.undo()?;
        assert_ne!(editor.document.layer_pixels(0), Some(&edge[..]));
        editor.redo()?;
        assert_eq!(editor.document.layer_pixels(0), Some(&edge[..]));
        assert_eq!(editor.document.composite()?, states[3]);
        while editor.undo().is_ok_and(|undone| undone) {}
        assert_eq!(editor.document.layer_count(), 1);
        assert_eq!(editor.document.composite()?, before);
        while editor.redo().is_ok_and(|redone| redone) {}
        assert_eq!(editor.document.layer_pixels(0), Some(&edge[..]));
        assert_eq!(editor.document.composite()?, states[3]);
    }
    Ok(())
}

#[test]
fn without_room_for_the_edge_the_piece_is_still_merged() -> io::Result<()> {
    // Room for four layers.
    let size = (4096, 4096);
    let mut document = Document::new(size.0, size.1)?;
    document.fill_layer(0, Pixel([10, 20, 30, 255]))?;
    document.add_layer("Empty")?;
    document.add_layer("Also empty")?;
    let mut editor = Editor::new(document);
    editor.selection = Some(Selection::from_coverage(size, |(x, y)| {
        if x < 8 && y < 8 { 128 } else { 0 }
    })?);
    let piece = editor.copy_image(false)?;
    editor.cut_image()?;
    let cut = editor.document.layer_revision(0);
    assert!(editor.paste_cut_into_new_layer(piece, cut)?);
    assert!(editor.take_edge_missed() && !editor.take_edge_missed());
    assert_eq!(editor.document.layer_count(), 4);
    assert_eq!(
        editor.document.composite_pixel(0, 0)?,
        Pixel([10, 20, 30, 255])
    );
    Ok(())
}

#[test]
fn failed_redo_of_restored_paste_preserves_edge_data() -> io::Result<()> {
    // Room for four layers total.
    let size = (4096, 4096);
    let mut document = Document::new(size.0, size.1)?;
    document.fill_layer(0, Pixel([10, 20, 30, 255]))?;
    document.add_layer("Second")?;
    let mut editor = Editor::new(document);
    editor.selection = Some(Selection::from_coverage(size, |(x, y)| {
        if x < 8 && y < 8 { 128 } else { 0 }
    })?);
    let piece = editor.copy_image(false)?;
    editor.cut_image()?;
    let cut = editor.document.layer_revision(0);
    // Adds edge + pasted layer (4 layers total).
    assert!(editor.paste_cut_into_new_layer(piece, cut)?);
    assert_eq!(editor.document.layer_count(), 4);
    assert!(editor.undo()?);
    assert_eq!(editor.document.layer_count(), 2);

    // Fill one slot so only 1 layer fits, not the 2 needed by redo.
    editor.document.add_layer("Blocker")?;
    assert!(editor.redo().is_err());
    // Retrying redo must return Err again, not panic with missing edge layer data.
    assert!(editor.redo().is_err());

    // Once space is freed, redo succeeds cleanly.
    editor.document.remove_layer(2)?;
    assert!(editor.redo()?);
    assert_eq!(editor.document.layer_count(), 4);
    Ok(())
}

#[test]
fn the_edge_restores_every_opacity_and_coverage_in_normal() -> io::Result<()> {
    // One row for each opacity of the picture, one column for each coverage.
    let size = (256, 256);
    let pixels = (0..size.0 * size.1)
        .map(|i| Pixel([200, 90, 30, (i / size.0) as u8]))
        .collect();
    let mut editor = Editor::new(Document::from_pixels(size.0, size.1, pixels, None)?);
    let before = editor.document.composite()?;
    editor.selection = Some(Selection::from_coverage(size, |(x, _)| x as u8)?);
    let piece = editor.copy_image(false)?;
    editor.cut_image()?;
    let cut = editor.document.layer_revision(0);
    assert!(editor.paste_cut_into_new_layer(piece, cut)?);
    assert_eq!(editor.document.composite()?, before);

    let mut other = editor.document.snapshot()?;
    other.set_layer_blend_mode(2, BlendMode::Normal)?;
    other.set_layer_properties(
        0,
        LayerProps {
            visible: true,
            opacity: 255,
        },
    )?;
    let mut worst_opaque = 0;
    let mut worst = 0;
    for (index, (found, wanted)) in other.composite()?.iter().zip(&before).enumerate() {
        let off = found.0[3].abs_diff(wanted.0[3]);
        worst = worst.max(off);
        if index / 256 == 255 {
            worst_opaque = worst_opaque.max(off);
        }
    }
    assert_eq!(worst_opaque, 0);
    assert!(worst <= 2, "{worst}");
    Ok(())
}

/// A soft cut of the layer at 0, and the state that names it.
fn soft_cut(alpha: u8) -> io::Result<(Editor, Image, Option<u64>)> {
    let mut editor = editor(alpha)?;
    let piece = editor.copy_image(false)?;
    editor.cut_image()?;
    let cut = editor.document.layer_revision(0);
    Ok((editor, piece, cut))
}

fn again(image: &Image) -> Image {
    Image {
        size: image.size,
        origin: image.origin,
        pixels: image.pixels.clone(),
    }
}

#[test]
fn a_cut_is_restored_by_one_paste() -> io::Result<()> {
    let (mut editor, piece, cut) = soft_cut(100)?;
    assert!(editor.paste_cut_into_new_layer(again(&piece), cut)?);
    let restored = editor.document.composite()?;
    assert!(!editor.paste_cut_into_new_layer(again(&piece), cut)?);
    editor.undo()?;
    assert_eq!(editor.document.composite()?, restored);
    // Undone, the paste can be made again.
    editor.undo()?;
    assert!(editor.paste_cut_into_new_layer(again(&piece), cut)?);
    assert_eq!(editor.document.composite()?, restored);

    // Nor can it into an empty layer, once it was.
    editor.selected = editor.document.layer_count() - 1;
    editor.add_layer()?;
    editor.restore_cut(&piece, cut);
    assert_eq!(editor.floating_blend(&piece, identity()), None);
    Ok(())
}

#[test]
fn a_layer_of_edges_that_was_touched_is_left_alone() -> io::Result<()> {
    // Shown, merged into, and duplicated.
    let (mut editor, piece, cut) = soft_cut(200)?;
    assert!(editor.paste_cut_into_new_layer(piece, cut)?);
    editor.merge_layer_down(2)?;
    assert!(editor.document.is_cut_edge(0));
    editor.duplicate_layer(0)?;
    assert!(!editor.document.is_cut_edge(1));
    editor.undo()?;

    let shown = LayerProps {
        visible: true,
        opacity: 255,
    };
    editor.document.set_layer_properties(0, shown)?;
    assert!(!editor.document.is_cut_edge(0));
    let edge = editor.document.layer_pixels(0).expect("edge").to_vec();
    editor.selected = 1;
    editor.selection = Some(soft()?);
    let before = editor.document.composite()?;
    let piece = editor.copy_image(false)?;
    editor.cut_image()?;
    let cut = editor.document.layer_revision(1);
    // It shows under the hole, so Merge would not restore the picture.
    assert!(!editor.paste_cut_into_new_layer(piece, cut)?);
    assert_eq!(editor.document.layer_pixels(0), Some(&edge[..]));
    assert_ne!(editor.document.composite()?, before);

    // Merging the layer above onto the hidden edge makes it a picture.
    let (mut editor, piece, cut) = soft_cut(255)?;
    assert!(editor.paste_cut_into_new_layer(piece, cut)?);
    editor.merge_layer_down(1)?;
    assert!(!editor.document.is_cut_edge(0));
    Ok(())
}

#[test]
fn a_change_to_the_layers_during_a_paste_leaves_it_plain() -> io::Result<()> {
    let (mut editor, piece, cut) = soft_cut(255)?;
    editor.add_layer()?;
    editor.restore_cut(&piece, cut);
    assert!(editor.floating_blend(&piece, identity()).is_some());
    let hidden = LayerProps {
        visible: false,
        opacity: 255,
    };
    editor.document.set_layer_properties(0, hidden)?;
    assert_eq!(editor.floating_blend(&piece, identity()), None);
    editor.commit_floating(&piece, identity(), Resampling::Bilinear)?;
    assert_eq!(editor.document.layer_count(), 2);
    assert_eq!(editor.document.layer_blend_mode(1), Some(BlendMode::Normal));
    Ok(())
}
