use std::{io, path::Path};

use openpaintr_core::Pixel;

use super::{
    ColorPalette, DEFAULT_SWATCHES, LEGACY_PALETTE_FILE, PALETTE_FILE, PALETTE_LIMIT,
    PalettePreset, RibbonSwatch, format_hex, parse_hex,
};
use crate::storage::migrate;

#[test]
fn an_unreadable_palette_falls_back_and_is_left_untouched() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("palette.txt");
    let oversized = "FF112233\n".repeat(PALETTE_LIMIT as usize / 9 + 1);
    std::fs::write(&path, &oversized)?;

    let file = |path: &Path| Some(migrate(path.into(), None, PALETTE_LIMIT));
    let mut palette = ColorPalette::with_palette_file([0; 3], [0; 3], file(&path));
    assert_eq!(palette.swatches, DEFAULT_SWATCHES);
    palette.autosave();
    assert_eq!(std::fs::read_to_string(&path)?, oversized);
    let error = palette.load_from(&path).expect_err("oversized");
    assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);

    // A missing file is still created on the first change.
    let missing = temp.path().join("new.txt");
    let mut palette = ColorPalette::with_palette_file([0; 3], [0; 3], file(&missing));
    palette.autosave();
    assert!(missing.is_file());

    // An old palette file is migrated.
    let legacy = temp.path().join(LEGACY_PALETTE_FILE);
    std::fs::write(&legacy, "FF010203\n")?;
    let new = temp.path().join("config").join(PALETTE_FILE);
    let migrated = migrate(new.clone(), Some(legacy), PALETTE_LIMIT);
    let palette = ColorPalette::with_palette_file([0; 3], [0; 3], Some(migrated));
    assert_eq!(palette.swatches, [[1, 2, 3, 255]]);
    assert!(new.is_file());

    // A failed save is reported once.
    let mut palette =
        ColorPalette::with_palette_file([0; 3], [0; 3], file(&path.join("below-a-file")));
    palette.save_error = None;
    palette.palette_path = Some(path.join("below-a-file"));
    palette.autosave();
    assert!(palette.take_save_error().is_some());
    assert!(palette.take_save_error().is_none());
    Ok(())
}

#[test]
fn hex_round_trip_and_paint_net_palette_txt_work() {
    assert_eq!(parse_hex("#674BC3"), Some([103, 75, 195, 255]));
    assert_eq!(parse_hex("80112233"), Some([0x11, 0x22, 0x33, 0x80]));
    assert_eq!(format_hex([103, 75, 195, 255]), "#674BC3");

    let mut palette = ColorPalette::new([0, 0, 0], [255, 255, 255]);
    let txt = palette.serialize_palette_txt();
    let parsed = ColorPalette::parse_palette_txt(&txt);
    assert_eq!(parsed, palette.swatches);
    palette.apply_preset(PalettePreset::Grayscale);
    assert_eq!(palette.swatches.len(), 16);
}

#[test]
fn parse_hex_rejects_signs_and_reset_restores_black_and_white_swatches() {
    assert_eq!(parse_hex("+112233"), None);
    assert_eq!(parse_hex("-112233"), None);
    assert_eq!(parse_hex("#+112233"), None);

    let mut palette = ColorPalette::new([10, 20, 30], [40, 50, 60]);
    palette.selected_swatch = RibbonSwatch::Black;
    palette.set_active_alpha(17);
    assert_eq!(palette.primary(), Pixel([0, 0, 0, 17]));
    palette.selected_swatch = RibbonSwatch::White;
    palette.set_active_alpha(33);
    assert_eq!(palette.primary(), Pixel([255, 255, 255, 33]));

    palette.reset();
    assert_eq!(palette.primary(), Pixel([0, 0, 0, 255]));
    assert_eq!(palette.secondary(), Pixel([255, 255, 255, 255]));
    palette.selected_swatch = RibbonSwatch::Black;
    assert_eq!(palette.primary(), Pixel([0, 0, 0, 255]));
    palette.selected_swatch = RibbonSwatch::White;
    assert_eq!(palette.primary(), Pixel([255, 255, 255, 255]));
}
