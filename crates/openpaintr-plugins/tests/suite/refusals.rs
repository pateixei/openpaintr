use crate::common;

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

#[test]
fn archive_with_symlink_or_unsafe_segments_is_refused() {
    use std::io::Write as _;

    // ZIP symlink entry (S_IFLNK).
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        writer
            .add_symlink("manifest.json", "target.txt", opts)
            .unwrap();
        writer.finish().unwrap();
    }
    let err = openpaintr_plugins::package::read_entries_from_bytes(&buf.into_inner())
        .expect_err("symlink entry must be refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-package");

    for bad_name in ["./manifest.json", "i18n//en-us.json", "i18n/\x07bad.json"] {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            writer.start_file(bad_name, opts).unwrap();
            writer.write_all(b"{}").unwrap();
            writer.finish().unwrap();
        }
        let err = openpaintr_plugins::package::read_entries_from_bytes(&buf.into_inner())
            .expect_err("unsafe path must be refused");
        assert_eq!(diagnostic_key(&err), "plugin-error-path", "{bad_name}");
    }
}

#[test]
fn directory_with_too_many_translation_entries_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("manifest.json"),
        common::valid_manifest_json(false),
    )
    .unwrap();
    std::fs::write(dir.path().join("ui.json"), common::valid_ui_json()).unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), b"\0asm").unwrap();
    let i18n = dir.path().join("i18n");
    std::fs::create_dir(&i18n).unwrap();
    for idx in 0..=openpaintr_plugins::package::MAX_ENTRIES {
        std::fs::write(i18n.join(format!("l{idx:03}.json")), b"{}").unwrap();
    }
    let err = openpaintr_plugins::package::read_directory(dir.path())
        .expect_err("directory exceeding MAX_ENTRIES must be refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-package");
}

#[test]
fn directory_symlinks_and_oversized_files_are_refused() {
    let outside = tempfile::tempdir().expect("outside tempdir");
    let secret = outside.path().join("secret.wasm");
    std::fs::write(&secret, b"\0asm").unwrap();

    // 1. Intermediate directory symlink escape via `manifest.wasm = "sub/plugin.wasm"`.
    let dir = tempfile::tempdir().expect("pkg tempdir");
    let manifest =
        common::valid_manifest_json(false).replace("\"plugin.wasm\"", "\"sub/plugin.wasm\"");
    std::fs::write(dir.path().join("manifest.json"), &manifest).unwrap();
    std::fs::write(dir.path().join("ui.json"), common::valid_ui_json()).unwrap();
    if openpaintr_platform::testing::make_symlink(outside.path(), &dir.path().join("sub")).unwrap()
    {
        let err = openpaintr_plugins::package::read_directory(dir.path())
            .expect_err("intermediate directory symlink must be refused");
        assert_eq!(diagnostic_key(&err), "plugin-error-package");
    }

    // 2. Symlinked i18n directory.
    let dir_i18n = tempfile::tempdir().expect("pkg i18n tempdir");
    std::fs::write(
        dir_i18n.path().join("manifest.json"),
        common::valid_manifest_json(false),
    )
    .unwrap();
    std::fs::write(dir_i18n.path().join("ui.json"), common::valid_ui_json()).unwrap();
    std::fs::write(dir_i18n.path().join("plugin.wasm"), b"\0asm").unwrap();
    if openpaintr_platform::testing::make_symlink(outside.path(), &dir_i18n.path().join("i18n"))
        .unwrap()
    {
        let err = openpaintr_plugins::package::read_directory(dir_i18n.path())
            .expect_err("symlinked i18n directory must be refused");
        assert_eq!(diagnostic_key(&err), "plugin-error-package");
    }

    // 3. Oversized file reports plugin-error-package.
    let dir_big = tempfile::tempdir().expect("pkg big tempdir");
    std::fs::write(
        dir_big.path().join("manifest.json"),
        common::valid_manifest_json(false),
    )
    .unwrap();
    std::fs::write(dir_big.path().join("ui.json"), common::valid_ui_json()).unwrap();
    let big = std::fs::File::create(dir_big.path().join("plugin.wasm")).unwrap();
    big.set_len(openpaintr_plugins::package::MAX_ENTRY_BYTES + 1)
        .unwrap();
    let err = openpaintr_plugins::package::read_directory(dir_big.path())
        .expect_err("oversized entry in directory must be refused");
    assert_eq!(diagnostic_key(&err), "plugin-error-package");

    // 4. Manifest rejects `./` and `//` in wasm path (same archive path rules as package.rs).
    for bad_wasm in ["./plugin.wasm", "sub//plugin.wasm"] {
        let manifest =
            common::valid_manifest_json(false).replace("\"plugin.wasm\"", &format!("{bad_wasm:?}"));
        let err = openpaintr_plugins::manifest::parse_manifest(manifest.as_bytes())
            .expect_err("unsafe wasm path must be refused");
        assert_eq!(diagnostic_key(&err), "plugin-error-field", "{bad_wasm}");
    }
}
