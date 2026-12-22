//! Whole editing workflows across documents, history, and languages.

use super::*;

#[test]
fn the_history_budget_is_shared_and_spares_the_active_document() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(512, 512)?);
    // The first one replaces the untouched default tab.
    for _ in 0..5 {
        driver
            .app
            .open_in_new_tab(Document::new(512, 512)?, "more".into(), None);
    }
    assert_eq!(driver.app.tabs.len(), 5);
    // Room for twelve full-layer entries of one MiB each.
    let mib = 1024 * 1024;
    driver.app.history_budget = HistoryBudget {
        limit: 12 * mib + 4096,
    };
    let used = |app: &App| -> usize { app.tabs.iter().map(|tab| tab.editor.history_bytes()).sum() };
    let entries =
        |app: &App| -> Vec<usize> { app.tabs.iter().map(|tab| tab.editor.undo_len()).collect() };
    // Each tab in turn makes six large edits.
    for index in 0..5 {
        driver.app.switch_tab(index);
        driver.step();
        for step in 0..6_u8 {
            let editor = &mut driver.app.tab_mut().editor;
            editor.erase_selection("erase-selection")?;
            let pixels = vec![Pixel([step, index as u8, 7, 255]); 512 * 512];
            editor.commit_layer_preview(pixels, "gradient")?;
            driver.step();
            assert!(used(&driver.app) <= driver.app.history_budget.limit);
        }
    }
    // The least recently active tabs gave up their history first, each
    // keeping one entry, and the active tab kept all of its own.
    assert_eq!(entries(&driver.app), [1, 1, 1, 3, 6]);
    assert!(driver.app.tab_mut().editor.undo()?);

    // Going back to the first tab makes it the one to spare.
    driver.app.switch_tab(0);
    driver.step();
    // Four single entries, and five plus an undone one in the fifth tab.
    driver.app.history_budget = HistoryBudget { limit: 8 * mib };
    driver.step();
    let after = entries(&driver.app);
    assert_eq!(after[0], 1);
    assert_eq!(after[1..4], [1, 1, 1]);
    assert!(after[4] > 1, "{after:?}");

    // A choice in Settings applies at once.
    driver.app.set_history_memory(HistoryMemory::Mib512);
    assert_eq!(driver.app.history_budget.limit, 512 * mib);
    Ok(())
}

#[test]
fn new_document_has_one_opaque_white_background_layer() -> io::Result<()> {
    let document = new_document(32, 24)?;
    assert_eq!(document.layer_count(), 1);
    assert_eq!(
        document.layer_name(0),
        Some(i18n::logical_text("background"))
    );
    assert!(
        document
            .layer_pixels(0)
            .expect("background pixels")
            .iter()
            .all(|pixel| *pixel == Pixel([255, 255, 255, 255]))
    );
    Ok(())
}

#[test]
fn language_switch_updates_an_open_document_and_keeps_its_history_and_layer_names() -> io::Result<()>
{
    fn collect_text(shape: &egui::Shape, output: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => output.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_text(shape, output);
                }
            }
            _ => {}
        }
    }

    let mut drv = TestDriver::new(new_document(32, 24)?);
    drv.app.tab_mut().editor.add_layer()?;
    drv.app
        .tab_mut()
        .editor
        .document
        .set_layer_name(1, "My saved layer")?;
    let shortcut = drv.app.shortcuts.hint(Command::Save);
    drv.app.dock.show(DockMode::History);
    for locale in i18n::Locale::all() {
        drv.app.locale = locale;
        drv.ctx.set_fonts(i18n::fonts(locale));
        let output = drv.step();
        let mut rendered = Vec::new();
        for shape in output.shapes {
            collect_text(&shape.shape, &mut rendered);
        }
        let (file, untitled, history) = locale.with(|| {
            (
                tr("file"),
                tr("untitled"),
                i18n::display(&format!("1. {}", i18n::logical_text("add-layer"))).into_owned(),
            )
        });
        assert!(
            rendered.iter().any(|text| text == file),
            "{}",
            locale.name()
        );
        assert!(
            rendered.iter().any(|text| text.contains(untitled)),
            "{}",
            locale.name()
        );
        assert!(rendered.contains(&history), "{}", locale.name());
        assert_eq!(
            drv.app.tab().editor.document.layer_name(1),
            Some("My saved layer")
        );
        assert_eq!(drv.app.shortcuts.hint(Command::Save), shortcut);
    }
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 1);
    Ok(())
}

#[test]
fn pdn_edit_undo_and_png_export_work_in_each_language() -> io::Result<()> {
    let path = fixture_path("pdn/Untitled.pdn");
    for locale in i18n::Locale::all() {
        locale.with(|| -> io::Result<()> {
            let Opened {
                document,
                project: pdn,
                ..
            } = open_document(&Registry::builtin(), &path)?;
            assert!(pdn);
            let mut editor = Editor::new(document);
            let color = Pixel([255, 0, 255, 255]);
            let original = editor.document.pixel(0, 0, 0);
            editor.select_all();
            assert!(editor.fill_selection(color, "fill-selection")?);
            assert_eq!(editor.document.pixel(0, 0, 0), Some(color));
            assert!(editor.undo()?);
            assert_eq!(editor.document.pixel(0, 0, 0), original);

            let mut png = Vec::new();
            editor.document.write_png(&mut png)?;
            let exported = Document::read_png(std::io::Cursor::new(png))?;
            assert_eq!(exported.composite()?, editor.document.composite()?);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn pasted_document_keeps_source_history_and_selection_in_its_tab() -> io::Result<()> {
    let context = egui::Context::default();
    let mut app = App::new(&context, Document::new(8, 6)?);
    app.tab_mut().editor.select_all();
    let selection = app.tab().editor.selection.clone();
    app.tab_mut().editor.add_layer()?;
    app.open_in_new_tab(Document::new(2, 3)?, "Colagem".into(), None);
    app.tab_mut().editor.mark_new_content();
    assert_eq!(app.tab().editor.document.dimensions(), (2, 3));
    assert!(app.tab().editor.has_unsaved_edits());
    app.switch_tab(0);
    assert_eq!(app.tab().editor.document.dimensions(), (8, 6));
    assert_eq!(app.tab().editor.selection, selection);
    assert!(app.tab_mut().editor.undo()?);
    assert_eq!(app.tab().editor.document.layer_count(), 1);
    app.switch_tab(1);
    assert_eq!(app.tab().editor.document.dimensions(), (2, 3));
    app.close_tab_at(1);
    assert_eq!(app.tab().editor.document.dimensions(), (8, 6));
    assert_eq!(app.tabs.len(), 1);
    Ok(())
}

#[test]
fn new_and_open_tabs_preserve_existing_document_and_transform() -> io::Result<()> {
    let context = egui::Context::default();
    let mut app = App::new(&context, Document::new(8, 8)?);
    app.tab_mut().editor.add_layer()?;
    app.start_transform(TransformTarget::Layer);
    assert!(
        app.tab()
            .session
            .as_ref()
            .is_some_and(ActiveSession::is_transform)
    );
    app.open_in_new_tab(Document::new(4, 4)?, "Novo.pdn".into(), None);
    assert_eq!(app.tabs.len(), 2);
    app.switch_tab(0);
    assert!(
        app.tab()
            .session
            .as_ref()
            .is_some_and(ActiveSession::is_transform)
    );
    assert_eq!(app.tab().editor.document.layer_count(), 2);
    app.reorder_tab(0, 1);
    assert_eq!(app.active_tab, 1);
    assert_eq!(app.tabs[0].name, "Novo.pdn");
    Ok(())
}

#[test]
fn phase1_five_workflows_end_to_end() -> io::Result<()> {
    let fixture_path = fixture_path("pdn/pdn52_roundtrip_layers.pdn");
    let dir = tempfile::tempdir()?;
    let export_png = dir.path().join("workflow_export.png");
    let saved_pdn = dir.path().join("workflow_resumed.pdn");

    let mut drv = TestDriver::new(Document::new(4, 4)?);

    // 1. Open and understand a layered project (locate layer + hidden layer)
    drv.app.open_path(&drv.ctx, fixture_path);
    let _ = drv.app.settle_file_io(&drv.ctx);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (96, 64));
    assert_eq!(drv.app.tab().editor.document.layer_count(), 4);
    assert_eq!(
        drv.app.tab().editor.document.layer_name(1),
        Some("Sombra 50")
    );
    assert_eq!(
        drv.app.tab().editor.document.layer_name(2),
        Some("Camada oculta")
    );
    assert_eq!(
        drv.app.tab().editor.document.layer_properties(2),
        Some(LayerProps {
            visible: false,
            opacity: 255
        })
    );

    // Acceptance check: reorder, duplicate, merge down, then undo all three
    drv.app.tab_mut().editor.move_layer(1, 3, "move-layer")?;
    drv.app.tab_mut().editor.duplicate_layer(3)?;
    drv.app.tab_mut().editor.merge_layer_down(4)?;
    assert_eq!(drv.app.tab().editor.document.layer_count(), 4);
    for _ in 0..3 {
        assert!(drv.app.tab_mut().editor.undo()?);
    }
    assert_eq!(
        drv.app.tab().editor.document.layer_name(1),
        Some("Sombra 50")
    );
    assert_eq!(
        drv.app.tab().editor.document.layer_name(2),
        Some("Camada oculta")
    );

    // 2. Edit a layer: change opacity, draw a stroke, undo ONLY the stroke
    let before_meta = drv.app.tab().editor.document.layer_meta(1).unwrap();
    let px_before_stroke = drv.app.tab().editor.document.pixel(1, 20, 20);
    drv.app.tab_mut().editor.selected = 1;
    drv.app.tab_mut().editor.set_properties(
        1,
        LayerProps {
            visible: before_meta.visible,
            opacity: 180,
        },
    )?;
    drv.app.tab_mut().editor.record_properties(
        1,
        LayerProps {
            visible: before_meta.visible,
            opacity: before_meta.opacity,
        },
    );
    drv.app
        .tab_mut()
        .editor
        .begin_stroke(Pixel([250, 20, 20, 255]), 1);
    drv.app.tab_mut().editor.draw_to(Some((20, 20)));
    drv.app.tab_mut().editor.finish_stroke();
    assert_ne!(
        drv.app.tab().editor.document.pixel(1, 20, 20),
        px_before_stroke
    );
    drv.app.step_history(false);
    assert_eq!(
        drv.app.tab().editor.document.pixel(1, 20, 20),
        px_before_stroke
    );
    assert_eq!(
        drv.app.tab().editor.document.layer_properties(1),
        Some(LayerProps {
            visible: true,
            opacity: 180
        })
    );

    // 3. Navigate and edit a detail via zoom + scroll, then return to overview
    drv.app.tab_mut().zoom = Some(4.0);
    drv.app.tab_mut().view.scroll_to = Some(vec2(40.0, 30.0));
    drv.step();
    drv.app
        .tab_mut()
        .editor
        .begin_stroke(Pixel([10, 230, 40, 255]), 1);
    drv.app.tab_mut().editor.draw_to(Some((35, 35)));
    drv.app.tab_mut().editor.finish_stroke();
    let detail_pixel = drv.app.tab().editor.document.pixel(1, 35, 35);
    drv.app.tab_mut().zoom = None;
    drv.step();

    // 4. Export PNG and verify compositing + transparency + hidden-layer exclusion
    let expected_composite = drv.app.tab().editor.document.composite()?;
    let mut export = save_dialog(
        export_png.clone(),
        png_format(),
        WritePolicy::CreateNew,
        &drv.app.tab().editor.document,
        &drv.ctx,
    );
    export.write_to_disk()?;
    let exported = Document::read_png(BufReader::new(File::open(&export_png)?))?;
    assert_eq!(exported.composite()?, expected_composite);

    // 5. Save, close, reopen, verify all properties, and continue editing
    drv.app.tab_mut().project_path = Some(saved_pdn.clone());
    assert_eq!(
        drv.app.save_project_sync(&drv.ctx, false),
        SaveOutcome::SavedKept
    );
    drv.app.close_tab_at(0);
    drv.app.open_path(&drv.ctx, saved_pdn);
    let _ = drv.app.settle_file_io(&drv.ctx);
    assert_eq!(drv.app.tab().editor.document.dimensions(), (96, 64));
    assert_eq!(drv.app.tab().editor.document.layer_count(), 4);
    assert_eq!(
        drv.app.tab().editor.document.layer_name(1),
        Some("Sombra 50")
    );
    assert_eq!(
        drv.app.tab().editor.document.layer_properties(1),
        Some(LayerProps {
            visible: true,
            opacity: 180
        })
    );
    assert_eq!(
        drv.app.tab().editor.document.layer_properties(2),
        Some(LayerProps {
            visible: false,
            opacity: 255
        })
    );
    assert_eq!(drv.app.tab().editor.document.pixel(1, 35, 35), detail_pixel);

    drv.app.tab_mut().editor.selected = 0;
    let before_resume_px = drv.app.tab().editor.document.pixel(0, 2, 2);
    drv.app
        .tab_mut()
        .editor
        .begin_stroke(Pixel([99, 88, 77, 255]), 1);
    drv.app.tab_mut().editor.draw_to(Some((2, 2)));
    drv.app.tab_mut().editor.finish_stroke();
    assert_ne!(
        drv.app.tab().editor.document.pixel(0, 2, 2),
        before_resume_px
    );
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(
        drv.app.tab().editor.document.pixel(0, 2, 2),
        before_resume_px
    );
    Ok(())
}

#[test]
fn new_layer_names_and_engine_errors_follow_the_interface_language() -> io::Result<()> {
    for locale in i18n::Locale::all() {
        let mut driver = TestDriver::new(Document::new(8, 8)?);
        driver.app.locale = locale;
        locale.with(|| -> io::Result<()> {
            let editor = &mut driver.app.tab_mut().editor;
            editor.add_layer()?;
            editor.duplicate_layer(1)?;
            let numbered = i18n::format_logical("layer-number", &[&2]);
            let copy = i18n::format_logical("layer-copy", &[&numbered]);
            assert_eq!(editor.document.layer_name(1), Some(numbered.as_str()));
            assert_eq!(editor.document.layer_name(2), Some(copy.as_str()));
            // An error of the editing engine, shown in this language.
            let error = editor
                .commit_layer_preview(Vec::new(), "gradient")
                .expect_err("a preview of the wrong size");
            assert_eq!(i18n::error_message(&error), tr("invalid-preview-size"));
            assert_eq!(error.to_string(), "Invalid preview size");
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn geometry_fill_and_new_tab_preserve_uncommitted_sessions() -> io::Result<()> {
    use super::super::vector_tools::{ShapeParams, ShapeSession};

    let red = Pixel([240, 20, 20, 255]);
    let blue = Pixel([20, 20, 240, 255]);
    let make_shape = |color: Pixel| {
        ActiveSession::Shape(ShapeSession::new(
            egui::vec2(0.0, 0.0),
            egui::vec2(3.0, 3.0),
            color,
            color,
            ShapeParams::default(),
        ))
    };

    // 1. FlipImageX commits active shape before flipping instead of erasing it.
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.app.tab_mut().session = Some(make_shape(red));
    driver.app.execute_command(&driver.ctx, Command::FlipImageX);
    assert!(driver.app.tab().session.is_none());
    // Original rect at x=0..3 flipped horizontally lands at x=4..7.
    assert_eq!(driver.app.tab().editor.document.pixel(0, 6, 1), Some(red));

    // 2. Flatten commits active shape before flattening.
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.app.tab_mut().session = Some(make_shape(red));
    driver.app.execute_command(&driver.ctx, Command::Flatten);
    assert!(driver.app.tab().session.is_none());
    assert_eq!(driver.app.tab().editor.document.pixel(0, 1, 1), Some(red));

    // 3. open_in_new_tab keeps Tab 0 and its active session intact instead of overwriting Tab 0.
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.app.tab_mut().session = Some(make_shape(red));
    driver
        .app
        .open_in_new_tab(Document::new(4, 4)?, "opened.png".into(), None);
    assert_eq!(driver.app.tabs.len(), 2);
    assert!(driver.app.tabs[0].session.is_some());

    // 4. Fill Selection commits active session before filling the selected area.
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.app.tab_mut().session = Some(ActiveSession::Shape(ShapeSession::new(
        egui::vec2(0.0, 0.0),
        egui::vec2(7.0, 7.0),
        red,
        red,
        ShapeParams::default(),
    )));
    driver.app.tab_mut().editor.selection = Some(Selection::new(Shape::Rectangle, (5, 5), (7, 7)));
    driver.app.palette.set_primary(blue);
    driver.app.execute_command(&driver.ctx, Command::Fill);
    assert!(driver.app.tab().session.is_none());
    assert_eq!(driver.app.tab().editor.document.pixel(0, 6, 6), Some(blue));
    // Undoing Fill reveals the committed shape that was saved before Fill ran.
    assert!(driver.app.tab_mut().editor.undo()?);
    assert_eq!(driver.app.tab().editor.document.pixel(0, 6, 6), Some(red));

    // 5. Resize dialog commits active session before resizing.
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.app.tab_mut().session = Some(ActiveSession::Shape(ShapeSession::new(
        egui::vec2(0.0, 0.0),
        egui::vec2(7.0, 7.0),
        red,
        red,
        ShapeParams::default(),
    )));
    driver.app.execute_command(&driver.ctx, Command::Resize);
    let output = driver.step();
    let apply = tr("apply");
    let rect = text_rects(&output, apply)
        .into_iter()
        .last()
        .expect("resize dialog apply button");
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
    assert!(driver.app.tab().session.is_none());
    assert_eq!(driver.app.tab().editor.document.pixel(0, 4, 4), Some(red));
    Ok(())
}

#[test]
fn dropped_files_open_and_enter_submits_modal_dialogs() -> io::Result<()> {
    let fixture = fixture_path("pdn/pdn52_roundtrip_layers.pdn");
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.step();

    // Drag-and-drop opens the dropped PDN file.
    let _ = driver.ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 800.0),
            )),
            dropped_files: vec![egui::DroppedFile {
                path: Some(fixture),
                ..Default::default()
            }],
            ..Default::default()
        },
        |ctx| driver.app.ui_frame(ctx),
    );
    let _ = driver.app.settle_file_io(&driver.ctx);
    assert_eq!(driver.app.tab().editor.document.dimensions(), (96, 64));

    // Pressing Enter submits an open Resize modal dialog via Chrome::footer when unfocused.
    driver.app.execute_command(&driver.ctx, Command::Resize);
    driver.step();
    driver.step();
    assert!(driver.app.size_dialog.is_some());
    driver.send_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(driver.app.size_dialog.is_none());

    // Pressing Enter while a dialog control has focus must NOT silently confirm/close the dialog.
    driver.app.execute_command(&driver.ctx, Command::Resize);
    driver.step();
    driver.step();
    // Tab moves keyboard focus onto a dialog control.
    driver.send_key(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(driver.ctx.memory(|m| m.focused().is_some()));
    driver.send_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(
        driver.app.size_dialog.is_some(),
        "Enter on a focused body control must not bypass it to submit the dialog"
    );
    driver.send_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(driver.app.size_dialog.is_none());
    Ok(())
}

#[test]
fn pending_initial_files_open_after_gpu_texture_limit_and_preserve_errors() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "openpaintr-gui-initial-files-{}",
        std::process::id()
    ));
    struct Guard(PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _guard = Guard(dir.clone());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;

    // Save a 2100x8 PNG (exceeds egui's pre-first-frame 2048 default) and a corrupt file.
    let wide_path = dir.join("wide.png");
    let corrupt_path = dir.join("corrupt.png");
    let wide_doc = Document::new(2100, 8)?;
    let png = openpaintr_engine::files::SaveFormat::new(&Registry::builtin(), "openpaintr.png")?
        .encode(&wide_doc)?;
    std::fs::write(&wide_path, png)?;
    std::fs::write(&corrupt_path, b"not a png")?;

    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.app.pending_initial_files = vec![corrupt_path, wide_path];
    let _ = driver.ctx.run(
        egui::RawInput {
            screen_rect: Some(driver.screen),
            max_texture_side: Some(4096),
            ..Default::default()
        },
        |ctx| driver.app.ui_frame(ctx),
    );
    let _ = driver.app.settle_file_io(&driver.ctx);
    assert!(driver.app.pending_initial_files.is_empty());
    assert_eq!(
        driver.app.tab().editor.document.dimensions(),
        (2100, 8),
        "initial file wider than 2048px should open using the GPU max_texture_side"
    );
    assert!(
        matches!(driver.app.notice, Some((_, true))),
        "error from corrupt initial file must not be overwritten by subsequent File opened notice"
    );
    Ok(())
}
