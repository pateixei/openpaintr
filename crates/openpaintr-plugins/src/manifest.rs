//! Parsing and validation of `manifest.json`.

use std::{collections::BTreeSet, io};

use serde::Deserialize;

use crate::messages::{earlier_contract_error, field_error, manifest_error};

pub const MAX_HALO_PX: u32 = 1024;
const MAX_SHADERS: usize = 16;
const MAX_SHORTCUT_BINDINGS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Effect,
    Adjustment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestShortcut {
    pub action: String,
    pub paint_net: Vec<String>,
    pub adobe: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub needs_reduction: bool,
    pub max_halo_px: u32,
    pub needs_seed: bool,
    pub supports_repeat: bool,
    pub gpu_wgsl: bool,
    pub source_regions: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderSpec {
    pub id: String,
    pub path: String,
    pub entry: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestEntry {
    pub key: String,
    pub kind: EntryKind,
    pub label: String,
    pub category: Option<String>,
    pub order: u32,
    pub shortcut: Option<ManifestShortcut>,
    pub capabilities: Capabilities,
    pub shaders: Vec<ShaderSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub author: String,
    pub license: String,
    pub wasm: String,
    pub entries: Vec<ManifestEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    schema_version: u32,
    id: String,
    name: String,
    version: String,
    api_version: String,
    author: String,
    license: String,
    wasm: String,
    entries: Vec<RawEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    key: String,
    kind: String,
    label: String,
    category: Option<String>,
    order: u32,
    shortcut: Option<RawShortcut>,
    capabilities: RawCapabilities,
    shaders: Option<Vec<RawShader>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawShortcut {
    action: String,
    paint_net: Option<Vec<String>>,
    adobe: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct VersionPeek {
    schema_version: u32,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCapabilities {
    needs_reduction: bool,
    max_halo_px: u32,
    needs_seed: bool,
    supports_repeat: bool,
    gpu_wgsl: bool,
    source_regions: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawShader {
    id: String,
    path: String,
    entry: String,
}

pub fn parse_manifest(bytes: &[u8]) -> io::Result<Manifest> {
    if let Ok(peek) = serde_json::from_slice::<VersionPeek>(bytes)
        && peek.schema_version == 1
    {
        return Err(earlier_contract_error(peek.id));
    }
    let raw: RawManifest =
        serde_json::from_slice(bytes).map_err(|err| manifest_error(err.to_string()))?;

    if raw.schema_version != 2 {
        return Err(field_error("schema_version"));
    }
    if raw.api_version != "1.0" {
        return Err(field_error("api_version"));
    }
    if !is_valid_package_id(&raw.id) {
        return Err(field_error("id"));
    }
    if !is_bounded_text(&raw.name, 128) {
        return Err(field_error("name"));
    }
    if !is_valid_semver(&raw.version) {
        return Err(field_error("version"));
    }
    if !is_bounded_text(&raw.author, 256) {
        return Err(field_error("author"));
    }
    if !is_bounded_text(&raw.license, 128) {
        return Err(field_error("license"));
    }
    if !is_relative_archive_path(&raw.wasm, ".wasm") {
        return Err(field_error("wasm"));
    }
    if raw.entries.len() != 1 {
        return Err(field_error("entries"));
    }

    let mut seen_keys = BTreeSet::new();
    let mut entries = Vec::with_capacity(raw.entries.len());
    for entry in raw.entries {
        if !is_valid_entry_key(&entry.key) || !seen_keys.insert(entry.key.clone()) {
            return Err(field_error("entries.key"));
        }
        let kind = match entry.kind.as_str() {
            "effect" => EntryKind::Effect,
            "adjustment" => EntryKind::Adjustment,
            _ => return Err(field_error("entries.kind")),
        };
        if !is_valid_label_key(&entry.label) {
            return Err(field_error("entries.label"));
        }
        let category = match entry.category {
            Some(category) => {
                if !is_valid_key_token(&category, 64) {
                    return Err(field_error("entries.category"));
                }
                Some(category)
            }
            None if kind == EntryKind::Effect => return Err(field_error("entries.category")),
            None => None,
        };
        if entry.capabilities.max_halo_px > MAX_HALO_PX {
            return Err(field_error("entries.capabilities.max_halo_px"));
        }
        let shortcut = match entry.shortcut {
            Some(shortcut) => Some(validate_shortcut(shortcut)?),
            None => None,
        };
        let shaders = validate_shaders(entry.shaders.unwrap_or_default())?;

        entries.push(ManifestEntry {
            key: entry.key,
            kind,
            label: entry.label,
            category,
            order: entry.order,
            shortcut,
            capabilities: Capabilities {
                needs_reduction: entry.capabilities.needs_reduction,
                max_halo_px: entry.capabilities.max_halo_px,
                needs_seed: entry.capabilities.needs_seed,
                supports_repeat: entry.capabilities.supports_repeat,
                gpu_wgsl: entry.capabilities.gpu_wgsl,
                source_regions: entry.capabilities.source_regions,
            },
            shaders,
        });
    }

    Ok(Manifest {
        schema_version: raw.schema_version,
        id: raw.id,
        name: raw.name,
        version: raw.version,
        api_version: raw.api_version,
        author: raw.author,
        license: raw.license,
        wasm: raw.wasm,
        entries,
    })
}

fn validate_shortcut(raw: RawShortcut) -> io::Result<ManifestShortcut> {
    if raw.action.len() > 128
        || !raw
            .action
            .strip_prefix("plugin.")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(is_key_token_byte))
    {
        return Err(field_error("entries.shortcut.action"));
    }
    let paint_net = raw.paint_net.unwrap_or_default();
    if paint_net.len() > MAX_SHORTCUT_BINDINGS || paint_net.iter().any(|b| !is_bounded_text(b, 64))
    {
        return Err(field_error("entries.shortcut.paint_net"));
    }
    let adobe = raw.adobe.unwrap_or_default();
    if adobe.len() > MAX_SHORTCUT_BINDINGS || adobe.iter().any(|b| !is_bounded_text(b, 64)) {
        return Err(field_error("entries.shortcut.adobe"));
    }
    Ok(ManifestShortcut {
        action: raw.action,
        paint_net,
        adobe,
    })
}

fn validate_shaders(raw_shaders: Vec<RawShader>) -> io::Result<Vec<ShaderSpec>> {
    if raw_shaders.len() > MAX_SHADERS {
        return Err(field_error("entries.shaders"));
    }
    let mut shaders = Vec::with_capacity(raw_shaders.len());
    for shader in raw_shaders {
        if !is_valid_snake_ident(&shader.id, 64) {
            return Err(field_error("entries.shaders.id"));
        }
        if !is_relative_archive_path(&shader.path, ".wgsl") {
            return Err(field_error("entries.shaders.path"));
        }
        if !is_valid_entry_point(&shader.entry) {
            return Err(field_error("entries.shaders.entry"));
        }
        shaders.push(ShaderSpec {
            id: shader.id,
            path: shader.path,
            entry: shader.entry,
        });
    }
    Ok(shaders)
}

pub(crate) fn is_valid_entry_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn is_valid_label_key(label: &str) -> bool {
    is_valid_key_token(label, 128)
        && !label.contains("...")
        && !label.contains('…')
        && !label.contains(' ')
}

pub(crate) fn is_valid_snake_ident(ident: &str, max_len: usize) -> bool {
    let mut bytes = ident.bytes();
    (1..=max_len).contains(&ident.len())
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_valid_package_id(id: &str) -> bool {
    is_valid_key_token(id, 128) && !id.starts_with("openpaintr.")
}

fn is_valid_key_token(value: &str, max_len: usize) -> bool {
    (1..=max_len).contains(&value.len()) && value.bytes().all(is_key_token_byte)
}

fn is_key_token_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
}

fn is_bounded_text(value: &str, max_chars: usize) -> bool {
    let count = value.chars().count();
    (1..=max_chars).contains(&count)
}

fn is_valid_entry_point(entry: &str) -> bool {
    let mut bytes = entry.bytes();
    (1..=64).contains(&entry.len())
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_relative_archive_path(path: &str, extension: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains("..")
        && !path.contains('\\')
        && !path.contains(':')
        && !path.contains('\0')
        && path.ends_with(extension)
        && path.len() > extension.len()
}

fn is_valid_semver(version: &str) -> bool {
    let (without_build, build) = match version.split_once('+') {
        Some((head, tail)) => (head, Some(tail)),
        None => (version, None),
    };
    if let Some(build) = build
        && !is_semver_ident_list(build)
    {
        return false;
    }
    let (core, pre) = match without_build.split_once('-') {
        Some((head, tail)) => (head, Some(tail)),
        None => (without_build, None),
    };
    if let Some(pre) = pre
        && !is_semver_ident_list(pre)
    {
        return false;
    }
    let mut parts = core.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let Some(minor) = parts.next() else {
        return false;
    };
    let Some(patch) = parts.next() else {
        return false;
    };
    parts.next().is_none() && is_semver_num(major) && is_semver_num(minor) && is_semver_num(patch)
}

fn is_semver_num(part: &str) -> bool {
    if part == "0" {
        return true;
    }
    let mut bytes = part.bytes();
    bytes.next().is_some_and(|b| matches!(b, b'1'..=b'9')) && bytes.all(|b| b.is_ascii_digit())
}

fn is_semver_ident_list(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}
