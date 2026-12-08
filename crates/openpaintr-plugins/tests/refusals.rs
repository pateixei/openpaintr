mod common;

use std::io;

use openpaintr_core::Diagnostic;
use openpaintr_plugins::load_package;

fn diagnostic_key(err: &io::Error) -> &'static str {
    err.get_ref()
        .and_then(|source| source.downcast_ref::<Diagnostic>())
        .expect("error carries a Diagnostic")
        .key()
}

#[test]
fn manifest_with_unknown_field_is_refused() {
    let manifest = r#"{
  "schema_version": 1,
  "id": "org.example.invert-colors",
  "name": "Invert Colors",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "OpenPaintR",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "unexpected_field": true,
  "entries": [
    {
      "key": "invert-colors",
      "kind": "adjustment",
      "label": "menu.invert_colors",
      "order": 1000,
      "capabilities": {
        "needs_reduction": false,
        "max_halo_px": 0,
        "needs_seed": false,
        "supports_repeat": true,
        "gpu_wgsl": false
      }
    }
  ]
}"#;
    let (_dir, path) = common::write_zip_package(
        "bad-manifest.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-manifest");
}

#[test]
fn label_containing_ellipsis_dots_is_refused() {
    let manifest =
        common::valid_manifest_json(false).replace("menu.invert_colors", "menu.invert...");
    let (_dir, path) = common::write_zip_package(
        "bad-label.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-field");
}

#[test]
fn archive_entry_with_parent_traversal_is_refused() {
    let manifest = common::valid_manifest_json(false);
    let (_dir, path) = common::write_zip_package(
        "escape.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("../escape.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-path");
}

#[test]
fn package_without_english_translation_is_refused() {
    let manifest = common::valid_manifest_json(false);
    let (_dir, path) = common::write_zip_package(
        "missing-en.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/fr-fr.json", br#"{"menu.invert_colors":"Inverser"}"#),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-translation");
}

#[test]
fn interface_with_non_v1_control_is_refused() {
    let manifest = common::valid_manifest_json(false);
    let ui = r#"{
  "schema_version": 1,
  "entries": [
    {
      "key": "invert-colors",
      "dialog": true,
      "parameters": [
        {
          "key": "mode",
          "label": "param.mode",
          "control": "radio",
          "default": 0,
          "options": ["opt.a", "opt.b"]
        }
      ]
    }
  ]
}"#;
    let (_dir, path) = common::write_zip_package(
        "bad-ui.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", ui.as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-interface");
}

#[test]
fn manifest_with_needs_reduction_true_is_refused() {
    let manifest = common::valid_manifest_json(true);
    let (_dir, path) = common::write_zip_package(
        "needs-reduction.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-capability");
}
