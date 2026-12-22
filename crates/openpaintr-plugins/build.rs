#![forbid(unsafe_code)]

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

const MISSING_TARGET_MSG: &str = "missing the wasm32-wasip2 target, which the built-in effects need; install it with: rustup target add wasm32-wasip2";

const STRIPPED_ENV_EXACT: &[&str] = &[
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_BUILD_TARGET",
    "CARGO_TARGET_DIR",
    "OUT_DIR",
    "TARGET",
    "HOST",
    "PROFILE",
    "OPT_LEVEL",
    "DEBUG",
    "NUM_JOBS",
];

const STRIPPED_ENV_PREFIXES: &[&str] = &[
    "CARGO_FEATURE_",
    "CARGO_CFG_",
    "CARGO_PKG_",
    "CARGO_MANIFEST_",
    "CARGO_PROFILE_",
];

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));

    let effects_root = workspace_root.join("sdk/effects");
    let sdk_root = workspace_root.join("sdk");
    let sdk_crate = sdk_root.join("openpdnr-plugin-sdk");
    let wit_root = manifest_dir.join("wit");

    println!("cargo:rerun-if-env-changed=CARGO_NET_OFFLINE");
    // Not the `sdk/effects` directory itself: Cargo scans a directory
    // recursively, `target/` folders included. A new package must be added to
    // `SOURCES.sha256` (checked by a test), so watching that file catches it.
    println!(
        "cargo:rerun-if-changed={}",
        effects_root.join("SOURCES.sha256").display()
    );
    println!("cargo:rerun-if-changed={}", wit_root.display());
    println!(
        "cargo:rerun-if-changed={}",
        sdk_root.join("Cargo.toml").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        sdk_root.join("Cargo.lock").display()
    );
    emit_rerun_files(&effects_root, true);
    emit_rerun_files(&sdk_crate, true);
    emit_rerun_files(&wit_root, false);

    ensure_wasm_target();

    let packages = discover_effect_packages(&effects_root);
    let cargo = env::var_os("CARGO").expect("CARGO");
    let target_dir = out_dir.join("effects-target");
    let builtin_dir = out_dir.join("builtin");
    fs::create_dir_all(&builtin_dir).expect("create OUT_DIR/builtin");
    let offline =
        env::var("CARGO_NET_OFFLINE").is_ok_and(|value| value.eq_ignore_ascii_case("true"));

    let mut entries_src = String::from("pub(crate) static BUILT_IN: &[(&str, &[u8])] = &[\n");
    for (name, package_dir) in &packages {
        build_effect_package(&cargo, name, &sdk_root, &target_dir, offline);
        let archive_path = builtin_dir.join(format!("{name}.openpdnr-plugin"));
        pack_effect_package(name, package_dir, &target_dir, &archive_path);
        entries_src.push_str(&format!(
            "    ({name:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/builtin/{name}.openpdnr-plugin\"))),\n"
        ));
    }
    entries_src.push_str("];\n");

    fs::write(out_dir.join("builtin.rs"), entries_src).expect("write OUT_DIR/builtin.rs");
}

fn emit_rerun_files(dir: &Path, skip_target: bool) {
    let mut files = Vec::new();
    collect_files(dir, skip_target, &mut files);
    files.sort();
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
    }
}

fn collect_files(dir: &Path, skip_target: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|item| item.path()))
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if skip_target && path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            collect_files(&path, skip_target, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

fn ensure_wasm_target() {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let output = Command::new(rustc)
        .args(["--print", "target-libdir", "--target", "wasm32-wasip2"])
        .output()
        .expect("invoke rustc to check wasm32-wasip2 target");
    if !output.status.success() {
        panic!("{MISSING_TARGET_MSG}");
    }
    let libdir = String::from_utf8_lossy(&output.stdout);
    let libdir = Path::new(libdir.trim());
    if !libdir.is_dir() {
        panic!("{MISSING_TARGET_MSG}");
    }
}

fn discover_effect_packages(effects_root: &Path) -> Vec<(String, PathBuf)> {
    let entries = fs::read_dir(effects_root).unwrap_or_else(|err| {
        panic!(
            "failed to read effects directory {}: {err}",
            effects_root.display()
        )
    });
    let mut packages = Vec::new();
    for entry in entries {
        let path = entry.expect("read sdk/effects entry").path();
        if path.is_dir() && path.join("Cargo.toml").is_file() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .expect("effect directory name must be valid UTF-8")
                .to_owned();
            packages.push((name, path));
        }
    }
    packages.sort_by(|a, b| a.0.cmp(&b.0));
    packages
}

fn build_effect_package(
    cargo: &OsString,
    name: &str,
    sdk_workspace: &Path,
    target_dir: &Path,
    offline: bool,
) {
    let mut cmd = Command::new(cargo);
    for (key, _) in env::vars_os() {
        let Some(key_str) = key.to_str() else {
            continue;
        };
        if STRIPPED_ENV_EXACT.contains(&key_str)
            || STRIPPED_ENV_PREFIXES
                .iter()
                .any(|prefix| key_str.starts_with(prefix))
        {
            cmd.env_remove(&key);
        }
    }

    cmd.args([
        "build",
        "--locked",
        "--release",
        "--target",
        "wasm32-wasip2",
        "--manifest-path",
    ])
    .arg(sdk_workspace.join("Cargo.toml"))
    .arg("--package")
    .arg(name)
    .arg("--target-dir")
    .arg(target_dir);
    if offline {
        cmd.arg("--offline");
    }

    let output = cmd
        .output()
        .unwrap_or_else(|err| panic!("failed to invoke cargo for built-in effect `{name}`: {err}"));
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("wasm32-wasip2") && stderr.contains("may not be installed") {
            panic!("{MISSING_TARGET_MSG}");
        }
        panic!("built-in effect `{name}` failed to build:\n{stderr}");
    }
}

fn pack_effect_package(name: &str, package_dir: &Path, target_dir: &Path, archive_path: &Path) {
    let crate_name = name.replace('-', "_");
    let wasm_path = target_dir
        .join("wasm32-wasip2/release")
        .join(format!("{crate_name}.wasm"));
    let wasm_bytes = fs::read(&wasm_path).unwrap_or_else(|err| {
        panic!(
            "failed to read compiled component {}: {err}",
            wasm_path.display()
        )
    });
    let manifest_bytes = fs::read(package_dir.join("manifest.json")).unwrap_or_else(|err| {
        panic!("failed to read {name}/manifest.json: {err}");
    });
    let ui_bytes = fs::read(package_dir.join("ui.json")).unwrap_or_else(|err| {
        panic!("failed to read {name}/ui.json: {err}");
    });

    let i18n_dir = package_dir.join("i18n");
    let mut i18n_files: Vec<(String, PathBuf)> = fs::read_dir(&i18n_dir)
        .unwrap_or_else(|err| panic!("failed to read {name}/i18n: {err}"))
        .map(|entry| entry.expect("read i18n entry").path())
        .filter(|path| path.is_file())
        .map(|path| {
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .expect("i18n file name must be valid UTF-8")
                .to_owned();
            (file_name, path)
        })
        .collect();
    i18n_files.sort_by(|a, b| a.0.cmp(&b.0));

    let file = File::create(archive_path).unwrap_or_else(|err| {
        panic!("failed to create {}: {err}", archive_path.display());
    });
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);

    for (entry_name, bytes) in [
        ("manifest.json", manifest_bytes),
        ("ui.json", ui_bytes),
        ("plugin.wasm", wasm_bytes),
    ] {
        writer
            .start_file(entry_name, options)
            .expect("start zip entry");
        writer.write_all(&bytes).expect("write zip entry");
    }

    for (file_name, path) in i18n_files {
        let entry_name = format!("i18n/{file_name}");
        let bytes = fs::read(&path)
            .unwrap_or_else(|err| panic!("failed to read {name}/{entry_name}: {err}"));
        writer
            .start_file(&entry_name, options)
            .expect("start i18n zip entry");
        writer.write_all(&bytes).expect("write i18n zip entry");
    }

    writer.finish().expect("finish zip archive");
}
