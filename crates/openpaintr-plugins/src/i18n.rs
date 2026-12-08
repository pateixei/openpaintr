//! Parsing and validation of package translations under `i18n/`.

use std::{collections::BTreeMap, io};

use crate::messages::translation_error;

pub const MAX_TRANSLATION_BYTES: usize = 256 * 1024;
const REQUIRED_ENGLISH_FILE: &str = "en-us.json";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageTranslations {
    pub catalogs: BTreeMap<String, BTreeMap<String, String>>,
}

pub fn parse_translations(files: &BTreeMap<String, Vec<u8>>) -> io::Result<PackageTranslations> {
    if !files.contains_key(REQUIRED_ENGLISH_FILE) {
        return Err(translation_error("missing i18n/en-us.json"));
    }

    let mut catalogs = BTreeMap::new();
    for (file_name, bytes) in files {
        let Some(language) = file_name.strip_suffix(".json") else {
            return Err(translation_error(format!(
                "invalid translation filename {file_name}"
            )));
        };
        if language.is_empty() || language.contains('/') {
            return Err(translation_error(format!(
                "invalid translation path {file_name}"
            )));
        }
        if bytes.len() > MAX_TRANSLATION_BYTES {
            return Err(translation_error(format!(
                "i18n/{file_name} exceeds {MAX_TRANSLATION_BYTES} bytes"
            )));
        }
        let catalog: BTreeMap<String, String> = serde_json::from_slice(bytes)
            .map_err(|err| translation_error(format!("i18n/{file_name}: {err}")))?;
        catalogs.insert(language.to_owned(), catalog);
    }

    Ok(PackageTranslations { catalogs })
}
