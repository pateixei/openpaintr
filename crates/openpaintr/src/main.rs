//! The `openpaintr` program: the editor, or the command line.
//!
//! On Windows it is a windowed program, so that opening the editor shows no
//! console; `openpaintr-console` is the command line there, shipped as
//! `openpaintr.com`, which the command prompt runs for `openpaintr`.

#![forbid(unsafe_code)]
// The one exception to rule A6, approved by the project owner: only the
// program's root can say this.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(feature = "gui")]
    if let Some(files) = openpaintr_cli::gui_files(&args) {
        return match openpaintr_gui::run_with_files(files) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        };
    }
    openpaintr_cli::run(args)
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, fs, io, path::PathBuf, process::ExitCode};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> io::Result<Self> {
            let dir =
                std::env::temp_dir().join(format!("openpaintr-main-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir)?;
            Ok(Self(dir))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn gui_files_dispatches_existing_files_without_shadowing_commands() -> io::Result<()> {
        let scratch = Scratch::new("gui-files")?;
        let image = scratch.0.join("photo.png");
        let missing = scratch.0.join("missing.png");
        let dash_image = scratch.0.join("-photo.png");
        fs::write(&image, b"png")?;
        fs::write(&dash_image, b"png")?;

        assert_eq!(openpaintr_cli::gui_files(&[]), Some(Vec::new()));
        assert_eq!(
            openpaintr_cli::gui_files(&[OsString::from("gui")]),
            Some(Vec::new())
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[OsString::from("gui"), OsString::from("extra")]),
            None
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[OsString::from("gui"), image.as_os_str().to_os_string()]),
            Some(vec![image.clone()])
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[dash_image.as_os_str().to_os_string()]),
            Some(vec![dash_image.clone()])
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[OsString::from("unknown")]),
            None
        );
        assert_eq!(openpaintr_cli::gui_files(&[OsString::from("--help")]), None);
        assert_eq!(
            openpaintr_cli::gui_files(&[image.as_os_str().to_os_string()]),
            Some(vec![image.clone()])
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[
                image.as_os_str().to_os_string(),
                missing.as_os_str().to_os_string(),
            ]),
            Some(vec![image.clone(), missing])
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[OsString::from("info"), image.as_os_str().to_os_string()]),
            None
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[
                OsString::from("convet"),
                image.as_os_str().to_os_string(),
                OsString::from("out.png"),
            ]),
            None,
            "misspelled CLI subcommand before an existing file must not launch GUI"
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[
                image.as_os_str().to_os_string(),
                OsString::from("--help")
            ]),
            None,
            "CLI option after an existing file must not launch GUI"
        );
        assert_eq!(
            openpaintr_cli::gui_files(&[
                OsString::from("gui"),
                image.as_os_str().to_os_string(),
                OsString::from("--help"),
            ]),
            None,
            "CLI option after gui subcommand must not launch GUI"
        );
        Ok(())
    }

    #[test]
    fn desktop_entry_declares_supported_image_mime_types() -> io::Result<()> {
        let desktop = fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packaging/openpaintr.desktop"),
        )?;
        let mime_line = desktop
            .lines()
            .find(|line| line.starts_with("MimeType="))
            .expect("MimeType line in openpaintr.desktop");
        for mime in [
            "application/x-paintnet",
            "image/png",
            "image/jpeg",
            "image/bmp",
            "image/tiff",
            "image/gif",
            "image/x-tga",
            "image/webp",
            "image/x-dds",
            "image/jxl",
            "image/jxr",
        ] {
            assert!(
                mime_line.contains(mime),
                "openpaintr.desktop missing MIME type {mime}: {mime_line}"
            );
        }
        Ok(())
    }

    #[test]
    fn png_and_pdn_aliases_reject_fifo_without_blocking() -> io::Result<()> {
        let scratch = Scratch::new("fifo")?;
        let fifo = scratch.0.join("pipe.png");
        let out = scratch.0.join("out.png");
        if openpaintr_platform::testing::make_fifo(&fifo)? {
            for alias in ["png", "pdn"] {
                let code = openpaintr_cli::run([
                    OsString::from(alias),
                    fifo.as_os_str().to_os_string(),
                    out.as_os_str().to_os_string(),
                ]);
                assert_eq!(code, ExitCode::FAILURE, "{alias} should reject a FIFO");
                assert!(!out.exists());
            }
        }
        Ok(())
    }
}
