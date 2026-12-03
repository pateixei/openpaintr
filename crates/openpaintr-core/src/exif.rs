//! TIFF structures, of which EXIF blocks are one: reading their directories and
//! building them anew. A block comes from outside, so every offset is checked.

use crate::MAX_METADATA_BLOCK;

pub const EXIF_DIRECTORY: u16 = 34665;
pub const GPS_DIRECTORY: u16 = 34853;
pub const INTEROP_DIRECTORY: u16 = 40965;
const SHORT: u16 = 3;
/// The tag of the IPTC records.
const IPTC_RECORDS: u16 = 33723;
pub const LONG: u16 = 4;
/// The most entries read from one directory.
pub(crate) const MAX_ENTRIES: usize = 4096;

/// The bytes that one value of each field type takes; zero for unknown types.
pub fn size_of(kind: u16) -> usize {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

/// The bytes that are swapped to change the byte order of a field type.
fn word_of(kind: u16) -> usize {
    match kind {
        5 | 10 => 4,
        kind => size_of(kind).max(1),
    }
}

/// A TIFF structure: a header and the directories it leads to.
#[derive(Clone, Copy)]
pub struct Tiff<'a> {
    pub bytes: &'a [u8],
    pub big_endian: bool,
}

/// One entry of a directory.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub tag: u16,
    pub kind: u16,
    pub count: u32,
    /// Where the entry stands, and where its value does, which is within the
    /// entry when it takes four bytes or less.
    pub at: usize,
    pub value: usize,
    pub length: usize,
}

impl<'a> Tiff<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        let big_endian = match bytes.get(..4)? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        Some(Self { bytes, big_endian })
    }

    fn array<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.bytes.get(at..at.checked_add(N)?)?.try_into().ok()
    }

    pub fn u16(&self, at: usize) -> Option<u16> {
        let bytes = self.array(at)?;
        Some(if self.big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    pub fn u32(&self, at: usize) -> Option<u32> {
        let bytes = self.array(at)?;
        Some(if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// The offset of the first directory.
    pub fn first(&self) -> Option<usize> {
        Some(self.u32(4)? as usize)
    }

    /// The entries of the directory at `at` whose values lie within the block,
    /// and the offset of the directory that follows, zero if none.
    pub fn directory(&self, at: usize) -> Option<(Vec<Entry>, usize)> {
        let raw_count = usize::from(self.u16(at)?);
        let count = raw_count.min(MAX_ENTRIES);
        let mut entries = Vec::with_capacity(count);
        for index in 0..count {
            let at = at.checked_add(2 + 12 * index)?;
            if at.checked_add(12).is_none_or(|end| end > self.bytes.len()) {
                break;
            }
            let (tag, kind, count) = (self.u16(at)?, self.u16(at + 2)?, self.u32(at + 4)?);
            if count == 0 {
                continue;
            }
            let Some(length) = size_of(kind).checked_mul(count as usize) else {
                continue;
            };
            let value = if length <= 4 {
                at + 8
            } else {
                self.u32(at + 8)? as usize
            };
            if size_of(kind) == 0
                || value
                    .checked_add(length)
                    .is_none_or(|end| end > self.bytes.len())
            {
                continue;
            }
            entries.push(Entry {
                tag,
                kind,
                count,
                at,
                value,
                length,
            });
        }
        let following = at
            .checked_add(2 + 12 * raw_count)
            .and_then(|offset| self.u32(offset))
            .unwrap_or(0);
        Some((entries, following as usize))
    }

    /// The value of an entry holding one number.
    pub fn number(&self, entry: &Entry) -> Option<u32> {
        if entry.count == 0 {
            return None;
        }
        match entry.kind {
            SHORT => self.u16(entry.value).map(u32::from),
            LONG | 13 => self.u32(entry.value),
            _ => None,
        }
    }

    pub fn value(&self, entry: &Entry) -> &'a [u8] {
        &self.bytes[entry.value..entry.value + entry.length]
    }

    /// Byte range of the directory table at `at` (count, entries, next-IFD pointer).
    pub fn directory_bounds(&self, at: usize) -> Option<std::ops::Range<usize>> {
        let raw_count = usize::from(self.u16(at)?);
        let end = at
            .saturating_add(2)
            .saturating_add(raw_count.saturating_mul(12))
            .saturating_add(4)
            .min(self.bytes.len());
        Some(at..end)
    }
}

/// A field of a directory held apart from any file, in little-endian order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub tag: u16,
    pub kind: u16,
    pub count: u32,
    pub value: Vec<u8>,
}

/// A directory and the ones it points to, whose pointers are not fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub fields: Vec<Field>,
    pub children: Vec<(u16, Tree)>,
}

impl Tree {
    /// Reads the directory at `at` and its sub-directories, skipping the tags
    /// that `skip` accepts. Values take at most the limit on a block in all.
    pub fn read(tiff: Tiff, at: usize, skip: &dyn Fn(u16) -> bool) -> Option<Self> {
        let mut budget = MAX_METADATA_BLOCK;
        Self::read_level(tiff, at, skip, 0, &mut budget)
    }

    fn read_level(
        tiff: Tiff,
        at: usize,
        skip: &dyn Fn(u16) -> bool,
        depth: usize,
        budget: &mut usize,
    ) -> Option<Self> {
        let (entries, _) = tiff.directory(at)?;
        let mut tree = Self::default();
        let mut followed = Vec::new();
        for entry in entries {
            let pointer = matches!(
                entry.tag,
                EXIF_DIRECTORY | GPS_DIRECTORY | INTEROP_DIRECTORY
            );
            if pointer {
                // Each kind once, so that directories pointing to one another
                // are read a few times at most.
                if depth < 2
                    && !followed.contains(&entry.tag)
                    && let Some(at) = tiff.number(&entry)
                {
                    followed.push(entry.tag);
                    if let Some(child) =
                        Self::read_level(tiff, at as usize, &|_| false, depth + 1, budget)
                    {
                        tree.children.push((entry.tag, child));
                    }
                }
                continue;
            }
            if depth == 0 && skip(entry.tag) {
                continue;
            }
            *budget = budget.checked_sub(entry.length)?;
            let mut value = tiff.value(&entry).to_vec();
            // IPTC records are bytes, whatever type the entry declares.
            if tiff.big_endian && entry.tag != IPTC_RECORDS {
                for word in value.chunks_exact_mut(word_of(entry.kind)) {
                    word.reverse();
                }
            }
            tree.fields.push(Field {
                tag: entry.tag,
                kind: entry.kind,
                count: entry.count,
                value,
            });
        }
        Some(tree)
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.children.iter().all(|(_, child)| child.is_empty())
    }

    /// A little-endian block holding only this tree.
    pub fn to_block(&self) -> Vec<u8> {
        let mut block = b"II*\0\0\0\0\0".to_vec();
        let at = self.append(&mut block);
        block[4..8].copy_from_slice(&at.to_le_bytes());
        block
    }

    /// Appends the directories to a little-endian structure; the offset of this
    /// one.
    pub fn append(&self, block: &mut Vec<u8>) -> u32 {
        let mut fields = self.fields.clone();
        for (tag, child) in &self.children {
            let at = child.append(block);
            fields.push(Field {
                tag: *tag,
                kind: LONG,
                count: 1,
                value: at.to_le_bytes().to_vec(),
            });
        }
        fields.sort_by_key(|field| field.tag);
        // Values that do not fit in their entry come before the directory.
        let mut entries = Vec::with_capacity(fields.len() * 12);
        for field in &fields {
            entries.extend_from_slice(&field.tag.to_le_bytes());
            entries.extend_from_slice(&field.kind.to_le_bytes());
            entries.extend_from_slice(&field.count.to_le_bytes());
            let mut inline = [0; 4];
            if field.value.len() <= 4 {
                inline[..field.value.len()].copy_from_slice(&field.value);
            } else {
                align(block);
                inline = (block.len() as u32).to_le_bytes();
                block.extend_from_slice(&field.value);
            }
            entries.extend_from_slice(&inline);
        }
        align(block);
        let at = block.len() as u32;
        block.extend_from_slice(&(fields.len() as u16).to_le_bytes());
        block.extend_from_slice(&entries);
        block.extend_from_slice(&[0; 4]);
        at
    }
}

/// Offsets of a TIFF structure are even.
pub fn align(block: &mut Vec<u8>) {
    if !block.len().is_multiple_of(2) {
        block.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_skips_and_number_rejects_zero_count_tags() {
        // Little-endian TIFF header pointing to IFD at offset 8, with 1 entry whose count is 0.
        let mut bytes = b"II*\0\x08\0\0\0".to_vec();
        bytes.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
        bytes.extend_from_slice(&EXIF_DIRECTORY.to_le_bytes()); // tag
        bytes.extend_from_slice(&LONG.to_le_bytes()); // kind = LONG
        bytes.extend_from_slice(&0u32.to_le_bytes()); // count = 0
        bytes.extend_from_slice(&0u32.to_le_bytes()); // inline value
        bytes.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0

        let tiff = Tiff::new(&bytes).expect("tiff");
        let (entries, following) = tiff.directory(8).expect("directory");
        assert!(entries.is_empty());
        assert_eq!(following, 0);

        let fake_zero = Entry {
            tag: 274,
            kind: SHORT,
            count: 0,
            at: 10,
            value: 18,
            length: 0,
        };
        assert_eq!(tiff.number(&fake_zero), None);
    }
}
