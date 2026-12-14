//! Pins what the canvas shows during preview sessions before architecture plan
//! items 4.2 and 4.3 change how those frames are composited and uploaded.
//!
//! Every frame is read back from the texture the app uploads and compared with a
//! full composite of the document holding the previewed layer.

use std::collections::HashMap;

use eframe::egui::{Color32, ColorImage, ImageData, TextureId};

use super::{
    super::{
        clipboard::Image,
        geometry::{Affine, Resampling},
        gradient_tool::{GradientParams, GradientSession},
        selection::{Selection, Shape},
        session::ActiveSession,
        text_tool::{TextParams, TextSession},
        transform::{Transform, TransformTarget},
        vector_tools::{
            LineCurveParams, LineCurveSession, ShapeFillMode, ShapeKind, ShapeParams, ShapeSession,
        },
    },
    *,
};

const SIZE: (u32, u32) = (150, 110);

struct Screen {
    driver: TestDriver,
    textures: HashMap<TextureId, ColorImage>,
    /// 64-bit FNV-1a of every frame without text, whose pixels depend on the
    /// installed fonts.
    hash: u64,
}

impl Screen {
    fn step(&mut self) {
        let output = self.driver.step();
        for (id, delta) in output.textures_delta.set {
            let ImageData::Color(image) = delta.image;
            match delta.pos {
                None => {
                    self.textures.insert(id, (*image).clone());
                }
                Some([left, top]) => {
                    let Some(target) = self.textures.get_mut(&id) else {
                        continue;
                    };
                    let width = target.size[0];
                    for (y, row) in image.pixels.chunks_exact(image.size[0]).enumerate() {
                        let start = (top + y) * width + left;
                        target.pixels[start..start + row.len()].copy_from_slice(row);
                    }
                }
            }
        }
    }

    /// The full composite of the document as the current session previews it.
    fn reference(&mut self) -> io::Result<Vec<Pixel>> {
        let app = &mut self.driver.app;
        let settings = app.settings;
        let fonts = &mut app.font_catalog;
        let tab = &mut app.tabs[app.active_tab];
        let size = tab.editor.document.dimensions();
        let layer = tab.editor.selected;
        let source = tab.editor.document.layer_pixels(layer).expect("layer");
        let selection = tab.editor.selection.as_ref();
        let preview = match tab.session.as_mut() {
            Some(session @ ActiveSession::Transform(_)) if session.needs_layer_preview() => {
                let transform = session.as_transform().expect("transform");
                Some(match &transform.floating {
                    Some(floating) => {
                        tab.editor
                            .preview_floating(floating, transform.affine, transform.method)?
                    }
                    None => tab.editor.transform_pixels(
                        transform.affine,
                        transform.method,
                        transform.target == TransformTarget::Pixels,
                        transform.clone_source,
                    )?,
                })
            }
            Some(session) => session.render_layer_preview(fonts, source, size, selection, settings),
            None => None,
        };
        let Some(preview) = preview else {
            return tab.editor.document.composite();
        };
        // A copy holds the previewed layer: touching the document itself would
        // make the app redraw the whole canvas on the next frame.
        let document = &tab.editor.document;
        let mut copy = Document::new(size.0, size.1)?;
        for index in 0..document.layer_count() {
            copy.insert_layer_data(index + 1, document.clone_layer_data(index)?)?;
        }
        copy.remove_layer(0)?;
        copy.swap_layer_pixels(layer, &mut preview.into())?;
        copy.composite()
    }

    /// Shows the next frame after a change and checks it.
    #[track_caller]
    fn check(&mut self, what: &str, hashed: bool) -> io::Result<()> {
        self.driver.app.tab_mut().editor.mark_full_refresh();
        self.step();
        let expected = self.reference()?;
        let expected = pixels_to_color_image(SIZE.0 as usize, SIZE.1 as usize, &expected);
        let texture = self.driver.app.tab().image.as_ref().expect("texture").id();
        let shown = &self.textures[&texture];
        assert_eq!(shown.size, expected.size, "{what}");
        let differs = shown
            .pixels
            .iter()
            .zip(&expected.pixels)
            .position(|(shown, expected)| shown != expected);
        assert_eq!(
            differs.map(|index| (index % SIZE.0 as usize, index / SIZE.0 as usize)),
            None,
            "{what}"
        );
        if hashed {
            for byte in shown.pixels.iter().flat_map(Color32::to_array) {
                self.hash = (self.hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
            }
        }
        Ok(())
    }

    fn show(&mut self, session: ActiveSession, what: &str) -> io::Result<()> {
        let hashed = !matches!(session, ActiveSession::Text(_));
        self.driver.app.tab_mut().session = Some(session);
        self.check(what, hashed)
    }

    fn end_session(&mut self) -> io::Result<()> {
        self.driver.app.tab_mut().session = None;
        self.check("no session", true)
    }
}

/// Six layers: two below the active one, which is layer 2, and three above, of
/// which the last is hidden.
fn document(mode: u8) -> io::Result<Document> {
    let mut document = Document::new(SIZE.0, SIZE.1)?;
    for layer in 1..6 {
        document.add_layer(format!("Layer {layer}"))?;
    }
    let others = (mode + 3) % 14;
    // `(blend, opacity, share of pixels left transparent)`.
    let layers = [
        (0, 255, 0),
        (others, 180, 3),
        (mode, 220, 2),
        ((mode + 5) % 14, 150, 2),
        (0, 255, 4),
        (1, 255, 0),
    ];
    for (layer, (blend, opacity, holes)) in layers.into_iter().enumerate() {
        let pixels: Vec<Pixel> = (0..SIZE.0 * SIZE.1)
            .map(|i| {
                let seed = (i + 977 * layer as u32).wrapping_mul(2_654_435_761);
                let mut pixel = Pixel(seed.rotate_left(layer as u32 * 5 + 3).to_le_bytes());
                let block = (i % SIZE.0) / 11 + (i / SIZE.0) / 7 * 3;
                if holes > 0 && !block.is_multiple_of(holes + 1) {
                    pixel = Pixel::default();
                }
                pixel
            })
            .collect();
        document.swap_layer_pixels(layer, &mut pixels.into())?;
        document.set_layer_blend_mode(layer, BlendMode::ALL[usize::from(blend)])?;
        document.set_layer_properties(
            layer,
            LayerProps {
                visible: layer != 5,
                opacity,
            },
        )?;
    }
    Ok(document)
}

fn shape(from: (f32, f32), to: (f32, f32)) -> ActiveSession {
    ActiveSession::Shape(ShapeSession::new(
        vec2(from.0, from.1),
        vec2(to.0, to.1),
        Pixel([230, 30, 40, 200]),
        Pixel([20, 200, 90, 130]),
        ShapeParams {
            kind: ShapeKind::Star5,
            fill_mode: ShapeFillMode::Both,
            thickness: 5,
            ..ShapeParams::default()
        },
    ))
}

fn line(to: (f32, f32)) -> ActiveSession {
    ActiveSession::LineCurve(LineCurveSession::new(
        vec2(12.0, 90.0),
        vec2(to.0, to.1),
        Pixel([10, 20, 250, 255]),
        LineCurveParams {
            thickness: 7,
            ..LineCurveParams::default()
        },
    ))
}

fn transform(
    target: TransformTarget,
    shift: (f64, f64),
    degrees: f64,
    clone_source: bool,
) -> ActiveSession {
    let mut affine = Affine::centered(SIZE);
    affine.shift = shift;
    affine.degrees = degrees;
    affine.scale = (0.7, 0.8);
    let bounds = (vec2(0.0, 0.0), vec2(SIZE.0 as f32, SIZE.1 as f32));
    let mut transform = Transform::new(target, affine, bounds);
    transform.method = Resampling::Bilinear;
    transform.clone_source = clone_source;
    ActiveSession::Transform(transform)
}

fn floating(shift: (f64, f64)) -> ActiveSession {
    let image = Image {
        size: (23, 17),
        origin: (30, 20),
        pixels: (0..23 * 17_u32)
            .map(|i| Pixel([(i % 256) as u8, 90, 200, 60 + (i % 190) as u8]))
            .collect(),
    };
    let mut affine = Affine::centered(SIZE);
    affine.shift = shift;
    let bounds = (vec2(30.0, 20.0), vec2(53.0, 37.0));
    ActiveSession::Transform(Transform::with_floating(affine, bounds, image))
}

fn text(content: &str, at: (f32, f32)) -> ActiveSession {
    let mut session = TextSession::new(
        vec2(at.0, at.1),
        Pixel([250, 250, 20, 255]),
        TextParams {
            size_px: 22.0,
            italic: true,
            underline: true,
            ..TextParams::default()
        },
    );
    session.text = content.into();
    ActiveSession::Text(session)
}

fn gradient(end: (f32, f32)) -> ActiveSession {
    ActiveSession::Gradient(GradientSession::new(
        vec2(20.0, 30.0),
        vec2(end.0, end.1),
        Pixel([200, 40, 40, 200]),
        Pixel([40, 40, 200, 60]),
        false,
        GradientParams::default(),
    ))
}

fn sessions(screen: &mut Screen) -> io::Result<()> {
    // Content that moves, grows, shrinks, and leaves the canvas. Each session
    // follows another without a frame between them.
    for (from, to) in [
        ((5.0, 5.0), (60.0, 50.0)),
        ((70.0, 40.0), (140.0, 105.0)),
        ((90.0, 60.0), (110.0, 80.0)),
        ((-40.0, -30.0), (30.0, 25.0)),
        ((200.0, 200.0), (240.0, 240.0)),
        ((40.0, 20.0), (100.0, 90.0)),
    ] {
        screen.show(shape(from, to), "shape")?;
    }
    for end in [(100.0, 20.0), (140.0, 100.0), (30.0, 80.0)] {
        screen.show(line(end), "line")?;
    }
    for end in [(120.0, 80.0), (30.0, 100.0)] {
        screen.show(gradient(end), "gradient")?;
    }
    for (content, at) in [
        ("Pa", (10.0, 10.0)),
        ("Paint it\nall", (40.0, 30.0)),
        ("P", (90.0, 70.0)),
    ] {
        screen.show(text(content, at), "text")?;
    }
    screen.show(text("", (90.0, 70.0)), "empty text")?;
    screen.end_session()?;
    for (shift, degrees) in [
        ((12.0, 0.0), 0.0),
        ((-30.0, 18.0), 30.0),
        ((60.0, 50.0), 75.0),
    ] {
        screen.show(
            transform(TransformTarget::Layer, shift, degrees, false),
            "layer",
        )?;
    }
    for shift in [(5.0, 3.0), (-60.0, -20.0), (40.0, 12.0)] {
        screen.show(floating(shift), "floating")?;
    }
    screen.end_session()?;

    let selection = Selection::new_with_aa(Shape::Ellipse, (20, 15), (95, 80), AaMode::Ssaa4x4);
    screen.driver.app.tab_mut().editor.selection = Some(selection);
    screen.show(shape((10.0, 10.0), (120.0, 90.0)), "selected shape")?;
    screen.show(gradient((100.0, 70.0)), "selected gradient")?;
    for (shift, clone_source) in [
        ((18.0, 6.0), false),
        ((-14.0, 25.0), false),
        ((30.0, -9.0), true),
        ((31.0, -9.0), false),
    ] {
        screen.show(
            transform(TransformTarget::Pixels, shift, 15.0, clone_source),
            "selected pixels",
        )?;
    }
    screen.show(
        transform(TransformTarget::Layer, (4.0, 4.0), 10.0, false),
        "layer after pixels",
    )?;
    screen.show(shape((60.0, 40.0), (90.0, 70.0)), "shape after layer")?;
    screen.driver.app.tab_mut().editor.selection = None;
    screen.check("selection removed", true)?;
    screen.end_session()
}

fn editor(screen: &mut Screen) -> &mut Editor {
    &mut screen.driver.app.tab_mut().editor
}

/// Changes to the document while a session stays open.
fn changes_during_a_session(screen: &mut Screen) -> io::Result<()> {
    screen.show(shape((30.0, 30.0), (80.0, 75.0)), "before changes")?;
    editor(screen).document.set_layer_properties(
        0,
        LayerProps {
            visible: true,
            opacity: 90,
        },
    )?;
    screen.check("opacity below", true)?;
    editor(screen).document.set_layer_properties(
        1,
        LayerProps {
            visible: false,
            opacity: 180,
        },
    )?;
    screen.check("hidden below", true)?;
    editor(screen)
        .document
        .set_layer_blend_mode(1, BlendMode::ALL[12])?;
    editor(screen).document.set_layer_properties(
        1,
        LayerProps {
            visible: true,
            opacity: 255,
        },
    )?;
    screen.check("blend below", true)?;
    editor(screen)
        .document
        .set_pixel(0, 3, 4, Pixel([1, 2, 3, 255]))?;
    screen.check("pixel below", true)?;
    editor(screen)
        .document
        .set_pixel(3, 140, 100, Pixel([9, 8, 7, 255]))?;
    screen.check("pixel above", true)?;
    editor(screen).document.set_layer_properties(
        2,
        LayerProps {
            visible: true,
            opacity: 40,
        },
    )?;
    screen.check("active opacity", true)?;
    editor(screen).document.set_layer_properties(
        2,
        LayerProps {
            visible: false,
            opacity: 40,
        },
    )?;
    screen.check("active hidden", true)?;
    editor(screen).document.set_layer_properties(
        2,
        LayerProps {
            visible: true,
            opacity: 220,
        },
    )?;
    editor(screen).document.move_layer(0, 4)?;
    screen.check("moved below to above", true)?;
    editor(screen).document.move_layer(3, 0)?;
    screen.check("moved above to below", true)?;
    editor(screen).document.remove_layer(0)?;
    editor(screen).selected = 1;
    screen.check("removed below", true)?;
    editor(screen).selected = 0;
    screen.check("another active layer", true)?;
    editor(screen).selected = 4;
    screen.check("top active layer", true)?;
    editor(screen).document.add_layer("Added")?;
    editor(screen)
        .document
        .fill_layer(5, Pixel([0, 90, 0, 70]))?;
    screen.check("added above", true)?;
    screen.end_session()
}

#[test]
fn preview_frames_equal_the_full_composite() -> io::Result<()> {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    for mode in 0..14 {
        let mut screen = Screen {
            driver: TestDriver::new(Document::new(1, 1)?),
            textures: HashMap::new(),
            hash,
        };
        screen
            .driver
            .app
            .open_in_new_tab(document(mode)?, "preview".into(), None);
        screen.driver.app.tab_mut().editor.selected = 2;
        screen.check("open", true)?;
        sessions(&mut screen)?;
        changes_during_a_session(&mut screen)?;
        hash = screen.hash;
    }
    // Updated for SSAA gradient Bayer dithering, arrow cap scaling, and
    // owner-approved Lote 9 Option B shape/line AA improvements.
    assert_eq!(
        hash, 0xfc2c_9ad6_231d_8f65,
        "behavior changed; actual: {hash:#018x}"
    );
    Ok(())
}
