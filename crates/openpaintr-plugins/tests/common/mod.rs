#![allow(dead_code)]

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

use tempfile::TempDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub const PACKAGE_ID: &str = "org.example.invert-colors";

static GUEST_WASM: OnceLock<Vec<u8>> = OnceLock::new();

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn guest_wasm_bytes() -> &'static [u8] {
    GUEST_WASM.get_or_init(|| {
        ensure_wasm_target_installed();
        let root = workspace_root();
        let guest_manifest = root.join("prototypes/operation-registry/guest/Cargo.toml");
        let target_dir = root.join("target/plugin-test-guest");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(cargo)
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-wasip2",
                "--manifest-path",
            ])
            .arg(&guest_manifest)
            .arg("--target-dir")
            .arg(&target_dir)
            .output()
            .expect("invoke cargo build for wasm32-wasip2 guest");
        assert!(
            output.status.success(),
            "failed to build wasm32-wasip2 guest:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        let wasm_path = target_dir.join("wasm32-wasip2/release/invert_colors_guest.wasm");
        fs::read(&wasm_path).expect("read compiled wasm32-wasip2 guest component")
    })
}

fn ensure_wasm_target_installed() {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .expect("run rustup target list --installed");
    assert!(
        output.status.success(),
        "failed to check installed rustup targets; ensure `rustup target add wasm32-wasip2` is installed"
    );
    let installed = String::from_utf8_lossy(&output.stdout);
    assert!(
        installed.lines().any(|line| line.trim() == "wasm32-wasip2"),
        "missing wasm32-wasip2 target; install it with: rustup target add wasm32-wasip2"
    );
}

pub fn valid_manifest_json(needs_reduction: bool) -> String {
    format!(
        r#"{{
  "schema_version": 1,
  "id": "{PACKAGE_ID}",
  "name": "Invert Colors",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "OpenPaintR",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "entries": [
    {{
      "key": "invert-colors",
      "kind": "adjustment",
      "label": "menu.invert_colors",
      "order": 1000,
      "capabilities": {{
        "needs_reduction": {needs_reduction},
        "max_halo_px": 0,
        "needs_seed": false,
        "supports_repeat": true,
        "gpu_wgsl": false
      }}
    }}
  ]
}}"#
    )
}

pub fn valid_ui_json() -> &'static str {
    r#"{
  "schema_version": 1,
  "entries": [
    {
      "key": "invert-colors",
      "dialog": false,
      "parameters": []
    }
  ]
}"#
}

pub fn valid_english_json() -> &'static str {
    r#"{
  "menu.invert_colors": "Invert Colors"
}"#
}

pub fn write_zip_package(file_name: &str, entries: &[(&str, &[u8])]) -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("create tempdir");
    for (name, bytes) in entries {
        if let Some((parent, _)) = name.rsplit_once('/')
            && !parent.contains("..")
            && !parent.starts_with('/')
        {
            fs::create_dir_all(dir.path().join("staged").join(parent)).expect("create parent");
        }
        let _ = bytes;
    }

    let archive_path = dir.path().join(file_name);
    let file = fs::File::create(&archive_path).expect("create package file");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in entries {
        writer.start_file(*name, options).expect("start zip entry");
        writer.write_all(bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip archive");
    (dir, archive_path)
}

pub fn build_invert_package() -> (TempDir, PathBuf) {
    let manifest = valid_manifest_json(false);
    let ui = valid_ui_json();
    let en_us = valid_english_json();
    let wasm = guest_wasm_bytes();

    let dir = tempfile::tempdir().expect("create tempdir");
    let staging = dir.path().join("staging");
    fs::create_dir_all(staging.join("i18n")).expect("create i18n dir");
    fs::write(staging.join("manifest.json"), manifest.as_bytes()).expect("write manifest");
    fs::write(staging.join("ui.json"), ui.as_bytes()).expect("write ui.json");
    fs::write(staging.join("plugin.wasm"), wasm).expect("write plugin.wasm");
    fs::write(staging.join("i18n/en-us.json"), en_us.as_bytes()).expect("write en-us.json");

    let archive_path = dir.path().join("invert.openpdnr-plugin");
    let file = fs::File::create(&archive_path).expect("create package archive");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, rel) in [
        ("manifest.json", "manifest.json"),
        ("ui.json", "ui.json"),
        ("plugin.wasm", "plugin.wasm"),
        ("i18n/en-us.json", "i18n/en-us.json"),
    ] {
        let bytes = fs::read(staging.join(rel)).expect("read staged file");
        writer.start_file(name, options).expect("start zip entry");
        writer.write_all(&bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip archive");
    (dir, archive_path)
}

/// Builds one of the `tests/guests/` crates for `wasm32-wasip2` and returns its
/// component. The crate's name is `plugin-test-guest-<name>`.
pub fn guest_component(name: &str) -> Vec<u8> {
    ensure_wasm_target_installed();
    let root = workspace_root();
    let guest_manifest = root.join(format!(
        "crates/openpaintr-plugins/tests/guests/{name}/Cargo.toml"
    ));
    let target_dir = root.join("target/plugin-test-guests");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args([
            "build",
            "--release",
            "--target",
            "wasm32-wasip2",
            "--manifest-path",
        ])
        .arg(&guest_manifest)
        .arg("--target-dir")
        .arg(&target_dir)
        .output()
        .expect("invoke cargo build for a test guest");
    assert!(
        output.status.success(),
        "failed to build test guest {name}:\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
    let file = format!("plugin_test_guest_{}.wasm", name.replace('-', "_"));
    fs::read(target_dir.join("wasm32-wasip2/release").join(file))
        .expect("read compiled test guest component")
}

/// The manifest of a one-entry package with the given identifier and version.
pub fn manifest_with(id: &str, version: &str) -> String {
    format!(
        r#"{{
  "schema_version": 1,
  "id": "{id}",
  "name": "Test package",
  "version": "{version}",
  "api_version": "1.0",
  "author": "OpenPaintR",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "entries": [
    {{
      "key": "invert-colors",
      "kind": "adjustment",
      "label": "menu.run",
      "order": 1000,
      "capabilities": {{
        "needs_reduction": false,
        "max_halo_px": 0,
        "needs_seed": false,
        "supports_repeat": true,
        "gpu_wgsl": false
      }}
    }}
  ]
}}"#
    )
}

/// Zips a one-entry package with the given identifier, version, and component.
pub fn package_file(dir: &Path, file_name: &str, id: &str, version: &str, wasm: &[u8]) -> PathBuf {
    let path = dir.join(file_name);
    let file = fs::File::create(&path).expect("create package file");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in [
        ("manifest.json", manifest_with(id, version).into_bytes()),
        ("ui.json", valid_ui_json().as_bytes().to_vec()),
        ("plugin.wasm", wasm.to_vec()),
        ("i18n/en-us.json", br#"{ "menu.run": "Run" }"#.to_vec()),
    ] {
        writer.start_file(name, options).expect("start zip entry");
        writer.write_all(&bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip archive");
    path
}

/// The diagnostic key carried by an error, if it has one.
pub fn diagnostic_key(err: &std::io::Error) -> Option<&'static str> {
    err.get_ref()?
        .downcast_ref::<openpaintr_core::Diagnostic>()
        .map(openpaintr_core::Diagnostic::key)
}
