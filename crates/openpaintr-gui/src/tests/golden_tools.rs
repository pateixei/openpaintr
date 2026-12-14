//! Pins how every tool answers the pointer before architecture plan item 5.2
//! moves each tool's event handling out of the canvas.
//!
//! Scripted gestures drive the app through its events. After every frame the
//! test records what a gesture can change: pixels, selection, colors, zoom and
//! scrolling, sessions and gestures in progress, the cursor, and the shapes
//! painted over the canvas.

use super::{
    super::{mouse_shortcuts::MouseBindings, selection::Selection, session::ActiveSession},
    *,
};

const SIZE: (u32, u32) = (96, 64);

/// 64-bit FNV-1a.
struct Hash(u64);

impl Hash {
    fn bytes(&mut self, bytes: impl IntoIterator<Item = u8>) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn text(&mut self, text: &str) {
        self.bytes(text.bytes());
        self.bytes([0]);
    }

    /// Positions are rounded: layout arithmetic is not exact.
    fn number(&mut self, value: f32) {
        self.bytes(((value * 4.0).round() as i64).to_le_bytes());
    }
}

const TOOLS: [Tool; 17] = [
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

struct Run {
    driver: TestDriver,
    hash: Hash,
}

impl Run {
    fn new(tool: Tool, adobe: bool, selected: bool) -> io::Result<Self> {
        let mut document = Document::new(SIZE.0, SIZE.1)?;
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let block = (x / 24 + y / 20 * 2) % 5;
                let pixel = Pixel([
                    40 * block as u8,
                    200 - 30 * block as u8,
                    90,
                    if block == 4 { 120 } else { 255 },
                ]);
                document.set_pixel(0, x, y, pixel)?;
            }
        }
        let mut driver = TestDriver::new(document);
        if adobe {
            let bindings = MouseAction::ALL
                .iter()
                .map(|action| {
                    let gestures = action.defaults(shortcuts::Base::Adobe);
                    let gestures = gestures.iter().map(|&g| g.to_owned()).collect();
                    (action.id().to_owned(), gestures)
                })
                .collect();
            driver.app.shortcuts.mouse = MouseBindings::compile(&bindings).expect("bindings");
        }
        // Leaving the eyedropper after a sample is an option.
        driver.app.tool_settings.eyedropper_stay = !selected;
        driver.app.activate_tool(tool);
        driver.app.tab_mut().zoom = Some(4.0);
        if selected {
            driver.app.tab_mut().editor.selection = Some(Selection::new_with_aa(
                Shape::Ellipse,
                (20, 10),
                (70, 50),
                AaMode::Ssaa4x4,
            ));
        }
        for _ in 0..3 {
            driver.step();
        }
        Ok(Self {
            driver,
            hash: Hash(0xcbf2_9ce4_8422_2325),
        })
    }

    fn canvas(&self) -> Rect {
        self.driver
            .ctx
            .read_response(egui::Id::new(CANVAS_ID))
            .expect("canvas")
            .rect
    }

    /// The screen position of a document position.
    fn at(&self, x: f32, y: f32) -> egui::Pos2 {
        let zoom = self.driver.app.tab().display_zoom;
        self.canvas().min + vec2(x, y) * zoom
    }

    fn frame(&mut self, modifiers: egui::Modifiers, events: Vec<egui::Event>) {
        let output = self.driver.run(modifiers, events);
        self.record(&output);
    }

    fn record(&mut self, output: &egui::FullOutput) {
        let canvas = self.driver.ctx.read_response(egui::Id::new(CANVAS_ID));
        let hash = &mut self.hash;
        let app = &self.driver.app;
        let tab = app.tab();
        hash.text(&format!(
            "{:?} {:?}",
            app.tool, output.platform_output.cursor_icon
        ));
        // Text pixels depend on the installed fonts.
        if app.tool != Tool::Text {
            for layer in 0..tab.editor.document.layer_count() {
                let pixels = tab.editor.document.layer_pixels(layer).expect("layer");
                hash.bytes(pixels.iter().flat_map(|pixel| pixel.0));
            }
        }
        match &tab.editor.selection {
            None => hash.bytes([0]),
            Some(selection) => hash.bytes(
                (0..SIZE.1)
                    .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
                    .map(|point| selection.coverage_u8(point)),
            ),
        }
        hash.bytes(app.palette.primary().0);
        hash.bytes(app.palette.secondary().0);
        hash.number(tab.display_zoom);
        hash.number(tab.view.offset.x / 4.0);
        hash.number(tab.view.offset.y / 4.0);
        hash.text(&format!(
            "{} {} {:?} {:?} {:?} {} {} {} {} {} {:?} {:?}",
            tab.editor.undo_len(),
            tab.editor.selected,
            tab.clone_anchor,
            tab.clone_offset,
            app.tool_settings.recolor_target.map(|pixel| pixel.0),
            app.tool_size_popup,
            tab.stroke_gesture.is_some(),
            tab.selection_gesture.is_some(),
            tab.pan_gesture.is_some(),
            tab.zoom_drag.is_some(),
            tab.selection_path,
            app.notice.as_ref().map(|notice| notice.1),
        ));
        match &tab.session {
            None => hash.text("none"),
            Some(ActiveSession::Gradient(g)) => {
                for value in [g.start.x, g.start.y, g.end.x, g.end.y] {
                    hash.number(value);
                }
                hash.bytes([u8::from(g.swapped)]);
            }
            Some(ActiveSession::LineCurve(line)) => {
                for point in line.points {
                    hash.number(point.x);
                    hash.number(point.y);
                }
            }
            Some(ActiveSession::Shape(shape)) => {
                for value in [
                    shape.bounds.0.x,
                    shape.bounds.0.y,
                    shape.bounds.1.x,
                    shape.bounds.1.y,
                    shape.affine.shift.0 as f32,
                    shape.affine.shift.1 as f32,
                    shape.affine.degrees as f32,
                ] {
                    hash.number(value);
                }
            }
            Some(ActiveSession::Text(text)) => {
                hash.text(&text.text);
                hash.number(text.anchor.x);
                hash.number(text.anchor.y);
            }
            Some(ActiveSession::Transform(transform)) => {
                hash.number(transform.affine.shift.0 as f32);
                hash.number(transform.affine.shift.1 as f32);
                hash.number(transform.affine.degrees as f32);
            }
            Some(ActiveSession::CanvasResize(resize)) => {
                hash.text(&format!("{:?}", resize.preview_size));
            }
            Some(ActiveSession::Operation(operation)) => {
                hash.text(operation.operation.descriptor().id.as_str());
            }
        }
        // What is painted over the image, in document units.
        let Some(canvas) = canvas.map(|response| response.rect) else {
            return;
        };
        let zoom = tab.display_zoom;
        for clipped in &output.shapes {
            let near = canvas.expand(30.0);
            if clipped.clip_rect.width() > 1000.0 || !clipped.clip_rect.intersects(canvas) {
                continue;
            }
            let mut add = |kind: u8, points: &[egui::Pos2]| {
                if points.iter().all(|&point| near.contains(point)) {
                    hash.bytes([kind]);
                    for &point in points {
                        let at = (point - canvas.min) / zoom;
                        hash.number(at.x);
                        hash.number(at.y);
                    }
                }
            };
            match &clipped.shape {
                egui::Shape::LineSegment { points, .. } => add(1, points),
                egui::Shape::Path(path) => add(2, &path.points),
                egui::Shape::Circle(circle) => add(
                    3,
                    &[circle.center, circle.center + vec2(circle.radius, 0.0)],
                ),
                egui::Shape::Rect(rect) => add(4, &[rect.rect.min, rect.rect.max]),
                _ => {}
            }
        }
    }

    fn pointer(
        &mut self,
        position: egui::Pos2,
        button: Option<(PointerButton, bool)>,
        modifiers: egui::Modifiers,
    ) {
        let mut events = vec![egui::Event::PointerMoved(position)];
        if let Some((button, pressed)) = button {
            events.push(egui::Event::PointerButton {
                pos: position,
                button,
                pressed,
                modifiers,
            });
        }
        self.frame(modifiers, events);
    }

    /// Frames between gestures, long enough not to make a double click.
    fn pause(&mut self) {
        for _ in 0..10 {
            self.frame(egui::Modifiers::NONE, Vec::new());
        }
    }

    fn click(&mut self, x: f32, y: f32, button: PointerButton, modifiers: egui::Modifiers) {
        let position = self.at(x, y);
        self.pointer(position, None, modifiers);
        self.pointer(position, Some((button, true)), modifiers);
        self.pointer(position, Some((button, false)), modifiers);
        self.frame(egui::Modifiers::NONE, Vec::new());
    }

    /// Drags through document positions, optionally pressing other modifiers
    /// once the drag is under way.
    fn drag(
        &mut self,
        path: &[(f32, f32)],
        button: PointerButton,
        modifiers: egui::Modifiers,
        later: egui::Modifiers,
    ) {
        let points: Vec<egui::Pos2> = path.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.pointer(points[0], None, modifiers);
        self.pointer(points[0], Some((button, true)), modifiers);
        for &point in &points[1..] {
            self.pointer(point, None, later);
        }
        let last = *points.last().expect("a path");
        self.pointer(last, Some((button, false)), later);
        self.frame(egui::Modifiers::NONE, Vec::new());
    }

    fn key(&mut self, key: egui::Key, pressed: bool) {
        self.frame(
            egui::Modifiers::NONE,
            vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}

/// The gestures one tool receives with one button and one set of modifiers.
fn gestures(run: &mut Run, button: PointerButton, modifiers: egui::Modifiers) {
    let none = egui::Modifiers::NONE;
    run.pointer(run.at(30.0, 20.0), None, modifiers);
    run.click(30.0, 20.0, button, modifiers);
    run.pause();
    run.drag(
        &[(26.0, 18.0), (34.0, 24.0), (52.0, 40.0), (64.0, 30.0)],
        button,
        modifiers,
        modifiers,
    );
    run.pause();
    // Shift joins a drag under way.
    run.drag(
        &[(40.0, 30.0), (45.0, 33.0), (58.0, 36.0)],
        button,
        modifiers,
        modifiers | egui::Modifiers::SHIFT,
    );
    run.pause();
    // Handles of whatever session is open, then a click away from it.
    run.drag(&[(58.0, 36.0), (70.0, 44.0)], button, none, none);
    run.pause();
    run.click(88.0, 56.0, button, modifiers);
    run.pause();
    // A drag that leaves the image, and clicks beside it.
    run.drag(&[(80.0, 8.0), (120.0, -12.0)], button, modifiers, modifiers);
    run.pause();
    run.click(110.0, 70.0, button, modifiers);
    run.pause();
    run.click(5.0, 5.0, PointerButton::Primary, none);
}

#[test]
fn every_tool_answers_the_pointer_as_before() -> io::Result<()> {
    let command = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    let all_modifiers = [
        egui::Modifiers::NONE,
        egui::Modifiers::SHIFT,
        command,
        egui::Modifiers::ALT,
        command | egui::Modifiers::SHIFT,
    ];
    let mut results = Vec::new();
    for tool in TOOLS {
        let mut total = Hash(0xcbf2_9ce4_8422_2325);
        for adobe in [false, true] {
            for (variant, &modifiers) in all_modifiers.iter().enumerate() {
                for button in [PointerButton::Primary, PointerButton::Secondary] {
                    let mut run = Run::new(tool, adobe, variant % 2 == 1)?;
                    gestures(&mut run, button, modifiers);
                    total.bytes(run.hash.0.to_le_bytes());
                }
            }
            for selected in [false, true] {
                // Middle drag, Space held, and Space with modifiers.
                let mut run = Run::new(tool, adobe, selected)?;
                let none = egui::Modifiers::NONE;
                // Shift joining the first drag, then Enter.
                let shift = egui::Modifiers::SHIFT;
                let first = [(22.0, 20.0), (33.0, 27.0), (61.0, 36.0)];
                run.drag(&first, PointerButton::Primary, none, shift);
                run.key(egui::Key::Enter, true);
                run.key(egui::Key::Enter, false);
                run.pause();
                run.drag(
                    &[(30.0, 20.0), (50.0, 34.0)],
                    PointerButton::Middle,
                    none,
                    none,
                );
                run.pause();
                run.key(egui::Key::Space, true);
                run.drag(
                    &[(30.0, 20.0), (44.0, 26.0)],
                    PointerButton::Primary,
                    none,
                    none,
                );
                run.click(40.0, 30.0, PointerButton::Primary, command);
                run.click(40.0, 30.0, PointerButton::Primary, egui::Modifiers::ALT);
                run.key(egui::Key::Space, false);
                run.pause();
                // Resizing the canvas from its corner, committed by a click
                // outside it.
                run.click(96.0, 64.0, PointerButton::Primary, command);
                run.click(96.0, 64.0, PointerButton::Primary, command);
                run.drag(
                    &[(96.0, 64.0), (110.0, 72.0)],
                    PointerButton::Primary,
                    none,
                    none,
                );
                run.key(egui::Key::Escape, true);
                run.key(egui::Key::Escape, false);
                run.pause();
                // A double click, and sessions started by command.
                run.click(48.0, 32.0, PointerButton::Primary, none);
                run.click(48.0, 32.0, PointerButton::Primary, none);
                run.pause();
                run.driver.app.start_transform(TransformTarget::Layer);
                run.frame(none, Vec::new());
                run.drag(
                    &[(48.0, 32.0), (56.0, 38.0)],
                    PointerButton::Primary,
                    none,
                    none,
                );
                run.drag(
                    &[(20.0, 10.0), (10.0, 20.0)],
                    PointerButton::Secondary,
                    none,
                    none,
                );
                run.pause();
                run.click(90.0, 60.0, PointerButton::Primary, none);
                total.bytes(run.hash.0.to_le_bytes());
            }
        }
        results.push((format!("{tool:?}"), total.0));
    }
    let table: String = results
        .iter()
        .map(|(name, hash)| format!("    (\"{name}\", {hash:#018x}),\n"))
        .collect();
    let expected: String = GOLDEN
        .iter()
        .map(|(name, hash)| format!("    (\"{name}\", {hash:#018x}),\n"))
        .collect();
    assert_eq!(table, expected, "behavior changed; actual:\n{table}");
    Ok(())
}

/// The toolbar shows the same labels, in order, for every tool, at a wide and a
/// narrow window.
#[test]
fn every_tool_shows_its_options_as_before() -> io::Result<()> {
    fn texts(shape: &egui::Shape, found: &mut Vec<(i64, i64, String)>) {
        match shape {
            egui::Shape::Text(text) => found.push((
                text.pos.y.round() as i64,
                text.pos.x.round() as i64,
                text.galley.text().to_owned(),
            )),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, found)),
            _ => {}
        }
    }
    let mut table = String::new();
    for tool in TOOLS {
        let mut hash = Hash(0xcbf2_9ce4_8422_2325);
        for (width, height) in [(1600.0, 900.0), (1000.0, 700.0), (780.0, 600.0)] {
            let mut driver = TestDriver::with_screen(Document::new(SIZE.0, SIZE.1)?, width, height);
            driver.app.activate_tool(tool);
            driver.step();
            let output = driver.step();
            let mut found = Vec::new();
            for clipped in &output.shapes {
                texts(&clipped.shape, &mut found);
            }
            // The command bar and its second row, below the menu bar.
            found.retain(|(y, _, _)| (30..110).contains(y));
            found.sort();
            for (_, _, text) in found {
                hash.text(&text);
            }
            hash.bytes([0xff]);
        }
        table.push_str(&format!("{tool:?} {:016x}\n", hash.0));
    }
    assert_eq!(table, OPTIONS, "behavior changed; actual:\n{table}");
    Ok(())
}

const OPTIONS: &str = "\
Brush fe6afa76450dc904\n\
Pencil 65a6faf3803179a2\n\
Bucket 2ad87bbcb3353f10\n\
Eraser 5db8737cc52a98fe\n\
Eyedropper 5ffdaa209a4af71b\n\
CloneStamp cf898d781589fa96\n\
Recolor 4628fe8a0d7005d8\n\
Gradient 01041d759c4d944a\n\
LineCurve 3b2a9f0850537f96\n\
DrawShape 95f89929360fc8ad\n\
Text 6bdb38771d87e259\n\
Select(Rectangle) c6933b3fd71071fa\n\
Select(Ellipse) 70671476a333600f\n\
Lasso 12f70876792905f9\n\
Wand 09253b101cb58ac1\n\
Pan 75ad9e561448a44d\n\
Zoom 8663923128bc959b\n\
";

// Recorded again for approved Phase 2 code-review fixes:
// - dock/layer exclusion on canvas corner resize hit-test
// - Layers opacity slider width calculation fix
// - EyedropperComposite right-click secondary color, SelectionRelocate button exclusion
// - SelectSquare live binding without hardcoded Shift, Zoom deselects_outside=false + press_doc
// - Gradient SSAA Bayer dithering & Analytical ellipse_coverage margin
// - Lote 2 UI/UX improvements (owner-approved): live brush radius hover circle,
//   overscroll backdrop panning, and profile-aware ZoomOut cursor
// - Lote 9 Option B shape AA & canvas presentation (owner-approved):
//   TransformState::new defaults to Bilinear resampling, physical-pixel canvas
//   rect snapping, 0.05px curve tolerance, single-pass ShapeFillMode::Both,
//   JOIN_MITER on polygonal shapes, and smooth Catmull-Rom Freeform
const GOLDEN: &[(&str, u64)] = &[
    ("Brush", 0x3cc7_d042_815e_fa69),
    ("Pencil", 0x59d4_1581_d83b_3a8f),
    ("Bucket", 0xe773_5b48_fbef_9095),
    ("Eraser", 0x0031_e09e_375e_6d80),
    ("Eyedropper", 0xa834_14b3_508c_36ee),
    ("CloneStamp", 0xbc6f_ca1d_96a5_81c9),
    ("Recolor", 0x7d4a_c558_e28b_18ab),
    ("Gradient", 0x9fb2_51d0_19e1_c3b1),
    ("LineCurve", 0x69ea_afe6_6dd1_f37b),
    ("DrawShape", 0x7491_cca6_1dd2_c25d),
    ("Text", 0xed47_6463_3592_6fc0),
    ("Select(Rectangle)", 0x020d_818a_02c8_fc73),
    ("Select(Ellipse)", 0x40fc_18c8_eca7_fab4),
    ("Lasso", 0x67c3_33e4_e0ad_d87e),
    ("Wand", 0x5521_265a_543a_c6b1),
    ("Pan", 0xd7f1_3684_3ff4_b3c4),
    ("Zoom", 0x7733_807b_8e8e_3e57),
];
