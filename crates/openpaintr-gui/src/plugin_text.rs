//! Text of plugin entries. A package's labels, categories, and parameter
//! controls are translation keys in its own catalogs, so they resolve there
//! before the bundled ones; native entries keep using the bundled catalogs.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use openpaintr_engine::operations::{NATIVE_PREFIX, OperationDescriptor};

use super::i18n;

/// The catalogs of one package: a catalog per language code, such as `en-us`.
pub type Catalogs = BTreeMap<String, BTreeMap<String, String>>;

/// The language a package's text falls back to.
const FALLBACK_CODE: &str = "en-us";

/// The nine Paint.NET 5.2 effect categories, in the order of its menu.
pub const PAINT_NET_CATEGORIES: [&str; 9] = [
    "artistic", "blurs", "color", "distort", "noise", "object", "photo", "render", "stylize",
];

thread_local! {
    static ACTIVE_PACKAGE: RefCell<Option<Arc<Catalogs>>> = const { RefCell::new(None) };
}

/// The catalogs of every loaded package, by package id.
#[derive(Clone, Default)]
pub struct PluginTexts {
    packages: BTreeMap<String, Arc<Catalogs>>,
}

impl PluginTexts {
    #[cfg(any(test, feature = "plugins"))]
    pub fn insert(&mut self, package_id: String, catalogs: Catalogs) {
        self.packages.insert(package_id, Arc::new(catalogs));
    }

    /// The catalogs of the package that owns the entry `operation_id`, or
    /// `None` for native entries and unknown packages.
    pub fn package_for(&self, operation_id: &str) -> Option<Arc<Catalogs>> {
        if operation_id.starts_with(NATIVE_PREFIX) {
            return None;
        }
        let (package, _) = operation_id.split_once('/')?;
        self.packages.get(package).cloned()
    }

    /// The display-shaped label of `key` for the entry `operation_id`. The
    /// package's own catalogs come first; a key they lack, such as a Paint.NET
    /// category name, falls back to the bundled catalogs before showing the raw
    /// key.
    pub fn text(&self, operation_id: &str, key: &str) -> String {
        match self.package_for(operation_id) {
            Some(catalogs) => lookup(&catalogs, key).map_or_else(
                || i18n::text(key).to_owned(),
                |value| i18n::display(value).into_owned(),
            ),
            None => i18n::text(key).to_owned(),
        }
    }

    /// Like [`Self::text`], for the logical labels that Repeat names.
    pub fn logical(&self, operation_id: &str, key: &str) -> String {
        match self.package_for(operation_id) {
            Some(catalogs) => lookup(&catalogs, key)
                .map_or_else(|| i18n::logical_text(key).to_owned(), str::to_owned),
            None => i18n::logical_text(key).to_owned(),
        }
    }
}

/// Runs `render` with `package` as the source of entry labels for
/// [`entry_text`]. Scoped like the active locale, so nothing leaks past it.
pub fn with_package<R>(package: Option<Arc<Catalogs>>, render: impl FnOnce() -> R) -> R {
    struct Restore(Option<Arc<Catalogs>>);

    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE_PACKAGE.with(|active| *active.borrow_mut() = self.0.take());
        }
    }

    let previous = ACTIVE_PACKAGE.with(|active| active.replace(package));
    let _restore = Restore(previous);
    render()
}

/// The display-shaped label of `key` in the package active in [`with_package`],
/// or the bundled text when none is active.
pub fn entry_text(key: &str) -> String {
    ACTIVE_PACKAGE.with(|active| match active.borrow().as_ref() {
        Some(catalogs) => lookup(catalogs, key).map_or_else(
            || i18n::text(key).to_owned(),
            |value| i18n::display(value).into_owned(),
        ),
        None => i18n::text(key).to_owned(),
    })
}

/// Like [`entry_text`], returning logical text suitable for formatting before a
/// single [`i18n::display`] pass.
pub fn entry_logical(key: &str) -> String {
    ACTIVE_PACKAGE.with(|active| match active.borrow().as_ref() {
        Some(catalogs) => {
            lookup(catalogs, key).map_or_else(|| i18n::logical_text(key).to_owned(), str::to_owned)
        }
        None => i18n::logical_text(key).to_owned(),
    })
}

fn non_empty<'a>(catalog: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    catalog
        .get(key)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
}

fn lookup<'a>(catalogs: &'a Catalogs, key: &str) -> Option<&'a str> {
    let code = i18n::active_code();
    if let Some(value) = catalogs.get(code).and_then(|c| non_empty(c, key)) {
        return Some(value);
    }
    let language = code.split('-').next().unwrap_or("");
    if !language.is_empty() {
        if let Some(value) = catalogs.get(language).and_then(|c| non_empty(c, key)) {
            return Some(value);
        }
        if let Some(value) = catalogs
            .iter()
            .filter(|(tag, _)| tag.as_str() != code && tag.split('-').next() == Some(language))
            .find_map(|(_, catalog)| non_empty(catalog, key))
        {
            return Some(value);
        }
    }
    catalogs
        .get(FALLBACK_CODE)
        .and_then(|catalog| non_empty(catalog, key))
}

/// Appends the ellipsis that marks a dialog, unless the label has one already.
pub fn with_ellipsis(label: &str) -> String {
    if label.ends_with('…') || label.ends_with("...") {
        label.to_owned()
    } else {
        format!("{label}…")
    }
}

/// The translation key of a submenu. The nine Paint.NET categories use
/// `category-<name>`; any other category is a key in its package's catalog.
pub fn category_key(category: &str) -> String {
    if PAINT_NET_CATEGORIES.contains(&category) {
        format!("category-{category}")
    } else {
        category.to_owned()
    }
}

/// Where a submenu goes in the menu: the Paint.NET categories first, in their
/// order; then the others, sorted by their translated name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CategoryRank {
    Paint(usize),
    Other(String),
}

pub fn category_rank(category: &str, translated: &str) -> CategoryRank {
    match PAINT_NET_CATEGORIES
        .iter()
        .position(|known| *known == category)
    {
        Some(index) => CategoryRank::Paint(index),
        None => CategoryRank::Other(translated.to_lowercase()),
    }
}

/// Distinct submenu keys of `descriptors`, in first-seen order.
pub fn distinct_categories<'a>(
    descriptors: impl Iterator<Item = &'a OperationDescriptor>,
) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for descriptor in descriptors {
        if let Some(category) = &descriptor.category_key
            && seen.insert(category.to_string())
        {
            order.push(category.to_string());
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogs(entries: &[(&str, &str, &str)]) -> Catalogs {
        let mut catalogs = Catalogs::new();
        for (code, key, text) in entries {
            catalogs
                .entry((*code).to_owned())
                .or_default()
                .insert((*key).to_owned(), (*text).to_owned());
        }
        catalogs
    }

    #[test]
    fn ellipsis_is_added_once() {
        assert_eq!(with_ellipsis("Blur"), "Blur…");
        assert_eq!(with_ellipsis("Blur…"), "Blur…");
        assert_eq!(with_ellipsis("Blur..."), "Blur...");
    }

    #[test]
    fn paint_net_categories_come_first_in_order() {
        let mut ranks = vec![
            category_rank("zz-custom", "Alpha"),
            category_rank("stylize", "Stylize"),
            category_rank("artistic", "Artistic"),
            category_rank("aa-other", "Beta"),
        ];
        ranks.sort();
        assert_eq!(
            ranks,
            vec![
                CategoryRank::Paint(0),
                CategoryRank::Paint(8),
                CategoryRank::Other("alpha".to_owned()),
                CategoryRank::Other("beta".to_owned()),
            ]
        );
    }

    #[test]
    fn package_text_falls_back_to_english_then_the_key() {
        let mut texts = PluginTexts::default();
        texts.insert(
            "org.example.pkg".to_owned(),
            catalogs(&[
                ("en-us", "label", "Inverted"),
                ("en-us", "only-english", "English only"),
            ]),
        );
        let id = "org.example.pkg/invert";
        assert!(texts.package_for(id).is_some());
        assert_eq!(texts.text(id, "label"), "Inverted");
        assert_eq!(texts.text(id, "only-english"), "English only");
        assert_eq!(texts.text(id, "missing-key"), "missing-key");
        assert!(texts.package_for("openpaintr.native").is_none());
    }

    #[test]
    fn paint_net_category_falls_back_to_bundled_text() {
        let mut texts = PluginTexts::default();
        texts.insert(
            "org.example.pkg".to_owned(),
            catalogs(&[("en-us", "label", "Inverted")]),
        );
        let id = "org.example.pkg/invert";
        let bundled = i18n::text("category-blurs").to_owned();
        assert_ne!(bundled, "category-blurs");
        assert_eq!(texts.text(id, "category-blurs"), bundled);
        assert_eq!(
            texts.logical(id, "category-blurs"),
            i18n::logical_text("category-blurs")
        );
    }

    #[test]
    fn scoped_package_is_only_active_inside_its_scope() {
        let package = Arc::new(catalogs(&[("en-us", "label", "Scoped")]));
        let inside = with_package(Some(package), || entry_text("label"));
        assert_eq!(inside, "Scoped");
        assert_ne!(entry_text("label"), "Scoped");
    }

    #[test]
    fn arabic_plugin_text_is_shaped_and_empty_or_prefix_fallbacks_work() {
        let arabic = i18n::Locale::all()
            .find(|locale| locale.with(|| i18n::active_code() == "ar-sa"))
            .expect("ar-sa locale");
        let french = i18n::Locale::all()
            .find(|locale| locale.with(|| i18n::active_code() == "fr-fr"))
            .expect("fr-fr locale");
        let mut texts = PluginTexts::default();
        let pkg = catalogs(&[
            ("en-us", "menu.blur", "Gaussian Blur"),
            ("en-us", "param.empty", "Fallback Value"),
            ("ar-sa", "menu.blur", "التمويه الغاوسي"),
            ("ar-sa", "param.empty", "   "),
            ("fr", "menu.blur", "Flou gaussien"),
        ]);
        texts.insert("org.example.pkg".to_owned(), pkg.clone());
        let id = "org.example.pkg/blur";

        arabic.with(|| {
            let expected_visual = i18n::display("التمويه الغاوسي").into_owned();
            assert_ne!(expected_visual, "التمويه الغاوسي");
            assert_eq!(texts.text(id, "menu.blur"), expected_visual);
            assert_eq!(texts.logical(id, "menu.blur"), "التمويه الغاوسي");
            assert_eq!(texts.text(id, "param.empty"), "Fallback Value");
            with_package(Some(Arc::new(pkg.clone())), || {
                assert_eq!(entry_text("menu.blur"), expected_visual);
                assert_eq!(entry_logical("menu.blur"), "التمويه الغاوسي");
            });
        });

        french.with(|| {
            assert_eq!(texts.text(id, "menu.blur"), "Flou gaussien");
        });
    }
}
