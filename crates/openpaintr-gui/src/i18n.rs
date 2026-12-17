use super::scripts;
pub use super::scripts::display;
use openpaintr_core::BlendMode;
use std::{
    borrow::Cow,
    cell::Cell,
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use eframe::egui::FontDefinitions;

const ENGLISH: &str = "en-us";
const BUILTIN: [(&str, &str); 10] = [
    (ENGLISH, include_str!("../../../translations/en-us.json")),
    ("fr-fr", include_str!("../../../translations/fr-fr.json")),
    ("es-es", include_str!("../../../translations/es-es.json")),
    ("de-de", include_str!("../../../translations/de-de.json")),
    ("pt-br", include_str!("../../../translations/pt-br.json")),
    ("it-it", include_str!("../../../translations/it-it.json")),
    ("ru-ru", include_str!("../../../translations/ru-ru.json")),
    ("ar-sa", include_str!("../../../translations/ar-sa.json")),
    ("zh-cn", include_str!("../../../translations/zh-cn.json")),
    ("ja-jp", include_str!("../../../translations/ja-jp.json")),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Locale(&'static str);

type Catalog = BTreeMap<String, String>;

struct Catalogs(BTreeMap<String, Catalog>);

static CATALOGS: LazyLock<Catalogs> = LazyLock::new(|| {
    let mut catalogs = Catalogs::bundled();
    let directories = openpaintr_platform::with_process(|env| {
        openpaintr_platform::translation_dirs(openpaintr_platform::System::CURRENT, env)
    });
    for directory in directories {
        catalogs.scan(&directory);
    }
    catalogs
});

/// Largest translation file that is loaded.
const CATALOG_LIMIT: u64 = super::storage::JSON_LIMIT;

static VISUAL_LABELS: LazyLock<BTreeMap<&'static str, String>> = LazyLock::new(|| {
    CATALOGS
        .0
        .values()
        .flat_map(Catalog::values)
        .filter_map(|value| match display(value) {
            Cow::Owned(visual) => Some((value.as_str(), visual)),
            Cow::Borrowed(_) => None,
        })
        .collect()
});

thread_local! {
    static ACTIVE_LOCALE: Cell<Locale> = const { Cell::new(Locale(ENGLISH)) };
}

impl Catalogs {
    fn bundled() -> Self {
        Self(
            BUILTIN
                .into_iter()
                .map(|(code, data)| {
                    (
                        code.to_owned(),
                        serde_json::from_str(data).expect("valid bundled catalog"),
                    )
                })
                .collect(),
        )
    }

    fn scan(&mut self, directory: &Path) {
        let Ok(files) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in files.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(code) = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|code| valid_code(code))
            else {
                continue;
            };
            let Ok(data) = openpaintr_engine::files::read_capped(&path, CATALOG_LIMIT) else {
                continue;
            };
            let Ok(mut catalog) = serde_json::from_slice::<Catalog>(&data) else {
                continue;
            };
            catalog.retain(|key, value| {
                !value.trim().is_empty()
                    && self.0[ENGLISH]
                        .get(key)
                        .is_some_and(|base| placeholders(value) == placeholders(base))
            });
            if !catalog.is_empty() {
                self.0.entry(code.to_owned()).or_default().extend(catalog);
            }
        }
    }

    fn code(&self, code: &str) -> Option<&str> {
        self.0.get_key_value(code).map(|(code, _)| code.as_str())
    }

    fn system_code(&self, name: &str) -> &str {
        let tag = name
            .split(['.', '@'])
            .next()
            .unwrap_or("")
            .replace('_', "-")
            .to_ascii_lowercase();
        if let Some(code) = self.code(&tag) {
            return code;
        }
        let language = tag.split('-').next().unwrap_or("");
        self.code(language)
            .or_else(|| {
                BUILTIN
                    .iter()
                    .find(|(code, _)| code.split('-').next() == Some(language))
                    .map(|(code, _)| *code)
            })
            .or_else(|| {
                self.0
                    .keys()
                    .find(|code| code.split('-').next() == Some(language))
                    .map(String::as_str)
            })
            .unwrap_or(ENGLISH)
    }

    fn lookup<'a>(&'a self, locale: &str, key: &'a str) -> &'a str {
        self.0
            .get(locale)
            .and_then(|catalog| catalog.get(key))
            .or_else(|| self.0[ENGLISH].get(key))
            .map_or(key, String::as_str)
    }
}

fn valid_code(code: &str) -> bool {
    let mut parts = code.split('-');
    parts.next().is_some_and(|language| {
        (2..=3).contains(&language.len()) && language.bytes().all(|byte| byte.is_ascii_lowercase())
    }) && parts.all(|part| {
        (2..=8).contains(&part.len())
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

fn placeholders(message: &str) -> Vec<usize> {
    let mut slots: Vec<_> = message
        .split('{')
        .skip(1)
        .map(|part| {
            part.split_once('}')
                .and_then(|(slot, _)| slot.parse().ok())
                .unwrap_or(usize::MAX)
        })
        .collect();
    slots.sort_unstable();
    slots
}

impl Default for Locale {
    fn default() -> Self {
        Self(ENGLISH)
    }
}

impl Locale {
    pub fn all() -> impl Iterator<Item = Self> {
        CATALOGS.0.keys().map(|code| Self(code))
    }

    pub fn name(self) -> &'static str {
        let name = CATALOGS.0[self.0]
            .get("language-name")
            .map_or(self.0, String::as_str);
        visual_label(name)
    }

    pub fn prefers_simplified_chinese(self) -> bool {
        self.0 == "zh" || self.0.starts_with("zh-hans") || self.0 == "zh-cn"
    }

    pub fn load() -> Self {
        if let Ok(path) = Self::settings_path()
            && let Ok(code) = Self::load_at(&path)
            && let Some(code) = CATALOGS.code(&code)
        {
            return Self(code);
        }
        openpaintr_platform::system_locale()
            .map_or_else(Self::default, |name| Self(CATALOGS.system_code(&name)))
    }

    fn settings_path() -> io::Result<PathBuf> {
        super::storage::migrated_config_file("language.json")
    }

    pub fn save(self) -> io::Result<()> {
        // Tests change the language without touching the person's choice.
        if cfg!(test) {
            return Ok(());
        }
        self.save_at(&Self::settings_path()?)
    }

    fn load_at(path: &Path) -> io::Result<String> {
        super::storage::read_json(path)
    }

    fn save_at(self, path: &Path) -> io::Result<()> {
        super::storage::write_json_atomic(path, &self.0, super::storage::JsonWrite::COMPACT)
    }

    // Render helpers use the active frame's locale, not a shared app preference.
    pub fn with<R>(self, render: impl FnOnce() -> R) -> R {
        struct Restore(Locale);

        impl Drop for Restore {
            fn drop(&mut self) {
                ACTIVE_LOCALE.set(self.0);
            }
        }

        let _restore = Restore(ACTIVE_LOCALE.replace(self));
        render()
    }
}

pub fn text(key: &str) -> &str {
    visual_label(logical_text(key))
}

/// The code of the language being drawn, such as `en-us`.
pub fn active_code() -> &'static str {
    ACTIVE_LOCALE.get().0
}

pub fn logical_text(key: &str) -> &str {
    CATALOGS.lookup(ACTIVE_LOCALE.get().0, key)
}

fn visual_label(label: &str) -> &str {
    VISUAL_LABELS.get(label).map_or(label, String::as_str)
}

pub fn format(key: &str, args: &[&dyn std::fmt::Display]) -> String {
    display(&format_logical(key, args)).into_owned()
}

pub fn format_logical(key: &str, args: &[&dyn std::fmt::Display]) -> String {
    let template = logical_text(key);
    let mut rendered = String::with_capacity(template.len());
    let mut remaining = template;
    while let Some((prefix, rest)) = remaining.split_once('{') {
        rendered.push_str(prefix);
        if let Some((slot, tail)) = rest.split_once('}')
            && let Ok(index) = slot.parse::<usize>()
            && let Some(value) = args.get(index)
        {
            use std::fmt::Write as _;
            let _ = write!(rendered, "{value}");
            remaining = tail;
        } else {
            rendered.push('{');
            remaining = rest;
        }
    }
    rendered.push_str(remaining);
    rendered
}

pub fn fonts(locale: Locale) -> FontDefinitions {
    scripts::fonts(locale.prefers_simplified_chinese())
}

pub fn blend_name(mode: BlendMode) -> &'static str {
    visual_label(blend_name_logical(mode))
}

pub fn blend_name_logical(mode: BlendMode) -> &'static str {
    logical_text(mode.translation_key())
}

#[cfg(test)]
fn format_diagnostic_text(template: &str, args: &[(&'static str, String)]) -> String {
    let logical = openpaintr_core::Diagnostic::format_template(template, args);
    display(&logical).into_owned()
}

pub fn logical_error_message(error: &io::Error) -> String {
    error
        .get_ref()
        .and_then(|source| source.downcast_ref::<openpaintr_core::Diagnostic>())
        .map_or_else(
            || error.to_string(),
            |diagnostic| {
                let template = logical_text(diagnostic.key());
                let args = diagnostic.args();
                if args.is_empty() {
                    template.to_owned()
                } else {
                    openpaintr_core::Diagnostic::format_template(template, args)
                }
            },
        )
}

pub fn error_message(error: &io::Error) -> String {
    display(&logical_error_message(error)).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn describe_placeholders(message: &str) -> String {
        let slots: Vec<_> = placeholders(message)
            .into_iter()
            .map(|slot| match slot {
                usize::MAX => "{invalid}".to_owned(),
                slot => format!("{{{slot}}}"),
            })
            .collect();
        format!("[{}]", slots.join(", "))
    }

    #[test]
    fn bundled_catalogs_have_all_keys_and_matching_parameters() {
        let catalogs: BTreeMap<&str, Catalog> = BUILTIN
            .into_iter()
            .map(|(code, data)| {
                let catalog = serde_json::from_str(data)
                    .unwrap_or_else(|error| panic!("{code}.json: invalid catalog: {error}"));
                (code, catalog)
            })
            .collect();
        assert_eq!(catalogs.len(), BUILTIN.len(), "repeated catalog code");
        let english = &catalogs[ENGLISH];
        assert!(!english.is_empty(), "{ENGLISH}.json: no keys");

        let mut problems = Vec::new();
        for (code, catalog) in &catalogs {
            let mut report = |key: &str, problem: String| {
                problems.push(format!("{code}.json: key \"{key}\": {problem}"));
            };
            for key in english.keys().filter(|key| !catalog.contains_key(*key)) {
                report(key, "missing".to_owned());
            }
            for (key, message) in catalog {
                let Some(base) = english.get(key) else {
                    report(key, format!("not in {ENGLISH}.json"));
                    continue;
                };
                if message.trim().is_empty() {
                    report(key, "empty value".to_owned());
                    continue;
                }
                let slots = placeholders(message);
                if slots != placeholders(base) || slots.contains(&usize::MAX) {
                    report(
                        key,
                        format!(
                            "placeholders {} do not match {} in {ENGLISH}.json",
                            describe_placeholders(message),
                            describe_placeholders(base),
                        ),
                    );
                }
            }
        }
        assert!(
            problems.is_empty(),
            "translation catalog problems:\n{}",
            problems.join("\n")
        );
    }

    #[test]
    fn bundled_fonts_cover_the_four_additional_scripts() {
        use eframe::egui::{Context, FontFamily, FontId, RawInput};

        let context = Context::default();
        for code in ["ru-ru", "ar-sa", "zh-cn", "ja-jp"] {
            let locale = Locale(code);
            context.set_fonts(fonts(locale));
            let _ = context.run(RawInput::default(), |context| {
                context.fonts_mut(|fonts| {
                    let font = FontId::new(13.0, FontFamily::Proportional);
                    for (key, message) in &CATALOGS.0[code] {
                        let message = display(message);
                        for character in message.chars().filter(|c| !c.is_control()) {
                            assert!(
                                fonts.has_glyph(&font, character),
                                "{code} {key}: missing glyph U+{:04X}",
                                character as u32,
                            );
                        }
                    }
                });
            });
        }
    }

    #[test]
    fn arabic_shaping_preserves_shortcuts_and_line_breaks() {
        let logical = "حفظ (Ctrl+Shift+B)\nالمستند";
        let visual = display(logical);
        assert_ne!(visual, logical);
        assert!(visual.contains("(Ctrl+Shift+B)"));
        assert_eq!(visual.lines().count(), 2);
        assert!(visual.chars().any(|c| matches!(c, '\u{FE70}'..='\u{FEFF}')));
        Locale("ar-sa").with(|| {
            let title = format_logical("layer-number", &[&3]);
            assert_eq!(title, "طبقة 3");
            assert_ne!(display(&title), title);
        });
    }

    #[test]
    fn discovers_new_catalogs_and_falls_back_per_message() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        std::fs::write(
            temp.path().join("nl-nl.json"),
            r#"{"language-name":"Nederlands","file":"Nederlandse bestanden","save-changes":"Wrong placeholder {1}"}"#,
        )?;
        std::fs::write(
            temp.path().join("invalid_name.json"),
            r#"{"file":"Ignored"}"#,
        )?;
        std::fs::write(temp.path().join("tr-tr.json"), b"invalid JSON")?;
        std::fs::write(
            temp.path().join("fr-fr.json"),
            r#"{"file":"Fichier personnalisé"}"#,
        )?;
        let mut catalogs = Catalogs::bundled();
        catalogs.scan(temp.path());
        assert_eq!(catalogs.system_code("nl_NL.UTF-8"), "nl-nl");
        assert_eq!(catalogs.system_code("pt_BR.UTF-8"), "pt-br");
        assert_eq!(catalogs.system_code("es_MX"), "es-es");
        assert_eq!(catalogs.system_code("C"), ENGLISH);
        assert_eq!(catalogs.lookup("nl-nl", "file"), "Nederlandse bestanden");
        assert_eq!(
            catalogs.lookup("nl-nl", "new"),
            catalogs.lookup(ENGLISH, "new")
        );
        assert_eq!(
            catalogs.lookup("nl-nl", "save-changes"),
            catalogs.lookup(ENGLISH, "save-changes")
        );
        assert_eq!(catalogs.lookup("fr-fr", "file"), "Fichier personnalisé");
        assert_eq!(catalogs.lookup("fr-fr", "new"), "Nouveau");
        assert!(catalogs.code("tr-tr").is_none());
        assert!(catalogs.code("invalid_name").is_none());
        Ok(())
    }

    #[test]
    fn later_search_directories_override_earlier_ones() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        // In the order that the platform layer gives them.
        let directories = ["low", "high", "beside", "user"].map(|name| temp.path().join(name));
        // Each directory defines its own key and every key of the ones before it.
        let keys = ["file", "new", "open", "save"];
        for (rank, directory) in directories.iter().enumerate() {
            std::fs::create_dir_all(directory)?;
            let entries: Vec<_> = keys[rank..]
                .iter()
                .map(|key| format!(r#""{key}":"rank {rank}""#))
                .collect();
            std::fs::write(
                directory.join("pt-br.json"),
                format!("{{{}}}", entries.join(",")),
            )?;
        }
        let mut catalogs = Catalogs::bundled();
        for directory in &directories {
            catalogs.scan(directory);
        }
        for (rank, key) in keys.iter().enumerate() {
            assert_eq!(catalogs.lookup("pt-br", key), format!("rank {rank}"));
        }
        Ok(())
    }

    #[test]
    fn skips_oversized_and_non_regular_catalogs_without_blocking() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let catalog = r#"{"file":"Loaded"}"#;
        let padded = |size: u64| {
            let padding = " ".repeat(size as usize - catalog.len());
            format!("{catalog}{padding}")
        };
        std::fs::write(temp.path().join("aa-aa.json"), padded(CATALOG_LIMIT))?;
        std::fs::write(temp.path().join("bb-bb.json"), padded(CATALOG_LIMIT + 1))?;
        std::fs::create_dir(temp.path().join("cc-cc.json"))?;
        // Where the system has FIFOs, one is skipped too.
        openpaintr_platform::testing::make_fifo(&temp.path().join("xx-xx.json"))?;

        let mut catalogs = Catalogs::bundled();
        catalogs.scan(temp.path());
        assert_eq!(catalogs.lookup("aa-aa", "file"), "Loaded");
        for code in ["bb-bb", "cc-cc", "xx-xx"] {
            assert!(catalogs.code(code).is_none(), "{code}");
        }
        Ok(())
    }

    #[test]
    fn saves_and_replaces_a_locale_preference() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let preference = temp.path().join("openpaintr").join("language.json");
        assert!(Locale::load_at(&preference).is_err());
        for (code, _) in BUILTIN {
            Locale(code).save_at(&preference)?;
            assert_eq!(Locale::load_at(&preference)?, code);
        }
        std::fs::write(&preference, b"invalid JSON")?;
        assert!(Locale::load_at(&preference).is_err());
        Ok(())
    }

    #[test]
    fn diagnostic_substitution_replaces_one_and_two_args() {
        let one = format_diagnostic_text(
            "Plugin {package} failed.",
            &[("package", "org.example.blur".to_owned())],
        );
        assert_eq!(one, "Plugin org.example.blur failed.");

        let two = format_diagnostic_text(
            "{reason} in {package}.",
            &[
                ("package", "org.example.blur".to_owned()),
                ("reason", "Invalid header".to_owned()),
            ],
        );
        assert_eq!(two, "Invalid header in org.example.blur.");
    }

    #[test]
    fn diagnostic_substitution_leaves_unknown_placeholder_as_written() {
        let rendered = format_diagnostic_text(
            "Plugin {package} failed: {unknown}.",
            &[("package", "org.example.blur".to_owned())],
        );
        assert_eq!(rendered, "Plugin org.example.blur failed: {unknown}.");
    }

    #[test]
    fn error_message_without_args_is_unchanged() {
        let message = openpaintr_core::Message {
            key: "error.empty-canvas",
            text: "The canvas is empty.",
        };
        let err = openpaintr_core::Diagnostic::io(io::ErrorKind::InvalidData, message);
        let err_with_args = openpaintr_core::Diagnostic::io_with_args(
            io::ErrorKind::InvalidData,
            message,
            vec![("package", "org.example.blur".to_owned())],
        );
        for code in [ENGLISH, "fr-fr"] {
            Locale(code).with(|| {
                let expected = text("error.empty-canvas").to_owned();
                assert_eq!(error_message(&err), expected);
                assert_eq!(error_message(&err_with_args), expected);
            });
        }
    }

    #[test]
    fn audited_catalog_translations_and_rtl_labels_are_consistent() {
        let catalogs = Catalogs::bundled();
        // pt-br translates blend modes and feather-field and uses uppercase XOR.
        assert_eq!(catalogs.lookup("pt-br", "blend.xor"), "XOR");
        assert_ne!(catalogs.lookup("pt-br", "blend.multiply"), "Multiply");
        assert_ne!(catalogs.lookup("pt-br", "feather-field"), "Feather:");
        // ar-sa disambiguates antialiasing vs feather, restores ellipsis, and avoids leading LTR "RGB".
        assert_ne!(
            catalogs.lookup("ar-sa", "antialiasing"),
            catalogs
                .lookup("ar-sa", "feather-field")
                .trim_end_matches(':')
        );
        assert!(catalogs.lookup("ar-sa", "placeholder-text").ends_with('…'));
        assert!(
            !catalogs.lookup("ar-sa", "png-rgb-black").starts_with("RGB"),
            "Arabic RGB label must not start with strong LTR"
        );
        assert!(
            !catalogs.lookup("ar-sa", "png-rgb-white").starts_with("RGB"),
            "Arabic RGB label must not start with strong LTR"
        );
        // ja-jp field label ends with a colon.
        assert!(catalogs.lookup("ja-jp", "transform-field").ends_with(':'));
    }
}
