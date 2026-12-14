//! Panels, cards, tabs, thumbnails, and window chrome.

use super::*;

#[test]
fn layer_rows_select_toggle_open_and_reorder() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    let editor = &mut driver.app.tab_mut().editor;
    editor.document.set_layer_name(0, "Bottom")?;
    editor.add_layer()?;
    editor.document.set_layer_name(1, "Top")?;
    driver.step();
    let output = driver.step();
    let row = |name: &str| text_rects(&output, name)[0].center();
    let (top, bottom) = (row("Top"), row("Bottom"));
    let left = PointerButton::Primary;
    let none = egui::Modifiers::NONE;
    assert_eq!(driver.app.tab().editor.selected, 1);

    // Far enough apart in time not to count as a double click.
    let pause = |driver: &mut TestDriver| {
        for _ in 0..12 {
            driver.step();
        }
    };
    driver.click(bottom, left, none);
    assert_eq!(driver.app.tab().editor.selected, 0);
    pause(&mut driver);
    driver.click(top, left, none);
    assert_eq!(driver.app.tab().editor.selected, 1);

    // The rest of a row selects it too: past the name, and on the
    // thumbnail before it.
    let name_start = text_rects(&output, "Bottom")[0].left_center();
    for pos in [bottom + vec2(60.0, 0.0), name_start - vec2(12.0, 0.0)] {
        driver.app.tab_mut().editor.selected = 1;
        pause(&mut driver);
        driver.click(pos, left, none);
        assert_eq!(driver.app.tab().editor.selected, 0, "{pos:?}");
    }
    assert_eq!(
        driver.app.tab().editor.document.layer_properties(0),
        Some(LayerProps {
            visible: true,
            opacity: 255
        })
    );

    // The eye of the bottom row, left of its thumbnail and name.
    let eye = (0..80)
        .map(|step| bottom - vec2(f32::from(step as u16) * 2.0, 0.0))
        .find(|&pos| {
            pause(&mut driver);
            driver.click(pos, left, none);
            driver.app.tab().editor.document.layer_properties(0)
                == Some(LayerProps {
                    visible: false,
                    opacity: 255,
                })
        });
    assert!(eye.is_some(), "no visibility button");

    // Dragging a row's name onto another row reorders the layers.
    pause(&mut driver);
    drag_slowly(&mut driver, top, bottom);
    let name = |driver: &TestDriver, layer| {
        driver
            .app
            .tab()
            .editor
            .document
            .layer_name(layer)
            .unwrap()
            .to_owned()
    };
    assert_eq!(name(&driver, 0), "Top");

    // A double click opens the layer's properties.
    for pos in [bottom, bottom + vec2(60.0, 0.0)] {
        driver.app.layer_dialog = None;
        pause(&mut driver);
        driver.click(pos, left, none);
        driver.click(pos, left, none);
        assert!(driver.app.layer_dialog.is_some(), "{pos:?}");
    }
    Ok(())
}

#[test]
fn a_dragged_layer_card_follows_the_pointer() -> io::Result<()> {
    /// The pieces of dashed outline within the card centered at `center`.
    fn outline(output: &egui::FullOutput, color: Color32, center: egui::Pos2) -> usize {
        fn count(shape: &egui::Shape, color: Color32, card: Rect) -> usize {
            let piece = |points: &[egui::Pos2]| {
                let dash = Rect::from_points(points);
                usize::from(card.contains_rect(dash) && dash.size().max_elem() <= 5.0)
            };
            match shape {
                egui::Shape::Path(path)
                    if path.stroke.color == egui::epaint::ColorMode::Solid(color) =>
                {
                    piece(&path.points)
                }
                egui::Shape::LineSegment { points, stroke } if stroke.color == color => {
                    piece(points)
                }
                egui::Shape::Vec(shapes) => {
                    shapes.iter().map(|shape| count(shape, color, card)).sum()
                }
                _ => 0,
            }
        }
        let card = Rect::from_center_size(center, vec2(320.0, 36.0));
        output
            .shapes
            .iter()
            .map(|clipped| count(&clipped.shape, color, card))
            .sum()
    }
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    let editor = &mut driver.app.tab_mut().editor;
    editor.document.set_layer_name(0, "Bottom")?;
    for (index, name) in [(1, "Middle"), (2, "Top")] {
        editor.add_layer()?;
        editor.document.set_layer_name(index, name)?;
    }
    let color = driver.app.settings.theme.text_muted();
    for _ in 0..3 {
        driver.step();
    }
    let idle = driver.step();
    let at = |output: &egui::FullOutput, name: &str| text_rects(output, name)[0].center();
    let (top, middle, bottom) = (at(&idle, "Top"), at(&idle, "Middle"), at(&idle, "Bottom"));
    let step = middle.y - top.y;
    let names = |driver: &TestDriver| -> Vec<String> {
        let document = &driver.app.tab().editor.document;
        (0..document.layer_count())
            .map(|layer| document.layer_name(layer).unwrap().to_owned())
            .collect()
    };
    let textures = |driver: &TestDriver| -> Vec<egui::TextureId> {
        let layers = &driver.app.tab().thumbnails.layers;
        layers
            .iter()
            .map(|texture| texture.as_ref().unwrap().id())
            .collect()
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let none = egui::Modifiers::NONE;
    let moved = |pos| vec![egui::Event::PointerMoved(pos)];

    // The bottom card dragged to the top, then the top one, which is the
    // active layer, to the bottom. Positions name layers 2 down to 0.
    for (origin, target) in [(0, 2), (2, 0)] {
        for _ in 0..12 {
            driver.step();
        }
        driver.app.tab_mut().editor.selected = 2;
        let idle = driver.step();
        let places = [bottom, middle, top];
        let (from, to) = (places[origin], places[target]);
        let dragged = &names(&driver)[origin];
        let neighbor = &names(&driver)[1];
        let before = (
            names(&driver),
            textures(&driver),
            driver.app.tab().editor.undo_len(),
        );
        assert_eq!(outline(&idle, color, from), 0);
        driver.run(
            none,
            vec![egui::Event::PointerMoved(from), button(from, true)],
        );
        driver.run(none, moved(from.lerp(to, 0.2)));
        // Halfway, the card is under the pointer and has made room: the
        // middle card moved into the place it left.
        let halfway = from.lerp(to, 0.8);
        driver.run(none, moved(halfway));
        let output = driver.run(none, moved(halfway));
        assert!(
            (at(&output, dragged).y - halfway.y).abs() < 1.0,
            "{dragged}"
        );
        assert!((at(&output, neighbor).y - from.y).abs() < 1.0, "{dragged}");
        assert!(outline(&output, color, halfway) > 10);
        assert_eq!(names(&driver), before.0, "moved before the release");
        driver.run(none, moved(to));
        driver.run(none, vec![button(to, false)]);
        let released = driver.step();
        let mut expected = before.0.clone();
        let name = expected.remove(origin);
        expected.insert(target, name);
        assert_eq!(names(&driver), expected);
        assert_eq!(driver.app.tab().editor.undo_len(), before.2 + 1);
        assert!((at(&released, dragged).y - to.y).abs() < 1.0);
        assert_eq!(outline(&released, color, to), 0);
        // Each thumbnail stayed with its layer.
        let mut moved_textures = before.1.clone();
        let texture = moved_textures.remove(origin);
        moved_textures.insert(target, texture);
        assert_eq!(textures(&driver), moved_textures);
    }

    // Released beside the list, a card goes back.
    for _ in 0..12 {
        driver.step();
    }
    let before = (names(&driver), driver.app.tab().editor.undo_len());
    let beside = pos2(200.0, top.y + step * 2.0);
    driver.run(
        none,
        vec![egui::Event::PointerMoved(top), button(top, true)],
    );
    driver.run(none, moved(top + vec2(0.0, step)));
    driver.run(none, moved(beside));
    driver.run(none, vec![button(beside, false)]);
    driver.step();
    assert_eq!((names(&driver), driver.app.tab().editor.undo_len()), before);
    assert!(driver.app.layer_drag.is_none());
    Ok(())
}

#[test]
fn document_tabs_switch_reorder_and_close() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    for name in ["First", "Second"] {
        driver
            .app
            .open_in_new_tab(Document::new(64, 48)?, name.into(), None);
    }
    assert_eq!((driver.app.tabs.len(), driver.app.active_tab), (2, 1));
    driver.step();
    let output = driver.step();
    let tab = |name: &str| text_rects(&output, name)[0].center();
    let (first, second) = (tab("First"), tab("Second"));
    let left = PointerButton::Primary;
    let none = egui::Modifiers::NONE;

    driver.click(first, left, none);
    assert_eq!(driver.app.active_tab, 0);
    drag_slowly(&mut driver, second, first - vec2(8.0, 0.0));
    assert_eq!(driver.app.tabs[0].title(), "Second");
    let output = driver.step();
    let close = text_rects(&output, "×")[0].center();
    driver.click(close, left, none);
    assert_eq!(driver.app.tabs.len(), 1);
    assert_eq!(driver.app.tabs[0].title(), "First");
    Ok(())
}

#[test]
fn bars_float_as_glass_over_the_workspace_gradient() -> io::Result<()> {
    for theme in [Theme::Light, Theme::Dark] {
        let ctx = egui::Context::default();
        let settings = GlobalSettings {
            theme,
            ..GlobalSettings::default()
        };
        let mut app = App::with_settings(&ctx, new_document(32, 24)?, settings);
        assert_eq!(ctx.style().visuals.dark_mode, theme == Theme::Dark);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1120.0, 760.0));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| app.ui_frame(ctx),
        );
        fn meshes(shape: &egui::Shape, found: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Mesh(mesh) => found.push(mesh.calc_bounds()),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| meshes(shape, found)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &output.shapes {
            meshes(&clipped.shape, &mut found);
        }
        let meshes = found;
        // The gradient fills the whole window, under everything else.
        assert!(
            meshes[0].expand(0.5).contains_rect(screen.shrink(1.0)),
            "{:?}",
            meshes[0]
        );
        // The toolbar, the color ribbon, and the status bar float with a gap
        // on both sides.
        let gap = f32::from(FLOAT_GAP);
        let floating = meshes
            .iter()
            .filter(|rect| {
                (rect.left() - gap).abs() < 1.5 && (screen.right() - gap - rect.right()).abs() < 1.5
            })
            .count();
        assert!(floating >= 3, "{floating} floating bars");
        // No opaque gray bar spans the window any more, apart from the title
        // bar's glass.
        let material = glass::Material::of(theme);
        assert!(output.shapes.iter().all(|clipped| match &clipped.shape {
            egui::Shape::Rect(rect) => {
                rect.rect.width() < screen.width() - 1.0
                    || rect.fill.a() < 255
                    || rect.fill == Color32::TRANSPARENT
            }
            _ => true,
        }));
        assert_eq!(
            ctx.style().visuals.window_fill,
            material.fill(glass::CHROME_OPACITY)
        );
    }
    Ok(())
}

#[test]
fn errors_flash_twice_in_the_status_bar() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    driver.step();
    driver.app.report(Ok(()), "Saved");
    assert!(driver.app.error_flash.is_none());

    // The text color and whether the error color fills its background.
    let error = driver.app.settings.theme.error();
    let look = |output: egui::FullOutput| {
        let text = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Broken" => {
                    Some(text.galley.job.sections[0].format.color)
                }
                _ => None,
            });
        let filled = output
            .shapes
            .iter()
            .any(|clipped| matches!(&clipped.shape, egui::Shape::Rect(rect) if rect.fill == error));
        (text.expect("message"), filled)
    };
    let inverted = (driver.app.settings.theme.status_fill(), true);
    let normal = (error, false);

    for _ in 0..2 {
        driver.app.report(Err(io::Error::other("Broken")), "");
        assert_eq!(look(driver.step()), inverted);
        // A file dialog can hold the next frame back for a long time.
        let start = driver.time + 60.0;
        for (after, expected) in [
            (0.0, inverted),
            (0.2, normal),
            (0.35, inverted),
            (0.5, normal),
            (5.0, normal),
        ] {
            driver.time = start + after;
            assert_eq!(look(driver.step()), expected, "after {after} s");
        }
        assert!(driver.app.error_flash.is_none());
        driver.time += 1.0;
    }
    Ok(())
}

/// The ids of the layer thumbnails and of the tab thumbnail that a frame
/// redrew.
fn redrawn(driver: &TestDriver, output: &egui::FullOutput) -> (Vec<usize>, bool) {
    let thumbnails = &driver.app.tab().thumbnails;
    let uploaded = |texture: &Option<TextureHandle>| {
        texture.as_ref().is_some_and(|texture| {
            output
                .textures_delta
                .set
                .iter()
                .any(|(id, _)| *id == texture.id())
        })
    };
    let layers = (0..thumbnails.layers.len())
        .filter(|&layer| uploaded(&thumbnails.layers[layer]))
        .collect();
    (layers, uploaded(&thumbnails.tab))
}

#[test]
fn a_stroke_redraws_only_its_layer_and_the_tab_thumbnail() -> io::Result<()> {
    let mut document = Document::new(300, 200)?;
    document.add_layer("Middle")?;
    document.add_layer("Top")?;
    let mut driver = TestDriver::new(document);
    for _ in 0..3 {
        driver.step();
    }
    let output = driver.step();
    assert_eq!(redrawn(&driver, &output), (vec![], false), "idle");

    let tab = driver.app.tab_mut();
    tab.editor.selected = 1;
    tab.editor.begin_stroke(Pixel([220, 40, 40, 255]), 60);
    tab.editor.draw_to(Some((150, 100)));
    tab.editor.finish_stroke();
    driver.time += 1.0;
    let output = driver.step();
    assert_eq!(redrawn(&driver, &output), (vec![1], true));

    // Selections and layer properties leave layer thumbnails alone.
    driver.app.tab_mut().editor.select_all();
    driver.app.tab_mut().editor.set_properties(
        2,
        LayerProps {
            visible: true,
            opacity: 90,
        },
    )?;
    driver.time += 1.0;
    let output = driver.step();
    assert_eq!(redrawn(&driver, &output).0, Vec::<usize>::new());
    Ok(())
}

#[test]
fn thumbnails_follow_every_kind_of_change() -> io::Result<()> {
    let mut document = Document::new(97, 53)?;
    document.add_layer("Top")?;
    let mut driver = TestDriver::new(document);
    for _ in 0..2 {
        driver.step();
    }
    // The tab thumbnail, sampled from composites on display, matches one
    // taken from a fresh composite.
    let check = |driver: &mut TestDriver, after: &str| -> io::Result<()> {
        for _ in 0..2 {
            driver.time += 1.0;
            driver.step();
        }
        let tab = driver.app.tab();
        let (.., expected) = tab.editor.document.composite_thumbnail(24)?;
        assert_eq!(tab.thumbnails.tab_pixels(), expected, "{after}");
        assert_eq!(
            tab.thumbnails.layers.len(),
            tab.editor.document.layer_count(),
            "{after}"
        );
        Ok(())
    };
    check(&mut driver, "open")?;
    let editor = &mut driver.app.tab_mut().editor;
    editor.selected = 1;
    // A stroke refreshes the display only where it drew.
    editor.begin_stroke(Pixel([20, 200, 40, 200]), 30);
    editor.draw_to(Some((10, 10)));
    editor.draw_to(Some((80, 40)));
    editor.finish_stroke();
    check(&mut driver, "stroke")?;
    assert!(driver.app.tab_mut().editor.undo()?);
    driver.app.tab_mut().editor.mark_full_refresh();
    check(&mut driver, "undo")?;
    assert!(driver.app.tab_mut().editor.redo()?);
    check(&mut driver, "redo")?;
    driver.app.tab_mut().editor.add_layer()?;
    check(&mut driver, "add layer")?;
    driver.app.tab_mut().editor.delete_layer(0)?;
    check(&mut driver, "delete layer")?;
    let result = geometry::canvas_size(&driver.app.tab().editor.document, (40, 90), (0, 0));
    driver.app.install_geometry(result, 0, "canvas-size");
    check(&mut driver, "resize")?;
    Ok(())
}

#[test]
fn thumbnails_wait_while_the_pointer_is_busy() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    for _ in 0..3 {
        driver.step();
    }
    driver.time += 1.0;
    let press = egui::Event::PointerButton {
        pos: pos2(2.0, 2.0),
        button: PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    driver.run(egui::Modifiers::NONE, vec![press]);
    // Six changes, 50 ms apart, with the button held.
    let mut redraws = 0;
    for step in 0..12_u32 {
        let tab = driver.app.tab_mut();
        tab.editor
            .begin_stroke(Pixel([200, step as u8, 0, 255]), 40);
        tab.editor.draw_to(Some((32, 24)));
        tab.editor.finish_stroke();
        let output = driver.step();
        redraws += usize::from(redrawn(&driver, &output).1);
    }
    assert!((2..=3).contains(&redraws), "{redraws} redraws in 600 ms");
    Ok(())
}

#[test]
fn layout_renders_both_themes_and_collapsed_cards() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(32, 24)?);
    for theme in [Theme::Light, Theme::Dark] {
        drv.app.settings.theme = theme;
        theme.apply(&drv.ctx);
        drv.app.colors_open = false;
        drv.app.dock.close();
        drv.step();
        drv.app.colors_open = true;
        drv.app.dock.show(DockMode::History);
        drv.step();
    }
    Ok(())
}

#[test]
fn wslg_prefers_x11_and_fullscreen_keeps_the_window_borderless() {
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, Document::new(16, 16).unwrap());
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
    let run_frame = |app: &mut App, events, fullscreen: Option<bool>| {
        let mut input = egui::RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .fullscreen = fullscreen;
        ctx.run(input, |ctx| app.ui_frame(ctx))
    };
    // Warm up initial layout pass before sending shortcut events.
    let _ = run_frame(&mut app, Vec::new(), Some(false));
    let output = run_frame(
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::F11,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        Some(false),
    );
    assert!(app.fullscreen);
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::Fullscreen(true))
    );
    assert!(
        !output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::Decorations(_)))
    );

    // Intermediate frame before OS ack must keep fullscreen & decorations hidden.
    let _ = run_frame(&mut app, Vec::new(), Some(false));
    assert!(app.fullscreen);

    // The native fullscreen state can change without the app requesting it.
    let _ = run_frame(&mut app, Vec::new(), Some(true));
    let exit_out = run_frame(&mut app, Vec::new(), Some(false));
    assert!(!app.fullscreen);
    assert!(
        !exit_out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::Decorations(_)))
    );
}

#[test]
fn color_ribbon_switches_swatches_and_paints_with_their_opacity() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(100, 100)?);
    let pointer_button = |pos, button, pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let left = PointerButton::Primary;
    let right = PointerButton::Secondary;
    let custom = Pixel([200, 135, 80, 173]);
    drv.app.palette.set_primary(custom);
    drv.app.activate_tool(Tool::Brush);
    drv.app.colors_open = true;
    drv.step();
    drv.step();
    let ribbon = egui::containers::panel::PanelState::load(&drv.ctx, egui::Id::new("color_ribbon"))
        .unwrap()
        .rect;
    // The ribbon floats on its glass bar: its contents start after the gap
    // and the bar's padding, 9 points further right than on the old bar.
    let top = ribbon.top() + 4.0;
    let at = |x| pos2(ribbon.left() + 9.0 + x, (top + ribbon.bottom()) * 0.5);
    let opacity_start = at(80.0);
    let opacity_midpoint = at(133.0);
    let opacity_drag_end = at(191.0);

    drv.click(at(40.0), left, egui::Modifiers::NONE);
    assert_eq!(drv.app.palette.primary(), Pixel([0, 0, 0, 255]));
    drv.click(opacity_midpoint, left, egui::Modifiers::NONE);
    let half_black = Pixel([0, 0, 0, 128]);
    assert_eq!(drv.app.palette.primary(), half_black);
    assert!(drv.app.colors_open);
    drv.click(at(64.0), left, egui::Modifiers::NONE);
    assert_eq!(drv.app.palette.primary(), Pixel([255, 255, 255, 255]));
    drv.click(opacity_start, left, egui::Modifiers::NONE);
    assert_eq!(drv.app.palette.primary(), Pixel([255, 255, 255, 0]));
    drv.run(
        egui::Modifiers::NONE,
        vec![pointer_button(opacity_start, left, true)],
    );
    drv.run(
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(opacity_drag_end)],
    );
    assert_eq!(drv.app.palette.primary(), Pixel([255, 255, 255, 255]));
    drv.run(
        egui::Modifiers::NONE,
        vec![pointer_button(opacity_drag_end, left, false)],
    );
    drv.click(opacity_start, left, egui::Modifiers::NONE);
    drv.click(at(40.0), right, egui::Modifiers::NONE);
    assert_eq!(drv.app.palette.secondary(), half_black);
    assert_eq!(drv.app.palette.primary(), Pixel([255, 255, 255, 0]));
    drv.click(at(16.0), left, egui::Modifiers::NONE);
    assert_eq!(drv.app.palette.primary(), custom);
    drv.click(at(64.0), left, egui::Modifiers::NONE);
    assert_eq!(drv.app.palette.primary(), Pixel([255, 255, 255, 0]));

    let hue_start = ribbon.left() + 201.0;
    let hue_end = ribbon.right() - 47.0;
    let green = egui::lerp(hue_start..=hue_end, 1.0 / 3.0);
    drv.click(pos2(green, ribbon.center().y), left, egui::Modifiers::NONE);
    let Pixel([r, g, b, a]) = drv.app.palette.primary();
    assert!(g > r && g > b);
    assert_eq!(a, custom.0[3]);
    assert!(drv.app.colors_open);

    drv.click(at(40.0), left, egui::Modifiers::NONE);
    assert_eq!(drv.app.palette.primary(), half_black);
    drv.app.colors_open = false;
    drv.step();
    let canvas = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .unwrap()
        .rect;
    drv.click(canvas.center(), left, egui::Modifiers::NONE);
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 50, 50),
        Some(half_black)
    );
    Ok(())
}

#[test]
fn color_dropdown_closes_on_escape_or_outside_click_without_shifting_canvas() {
    let mut drv = TestDriver::new(Document::new(32, 24).unwrap());
    drv.app.colors_open = false;
    drv.step();
    drv.step();
    let closed_central = drv.ctx.available_rect();

    drv.app.colors_open = true;
    drv.step();
    let open_central = drv.ctx.available_rect();
    assert_eq!(closed_central, open_central);
    assert!(drv.app.color_popup_rect.is_some());

    // ESC closes the Color Card dropdown
    drv.send_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!drv.app.colors_open);
    assert!(drv.app.color_popup_rect.is_none());

    // Pressing outside closes an open Color Card dropdown
    drv.app.colors_open = true;
    drv.step();
    assert!(drv.app.color_popup_rect.is_some());
    drv.run(
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(pos2(300.0, 400.0)),
            egui::Event::PointerButton {
                pos: pos2(300.0, 400.0),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(!drv.app.colors_open);
}

#[test]
fn the_canvas_spans_the_window_under_the_dock() -> io::Result<()> {
    let mut drv = TestDriver::with_screen(Document::new(640, 480)?, 1120.0, 760.0);
    for open in [None, Some(DockMode::Layers), Some(DockMode::History)] {
        drv.app.dock.open = open;
        for _ in 0..12 {
            drv.step();
        }
        // No panel takes room from the canvas: it reaches the window's right
        // gap whatever the dock shows.
        // The canvas's clip reaches 3 points into the panel's margin.
        let area = drv.app.dock.area;
        assert!(
            (drv.screen.right() - f32::from(FLOAT_GAP) + 3.0 - area.right()).abs() < 1.0,
            "{area:?}"
        );
        let dock = drv.app.dock.silhouette.expect("dock").bounds();
        assert!(area.contains_rect(dock), "{dock:?} outside {area:?}");
    }
    Ok(())
}

#[test]
fn the_tool_rail_collapses_and_expands_freeing_canvas_space() -> io::Result<()> {
    use crate::shortcuts::Command;
    let mut drv = TestDriver::with_screen(Document::new(640, 480)?, 1120.0, 760.0);
    drv.step();
    drv.step();
    assert!(drv.app.tool_rail_open);
    let rail = |drv: &TestDriver| {
        egui::containers::panel::PanelState::load(&drv.ctx, egui::Id::new("tool_rail"))
            .expect("the tool rail")
            .rect
    };
    let expanded = rail(&drv);

    // View > Tools panel collapses it, and the canvas takes the space.
    drv.app.execute_command(&drv.ctx, Command::ToggleTools);
    drv.step();
    drv.step();
    assert!(!drv.app.tool_rail_open);
    let collapsed = rail(&drv);
    assert!(
        collapsed.width() < expanded.width() - 30.0,
        "expanded={expanded:?}, collapsed={collapsed:?}"
    );
    let canvas_area = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("the canvas")
        .interact_rect;
    assert!(canvas_area.left() >= collapsed.right() - 1.0);

    // The collapsed rail keeps one button, which expands it again.
    drv.click(
        pos2(collapsed.center().x, collapsed.top() + 28.0),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    drv.step();
    assert!(drv.app.tool_rail_open);
    Ok(())
}

#[test]
fn layer_card_shortcuts_require_a_click_and_keep_canvas_delete() -> io::Result<()> {
    let mut doc = new_document(32, 24)?;
    doc.add_layer("Top")?;
    let mut drv = TestDriver::with_screen(doc, 1120.0, 760.0);

    drv.step();
    drv.step();
    drv.press_key(egui::Key::Insert);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 2);
    let card = drv
        .ctx
        .read_response(egui::Id::new(LAYERS_ID))
        .unwrap()
        .rect;
    drv.click(
        card.left_top() + vec2(12.0, 12.0),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert!(drv.app.layers_clicked);
    drv.press_key(egui::Key::Insert);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 3);
    assert_eq!(drv.app.tab().editor.selected, 1);
    assert_eq!(drv.app.tab().editor.document.layer_name(2), Some("Top"));
    assert_eq!(
        drv.app.tab().editor.document.pixel(1, 0, 0),
        Some(Pixel::default())
    );
    drv.press_key(egui::Key::Delete);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 2);
    assert_eq!(drv.app.tab().editor.document.layer_name(1), Some("Top"));
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 3);
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 2);

    drv.app.tool = Tool::Pan;
    let canvas = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .unwrap()
        .rect;
    drv.click(
        canvas.center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert!(!drv.app.layers_clicked);
    drv.app.tab_mut().editor.select_all();
    drv.press_key(egui::Key::Delete);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 2);
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 0, 0),
        Some(Pixel::default())
    );

    drv.click(
        card.left_top() + vec2(12.0, 12.0),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    drv.press_key(egui::Key::Delete);
    drv.press_key(egui::Key::Delete);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 1);
    Ok(())
}

#[test]
fn dialogs_are_glass_and_the_window_keeps_its_radius() -> io::Result<()> {
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1120.0, 760.0));
    let card_radius = egui::CornerRadius::same(CARD_CORNER_RADIUS);
    for theme in [Theme::Light, Theme::Dark] {
        for modal_open in [false, true] {
            let ctx = egui::Context::default();
            let mut app = App::with_settings(
                &ctx,
                new_document(32, 24)?,
                GlobalSettings {
                    theme,
                    ..Default::default()
                },
            );
            app.tool_size_popup = !modal_open;
            app.new_size = modal_open.then_some((32, 24));
            let mut draw = |time| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(time),
                        ..Default::default()
                    },
                    |ctx| app.ui_frame(ctx),
                )
            };
            let _ = draw(0.0);
            let output = draw(1.0);
            let has_rect = |predicate: &dyn Fn(&egui::epaint::RectShape) -> bool| {
                output.shapes.iter().any(|clipped| match &clipped.shape {
                    egui::Shape::Rect(rect) => predicate(rect),
                    egui::Shape::Vec(shapes) => shapes
                        .iter()
                        .any(|shape| matches!(shape, egui::Shape::Rect(rect) if predicate(rect))),
                    _ => false,
                })
            };
            assert!(has_rect(&|rect| rect.rect == screen
                && rect.corner_radius == card_radius
                && rect.stroke.color == theme.border_color()));
            if modal_open {
                let dialog_radius = egui::CornerRadius::same(glass::DIALOG_RADIUS);
                let fill = glass::Material::of(theme).fill(glass::CHROME_OPACITY);
                assert!(has_rect(&|rect| rect.corner_radius == dialog_radius
                    && rect.fill == fill
                    && rect.stroke.width > 0.0));
                assert!(has_rect(&|rect| rect.rect == screen
                    && rect.corner_radius == card_radius
                    && rect.fill == Color32::from_black_alpha(100)));
            }
        }
    }
    Ok(())
}

#[test]
fn window_corner_radius_matches_windowed_and_fullscreen_states() {
    let ctx = egui::Context::default();
    assert_eq!(
        window_chrome::corner_radius(&ctx, false),
        CARD_CORNER_RADIUS
    );
    assert_eq!(window_chrome::corner_radius(&ctx, true), 0);
}

/// The rectangle the document texture is painted in, and the filled rectangles.
fn canvas_and_fills(driver: &mut TestDriver) -> (Rect, Vec<Rect>) {
    let output = driver.step();
    let texture = driver.app.tab().image.as_ref().expect("texture").id();
    let panel = driver.ctx.style().visuals.panel_fill;
    let mut canvas = None;
    let mut fills = Vec::new();
    for clipped in &output.shapes {
        match &clipped.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id == texture => {
                canvas = Some(mesh.calc_bounds());
            }
            egui::Shape::Rect(rect) if rect.fill == panel => fills.push(rect.rect),
            _ => {}
        }
    }
    (canvas.expect("painted canvas"), fills)
}

#[test]
fn rulers_sit_beside_the_image_and_span_it() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(300, 200)?);
    driver.app.tab_mut().view.rulers = true;
    for _ in 0..3 {
        driver.step();
    }
    let (canvas, fills) = canvas_and_fills(&mut driver);
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let horizontal = fills.iter().any(|ruler| {
        near(ruler.left(), canvas.left())
            && near(ruler.right(), canvas.right())
            && near(ruler.bottom(), canvas.top() - 1.0)
            && near(ruler.height(), 22.0)
    });
    let vertical = fills.iter().any(|ruler| {
        near(ruler.top(), canvas.top())
            && near(ruler.bottom(), canvas.bottom())
            && near(ruler.right(), canvas.left() - 1.0)
            && near(ruler.width(), 34.0)
    });
    assert!(horizontal && vertical, "{canvas:?} {fills:?}");

    // Clicking a ruler leaves the selection alone; clicking beside the image
    // removes it.
    let selection = Selection::new(Shape::Rectangle, (10, 10), (60, 60));
    for (pos, kept) in [
        (canvas.center_top() - vec2(0.0, 12.0), true),
        (canvas.left_center() - vec2(18.0, 0.0), true),
        (canvas.right_center() + vec2(30.0, 0.0), false),
    ] {
        driver.app.tab_mut().editor.selection = Some(selection.clone());
        for _ in 0..12 {
            driver.step();
        }
        driver.click(pos, PointerButton::Primary, egui::Modifiers::NONE);
        assert_eq!(driver.app.tab().editor.selection.is_some(), kept, "{pos:?}");
    }

    // Zoomed past the viewport, the rulers stay along its edges and the image's
    // length in view.
    driver.app.tab_mut().zoom = Some(8.0);
    for _ in 0..3 {
        driver.step();
    }
    let view = ruler_rects(
        Rect::from_min_max(pos2(-500.0, -500.0), pos2(5000.0, 5000.0)),
        Rect::from_min_max(pos2(100.0, 80.0), pos2(900.0, 700.0)),
    );
    assert_eq!(
        view,
        (
            Rect::from_min_max(pos2(134.0, 80.0), pos2(900.0, 102.0)),
            Rect::from_min_max(pos2(100.0, 102.0), pos2(134.0, 700.0)),
        )
    );
    Ok(())
}

#[test]
fn resizing_the_window_centers_the_image_and_keeps_its_zoom() -> io::Result<()> {
    for (zoom, rulers) in [(None, false), (Some(0.5), true), (Some(3.0), false)] {
        let mut driver = TestDriver::new(Document::new(640, 480)?);
        driver.app.tab_mut().zoom = zoom;
        driver.app.tab_mut().view.rulers = rulers;
        for _ in 0..3 {
            driver.step();
        }
        // The middle of the space the canvas has, beyond the rulers.
        let off_center = |driver: &mut TestDriver| -> Vec2 {
            let (canvas, _) = canvas_and_fills(driver);
            let middle = canvas.center();
            // Panels keep their widths, so the canvas area moves with the window.
            middle - pos2(driver.screen.width() * 0.5, driver.screen.height() * 0.5)
        };
        let initial = off_center(&mut driver);
        let shown = driver.app.tab().display_zoom;
        // Pan away, then resize the window both ways.
        driver.app.tab_mut().view.scroll_to = Some(Vec2::ZERO);
        driver.step();
        assert!((off_center(&mut driver) - initial).length() > 20.0);
        for (width, height) in [(1900.0, 1060.0), (960.0, 640.0), (1280.0, 800.0)] {
            driver.screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
            for _ in 0..4 {
                driver.step();
            }
            let now = off_center(&mut driver);
            assert!(
                (now - initial).length() < 2.0,
                "{zoom:?} {width}x{height}: {now:?}, at first {initial:?}"
            );
            assert_eq!(driver.app.tab().display_zoom, shown, "{zoom:?}");
        }
    }
    Ok(())
}

#[test]
fn zooming_grows_and_shrinks_a_centered_image_evenly() -> io::Result<()> {
    for rulers in [false, true] {
        let mut driver = TestDriver::new(Document::new(640, 480)?);
        driver.app.tab_mut().view.rulers = rulers;
        driver.app.tab_mut().zoom = Some(0.5);
        for _ in 0..4 {
            driver.step();
        }
        let (start, _) = canvas_and_fills(&mut driver);
        let middle = start.center();
        // The pointer is off center, near the image's top left corner.
        let pointer = start.left_top() + vec2(20.0, 20.0);
        let wheel = |driver: &mut TestDriver, delta: f32| {
            driver.run(
                egui::Modifiers::CTRL,
                vec![
                    egui::Event::PointerMoved(pointer),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, delta),
                        modifiers: egui::Modifiers::CTRL,
                    },
                ],
            );
        };
        let check = |driver: &mut TestDriver, what: &str| {
            for _ in 0..3 {
                driver.step();
            }
            let (canvas, _) = canvas_and_fills(driver);
            // Positions are rounded to screen pixels; the error must not add up
            // over dozens of zoom steps.
            assert!(
                (canvas.center() - middle).length() < 2.0,
                "{what}, rulers {rulers}: {:?} instead of {middle:?}",
                canvas.center()
            );
            let zoom = driver.app.tab().display_zoom;
            assert!((canvas.width() - 640.0 * zoom).abs() < 1.0, "{what}");
        };
        // From smaller than the view to much larger and back.
        for step in 0..14 {
            let before = driver.app.tab().display_zoom;
            wheel(&mut driver, 200.0);
            check(&mut driver, "wheel in");
            assert!(step > 8 || driver.app.tab().display_zoom > before);
        }
        for _ in 0..16 {
            wheel(&mut driver, -200.0);
            check(&mut driver, "wheel out");
        }
        for command in [
            Command::ActualSize,
            Command::ZoomIn,
            Command::ZoomIn,
            Command::ZoomIn,
            Command::ZoomIn,
            Command::ZoomOut,
            Command::Fit,
            Command::ActualSize,
        ] {
            driver.app.execute_command(&driver.ctx.clone(), command);
            check(&mut driver, command.label());
        }
    }
    Ok(())
}

#[test]
fn notice_without_action_renders_no_action_link() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    driver.step();
    driver.app.show_error("Plain error".into());
    let output = driver.step();
    assert!(!text_rects(&output, "Plain error").is_empty());
    assert!(text_rects(&output, tr("show-details")).is_empty());
    Ok(())
}

#[test]
fn notice_with_action_renders_clickable_link_and_invokes_action_once() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    driver.step();

    // Command that clears `notice` (AddLayer): verifies clicking invokes once.
    driver.app.show_notice(
        "Plugin failed to load.".into(),
        true,
        Some(crate::frame::NoticeAction {
            label_key: "show-details",
            command: crate::frame::NoticeCommand::Command(Command::AddLayer),
        }),
    );
    let output = driver.step();
    assert!(!text_rects(&output, "Plugin failed to load.").is_empty());
    let links = text_rects(&output, tr("show-details"));
    assert_eq!(links.len(), 1);
    assert_eq!(driver.app.tab().editor.document.layer_count(), 1);

    driver.click(
        links[0].center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(driver.app.tab().editor.document.layer_count(), 2);
    driver.step();
    assert_eq!(driver.app.tab().editor.document.layer_count(), 2);

    // Command that keeps `notice` (SwapColors): verifies extra frames do not re-trigger.
    let initial_primary = driver.app.palette.primary();
    let initial_secondary = driver.app.palette.secondary();
    driver.app.show_notice(
        "Color notice.".into(),
        false,
        Some(crate::frame::NoticeAction {
            label_key: "show-details",
            command: crate::frame::NoticeCommand::Command(Command::SwapColors),
        }),
    );
    let output = driver.step();
    let links = text_rects(&output, tr("show-details"));
    assert_eq!(links.len(), 1);
    driver.click(
        links[0].center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(driver.app.palette.primary(), initial_secondary);
    assert_eq!(driver.app.palette.secondary(), initial_primary);
    driver.step();
    assert_eq!(driver.app.palette.primary(), initial_secondary);
    assert_eq!(driver.app.palette.secondary(), initial_primary);

    // Preferences action opens Preferences on the requested section.
    driver.app.show_notice(
        "Plugin failed to load.".into(),
        true,
        Some(crate::frame::NoticeAction {
            label_key: "show-details",
            command: crate::frame::NoticeCommand::Preferences(
                crate::preferences::Section::Shortcuts,
            ),
        }),
    );
    let output = driver.step();
    let links = text_rects(&output, tr("show-details"));
    assert_eq!(links.len(), 1);
    driver.click(
        links[0].center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        driver.app.preferences.as_ref().map(|prefs| prefs.section),
        Some(crate::preferences::Section::Shortcuts)
    );
    Ok(())
}

#[test]
fn color_swatch_overlap_hits_foreground_and_fullscreen_restore_clears_state() -> io::Result<()> {
    let mut drv = TestDriver::new(Document::new(32, 32)?);
    drv.step();

    // 1. Primary/Secondary swatch overlap hit-testing matches foreground paint order.
    let mut palette = crate::colors::ColorPalette::new([0, 0, 0], [255, 255, 255]);
    let mouse = crate::mouse_shortcuts::MouseBindings::default();
    let checker = drv.app.checker.clone();
    let ctx = egui::Context::default();
    let mut overlap = egui::Pos2::ZERO;
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let origin = ui.cursor().min;
            overlap = origin + vec2(18.0, 18.0);
            crate::colors::picker(ui, &mut palette, &mouse, Theme::Dark, &checker);
        });
    });
    // Primary is in front (`editing_secondary == false`): clicking the overlap keeps Primary active.
    for pressed in [true, false] {
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    egui::Event::PointerMoved(overlap),
                    egui::Event::PointerButton {
                        pos: overlap,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::colors::picker(ui, &mut palette, &mouse, Theme::Dark, &checker);
                });
            },
        );
    }
    assert!(
        !palette.editing_secondary,
        "clicking overlapping foreground Primary swatch must not switch to Secondary"
    );

    // 2. Fullscreen Restore button clears `app.fullscreen` even when OS reports None.
    drv.app.fullscreen = true;
    drv.step();
    drv.step();
    let menubar_rect =
        egui::containers::panel::PanelState::load(&drv.ctx, egui::Id::new("menubar"))
            .expect("menubar rect")
            .rect;
    // Title bar right-to-left: 10px margin, 26px Close button, 8px item spacing, 26px Restore button.
    let pos = pos2(
        menubar_rect.right() - 10.0 - 26.0 - 8.0 - 13.0,
        menubar_rect.center().y,
    );
    drv.click(pos, PointerButton::Primary, egui::Modifiers::NONE);
    assert!(!drv.app.fullscreen);
    Ok(())
}

#[test]
fn open_paths_preserves_notice_action_and_clear_notice_drops_it() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("sample.png");
    let doc = Document::new(8, 8)?;
    let bytes = openpaintr_engine::files::SaveFormat::new(&Registry::builtin(), "openpaintr.png")?
        .encode(&doc)?;
    std::fs::write(&file, bytes)?;

    let mut drv = TestDriver::new(Document::new(16, 16)?);
    drv.step();
    let action = crate::frame::NoticeAction {
        label_key: "show-details",
        command: crate::frame::NoticeCommand::Command(Command::AddLayer),
    };
    drv.app
        .show_notice("Startup warning".into(), false, Some(action));
    let ctx = drv.ctx.clone();
    drv.app.open_paths(&ctx, vec![file], true);
    assert_eq!(
        drv.app.notice,
        Some(("Startup warning".to_owned(), false)),
        "preserve_existing must retain the existing notice"
    );
    assert_eq!(
        drv.app.notice_action,
        Some(action),
        "preserve_existing must also retain the existing notice action link"
    );

    drv.app.show_notice("Replacement".into(), false, None);
    assert!(drv.app.notice_action.is_none());
    drv.app.clear_notice();
    assert!(drv.app.notice.is_none());
    assert!(drv.app.notice_action.is_none());
    Ok(())
}
