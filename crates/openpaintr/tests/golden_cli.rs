//! Pins the command line of the program: help, output files, errors, and exit
//! codes. The file hashes date from before architecture plan item 5.6.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// A directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("scratch directory");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_openpaintr"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .expect("run openpaintr")
}

/// 64-bit FNV-1a.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// What a run printed and how it ended.
fn describe(output: &Output) -> String {
    format!(
        "{}|{}|{}",
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    )
}

#[test]
fn help_goes_to_the_output_and_wrong_arguments_to_the_errors() {
    let scratch = Scratch::new("usage");
    for help in ["--help", "-h", "help"] {
        let output = run(&scratch.0, &[help]);
        assert_eq!(output.status.code(), Some(0), "{help}");
        let text = String::from_utf8_lossy(&output.stdout);
        // The global `--plugins` option appears only with the `plugins` feature.
        #[cfg(feature = "plugins")]
        let usage = "Usage: openpaintr [OPTIONS] <COMMAND>";
        #[cfg(not(feature = "plugins"))]
        let usage = "Usage: openpaintr <COMMAND>";
        assert!(text.contains(usage), "{text}");
        assert!(text.contains("export-layer"), "{text}");
        assert!(output.stderr.is_empty());
    }
    for arguments in [
        &["unknown"][..],
        &["demo"],
        &["demo", "a", "b"],
        &["png", "only-input.png"],
        &["pdn", "a", "b", "c"],
        &["gui", "extra"],
    ] {
        let output = run(&scratch.0, arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with("error: "),
            "{arguments:?}"
        );
    }
}

/// Without the interface, running without arguments explains the commands.
#[cfg(not(feature = "gui"))]
#[test]
fn no_arguments_print_the_help_without_the_interface() {
    let scratch = Scratch::new("bare");
    let output = run(&scratch.0, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, run(&scratch.0, &["--help"]).stdout);
    assert_eq!(run(&scratch.0, &["gui"]).status.code(), Some(2));
}

#[test]
fn info_reports_the_document() {
    let scratch = Scratch::new("info");
    assert_eq!(describe(&run(&scratch.0, &["demo-png", "demo.png"])), "0||");
    assert_eq!(
        describe(&run(&scratch.0, &["info", "demo.png"])),
        "0|Size: 320 x 240\nResolution: 96 x 96 DPI\nLayers: 1 (bottom to top)\n  \
         0: Background | visible | opacity 255 | Normal\n|"
    );
    let output = run(&scratch.0, &["info", "--json", "demo.png"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), INFO);
}

#[test]
fn formats_lists_the_formats_and_a_save_warns_of_its_losses() {
    let scratch = Scratch::new("formats");
    assert_eq!(
        describe(&run(&scratch.0, &["formats"])),
        format!("0|{FORMATS}|")
    );
    assert_eq!(describe(&run(&scratch.0, &["demo-png", "demo.png"])), "0||");
    assert_eq!(
        describe(&run(
            &scratch.0,
            &[
                "convert",
                "demo.png",
                "demo.pdn",
                "--option",
                "compression=9"
            ]
        )),
        "0||"
    );
    assert_eq!(
        describe(&run(
            &scratch.0,
            &[
                "convert",
                "demo.pdn",
                "flat.png",
                "--option",
                "depth=rgb24-black"
            ]
        )),
        "0||warning: flat.png: Transparency will be removed.\n"
    );
    assert_eq!(
        describe(&run(
            &scratch.0,
            &["convert", "demo.pdn", "bad.png", "--option", "depth=8"]
        )),
        "1||error: --option depth=8: Invalid save option.\n"
    );
}

#[test]
fn commands_write_the_same_files() {
    let scratch = Scratch::new("files");
    let directory = &scratch.0;
    let fixtures =
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/pdn");
    let mut names: Vec<PathBuf> = fs::read_dir(&fixtures)
        .expect("fixtures")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pdn"))
        .collect();
    names.sort();
    assert!(!names.is_empty());

    let mut results = String::new();
    let mut record = |name: &str, arguments: &[&str], file: &str| {
        let output = run(directory, arguments);
        assert_eq!(describe(&output), "0||", "{name}");
        let bytes = fs::read(directory.join(file)).expect("output file");
        results.push_str(&format!("{name} {} {:016x}\n", bytes.len(), hash(&bytes)));
    };
    record("demo", &["demo", "demo.pam"], "demo.pam");
    record("demo-png", &["demo-png", "demo.png"], "demo.png");
    record("png", &["png", "demo.png", "again.png"], "again.png");
    for (index, path) in names.iter().enumerate() {
        let output = format!("pdn-{index}.png");
        let name = path.file_name().expect("name").to_string_lossy();
        record(
            &name,
            &["pdn", path.to_str().expect("path"), &output],
            &output,
        );
    }
    assert_eq!(results, FILES, "behavior changed; actual:\n{results}");
}

/// The text of an operating system's own error, which differs between systems,
/// is replaced by a mark; on Linux the text is compared as it is.
fn portable(text: &str) -> String {
    if openpaintr_platform::System::CURRENT != openpaintr_platform::System::Windows {
        return text.to_owned();
    }
    text.split_inclusive('\n')
        .map(|line| match line.find(" (os error ") {
            Some(end) => match line[..end].rfind(": ") {
                Some(start) => format!("{}(os error)\n", &line[..start + 2]),
                None => line.to_owned(),
            },
            None => line.to_owned(),
        })
        .collect()
}

#[test]
fn failures_report_errors_and_never_overwrite() {
    let scratch = Scratch::new("errors");
    let directory = &scratch.0;
    assert_eq!(describe(&run(directory, &["demo-png", "kept.png"])), "0||");
    let original = fs::read(directory.join("kept.png")).expect("output");
    fs::write(directory.join("broken"), b"not an image").expect("input");
    fs::write(directory.join("taken"), b"keep me").expect("existing");

    let mut results = String::new();
    for arguments in [
        &["demo", "taken"][..],
        &["demo-png", "kept.png"],
        &["png", "kept.png", "taken"],
        &["png", "missing.png", "out.png"],
        &["png", "broken", "out.png"],
        &["pdn", "missing.pdn", "out.png"],
        &["pdn", "broken", "out.png"],
        &["pdn", "kept.png", "out.png"],
        &["demo", "no/such/directory.pam"],
        &["info", "broken"],
        &["flip", "--direction", "vertical", "kept.png", "out.xyz"],
        &["convert", "kept.png"],
    ] {
        results.push_str(&format!(
            "{}: {}",
            arguments.join(" "),
            describe(&run(directory, arguments))
        ));
    }
    assert_eq!(fs::read(directory.join("taken")).expect("file"), b"keep me");
    assert_eq!(
        fs::read(directory.join("kept.png")).expect("file"),
        original
    );
    assert!(!directory.join("out.png").exists());
    assert!(
        portable(&results) == portable(ERRORS),
        "behavior changed; actual:\n{results}"
    );
}

// The two round-trip documents are not at 96 dpi, and their PNG files state it
// since the color and metadata item.
const FILES: &str = "\
demo 307269 6b117ffb7f99c484\n\
demo-png 946 6ea9f87854083493\n\
png 946 6ea9f87854083493\n\
FlattenBlendTest.pdn 3277 d819a4a127793cc4\n\
Untitled.pdn 12290 44608bc679d2415b\n\
Untitled3.pdn 3179 0f16ca30be1eeace\n\
oldPDN3510.pdn 42482 70ad6b30ac1706ba\n\
pdn52_blend_mosaic.pdn 119894 a2dc9ca77ee3a47e\n\
pdn52_roundtrip_layers.pdn 475 29973c1c18c3039d\n\
pdn52_roundtrip_resaved.pdn 475 29973c1c18c3039d\n\
";

const ERRORS: &str = "\
demo taken: 1||error: taken: File exists (os error 17)\n\
demo-png kept.png: 1||error: kept.png: File exists (os error 17)\n\
png kept.png taken: 1||error: taken: File exists (os error 17)\n\
png missing.png out.png: 1||error: missing.png: No such file or directory (os error 2)\n\
png broken out.png: 1||error: broken: The PNG file is invalid, incomplete, or incompatible.\n\
pdn missing.pdn out.png: 1||error: missing.pdn: No such file or directory (os error 2)\n\
pdn broken out.png: 1||error: broken: The PDN file is invalid, incomplete, or incompatible.\n\
pdn kept.png out.png: 1||error: kept.png: The PDN file is invalid, incomplete, or incompatible.\n\
demo no/such/directory.pam: 1||error: no/such/directory.pam: No such file or directory (os error 2)\n\
info broken: 1||error: broken: Unsupported file format.\n\
flip --direction vertical kept.png out.xyz: 1||error: out.xyz: the file name has no extension of a format that is written; see `openpaintr formats`\n\
convert kept.png: 1||error: expected <INPUT> <OUTPUT>, or --out-dir <DIR> with the inputs\n\
";

const INFO: &str = r#"{
  "width": 320,
  "height": 240,
  "dpiX": 96.0,
  "dpiY": 96.0,
  "layers": [
    {
      "index": 0,
      "name": "Background",
      "visible": true,
      "opacity": 255,
      "blendMode": "Normal"
    }
  ]
}
"#;

const FORMATS: &str = "\
Paint.NET document (.pdn): read, write\n  \
--option compression=<1 to 9> [default: 1]\n\
PNG image (.png): read, write\n  \
--option depth=rgba32|rgb24-white|rgb24-black|palette [default: rgba32]\n  \
--option compression=none|fast|balanced|high [default: balanced]\n\
JPEG image (.jpg, .jpeg, .jpe, .jfif): read, write\n  \
--option quality=<1 to 100> [default: 90]\n  \
--option chroma=420|444 [default: 420]\n  \
--option background=#rrggbb [default: #ffffff]\n\
BMP image (.bmp, .dib, .rle): read, write\n  \
--option depth=32|24 [default: 32]\n  \
--option background=#rrggbb [default: #ffffff]\n\
TGA image (.tga): read, write\n  \
--option depth=32|24 [default: 32]\n  \
--option rle=true|false [default: true]\n  \
--option background=#rrggbb [default: #ffffff]\n\
TIFF image (.tif, .tiff): read, write\n  \
--option compression=none|lzw|deflate|packbits [default: lzw]\n\
GIF image (.gif): read, write\n  \
--option dithering=<0 to 8> [default: 7]\n  \
--option threshold=<0 to 255> [default: 128]\n\
WebP image (.webp): read, write\n  \
--option preset=default|picture|photo|drawing|icon|text [default: photo]\n  \
--option quality=<0 to 100> [default: 95]\n  \
--option effort=<0 to 9> [default: 7]\n  \
--option lossless=true|false [default: false]\n\
DirectDraw Surface (DDS) (.dds): read, write\n  \
--option format=bc1|bc1-srgb|bc2|bc2-srgb|bc3|bc3-srgb|bc4|bc5|bc5-signed|bc6h|bc7|bc7-srgb|bgra8|bgra8-srgb|bgrx8|bgrx8-srgb|rgba8|rgba8-srgb|bgr5a1|bgra4|b5g6r5|bgr8|l8|r8g8 [default: bc1]\n  \
--option speed=fast|medium|slow [default: medium]\n  \
--option metric=perceptual|uniform [default: perceptual]\n  \
--option cube=true|false [default: false]\n  \
--option mipmaps=true|false [default: false]\n  \
--option filter=bicubic|bilinear|lanczos|fant|nearest [default: bicubic]\n\
JPEG XL image (.jxl): read, write\n  \
--option quality=<0 to 100> [default: 90]\n  \
--option lossless=true|false [default: false]\n  \
--option effort=<1 to 9> [default: 7]\n\
JPEG XR image (.jxr, .wdp, .wmp): read, write\n  \
--option quality=<0 to 100> [default: 90]\n  \
--option depth=auto|32|24 [default: auto]\n\
";

/// The console program, which is the command line on Windows, answers every
/// command as the program does. Without a command it starts the editor, which
/// a test cannot open.
#[test]
fn the_console_program_runs_the_same_commands() {
    let scratch = Scratch::new("console");
    for arguments in [&["formats"][..], &["--help"], &["info"], &["help"]] {
        let console = Command::new(env!("CARGO_BIN_EXE_openpaintr-console"))
            .args(arguments)
            .current_dir(&scratch.0)
            .output()
            .expect("run openpaintr-console");
        assert_eq!(
            describe(&console),
            describe(&run(&scratch.0, arguments)),
            "{arguments:?}"
        );
    }
}
