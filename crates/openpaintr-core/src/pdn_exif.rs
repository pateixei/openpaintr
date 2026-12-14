//! The EXIF fields that Paint.NET stores, one in each item of the document:
//! `$exif.tag7[34665]` names the directory, and its value is
//! `<exif id="37500" len="3" type="7" value="TWFu" />`, in little-endian order.
//!
//! Paint.NET drops the items of other programs, so the packets that TIFF files
//! hold in fields of their own, such as XMP, are stored in those fields too.

use std::{collections::BTreeSet, io};

use crate::{
    MAX_METADATA_BLOCK,
    exif::{
        EXIF_DIRECTORY, Field, GPS_DIRECTORY, INTEROP_DIRECTORY, MAX_ENTRIES, Tiff, Tree, size_of,
    },
    pdn_metadata::{base64, from_base64, items, push},
    try_vec_with_capacity,
};

const PREFIX: &[u8] = b"$exif.tag";
/// The resolution, color profile and space, and the program that wrote the
/// file, which are read or stated anew.
const STATED_ANEW: [u16; 6] = [282, 283, 296, 305, 34675, 40961];
/// Fields that locate data in the block they came from.
const LOCATIONS: [u16; 7] = [273, 279, 324, 325, 513, 514, 330];
/// The orientation and dimensions of the file an EXIF block came with, which the
/// items of a PDN file do not state: Paint.NET would take them for its picture's.
const OF_THE_SOURCE: [u16; 5] = [256, 257, 274, 40962, 40963];

/// The fields of the picture's directory that hold the XMP packet, the IPTC
/// records, and the Photoshop resources, with the type each is written as. They
/// are metadata of their own, and not part of the EXIF block.
pub(crate) const XMP: (u16, u16) = (700, 1);
pub(crate) const IPTC: (u16, u16) = (33723, 7);
pub(crate) const PHOTOSHOP: (u16, u16) = (34377, 1);

fn is_packet(directory: u16, tag: u16) -> bool {
    directory == 0 && [XMP.0, IPTC.0, PHOTOSHOP.0].contains(&tag)
}

/// What an item of the document is, if it is one of Paint.NET's EXIF fields.
enum Item {
    Field {
        directory: u16,
        field: Field,
    },
    /// Nothing that goes into an EXIF block.
    Ignored,
    /// A field that cannot be read.
    Unread,
}

fn between<'a>(text: &'a [u8], before: &str, after: u8) -> Option<&'a [u8]> {
    let start = text
        .windows(before.len())
        .position(|window| window == before.as_bytes())?
        + before.len();
    let length = text[start..].iter().position(|&byte| byte == after)?;
    Some(&text[start..start + length])
}

fn number(text: &[u8]) -> Option<u32> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

/// `None` for an item that is no EXIF field.
fn parse(name: &[u8], value: &[u8]) -> Option<Item> {
    let name = name.strip_prefix(PREFIX)?;
    let read = || {
        let attribute = |key| number(between(value, key, b'"')?);
        let tag = u16::try_from(attribute(" id=\"")?).ok()?;
        if STATED_ANEW.contains(&tag) || LOCATIONS.contains(&tag) {
            return Some(Item::Ignored);
        }
        let directory = u16::try_from(number(between(name, "[", b']')?)?).ok()?;
        if ![0, EXIF_DIRECTORY, GPS_DIRECTORY, INTEROP_DIRECTORY].contains(&directory) {
            return None;
        }
        // The pointers between directories are made anew.
        if [EXIF_DIRECTORY, GPS_DIRECTORY, INTEROP_DIRECTORY].contains(&tag) {
            return Some(Item::Ignored);
        }
        let kind = u16::try_from(attribute(" type=\"")?).ok()?;
        let bytes = from_base64(between(value, " value=\"", b'"')?)?;
        let size = size_of(kind);
        if size == 0 || bytes.len() % size != 0 || bytes.len() != attribute(" len=\"")? as usize {
            return None;
        }
        Some(Item::Field {
            directory,
            field: Field {
                tag,
                kind,
                count: u32::try_from(bytes.len() / size).ok()?,
                value: bytes,
            },
        })
    };
    Some(read().unwrap_or(Item::Unread))
}

/// The directories of a block: the picture's, the camera's, the place's, and the
/// one for interoperability, which the camera's points to.
const DIRECTORIES: [u16; 4] = [0, EXIF_DIRECTORY, GPS_DIRECTORY, INTEROP_DIRECTORY];

/// The EXIF block of the fields stored in `stored`, the first of each; empty if
/// there is none, or if they pass the limit on a block.
pub(crate) fn block(stored: &[u8]) -> Vec<u8> {
    let mut fields: [Vec<Field>; 4] = Default::default();
    let mut tags = BTreeSet::new();
    let mut bytes = 0usize;
    for item in items(stored) {
        if let Some(Item::Field { directory, field }) = parse(item.name, item.value)
            && let Some(index) = DIRECTORIES.iter().position(|&other| other == directory)
            && !is_packet(directory, field.tag)
            && fields[index].len() < MAX_ENTRIES
            // The pointers to other directories take entries too.
            && tags.insert((directory, field.tag))
        {
            // The value, and the entry that holds or points to it.
            bytes = bytes.saturating_add(field.value.len() + 13);
            if bytes > MAX_METADATA_BLOCK - 128 {
                return Vec::new();
            }
            fields[index].push(field);
        }
    }
    if fields.iter().all(Vec::is_empty) {
        return Vec::new();
    }
    let [main, camera, place, interop] = fields;
    let directory = |fields| Tree {
        fields,
        children: Vec::new(),
    };
    let mut camera = directory(camera);
    if !interop.is_empty() {
        camera
            .children
            .push((INTEROP_DIRECTORY, directory(interop)));
    }
    let mut tree = directory(main);
    for (tag, child) in [(EXIF_DIRECTORY, camera), (GPS_DIRECTORY, directory(place))] {
        if !child.is_empty() {
            tree.children.push((tag, child));
        }
    }
    tree.to_block()
}

/// The fields of a directory and of the ones below it.
fn walk<'a>(tree: &'a Tree, directory: u16, each: &mut impl FnMut(u16, &'a Field)) {
    for field in &tree.fields {
        if !STATED_ANEW.contains(&field.tag)
            && !LOCATIONS.contains(&field.tag)
            && !is_packet(directory, field.tag)
        {
            each(directory, field);
        }
    }
    for (tag, child) in &tree.children {
        walk(child, *tag, each);
    }
}

fn read(exif: &[u8]) -> Option<Tree> {
    let tiff = Tiff::new(exif)?;
    Tree::read(tiff, tiff.first()?, &|_| false)
}

/// The tag numbers already used by EXIF items in `stored`.
fn used_numbers(stored: &[u8]) -> BTreeSet<u32> {
    items(stored)
        .filter_map(|item| {
            let rest = item.name.strip_prefix(PREFIX)?;
            number(&rest[..rest.iter().position(|byte| !byte.is_ascii_digit())?])
        })
        .collect()
}

fn next_free_number(used: &mut BTreeSet<u32>, cursor: &mut u32) -> Option<u32> {
    if used.len() > u32::MAX as usize {
        return None;
    }
    while !used.insert(*cursor) {
        *cursor = cursor.wrapping_add(1);
    }
    let chosen = *cursor;
    *cursor = cursor.wrapping_add(1);
    Some(chosen)
}

fn add_field(all: &mut Vec<u8>, index: u32, directory: u16, field: &Field) -> io::Result<()> {
    let name = format!("$exif.tag{index}[{directory}]");
    let mut value = format!(
        "<exif id=\"{}\" len=\"{}\" type=\"{}\" value=\"",
        field.tag,
        field.value.len(),
        field.kind
    )
    .into_bytes();
    value.extend_from_slice(&base64(&field.value)?);
    value.extend_from_slice(b"\" />");
    push(all, &name, &value);
    Ok(())
}

/// Adds the fields of `exif` to `all` as Paint.NET stores them, unless it holds
/// such fields already.
pub(crate) fn add(all: &mut Vec<u8>, exif: &[u8]) -> io::Result<()> {
    let held = items(all).any(|item| {
        matches!(parse(item.name, item.value),
            Some(Item::Field { directory, field }) if !is_packet(directory, field.tag))
    });
    let Some(tree) = read(exif).filter(|_| !held) else {
        return Ok(());
    };
    let mut used = used_numbers(all);
    let mut cursor = used.last().map_or(0, |largest| largest.wrapping_add(1));
    let mut fields = Vec::new();
    walk(&tree, 0, &mut |directory, field| {
        if !OF_THE_SOURCE.contains(&field.tag) {
            fields.push((directory, field));
        }
    });
    for (directory, field) in fields {
        let Some(index) = next_free_number(&mut used, &mut cursor) else {
            break;
        };
        add_field(all, index, directory, field)?;
    }
    Ok(())
}

/// The packet stored in the field `tag` of the picture's directory; empty if
/// there is none.
pub(crate) fn packet(stored: &[u8], tag: (u16, u16)) -> Vec<u8> {
    items(stored)
        .find_map(|item| match parse(item.name, item.value) {
            Some(Item::Field {
                directory: 0,
                field,
            }) if field.tag == tag.0 => Some(field.value),
            _ => None,
        })
        .unwrap_or_default()
}

/// The packet that the field `tag` of the picture's directory holds inside the
/// block `exif`; empty if there is none.
pub(crate) fn embedded(exif: &[u8], tag: (u16, u16)) -> &[u8] {
    let find = || {
        let tiff = Tiff::new(exif)?;
        let (entries, _) = tiff.directory(tiff.first()?)?;
        let entry = entries.iter().find(|entry| entry.tag == tag.0)?;
        Some(tiff.value(entry))
    };
    find().unwrap_or_default()
}

/// Makes the field `tag` of `all` hold `value`, if it does not already. An empty
/// value changes nothing.
pub(crate) fn set_packet(all: &mut Vec<u8>, tag: (u16, u16), value: &[u8]) -> io::Result<()> {
    if value.is_empty() || packet(all, tag) == value {
        return Ok(());
    }
    // Another packet in this field gives way.
    let mut kept = try_vec_with_capacity(all.len())?;
    for item in items(all) {
        let replaced = matches!(parse(item.name, item.value),
            Some(Item::Field { directory: 0, field }) if field.tag == tag.0);
        if !replaced {
            kept.extend_from_slice(&all[item.whole]);
        }
    }
    let end = items(all).last().map_or(0, |item| item.whole.end);
    kept.extend_from_slice(&all[end..]);
    *all = kept;
    let field = Field {
        tag: tag.0,
        kind: tag.1,
        count: u32::try_from(value.len()).unwrap_or(u32::MAX),
        value: value.to_vec(),
    };
    let mut used = used_numbers(all);
    let mut cursor = used.last().map_or(0, |largest| largest.wrapping_add(1));
    let Some(index) = next_free_number(&mut used, &mut cursor) else {
        return Ok(());
    };
    add_field(all, index, 0, &field)
}

/// Whether `name`/`value` is a Paint.NET EXIF or packet item superseded by
/// updated metadata.
pub(crate) fn matches_removed(
    name: &[u8],
    value: &[u8],
    drop_exif: bool,
    drop_packets: &[u16],
) -> bool {
    match parse(name, value) {
        Some(Item::Field { directory, field }) => {
            if is_packet(directory, field.tag) {
                drop_packets.contains(&field.tag)
            } else {
                drop_exif
            }
        }
        _ => false,
    }
}

/// Whether `stored` holds a field that `exif` does not, so that formats given
/// `exif` would not receive it.
pub(crate) fn holds_more(stored: &[u8], exif: &[u8]) -> bool {
    let tree = read(exif).unwrap_or_default();
    let mut known = BTreeSet::new();
    walk(&tree, 0, &mut |directory, field| {
        known.insert((directory, field.tag));
    });
    items(stored).any(|item| match parse(item.name, item.value) {
        Some(Item::Field { directory, field }) => {
            !is_packet(directory, field.tag) && !known.contains(&(directory, field.tag))
        }
        Some(Item::Unread) => true,
        Some(Item::Ignored) | None => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_free_number_wraps_past_u32_max_without_collision() -> io::Result<()> {
        let mut stored = Vec::new();
        push(
            &mut stored,
            "$exif.tag4294967295[0]",
            b"<exif id=\"315\" len=\"1\" type=\"2\" value=\"QQ==\" />",
        );
        push(
            &mut stored,
            "$exif.tag0[0]",
            b"<exif id=\"270\" len=\"1\" type=\"2\" value=\"Qg==\" />",
        );

        set_packet(&mut stored, XMP, b"<x:xmpmeta/>")?;
        let names: Vec<_> = items(&stored)
            .filter_map(|item| std::str::from_utf8(item.name).ok().map(str::to_owned))
            .collect();
        assert!(names.iter().any(|n| n == "$exif.tag1[0]"), "{names:?}");
        assert_eq!(packet(&stored, XMP), b"<x:xmpmeta/>");
        Ok(())
    }
}
