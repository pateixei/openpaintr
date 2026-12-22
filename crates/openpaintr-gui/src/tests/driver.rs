//! Drives the app headlessly: input events in, frame output back.

use super::*;

pub(super) fn fixture_path(name: &str) -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .join("tests/fixtures")
        .join(name)
}

pub(super) struct TestDriver {
    pub(super) ctx: egui::Context,
    pub(super) app: App,
    pub(super) screen: Rect,
    pub(super) time: f64,
}

impl TestDriver {
    pub(super) fn new(doc: Document) -> Self {
        Self::with_screen(doc, 1280.0, 800.0)
    }

    pub(super) fn with_screen(doc: Document, w: f32, h: f32) -> Self {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, doc);
        // Most tests work in the layers card: its panel stays open.
        app.dock.show(DockMode::Layers);
        app.dock.pinned = true;
        Self {
            ctx,
            app,
            screen: Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)),
            time: 0.0,
        }
    }

    pub(super) fn run(
        &mut self,
        modifiers: egui::Modifiers,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(self.screen),
            modifiers,
            time: Some(self.time),
            events,
            ..Default::default()
        };
        self.time += 0.05;
        let output = self.ctx.run(input, |ctx| self.app.ui_frame(ctx));
        let _ = self.app.settle_file_io(&self.ctx);
        output
    }

    pub(super) fn step(&mut self) -> egui::FullOutput {
        self.run(egui::Modifiers::NONE, Vec::new())
    }

    pub(super) fn send_key(
        &mut self,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) -> egui::FullOutput {
        self.run(
            modifiers,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
        )
    }

    pub(super) fn press_key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.run(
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

    pub(super) fn click(
        &mut self,
        pos: egui::Pos2,
        button: PointerButton,
        modifiers: egui::Modifiers,
    ) {
        for pressed in [true, false] {
            self.run(
                modifiers,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers,
                    },
                ],
            );
        }
    }

    pub(super) fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.run(
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        self.run(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(to)]);
        self.run(
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(to),
                egui::Event::PointerButton {
                    pos: to,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

/// Where the frame drew `text`, top to bottom and left to right.
pub(super) fn text_rects(output: &egui::FullOutput, text: &str) -> Vec<Rect> {
    fn find(shape: &egui::Shape, text: &str, found: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Text(shape) if shape.galley.text() == text => {
                found.push(Rect::from_min_size(shape.pos, shape.galley.size()));
            }
            egui::Shape::Vec(shapes) => {
                shapes.iter().for_each(|shape| find(shape, text, found));
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for clipped in &output.shapes {
        find(&clipped.shape, text, &mut found);
    }
    found.sort_by(|a, b| {
        (a.top(), a.left())
            .partial_cmp(&(b.top(), b.left()))
            .unwrap()
    });
    found
}

/// Presses at `from`, moves there in steps, and releases.
pub(super) fn drag_slowly(driver: &mut TestDriver, from: egui::Pos2, to: egui::Pos2) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut frames = vec![vec![egui::Event::PointerMoved(from), button(from, true)]];
    for step in [0.25, 0.5, 0.75, 1.0] {
        frames.push(vec![egui::Event::PointerMoved(from.lerp(to, step))]);
    }
    frames.push(vec![button(to, false)]);
    frames.push(Vec::new());
    for events in frames {
        driver.run(egui::Modifiers::NONE, events);
    }
}
