//! Each command writes, byte for byte, what the same engine operation of the
//! interface produces: the interface applies the operation, installs the result
//! in the editor, and saves it with a `SaveFormat`.

use std::{
    ffi::OsString,
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
    process::ExitCode,
};

use openpaintr_cli::{Cli, execute, execute_with_operations, operation_list, run};
use openpaintr_codecs::Registry;
use openpaintr_core::{BlendMode, BuiltinProfile, Document, LayerProps, Pixel};
use openpaintr_engine::{
    editor::Editor,
    files::SaveFormat,
    geometry::{self, Orthogonal, Resampling},
    operations::{self, apply_to_editor},
};

/// A directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> io::Result<Self> {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("commands-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Three layers that differ in pixels, visibility, opacity, and blend mode, on a
/// canvas that is not square.
fn sample() -> io::Result<Document> {
    let mut document = Document::new(23, 14)?;
    let top = document.add_layer("Shade")?;
    let hidden = document.add_layer("Hidden")?;
    for y in 0..14 {
        for x in 0..23 {
            let (x8, y8) = ((x * 11) as u8, (y * 17) as u8);
            document.set_pixel(0, x, y, Pixel([x8, y8, 90, 255]))?;
            if x > 4 && y > 2 {
                document.set_pixel(top, x, y, Pixel([y8, 200, x8, (x * 9 + y) as u8]))?;
            }
            document.set_pixel(hidden, x, y, Pixel([9, 8, 7, 100]))?;
        }
    }
    document.set_layer_blend_mode(top, BlendMode::Multiply)?;
    document.set_layer_properties(
        top,
        LayerProps {
            visible: true,
            opacity: 180,
        },
    )?;
    document.set_layer_properties(
        hidden,
        LayerProps {
            visible: false,
            opacity: 60,
        },
    )?;
    Ok(document)
}

fn pdn(document: &Document) -> io::Result<Vec<u8>> {
    SaveFormat::new(&Registry::builtin(), "openpaintr.pdn")?.encode(document)
}

fn png(document: &Document) -> io::Result<Vec<u8>> {
    SaveFormat::new(&Registry::builtin(), "openpaintr.png")?.encode(document)
}

/// The document as the commands read it back from the sample file.
fn opened(bytes: &[u8]) -> io::Result<Document> {
    Document::read_pdn(Cursor::new(bytes))
}

fn invoke(arguments: &[&dyn AsRef<std::ffi::OsStr>]) -> Result<(), Vec<String>> {
    let arguments = std::iter::once(OsString::from("openpaintr"))
        .chain(arguments.iter().map(|value| value.as_ref().to_owned()));
    let cli = <Cli as clap::Parser>::try_parse_from(arguments)
        .map_err(|error| vec![error.to_string()])?;
    execute(cli.command)
}

/// What the interface saves after a command of its Image menu.
fn installed(
    document: Document,
    operation: impl Fn(&Document) -> io::Result<Document>,
) -> io::Result<Document> {
    let mut editor = Editor::new(document);
    let result = operation(&editor.document)?;
    editor.replace_geometry(result, 0, "operation")?;
    Ok(editor.document)
}

type Operation = Box<dyn Fn(&Document) -> io::Result<Document>>;

/// What the interface does for the Color Profile dialog.
fn profiled(change: impl Fn(&mut Editor) -> io::Result<bool> + 'static) -> Operation {
    Box::new(move |document| {
        // A copy of the document, as saving and reading it gives.
        let mut editor = Editor::new(opened(&pdn(document)?)?);
        change(&mut editor)?;
        Ok(editor.document)
    })
}

#[test]
fn image_commands_match_the_interface_operations() -> io::Result<()> {
    let resize = |size, method| -> Operation {
        Box::new(move |document| geometry::resize(document, size, method))
    };
    let canvas = |size, anchor| -> Operation {
        Box::new(move |document: &Document| {
            let offset = geometry::anchor_offset(document.dimensions(), size, anchor);
            geometry::canvas_size(document, size, offset)
        })
    };
    let orthogonal = |operation| -> Operation {
        Box::new(move |document| geometry::orthogonal(document, operation))
    };
    let cases: Vec<(&[&str], Operation)> = vec![
        (
            &["flatten"],
            Box::new(|document| geometry::flatten(document, "Merged image")),
        ),
        (
            &["assign-profile", "--profile", "adobe-rgb"],
            profiled(|editor| editor.assign_profile(BuiltinProfile::AdobeRgb.bytes())),
        ),
        (
            &["convert-profile", "--profile", "display-p3"],
            profiled(|editor| editor.convert_profile(BuiltinProfile::DisplayP3.bytes(), false)),
        ),
        (
            &[
                "convert-profile",
                "--profile",
                "prophoto-rgb",
                "--black-point-compensation",
            ],
            profiled(|editor| editor.convert_profile(BuiltinProfile::ProPhotoRgb.bytes(), true)),
        ),
        (
            &["resize", "--width", "40", "--height", "9"],
            resize((40, 9), Resampling::Antialiased),
        ),
        // One side keeps the proportions of 23 x 14.
        (
            &["resize", "--width", "46", "--method", "nearest"],
            resize((46, 28), Resampling::Nearest),
        ),
        (
            &["resize", "--height", "7", "--method", "bilinear"],
            resize((12, 7), Resampling::Bilinear),
        ),
        (
            &["canvas-size", "--width", "30", "--height", "9"],
            canvas((30, 9), (1, 1)),
        ),
        (
            &["canvas-size", "--width", "30", "--anchor", "top-left"],
            canvas((30, 14), (0, 0)),
        ),
        (
            &["canvas-size", "--height", "20", "--anchor", "bottom-right"],
            canvas((23, 20), (2, 2)),
        ),
        (
            &["canvas-size", "--width", "11", "--anchor", "right"],
            canvas((11, 14), (2, 1)),
        ),
        (
            &["rotate", "--degrees", "90"],
            orthogonal(Orthogonal::Clockwise),
        ),
        (
            &["rotate", "--degrees", "180"],
            orthogonal(Orthogonal::HalfTurn),
        ),
        (
            &["rotate", "--degrees", "270"],
            orthogonal(Orthogonal::Counterclockwise),
        ),
        (
            &["flip", "--direction", "horizontal"],
            orthogonal(Orthogonal::FlipX),
        ),
        (
            &["flip", "--direction", "vertical"],
            orthogonal(Orthogonal::FlipY),
        ),
        (&["convert"], Box::new(|document| opened(&pdn(document)?))),
    ];
    let scratch = Scratch::new("image")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    for (index, (command, operation)) in cases.iter().enumerate() {
        let expected = installed(opened(&bytes)?, operation)?;
        for (extension, encode) in [
            ("pdn", pdn as fn(&Document) -> io::Result<Vec<u8>>),
            ("png", png),
        ] {
            let output = scratch.path(&format!("{index}.{extension}"));
            let mut arguments: Vec<&dyn AsRef<std::ffi::OsStr>> =
                command.iter().map(|word| word as _).collect();
            arguments.push(&input);
            arguments.push(&output);
            invoke(&arguments).map_err(|errors| io::Error::other(errors.join("\n")))?;
            let mut expected = encode(&expected)?;
            // The "convert" case builds its expectation by saving and reading.
            if command == &["convert"] {
                expected = encode(&opened(&bytes)?)?;
            }
            assert_eq!(fs::read(&output)?, expected, "{command:?} {extension}");
        }
    }
    Ok(())
}

#[test]
fn png_input_is_opened_as_in_the_interface() -> io::Result<()> {
    let scratch = Scratch::new("png")?;
    let (input, output) = (scratch.path("image.png"), scratch.path("image.pdn"));
    fs::write(&input, png(&sample()?)?)?;
    invoke(&[&"convert", &input, &output]).expect("convert");
    // The interface names the layer of an image with its "background" text.
    let mut expected = Document::read_png(Cursor::new(fs::read(&input)?))?;
    expected.set_layer_name(0, english("background"))?;
    assert_eq!(fs::read(&output)?, pdn(&expected)?);
    assert_eq!(english("merged-image"), "Merged image");
    Ok(())
}

fn english(key: &str) -> String {
    let catalog: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../../translations/en-us.json"))
            .expect("valid catalog");
    catalog[key].clone()
}

#[test]
fn export_layer_writes_the_pixels_of_one_layer() -> io::Result<()> {
    let scratch = Scratch::new("layer")?;
    let input = scratch.path("sample.pdn");
    fs::write(&input, pdn(&sample()?)?)?;
    let source = opened(&fs::read(&input)?)?;
    for layer in 0..3 {
        for (extension, encode) in [
            ("pdn", pdn as fn(&Document) -> io::Result<Vec<u8>>),
            ("png", png),
        ] {
            let output = scratch.path(&format!("{layer}.{extension}"));
            invoke(&[&"export-layer", &layer.to_string(), &input, &output]).expect("export");
            let isolated = geometry::isolate_layer(&source, layer)?;
            assert_eq!(fs::read(&output)?, encode(&isolated)?);
        }
        // Opacity, visibility, and blend mode leave the pixels as they are.
        let image = Document::read_png(Cursor::new(fs::read(
            scratch.path(&format!("{layer}.png")),
        )?))?;
        assert_eq!(image.layer_pixels(0), source.layer_pixels(layer));
    }
    let errors = invoke(&[&"export-layer", &"3", &input, &scratch.path("none.png")])
        .expect_err("no such layer");
    assert!(errors[0].ends_with("Invalid layer index.") || errors[0].ends_with("Layer not found."));
    assert!(!scratch.path("none.png").exists());
    Ok(())
}

#[test]
fn a_batch_writes_each_input_and_continues_after_a_failure() -> io::Result<()> {
    let scratch = Scratch::new("batch")?;
    let (first, second) = (scratch.path("first.pdn"), scratch.path("second.png"));
    let (broken, output) = (scratch.path("broken.pdn"), scratch.path("out"));
    fs::write(&first, pdn(&sample()?)?)?;
    fs::write(&second, png(&sample()?)?)?;
    fs::write(&broken, b"not a document")?;
    fs::create_dir(&output)?;
    let errors = invoke(&[
        &"flip",
        &"--direction",
        &"vertical",
        &"--out-dir",
        &output,
        &first,
        &broken,
        &second,
    ])
    .expect_err("one input is broken");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("broken.pdn"), "{errors:?}");
    // Each output keeps the format of its input.
    let source = opened(&fs::read(&first)?)?;
    let flipped = geometry::orthogonal(&source, Orthogonal::FlipY)?;
    assert_eq!(fs::read(output.join("first.pdn"))?, pdn(&flipped)?);
    assert!(output.join("second.png").exists());
    assert!(!output.join("broken.pdn").exists());

    // Existing files stay as they are.
    let before = fs::read(output.join("first.pdn"))?;
    let errors = invoke(&[&"convert", &"--out-dir", &output, &first]).expect_err("existing");
    assert!(errors[0].contains("first.pdn"), "{errors:?}");
    assert_eq!(fs::read(output.join("first.pdn"))?, before);

    invoke(&[
        &"convert",
        &"--format",
        &"png",
        &"--out-dir",
        &output,
        &first,
    ])
    .expect("format");
    assert_eq!(fs::read(output.join("first.png"))?, png(&source)?);
    invoke(&[&"export-layer", &"1", &"--out-dir", &output, &second]).expect_err("one layer");
    invoke(&[
        &"export-layer",
        &"2",
        &"--out-dir",
        &scratch.0.join("missing"),
        &first,
    ])
    .expect_err("no directory");
    Ok(())
}

#[test]
fn wrong_arguments_fail_before_writing() -> io::Result<()> {
    let scratch = Scratch::new("arguments")?;
    let input = scratch.path("sample.pdn");
    fs::write(&input, pdn(&sample()?)?)?;
    let output = scratch.path("out.png");
    let parses = |arguments: &[&str]| {
        <Cli as clap::Parser>::try_parse_from(["openpaintr"].iter().chain(arguments)).is_ok()
    };
    for arguments in [
        &["resize", "a.png", "b.png"][..],
        &["resize", "--width", "0", "a.png", "b.png"],
        &["canvas-size", "a.png", "b.png"],
        &["rotate", "--degrees", "45", "a.png", "b.png"],
        &["flip", "a.png", "b.png"],
        &["convert", "--format", "png", "a.png", "b.png"],
        &["info"],
    ] {
        assert!(!parses(arguments), "{arguments:?}");
    }
    for arguments in [
        &[&"convert" as &dyn AsRef<std::ffi::OsStr>, &input][..],
        &[&"convert", &input, &scratch.path("out.xyz")],
        &[&"resize", &"--width", &"100000", &input, &output],
    ] {
        invoke(arguments).expect_err("rejected");
    }
    assert_eq!(fs::read_dir(&scratch.0)?.count(), 1);
    // `run` reports the same through its exit code.
    let code = |arguments: &[&str]| format!("{:?}", run(arguments.iter().map(OsString::from)));
    assert_eq!(code(&["--help"]), format!("{:?}", ExitCode::SUCCESS));
    assert_eq!(code(&["unknown"]), format!("{:?}", ExitCode::from(2)));
    assert_eq!(
        code(&["info", "missing.png"]),
        format!("{:?}", ExitCode::FAILURE)
    );
    Ok(())
}

#[test]
fn every_command_is_covered() {
    // A new command needs a comparison with the engine here or in `golden_cli`.
    let names: Vec<_> = <Cli as clap::CommandFactory>::command()
        .get_subcommands()
        .map(|command| command.get_name().to_owned())
        .collect();
    // `plugin` is covered by its own tests in `openpaintr-plugins` and `check_and_pack`.
    let expected: Vec<&str> = [
        "info",
        "convert",
        "flatten",
        "resize",
        "canvas-size",
        "rotate",
        "flip",
        "export-layer",
        "assign-profile",
        "convert-profile",
        "png",
        "pdn",
        "demo",
        "demo-png",
        "formats",
        "operations",
        "apply",
    ]
    .into_iter()
    .chain(cfg!(feature = "plugins").then_some("plugin"))
    .collect();
    assert_eq!(names, expected);
}

/// What the interface saves after applying `id` to each of `layers` in turn,
/// with its default colors.
fn adjusted(document: Document, id: &str, layers: &[usize]) -> io::Result<Document> {
    let entries = operations::Registry::builtin();
    let entry = entries.get(id).expect("registered");
    let mut editor = Editor::new(document);
    let colors = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 0);
    for &layer in layers {
        editor.selected = layer;
        apply_to_editor(
            &mut editor,
            entry.as_ref(),
            colors,
            &operations::ParamBag::new(),
            &openpaintr_core::CancelToken::default(),
        )?;
    }
    Ok(editor.document)
}

#[test]
fn apply_matches_the_interface_operations() -> io::Result<()> {
    let scratch = Scratch::new("apply")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    let cases: [(&str, Option<&str>, &[usize]); 4] = [
        ("openpaintr.invert_colors", None, &[0, 1, 2]),
        ("openpaintr.invert_colors", Some("1"), &[1]),
        ("openpaintr.invert_alpha", None, &[0, 1, 2]),
        ("openpaintr.invert_alpha", Some("0"), &[0]),
    ];
    for (index, (id, layer, layers)) in cases.into_iter().enumerate() {
        let expected = adjusted(opened(&bytes)?, id, layers)?;
        for (extension, encode) in [
            ("pdn", pdn as fn(&Document) -> io::Result<Vec<u8>>),
            ("png", png),
        ] {
            let output = scratch.path(&format!("{index}.{extension}"));
            let mut arguments: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&"apply", &id];
            if let Some(layer) = &layer {
                arguments.push(&"--layer");
                arguments.push(layer);
            }
            arguments.push(&input);
            arguments.push(&output);
            invoke(&arguments).map_err(|errors| io::Error::other(errors.join("\n")))?;
            assert!(
                fs::read(&output)? == encode(&expected)?,
                "{id} {layer:?} as {extension}"
            );
        }
    }
    Ok(())
}

#[test]
fn apply_refuses_unknown_entries_parameters_and_layers() -> io::Result<()> {
    let scratch = Scratch::new("apply-errors")?;
    let input = scratch.path("sample.pdn");
    fs::write(&input, pdn(&sample()?)?)?;
    let output = scratch.path("out.pdn");
    let cases: [(&[&str], &str); 5] = [
        (
            &["apply", "org.example.none"],
            "no such adjustment or effect",
        ),
        (
            &["apply", "openpaintr.invert_colors", "--param", "amount=1"],
            "has no parameter amount",
        ),
        (
            &["apply", "openpaintr.invert_colors", "--layer", "3"],
            "Layer not found",
        ),
        (
            &[
                "apply",
                "openpaintr.invert_colors",
                "--layer",
                "18446744073709551615",
            ],
            "Layer not found",
        ),
        (
            &[
                "apply",
                "openpaintr.invert_colors",
                "--param",
                "a=1",
                "--param",
                "a=2",
            ],
            "given more than once",
        ),
    ];
    for (command, message) in cases {
        let mut arguments: Vec<&dyn AsRef<std::ffi::OsStr>> =
            command.iter().map(|word| word as _).collect();
        arguments.push(&input);
        arguments.push(&output);
        let errors = invoke(&arguments).expect_err("refused");
        assert!(errors.join("\n").contains(message), "{errors:?}");
        assert!(!output.exists(), "nothing is written");
    }
    Ok(())
}

/// An entry with one parameter of each kind, to show how `operations` lists
/// them.
struct EveryKind(operations::OperationDescriptor, operations::UiSchema);

impl operations::Operation for EveryKind {
    fn descriptor(&self) -> &operations::OperationDescriptor {
        &self.0
    }

    fn schema(&self) -> &operations::UiSchema {
        &self.1
    }

    fn render_tile(
        &self,
        _: &operations::OperationContext,
        _: &operations::ParamBag,
        _: Option<&[u8]>,
        _: &operations::TileView<'_>,
        _: &mut [Pixel],
        _: &openpaintr_core::CancelToken,
    ) -> io::Result<()> {
        Ok(())
    }
}

impl operations::OperationProvider for EveryKind {
    fn entries(&self) -> Vec<std::sync::Arc<dyn operations::Operation>> {
        vec![std::sync::Arc::new(EveryKind(
            self.0.clone(),
            self.1.clone(),
        ))]
    }
}

#[test]
fn operations_lists_each_entry_and_its_parameters() {
    use operations::{ControlKind, ControlSpec, UiNode};
    let control = |key: &'static str, kind| {
        UiNode::Control(ControlSpec {
            key: key.into(),
            label_key: key.into(),
            enabled_if: None,
            kind,
        })
    };
    let entry = EveryKind(
        operations::OperationDescriptor {
            id: operations::OperationId::new("org.example.every"),
            label_key: "every".into(),
            kind: operations::OperationKind::Effect,
            category_key: Some("test".into()),
            shortcut_action: None,
            shortcuts: operations::DefaultShortcuts::default(),
            dialog: operations::DialogKind::Schema,
            supports_repeat: true,
            order: u32::MAX,
        },
        operations::UiSchema {
            nodes: vec![
                control(
                    "radius",
                    ControlKind::Float {
                        min: 0.25,
                        max: 10.0,
                        default: 1.25,
                        decimals: 2,
                    },
                ),
                control(
                    "levels",
                    ControlKind::Int {
                        min: 2,
                        max: 64,
                        default: 16,
                    },
                ),
                control("linked", ControlKind::Checkbox { default: true }),
                control(
                    "map",
                    ControlKind::Choice {
                        default: 1,
                        option_keys: vec!["luminosity".into(), "rgb".into()],
                    },
                ),
                control(
                    "tint",
                    ControlKind::Color {
                        default: [255, 128, 0, 255],
                        alpha: false,
                    },
                ),
                control("seed", ControlKind::Seed { default: 7 }),
            ],
        },
    );
    let mut entries = operations::Registry::builtin();
    assert!(entries.add(&entry, operations::Origin::External).is_empty());
    assert_eq!(
        operation_list(&entries),
        "openpaintr.auto_level (adjustment)\n\
         openpaintr.black_and_white (adjustment)\n\
         openpaintr.brightness_contrast (adjustment)\n\
         \x20 --param brightness=<-100 to 100> [default: 0]\n\
         \x20 --param contrast=<-100 to 100> [default: 0]\n\
         openpaintr.curves (adjustment)\n\
         \x20 --param mode=luminosity|rgb [default: luminosity]\n\
         \x20 --param luminosity=x:y,x:y,... [default: 0:0,255:255]\n\
         \x20 --param red=x:y,x:y,... [default: 0:0,255:255]\n\
         \x20 --param green=x:y,x:y,... [default: 0:0,255:255]\n\
         \x20 --param blue=x:y,x:y,... [default: 0:0,255:255]\n\
         openpaintr.exposure (adjustment)\n\
         \x20 --param exposure=<-200 to 200> [default: 0]\n\
         openpaintr.hue_saturation (adjustment)\n\
         \x20 --param hue=<-180 to 180> [default: 0]\n\
         \x20 --param saturation=<0 to 200> [default: 100]\n\
         \x20 --param lightness=<-100 to 100> [default: 0]\n\
         openpaintr.invert_alpha (adjustment)\n\
         openpaintr.invert_colors (adjustment)\n\
         openpaintr.levels (adjustment)\n\
         \x20 --param red_input_low=<0 to 254> [default: 0]\n\
         \x20 --param red_input_high=<1 to 255> [default: 255]\n\
         \x20 --param red_gamma=<0.1 to 10> [default: 1]\n\
         \x20 --param red_output_low=<0 to 255> [default: 0]\n\
         \x20 --param red_output_high=<0 to 255> [default: 255]\n\
         \x20 --param green_input_low=<0 to 254> [default: 0]\n\
         \x20 --param green_input_high=<1 to 255> [default: 255]\n\
         \x20 --param green_gamma=<0.1 to 10> [default: 1]\n\
         \x20 --param green_output_low=<0 to 255> [default: 0]\n\
         \x20 --param green_output_high=<0 to 255> [default: 255]\n\
         \x20 --param blue_input_low=<0 to 254> [default: 0]\n\
         \x20 --param blue_input_high=<1 to 255> [default: 255]\n\
         \x20 --param blue_gamma=<0.1 to 10> [default: 1]\n\
         \x20 --param blue_output_low=<0 to 255> [default: 0]\n\
         \x20 --param blue_output_high=<0 to 255> [default: 255]\n\
         openpaintr.posterize (adjustment)\n\
         \x20 --param red_on=true|false [default: true]\n\
         \x20 --param red=<2 to 64> [default: 16]\n\
         \x20 --param green_on=true|false [default: true]\n\
         \x20 --param green=<2 to 64> [default: 16]\n\
         \x20 --param blue_on=true|false [default: true]\n\
         \x20 --param blue=<2 to 64> [default: 16]\n\
         \x20 --param alpha_on=true|false [default: true]\n\
         \x20 --param alpha=<2 to 64> [default: 16]\n\
         \x20 --param linked=true|false [default: true]\n\
         openpaintr.sepia (adjustment)\n\
         \x20 --param intensity=<0 to 100> [default: 50]\n\
         openpaintr.temperature_tint (adjustment)\n\
         \x20 --param temperature=<-100 to 100> [default: 0]\n\
         \x20 --param tint=<-100 to 100> [default: 0]\n\
         org.example.every (effect)\n\
         \x20 --param radius=<0.25 to 10> [default: 1.25]\n\
         \x20 --param levels=<2 to 64> [default: 16]\n\
         \x20 --param linked=true|false [default: true]\n\
         \x20 --param map=luminosity|rgb [default: rgb]\n\
         \x20 --param tint=#rrggbb [default: #ff8000]\n\
         \x20 --param seed=<0 to 18446744073709551615> [default: 7]"
    );
}

/// Sets the red channel to `amount` of full; named nowhere but here.
struct Tint(operations::OperationDescriptor, operations::UiSchema);

impl Tint {
    fn new() -> Self {
        use operations::{ControlKind, ControlSpec, UiNode};
        Self(
            operations::OperationDescriptor {
                id: operations::OperationId::new("org.example.tint"),
                label_key: "tint".into(),
                kind: operations::OperationKind::Effect,
                category_key: Some("test".into()),
                shortcut_action: None,
                shortcuts: operations::DefaultShortcuts::default(),
                dialog: operations::DialogKind::Schema,
                supports_repeat: true,
                order: u32::MAX,
            },
            operations::UiSchema {
                nodes: vec![UiNode::Control(ControlSpec {
                    key: "amount".into(),
                    label_key: "amount".into(),
                    enabled_if: None,
                    kind: ControlKind::Float {
                        min: 0.0,
                        max: 1.0,
                        default: 0.5,
                        decimals: 2,
                    },
                })],
            },
        )
    }
}

impl operations::Operation for Tint {
    fn descriptor(&self) -> &operations::OperationDescriptor {
        &self.0
    }

    fn schema(&self) -> &operations::UiSchema {
        &self.1
    }

    fn render_tile(
        &self,
        _: &operations::OperationContext,
        params: &operations::ParamBag,
        _: Option<&[u8]>,
        src: &operations::TileView<'_>,
        out: &mut [Pixel],
        _: &openpaintr_core::CancelToken,
    ) -> io::Result<()> {
        let red = (params.float("amount").unwrap_or(0.0) * 255.0).round() as u8;
        for (out, pixel) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([red, pixel.0[1], pixel.0[2], pixel.0[3]]);
        }
        Ok(())
    }
}

impl operations::OperationProvider for Tint {
    fn entries(&self) -> Vec<std::sync::Arc<dyn operations::Operation>> {
        vec![std::sync::Arc::new(Tint::new())]
    }
}

#[test]
fn apply_runs_a_package_entry_with_its_parameters_as_the_interface_does() -> io::Result<()> {
    let mut entries = operations::Registry::builtin();
    assert!(
        entries
            .add(&Tint::new(), operations::Origin::External)
            .is_empty()
    );
    let scratch = Scratch::new("apply-package")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    let output = scratch.path("out.pdn");
    let arguments = [
        OsString::from("openpaintr"),
        "apply".into(),
        "org.example.tint".into(),
        "--param".into(),
        "amount=0.2".into(),
        "--layer".into(),
        "1".into(),
        input.clone().into(),
        output.clone().into(),
    ];
    let cli = <Cli as clap::Parser>::try_parse_from(arguments).map_err(io::Error::other)?;
    execute_with_operations(&Registry::builtin(), &entries, cli.command)
        .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let entry = entries.get("org.example.tint").expect("registered");
    let mut editor = Editor::new(opened(&bytes)?);
    editor.selected = 1;
    let params = operations::ParamBag::new().with("amount", operations::ParamValue::Float(0.2));
    let colors = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 0);
    apply_to_editor(
        &mut editor,
        entry.as_ref(),
        colors,
        &params,
        &openpaintr_core::CancelToken::default(),
    )?;
    assert!(fs::read(&output)? == pdn(&editor.document)?);
    assert_eq!(
        opened(&fs::read(&output)?)?.layer_pixels(1).unwrap()[100].0[0],
        51
    );

    let listed = operation_list(&entries);
    assert!(
        listed.ends_with("org.example.tint (effect)\n  --param amount=<0 to 1> [default: 0.5]"),
        "{listed}"
    );
    Ok(())
}

#[test]
fn apply_with_parameters_matches_the_interface() -> io::Result<()> {
    let scratch = Scratch::new("apply-params")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    let output = scratch.path("out.pdn");
    let words = [
        "apply",
        "openpaintr.posterize",
        "--param",
        "red=2",
        "--param",
        "blue_on=false",
        "--param",
        "green=5",
        "--layer",
        "0",
    ];
    let mut arguments: Vec<&dyn AsRef<std::ffi::OsStr>> =
        words.iter().map(|word| word as _).collect();
    arguments.push(&input);
    arguments.push(&output);
    invoke(&arguments).map_err(|errors| io::Error::other(errors.join("\n")))?;

    let entries = operations::Registry::builtin();
    let entry = entries.get("openpaintr.posterize").expect("registered");
    let params = operations::ParamBag::new()
        .with("red", operations::ParamValue::Int(2))
        .with("blue_on", operations::ParamValue::Bool(false))
        .with("green", operations::ParamValue::Int(5));
    let params = entry.schema().validate(&params)?;
    let mut editor = Editor::new(opened(&bytes)?);
    let colors = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 0);
    apply_to_editor(
        &mut editor,
        entry.as_ref(),
        colors,
        &params,
        &openpaintr_core::CancelToken::default(),
    )?;
    assert!(fs::read(&output)? == pdn(&editor.document)?);
    Ok(())
}

struct RotateTint(operations::OperationDescriptor, operations::UiSchema);

impl RotateTint {
    fn new() -> Self {
        use operations::{ControlKind, ControlSpec, UiNode};
        Self(
            operations::OperationDescriptor {
                id: operations::OperationId::new("org.example.rotate_tint"),
                label_key: "rotate_tint".into(),
                kind: operations::OperationKind::Effect,
                category_key: Some("test".into()),
                shortcut_action: None,
                shortcuts: operations::DefaultShortcuts::default(),
                dialog: operations::DialogKind::Schema,
                supports_repeat: true,
                order: u32::MAX,
            },
            operations::UiSchema {
                nodes: vec![UiNode::Control(ControlSpec {
                    key: "angle".into(),
                    label_key: "angle".into(),
                    enabled_if: None,
                    kind: ControlKind::Angle {
                        min: -180.0,
                        max: 180.0,
                        default: 0.0,
                        decimals: 1,
                    },
                })],
            },
        )
    }
}

impl operations::Operation for RotateTint {
    fn descriptor(&self) -> &operations::OperationDescriptor {
        &self.0
    }

    fn schema(&self) -> &operations::UiSchema {
        &self.1
    }

    fn render_tile(
        &self,
        _: &operations::OperationContext,
        params: &operations::ParamBag,
        _: Option<&[u8]>,
        src: &operations::TileView<'_>,
        out: &mut [Pixel],
        _: &openpaintr_core::CancelToken,
    ) -> io::Result<()> {
        let angle = params.float("angle").unwrap_or(0.0);
        let red = ((angle + 180.0) / 360.0 * 255.0).round() as u8;
        for (out, pixel) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([red, pixel.0[1], pixel.0[2], pixel.0[3]]);
        }
        Ok(())
    }
}

impl operations::OperationProvider for RotateTint {
    fn entries(&self) -> Vec<std::sync::Arc<dyn operations::Operation>> {
        vec![std::sync::Arc::new(RotateTint::new())]
    }
}

struct OffsetTint(operations::OperationDescriptor, operations::UiSchema);

impl OffsetTint {
    fn new() -> Self {
        use operations::{ControlKind, ControlSpec, UiNode};
        Self(
            operations::OperationDescriptor {
                id: operations::OperationId::new("org.example.offset_tint"),
                label_key: "offset_tint".into(),
                kind: operations::OperationKind::Effect,
                category_key: Some("test".into()),
                shortcut_action: None,
                shortcuts: operations::DefaultShortcuts::default(),
                dialog: operations::DialogKind::Schema,
                supports_repeat: true,
                order: u32::MAX,
            },
            operations::UiSchema {
                nodes: vec![UiNode::Control(ControlSpec {
                    key: "center".into(),
                    label_key: "center".into(),
                    enabled_if: None,
                    kind: ControlKind::CenterOffset {
                        min: (-1.0, -2.0),
                        max: (1.0, 2.0),
                        default: (0.0, 0.0),
                    },
                })],
            },
        )
    }
}

impl operations::Operation for OffsetTint {
    fn descriptor(&self) -> &operations::OperationDescriptor {
        &self.0
    }

    fn schema(&self) -> &operations::UiSchema {
        &self.1
    }

    fn render_tile(
        &self,
        _: &operations::OperationContext,
        params: &operations::ParamBag,
        _: Option<&[u8]>,
        src: &operations::TileView<'_>,
        out: &mut [Pixel],
        _: &openpaintr_core::CancelToken,
    ) -> io::Result<()> {
        let (x, y) = params.pair("center").unwrap_or((0.0, 0.0));
        let red = ((x + 1.0) / 2.0 * 255.0).round() as u8;
        let green = ((y + 2.0) / 4.0 * 255.0).round() as u8;
        for (out, pixel) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([red, green, pixel.0[2], pixel.0[3]]);
        }
        Ok(())
    }
}

impl operations::OperationProvider for OffsetTint {
    fn entries(&self) -> Vec<std::sync::Arc<dyn operations::Operation>> {
        vec![std::sync::Arc::new(OffsetTint::new())]
    }
}

#[test]
fn operations_and_apply_handle_angle_parameters() -> io::Result<()> {
    let mut entries = operations::Registry::builtin();
    assert!(
        entries
            .add(&RotateTint::new(), operations::Origin::External)
            .is_empty()
    );
    let listed = operation_list(&entries);
    assert!(
        listed.ends_with(
            "org.example.rotate_tint (effect)\n  --param angle=<-180 to 180 degrees> [default: 0 degrees]"
        ),
        "{listed}"
    );

    let scratch = Scratch::new("apply-angle")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    let output = scratch.path("out.pdn");
    let arguments = [
        OsString::from("openpaintr"),
        "apply".into(),
        "org.example.rotate_tint".into(),
        "--param".into(),
        "angle=90".into(),
        "--layer".into(),
        "1".into(),
        input.clone().into(),
        output.clone().into(),
    ];
    let cli = <Cli as clap::Parser>::try_parse_from(arguments).map_err(io::Error::other)?;
    execute_with_operations(&Registry::builtin(), &entries, cli.command)
        .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let entry = entries.get("org.example.rotate_tint").expect("registered");
    let mut editor = Editor::new(opened(&bytes)?);
    editor.selected = 1;
    let params = operations::ParamBag::new().with("angle", operations::ParamValue::Float(90.0));
    let colors = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 0);
    apply_to_editor(
        &mut editor,
        entry.as_ref(),
        colors,
        &params,
        &openpaintr_core::CancelToken::default(),
    )?;
    assert!(fs::read(&output)? == pdn(&editor.document)?);

    for bad in ["angle=north", "angle=270"] {
        let bad_out = scratch.path("bad.pdn");
        let args = [
            OsString::from("openpaintr"),
            "apply".into(),
            "org.example.rotate_tint".into(),
            "--param".into(),
            bad.into(),
            input.clone().into(),
            bad_out.into(),
        ];
        let cli = <Cli as clap::Parser>::try_parse_from(args).map_err(io::Error::other)?;
        let errors = execute_with_operations(&Registry::builtin(), &entries, cli.command)
            .expect_err("bad angle rejected");
        assert!(errors[0].contains("angle"), "{errors:?}");
    }
    Ok(())
}

#[test]
fn operations_and_apply_handle_center_offset_parameters() -> io::Result<()> {
    let mut entries = operations::Registry::builtin();
    assert!(
        entries
            .add(&OffsetTint::new(), operations::Origin::External)
            .is_empty()
    );
    let listed = operation_list(&entries);
    assert!(
        listed.ends_with(
            "org.example.offset_tint (effect)\n  --param center=<-1 to 1>,<-2 to 2> [default: 0,0]"
        ),
        "{listed}"
    );

    let scratch = Scratch::new("apply-center-offset")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    let output = scratch.path("out.pdn");
    let arguments = [
        OsString::from("openpaintr"),
        "apply".into(),
        "org.example.offset_tint".into(),
        "--param".into(),
        "center=0.5,-1".into(),
        "--layer".into(),
        "1".into(),
        input.clone().into(),
        output.clone().into(),
    ];
    let cli = <Cli as clap::Parser>::try_parse_from(arguments).map_err(io::Error::other)?;
    execute_with_operations(&Registry::builtin(), &entries, cli.command)
        .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let entry = entries.get("org.example.offset_tint").expect("registered");
    let mut editor = Editor::new(opened(&bytes)?);
    editor.selected = 1;
    let params =
        operations::ParamBag::new().with("center", operations::ParamValue::Pair(0.5, -1.0));
    let colors = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 0);
    apply_to_editor(
        &mut editor,
        entry.as_ref(),
        colors,
        &params,
        &openpaintr_core::CancelToken::default(),
    )?;
    assert!(fs::read(&output)? == pdn(&editor.document)?);

    for bad in [
        "center=0.5",
        "center=a,b",
        "center=0,0,0",
        "center=2,0",
        "center=0,3",
    ] {
        let bad_out = scratch.path("bad.pdn");
        let args = [
            OsString::from("openpaintr"),
            "apply".into(),
            "org.example.offset_tint".into(),
            "--param".into(),
            bad.into(),
            input.clone().into(),
            bad_out.into(),
        ];
        let cli = <Cli as clap::Parser>::try_parse_from(args).map_err(io::Error::other)?;
        let errors = execute_with_operations(&Registry::builtin(), &entries, cli.command)
            .expect_err("bad center offset rejected");
        assert!(errors[0].contains("center"), "{errors:?}");
    }
    Ok(())
}

struct SeedTint(operations::OperationDescriptor, operations::UiSchema);

impl SeedTint {
    fn new() -> Self {
        Self(
            operations::OperationDescriptor {
                id: operations::OperationId::new("org.example.seed_tint"),
                label_key: "seed_tint".into(),
                kind: operations::OperationKind::Effect,
                category_key: Some("test".into()),
                shortcut_action: None,
                shortcuts: operations::DefaultShortcuts::default(),
                dialog: operations::DialogKind::Schema,
                supports_repeat: true,
                order: u32::MAX,
            },
            operations::UiSchema::default(),
        )
    }
}

impl operations::Operation for SeedTint {
    fn descriptor(&self) -> &operations::OperationDescriptor {
        &self.0
    }

    fn schema(&self) -> &operations::UiSchema {
        &self.1
    }

    fn render_tile(
        &self,
        ctx: &operations::OperationContext,
        _: &operations::ParamBag,
        _: Option<&[u8]>,
        src: &operations::TileView<'_>,
        out: &mut [Pixel],
        _: &openpaintr_core::CancelToken,
    ) -> io::Result<()> {
        let red = (ctx.seed & 0xff) as u8;
        let green = ((ctx.seed >> 8) & 0xff) as u8;
        for (out, pixel) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([red, green, pixel.0[2], pixel.0[3]]);
        }
        Ok(())
    }
}

impl operations::OperationProvider for SeedTint {
    fn entries(&self) -> Vec<std::sync::Arc<dyn operations::Operation>> {
        vec![std::sync::Arc::new(SeedTint::new())]
    }
}

#[test]
fn apply_passes_seed_flag_and_defaults_to_zero() -> io::Result<()> {
    let mut entries = operations::Registry::builtin();
    assert!(
        entries
            .add(&SeedTint::new(), operations::Origin::External)
            .is_empty()
    );

    let scratch = Scratch::new("apply-seed")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;

    let out_seven = scratch.path("out_7.pdn");
    let args_seven = [
        OsString::from("openpaintr"),
        "apply".into(),
        "org.example.seed_tint".into(),
        "--seed".into(),
        "7".into(),
        "--layer".into(),
        "1".into(),
        input.clone().into(),
        out_seven.clone().into(),
    ];
    let cli = <Cli as clap::Parser>::try_parse_from(args_seven).map_err(io::Error::other)?;
    execute_with_operations(&Registry::builtin(), &entries, cli.command)
        .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let entry = entries.get("org.example.seed_tint").expect("registered");
    let mut editor_seven = Editor::new(opened(&bytes)?);
    editor_seven.selected = 1;
    let colors_seven = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 7);
    apply_to_editor(
        &mut editor_seven,
        entry.as_ref(),
        colors_seven,
        &operations::ParamBag::new(),
        &openpaintr_core::CancelToken::default(),
    )?;
    let bytes_seven = fs::read(&out_seven)?;
    assert!(bytes_seven == pdn(&editor_seven.document)?);
    assert_eq!(opened(&bytes_seven)?.layer_pixels(1).unwrap()[100].0[0], 7);

    let out_default = scratch.path("out_default.pdn");
    let args_default = [
        OsString::from("openpaintr"),
        "apply".into(),
        "org.example.seed_tint".into(),
        "--layer".into(),
        "1".into(),
        input.clone().into(),
        out_default.clone().into(),
    ];
    let cli = <Cli as clap::Parser>::try_parse_from(args_default).map_err(io::Error::other)?;
    execute_with_operations(&Registry::builtin(), &entries, cli.command)
        .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let mut editor_default = Editor::new(opened(&bytes)?);
    editor_default.selected = 1;
    let colors_default = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 0);
    apply_to_editor(
        &mut editor_default,
        entry.as_ref(),
        colors_default,
        &operations::ParamBag::new(),
        &openpaintr_core::CancelToken::default(),
    )?;
    let bytes_default = fs::read(&out_default)?;
    assert!(bytes_default == pdn(&editor_default.document)?);
    assert_eq!(
        opened(&bytes_default)?.layer_pixels(1).unwrap()[100].0[0],
        0
    );
    assert_ne!(bytes_seven, bytes_default);

    for bad in ["--seed=-1", "--seed=abc"] {
        let args = [
            OsString::from("openpaintr"),
            "apply".into(),
            "org.example.seed_tint".into(),
            bad.into(),
            input.clone().into(),
            scratch.path("bad.pdn").into(),
        ];
        let error = <Cli as clap::Parser>::try_parse_from(args)
            .expect_err("invalid --seed should be rejected")
            .to_string();
        assert!(error.contains("--seed"), "{error}");
    }
    Ok(())
}

#[test]
fn batch_out_dir_continues_past_unrecognized_input_extension() -> io::Result<()> {
    let scratch = Scratch::new("batch-unknown-ext")?;
    let bad = scratch.path("notes.xyz");
    let good = scratch.path("valid.png");
    let output = scratch.path("out");
    fs::write(&bad, b"not an image")?;
    fs::write(&good, png(&sample()?)?)?;
    fs::create_dir(&output)?;
    let errors = invoke(&[
        &"flip",
        &"--direction",
        &"horizontal",
        &"--out-dir",
        &output,
        &bad,
        &good,
    ])
    .expect_err("unknown extension should be reported");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("notes.xyz"), "{errors:?}");
    assert!(
        output.join("valid.png").exists(),
        "valid sibling input must still be written"
    );
    Ok(())
}

#[test]
fn cli_supports_version_flag() {
    use clap::Parser as _;
    let err = openpaintr_cli::Cli::try_parse_from(["openpaintr", "--version"])
        .expect_err("--version prints version and exits");
    assert_eq!(err.kind(), clap::error::ErrorKind::DisplayVersion);
    assert!(err.to_string().contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn curves_operation_listing_and_apply_match_the_engine() -> io::Result<()> {
    let entries = operations::Registry::builtin();
    let listed = operation_list(&entries);
    for line in [
        "openpaintr.curves (adjustment)",
        "  --param mode=luminosity|rgb [default: luminosity]",
        "  --param luminosity=x:y,x:y,... [default: 0:0,255:255]",
        "  --param red=x:y,x:y,... [default: 0:0,255:255]",
        "  --param green=x:y,x:y,... [default: 0:0,255:255]",
        "  --param blue=x:y,x:y,... [default: 0:0,255:255]",
    ] {
        assert!(
            listed.lines().any(|candidate| candidate == line),
            "missing {line}"
        );
    }

    let scratch = Scratch::new("curves")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    let output = scratch.path("out.pdn");
    let words = [
        "apply",
        "openpaintr.curves",
        "--param",
        "mode=luminosity",
        "--param",
        "luminosity=0:0,128:64,255:255",
        "--layer",
        "0",
    ];
    let mut arguments: Vec<&dyn AsRef<std::ffi::OsStr>> =
        words.iter().map(|word| word as _).collect();
    arguments.push(&input);
    arguments.push(&output);
    invoke(&arguments).map_err(|errors| io::Error::other(errors.join("\n")))?;

    let entry = entries.get("openpaintr.curves").expect("registered");
    let points: operations::CurvePoints = "0:0,128:64,255:255".parse().expect("curve");
    let params = operations::ParamBag::new()
        .with("mode", operations::ParamValue::Choice(0))
        .with("luminosity", operations::ParamValue::Curve(points));
    let params = entry.schema().validate(&params)?;
    let mut editor = Editor::new(opened(&bytes)?);
    let colors = (Pixel([0, 0, 0, 255]), Pixel([255, 255, 255, 255]), 0);
    apply_to_editor(
        &mut editor,
        entry.as_ref(),
        colors,
        &params,
        &openpaintr_core::CancelToken::default(),
    )?;
    assert_eq!(fs::read(&output)?, pdn(&editor.document)?);
    Ok(())
}
