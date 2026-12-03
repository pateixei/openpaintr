//! EXIF blocks: correcting the fields that describe the picture without moving
//! anything else, and their thumbnail. The core reads and builds their TIFF
//! structure. A block comes from outside, so every offset is checked.

#[cfg(test)]
use openpaintr_core::exif::size_of;
pub(crate) use openpaintr_core::exif::{
    EXIF_DIRECTORY, Entry, Field, GPS_DIRECTORY, INTEROP_DIRECTORY, LONG, Tiff, Tree, align,
};

pub(crate) const IMAGE_WIDTH: u16 = 256;
pub(crate) const IMAGE_HEIGHT: u16 = 257;
const COMPRESSION: u16 = 259;
const STRIP_OFFSETS: u16 = 273;
pub(crate) const ORIENTATION: u16 = 274;
#[cfg(test)]
const X_RESOLUTION: u16 = 282;
const THUMBNAIL: u16 = 513;
const THUMBNAIL_LENGTH: u16 = 514;
const PIXEL_WIDTH: u16 = 40962;
const PIXEL_HEIGHT: u16 = 40963;
pub(crate) const MAKER_NOTE: u16 = 37500;

pub(crate) const BYTE: u16 = 1;
const SHORT: u16 = 3;
#[cfg(test)]
const RATIONAL: u16 = 5;
pub(crate) const UNDEFINED: u16 = 7;

/// The value of the compression field of a JPEG thumbnail.
const JPEG_THUMBNAIL: u32 = 6;

fn find(entries: &[Entry], tag: u16) -> Option<&Entry> {
    entries.iter().find(|entry| entry.tag == tag)
}

/// The directories of a block: the picture's, its sub-directories, the
/// thumbnail's, and the byte ranges of their IFD tables.
struct Directories {
    main: Vec<Entry>,
    exif: Vec<Entry>,
    gps: Vec<Entry>,
    interop: Vec<Entry>,
    thumbnail: Vec<Entry>,
    tables: Vec<(usize, usize)>,
}

fn directories(tiff: Tiff) -> Option<Directories> {
    let mut tables = Vec::new();
    let mut read_dir = |at: usize| -> Option<(Vec<Entry>, usize)> {
        let bounds = tiff.directory_bounds(at)?;
        let dir = tiff.directory(at)?;
        tables.push((bounds.start, bounds.end));
        Some(dir)
    };
    let (main, following) = read_dir(tiff.first()?)?;
    let mut child = |entries: &[Entry], tag| {
        find(entries, tag)
            .and_then(|entry| tiff.number(entry))
            .and_then(|at| read_dir(at as usize))
            .map(|(entries, _)| entries)
            .unwrap_or_default()
    };
    let exif = child(&main, EXIF_DIRECTORY);
    let gps = child(&main, GPS_DIRECTORY);
    let interop = child(&exif, INTEROP_DIRECTORY);
    let thumbnail = (following != 0)
        .then(|| read_dir(following))
        .flatten()
        .map(|(entries, _)| entries)
        .unwrap_or_default();
    Some(Directories {
        main,
        exif,
        gps,
        interop,
        thumbnail,
        tables,
    })
}

/// The orientation a block states, 1 when it states none.
pub(crate) fn orientation(block: &[u8]) -> u32 {
    let read = || {
        let tiff = Tiff::new(block)?;
        let (main, _) = tiff.directory(tiff.first()?)?;
        tiff.number(find(&main, ORIENTATION)?)
    };
    read().unwrap_or(1)
}

/// Whether a block holds a camera maker's own data, which may depend on where
/// it lies.
pub(crate) fn has_maker_note(block: &[u8]) -> bool {
    Tiff::new(block)
        .and_then(directories)
        .is_some_and(|found| find(&found.exif, MAKER_NOTE).is_some())
}

/// The thumbnail of a block, if it can be replaced.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Thumbnail {
    None,
    /// A JPEG image at these bytes, which no field shares.
    Jpeg {
        at: usize,
        length: usize,
    },
    /// One that cannot be rewritten safely.
    Other,
}

pub(crate) fn thumbnail(block: &[u8]) -> Thumbnail {
    let Some((tiff, found)) = Tiff::new(block).and_then(|tiff| Some((tiff, directories(tiff)?)))
    else {
        return Thumbnail::None;
    };
    let number = |tag| find(&found.thumbnail, tag).and_then(|entry| tiff.number(entry));
    let (Some(at), Some(length)) = (number(THUMBNAIL), number(THUMBNAIL_LENGTH)) else {
        return if find(&found.thumbnail, STRIP_OFFSETS).is_some() {
            Thumbnail::Other
        } else {
            Thumbnail::None
        };
    };
    let (at, length) = (at as usize, length as usize);
    let end = at.checked_add(length);
    let jpeg = number(COMPRESSION).is_none_or(|kind| kind == JPEG_THUMBNAIL)
        && length > 2
        && end.is_some_and(|end| end <= block.len())
        && block[at..].starts_with(&[0xff, 0xd8]);
    // Replacing it overwrites its bytes, which must not overlap the header,
    // any IFD table, or any field's value.
    let shared = end.is_some_and(|end| {
        std::iter::once((0usize, 8usize))
            .chain(found.tables.iter().copied())
            .chain(
                [
                    &found.main,
                    &found.exif,
                    &found.gps,
                    &found.interop,
                    &found.thumbnail,
                ]
                .into_iter()
                .flatten()
                .map(|entry| (entry.value, entry.value + entry.length)),
            )
            .any(|(start, stop)| start < end && at < stop)
    });
    if jpeg && !shared {
        Thumbnail::Jpeg { at, length }
    } else {
        Thumbnail::Other
    }
}

/// A block being corrected in place.
struct Editor {
    block: Vec<u8>,
    big_endian: bool,
}

impl Editor {
    fn tiff(&self) -> Tiff<'_> {
        Tiff {
            bytes: &self.block,
            big_endian: self.big_endian,
        }
    }

    fn u32_bytes(&self, value: u32) -> [u8; 4] {
        if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    }

    /// Writes a number into an entry holding one, unless it holds it already.
    fn set(&mut self, entry: &Entry, value: u32) {
        if entry.count != 1 || self.tiff().number(entry).is_none_or(|old| old == value) {
            return;
        }
        match entry.kind {
            SHORT => {
                if let Ok(value) = u16::try_from(value) {
                    let bytes = if self.big_endian {
                        value.to_be_bytes()
                    } else {
                        value.to_le_bytes()
                    };
                    self.block[entry.value..entry.value + 2].copy_from_slice(&bytes);
                } else {
                    // A larger number needs the longer type, which fits in the
                    // entry.
                    let kind = if self.big_endian {
                        LONG.to_be_bytes()
                    } else {
                        LONG.to_le_bytes()
                    };
                    self.block[entry.at + 2..entry.at + 4].copy_from_slice(&kind);
                    let bytes = self.u32_bytes(value);
                    self.block[entry.at + 8..entry.at + 12].copy_from_slice(&bytes);
                }
            }
            _ => {
                let bytes = self.u32_bytes(value);
                self.block[entry.value..entry.value + 4].copy_from_slice(&bytes);
            }
        }
    }
}

/// What the fields of a block are to say.
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
}

/// The block with the orientation normal and the dimensions of `picture`,
/// changing nothing else. The resolution stays as it is: files may state another
/// outside the block, and nothing changes either. A block that is no TIFF
/// structure is returned as it is.
pub(crate) fn correct(block: &[u8], picture: &Picture) -> Vec<u8> {
    let mut editor = Editor {
        block: block.to_vec(),
        big_endian: block.starts_with(b"MM"),
    };
    let Some(found) = Tiff::new(block).and_then(directories) else {
        return editor.block;
    };
    for (entries, tag, value) in [
        (&found.main, ORIENTATION, 1),
        (&found.main, IMAGE_WIDTH, picture.width),
        (&found.main, IMAGE_HEIGHT, picture.height),
        (&found.exif, PIXEL_WIDTH, picture.width),
        (&found.exif, PIXEL_HEIGHT, picture.height),
    ] {
        if let Some(entry) = find(entries, tag) {
            editor.set(entry, value);
        }
    }
    editor.block
}

/// The block with `image`, a JPEG of `size`, as its thumbnail: in place if it
/// fits, and otherwise at the end, with the old bytes cleared. `None` if the
/// block has no thumbnail that can be replaced, or would pass `limit` bytes.
pub(crate) fn replace_thumbnail(
    block: &[u8],
    image: &[u8],
    size: (u32, u32),
    limit: usize,
) -> Option<Vec<u8>> {
    let Thumbnail::Jpeg { at, length } = thumbnail(block) else {
        return None;
    };
    let found = directories(Tiff::new(block)?)?;
    let mut editor = Editor {
        block: block.to_vec(),
        big_endian: block.starts_with(b"MM"),
    };
    let new_at = if image.len() <= length {
        editor.block[at..at + length].fill(0);
        editor.block[at..at + image.len()].copy_from_slice(image);
        at
    } else {
        editor.block[at..at + length].fill(0);
        // At the end already, it can grow where it is.
        if at + length == editor.block.len() {
            editor.block.truncate(at);
        }
        align(&mut editor.block);
        let new_at = editor.block.len();
        if new_at + image.len() > limit {
            return None;
        }
        editor.block.extend_from_slice(image);
        new_at
    };
    for (tag, value) in [
        (THUMBNAIL, u32::try_from(new_at).ok()?),
        (THUMBNAIL_LENGTH, u32::try_from(image.len()).ok()?),
        (ORIENTATION, 1),
        (IMAGE_WIDTH, size.0),
        (IMAGE_HEIGHT, size.1),
    ] {
        if let Some(entry) = find(&found.thumbnail, tag) {
            editor.set(entry, value);
        }
    }
    Some(editor.block)
}

/// Zeros an embedded JPEG thumbnail and sets its length entry to zero.
pub(crate) fn clear_thumbnail(block: &[u8]) -> Vec<u8> {
    let mut editor = Editor {
        block: block.to_vec(),
        big_endian: block.starts_with(b"MM"),
    };
    if let Thumbnail::Jpeg { at, length } = thumbnail(block)
        && let Some(found) = Tiff::new(block).and_then(directories)
    {
        editor.block[at..at + length].fill(0);
        if let Some(entry) = find(&found.thumbnail, THUMBNAIL_LENGTH) {
            editor.set(entry, 0);
        }
    }
    editor.block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(tag: u16, kind: u16, value: u32) -> Field {
        let bytes = value.to_le_bytes();
        Field {
            tag,
            kind,
            count: 1,
            value: bytes[..size_of(kind)].to_vec(),
        }
    }

    /// A block with a thumbnail of `length` bytes at its end.
    fn block(length: usize) -> Vec<u8> {
        let tree = Tree {
            fields: vec![
                number(ORIENTATION, SHORT, 6),
                Field {
                    tag: X_RESOLUTION,
                    kind: RATIONAL,
                    count: 1,
                    value: [72u32, 1].iter().flat_map(|v| v.to_le_bytes()).collect(),
                },
                Field {
                    tag: 315,
                    kind: 2,
                    count: 6,
                    value: b"Name!\0".to_vec(),
                },
            ],
            children: vec![(
                EXIF_DIRECTORY,
                Tree {
                    fields: vec![
                        number(PIXEL_WIDTH, SHORT, 40),
                        number(PIXEL_HEIGHT, LONG, 30),
                        Field {
                            tag: MAKER_NOTE,
                            kind: UNDEFINED,
                            count: 8,
                            value: b"maker!!!".to_vec(),
                        },
                    ],
                    children: Vec::new(),
                },
            )],
        };
        let mut block = tree.to_block();
        // The thumbnail directory follows, linked from the first.
        let first = u32::from_le_bytes(block[4..8].try_into().expect("offset")) as usize;
        let count = usize::from(u16::from_le_bytes([block[first], block[first + 1]]));
        let link = first + 2 + 12 * count;
        let thumbnail_at = block.len() + 2 + 12 * 3 + 4;
        let directory = Tree {
            fields: vec![
                number(COMPRESSION, SHORT, JPEG_THUMBNAIL),
                number(THUMBNAIL, LONG, thumbnail_at as u32),
                number(THUMBNAIL_LENGTH, LONG, length as u32),
            ],
            children: Vec::new(),
        };
        let at = directory.append(&mut block);
        block[link..link + 4].copy_from_slice(&at.to_le_bytes());
        assert_eq!(block.len(), thumbnail_at);
        block.extend_from_slice(&[0xff, 0xd8]);
        block.resize(thumbnail_at + length, 7);
        block
    }

    fn picture() -> Picture {
        Picture {
            width: 70_000,
            height: 40,
        }
    }

    #[test]
    fn trees_survive_building_and_either_byte_order() {
        let block = block(10);
        let tiff = Tiff::new(&block).expect("header");
        let tree = Tree::read(tiff, tiff.first().expect("first"), &|_| false).expect("tree");
        let again = tree.to_block();
        let tiff = Tiff::new(&again).expect("header");
        assert_eq!(
            Tree::read(tiff, tiff.first().expect("first"), &|_| false),
            Some(tree)
        );

        // One big-endian entry of a short, read as little-endian bytes.
        let big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let tiff = Tiff::new(big).expect("header");
        let tree = Tree::read(tiff, 8, &|_| false).expect("tree");
        assert_eq!(tree.fields[0].value, [6, 0]);
        assert_eq!(orientation(big), 6);
    }

    #[test]
    fn corrections_change_only_what_describes_the_picture() {
        let before = block(10);
        let after = correct(&before, &picture());
        assert_eq!(after.len(), before.len());
        assert_eq!(orientation(&after), 1);
        let tiff = Tiff::new(&after).expect("header");
        let found = directories(tiff).expect("directories");
        for (tag, value) in [(PIXEL_WIDTH, 70_000), (PIXEL_HEIGHT, 40)] {
            let entry = find(&found.exif, tag).expect("entry");
            assert_eq!(tiff.number(entry), Some(value), "{tag}");
        }
        assert!(has_maker_note(&after));
        // Orientation 2 bytes, width 2 + 4, height 4.
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert!(changed <= 20, "{changed}");
        // Nothing to correct, nothing changed.
        assert_eq!(correct(&after, &picture()), after);
    }

    #[test]
    fn a_thumbnail_is_replaced_in_place_or_at_the_end() {
        let before = block(20);
        let Thumbnail::Jpeg { at, length } = thumbnail(&before) else {
            panic!("thumbnail");
        };
        let small = [0xff, 0xd8, 1, 2, 3];
        let after = replace_thumbnail(&before, &small, (4, 3), 1 << 16).expect("replaced");
        assert_eq!(after.len(), before.len());
        assert_eq!(thumbnail(&after), Thumbnail::Jpeg { at, length: 5 });
        assert_eq!(&after[at..at + 5], small);
        assert!(after[at + 5..at + length].iter().all(|&byte| byte == 0));

        let large = [&[0xff, 0xd8][..], &[9; 40]].concat();
        let after = replace_thumbnail(&before, &large, (4, 3), 1 << 16).expect("replaced");
        assert_eq!(
            thumbnail(&after),
            Thumbnail::Jpeg { at, length: 42 },
            "grown where it was"
        );
        assert_eq!(replace_thumbnail(&before, &large, (4, 3), at + 10), None);
    }

    #[test]
    fn damaged_blocks_are_left_alone() {
        let whole = block(10);
        for length in 0..whole.len() {
            let cut = &whole[..length];
            let corrected = correct(cut, &picture());
            assert_eq!(corrected.len(), cut.len());
            let _ = thumbnail(cut);
            if let Some(tiff) = Tiff::new(cut) {
                let _ = tiff.first().and_then(|at| Tree::read(tiff, at, &|_| false));
            }
        }
        // A directory that points to itself ends.
        let looped = b"II*\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x08\0\0\0\0\0\0\0";
        let tiff = Tiff::new(looped).expect("header");
        assert!(Tree::read(tiff, 8, &|_| false).is_some());
    }

    #[test]
    fn thumbnail_rejects_overlap_with_thumbnail_ifd_table() {
        // IFD0 at 8 (1 entry, next IFD = 30), JPEG bytes at 26..30, IFD1 at 30..72.
        // Thumbnail range 26..34 stops before IFD1's first entry value (at 40),
        // overlapping only IFD1's table header (bytes 30..34).
        let thumb_ifd = Tree {
            fields: vec![
                number(COMPRESSION, SHORT, JPEG_THUMBNAIL),
                number(THUMBNAIL, LONG, 26),
                number(THUMBNAIL_LENGTH, LONG, 8),
            ],
            children: Vec::new(),
        };
        let mut block = Tree {
            fields: vec![number(ORIENTATION, SHORT, 1)],
            children: Vec::new(),
        }
        .to_block();
        let link = 8 + 2 + 12;
        assert_eq!(block.len(), link + 4);
        block.extend_from_slice(&[0xff, 0xd8, 0xff, 0xd9]);
        let ifd1_at = thumb_ifd.append(&mut block);
        assert_eq!(ifd1_at, 30);
        block[link..link + 4].copy_from_slice(&ifd1_at.to_le_bytes());

        assert_eq!(thumbnail(&block), Thumbnail::Other);
        assert_eq!(
            replace_thumbnail(&block, &[0xff, 0xd8, 1, 2, 3], (4, 3), 1 << 16),
            None
        );
    }
}
