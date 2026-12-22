//! A loaded package keeps its translations, so that the interface can show
//! its entries in the language of the person.

use crate::common;

use openpaintr_plugins::load_package;

#[test]
fn a_loaded_package_exposes_its_english_catalog() {
    let (_dir, path) = common::sdk_package("invert-colors");
    let provider = load_package(&path).expect("loads");
    let catalogs = &provider.translations().catalogs;
    let english = catalogs.get("en-us").expect("an en-us catalog");
    assert!(!english.is_empty(), "the English catalog has entries");
}
