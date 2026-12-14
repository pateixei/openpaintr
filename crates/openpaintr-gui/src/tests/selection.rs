//! Selecting, filling, and moving selected pixels.

use super::*;

#[test]
fn selection_overlay_tints_only_covered_pixels() -> io::Result<()> {
    let ctx = egui::Context::default();
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(24.0, 24.0));
    for mut selection in [
        Selection::new(Shape::Rectangle, (4, 4), (19, 19)),
        Selection::new(Shape::Ellipse, (4, 4), (19, 19)),
        Selection::new_with_aa(Shape::Ellipse, (4, 4), (19, 19), AaMode::Ssaa4x4),
        Selection::lasso((24, 24), &[(4, 4), (19, 4), (19, 19), (4, 19)])?,
    ] {
        for inverted in [false, true] {
            selection.inverted = inverted;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(canvas),
                    ..Default::default()
                },
                |ctx| {
                    let painter = ctx.layer_painter(egui::LayerId::background());
                    paint_selection_overlay(&painter, canvas, 1.0, (24, 24), &selection);
                },
            );
            // At 100% zoom the rectangle and ellipse tint can be sampled pixel by pixel.
            // Mask previews use 2×2 samples, so sample their grid origins.
            let step = if matches!(selection.region, Region::Mask(_)) {
                2
            } else {
                1
            };
            for y in (0..24).step_by(step) {
                for x in (0..24).step_by(step) {
                    let point = pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let alpha = output.shapes.iter().find_map(|shape| match &shape.shape {
                        egui::Shape::Rect(rect) if rect.rect.contains(point) => Some(rect.fill.a()),
                        egui::Shape::Mesh(mesh) => {
                            mesh.vertices.as_chunks::<4>().0.iter().find_map(|quad| {
                                Rect::from_min_max(quad[0].pos, quad[3].pos)
                                    .contains(point)
                                    .then(|| quad[0].color.a())
                            })
                        }
                        _ => None,
                    });
                    assert_eq!(
                        alpha.unwrap_or(0),
                        selection.coverage_u8((x, y)).div_ceil(3),
                        "wrong tint opacity at ({x}, {y}) for {selection:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn selection_tools_commit_soft_masks_that_fill_and_move_with_partial_alpha() -> io::Result<()> {
    let ctx = egui::Context::default();
    let size = (24, 24);
    let mut app = App::new(&ctx, Document::new(size.0, size.1)?);
    let color = Pixel([90, 60, 30, 255]);
    app.tool_settings.selection_feather = 100;
    let candidates = [
        Selection::new(Shape::Rectangle, (7, 7), (14, 14)),
        Selection::new(Shape::Ellipse, (7, 7), (14, 14)),
        Selection::lasso(size, &[(7, 7), (14, 7), (14, 14), (7, 14)])?,
        Selection::wand(
            size,
            (7, 7),
            0,
            AlphaMatchMode::Premultiplied,
            true,
            |(x, y)| {
                if (7..=14).contains(&x) && (7..=14).contains(&y) {
                    color
                } else {
                    Pixel::default()
                }
            },
        )?,
    ];
    for candidate in candidates {
        let point = (10, 15);
        assert_eq!(candidate.coverage_u8(point), 0);
        let preview = app.selection_candidate(candidate.clone(), Combine::Replace)?;
        app.commit_selection_with(Ok(candidate), Combine::Replace, "Seleção");
        let editor = &mut app.tab_mut().editor;
        assert_eq!(editor.selection.as_ref(), Some(&preview));
        let coverage = preview.coverage_u8(point);
        assert!((1..255).contains(&coverage));
        assert!(editor.fill_selection(color, "Preencher seleção")?);
        assert_eq!(
            editor.document.pixel(0, point.0, point.1).unwrap().0[3],
            coverage
        );
        assert!(editor.undo()?);
        let mut translate = geometry::Affine::centered(size);
        translate.shift = (1.0, 2.0);
        editor.transform_mask(translate)?;
        assert_eq!(
            editor
                .selection
                .as_ref()
                .unwrap()
                .coverage_u8((point.0 + 1, point.1 + 2)),
            coverage,
        );
        assert!(editor.undo()?);
        assert_eq!(editor.selection.as_ref(), Some(&preview));
    }
    Ok(())
}

#[test]
fn click_outside_or_escape_deselects_and_bucket_click_fills() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(100, 100)?);
    drv.step();
    drv.step();
    // The middle of the image.
    let center = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect
        .center();
    let click = |drv: &mut TestDriver| {
        drv.run(
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(center)],
        );
        drv.click(center, PointerButton::Primary, egui::Modifiers::NONE);
    };
    let selection = Selection::new(Shape::Rectangle, (0, 0), (4, 4));
    for tool in [
        Tool::Pan,
        Tool::Brush,
        Tool::Wand,
        Tool::Select(Shape::Rectangle),
        Tool::Bucket,
    ] {
        drv.app.activate_tool(tool);
        drv.app
            .tab_mut()
            .editor
            .set_selection(Some(selection.clone()), "Seleção");
        click(&mut drv);
        assert!(drv.app.tab().editor.selection.is_none(), "{}", tool.label());
        assert!(
            !drv.app.tab().editor.has_unsaved_edits(),
            "{}",
            tool.label()
        );
    }

    drv.app
        .tab_mut()
        .editor
        .set_selection(Some(selection), "Seleção");
    drv.send_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(drv.app.tab().editor.selection.is_none());
    drv.app.activate_tool(Tool::Bucket);
    click(&mut drv);
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 0, 0),
        Some(drv.app.palette.primary())
    );
    Ok(())
}

#[test]
fn floating_paste_commits_after_shift_and_constrains_square() -> io::Result<()> {
    let context = egui::Context::default();
    let mut app = App::new(&context, Document::new(8, 8)?);
    let red = Pixel([220, 40, 40, 255]);
    app.clipboard.put(clipboard::Image {
        size: (2, 2),
        origin: (1, 1),
        pixels: vec![red; 4],
    });
    app.paste_from_clipboard(false, 8192);
    assert!(
        app.tab()
            .session
            .as_ref()
            .is_some_and(ActiveSession::is_transform)
    );
    app.tab_mut()
        .session
        .as_mut()
        .and_then(ActiveSession::as_transform_mut)
        .unwrap()
        .affine
        .shift = (3.0, 2.0);
    app.commit_active_session();
    assert_eq!(app.tab().editor.document.pixel(0, 4, 3), Some(red));
    assert_eq!(
        app.tab().editor.document.pixel(0, 1, 1),
        Some(Pixel::default())
    );
    assert_eq!(constrain_square_point((2, 2), (6, 4), (8, 8)), (6, 6));
    Ok(())
}

#[test]
fn selection_keyboard_events_fill_and_delete() -> io::Result<()> {
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, Document::new(4, 4)?);
    app.tab_mut().editor.set_selection(
        Some(Selection::new(Shape::Rectangle, (0, 0), (1, 1))),
        "Seleção retangular",
    );
    for (key, expected) in [
        (egui::Key::Backspace, app.palette.primary()),
        (egui::Key::Delete, Pixel::default()),
    ] {
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            for command in app.shortcuts.commands(ctx, false) {
                app.execute_command(ctx, command);
            }
        });
        assert_eq!(app.tab().editor.document.pixel(0, 0, 0), Some(expected));
        assert_eq!(
            app.tab().editor.document.pixel(0, 2, 2),
            Some(Pixel::default())
        );
    }
    Ok(())
}

#[test]
fn a_soft_cut_pasted_onto_a_new_layer_looks_as_before() -> io::Result<()> {
    for into_added_layer in [true, false] {
        let context = egui::Context::default();
        let mut document = Document::new(8, 8)?;
        document.fill_layer(0, Pixel([220, 40, 40, 255]))?;
        let mut app = App::new(&context, document);
        app.tab_mut().editor.selection = Some(Selection::from_coverage((8, 8), |(x, y)| {
            (x * 32 + y) as u8
        })?);
        let before = app.tab().editor.document.composite()?;
        app.copy_to_clipboard(false, true);
        assert_ne!(app.tab().editor.document.composite()?, before);
        if into_added_layer {
            app.execute_command(&context, Command::AddLayer);
            app.paste_from_clipboard(false, 8192);
            app.commit_active_session();
        } else {
            app.paste_from_clipboard(true, 8192);
        }
        let editor = &app.tab().editor;
        assert_eq!(editor.document.composite()?, before, "{into_added_layer}");
        assert_eq!(
            editor.document.layer_blend_mode(2),
            Some(openpaintr_core::BlendMode::Merge)
        );
    }
    Ok(())
}

#[test]
fn paste_larger_image_prompts_expands_or_keeps_according_to_setting() -> io::Result<()> {
    use crate::app_settings::PasteResizeBehavior;

    let mut drv = TestDriver::new(Document::new(8, 8)?);
    let blue = Pixel([30, 80, 220, 255]);

    // Smaller image never prompts even when set to Ask.
    drv.app.settings.paste_resize = PasteResizeBehavior::Ask;
    drv.app.clipboard.put(clipboard::Image {
        size: (4, 4),
        origin: (0, 0),
        pixels: vec![blue; 16],
    });
    drv.app.paste_from_clipboard(false, 8192);
    assert!(drv.app.paste_resize_dialog.is_none());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (8, 8));
    drv.app.commit_active_session();

    // Larger image with Ask opens the confirmation modal without resizing yet.
    let large = || clipboard::Image {
        size: (16, 12),
        origin: (0, 0),
        pixels: vec![blue; 16 * 12],
    };
    drv.app.clipboard.put(large());
    drv.app.paste_from_clipboard(false, 8192);
    assert!(drv.app.paste_resize_dialog.is_some());
    assert!(drv.app.has_modal_open());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (8, 8));

    // Rendering the modal and pressing Escape cancels without changing settings or canvas.
    drv.step();
    drv.send_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(drv.app.paste_resize_dialog.is_none());
    assert_eq!(drv.app.settings.paste_resize, PasteResizeBehavior::Ask);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (8, 8));

    // Keep: pastes larger image without expanding or prompting.
    drv.app.settings.paste_resize = PasteResizeBehavior::Keep;
    drv.app.clipboard.put(large());
    drv.app.paste_from_clipboard(true, 8192);
    assert!(drv.app.paste_resize_dialog.is_none());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (8, 8));
    assert!(drv.app.tab_mut().editor.undo()?);

    // Expand: expands canvas automatically for both Paste into New Layer and Paste.
    drv.app.settings.paste_resize = PasteResizeBehavior::Expand;
    drv.app.clipboard.put(large());
    drv.app.paste_from_clipboard(true, 8192);
    assert!(drv.app.paste_resize_dialog.is_none());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (16, 12));
    assert_eq!(drv.app.tab().editor.document.pixel(1, 15, 11), Some(blue));
    // Single undo restores the 8x8 canvas.
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (8, 8));

    drv.app.clipboard.put(large());
    drv.app.paste_from_clipboard(false, 8192);
    assert!(drv.app.paste_resize_dialog.is_none());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (16, 12));
    drv.app.commit_active_session();
    assert_eq!(drv.app.tab().editor.document.pixel(0, 15, 11), Some(blue));
    // As in Paint.NET, the expansion is its own step: undoing the paste
    // keeps it, and undoing the paste's selection then restores the canvas.
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (16, 12));
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 15, 11),
        Some(Pixel::default())
    );
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (16, 12));
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (8, 8));

    // Beyond the canvas limit, neither prompt nor expansion: the image is
    // pasted as it is, and a notice says why.
    for behavior in PasteResizeBehavior::ALL {
        drv.app.settings.paste_resize = behavior;
        drv.app.clipboard.put(large());
        drv.app.paste_from_clipboard(false, 12);
        assert!(drv.app.paste_resize_dialog.is_none());
        assert_eq!(drv.app.tab().editor.document.dimensions(), (8, 8));
        assert!(matches!(
            drv.app.tab().session,
            Some(ActiveSession::Transform(_))
        ));
        drv.app.commit_active_session();
        assert!(drv.app.tab_mut().editor.undo()?);
    }
    Ok(())
}

#[test]
fn cached_mask_overlay_matches_across_frames_and_invalidates_on_change() -> io::Result<()> {
    let ctx = egui::Context::default();
    let canvas = Rect::from_min_size(pos2(-6.0, -4.0), vec2(24.0, 24.0));
    let clip = Rect::from_min_size(pos2(0.0, 0.0), vec2(18.0, 16.0));
    let mut selection = Selection::lasso((24, 24), &[(4, 4), (19, 4), (19, 19), (4, 19)])?;
    let render = |sel: &Selection, zoom: f32| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(clip),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx
                    .layer_painter(egui::LayerId::background())
                    .with_clip_rect(clip);
                paint_selection_overlay(&painter, canvas, zoom, (24, 24), sel);
            },
        )
    };
    let line_segments = |out: &egui::FullOutput| -> Vec<([egui::Pos2; 2], egui::Color32)> {
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::LineSegment { points, stroke } => Some((*points, stroke.color)),
                _ => None,
            })
            .collect()
    };

    // Panned viewport (`start = (6, 4)`) hits the cache on the second frame with
    // identical shapes.
    let first = render(&selection, 1.0);
    let second = render(&selection, 1.0);
    assert_eq!(line_segments(&first), line_segments(&second));
    assert!(!line_segments(&first).is_empty());

    // A distinct `Arc<Mask>` under the exact same key must invalidate and redraw.
    let other_mask = Selection::lasso((24, 24), &[(8, 8), (15, 8), (15, 15), (8, 15)])?;
    let other = render(&other_mask, 1.0);
    assert_ne!(line_segments(&first), line_segments(&other));

    // Inverting and zooming must also invalidate.
    selection.inverted = true;
    let inverted = render(&selection, 1.0);
    assert_ne!(line_segments(&first), line_segments(&inverted));

    let zoomed = render(&selection, 2.0);
    assert_ne!(line_segments(&inverted), line_segments(&zoomed));
    Ok(())
}
