//! Parsing and validation of `ui.json` into engine [`UiSchema`]s.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use openpaintr_engine::operations::{ControlKind, ControlSpec, DialogKind, UiNode, UiSchema};
use serde::Deserialize;

use crate::{
    manifest::{Manifest, is_valid_entry_key, is_valid_label_key, is_valid_snake_ident},
    messages::interface_error,
};

const MAX_ENTRIES: usize = 64;
const MAX_PARAMETERS: usize = 64;
const MAX_CHOICE_OPTIONS: usize = 256;

#[derive(Clone, Debug)]
pub struct EntryInterface {
    pub dialog: DialogKind,
    pub schema: UiSchema,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInterface {
    schema_version: u32,
    entries: Vec<RawUiEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawUiEntry {
    key: String,
    dialog: bool,
    parameters: Vec<RawParameter>,
}

#[derive(Deserialize)]
#[serde(tag = "control", rename_all = "snake_case", deny_unknown_fields)]
enum RawParameter {
    Float {
        key: String,
        label: String,
        min: f32,
        max: f32,
        default: f32,
    },
    Int {
        key: String,
        label: String,
        min: i32,
        max: i32,
        default: i32,
    },
    Checkbox {
        key: String,
        label: String,
        default: bool,
    },
    Choice {
        key: String,
        label: String,
        default: u32,
        options: Vec<String>,
    },
    Color {
        key: String,
        label: String,
        default: [u8; 4],
        allow_alpha: bool,
    },
    Seed {
        key: String,
        label: String,
        default: u64,
    },
    Angle {
        key: String,
        label: String,
        default: f32,
    },
    CenterOffset {
        key: String,
        label: String,
        default: [f32; 2],
    },
}

pub fn parse_interface(
    bytes: &[u8],
    manifest: &Manifest,
) -> io::Result<BTreeMap<String, EntryInterface>> {
    let raw: RawInterface =
        serde_json::from_slice(bytes).map_err(|err| interface_error(err.to_string()))?;

    if raw.schema_version != 1 {
        return Err(interface_error("unsupported schema_version"));
    }
    if raw.entries.is_empty() || raw.entries.len() > MAX_ENTRIES {
        return Err(interface_error("invalid entries count"));
    }

    let mut entries = BTreeMap::new();
    for entry in raw.entries {
        if !is_valid_entry_key(&entry.key) {
            return Err(interface_error(format!("invalid entry key {}", entry.key)));
        }
        if entry.parameters.len() > MAX_PARAMETERS {
            return Err(interface_error("too many parameters"));
        }
        let mut param_keys = BTreeSet::new();
        let mut nodes = Vec::with_capacity(entry.parameters.len());
        for param in entry.parameters {
            let spec = build_control(param)?;
            if !param_keys.insert(spec.key.to_string()) {
                return Err(interface_error(format!("duplicate parameter {}", spec.key)));
            }
            nodes.push(UiNode::Control(spec));
        }
        let schema = UiSchema { nodes };
        schema
            .check()
            .map_err(|err| interface_error(err.to_string()))?;
        let dialog = if entry.dialog {
            DialogKind::Schema
        } else {
            DialogKind::None
        };
        if entries
            .insert(entry.key.clone(), EntryInterface { dialog, schema })
            .is_some()
        {
            return Err(interface_error(format!("duplicate entry {}", entry.key)));
        }
    }

    let manifest_keys: BTreeSet<&str> = manifest
        .entries
        .iter()
        .map(|entry| entry.key.as_str())
        .collect();
    let ui_keys: BTreeSet<&str> = entries.keys().map(String::as_str).collect();
    if manifest_keys != ui_keys {
        return Err(interface_error(
            "manifest entries and interface entries do not match",
        ));
    }

    Ok(entries)
}

fn build_control(param: RawParameter) -> io::Result<ControlSpec> {
    let (key, label, kind) = match param {
        RawParameter::Float {
            key,
            label,
            min,
            max,
            default,
        } => {
            if !min.is_finite()
                || !max.is_finite()
                || !default.is_finite()
                || min > max
                || !(min..=max).contains(&default)
            {
                return Err(interface_error(format!("invalid float range for {key}")));
            }
            (
                key,
                label,
                ControlKind::Float {
                    min,
                    max,
                    default,
                    decimals: 2,
                },
            )
        }
        RawParameter::Int {
            key,
            label,
            min,
            max,
            default,
        } => {
            if min > max || !(min..=max).contains(&default) {
                return Err(interface_error(format!("invalid int range for {key}")));
            }
            (key, label, ControlKind::Int { min, max, default })
        }
        RawParameter::Checkbox {
            key,
            label,
            default,
        } => (key, label, ControlKind::Checkbox { default }),
        RawParameter::Choice {
            key,
            label,
            default,
            options,
        } => {
            if options.is_empty()
                || options.len() > MAX_CHOICE_OPTIONS
                || (default as usize) >= options.len()
            {
                return Err(interface_error(format!("invalid choice options for {key}")));
            }
            let mut seen = BTreeSet::new();
            let mut option_keys = Vec::with_capacity(options.len());
            for option in options {
                if !is_valid_label_key(&option) || !seen.insert(option.clone()) {
                    return Err(interface_error(format!("invalid choice option {option}")));
                }
                option_keys.push(option.into());
            }
            (
                key,
                label,
                ControlKind::Choice {
                    default,
                    option_keys,
                },
            )
        }
        RawParameter::Color {
            key,
            label,
            default,
            allow_alpha,
        } => (
            key,
            label,
            ControlKind::Color {
                default,
                alpha: allow_alpha,
            },
        ),
        RawParameter::Seed {
            key,
            label,
            default,
        } => (key, label, ControlKind::Seed { default }),
        RawParameter::Angle {
            key,
            label,
            default,
        } => {
            if !default.is_finite() || !(-180.0..=180.0).contains(&default) {
                return Err(interface_error(format!("invalid angle default for {key}")));
            }
            (
                key,
                label,
                ControlKind::Angle {
                    min: -180.0,
                    max: 180.0,
                    default,
                    decimals: 1,
                },
            )
        }
        RawParameter::CenterOffset {
            key,
            label,
            default,
        } => {
            if !default[0].is_finite()
                || !default[1].is_finite()
                || !(-1.0..=1.0).contains(&default[0])
                || !(-1.0..=1.0).contains(&default[1])
            {
                return Err(interface_error(format!(
                    "invalid center_offset default for {key}"
                )));
            }
            (
                key,
                label,
                ControlKind::CenterOffset {
                    min: (-1.0, -1.0),
                    max: (1.0, 1.0),
                    default: (default[0], default[1]),
                },
            )
        }
    };

    if !is_valid_snake_ident(&key, 64) {
        return Err(interface_error(format!("invalid parameter key {key}")));
    }
    if !is_valid_label_key(&label) {
        return Err(interface_error(format!("invalid parameter label {label}")));
    }

    Ok(ControlSpec {
        key: key.into(),
        label_key: label.into(),
        enabled_if: None,
        kind,
    })
}
