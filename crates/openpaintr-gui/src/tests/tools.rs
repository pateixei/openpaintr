//! Tools, gestures, and tool options.

use super::*;

#[test]
fn dragging_a_shape_uploads_only_what_it_covers() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(2048, 1440)?);
    driver.step();
    let mut session = ShapeSession::new(
        vec2(100.0, 100.0),
        vec2(160.0, 140.0),
        Pixel([200, 0, 0, 255]),
        Pixel([0, 200, 0, 255]),
        ShapeParams {
            thickness: 3,
            ..ShapeParams::default()
        },
    );
    // The sizes of the uploads to the document texture in one frame.
    let uploads = |driver: &mut TestDriver| -> Vec<[usize; 2]> {
        driver.app.tab_mut().editor.mark_full_refresh();
        let output = driver.step();
        let texture = driver.app.tab().image.as_ref().expect("texture").id();
        output
            .textures_delta
            .set
            .iter()
            .filter(|(id, _)| *id == texture)
            .map(|(_, delta)| delta.image.size())
            .collect()
    };
    driver.app.tab_mut().session = Some(ActiveSession::Shape(session.clone()));
    // The first preview frame covers the canvas.
    assert_eq!(uploads(&mut driver), [[2048, 1440]]);
    for step in 1..=5_u16 {
        // Each move covers the old and the new 61 x 41 box, plus the
        // outline and its antialiasing.
        session.nudge(10.0, 4.0);
        driver.app.tab_mut().session = Some(ActiveSession::Shape(session.clone()));
        let sizes = uploads(&mut driver);
        assert_eq!(sizes.len(), 1, "{step}");
        let [width, height] = sizes[0];
        assert!(
            (71..=82).contains(&width) && (45..=56).contains(&height),
            "{width} x {height}"
        );
    }
    // Ending the session redraws the canvas.
    driver.app.tab_mut().session = None;
    assert_eq!(uploads(&mut driver), [[2048, 1440]]);
    Ok(())
}

#[test]
fn transform_keyboard_arrows_nudge_and_enter_commits() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(20, 20)?);
    let red = Pixel([220, 40, 40, 255]);
    drv.app.tab_mut().editor.document.set_pixel(0, 2, 2, red)?;
    drv.app.tab_mut().editor.set_selection(
        Some(Selection::new(Shape::Rectangle, (2, 2), (2, 2))),
        "Seleção retangular",
    );
    drv.app.execute_command(&drv.ctx, Command::MovePixels);
    assert!(
        drv.app
            .tab()
            .session
            .as_ref()
            .is_some_and(ActiveSession::is_transform)
    );

    drv.send_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    drv.send_key(egui::Key::ArrowDown, egui::Modifiers::CTRL);
    assert_eq!(
        drv.app
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_transform)
            .unwrap()
            .affine
            .shift,
        (1.0, 10.0)
    );
    drv.send_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(drv.app.tab().session.is_none());
    assert_eq!(drv.app.tab().editor.document.pixel(0, 3, 12), Some(red));
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 2, 2),
        Some(Pixel::default())
    );

    drv.app.tab_mut().editor.set_selection(
        Some(Selection::new(Shape::Rectangle, (3, 12), (3, 12))),
        "Seleção retangular",
    );
    drv.app.execute_command(&drv.ctx, Command::MovePixels);
    drv.send_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    drv.send_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(drv.app.tab().session.is_none());
    assert_eq!(drv.app.tab().editor.document.pixel(0, 3, 12), Some(red));

    // Primary mouse click on the canvas commits the transform
    drv.app.execute_command(&drv.ctx, Command::MovePixels);
    drv.app
        .tab_mut()
        .session
        .as_mut()
        .and_then(ActiveSession::as_transform_mut)
        .unwrap()
        .nudge(2.0, 0.0);
    let center = pos2(640.0, 400.0);
    drv.run(
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(center)],
    );
    drv.click(center, PointerButton::Primary, egui::Modifiers::NONE);
    assert!(drv.app.tab().session.is_none());
    assert_eq!(drv.app.tab().editor.document.pixel(0, 5, 12), Some(red));
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 3, 12),
        Some(Pixel::default())
    );

    // Escape cancels floating paste and also reverts the paste selection
    drv.app.tab_mut().editor.set_selection(None, "Limpar");
    drv.app.clipboard.put(clipboard::Image {
        size: (2, 2),
        origin: (0, 0),
        pixels: vec![Pixel([0, 200, 0, 255]); 4],
    });
    drv.app.paste_from_clipboard(false, 8192);
    assert!(
        drv.app
            .tab()
            .session
            .as_ref()
            .is_some_and(ActiveSession::is_transform)
    );
    assert!(drv.app.tab().editor.selection.is_some());
    drv.send_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(drv.app.tab().session.is_none());
    assert!(drv.app.tab().editor.selection.is_none());
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 0, 0),
        Some(Pixel::default())
    );
    Ok(())
}

#[test]
fn tolerance_is_shared_across_wand_bucket_and_recolor_with_alpha_modes() -> io::Result<()> {
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, Document::new(8, 8)?);
    let trans_red = Pixel([255, 0, 0, 0]);
    let trans_blue = Pixel([0, 0, 255, 0]);
    let soft_blue = Pixel([40, 80, 200, 255]);
    let near_soft_blue = Pixel([58, 94, 212, 255]);
    app.tab_mut()
        .editor
        .document
        .set_pixel(0, 0, 0, trans_red)?;
    app.tab_mut()
        .editor
        .document
        .set_pixel(0, 1, 0, trans_blue)?;
    app.tab_mut()
        .editor
        .document
        .set_pixel(0, 3, 3, soft_blue)?;
    app.tab_mut()
        .editor
        .document
        .set_pixel(0, 5, 5, near_soft_blue)?;

    // 0% tolerance distinguishes Straight vs Premultiplied on zero-alpha pixels
    app.tool_settings.color_tolerance = 0;
    app.tool_settings.alpha_match = AlphaMatchMode::Premultiplied;
    let wand_premul = app.wand((0, 0), true)?;
    assert!(wand_premul.contains((1, 0)));

    app.tool_settings.alpha_match = AlphaMatchMode::Straight;
    let wand_straight = app.wand((0, 0), true)?;
    assert!(!wand_straight.contains((1, 0)));

    // Shared tolerance governs global bucket fill and composite sampling
    app.tool_settings.color_tolerance = 20;
    app.palette.set_primary(Pixel([20, 200, 60, 255]));
    app.bucket_fill((3, 3), app.palette.primary(), false);
    assert_eq!(
        app.tab().editor.document.pixel(0, 5, 5),
        Some(app.palette.primary())
    );
    assert!(app.tab_mut().editor.undo()?);

    // Shared tolerance governs Recolor stroke and preserves shading
    let tol = app.tool_settings.color_tolerance;
    let alpha_mode = app.tool_settings.alpha_match;
    let aa_mode = app.settings.antialiasing;
    app.tab_mut().editor.begin_stroke_with(
        StrokeSpec::Recolor {
            target: soft_blue,
            replacement: Pixel([200, 80, 40, 255]),
            tolerance_pct: tol,
            alpha_mode,
            hardness: 100,
            spacing: 15,
        },
        4,
        aa_mode,
    );
    app.tab_mut().editor.draw_to(Some((5, 5)));
    app.tab_mut().editor.finish_stroke();
    let recolored = app.tab().editor.document.pixel(0, 5, 5).unwrap();
    assert_ne!(recolored, near_soft_blue);
    assert_eq!(recolored.0[0], 218);
    assert!(app.tab_mut().editor.undo()?);
    assert_eq!(
        app.tab().editor.document.pixel(0, 5, 5),
        Some(near_soft_blue)
    );
    Ok(())
}

#[test]
fn eyedropper_samples_layer_or_composite_and_clone_stamp_copies_with_undo() -> io::Result<()> {
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, Document::new(16, 16)?);
    let green = Pixel([30, 180, 70, 255]);
    let yellow = Pixel([240, 220, 40, 255]);
    app.tab_mut().editor.document.fill_layer(0, green)?;
    app.tab_mut().editor.add_layer()?;
    app.tab_mut().editor.document.set_pixel(1, 2, 2, yellow)?;

    // Composite vs layer sampling
    let comp = app.tab().editor.document.composite()?;
    assert_eq!(comp[10 * 16 + 10], green);
    assert_eq!(
        app.tab().editor.document.pixel(1, 10, 10),
        Some(Pixel::default())
    );
    // Clone stamp from layer 1 pixel (2, 2) to (8, 8)
    let aa_mode = app.settings.antialiasing;
    app.tab_mut().editor.begin_stroke_with(
        StrokeSpec::Clone {
            offset: (-6, -6),
            blend: StrokeBlend::Normal,
            hardness: 100,
            spacing: 15,
        },
        3,
        aa_mode,
    );
    app.tab_mut().editor.draw_to(Some((8, 8)));
    app.tab_mut().editor.finish_stroke();
    assert_eq!(app.tab().editor.document.pixel(1, 8, 8), Some(yellow));
    assert!(app.tab_mut().editor.undo()?);
    assert_eq!(
        app.tab().editor.document.pixel(1, 8, 8),
        Some(Pixel::default())
    );
    Ok(())
}

#[test]
fn tool_params_share_blend_pattern_and_outline_thickness() -> io::Result<()> {
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, Document::new(8, 8)?);
    assert_eq!(
        app.tool_settings.gradient_params(),
        GradientParams::default()
    );
    assert_eq!(
        app.tool_settings.line_curve_params(),
        LineCurveParams::default()
    );
    assert_eq!(app.tool_settings.shape_params(), ShapeParams::default());
    assert_eq!(app.tool_settings.text_params(), TextParams::default());

    app.tool_settings.set_shape_params(ShapeParams {
        thickness: 7,
        pattern: FillPattern::ALL[1],
        blend: StrokeBlend::Overwrite,
        corner_radius: 3.0,
        ..app.tool_settings.shape_params()
    });
    assert_eq!(app.tool_settings.line_curve_params().thickness, 7);
    assert_eq!(
        app.tool_settings.line_curve_params().blend,
        StrokeBlend::Overwrite
    );
    assert_eq!(
        app.tool_settings.gradient_params().blend,
        StrokeBlend::Overwrite
    );
    assert_eq!(
        app.tool_settings.text_params().blend,
        StrokeBlend::Overwrite
    );
    assert_eq!(app.tool_settings.fill_pattern, FillPattern::ALL[1]);
    assert_eq!(app.tool_settings.shape_params().corner_radius, 3.0);

    app.tool_settings.set_line_curve_params(LineCurveParams {
        thickness: 4,
        blend: StrokeBlend::Normal,
        ..app.tool_settings.line_curve_params()
    });
    assert_eq!(app.tool_settings.shape_params().thickness, 4);
    assert_eq!(app.tool_settings.shape_params().blend, StrokeBlend::Normal);
    assert_eq!(app.tool_settings.shape_params().corner_radius, 3.0);
    Ok(())
}

#[test]
fn interactive_gradient_line_shape_freeform_and_text_commit_cancel_undo() -> io::Result<()> {
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, Document::new(64, 48)?);
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
    let send_events = |app: &mut App, events| {
        let input = egui::RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.ui_frame(ctx));
    };
    let key_evt = |key: egui::Key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };

    // Gradient: Esc cancels, Enter commits
    app.activate_tool(Tool::Gradient);
    let grad_params = GradientParams {
        shape: GradientShape::Linear,
        repeat: GradientRepeat::None,
        channel_mode: GradientChannelMode::Colors,
        dither: false,
        blend: StrokeBlend::Overwrite,
    };
    app.tab_mut().session = Some(ActiveSession::Gradient(GradientSession::new(
        vec2(4.0, 4.0),
        vec2(50.0, 4.0),
        Pixel([200, 40, 40, 255]),
        Pixel([40, 40, 200, 255]),
        false,
        grad_params,
    )));
    send_events(&mut app, vec![key_evt(egui::Key::Escape)]);
    assert!(app.tab().session.is_none());
    assert_eq!(
        app.tab().editor.document.pixel(0, 10, 4),
        Some(Pixel::default())
    );

    app.tab_mut().session = Some(ActiveSession::Gradient(GradientSession::new(
        vec2(4.0, 4.0),
        vec2(50.0, 4.0),
        Pixel([200, 40, 40, 255]),
        Pixel([40, 40, 200, 255]),
        false,
        grad_params,
    )));
    send_events(&mut app, vec![key_evt(egui::Key::Enter)]);
    assert!(app.tab().session.is_none());
    assert_ne!(
        app.tab().editor.document.pixel(0, 25, 20),
        Some(Pixel::default())
    );
    assert!(app.tab_mut().editor.undo()?);

    // Line / Curve commits SSAA pixels + undo
    app.activate_tool(Tool::LineCurve);
    app.tab_mut().session = Some(ActiveSession::LineCurve(LineCurveSession::new(
        vec2(6.0, 10.0),
        vec2(54.0, 38.0),
        Pixel([20, 20, 20, 255]),
        LineCurveParams {
            kind: CurveKind::CubicBezier,
            thickness: 3,
            dash: DashPreset::Solid,
            start_cap: LineCapStyle::Flat,
            end_cap: LineCapStyle::ArrowFilled,
            blend: StrokeBlend::Normal,
        },
    )));
    send_events(&mut app, vec![key_evt(egui::Key::Enter)]);
    assert!(app.tab().session.is_none());
    assert!(app.tab_mut().editor.undo()?);

    // Shape Freeform commits + undo
    let mut freeform = ShapeSession::new(
        vec2(8.0, 8.0),
        vec2(40.0, 40.0),
        Pixel([10, 10, 10, 255]),
        Pixel([180, 90, 220, 255]),
        ShapeParams {
            kind: ShapeKind::Freeform,
            fill_mode: ShapeFillMode::Both,
            thickness: 2,
            corner_radius: 8.0,
            pattern: FillPattern::Solid,
            blend: StrokeBlend::Normal,
        },
    );
    freeform.set_creation_bounds(vec2(8.0, 8.0), vec2(40.0, 12.0), false);
    freeform.set_creation_bounds(vec2(8.0, 8.0), vec2(26.0, 40.0), false);
    app.tab_mut().session = Some(ActiveSession::Shape(freeform));
    send_events(&mut app, vec![key_evt(egui::Key::Enter)]);
    assert!(app.tab().session.is_none());
    assert_ne!(
        app.tab().editor.document.pixel(0, 20, 20),
        Some(Pixel::default())
    );
    assert!(app.tab_mut().editor.undo()?);

    // Text: Event::Text("Oi") + Enter commits SSAA glyphs without triggering tool shortcuts
    app.activate_tool(Tool::Text);
    app.tab_mut().session = Some(ActiveSession::Text(TextSession::new(
        vec2(4.0, 4.0),
        Pixel([25, 25, 25, 255]),
        TextParams {
            family: text_tool::DEFAULT_FAMILY.into(),
            size_px: 28.0,
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            align: TextAlign::Left,
            blend: StrokeBlend::Normal,
        },
    )));
    send_events(&mut app, vec![egui::Event::Text("bt".into())]);
    assert_eq!(app.tool, Tool::Text);
    assert_eq!(
        app.tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_text)
            .unwrap()
            .text,
        "bt"
    );
    send_events(&mut app, vec![key_evt(egui::Key::Enter)]);
    assert!(app.tab().session.is_none());
    let any_ink = (0..48)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .any(|(x, y)| app.tab().editor.document.pixel(0, x, y).unwrap().0[3] > 0);
    assert!(any_ink);
    assert!(app.tab_mut().editor.undo()?);
    Ok(())
}

#[test]
fn wheel_gesture_adjusts_pixel_widths_and_the_active_vector_preview() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(64, 48)?);
    drv.app.tab_mut().zoom = Some(2.0);
    let no_modifiers = egui::Modifiers::NONE;
    drv.step();
    drv.step();
    let pointer = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .unwrap()
        .rect
        .center();
    let wheel = |drv: &mut TestDriver, lines, modifiers| {
        drv.run(
            modifiers,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, lines),
                modifiers,
            }],
        )
    };
    let assert_preview = |output: egui::FullOutput, radius, fill| {
        assert_eq!(output.platform_output.cursor_icon, egui::CursorIcon::None);
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Circle(circle) if circle.center == pointer
                && circle.radius == radius
                && circle.fill == fill
                && circle.stroke.color == Color32::WHITE
        )));
    };
    let crosshair = |output: egui::FullOutput| {
        assert_eq!(
            output.platform_output.cursor_icon,
            egui::CursorIcon::Crosshair
        );
    };
    let outline = Color32::TRANSPARENT;
    let resize = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
    drv.app.activate_tool(Tool::Brush);
    crosshair(drv.run(no_modifiers, vec![egui::Event::PointerMoved(pointer)]));
    assert_preview(drv.run(resize, vec![]), 12.0, outline);
    for tool in [Tool::Brush, Tool::Eraser, Tool::CloneStamp, Tool::Recolor] {
        drv.app.activate_tool(tool);
        drv.app.tool_settings.diameter = 12;
        assert_preview(wheel(&mut drv, 1.0, resize), 13.0, outline);
        assert_eq!(drv.app.tool_settings.diameter, 13, "{}", tool.label());
        assert_preview(wheel(&mut drv, -2.0, resize), 11.0, outline);
        assert_eq!(drv.app.tool_settings.diameter, 11, "{}", tool.label());
    }
    crosshair(drv.run(egui::Modifiers::CTRL, vec![]));

    drv.app.activate_tool(Tool::Pencil);
    assert_preview(wheel(&mut drv, -1.0, resize), 1.0, Color32::BLACK);
    assert_eq!(drv.app.tool_settings.pencil_diameter, 1);
    assert_preview(wheel(&mut drv, 4.0, resize), 5.0, outline);
    assert_eq!(drv.app.tool_settings.pencil_diameter, 5);
    assert_eq!(drv.app.tool_settings.diameter, 11);

    drv.app.activate_tool(Tool::LineCurve);
    drv.app.tool_settings.shape_thickness = 9;
    drv.app.tab_mut().session = Some(ActiveSession::LineCurve(LineCurveSession::new(
        vec2(10.0, 18.0),
        vec2(40.0, 18.0),
        drv.app.palette.primary(),
        LineCurveParams {
            kind: CurveKind::CubicBezier,
            thickness: 2,
            dash: DashPreset::Solid,
            start_cap: LineCapStyle::Flat,
            end_cap: LineCapStyle::Flat,
            blend: StrokeBlend::Normal,
        },
    )));
    let zoom = drv.app.tab().zoom;
    assert_preview(wheel(&mut drv, 8.0, resize), 10.0, outline);
    assert_eq!(drv.app.tool_settings.shape_thickness, 10);
    assert_eq!(
        *drv.app
            .tab_mut()
            .session
            .as_mut()
            .unwrap()
            .stroke_size_target()
            .unwrap(),
        10
    );
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 20, 21),
        Some(Pixel::default())
    );
    assert_eq!(drv.app.tab().zoom, zoom);
    drv.app.commit_active_session();
    assert_ne!(
        drv.app.tab().editor.document.pixel(0, 20, 21),
        Some(Pixel::default())
    );

    drv.app.activate_tool(Tool::DrawShape);
    drv.app.tab_mut().session = Some(ActiveSession::Shape(ShapeSession::new(
        vec2(10.0, 10.0),
        vec2(40.0, 40.0),
        drv.app.palette.primary(),
        drv.app.palette.secondary(),
        ShapeParams {
            kind: ShapeKind::Freeform,
            fill_mode: ShapeFillMode::Both,
            thickness: 10,
            corner_radius: 0.0,
            pattern: FillPattern::Solid,
            blend: StrokeBlend::Normal,
        },
    )));
    assert_preview(
        wheel(&mut drv, 100.0, resize),
        MAX_OUTLINE_THICKNESS as f32,
        outline,
    );
    assert_eq!(drv.app.tool_settings.shape_thickness, MAX_OUTLINE_THICKNESS);
    assert_eq!(
        *drv.app
            .tab_mut()
            .session
            .as_mut()
            .unwrap()
            .stroke_size_target()
            .unwrap(),
        MAX_OUTLINE_THICKNESS
    );

    drv.app.activate_tool(Tool::Bucket);
    drv.run(resize, vec![]);
    crosshair(wheel(&mut drv, 1.0, resize));
    assert_eq!(drv.app.tool_settings.diameter, 11);
    assert_eq!(drv.app.tab().zoom, zoom);
    wheel(&mut drv, 1.0, egui::Modifiers::CTRL);
    assert!(drv.app.tab().zoom > zoom);

    drv.app.activate_tool(Tool::Brush);
    drv.app.tab_mut().zoom = zoom;
    drv.app.shortcuts.mouse =
        mouse_shortcuts::MouseBindings::compile(&std::collections::BTreeMap::from([(
            MouseAction::WheelStrokeSize.id().into(),
            vec!["Alt+WheelX".into()],
        )]))
        .map_err(io::Error::other)?;
    crosshair(drv.run(resize, vec![]));
    assert_preview(drv.run(egui::Modifiers::ALT, vec![]), 11.0, outline);
    crosshair(drv.step());
    let outside_canvas = drv.run(
        egui::Modifiers::ALT,
        vec![egui::Event::PointerMoved(pos2(20.0, pointer.y))],
    );
    assert_ne!(
        outside_canvas.platform_output.cursor_icon,
        egui::CursorIcon::None
    );
    Ok(())
}

#[test]
fn zoom_marquee_and_selection_relocate_mouse_bindings_exist_in_both_profiles() {
    let shortcuts = Shortcuts::default();
    assert_eq!(
        MouseAction::ZoomMarquee.defaults(shortcuts::Base::PaintNet),
        &["Left"]
    );
    assert_eq!(
        MouseAction::ZoomScrubby.defaults(shortcuts::Base::Adobe),
        &["Left"]
    );
    assert_eq!(
        MouseAction::SelectionRelocate.defaults(shortcuts::Base::PaintNet),
        &["Right"]
    );
    assert_eq!(
        MouseAction::SelectionRelocate.defaults(shortcuts::Base::Adobe),
        &["Space+Left"]
    );
    let _ = shortcuts.hint(Command::Text);
}

#[test]
fn ctrl_double_click_bottom_right_enters_canvas_resize_and_commits_or_cancels() -> io::Result<()> {
    let mut doc = Document::new(100, 80)?;
    let red = Pixel([200, 40, 40, 255]);
    doc.fill_layer(0, red)?;
    let mut drv = TestDriver::new(doc);

    drv.step();
    drv.step();
    let canvas_rect = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .unwrap()
        .rect;
    let corner = canvas_rect.right_bottom();

    // Ctrl + Double-Click on bottom-right corner enters interactive canvas resize mode
    for _ in 0..2 {
        drv.click(corner, PointerButton::Primary, egui::Modifiers::CTRL);
    }
    assert!(
        drv.app
            .tab()
            .session
            .as_ref()
            .is_some_and(|s| s.as_canvas_resize().is_some())
    );
    assert_eq!(
        drv.app
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
            .unwrap()
            .preview_size,
        (100, 80)
    );

    // Dragging bottom-right corner outward updates preview_size; Esc cancels
    let expanded = canvas_rect.min + vec2(130.0, 100.0);
    drv.drag(corner, expanded);
    assert_eq!(
        drv.app
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
            .unwrap()
            .preview_size,
        (130, 100)
    );
    drv.send_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(drv.app.tab().session.is_none());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (100, 80));

    // Let egui's multi-click streak reset before starting a fresh Ctrl + Double-Click
    for _ in 0..10 {
        drv.step();
    }

    // Re-enter via Ctrl + Double-Click, shrink canvas, and confirm with Ctrl rising edge
    for _ in 0..2 {
        drv.click(corner, PointerButton::Primary, egui::Modifiers::CTRL);
    }
    // Release initial Ctrl: must remain in resize mode
    drv.step();
    assert!(
        drv.app
            .tab()
            .session
            .as_ref()
            .is_some_and(|s| s.as_canvas_resize().is_some())
    );

    let shrunk = canvas_rect.min + vec2(60.0, 60.0);
    drv.drag(corner, shrunk);
    assert_eq!(
        drv.app
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
            .unwrap()
            .preview_size,
        (60, 60)
    );
    // Pressing Ctrl confirms the new canvas size and pushes one Undo step
    drv.run(egui::Modifiers::CTRL, Vec::new());
    assert!(drv.app.tab().session.is_none());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (60, 60));
    assert_eq!(drv.app.tab().editor.document.pixel(0, 10, 10), Some(red));
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (100, 80));

    // Enter key also confirms a canvas resize
    drv.app.tab_mut().session = Some(ActiveSession::CanvasResize(CanvasResizeSession {
        original: (100, 80),
        preview_size: (110, 90),
        dragging: None,
        prev_ctrl: false,
    }));
    drv.send_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(drv.app.tab().session.is_none());
    assert_eq!(drv.app.tab().editor.document.dimensions(), (110, 90));
    Ok(())
}

#[test]
fn hand_pan_and_wheel_clamp_without_flicker_and_allow_overscroll() -> io::Result<()> {
    let ctx = egui::Context::default();
    let doc = Document::new(640, 480)?;
    let mut app = App::new(&ctx, doc);
    app.tool = Tool::Pan;
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
    let mut time = 0.0_f64;
    let mut run = |app: &mut App, events| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            events,
            ..Default::default()
        };
        time += 0.016;
        ctx.run(input, |ctx| app.ui_frame(ctx))
    };

    let _ = run(&mut app, Vec::new());
    let texture_id = app.tab().image.as_ref().unwrap().id();
    let painted_canvas = |output: egui::FullOutput| {
        output
            .shapes
            .into_iter()
            .find_map(|shape| match shape.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture_id => {
                    Some(mesh.calc_bounds())
                }
                _ => None,
            })
            .expect("painted canvas")
    };
    let initial_rect = painted_canvas(run(&mut app, Vec::new()));
    let start = initial_rect.center();
    let _ = run(
        &mut app,
        vec![egui::Event::PointerMoved(start - vec2(80.0, 30.0))],
    );

    // Dragging with Hand tool pans even when the 640x480 canvas fits inside the viewport.
    let pressed = run(
        &mut app,
        vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert_eq!(painted_canvas(pressed), initial_rect);
    assert_eq!(painted_canvas(run(&mut app, Vec::new())), initial_rect);
    for delta in [vec2(10.0, 6.0), vec2(25.0, 18.0), vec2(40.0, 30.0)] {
        let rect = painted_canvas(run(
            &mut app,
            vec![egui::Event::PointerMoved(start + delta)],
        ));
        assert_eq!(rect, initial_rect.translate(delta));
        assert_eq!(painted_canvas(run(&mut app, Vec::new())), rect);
    }
    let dragged = start + vec2(40.0, 30.0);
    let _ = run(
        &mut app,
        vec![egui::Event::PointerButton {
            pos: dragged,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    let _ = run(&mut app, Vec::new());
    let panned_rect = ctx.read_response(egui::Id::new(CANVAS_ID)).unwrap().rect;
    assert!(
        (panned_rect.min.x - (initial_rect.min.x + 40.0)).abs() < 1.0
            && (panned_rect.min.y - (initial_rect.min.y + 30.0)).abs() < 1.0,
        "expected canvas to pan with overscroll margin: before={:?}, after={:?}",
        initial_rect.min,
        panned_rect.min
    );

    // Scrolling far past the max_offset limit clamps cleanly and never flickers on further input.
    let _ = run(
        &mut app,
        vec![
            egui::Event::PointerMoved(panned_rect.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(-10_000.0, -10_000.0),
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let _ = run(&mut app, Vec::new());
    let clamped_offset = app.tab().view.offset;
    let clamped_rect = ctx.read_response(egui::Id::new(CANVAS_ID)).unwrap().rect;
    // Repeatedly scrolling past the boundary must not overshoot or oscillate on any frame.
    for _ in 0..3 {
        let _ = run(
            &mut app,
            vec![
                egui::Event::PointerMoved(clamped_rect.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(-200.0, -200.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.tab().view.offset, clamped_offset);
        assert_eq!(
            ctx.read_response(egui::Id::new(CANVAS_ID)).unwrap().rect,
            clamped_rect
        );
        let _ = run(&mut app, Vec::new());
        assert_eq!(app.tab().view.offset, clamped_offset);
        assert_eq!(
            ctx.read_response(egui::Id::new(CANVAS_ID)).unwrap().rect,
            clamped_rect
        );
    }
    Ok(())
}

#[test]
fn every_tool_has_its_own_controller() {
    let controllers = [
        Tool::Brush,
        Tool::Pencil,
        Tool::Bucket,
        Tool::Eraser,
        Tool::Eyedropper,
        Tool::CloneStamp,
        Tool::Recolor,
        Tool::Gradient,
        Tool::LineCurve,
        Tool::DrawShape,
        Tool::Text,
        Tool::Select(Shape::Rectangle),
        Tool::Select(Shape::Ellipse),
        Tool::Lasso,
        Tool::Wand,
        Tool::Pan,
        Tool::Zoom,
    ];
    for tool in controllers {
        assert_eq!(tools_controller(tool).tool(), tool);
    }
}

#[test]
fn indicator_shape_draws_and_commits_one_history_entry() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(64, 64)?);
    drv.app.activate_tool(Tool::DrawShape);
    drv.app.tool_settings.shape.kind = ShapeKind::PointingHand;
    drv.step();

    let session = ShapeSession::new(
        vec2(6.0, 12.0),
        vec2(58.0, 52.0),
        Pixel([20, 20, 20, 255]),
        Pixel([230, 140, 40, 255]),
        drv.app.tool_settings.shape_params(),
    );
    drv.app.tab_mut().session = Some(ActiveSession::Shape(session));
    drv.send_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(drv.app.tab().session.is_none());
    let doc = &drv.app.tab().editor.document;
    let painted = (0..64)
        .flat_map(|y| (0..64).map(move |x| doc.pixel(0, x, y)))
        .flatten()
        .any(|p| p.0[3] > 0);
    assert!(painted, "PointingHand must paint pixels on commit");
    assert!(drv.app.tab_mut().editor.undo()?);
    let doc = &drv.app.tab().editor.document;
    let cleared = (0..64)
        .flat_map(|y| (0..64).map(move |x| doc.pixel(0, x, y)))
        .flatten()
        .all(|p| p == Pixel::default());
    assert!(cleared, "single undo must restore original blank layer");
    Ok(())
}

#[test]
fn brush_smaller_at_shape_session_limit_does_not_mutate_brush_diameter() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(32, 32)?);
    drv.app.tool_settings.diameter = 12;
    let session = ShapeSession::new(
        vec2(4.0, 4.0),
        vec2(20.0, 20.0),
        Pixel([255, 0, 0, 255]),
        Pixel([0, 0, 255, 255]),
        ShapeParams {
            thickness: 1,
            ..ShapeParams::default()
        },
    );
    drv.app.tab_mut().session = Some(ActiveSession::Shape(session));
    drv.send_key(egui::Key::OpenBracket, egui::Modifiers::NONE);
    assert_eq!(
        drv.app.tab().session.as_ref().and_then(|s| match s {
            ActiveSession::Shape(s) => Some(s.params.thickness),
            _ => None,
        }),
        Some(1)
    );
    assert_eq!(drv.app.tool_settings.diameter, 12);
    Ok(())
}

#[test]
fn eyedropper_ctrl_right_samples_composite_into_secondary_color() -> io::Result<()> {
    let mut doc = Document::new(32, 32)?;
    doc.fill_layer(0, Pixel([240, 0, 0, 255]))?;
    let top = doc.add_layer("Top")?;
    doc.fill_layer(top, Pixel([0, 0, 240, 128]))?;

    let mut drv = TestDriver::new(doc);
    drv.app.tab_mut().editor.selected = 0;
    drv.app.tool_settings.eyedropper_composite = false;
    drv.app.tool_settings.eyedropper_stay = true;
    drv.app.activate_tool(Tool::Eyedropper);
    let initial_primary = drv.app.palette.primary();
    drv.step();

    let rect = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect;
    let center = rect.center();
    drv.click(center, PointerButton::Secondary, egui::Modifiers::CTRL);

    assert_eq!(drv.app.palette.primary(), initial_primary);
    assert_eq!(
        drv.app.palette.secondary(),
        drv.app.tab().editor.sample_pixel((16, 16), true)
    );
    assert_ne!(drv.app.palette.secondary(), Pixel([240, 0, 0, 255]));
    Ok(())
}

#[test]
fn selection_right_drag_and_adobe_modifiers_do_not_collapse_or_constrain() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(80, 60)?);
    drv.app.activate_tool(Tool::Select(Shape::Rectangle));
    drv.step();
    let rect = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect;
    let zoom = drv.app.tab().display_zoom;
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * zoom;

    let from = at(10.0, 10.0);
    let to = at(50.0, 30.0);
    drv.run(
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(from),
            egui::Event::PointerButton {
                pos: from,
                button: PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    drv.run(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(to)]);
    drv.run(
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(to),
            egui::Event::PointerButton {
                pos: to,
                button: PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let sel = drv
        .app
        .tab()
        .editor
        .selection
        .as_ref()
        .expect("right-drag must create rectangle selection");
    let (min, max) = sel.bounds((80, 60)).expect("bounds");
    assert!(max.0 - min.0 >= 30 && max.1 - min.1 >= 15);

    // Switch to Adobe bindings: Shift+Left is SelectAdd (must not constrain 1:1 square),
    // and Space+Left during selection drag relocates anchor.
    let bindings = crate::mouse_shortcuts::MouseAction::ALL
        .iter()
        .map(|action| {
            (
                action.id().to_owned(),
                action
                    .defaults(crate::shortcuts::Base::Adobe)
                    .iter()
                    .map(|&s| s.to_owned())
                    .collect(),
            )
        })
        .collect();
    drv.app.shortcuts.mouse = crate::mouse_shortcuts::MouseBindings::compile(&bindings).unwrap();

    let s0 = at(20.0, 20.0);
    let s1 = at(60.0, 30.0);
    drv.run(
        egui::Modifiers::SHIFT,
        vec![
            egui::Event::PointerMoved(s0),
            egui::Event::PointerButton {
                pos: s0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::SHIFT,
            },
        ],
    );
    drv.run(egui::Modifiers::SHIFT, vec![egui::Event::PointerMoved(s1)]);
    drv.run(
        egui::Modifiers::SHIFT,
        vec![
            egui::Event::PointerMoved(s1),
            egui::Event::PointerButton {
                pos: s1,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::SHIFT,
            },
        ],
    );
    let (add_min, add_max) = drv
        .app
        .tab()
        .editor
        .selection
        .as_ref()
        .expect("selection")
        .bounds((80, 60))
        .expect("bounds");
    assert_eq!(add_min, (10, 10));
    assert_eq!(add_max.0, 60);
    assert_eq!(add_max.1, 30);

    // Clear selection and relocate via Space+Left while dragging.
    drv.app.tab_mut().editor.selection = None;
    let p0 = at(10.0, 10.0);
    let p1 = at(20.0, 20.0);
    let p2 = at(30.0, 25.0);
    drv.run(
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    drv.run(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(p1)]);
    drv.run(
        egui::Modifiers::NONE,
        vec![
            egui::Event::Key {
                key: egui::Key::Space,
                physical_key: Some(egui::Key::Space),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(p2),
        ],
    );
    drv.run(
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key: egui::Key::Space,
                physical_key: Some(egui::Key::Space),
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let (rel_min, _) = drv
        .app
        .tab()
        .editor
        .selection
        .as_ref()
        .expect("selection")
        .bounds((80, 60))
        .expect("bounds");
    assert!(rel_min.0 > 12 && rel_min.1 > 11, "got {rel_min:?}");
    Ok(())
}

#[test]
fn zoom_keeps_selection_and_scrubby_zoom_is_stationary_when_pointer_is_still() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(64, 64)?);
    drv.app.tab_mut().editor.selection = Some(Selection::new(Shape::Ellipse, (20, 20), (44, 44)));
    drv.app.activate_tool(Tool::Zoom);
    drv.step();
    let rect = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect;
    let zoom = drv.app.tab().display_zoom;
    let outside = rect.min + vec2(2.0, 2.0) * zoom;
    drv.click(outside, PointerButton::Primary, egui::Modifiers::NONE);
    assert!(drv.app.tab().editor.selection.is_some());

    let bindings = crate::mouse_shortcuts::MouseAction::ALL
        .iter()
        .map(|action| {
            (
                action.id().to_owned(),
                action
                    .defaults(crate::shortcuts::Base::Adobe)
                    .iter()
                    .map(|&s| s.to_owned())
                    .collect(),
            )
        })
        .collect();
    drv.app.shortcuts.mouse = crate::mouse_shortcuts::MouseBindings::compile(&bindings).unwrap();
    drv.app.tab_mut().zoom = Some(4.0);
    drv.step();
    let rect = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect;
    let start = rect.min + vec2(32.0, 48.0);
    let moved = start + vec2(40.0, 0.0);
    drv.run(
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    drv.run(
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(moved)],
    );
    // Advance one frame so `place_canvas` applies `tab.zoom` and `scroll_to` from the drag.
    drv.step();
    let z1 = drv.app.tab().display_zoom;
    let s1 = drv.app.tab().view.offset;
    for _ in 0..4 {
        drv.step();
    }
    assert!((drv.app.tab().display_zoom - z1).abs() < 1e-4);
    assert!((drv.app.tab().view.offset - s1).length() < 0.1);
    drv.run(
        egui::Modifiers::NONE,
        vec![egui::Event::PointerButton {
            pos: moved,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    Ok(())
}

#[test]
fn canvas_corner_under_dock_does_not_start_canvas_resize() -> io::Result<()> {
    let mut drv = TestDriver::with_screen(Document::new(96, 48)?, 640.0, 480.0);
    drv.app.tab_mut().zoom = Some(4.0);
    for _ in 0..3 {
        drv.step();
    }
    let rect = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect;
    let dock_rect = drv
        .app
        .dock
        .silhouette
        .expect("dock silhouette must be laid out");
    let corner = rect.right_bottom();
    assert!(
        drv.app.dock.contains(corner),
        "corner {corner:?} not in dock {:?}",
        dock_rect.content
    );
    drv.run(
        egui::Modifiers::CTRL,
        vec![egui::Event::PointerMoved(corner)],
    );
    for _ in 0..2 {
        for pressed in [true, false] {
            drv.run(
                egui::Modifiers::CTRL,
                vec![egui::Event::PointerButton {
                    pos: corner,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::CTRL,
                }],
            );
        }
    }
    assert!(!drv.app.has_active_session());
    Ok(())
}
