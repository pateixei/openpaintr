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
  "schema_version": 2,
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
        "gpu_wgsl": false,
        "source_regions": false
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
fn manifest_with_schema_version_1_is_refused_as_earlier_contract() {
    let manifest = r#"{
  "schema_version": 1,
  "id": "org.example.legacy",
  "name": "Legacy",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "OpenPaintR",
  "license": "MIT",
  "wasm": "plugin.wasm",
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
        "legacy.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-earlier-contract");
    assert!(err.to_string().contains("org.example.legacy"), "{err}");
}

#[test]
fn manifest_with_two_entries_is_refused() {
    let manifest = r#"{
  "schema_version": 2,
  "id": "org.example.two-entries",
  "name": "Two Entries",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "OpenPaintR",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "entries": [
    {
      "key": "first",
      "kind": "adjustment",
      "label": "menu.first",
      "order": 1000,
      "capabilities": {
        "needs_reduction": false,
        "max_halo_px": 0,
        "needs_seed": false,
        "supports_repeat": true,
        "gpu_wgsl": false,
        "source_regions": false
      }
    },
    {
      "key": "second",
      "kind": "adjustment",
      "label": "menu.second",
      "order": 1001,
      "capabilities": {
        "needs_reduction": false,
        "max_halo_px": 0,
        "needs_seed": false,
        "supports_repeat": true,
        "gpu_wgsl": false,
        "source_regions": false
      }
    }
  ]
}"#;
    let (_dir, path) = common::write_zip_package(
        "two-entries.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let err = load_package(&path).err().expect("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-field");
    assert!(err.to_string().contains("entries"), "{err}");
}

#[test]
fn manifest_without_source_regions_is_refused() {
    let manifest = r#"{
  "schema_version": 2,
  "id": "org.example.missing-source-regions",
  "name": "Missing Source Regions",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "OpenPaintR",
  "license": "MIT",
  "wasm": "plugin.wasm",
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
        "missing-source-regions.openpdnr-plugin",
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
fn component_missing_new_exports_is_refused_as_earlier_contract() {
    use openpaintr_core::{CancelToken, Pixel};
    use openpaintr_engine::operations::{OperationContext, OperationProvider, ParamBag};

    // Minimal valid WebAssembly component binary header (`\0asm`, version 0x0001_000d).
    let empty_component = b"\0asm\x0d\x00\x01\x00";
    let dir = tempfile::tempdir().expect("tempdir");
    let path = common::package_file(
        dir.path(),
        "empty-component.openpdnr-plugin",
        "org.example.earlier-component",
        "1.0.0",
        empty_component,
    );
    let provider = load_package(&path).expect("package loads before first call");
    let entry = provider.entries().into_iter().next().expect("one entry");
    let ctx = OperationContext {
        size: (4, 4),
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel::default(),
        secondary: Pixel::default(),
        selection_bounds: None,
        seed: 0,
    };
    let err = entry
        .plan(&ctx, &ParamBag::new(), &CancelToken::new())
        .expect_err("missing exports must fail");
    assert_eq!(diagnostic_key(&err), "plugin-error-earlier-contract");
    assert!(
        err.to_string().contains("org.example.earlier-component"),
        "{err}"
    );
}

#[test]
fn archive_with_mismatched_local_header_name_is_refused() {
    let manifest = common::valid_manifest_json(false);
    let (_dir, path) = common::write_zip_package(
        "mismatched-header.openpdnr-plugin",
        &[
            ("manifest.json", manifest.as_bytes()),
            ("ui.json", common::valid_ui_json().as_bytes()),
            ("plugin.wasm", b"\0asm"),
            ("i18n/en-us.json", common::valid_english_json().as_bytes()),
        ],
    );
    let mut bytes = std::fs::read(&path).expect("read archive");
    assert!(
        openpaintr_plugins::read_package_from_bytes(&bytes).is_ok(),
        "unmodified archive should be readable"
    );
    let target = b"plugin.wasm";
    let lfh_name_offset = bytes
        .windows(4)
        .enumerate()
        .find_map(|(pos, sig)| {
            if sig != b"PK\x03\x04" || pos + 30 + target.len() > bytes.len() {
                return None;
            }
            let name_len = u16::from_le_bytes([bytes[pos + 26], bytes[pos + 27]]) as usize;
            (name_len == target.len() && &bytes[pos + 30..pos + 30 + name_len] == target)
                .then_some(pos + 30)
        })
        .expect("find local file header for plugin.wasm");
    bytes[lfh_name_offset] = b'x';

    let err = openpaintr_plugins::read_package_from_bytes(&bytes).expect_err("refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-package");
}
