#![allow(dead_code)]

use std::{
    fmt,
    fs::{self, File},
    io::{BufReader, Write as _},
    path::{Path, PathBuf},
    process::Command,
};

use openpaintr_core::{Pixel, decode_png_rgba};
use openpaintr_engine::files::read_capped;
use tempfile::TempDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const MAX_INDEX_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    pub test: u32,
    pub input: String,
    pub effect: String,
    pub parameters: Vec<(String, String)>,
    pub output: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Difference {
    pub max: [u8; 4],
    pub mean: [f64; 4],
    pub differing: usize,
}

impl Difference {
    pub fn within(&self, max: u8, mean: f64) -> bool {
        self.max.iter().all(|&m| m <= max) && self.mean.iter().all(|&m| m <= mean)
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "max=[{}, {}, {}, {}], mean=[{:.3}, {:.3}, {:.3}, {:.3}], differing={}",
            self.max[0],
            self.max[1],
            self.max[2],
            self.max[3],
            self.mean[0],
            self.mean[1],
            self.mean[2],
            self.mean[3],
            self.differing,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub mean: [f64; 4],
    pub std_dev: [f64; 4],
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/effects")
}

pub fn cases() -> Vec<Case> {
    let path = fixtures_dir().join("references.csv");
    let bytes = read_capped(&path, MAX_INDEX_BYTES)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|error| panic!("{} is not valid UTF-8: {error}", path.display()));
    parse_cases(&text)
}

pub fn parse_cases(text: &str) -> Vec<Case> {
    let mut lines = text.lines().enumerate();
    let Some((_, header)) = lines.next() else {
        panic!("references.csv is empty");
    };
    let header = header.trim_start_matches('\u{feff}').trim();
    assert_eq!(
        header, "test,input,effect,parameters,output",
        "unexpected references.csv header: {header:?}"
    );

    let mut parsed = Vec::new();
    for (index, raw_line) in lines {
        let line_no = index + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split(',').collect();
        assert_eq!(
            fields.len(),
            5,
            "references.csv line {line_no}: expected 5 fields, got {} ({line:?})",
            fields.len()
        );
        let test = fields[0].trim().parse::<u32>().unwrap_or_else(|error| {
            panic!(
                "references.csv line {line_no}: invalid test id {:?}: {error}",
                fields[0]
            )
        });
        let param_field = fields[3].trim();
        let parameters = if param_field.is_empty() {
            Vec::new()
        } else {
            param_field
                .split(';')
                .map(|pair| {
                    let (key, value) = pair.trim().split_once('=').unwrap_or_else(|| {
                        panic!("references.csv line {line_no}: invalid parameter {pair:?}")
                    });
                    (key.trim().to_owned(), value.trim().to_owned())
                })
                .collect()
        };
        parsed.push(Case {
            test,
            input: fields[1].trim().to_owned(),
            effect: fields[2].trim().to_owned(),
            parameters,
            output: fields[4].trim().to_owned(),
        });
    }
    parsed
}

fn decode_png(path: &Path) -> ((u32, u32), Vec<Pixel>) {
    let file = File::open(path).unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let decoded = decode_png_rgba(BufReader::new(file))
        .unwrap_or_else(|error| panic!("decode {}: {error}", path.display()));
    ((decoded.width, decoded.height), decoded.pixels)
}

pub fn input(case: &Case) -> ((u32, u32), Vec<Pixel>) {
    decode_png(&fixtures_dir().join("inputs").join(&case.input))
}

pub fn expected(case: &Case) -> ((u32, u32), Vec<Pixel>) {
    decode_png(&fixtures_dir().join("pdn52").join(&case.output))
}

pub fn difference(actual: &[Pixel], expected: &[Pixel]) -> Difference {
    assert_eq!(
        actual.len(),
        expected.len(),
        "pixel lengths differ: {} vs {}",
        actual.len(),
        expected.len()
    );
    if actual.is_empty() {
        return Difference {
            max: [0; 4],
            mean: [0.0; 4],
            differing: 0,
        };
    }

    let mut max = [0_u8; 4];
    let mut sum = [0_u64; 4];
    let mut differing = 0_usize;

    for (a, e) in actual.iter().zip(expected) {
        if a != e {
            differing += 1;
        }
        for (((ac, ec), max_c), sum_c) in a.0.into_iter().zip(e.0).zip(&mut max).zip(&mut sum) {
            let diff = ac.abs_diff(ec);
            *max_c = (*max_c).max(diff);
            *sum_c += u64::from(diff);
        }
    }

    let count = actual.len() as f64;
    Difference {
        max,
        mean: sum.map(|s| s as f64 / count),
        differing,
    }
}

/// Compares `actual` and `expected` pixels for effect fidelity against Paint.NET
/// references.
///
/// Alpha is compared on every pixel. Color channels (R, G, B) are compared only
/// where `expected` alpha is at least 32: below that threshold, color carries
/// little visible weight and is dominated by un-premultiplication rounding.
pub fn fidelity(actual: &[Pixel], expected: &[Pixel]) -> Difference {
    assert_eq!(
        actual.len(),
        expected.len(),
        "pixel lengths differ: {} vs {}",
        actual.len(),
        expected.len()
    );
    if actual.is_empty() {
        return Difference {
            max: [0; 4],
            mean: [0.0; 4],
            differing: 0,
        };
    }

    let mut max = [0_u8; 4];
    let mut sum = [0_u64; 4];
    let mut color_pixels = 0_usize;
    let mut differing = 0_usize;

    for (a, e) in actual.iter().zip(expected) {
        let alpha_diff = a.0[3].abs_diff(e.0[3]);
        if alpha_diff > max[3] {
            max[3] = alpha_diff;
        }
        sum[3] += u64::from(alpha_diff);

        let mut pixel_differs = alpha_diff > 0;
        if e.0[3] >= 32 {
            color_pixels += 1;
            for (((&ac, &ec), max_c), sum_c) in a.0[..3]
                .iter()
                .zip(&e.0[..3])
                .zip(&mut max[..3])
                .zip(&mut sum[..3])
            {
                let diff = ac.abs_diff(ec);
                *max_c = (*max_c).max(diff);
                *sum_c += u64::from(diff);
                if diff > 0 {
                    pixel_differs = true;
                }
            }
        }
        if pixel_differs {
            differing += 1;
        }
    }

    let alpha_count = actual.len() as f64;
    let color_count = color_pixels as f64;
    let mean = [
        if color_pixels > 0 {
            sum[0] as f64 / color_count
        } else {
            0.0
        },
        if color_pixels > 0 {
            sum[1] as f64 / color_count
        } else {
            0.0
        },
        if color_pixels > 0 {
            sum[2] as f64 / color_count
        } else {
            0.0
        },
        sum[3] as f64 / alpha_count,
    ];
    Difference {
        max,
        mean,
        differing,
    }
}

fn workspace_root() -> PathBuf {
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

fn effect_build(name: &str) -> Vec<u8> {
    ensure_wasm_target_installed();
    let root = workspace_root();
    let package_dir = root.join("sdk/effects").join(name);
    let target_dir = root.join("target/plugin-effects");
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
        .expect("invoke cargo build for an effect package");
    assert!(
        output.status.success(),
        "failed to build effect package {name}:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let crate_name = name.replace('-', "_");
    fs::read(
        target_dir
            .join("wasm32-wasip2/release")
            .join(format!("{crate_name}.wasm")),
    )
    .expect("read compiled effect package component")
}

/// Builds `sdk/effects/<name>` for `wasm32-wasip2` using `target/plugin-effects`
/// and zips its manifest, interface, component, and every catalog under `i18n/`
/// into `<name>.openpdnr-plugin` in a new temporary directory.
pub fn effect_package(name: &str) -> (TempDir, PathBuf) {
    let wasm = effect_build(name);
    let package_dir = workspace_root().join("sdk/effects").join(name);
    let dir = tempfile::tempdir().expect("create tempdir");
    let path = dir.path().join(format!("{name}.openpdnr-plugin"));
    let file = File::create(&path).expect("create package file");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut files = vec![
        (
            "manifest.json".to_owned(),
            fs::read(package_dir.join("manifest.json"))
                .unwrap_or_else(|err| panic!("read {name}/manifest.json: {err}")),
        ),
        (
            "ui.json".to_owned(),
            fs::read(package_dir.join("ui.json"))
                .unwrap_or_else(|err| panic!("read {name}/ui.json: {err}")),
        ),
        ("plugin.wasm".to_owned(), wasm),
    ];

    let i18n_dir = package_dir.join("i18n");
    let mut i18n_paths: Vec<PathBuf> = fs::read_dir(&i18n_dir)
        .unwrap_or_else(|err| panic!("read {name}/i18n: {err}"))
        .map(|entry| entry.expect("read i18n dir entry").path())
        .filter(|p| p.is_file())
        .collect();
    i18n_paths.sort();
    for i18n_path in i18n_paths {
        let file_name = i18n_path
            .file_name()
            .expect("i18n file name")
            .to_string_lossy();
        let entry_name = format!("i18n/{file_name}");
        let bytes =
            fs::read(&i18n_path).unwrap_or_else(|err| panic!("read {name}/{entry_name}: {err}"));
        files.push((entry_name, bytes));
    }

    for (entry, bytes) in files {
        writer.start_file(&entry, options).expect("start zip entry");
        writer.write_all(&bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip archive");
    (dir, path)
}

pub fn stats(pixels: &[Pixel]) -> Stats {
    if pixels.is_empty() {
        return Stats {
            mean: [0.0; 4],
            std_dev: [0.0; 4],
        };
    }

    let mut sum = [0_u64; 4];
    for pixel in pixels {
        for (sum_c, channel) in sum.iter_mut().zip(pixel.0) {
            *sum_c += u64::from(channel);
        }
    }
    let count = pixels.len() as f64;
    let mean = sum.map(|s| s as f64 / count);

    let mut var_sum = [0.0_f64; 4];
    for pixel in pixels {
        for ((var_c, &mean_c), channel) in var_sum.iter_mut().zip(&mean).zip(pixel.0) {
            let delta = f64::from(channel) - mean_c;
            *var_c += delta * delta;
        }
    }
    let std_dev = var_sum.map(|v| (v / count).sqrt());

    Stats { mean, std_dev }
}
