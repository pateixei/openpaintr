//! Fonts installed on the system are found by name, listed without being loaded,
//! and drawn with once used. The files are copies of the bundled fonts in a
//! temporary directory, never the machine's own.

use std::{fs, io, path::Path};

use emath::vec2;
use openpaintr_core::Pixel;
use openpaintr_engine::{
    installed_fonts::{Skipped, discover, discover_with_limit},
    render_settings::{AaMode, TextStyle},
    text_tool::{FontCatalog, TextParams, TextSession},
};

const ARABIC: &[u8] = include_bytes!("../../../assets/fonts/NotoSansArabic-Regular.ttf");
const JAPANESE: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-Regular.ttf");
const ARABIC_NAME: &str = "Noto Sans Arabic";
const JAPANESE_NAME: &str = "Noto Sans JP";

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

/// A collection that holds each of `fonts`, whose table offsets are moved to
/// where the fonts now are.
fn collection(fonts: &[&[u8]]) -> Vec<u8> {
    let header = 12 + 4 * fonts.len();
    let mut out = b"ttcf\x00\x01\x00\x00".to_vec();
    out.extend((fonts.len() as u32).to_be_bytes());
    let mut at = header;
    for font in fonts {
        out.extend((at as u32).to_be_bytes());
        at += font.len();
    }
    for font in fonts {
        let start = out.len();
        out.extend_from_slice(font);
        let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
        for table in 0..tables {
            let entry = start + 12 + 16 * table + 8;
            let moved = read_u32(&out, entry) + start as u32;
            out[entry..entry + 4].copy_from_slice(&moved.to_be_bytes());
        }
    }
    out
}

fn write(directory: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    fs::write(directory.join(name), bytes)
}

#[test]
fn fonts_below_every_directory_are_found_by_family() -> io::Result<()> {
    let user = tempfile::tempdir()?;
    let system = tempfile::tempdir()?;
    fs::create_dir_all(system.path().join("truetype/deep"))?;
    write(user.path(), "A.ttf", ARABIC)?;
    write(&system.path().join("truetype/deep"), "J.OTF", JAPANESE)?;
    write(system.path(), "readme.txt", b"not a font")?;
    let found = discover(&[user.path().to_path_buf(), system.path().to_path_buf()]);
    let names: Vec<_> = found.families.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, [ARABIC_NAME, JAPANESE_NAME]);
    assert!(found.skipped.is_empty());
    // Nothing is loaded by looking.
    let mut catalog = FontCatalog::new();
    catalog.set_installed(&found.families);
    assert_eq!(catalog.families[2..], [ARABIC_NAME, JAPANESE_NAME]);
    Ok(())
}

#[test]
fn the_directory_listed_first_wins_a_repeated_family() -> io::Result<()> {
    let user = tempfile::tempdir()?;
    let system = tempfile::tempdir()?;
    write(user.path(), "mine.ttf", ARABIC)?;
    write(system.path(), "theirs.ttf", ARABIC)?;
    let found = discover(&[user.path().to_path_buf(), system.path().to_path_buf()]);
    assert_eq!(found.families.len(), 1);
    assert_eq!(found.families[0].regular.path, user.path().join("mine.ttf"));
    Ok(())
}

#[test]
fn a_collection_gives_each_of_its_families() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    write(
        directory.path(),
        "both.ttc",
        &collection(&[ARABIC, JAPANESE]),
    )?;
    let found = discover(&[directory.path().to_path_buf()]);
    let listed: Vec<_> = found
        .families
        .iter()
        .map(|f| (f.name.as_str(), f.regular.index))
        .collect();
    assert_eq!(listed, [(ARABIC_NAME, 0), (JAPANESE_NAME, 1)]);

    // The second face of the file is the one that draws.
    let mut catalog = FontCatalog::new();
    catalog.set_installed(&found.families);
    assert!(draws(&mut catalog, JAPANESE_NAME, "\u{3042}\u{3044}") > 0);
    Ok(())
}

#[test]
fn files_that_are_too_large_cut_short_or_not_fonts_are_skipped() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    write(directory.path(), "good.ttf", JAPANESE)?;
    write(directory.path(), "cut.ttf", &ARABIC[..ARABIC.len() / 3])?;
    write(directory.path(), "text.otf", b"hello")?;
    write(directory.path(), "empty.ttc", b"")?;
    let mut big = JAPANESE.to_vec();
    big.push(0);
    write(directory.path(), "big.ttf", &big)?;
    let found = discover_with_limit(&[directory.path().to_path_buf()], JAPANESE.len() as u64);
    let names: Vec<_> = found.families.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, [JAPANESE_NAME]);
    let why = |name: &str| {
        found
            .skipped
            .iter()
            .find(|(path, _)| path.file_name().is_some_and(|n| n == name))
            .map(|(_, why)| why.clone())
    };
    assert_eq!(why("big.ttf"), Some(Skipped::TooLarge));
    assert_eq!(why("cut.ttf"), Some(Skipped::NotAFont));
    assert_eq!(why("text.otf"), Some(Skipped::NotAFont));
    assert_eq!(why("empty.ttc"), Some(Skipped::NotAFont));
    Ok(())
}

/// How many pixels `text` colors when drawn in `family`.
fn draws(catalog: &mut FontCatalog, family: &str, text: &str) -> usize {
    let size = (80, 40);
    let base = vec![Pixel::default(); (size.0 * size.1) as usize];
    let mut session = TextSession::new(
        vec2(2.0, 2.0),
        Pixel([0, 0, 0, 255]),
        TextParams {
            family: family.to_owned(),
            size_px: 24.0,
            ..TextParams::default()
        },
    );
    session.text = text.to_owned();
    session
        .render_preview(
            catalog,
            &base,
            size,
            None,
            AaMode::Analytical,
            TextStyle::Sharp,
        )
        .iter()
        .filter(|pixel| pixel.0[3] > 0)
        .count()
}

#[test]
fn an_installed_family_loads_when_first_used_and_a_missing_one_falls_back() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    write(directory.path(), "jp.ttf", JAPANESE)?;
    let found = discover(&[directory.path().to_path_buf()]);
    let mut catalog = FontCatalog::new();
    catalog.set_installed(&found.families);
    assert!(catalog.offers(JAPANESE_NAME));
    let fallback = draws(&mut catalog, "Not Installed", "Ham");
    assert_eq!(fallback, draws(&mut catalog, "Default (Sans)", "Ham"));
    assert!(!catalog.offers("Not Installed"));
    assert!(draws(&mut catalog, JAPANESE_NAME, "Ham") > 0);
    Ok(())
}

#[test]
fn a_family_whose_file_disappears_leaves_the_list_and_comes_back_when_found() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    write(directory.path(), "jp.ttf", JAPANESE)?;
    let found = discover(&[directory.path().to_path_buf()]);
    fs::remove_file(directory.path().join("jp.ttf"))?;
    let mut catalog = FontCatalog::new();
    catalog.set_installed(&found.families);
    // Drawing falls back to the default family without stopping.
    let default = draws(&mut catalog, "Default (Sans)", "Ham");
    assert_eq!(draws(&mut catalog, JAPANESE_NAME, "Ham"), default);
    assert!(catalog.failed(JAPANESE_NAME));
    assert!(!catalog.offers(JAPANESE_NAME));
    // Reinstalled, it is found and used again.
    write(directory.path(), "jp.ttf", JAPANESE)?;
    catalog.set_installed(&discover(&[directory.path().to_path_buf()]).families);
    assert!(catalog.offers(JAPANESE_NAME));
    assert!(!catalog.failed(JAPANESE_NAME));
    assert!(draws(&mut catalog, JAPANESE_NAME, "Ham") > 0);
    Ok(())
}
