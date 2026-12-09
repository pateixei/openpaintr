//! End-to-end tests for `openpaintr plugin check`, `pack`, and `test`,
//! including `source_regions` (`far-mirror`) and `ordered-strips` (`row-diffusion`).
#![cfg(feature = "plugins")]

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use openpaintr_cli::{
    CheckArgs, Command as CliCommand, PackArgs, PluginArgs, PluginCommand, TestArgs, execute,
};
use openpaintr_codecs::Registry;
use openpaintr_core::{Document, Pixel};
use openpaintr_engine::files::SaveFormat;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> io::Result<Self> {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("plugin-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn build_test_package(name: &str, out_dir: &Path) -> PathBuf {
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
        .expect("build test package");
    assert!(
        output.status.success(),
        "failed to build {name}:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let crate_name = name.replace('-', "_");
    let wasm = fs::read(
        target_dir
            .join("wasm32-wasip2/release")
            .join(format!("{crate_name}.wasm")),
    )
    .expect("read compiled wasm");

    let stage = out_dir.join(name);
    fs::create_dir_all(stage.join("i18n")).expect("create i18n dir");
    fs::copy(
        package_dir.join("manifest.json"),
        stage.join("manifest.json"),
    )
    .expect("copy manifest.json");
    fs::copy(package_dir.join("ui.json"), stage.join("ui.json")).expect("copy ui.json");
    fs::copy(
        package_dir.join("i18n/en-us.json"),
        stage.join("i18n/en-us.json"),
    )
    .expect("copy i18n/en-us.json");
    fs::write(stage.join("plugin.wasm"), wasm).expect("write plugin.wasm");

    let archive = out_dir.join(format!("{name}.openpdnr-plugin"));
    execute(CliCommand::Plugin(PluginArgs {
        command: PluginCommand::Check(CheckArgs {
            path: stage.clone(),
        }),
    }))
    .expect("plugin check directory");
    execute(CliCommand::Plugin(PluginArgs {
        command: PluginCommand::Pack(PackArgs {
            directory: stage,
            output: Some(archive.clone()),
            force: true,
        }),
    }))
    .expect("plugin pack");
    archive
}

fn write_png(path: &Path, (width, height): (u32, u32)) -> io::Result<()> {
    let mut doc = Document::new(width, height)?;
    for y in 0..height {
        for x in 0..width {
            let pixel = Pixel([
                ((x * 7 + y * 13) % 256) as u8,
                ((x * 11 + y * 5) % 256) as u8,
                (((x * 3) ^ (y * 17)) % 256) as u8,
                255,
            ]);
            doc.set_pixel(0, x, y, pixel)?;
        }
    }
    let bytes = SaveFormat::new(&Registry::builtin(), "openpaintr.png")?.encode(&doc)?;
    fs::write(path, bytes)
}

#[test]
fn plugin_test_runs_parallel_tiles_source_regions_and_ordered_strips() -> io::Result<()> {
    let scratch = Scratch::new("all-schedules")?;

    let invert = build_test_package("invert-colors", &scratch.0);
    execute(CliCommand::Plugin(PluginArgs {
        command: PluginCommand::Test(TestArgs {
            package: invert,
            image: None,
            seed: 0,
        }),
    }))
    .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let far_mirror = build_test_package("far-mirror", &scratch.0);
    execute(CliCommand::Plugin(PluginArgs {
        command: PluginCommand::Test(TestArgs {
            package: far_mirror.clone(),
            image: None,
            seed: 0,
        }),
    }))
    .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let wide_png = scratch.0.join("wide.png");
    write_png(&wide_png, (2600, 300))?;
    execute(CliCommand::Plugin(PluginArgs {
        command: PluginCommand::Test(TestArgs {
            package: far_mirror,
            image: Some(wide_png),
            seed: 0,
        }),
    }))
    .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let row_diffusion = build_test_package("row-diffusion", &scratch.0);
    execute(CliCommand::Plugin(PluginArgs {
        command: PluginCommand::Test(TestArgs {
            package: row_diffusion.clone(),
            image: None,
            seed: 0,
        }),
    }))
    .map_err(|errors| io::Error::other(errors.join("\n")))?;

    let tall_png = scratch.0.join("tall.png");
    write_png(&tall_png, (70, 600))?;
    execute(CliCommand::Plugin(PluginArgs {
        command: PluginCommand::Test(TestArgs {
            package: row_diffusion,
            image: Some(tall_png),
            seed: 0,
        }),
    }))
    .map_err(|errors| io::Error::other(errors.join("\n")))?;

    Ok(())
}
