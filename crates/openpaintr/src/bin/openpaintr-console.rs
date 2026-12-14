//! The command line alone, as a console program.
//!
//! On Windows the `openpaintr` program is windowed and writes to no console,
//! so this one, shipped beside it as `openpaintr.com`, runs the commands there.
//! Without a command, or with `gui`, it starts the editor beside it and ends,
//! so that `openpaintr` in the command prompt behaves as elsewhere. Outside
//! Windows `openpaintr` does both and this program is not shipped.

#![forbid(unsafe_code)]

use std::{
    env,
    ffi::OsString,
    process::{Command, ExitCode},
};

fn starts_editor(args: &[OsString]) -> bool {
    #[cfg(feature = "gui")]
    {
        openpaintr_cli::gui_files(args).is_some()
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = args;
        false
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if starts_editor(&args) {
        let editor = env::current_exe().ok().and_then(|exe| {
            Some(
                exe.parent()?
                    .join(format!("openpaintr{}", env::consts::EXE_SUFFIX)),
            )
        });
        return match editor.map(|editor| Command::new(&editor).args(&args).spawn()) {
            Some(Ok(_)) => ExitCode::SUCCESS,
            Some(Err(error)) => {
                eprintln!("error: cannot start the editor: {error}");
                ExitCode::FAILURE
            }
            None => {
                eprintln!("error: cannot find the editor");
                ExitCode::FAILURE
            }
        };
    }
    openpaintr_cli::run(args)
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, fs, io, path::PathBuf};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> io::Result<Self> {
            let dir = std::env::temp_dir()
                .join(format!("openpaintr-console-{name}-{}", std::process::id()));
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
    fn starts_editor_matches_gui_file_dispatch() -> io::Result<()> {
        let scratch = Scratch::new("dispatch")?;
        let image = scratch.0.join("photo.png");
        fs::write(&image, b"png")?;

        #[cfg(feature = "gui")]
        {
            assert!(super::starts_editor(&[]));
            assert!(super::starts_editor(&[OsString::from("gui")]));
            assert!(super::starts_editor(&[image.as_os_str().to_os_string()]));
            assert!(super::starts_editor(&[
                OsString::from("gui"),
                image.as_os_str().to_os_string(),
            ]));
        }
        #[cfg(not(feature = "gui"))]
        {
            assert!(!super::starts_editor(&[]));
            assert!(!super::starts_editor(&[OsString::from("gui")]));
            assert!(!super::starts_editor(&[image.as_os_str().to_os_string()]));
            assert!(!super::starts_editor(&[
                OsString::from("gui"),
                image.as_os_str().to_os_string(),
            ]));
        }
        assert!(!super::starts_editor(&[
            OsString::from("gui"),
            OsString::from("extra"),
        ]));
        assert!(!super::starts_editor(&[
            OsString::from("gui"),
            OsString::from("--help"),
        ]));
        assert!(!super::starts_editor(&[
            OsString::from("info"),
            image.as_os_str().to_os_string(),
        ]));
        assert!(!super::starts_editor(&[OsString::from("--version")]));
        Ok(())
    }
}
