//! Built-in effect packages: discovery, override protection, and source hashes.

use crate::common;

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
};

use openpaintr_engine::operations::OperationProvider as _;
use openpaintr_plugins::discovery::{Location, Search, discover};
use sha2::{Digest, Sha256};

const GAUSSIAN_BLUR_ID: &str = "org.openpaintr.effects.gaussian-blur";
const GAUSSIAN_BLUR_OP: &str = "org.openpaintr.effects.gaussian-blur/gaussian-blur";

#[test]
fn builtin_gaussian_blur_is_discovered_without_search_dirs() {
    let discovery = discover(&[]);
    assert!(
        discovery.refused.is_empty(),
        "unexpected refusals: {:?}",
        discovery.refused
    );

    let provider = discovery
        .loaded
        .iter()
        .find(|provider| provider.id() == GAUSSIAN_BLUR_ID)
        .expect("built-in Gaussian Blur package should be discovered");
    assert_eq!(provider.location(), Location::BuiltIn);

    let entries = provider.entries();
    assert!(
        entries
            .iter()
            .any(|entry| entry.descriptor().id.as_str() == GAUSSIAN_BLUR_OP),
        "expected {GAUSSIAN_BLUR_OP} among entries"
    );
}

#[test]
fn external_package_cannot_replace_builtin() -> io::Result<()> {
    let wasm = b"\0asm".to_vec();
    for location in [Location::User, Location::System, Location::Explicit] {
        let dir = tempfile::tempdir()?;
        common::package_file(
            dir.path(),
            "override-gaussian.openpdnr-plugin",
            GAUSSIAN_BLUR_ID,
            "2.0.0",
            &wasm,
        );

        let discovery = discover(&[Search {
            dir: dir.path().to_path_buf(),
            location,
        }]);

        let loaded = discovery
            .loaded
            .iter()
            .find(|provider| provider.id() == GAUSSIAN_BLUR_ID)
            .expect("built-in Gaussian Blur should remain loaded");
        assert_eq!(loaded.location(), Location::BuiltIn);
        assert_eq!(loaded.version(), "1.0.0");

        let refused_keys: Vec<_> = discovery
            .refused
            .iter()
            .filter_map(|refusal| common::diagnostic_key(&refusal.error))
            .collect();
        assert_eq!(
            refused_keys,
            vec!["plugin-error-collision"],
            "expected collision refusal for {location:?}"
        );
    }
    Ok(())
}

fn sdk_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk")
}

fn effects_dir() -> PathBuf {
    sdk_dir().join("effects")
}

fn collect_package_files(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("read {}: {err}", dir.display()))
        .map(|entry| entry.expect("read dir entry").path())
        .collect();
    entries.sort();

    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            collect_package_files(root, &path, out);
        } else if path.is_file() {
            insert_hash(root, &path, out);
        }
    }
}

fn insert_hash(root: &Path, path: &Path, out: &mut BTreeMap<String, String>) {
    let rel = path
        .strip_prefix(root)
        .expect("file under sdk/")
        .to_string_lossy()
        .replace('\\', "/");
    let bytes = fs::read(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    let digest = Sha256::digest(&bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    out.insert(rel, hex);
}

/// Hashes every file that decides the bytes of the built-in packages: the SDK
/// workspace manifest and lock file, each package under `sdk/effects/`, and the
/// SDK they build against (its manifest, sources, and interface; not its tests).
/// Paths are relative to `sdk/`. `target/` folders are skipped.
fn compute_effect_source_hashes() -> BTreeMap<String, String> {
    let sdk = sdk_dir();
    let mut hashes = BTreeMap::new();
    let sdk_crate = sdk.join("openpdnr-plugin-sdk");
    for name in ["Cargo.toml", "Cargo.lock"] {
        insert_hash(&sdk, &sdk.join(name), &mut hashes);
    }
    insert_hash(&sdk, &sdk_crate.join("Cargo.toml"), &mut hashes);
    for dir in ["src", "wit"] {
        collect_package_files(&sdk, &sdk_crate.join(dir), &mut hashes);
    }
    let root = effects_dir();
    let mut packages: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap_or_else(|err| panic!("read {}: {err}", root.display()))
        .map(|entry| entry.expect("read sdk/effects entry").path())
        .filter(|path| path.is_dir() && path.join("Cargo.toml").is_file())
        .collect();
    packages.sort();

    for package_dir in packages {
        collect_package_files(&sdk, &package_dir, &mut hashes);
    }
    hashes
}

fn format_hashes(hashes: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (path, hex) in hashes {
        let _ = writeln!(out, "{hex}  {path}");
    }
    out
}

fn parse_hashes(text: &str) -> BTreeMap<String, String> {
    let mut hashes = BTreeMap::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let (hex, path) = line.split_once("  ").unwrap_or_else(|| {
            panic!(
                "sdk/effects/SOURCES.sha256 line {}: expected '<sha256>  <path>', got {line:?}",
                idx + 1
            )
        });
        assert!(
            hashes.insert(path.to_owned(), hex.to_owned()).is_none(),
            "sdk/effects/SOURCES.sha256 duplicate entry for {path}"
        );
    }
    hashes
}

#[test]
fn effect_source_hashes_match_committed_list() {
    let manifest_path = effects_dir().join("SOURCES.sha256");
    let text = fs::read_to_string(&manifest_path).unwrap_or_else(|err| {
        panic!(
            "failed to read {}: {err}\nUpdate it with:\n  cargo test --locked -p openpaintr-plugins --test plugin_suite suite::builtin::update_effect_source_hashes -- --ignored",
            manifest_path.display()
        )
    });
    let expected = parse_hashes(&text);
    let actual = compute_effect_source_hashes();

    let mut changed = Vec::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();

    for (path, actual_hex) in &actual {
        match expected.get(path) {
            Some(expected_hex) if expected_hex != actual_hex => changed.push(path.as_str()),
            None => added.push(path.as_str()),
            _ => {}
        }
    }
    for path in expected.keys() {
        if !actual.contains_key(path) {
            removed.push(path.as_str());
        }
    }

    assert!(
        changed.is_empty() && added.is_empty() && removed.is_empty(),
        "sdk/effects/SOURCES.sha256 is out of date:\n  changed: {changed:?}\n  added: {added:?}\n  removed: {removed:?}\nUpdate it with:\n  cargo test --locked -p openpaintr-plugins --test plugin_suite suite::builtin::update_effect_source_hashes -- --ignored"
    );
}

#[test]
#[ignore]
fn update_effect_source_hashes() {
    let manifest_path = effects_dir().join("SOURCES.sha256");
    let contents = format_hashes(&compute_effect_source_hashes());
    fs::write(&manifest_path, contents).expect("write sdk/effects/SOURCES.sha256");
}
