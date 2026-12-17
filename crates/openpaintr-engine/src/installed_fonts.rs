//! The fonts installed on the system: found by their names and styles, and read
//! only when a family is first used.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use fontdb::{Database, Style, Weight};

use crate::files::read_capped;

/// The most bytes of a font file that is read. Collections of CJK fonts are the
/// largest that ship with systems, at a few tens of megabytes.
pub const MAX_FONT_FILE: u64 = 128 * 1024 * 1024;
/// How deep below a font directory files are searched.
const MAX_DEPTH: usize = 8;
/// The most font files read from all directories, so that a directory that
/// holds an unbounded number of files cannot keep discovery busy forever.
const MAX_FILES: usize = 50_000;
/// The weight of a regular face and of a bold one.
const REGULAR: u16 = 400;
const BOLD: u16 = 700;

/// A face inside a font file: collections hold several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceSource {
    pub path: PathBuf,
    pub index: u32,
}

/// A family that is installed, with the files of its regular and bold faces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledFamily {
    pub name: String,
    pub regular: FaceSource,
    pub bold: Option<FaceSource>,
}

/// Why a file was left out of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skipped {
    /// The file is larger than the limit.
    TooLarge,
    /// The file could not be read.
    Unreadable,
    /// The file holds no font that can be parsed.
    NotAFont,
}

/// What a search of the font directories found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Discovery {
    /// Sorted by name, without repeating one.
    pub families: Vec<InstalledFamily>,
    pub skipped: Vec<(PathBuf, Skipped)>,
}

/// A face of a family as seen while looking for the best regular and bold ones.
struct Candidate {
    source: FaceSource,
    weight: u16,
    upright: bool,
}

/// The font files below `directory`, in the order of their names.
fn font_files(directory: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if files.len() >= MAX_FILES {
            return;
        }
        // Metadata follows links: distributions link fonts into place.
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            if depth < MAX_DEPTH {
                font_files(&path, depth + 1, files);
            }
        } else if is_font_name(&path) {
            files.push(path);
        }
    }
}

fn is_font_name(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["ttf", "otf", "ttc", "otc"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Finds the families installed in `directories`, earlier ones winning when two
/// files hold the same family. Files that are too large, cannot be read, or hold
/// no font are skipped and listed.
pub fn discover(directories: &[PathBuf]) -> Discovery {
    discover_with_limit(directories, MAX_FONT_FILE)
}

pub fn discover_with_limit(directories: &[PathBuf], limit: u64) -> Discovery {
    let mut files = Vec::new();
    for directory in directories {
        font_files(directory, 0, &mut files);
    }
    let mut discovery = Discovery::default();
    let mut families: HashMap<String, Vec<Candidate>> = HashMap::new();
    let mut order = Vec::new();
    for path in files {
        let bytes = match read_capped(&path, limit) {
            Ok(bytes) => bytes,
            Err(error) => {
                let why = if error.kind() == std::io::ErrorKind::FileTooLarge {
                    Skipped::TooLarge
                } else {
                    Skipped::Unreadable
                };
                discovery.skipped.push((path, why));
                continue;
            }
        };
        // Only the names and styles are kept, not the data.
        let mut database = Database::new();
        database.load_font_data(bytes);
        if database.is_empty() {
            discovery.skipped.push((path, Skipped::NotAFont));
            continue;
        }
        for face in database.faces() {
            // The first name is the one in English when the font has it.
            let Some((name, _)) = face.families.first() else {
                continue;
            };
            let upright = face.style == Style::Normal;
            let candidates = families.entry(name.clone()).or_insert_with(|| {
                order.push(name.clone());
                Vec::new()
            });
            candidates.push(Candidate {
                source: FaceSource {
                    path: path.clone(),
                    index: face.index,
                },
                weight: face.weight.0,
                upright,
            });
        }
    }
    for name in order {
        let candidates = &families[&name];
        if let Some(family) = choose(&name, candidates) {
            discovery.families.push(family);
        }
    }
    discovery
        .families
        .sort_by_cached_key(|family| family.name.to_lowercase());
    discovery
}

/// How far a face is from the weight asked for. Upright faces always win over
/// slanted ones; ties go to the face found first, which is the one in the
/// directory that comes first.
fn distance(candidate: &Candidate, weight: u16) -> (bool, u16) {
    (!candidate.upright, candidate.weight.abs_diff(weight))
}

/// The regular and the bold face of a family.
fn choose(name: &str, candidates: &[Candidate]) -> Option<InstalledFamily> {
    fn closest<'a>(
        pool: impl Iterator<Item = &'a Candidate>,
        weight: u16,
    ) -> Option<&'a Candidate> {
        pool.min_by_key(|candidate| distance(candidate, weight))
    }
    let regular = closest(candidates.iter(), REGULAR)?;
    // Bold is a face that is heavier than the regular one by a clear step.
    let bold = closest(
        candidates
            .iter()
            .filter(|candidate| candidate.upright)
            .filter(|candidate| candidate.weight >= Weight::SEMIBOLD.0)
            .filter(|candidate| candidate.weight > regular.weight),
        BOLD,
    )
    .filter(|bold| bold.source != regular.source);
    Some(InstalledFamily {
        name: name.to_owned(),
        regular: regular.source.clone(),
        bold: bold.map(|bold| bold.source.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(file: &str, weight: u16, upright: bool) -> Candidate {
        Candidate {
            source: FaceSource {
                path: file.into(),
                index: 0,
            },
            weight,
            upright,
        }
    }

    fn pair(faces: &[Candidate]) -> (String, Option<String>) {
        let family = choose("F", faces).expect("a face");
        let file = |source: FaceSource| source.path.display().to_string();
        (file(family.regular), family.bold.map(file))
    }

    #[test]
    fn the_regular_face_is_pared_with_the_bold_one_by_weight() {
        // Upright faces win over slanted ones, and the weight nearest 400 and
        // 700 wins among them.
        let faces = [
            face("italic", 400, false),
            face("light", 300, true),
            face("regular", 400, true),
            face("medium", 500, true),
            face("semibold", 600, true),
            face("bold", 700, true),
            face("black", 900, true),
            face("bold-italic", 700, false),
        ];
        assert_eq!(pair(&faces), ("regular".into(), Some("bold".into())));
        // Without a bold face there is no pair; the weight is then simulated.
        assert_eq!(pair(&faces[..4]), ("regular".into(), None));
        // A family of slanted faces only still has a regular one.
        assert_eq!(pair(&faces[..1]), ("italic".into(), None));
        // A family whose only face is heavy has no heavier one to pair.
        assert_eq!(pair(&[face("black", 900, true)]), ("black".into(), None));
    }
}
