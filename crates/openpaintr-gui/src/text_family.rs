//! The family chosen in the Text tool, kept between runs by its name. A family
//! that is no longer installed stays chosen, so that it is used again when it
//! comes back.

use std::io;

use serde::{Deserialize, Serialize};

const FILE: &str = "text.json";

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    family: Option<String>,
}

/// The saved family, if there is one that can be read.
pub fn load() -> Option<String> {
    if cfg!(test) {
        return None;
    }
    let path = super::storage::config_file(FILE).ok()?;
    let saved: Saved = super::storage::read_json(&path).ok()?;
    saved.family.filter(|family| !family.is_empty())
}

/// Saves the family. A failure leaves the choice in effect for this run.
pub fn save(family: &str) -> io::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    super::storage::write_json_atomic(
        &super::storage::config_file(FILE)?,
        &Saved {
            family: Some(family.to_owned()),
        },
        super::storage::JsonWrite::PRETTY,
    )
}
