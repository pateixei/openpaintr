use std::{fs, io, path::Path};

use super::*;

/// An environment from a list of variables.
fn variables<'a>(list: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| {
        list.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(value))
    }
}

fn answers(
    system: System,
    list: &[(&str, &str)],
    exe: Option<&Path>,
) -> (String, String, Vec<PathBuf>) {
    let lookup = variables(list);
    let env = Environment::new(&lookup, exe);
    let show = |kind| {
        user_dir(system, &env, kind).map_or_else(
            |error| format!("{:?}", error.kind()),
            |path| path.display().to_string(),
        )
    };
    (
        show(UserDirectory::Config),
        show(UserDirectory::State),
        translation_dirs(system, &env),
    )
}

/// A case's name, its environment variables, and whether it is portable.
type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, bool);

/// The same text as the interface's golden test of today's Linux answers, up
/// to the history memory, which the interface computes.
#[test]
fn linux_answers_match_the_recorded_ones() -> io::Result<()> {
    let fixture = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/platform/linux-answers.txt"),
    )?;
    let expected = fixture
        .split("## history memory")
        .next()
        .expect("a first part");

    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("bin");
    fs::create_dir(&exe)?;
    // The same on every system that runs the test, whose own separator joins
    // the parts.
    let show = |path: &Path| {
        match path.strip_prefix(&exe) {
            Ok(rest) => format!("<exe>/{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
        .replace('\\', "/")
    };
    let full = [
        ("HOME", "/home/u"),
        ("XDG_CONFIG_HOME", "/xdg/config"),
        ("XDG_STATE_HOME", "/xdg/state"),
        ("XDG_DATA_HOME", "/xdg/data"),
        ("XDG_DATA_DIRS", "/opt/share:/usr/share"),
    ];
    let cases: Vec<Case> = vec![
        ("home only", vec![("HOME", "/home/u")], false),
        ("every XDG variable", full.to_vec(), false),
        (
            "relative XDG variables",
            vec![
                ("HOME", "/home/u"),
                ("XDG_CONFIG_HOME", "config"),
                ("XDG_STATE_HOME", "state"),
                ("XDG_DATA_HOME", "data"),
                ("XDG_DATA_DIRS", "share"),
            ],
            false,
        ),
        (
            "mixed data directories",
            vec![
                ("HOME", "/home/u"),
                ("XDG_DATA_DIRS", "rel::/a/share:/b/share:"),
            ],
            false,
        ),
        ("nothing set", vec![], false),
        ("relative home", vec![("HOME", "home")], false),
        (
            "Windows variables",
            vec![
                ("HOME", "/home/u"),
                ("APPDATA", "/appdata"),
                ("LOCALAPPDATA", "/localappdata"),
                ("USERPROFILE", "/profile"),
            ],
            false,
        ),
        (
            "data directory variable",
            vec![("HOME", "/home/u"), (DATA_DIR_VARIABLE, "/custom")],
            false,
        ),
        (
            "relative data directory variable",
            vec![("HOME", "/home/u"), (DATA_DIR_VARIABLE, "custom")],
            false,
        ),
        ("portable", full.to_vec(), true),
        (
            "portable with the data directory variable",
            vec![("HOME", "/home/u"), (DATA_DIR_VARIABLE, "/custom")],
            true,
        ),
    ];
    let mut text = String::new();
    for (name, list, portable) in cases {
        let marker = exe.join(PORTABLE_MARKER);
        if portable {
            fs::write(&marker, "")?;
        } else if marker.exists() {
            fs::remove_file(&marker)?;
        }
        let lookup = variables(&list);
        text.push_str(&format!("## {name}\n"));
        let env = Environment::new(&lookup, Some(&exe));
        text.push_str(&format!(
            "data: {}\n",
            data_dir(System::Linux, &env)
                .as_deref()
                .map_or("none".into(), show)
        ));
        for (label, kind) in [
            ("config", UserDirectory::Config),
            ("state", UserDirectory::State),
        ] {
            for exe_dir in [Some(exe.as_path()), None] {
                let env = Environment::new(&lookup, exe_dir);
                let answer = user_dir(System::Linux, &env, kind).map_or_else(
                    |error| format!("error {:?}", error.kind()),
                    |dir| show(&dir.join("file")),
                );
                let with = if exe_dir.is_some() {
                    ""
                } else {
                    " (no executable)"
                };
                text.push_str(&format!("{label}{with}: {answer}\n"));
            }
        }
        text.push_str("translations:\n");
        for directory in translation_dirs(System::Linux, &env) {
            text.push_str(&format!("  {}\n", show(&directory)));
        }
    }
    assert_eq!(text, expected);
    Ok(())
}

#[test]
fn windows_keeps_settings_in_the_roaming_profile_and_state_locally() {
    let exe = Path::new(r"C:\Program Files\OpenPaintR");
    let list = [
        ("APPDATA", r"C:\Users\u\AppData\Roaming"),
        ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
        ("USERPROFILE", r"C:\Users\u"),
        ("XDG_CONFIG_HOME", "/xdg"),
        ("HOME", "/home"),
    ];
    let (config, state, translations) = answers(System::Windows, &list, Some(exe));
    let roaming = Path::new(r"C:\Users\u\AppData\Roaming").join("OpenPaintR");
    assert_eq!(config, roaming.display().to_string());
    assert_eq!(
        state,
        Path::new(r"C:\Users\u\AppData\Local")
            .join("OpenPaintR")
            .display()
            .to_string()
    );
    assert_eq!(
        translations,
        [exe.join("translations"), roaming.join("translations")]
    );

    // Without the two variables, the profile; without it, the executable's
    // directory; without that, nothing.
    let (config, state, _) = answers(
        System::Windows,
        &[("USERPROFILE", r"\\server\u")],
        Some(exe),
    );
    let profile = Path::new(r"\\server\u");
    assert_eq!(
        config,
        profile
            .join("AppData")
            .join("Roaming")
            .join("OpenPaintR")
            .display()
            .to_string()
    );
    assert_eq!(
        state,
        profile
            .join("AppData")
            .join("Local")
            .join("OpenPaintR")
            .display()
            .to_string()
    );
    for relative in ["relative", "/unix/style", r"C:relative"] {
        let (config, _, translations) =
            answers(System::Windows, &[("APPDATA", relative)], Some(exe));
        assert_eq!(config, exe.display().to_string(), "{relative}");
        assert_eq!(translations, [exe.join("translations")]);
    }
    let (config, _, translations) = answers(System::Windows, &[], None);
    assert_eq!(config, "NotFound");
    assert!(translations.is_empty());
}

#[test]
fn each_system_reads_paths_by_its_own_rules() {
    let absolute = |system: System, path: &str| system.is_absolute(OsStr::new(path));
    for system in [System::Linux, System::MacOs] {
        assert!(absolute(system, "/home/u"));
        assert!(!absolute(system, r"C:\Users"));
        assert!(!absolute(system, "home"));
        assert_eq!(
            system.split_paths(OsStr::new("/a::/b:")),
            [PathBuf::from("/a"), PathBuf::from("/b")]
        );
    }
    for path in [r"C:\Users", "C:/Users", r"\\server\share", "//server/share"] {
        assert!(absolute(System::Windows, path), "{path}");
    }
    for path in ["/home/u", r"C:Users", "Users", r"\Users", ""] {
        assert!(!absolute(System::Windows, path), "{path}");
    }
    assert_eq!(
        System::Windows.split_paths(OsStr::new(r"C:\a;;D:\b")),
        [PathBuf::from(r"C:\a"), PathBuf::from(r"D:\b")]
    );
}

#[test]
fn macos_keeps_user_files_in_application_support() {
    let exe = Path::new("/Applications/OpenPaintR.app/Contents/MacOS");
    let (config, state, translations) = answers(System::MacOs, &[("HOME", "/Users/u")], Some(exe));
    let support = Path::new("/Users/u/Library/Application Support/OpenPaintR");
    let slashes = |text: &str| text.replace('\\', "/");
    let (config, state) = (slashes(&config), slashes(&state));
    assert_eq!(config, slashes(&support.display().to_string()));
    assert_eq!(state, config);
    assert_eq!(
        translations,
        [
            Path::new("/Applications/OpenPaintR.app/Contents/Resources/translations").to_path_buf(),
            exe.join("translations"),
            support.join("translations"),
        ]
    );
    let (config, _, _) = answers(System::MacOs, &[], None);
    assert_eq!(config, "NotFound");
    // Outside a bundle, only the executable's own directory.
    let (_, _, translations) = answers(System::MacOs, &[], Some(Path::new("/usr/local/bin")));
    assert_eq!(
        translations,
        [Path::new("/usr/local/bin").join("translations")]
    );
}

#[test]
fn the_data_directory_replaces_every_system_location() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("app");
    fs::create_dir(&exe)?;
    fs::write(exe.join(PORTABLE_MARKER), "")?;
    let list = [
        ("HOME", "/home/u"),
        ("APPDATA", "/appdata"),
        ("USERPROFILE", "/p"),
    ];
    for system in [System::Linux, System::Windows, System::MacOs] {
        let (config, state, translations) = answers(system, &list, Some(&exe));
        let data = exe.join(PORTABLE_DIRECTORY);
        assert_eq!(config, data.display().to_string(), "{system:?}");
        assert_eq!(state, config);
        assert_eq!(translations.last(), Some(&data.join("translations")));
    }
    Ok(())
}

#[test]
fn memory_is_read_from_the_mem_total_line() {
    assert_eq!(
        linux::mem_total("MemFree: 1 kB\nMemTotal:  8 kB\n"),
        Some(8192)
    );
    for unreadable in ["", "MemTotal: many kB", "SwapTotal: 4 kB"] {
        assert_eq!(linux::mem_total(unreadable), None);
    }
    if System::CURRENT == System::Linux {
        assert!(physical_memory().is_some_and(|bytes| bytes > 0));
    }
}

#[test]
fn every_system_names_its_font_directories() {
    let paths = |system, list: &[(&str, &str)]| {
        let lookup = variables(list);
        let env = Environment::new(&lookup, None);
        font_dirs(system, &env)
            .iter()
            .map(|path| path.display().to_string().replace('\\', "/"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths(System::Linux, &[("HOME", "/home/a")]),
        [
            "/home/a/.fonts",
            "/home/a/.local/share/fonts",
            "/usr/local/share/fonts",
            "/usr/share/fonts"
        ]
    );
    assert_eq!(
        paths(
            System::Linux,
            &[
                ("HOME", "/home/a"),
                ("XDG_DATA_HOME", "/data"),
                ("XDG_DATA_DIRS", "/opt/share:relative:/usr/share"),
            ]
        ),
        [
            "/home/a/.fonts",
            "/data/fonts",
            "/opt/share/fonts",
            "/usr/share/fonts"
        ]
    );
    assert_eq!(
        paths(
            System::Windows,
            &[
                ("LOCALAPPDATA", r"C:\Users\a\AppData\Local"),
                ("WINDIR", r"D:\Win")
            ]
        ),
        [
            "C:/Users/a/AppData/Local/Microsoft/Windows/Fonts",
            "D:/Win/Fonts"
        ]
    );
    assert_eq!(
        paths(System::Windows, &[("WINDIR", "relative")]),
        ["C:/Windows/Fonts"]
    );
    assert_eq!(
        paths(System::MacOs, &[("HOME", "/Users/a")]),
        [
            "/Users/a/Library/Fonts",
            "/Library/Fonts",
            "/System/Library/Fonts"
        ]
    );
    // Without a home, only the system's own directories remain.
    assert_eq!(
        paths(System::MacOs, &[]),
        ["/Library/Fonts", "/System/Library/Fonts"]
    );
}

#[test]
fn a_fifo_opens_without_blocking() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let fifo = temp.path().join("fifo");
    if !testing::make_fifo(&fifo)? {
        return Ok(());
    }
    // Without the flag, opening a FIFO that nobody writes to waits forever.
    let file = open_without_blocking(OpenOptions::new().read(true)).open(&fifo)?;
    assert!(!file.metadata()?.is_file());
    Ok(())
}

#[test]
fn data_user_dir_on_each_system() {
    let data = |system: System, list: &[(&str, &str)], exe: Option<&Path>| {
        let lookup = variables(list);
        let env = Environment::new(&lookup, exe);
        user_dir(system, &env, UserDirectory::Data)
    };

    // Linux: $XDG_DATA_HOME/openpaintr, or ~/.local/share/openpaintr when unset/relative.
    let linux_exe = Path::new("/opt/bin");
    assert_eq!(
        data(
            System::Linux,
            &[("XDG_DATA_HOME", "/xdg/data"), ("HOME", "/home/u")],
            Some(linux_exe),
        )
        .unwrap(),
        PathBuf::from("/xdg/data/openpaintr")
    );
    assert_eq!(
        data(System::Linux, &[("HOME", "/home/u")], Some(linux_exe)).unwrap(),
        PathBuf::from("/home/u/.local/share/openpaintr")
    );
    assert_eq!(
        data(
            System::Linux,
            &[("XDG_DATA_HOME", "data"), ("HOME", "/home/u")],
            Some(linux_exe),
        )
        .unwrap(),
        PathBuf::from("/home/u/.local/share/openpaintr")
    );
    assert_eq!(
        data(System::Linux, &[], Some(linux_exe)).unwrap(),
        linux_exe
    );
    assert_eq!(
        data(System::Linux, &[], None).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );

    // Windows: %LOCALAPPDATA%\OpenPaintR, or %USERPROFILE%\AppData\Local\OpenPaintR.
    let win_exe = Path::new(r"C:\Program Files\OpenPaintR");
    assert_eq!(
        data(
            System::Windows,
            &[
                ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
                ("USERPROFILE", r"C:\Users\u"),
                ("APPDATA", r"C:\Users\u\AppData\Roaming"),
            ],
            Some(win_exe),
        )
        .unwrap(),
        Path::new(r"C:\Users\u\AppData\Local").join("OpenPaintR")
    );
    assert_eq!(
        data(
            System::Windows,
            &[("USERPROFILE", r"\\server\u")],
            Some(win_exe),
        )
        .unwrap(),
        Path::new(r"\\server\u")
            .join("AppData")
            .join("Local")
            .join("OpenPaintR")
    );
    assert_eq!(
        data(
            System::Windows,
            &[("LOCALAPPDATA", "relative")],
            Some(win_exe),
        )
        .unwrap(),
        win_exe
    );
    assert_eq!(
        data(System::Windows, &[], None).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );

    // macOS: ~/Library/Application Support/OpenPaintR.
    let mac_exe = Path::new("/Applications/OpenPaintR.app/Contents/MacOS");
    assert_eq!(
        data(System::MacOs, &[("HOME", "/Users/u")], Some(mac_exe)).unwrap(),
        PathBuf::from("/Users/u/Library/Application Support/OpenPaintR")
    );
    assert_eq!(data(System::MacOs, &[], Some(mac_exe)).unwrap(), mac_exe);
    assert_eq!(
        data(System::MacOs, &[], None).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn data_dir_override_wins_for_user_data() -> io::Result<()> {
    for (system, list, expected) in [
        (
            System::Linux,
            &[
                (DATA_DIR_VARIABLE, "/custom"),
                ("XDG_DATA_HOME", "/xdg/data"),
                ("HOME", "/home/u"),
            ][..],
            PathBuf::from("/custom"),
        ),
        (
            System::Windows,
            &[
                (DATA_DIR_VARIABLE, r"C:\custom"),
                ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
            ][..],
            PathBuf::from(r"C:\custom"),
        ),
        (
            System::MacOs,
            &[(DATA_DIR_VARIABLE, "/custom"), ("HOME", "/Users/u")][..],
            PathBuf::from("/custom"),
        ),
    ] {
        let lookup = variables(list);
        let env = Environment::new(&lookup, None);
        assert_eq!(
            user_dir(system, &env, UserDirectory::Data)?,
            expected,
            "{system:?}"
        );
    }

    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("app");
    fs::create_dir(&exe)?;
    fs::write(exe.join(PORTABLE_MARKER), "")?;
    let list = [
        ("HOME", "/home/u"),
        ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
        ("USERPROFILE", r"C:\Users\u"),
    ];
    let lookup = variables(&list);
    let env = Environment::new(&lookup, Some(&exe));
    let portable = exe.join(PORTABLE_DIRECTORY);
    for system in [System::Linux, System::Windows, System::MacOs] {
        assert_eq!(
            user_dir(system, &env, UserDirectory::Data)?,
            portable,
            "{system:?}"
        );
    }
    Ok(())
}

#[test]
fn system_plugin_dirs_on_each_system() {
    let plugins = |system: System, list: &[(&str, &str)], exe_dir: Option<&std::path::Path>| {
        let lookup = variables(list);
        let env = Environment::new(&lookup, exe_dir);
        system_plugin_dirs(system, &env)
    };

    // Linux: XDG_DATA_DIRS entries first, then /usr/share/openpaintr/plugins if absent.
    assert_eq!(
        plugins(
            System::Linux,
            &[
                ("XDG_DATA_DIRS", "/opt/share:/srv/share"),
                (DATA_DIR_VARIABLE, "/custom"),
            ],
            None,
        ),
        [
            PathBuf::from("/opt/share/openpaintr/plugins"),
            PathBuf::from("/srv/share/openpaintr/plugins"),
            PathBuf::from("/usr/share/openpaintr/plugins"),
        ]
    );
    assert_eq!(
        plugins(System::Linux, &[], None),
        [
            PathBuf::from("/usr/local/share/openpaintr/plugins"),
            PathBuf::from("/usr/share/openpaintr/plugins"),
        ]
    );
    assert_eq!(
        plugins(
            System::Linux,
            &[("XDG_DATA_DIRS", "/opt/share:/usr/share")],
            None
        ),
        [
            PathBuf::from("/opt/share/openpaintr/plugins"),
            PathBuf::from("/usr/share/openpaintr/plugins"),
        ]
    );
    assert_eq!(
        plugins(
            System::Linux,
            &[("XDG_DATA_DIRS", "/usr/share:/opt/share")],
            None
        ),
        [
            PathBuf::from("/usr/share/openpaintr/plugins"),
            PathBuf::from("/opt/share/openpaintr/plugins"),
        ]
    );
    assert_eq!(
        plugins(System::Linux, &[("XDG_DATA_DIRS", "rel:/opt/share")], None),
        [
            PathBuf::from("/opt/share/openpaintr/plugins"),
            PathBuf::from("/usr/share/openpaintr/plugins"),
        ]
    );
    assert_eq!(
        plugins(System::Linux, &[("XDG_DATA_DIRS", "relative")], None),
        [
            PathBuf::from("/usr/local/share/openpaintr/plugins"),
            PathBuf::from("/usr/share/openpaintr/plugins"),
        ]
    );

    // Windows reads shared plugins beside the executable, never from ProgramData.
    let exe_dir = PathBuf::from(r"D:\OpenPaintR");
    assert_eq!(
        plugins(
            System::Windows,
            &[
                ("ProgramData", r"D:\ProgramData"),
                (DATA_DIR_VARIABLE, r"C:\custom"),
            ],
            Some(&exe_dir),
        ),
        [exe_dir.join("plugins")]
    );
    assert_eq!(
        plugins(System::Windows, &[], Some(&exe_dir)),
        [exe_dir.join("plugins")]
    );
    assert_eq!(
        plugins(
            System::Windows,
            &[("ProgramData", "relative")],
            Some(&exe_dir)
        ),
        [exe_dir.join("plugins")]
    );
    assert!(plugins(System::Windows, &[], None).is_empty());

    // macOS: /Library/Application Support/OpenPaintR/Plugins.
    let mac_expected = [PathBuf::from(
        "/Library/Application Support/OpenPaintR/Plugins",
    )];
    assert_eq!(
        plugins(
            System::MacOs,
            &[("HOME", "/Users/u"), (DATA_DIR_VARIABLE, "/custom")],
            None,
        ),
        mac_expected
    );
    assert_eq!(plugins(System::MacOs, &[], None), mac_expected);
}

#[test]
fn earlier_builds_are_found_where_they_kept_their_files() {
    let legacy = |system, list: &[(&str, &str)], kind| {
        let lookup = variables(list);
        let env = Environment::new(&lookup, None);
        legacy_user_dirs(system, &env, kind)
            .iter()
            .map(|path| path.display().to_string().replace('\\', "/"))
            .collect::<Vec<_>>()
    };
    let windows = [
        ("APPDATA", r"C:\Users\a\AppData\Roaming"),
        ("LOCALAPPDATA", r"C:\Users\a\AppData\Local"),
    ];
    // The settings were already where they are: same folder, other case.
    assert!(legacy(System::Windows, &windows, UserDirectory::Config).is_empty());
    // The recent files moved from the roaming to the local folder.
    assert_eq!(
        legacy(System::Windows, &windows, UserDirectory::State),
        ["C:/Users/a/AppData/Roaming/openpaintr"]
    );
    // A variable that earlier builds honored comes first.
    let with_xdg = [
        ("XDG_CONFIG_HOME", r"D:\cfg"),
        ("APPDATA", r"C:\Users\a\AppData\Roaming"),
    ];
    assert_eq!(
        legacy(System::Windows, &with_xdg, UserDirectory::Config),
        ["D:/cfg/openpaintr"]
    );
    // Linux did not change, and macOS moved from the XDG directories.
    assert!(legacy(System::Linux, &[("HOME", "/home/a")], UserDirectory::Config).is_empty());
    assert_eq!(
        legacy(System::MacOs, &[("HOME", "/Users/a")], UserDirectory::State),
        ["/Users/a/.local/state/openpaintr"]
    );
    assert_eq!(
        legacy(
            System::MacOs,
            &[("HOME", "/Users/a")],
            UserDirectory::Config
        ),
        ["/Users/a/.config/openpaintr"]
    );
}

#[test]
fn resolve_locale_prefers_env_then_system_fallback() {
    fn lookup<'a>(entries: &'a [(&'a str, &'a str)]) -> impl FnMut(&str) -> Option<String> + 'a {
        move |name: &str| {
            entries
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    assert_eq!(
        resolve_locale(
            lookup(&[
                ("LC_ALL", "pt_BR.UTF-8"),
                ("LC_MESSAGES", "fr_FR.UTF-8"),
                ("LANG", "de_DE.UTF-8"),
            ]),
            || Some("ja-JP".to_owned()),
        ),
        Some("pt_BR.UTF-8".to_owned())
    );
    assert_eq!(
        resolve_locale(
            lookup(&[("LC_ALL", ""), ("LC_MESSAGES", "fr_FR.UTF-8")]),
            || Some("ja-JP".to_owned()),
        ),
        Some("fr_FR.UTF-8".to_owned())
    );
    assert_eq!(
        resolve_locale(lookup(&[("LANG", "es_ES.UTF-8")]), || Some(
            "ja-JP".to_owned()
        )),
        Some("es_ES.UTF-8".to_owned())
    );
    assert_eq!(
        resolve_locale(lookup(&[("LC_ALL", ""), ("LANG", "")]), || Some(
            "pt-BR".to_owned()
        )),
        Some("pt-BR".to_owned())
    );
    assert_eq!(resolve_locale(lookup(&[]), || Some(String::new())), None);
    assert_eq!(resolve_locale(lookup(&[]), || None), None);
}
