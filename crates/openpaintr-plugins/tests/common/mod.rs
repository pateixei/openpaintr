#![allow(dead_code)]

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use tempfile::TempDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub const PACKAGE_ID: &str = "org.example.invert-colors";

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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

/// Builds `sdk/test-packages/<name>` for `wasm32-wasip2` and returns the
/// component. The build uses its own target directory,
/// `target/plugin-test-packages`, never the workspace's (decision D5).
pub fn sdk_build(name: &str) -> Vec<u8> {
    ensure_wasm_target_installed();
    let root = workspace_root();
    let package_dir = root.join("sdk/test-packages").join(name);
    let target_dir = root.join("target/plugin-test-packages");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-wasip2",
            "--manifest-path",
        ])
        .arg(package_dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target_dir)
        .output()
        .expect("invoke cargo build for a test package");
    assert!(
        output.status.success(),
        "failed to build test package {name}:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let crate_name = name.replace('-', "_");
    fs::read(
        target_dir
            .join("wasm32-wasip2/release")
            .join(format!("{crate_name}.wasm")),
    )
    .expect("read compiled test package component")
}

/// Builds `sdk/test-packages/<name>` and zips its manifest, interface, component,
/// and English catalog into `<name>.openpdnr-plugin` in a new temporary
/// directory. The directory is returned with the file: keep it alive while the
/// package is in use.
pub fn sdk_package(name: &str) -> (TempDir, PathBuf) {
    let wasm = sdk_build(name);
    let package_dir = workspace_root().join("sdk/test-packages").join(name);
    let dir = tempfile::tempdir().expect("create tempdir");
    let path = dir.path().join(format!("{name}.openpdnr-plugin"));
    let file = fs::File::create(&path).expect("create package file");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let files = [
        ("manifest.json", fs::read(package_dir.join("manifest.json"))),
        ("ui.json", fs::read(package_dir.join("ui.json"))),
        ("plugin.wasm", Ok(wasm)),
        (
            "i18n/en-us.json",
            fs::read(package_dir.join("i18n/en-us.json")),
        ),
    ];
    for (entry, bytes) in files {
        let bytes = bytes.unwrap_or_else(|err| panic!("read {name}/{entry}: {err}"));
        writer.start_file(entry, options).expect("start zip entry");
        writer.write_all(&bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip archive");
    (dir, path)
}

/// Builds `sdk/test-packages/<name>` and copies its package files, with the
/// component, into a new unpacked directory, as `plugin pack` reads them.
pub fn sdk_directory(name: &str) -> (TempDir, PathBuf) {
    let wasm = sdk_build(name);
    let package_dir = workspace_root().join("sdk/test-packages").join(name);
    let dir = tempfile::tempdir().expect("create tempdir");
    let root = dir.path().join(name);
    fs::create_dir_all(root.join("i18n")).expect("create i18n dir");
    fs::copy(
        package_dir.join("manifest.json"),
        root.join("manifest.json"),
    )
    .expect("copy manifest");
    fs::copy(package_dir.join("ui.json"), root.join("ui.json")).expect("copy ui.json");
    fs::copy(
        package_dir.join("i18n/en-us.json"),
        root.join("i18n/en-us.json"),
    )
    .expect("copy en-us.json");
    fs::write(root.join("plugin.wasm"), wasm).expect("write plugin.wasm");
    (dir, root)
}

pub fn valid_manifest_json(needs_reduction: bool) -> String {
    format!(
        r#"{{
  "schema_version": 2,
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
        "gpu_wgsl": false,
        "source_regions": false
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

/// The manifest of a one-entry package with the given identifier and version.
pub fn manifest_with(id: &str, version: &str) -> String {
    format!(
        r#"{{
  "schema_version": 2,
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
        "gpu_wgsl": false,
        "source_regions": false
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
