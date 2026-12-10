//! Built-in operations remain listed even when `--plugins` points to an empty directory.
#![cfg(feature = "plugins")]

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> io::Result<Self> {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("builtin-ops-{name}-{}", std::process::id()));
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

const PLUGINS_DIR_ENV: &str = "OPENPAINTR_TEST_PLUGINS_DIR";

#[test]
#[ignore]
fn run_operations_with_plugins_dir() {
    let dir = std::env::var_os(PLUGINS_DIR_ENV).expect("OPENPAINTR_TEST_PLUGINS_DIR");
    let code = openpaintr_cli::run([
        OsString::from("operations"),
        OsString::from("--plugins"),
        dir,
    ]);
    assert_eq!(code, ExitCode::SUCCESS);
}

#[test]
fn operations_with_empty_plugins_dir_lists_builtin_gaussian_blur() -> io::Result<()> {
    let scratch = Scratch::new("empty")?;
    let exe = std::env::current_exe()?;
    let output = Command::new(exe)
        .args([
            "--ignored",
            "--exact",
            "run_operations_with_plugins_dir",
            "--nocapture",
        ])
        .env(PLUGINS_DIR_ENV, &scratch.0)
        .output()?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "helper failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("warning:"),
        "unexpected warning on stderr:\n{stderr}"
    );

    for expected_line in [
        "org.openpaintr.effects.gaussian-blur/gaussian-blur (effect)",
        "  --param radius=<0 to 300> [default: 2]",
        "  --param gamma_boost=<-0.99 to 2> [default: 0]",
        "  --param quality=<1 to 4> [default: 3]",
    ] {
        assert!(
            stdout.lines().any(|line| line == expected_line),
            "missing line {expected_line:?} in stdout:\n{stdout}"
        );
    }
    Ok(())
}
