//! Small testing helpers shared by plugin unit tests.
//!
//! These helpers are intended for SDK and plugin test fixtures, not for
//! parsing untrusted input in production code.

use alloc::{borrow::ToOwned, string::String, vec::Vec};

/// Extracts the keys from the line-oriented JSON objects used by effect UI
/// and translation catalogs, returning them in sorted order.
///
/// A key is recognized when a trimmed line starts with `"` and contains the
/// exact delimiter `":` (a double quote followed by a colon). Other lines are
/// ignored. This deliberately small
/// parser preserves the behavior of the effect test fixtures; it is not a
/// general JSON parser.
pub fn json_object_keys(text: &str) -> Vec<String> {
    let mut keys: Vec<String> = text
        .lines()
        .filter_map(|line| {
            let after_quote = line.trim().strip_prefix('"')?;
            let (key, _) = after_quote.split_once("\":")?;
            Some(key.to_owned())
        })
        .collect();
    keys.sort();
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_sorts_catalog_keys() {
        let text = "{\n  \"zeta\": 1,\n\t\"alpha\": 2,\n  \"zeta\": 3\n}";
        let expected = ["alpha", "zeta", "zeta"].map(String::from).to_vec();
        assert_eq!(json_object_keys(text), expected);
    }

    #[test]
    fn ignores_lines_without_the_exact_key_delimiter() {
        let text = "\"ok\": 1\n\"missing-space\" : 2\nnot json\n\"also_ok\": false";
        let expected = ["also_ok", "ok"].map(String::from).to_vec();
        assert_eq!(json_object_keys(text), expected);
    }
}
