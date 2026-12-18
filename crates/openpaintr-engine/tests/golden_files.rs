//! Pins how documents are encoded and read before architecture plan item 6.6
//! puts every format behind a registry: the bytes of each save option, and what
//! each kind of file opens as, by name and content.

use std::{fs, io, path::Path};

use openpaintr_codecs::Registry;
use openpaintr_core::{BlendMode, Document, LayerProps, Pixel, PngCompression, PngDepth};
use openpaintr_engine::files::{self, SaveFormat};

fn built_in(id: &str) -> SaveFormat {
    SaveFormat::new(&Registry::builtin(), id).expect("built in")
}

fn pdn_format() -> SaveFormat {
    built_in("openpaintr.pdn")
}

fn png_format() -> SaveFormat {
    built_in("openpaintr.png")
}

/// 64-bit FNV-1a.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Three layers that differ in every property, with partial transparency.
fn sample() -> io::Result<Document> {
    let mut document = Document::new(37, 23)?;
    let shade = document.add_layer("Shade")?;
    let hidden = document.add_layer("Hidden")?;
    for y in 0..23 {
        for x in 0..37 {
            let (x8, y8) = ((x * 7) as u8, (y * 11) as u8);
            document.set_pixel(0, x, y, Pixel([x8, y8, 90, if x < 5 { 0 } else { 255 }]))?;
            document.set_pixel(shade, x, y, Pixel([y8, 200, x8, (x * 5 + y) as u8]))?;
            document.set_pixel(hidden, x, y, Pixel([9, 8, 7, 100]))?;
        }
    }
    document.set_layer_blend_mode(shade, BlendMode::Multiply)?;
    document.set_layer_properties(
        shade,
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

/// What each system says of opening a directory differs in more than its text:
/// Windows refuses with a permission error. Only that it fails is compared.
fn portable_directory(text: &str) -> String {
    if openpaintr_platform::System::CURRENT != openpaintr_platform::System::Windows {
        return text.to_owned();
    }
    text.lines()
        .map(|line| {
            if line.starts_with("directory: ") {
                "directory: fails\n".to_owned()
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}

fn check(actual: &str, expected: &str) {
    let (a, e) = (
        portable_directory(&portable(actual)),
        portable_directory(&portable(expected)),
    );
    assert!(a == e, "behavior changed; actual:\n{actual}");
}

#[test]
fn every_save_option_writes_the_same_bytes() -> io::Result<()> {
    let document = sample()?;
    let mut results = String::new();
    let mut record = |name: String, format: SaveFormat| -> io::Result<()> {
        let bytes = format.encode(&document)?;
        results.push_str(&format!("{name} {} {:016x}\n", bytes.len(), hash(&bytes)));
        Ok(())
    };
    record("pdn default".into(), pdn_format())?;
    for effort in 1..=9 {
        let mut format = pdn_format();
        format.set_text("compression", &effort.to_string())?;
        record(format!("pdn {effort}"), format)?;
    }
    record("png default".into(), png_format())?;
    for (depth, depth_name) in
        PngDepth::ALL
            .into_iter()
            .zip(["rgba32", "rgb24-white", "rgb24-black"])
    {
        for (compression, name) in PngCompression::ALL
            .into_iter()
            .zip(["none", "fast", "balanced", "high"])
        {
            let mut format = png_format();
            format.set_text("depth", depth_name)?;
            format.set_text("compression", name)?;
            record(format!("png {depth:?} {compression:?}"), format)?;
        }
    }
    check(&results, ENCODED);
    Ok(())
}

/// Pins what each format writes for documents with no color profile or other
/// metadata, which the color and metadata item must leave byte for byte alike.
#[test]
fn documents_without_metadata_write_the_same_bytes() -> io::Result<()> {
    let plain = sample()?;
    let pixels = plain.composite()?;
    let (width, height) = plain.dimensions();
    let printed = Document::from_pixels(width, height, pixels, Some((300.0, 150.0)))?;
    let registry = Registry::builtin();
    let mut results = String::new();
    for codec in registry.writable() {
        let id = codec.format().id;
        for (name, document) in [("plain", &plain), ("printed", &printed)] {
            let bytes = built_in(id).encode(document)?;
            results.push_str(&format!(
                "{id} {name} {} {:016x}\n",
                bytes.len(),
                hash(&bytes)
            ));
        }
    }
    check(&results, PLAIN);
    Ok(())
}

/// "plain" is the layered sample at 96 dpi; "printed" its composite at 300 by
/// 150 dpi, which TGA, GIF, WebP, DDS, and JPEG XL do not write. PNG writes it
/// since the color and metadata item.
const PLAIN: &str = "\
openpaintr.pdn plain 9105 b8a18fdd6eeae62d
openpaintr.pdn printed 6856 eacbf242175f27d3
openpaintr.png plain 728 239ce5ba8320b697
openpaintr.png printed 749 b280135ab0eb72c1
openpaintr.jpeg plain 592 2c5c8cebcdeadf8b
openpaintr.jpeg printed 592 cc118a3f8f4a519c
openpaintr.bmp plain 3526 887538b34b9eb25c
openpaintr.bmp printed 3526 f1e8f091f595b4ee
openpaintr.tga plain 3966 67ce582a0afa09a9
openpaintr.tga printed 3966 67ce582a0afa09a9
openpaintr.tiff plain 1358 605df65bf7824624
openpaintr.tiff printed 1358 bddbabdf9d60e9f5
openpaintr.gif plain 1526 d8a86887b302c72b
openpaintr.gif printed 1526 d8a86887b302c72b
openpaintr.webp plain 396 ade62955db9d6827
openpaintr.webp printed 396 ade62955db9d6827
openpaintr.dds plain 608 8e921b0ebbc4dbca
openpaintr.dds printed 608 8e921b0ebbc4dbca
openpaintr.jxl plain 336 c2852a383586c9d0
openpaintr.jxl printed 336 c2852a383586c9d0
openpaintr.jxr plain 955 f545033ea4a232b6
openpaintr.jxr printed 955 22be3175519b0d26
";

/// What reading `path` gives: whether it is a document, its size and layers, or
/// the error.
fn describe(path: &Path) -> String {
    match files::read_document(&Registry::builtin(), path) {
        Ok(files::Opened {
            document, project, ..
        }) => {
            let layers: Vec<_> = (0..document.layer_count())
                .map(|layer| {
                    let meta = document.layer_meta(layer).expect("layer");
                    let pixels: Vec<u8> = document
                        .layer_pixels(layer)
                        .expect("layer")
                        .iter()
                        .flat_map(|pixel| pixel.0)
                        .collect();
                    format!(
                        "{}:{}:{}:{}:{:016x}",
                        meta.name,
                        meta.visible,
                        meta.opacity,
                        meta.blend.name(),
                        hash(&pixels)
                    )
                })
                .collect();
            let size = document.dimensions();
            format!(
                "project={project} {}x{} dpi={:?} {}",
                size.0,
                size.1,
                document.resolution_dpi(),
                layers.join(" ")
            )
        }
        Err(error) => format!("{:?}: {error}", error.kind()),
    }
}

#[test]
fn files_open_by_name_and_content_as_before() -> io::Result<()> {
    let directory =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("golden-files-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory)?;
    let document = sample()?;
    let pdn = pdn_format().encode(&document)?;
    let png = png_format().encode(&document)?;
    let cases: [(&str, &[u8]); 14] = [
        ("image.pdn", &pdn),
        ("image.PDN", &pdn),
        ("image.png", &png),
        ("image.PNG", &png),
        ("png-without-extension", &png),
        ("png-named.jpg", &png),
        ("png-named.pdn", &png),
        ("pdn-named.png", &pdn),
        ("pdn-without-extension", &pdn),
        ("text.png", b"not an image"),
        ("text.pdn", b"not an image"),
        ("empty.png", b""),
        ("cut.png", &png[..png.len() / 2]),
        ("cut.pdn", &pdn[..pdn.len() / 2]),
    ];
    let mut results = String::new();
    for (name, bytes) in cases {
        let path = directory.join(name);
        fs::write(&path, bytes)?;
        results.push_str(&format!("{name}: {}\n", describe(&path)));
    }
    results.push_str(&format!(
        "missing.png: {}\n",
        describe(&directory.join("missing.png"))
    ));
    results.push_str(&format!("directory: {}\n", describe(&directory)));
    fs::remove_dir_all(&directory)?;
    check(&results, OPENED);
    Ok(())
}

const ENCODED: &str = "\
pdn default 9105 b8a18fdd6eeae62d\n\
pdn 1 9105 b8a18fdd6eeae62d\n\
pdn 2 9105 b8a18fdd6eeae62d\n\
pdn 3 9105 b8a18fdd6eeae62d\n\
pdn 4 9089 e9ae6f8acffaef66\n\
pdn 5 9089 e9ae6f8acffaef66\n\
pdn 6 9089 e9ae6f8acffaef66\n\
pdn 7 9089 e9ae6f8acffaef66\n\
pdn 8 9089 e9ae6f8acffaef66\n\
pdn 9 9089 e9ae6f8acffaef66\n\
png default 728 239ce5ba8320b697\n\
png Rgba32 None 3517 890ce4a9e1ddcda2\n\
png Rgba32 Fast 1215 fa9bf9245b29d3da\n\
png Rgba32 Balanced 728 239ce5ba8320b697\n\
png Rgba32 High 721 1c55e5361124098b\n\
png Rgb24White None 2666 96630e92d534471c\n\
png Rgb24White Fast 1004 dec96e4b8966f1ae\n\
png Rgb24White Balanced 712 c29b594b2bb125a7\n\
png Rgb24White High 711 da08910296e40973\n\
png Rgb24Black None 2666 df8bbee028c83e54\n\
png Rgb24Black Fast 1007 29c239b53de1297a\n\
png Rgb24Black Balanced 709 542d5bc582a2406c\n\
png Rgb24Black High 709 02bfdd20e7b04cb4\n\
";

const OPENED: &str = "\
image.pdn: project=true 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:7bb60a945b0cf544 Shade:true:180:Multiply:3ff132cac30d11a5 Hidden:false:60:Normal:d279555fa0d33917\n\
image.PDN: project=true 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:7bb60a945b0cf544 Shade:true:180:Multiply:3ff132cac30d11a5 Hidden:false:60:Normal:d279555fa0d33917\n\
image.png: project=false 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:fffafb21c149d025\n\
image.PNG: project=false 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:fffafb21c149d025\n\
png-without-extension: project=false 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:fffafb21c149d025\n\
png-named.jpg: project=false 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:fffafb21c149d025\n\
png-named.pdn: project=false 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:fffafb21c149d025\n\
pdn-named.png: project=true 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:7bb60a945b0cf544 Shade:true:180:Multiply:3ff132cac30d11a5 Hidden:false:60:Normal:d279555fa0d33917\n\
pdn-without-extension: project=true 37x23 dpi=(96.0, 96.0) Background:true:255:Normal:7bb60a945b0cf544 Shade:true:180:Multiply:3ff132cac30d11a5 Hidden:false:60:Normal:d279555fa0d33917\n\
text.png: Unsupported: Unsupported file format.\n\
text.pdn: Unsupported: Unsupported file format.\n\
empty.png: Unsupported: Unsupported file format.\n\
cut.png: InvalidData: The PNG file is invalid, incomplete, or incompatible.\n\
cut.pdn: InvalidData: The PDN file is invalid, incomplete, or incompatible.\n\
missing.png: NotFound: No such file or directory (os error 2)\n\
directory: IsADirectory: Is a directory (os error 21)\n\
";
