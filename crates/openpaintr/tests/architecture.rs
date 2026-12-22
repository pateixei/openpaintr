//! Enforces the boundaries described in `docs/architecture.md`.
//!
//! A failure here means a change crossed one of them. Move the code to where it
//! belongs. If the architecture itself must change, the project owner approves
//! it, and the document and this test change together.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

/// What each crate may depend on outside its tests: crates of this workspace,
/// and, where the list is closed, external crates.
struct Rule {
    name: &'static str,
    internal: &'static [&'static str],
    /// `None` leaves the external dependencies open.
    external: Option<&'static [&'static str]>,
    /// Whether the crate must build without windows or widgets.
    headless: bool,
}

const RULES: &[Rule] = &[
    Rule {
        name: "openpaintr-platform",
        internal: &[],
        // Reads physical memory and system language on Windows and macOS.
        external: Some(&["sys-locale", "sysinfo"]),
        headless: true,
    },
    Rule {
        name: "openpaintr-core",
        internal: &[],
        external: Some(&[
            "bytemuck",
            "jflib-gfx",
            "jflib-img-core",
            "jflib-img-pdn",
            "jflib-plat",
            "jflib-rt",
            "libm",
            "png",
            "rayon",
        ]),
        headless: true,
    },
    Rule {
        name: "openpaintr-codecs",
        internal: &["openpaintr-core"],
        external: Some(&[
            "jflib-gfx",
            "jflib-img-bmp",
            "jflib-img-core",
            "jflib-img-dds",
            "jflib-img-gif",
            "jflib-img-jpeg",
            "jflib-img-jxl",
            "jflib-img-jxl-enc",
            "jflib-img-jxr",
            "jflib-img-tga",
            "jflib-img-tiff",
            "jflib-img-webp",
        ]),
        headless: true,
    },
    Rule {
        name: "openpaintr-engine",
        internal: &[
            "openpaintr-codecs",
            "openpaintr-core",
            "openpaintr-platform",
        ],
        external: Some(&[
            "ab_glyph",
            "arabic_reshaper",
            "emath",
            "epaint",
            "fontdb",
            "jflib-gfx",
            "serde",
            "tempfile",
            "unicode-bidi",
        ]),
        headless: true,
    },
    Rule {
        name: "openpaintr-cli",
        internal: &[
            "openpaintr-codecs",
            "openpaintr-core",
            "openpaintr-engine",
            "openpaintr-plugins",
        ],
        external: Some(&["clap", "serde", "serde_json"]),
        headless: true,
    },
    Rule {
        name: "openpaintr-plugins",
        internal: &[
            "openpaintr-core",
            "openpaintr-engine",
            "openpaintr-platform",
        ],
        external: Some(&[
            "flate2",
            "serde",
            "serde_json",
            "wasmtime",
            "wasmtime-wasi",
            "zip",
        ]),
        headless: true,
    },
    Rule {
        name: "openpaintr-gui",
        internal: &[
            "openpaintr-codecs",
            "openpaintr-core",
            "openpaintr-engine",
            "openpaintr-platform",
            "openpaintr-plugins",
        ],
        external: None,
        headless: false,
    },
    Rule {
        name: "openpaintr",
        internal: &["openpaintr-cli", "openpaintr-gui"],
        // A build dependency: the icon of the Windows executables.
        external: Some(&["winresource"]),
        headless: false,
    },
];

/// Windowing, widget, rendering, and desktop crates, which headless crates must
/// not reach even through another dependency.
const INTERFACE_CRATES: &[&str] = &[
    "arboard",
    "eframe",
    "egui",
    "egui-wgpu",
    "egui-winit",
    "egui_glow",
    "glow",
    "rfd",
    "wayland-client",
    "wgpu",
    "winit",
];

/// The only source files that may create or write files, so that every write is
/// atomic or guarded.
const WRITERS: &[&str] = &[
    "openpaintr-engine/src/files.rs",
    "openpaintr-gui/src/storage.rs",
    // They set how files are opened and created on each system, and write
    // nothing themselves.
    "openpaintr-platform/src/lib.rs",
    "openpaintr-platform/src/sys/linux.rs",
    "openpaintr-platform/src/sys/macos.rs",
    "openpaintr-platform/src/sys/other.rs",
    "openpaintr-platform/src/sys/windows.rs",
];

/// Source files that may read a whole file without a size limit, each for a file
/// of the system rather than of a user's document.
const UNBOUNDED_READERS: &[&str] = &[
    // Installed fonts.
    "openpaintr-engine/src/text_tool.rs",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The packages and resolved dependencies, as Cargo reports them.
fn metadata() -> Value {
    let mut command = Command::new(env!("CARGO"));
    command
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .current_dir(root());
    if let Some(platform) = openpaintr_platform::testing::metadata_platform() {
        command.args(["--filter-platform", &platform]);
    }
    let output = command.output().expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid metadata")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn members(metadata: &Value) -> Vec<&Value> {
    let ids: BTreeSet<_> = list(metadata, "workspace_members")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    list(metadata, "packages")
        .iter()
        .filter(|package| ids.contains(text(package, "id")))
        .collect()
}

#[test]
fn every_crate_has_a_rule() {
    let metadata = metadata();
    let found: BTreeSet<_> = members(&metadata)
        .iter()
        .map(|package| text(package, "name"))
        .collect();
    let ruled: BTreeSet<_> = RULES.iter().map(|rule| rule.name).collect();
    assert_eq!(found, ruled, "a crate was added or removed");
}

#[test]
fn crates_declare_only_the_allowed_dependencies() {
    let metadata = metadata();
    let mut problems = Vec::new();
    for package in members(&metadata) {
        let name = text(package, "name");
        let Some(rule) = RULES.iter().find(|rule| rule.name == name) else {
            continue;
        };
        // Declared dependencies cover every platform and optional feature.
        for dependency in list(package, "dependencies") {
            if text(dependency, "kind") == "dev" {
                continue;
            }
            let wanted = text(dependency, "name");
            let internal = wanted.starts_with("openpaintr");
            let allowed = if internal {
                rule.internal.contains(&wanted)
            } else {
                rule.external.is_none_or(|names| names.contains(&wanted))
            };
            if !allowed {
                problems.push(format!("{name} must not depend on {wanted}"));
            }
            if list(dependency, "features")
                .iter()
                .any(|feature| feature == "test-support" || feature == "testing")
            {
                problems.push(format!("{name} enables test helpers of {wanted}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn headless_crates_reach_no_interface_crate() {
    let metadata = metadata();
    let names: BTreeMap<_, _> = list(&metadata, "packages")
        .iter()
        .map(|package| (text(package, "id"), text(package, "name")))
        .collect();
    let nodes: BTreeMap<_, _> = list(&metadata["resolve"], "nodes")
        .iter()
        .map(|node| (text(node, "id"), node))
        .collect();
    let mut problems = Vec::new();
    for package in members(&metadata) {
        let name = text(package, "name");
        if !RULES.iter().any(|rule| rule.name == name && rule.headless) {
            continue;
        }
        let start = text(package, "id");
        let mut seen = BTreeSet::from([start]);
        let mut pending = vec![start];
        while let Some(id) = pending.pop() {
            for dependency in list(nodes[id], "deps") {
                // A kind of `null` is an ordinary dependency.
                let used = list(dependency, "dep_kinds")
                    .iter()
                    .any(|kind| text(kind, "kind") != "dev");
                let next = text(dependency, "pkg");
                if used && seen.insert(next) {
                    pending.push(next);
                }
            }
        }
        problems.extend(
            seen.iter()
                .filter(|id| INTERFACE_CRATES.contains(&names[*id]))
                .map(|id| format!("{name} reaches {}", names[id])),
        );
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The SDK lives outside the workspace (decision D10): no member is inside
/// `sdk/`, and no member depends on it.
#[test]
fn the_sdk_stays_out_of_the_workspace() -> io::Result<()> {
    let metadata = metadata();
    let sdk = fs::canonicalize(root().join("sdk"))?;
    for package in members(&metadata) {
        let name = text(package, "name");
        let manifest = fs::canonicalize(text(package, "manifest_path"))?;
        assert!(
            !manifest.starts_with(&sdk),
            "{name} is a member inside sdk/"
        );
        for dependency in list(package, "dependencies") {
            assert_ne!(
                text(dependency, "name"),
                "openpdnr-plugin-sdk",
                "{name} depends on the SDK"
            );
        }
    }
    Ok(())
}

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            // Tests may write and read as they like.
            if path.file_name().is_none_or(|name| name != "tests") {
                rust_files(&path, files)?;
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn strip_test_modules(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut kept = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed == "#[cfg(test)]" {
            let mut j = i + 1;
            while j < lines.len() {
                let next = lines[j].trim();
                if next.is_empty() || next.starts_with("//") || next.starts_with("#[") {
                    j += 1;
                } else {
                    break;
                }
            }
            if j < lines.len() && is_mod_declaration(lines[j].trim()) {
                if lines[j].trim().ends_with(';') {
                    i = j + 1;
                    continue;
                }
                // Skip inline test module block to its matching brace.
                let mut depth = 0_i32;
                let mut opened = false;
                let mut k = j;
                while k < lines.len() {
                    for ch in lines[k].chars() {
                        match ch {
                            '{' => {
                                depth += 1;
                                opened = true;
                            }
                            '}' => depth -= 1,
                            _ => {}
                        }
                    }
                    k += 1;
                    if opened && depth <= 0 {
                        break;
                    }
                }
                i = k;
                continue;
            }
        }
        kept.push(lines[i]);
        i += 1;
    }
    kept.join("\n")
}

fn is_mod_declaration(line: &str) -> bool {
    if line.starts_with("mod ") {
        return true;
    }
    if let Some(after_pub) = line.strip_prefix("pub") {
        let rest = after_pub.trim_start();
        if rest.starts_with("mod ") {
            return true;
        }
        if let Some(inner) = rest.strip_prefix('(')
            && let Some((_, after_paren)) = inner.split_once(')')
        {
            return after_paren.trim_start().starts_with("mod ");
        }
    }
    false
}

/// The shipped code of every crate: each source file, named from `crates/`,
/// without its test module.
fn sources() -> io::Result<Vec<(String, String)>> {
    let crates = root().join("crates");
    let mut files = Vec::new();
    for rule in RULES {
        rust_files(&crates.join(rule.name).join("src"), &mut files)?;
    }
    files
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)?.replace("\r\n", "\n");
            let shipped = strip_test_modules(&text);
            let name = path.strip_prefix(&crates).unwrap_or(&path);
            Ok((name.to_string_lossy().replace('\\', "/"), shipped))
        })
        .collect()
}

/// The files outside `allowed` that use any of `calls`.
fn offenders(calls: &[&str], allowed: &[&str]) -> io::Result<Vec<String>> {
    Ok(sources()?
        .into_iter()
        .filter(|(name, text)| {
            !allowed.contains(&name.as_str()) && calls.iter().any(|call| text.contains(call))
        })
        .map(|(name, _)| name)
        .collect())
}

#[test]
fn files_are_written_in_one_place_per_crate() -> io::Result<()> {
    let found = offenders(
        &[
            "File::create",
            "File::options",
            "fs::write(",
            "fs::copy(",
            "fs::hard_link(",
            "OpenOptions",
            "NamedTempFile",
            "tempfile::",
            "fs::rename(",
        ],
        WRITERS,
    )?;
    assert!(
        found.is_empty(),
        "write through openpaintr_engine::files or the interface's storage: {found:?}"
    );
    Ok(())
}

/// Rule A7: the system's math library rounds some results differently on
/// each system, which moves pixels, so the crates that compute pixels take
/// these functions from `openpaintr_core::math`.
#[test]
fn pixel_math_is_the_same_on_every_system() -> io::Result<()> {
    let functions = [
        "sin", "cos", "sin_cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh",
        "asinh", "acosh", "atanh", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log", "log2", "log10",
        "powf", "cbrt", "hypot",
    ];
    // Called as methods or by path, on either float type.
    let mut calls: Vec<String> = functions
        .iter()
        .flat_map(|name| {
            [
                format!(".{name}("),
                format!("f64::{name}("),
                format!("f32::{name}("),
            ]
        })
        .collect();
    // `emath`'s vectors call the same functions inside.
    calls.extend(
        [
            ".length()",
            ".normalized()",
            ".distance(",
            "::angled(",
            "::from_angle(",
            ".angle()",
        ]
        .map(String::from),
    );
    let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
    let found: Vec<String> = offenders(&calls, &[])?
        .into_iter()
        .filter(|name| {
            name != "openpaintr-core/src/math.rs"
                && [
                    "openpaintr-core/",
                    "openpaintr-codecs/",
                    "openpaintr-engine/",
                ]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .collect();
    assert!(
        found.is_empty(),
        "use openpaintr_core::math, which rounds the same on every system: {found:?}"
    );
    Ok(())
}

#[test]
fn files_are_read_with_a_limit() -> io::Result<()> {
    let found = offenders(&["fs::read(", "fs::read_to_string("], UNBOUNDED_READERS)?;
    assert!(
        found.is_empty(),
        "limit the size of what is read, as `storage::read_capped` does: {found:?}"
    );
    Ok(())
}

/// Approved small platform modules under `openpaintr-gui/src/platform/` that
/// may contain scoped `#[allow(unsafe_code)]` blocks (rule A5). Each entry must
/// stay on its own system interface with soundness comments and CI coverage.
const APPROVED_UNSAFE_PLATFORM_FILES: &[&str] = &[
    "openpaintr-gui/src/platform/linux/clipboard.rs",
    "openpaintr-gui/src/platform/windows/print.rs",
];

#[test]
fn unsafe_code_stays_out() -> io::Result<()> {
    let crates = root().join("crates");
    let mut seen_approved = BTreeSet::new();
    for entry in APPROVED_UNSAFE_PLATFORM_FILES {
        assert!(
            entry.starts_with("openpaintr-gui/src/platform/"),
            "approved unsafe file must live under openpaintr-gui/src/platform/: {entry}"
        );
        assert!(
            entry.ends_with(".rs"),
            "approved unsafe file must be a .rs file: {entry}"
        );
        assert!(
            !entry.contains(".."),
            "approved unsafe file must not contain '..': {entry}"
        );
        assert!(
            seen_approved.insert(*entry),
            "duplicate approved unsafe file entry: {entry}"
        );
        assert!(
            crates.join(entry).is_file(),
            "approved unsafe file does not exist: {entry}"
        );
    }
    for rule in RULES {
        let directory = crates.join(rule.name);
        let manifest = fs::read_to_string(directory.join("Cargo.toml"))?.replace("\r\n", "\n");
        assert!(
            manifest.contains("[lints]\nworkspace = true"),
            "{} must use the workspace lints",
            rule.name
        );
        let level = if rule.name == "openpaintr-gui" {
            "#![deny(unsafe_code)]"
        } else {
            "#![forbid(unsafe_code)]"
        };
        let mut roots = Vec::new();
        for rel in ["src/lib.rs", "src/main.rs"] {
            let path = directory.join(rel);
            if path.exists() {
                roots.push(path);
            }
        }
        let bin_dir = directory.join("src/bin");
        if bin_dir.is_dir() {
            for entry in fs::read_dir(bin_dir)? {
                let path = entry?.path();
                if path.extension().is_some_and(|ext| ext == "rs") {
                    roots.push(path);
                }
            }
        }
        assert!(!roots.is_empty(), "{} has no crate root", rule.name);
        for root_path in roots {
            let text = fs::read_to_string(&root_path)?;
            assert!(
                text.contains(level),
                "{} ({}) needs {level}",
                rule.name,
                root_path.display()
            );
        }
    }
    // Any mention of `unsafe_code` outside the crate-root forbid/deny attribute
    // and `APPROVED_UNSAFE_PLATFORM_FILES` is rejected, closing bypasses such
    // as `#[allow(unused, unsafe_code)]`.
    let mut found = Vec::new();
    for (name, text) in sources()? {
        if APPROVED_UNSAFE_PLATFORM_FILES.contains(&name.as_str()) {
            continue;
        }
        let has_override = text.lines().any(|line| {
            let trimmed = line.trim();
            !trimmed.starts_with("//")
                && trimmed.contains("unsafe_code")
                && trimmed != "#![forbid(unsafe_code)]"
                && trimmed != "#![deny(unsafe_code)]"
        });
        if has_override {
            found.push(name);
        }
    }
    assert!(found.is_empty(), "unsafe code is not allowed: {found:?}");
    Ok(())
}

/// Where code may depend on the operating system: the platform crate and the
/// interface's platform module.
const PLATFORM_PLACES: &[&str] = &["openpaintr-platform/", "openpaintr-gui/src/platform/"];

/// This file names what it looks for between these two lines, and is checked
/// like any other file outside them.
const SIGNS_BEGIN: &str = "// System-specific signs: begin.";
const SIGNS_END: &str = "// System-specific signs: end.";

// System-specific signs: begin.
/// Lines allowed outside the platform places, each approved by the project
/// owner: the program's root marks it windowed on Windows, and its build script
/// embeds the icon only when building for Windows; nothing else can do either.
const APPROVED: &[(&str, &str)] = &[
    (
        "openpaintr/src/main.rs",
        "#![cfg_attr(windows, windows_subsystem = \"windows\")]",
    ),
    (
        "openpaintr/build.rs",
        "if env::var(\"CARGO_CFG_TARGET_OS\").as_deref() != Ok(\"windows\") {",
    ),
];

/// Whether `line` depends on the operating system: a condition on it (any
/// `cfg` that names `unix`, `windows`, or a `target_` property), its own APIs,
/// or its locations and variables.
fn system_specific(line: &str) -> Option<&'static str> {
    const CONDITION_WORDS: &[&str] = &["unix", "windows", "target_"];
    const SIGNS: &[&str] = &[
        "target_os",
        // What a build script reads of the target's system.
        "CARGO_CFG_TARGET",
        "target_family",
        "target_env",
        "target_vendor",
        "std::os::",
        "env::consts::OS",
        "home_dir",
        "\"/proc",
        "\"/sys",
        "\"/dev/",
        "\"/etc/",
        "\"/usr/",
        "\"LC_ALL\"",
        "\"LC_MESSAGES\"",
        "\"LANG\"",
        "XDG_",
        "APPDATA",
        "USERPROFILE",
        "WINDIR",
        "HOMEPATH",
        "\"HOME\"",
        "C:\\",
        "C:/",
    ];
    if line.contains("cfg") && CONDITION_WORDS.iter().any(|word| line.contains(word)) {
        return Some("a condition on the system");
    }
    SIGNS.iter().copied().find(|sign| line.contains(sign))
}
// System-specific signs: end.

/// Every Rust file of every crate, tests included.
fn all_rust_files(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            all_rust_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

#[test]
fn system_specific_code_stays_in_the_platform_layer() -> io::Result<()> {
    let crates = root().join("crates");
    let mut files = Vec::new();
    for rule in RULES {
        let directory = crates.join(rule.name);
        for part in ["src", "tests", "benches", "examples"] {
            if directory.join(part).is_dir() {
                all_rust_files(&directory.join(part), &mut files)?;
            }
        }
    }
    let mut found = Vec::new();
    for path in files {
        let name = path.strip_prefix(&crates).unwrap_or(&path);
        let name = name.to_string_lossy().replace('\\', "/");
        if PLATFORM_PLACES.iter().any(|place| name.starts_with(place)) {
            continue;
        }
        let text = fs::read_to_string(&path)?;
        let mut naming = false;
        for (number, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed == SIGNS_BEGIN || trimmed == SIGNS_END {
                naming = trimmed == SIGNS_BEGIN;
                continue;
            }
            if naming {
                continue;
            }
            if APPROVED.contains(&(name.as_str(), trimmed)) {
                continue;
            }
            if let Some(sign) = system_specific(line) {
                found.push(format!("{name}:{}: {sign}", number + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "ask openpaintr-platform or the interface's platform module instead: {found:#?}"
    );
    Ok(())
}
