//! Text in scripts egui cannot handle alone: fallback fonts and right-to-left
//! order.

use epaint::text::{FontData, FontDefinitions};
use std::borrow::Cow;
use unicode_bidi::{BidiClass, BidiInfo, bidi_class};

fn needs_bidi(input: &str) -> bool {
    !input.is_ascii()
        && input.chars().any(|c| {
            matches!(
                c,
                '\u{0590}'..='\u{08FF}'
                    | '\u{FB1D}'..='\u{FDFF}'
                    | '\u{FE70}'..='\u{FEFF}'
                    | '\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
            )
        })
}

/// egui 0.33 lays glyphs out in storage order. Shape and reorder a copy for display.
pub fn display(input: &str) -> Cow<'_, str> {
    if !needs_bidi(input) {
        return Cow::Borrowed(input);
    }
    let has_arabic = input.chars().any(|c| {
        matches!(
            c,
            '\u{0600}'..='\u{08FF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
        )
    });
    let logical = if has_arabic {
        Cow::Owned(arabic_reshaper::arabic_reshape(input))
    } else {
        Cow::Borrowed(input)
    };
    let mut visual = String::with_capacity(input.len());
    for (index, line) in logical.split('\n').enumerate() {
        if index > 0 {
            visual.push('\n');
        }
        let bidi = BidiInfo::new(line, None);
        for paragraph in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            for run in runs {
                if levels[run.start].is_rtl() {
                    let text = &line[run];
                    let mut clusters: Vec<Vec<char>> = Vec::new();
                    for ch in text.chars() {
                        if bidi_class(ch) == BidiClass::NSM
                            && let Some(last) = clusters.last_mut()
                        {
                            last.push(ch);
                        } else {
                            clusters.push(vec![mirror_bracket(ch)]);
                        }
                    }
                    for cluster in clusters.into_iter().rev() {
                        visual.extend(cluster);
                    }
                } else {
                    visual.push_str(&line[run]);
                }
            }
        }
    }
    Cow::Owned(visual)
}

fn mirror_bracket(character: char) -> char {
    match character {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        other => other,
    }
}

/// egui's fonts followed by the bundled ones for Arabic, Chinese, and Japanese,
/// which share many characters: `simplified_chinese` picks whose forms win.
pub fn fonts(simplified_chinese: bool) -> FontDefinitions {
    const ARABIC: (&str, &[u8]) = (
        "noto-sans-arabic",
        include_bytes!("../../../assets/fonts/NotoSansArabic-Regular.ttf"),
    );
    const CHINESE: (&str, &[u8]) = (
        "noto-sans-sc",
        include_bytes!("../../../assets/fonts/NotoSansSC-Regular.ttf"),
    );
    const JAPANESE: (&str, &[u8]) = (
        "noto-sans-jp",
        include_bytes!("../../../assets/fonts/NotoSansJP-Regular.ttf"),
    );
    let mut definitions = FontDefinitions::default();
    let ordered = if simplified_chinese {
        [ARABIC, CHINESE, JAPANESE]
    } else {
        [ARABIC, JAPANESE, CHINESE]
    };
    for (name, data) in ordered {
        definitions
            .font_data
            .insert(name.to_owned(), FontData::from_static(data).into());
        for family in definitions.families.values_mut() {
            family.push(name.to_owned());
        }
    }
    definitions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_keeps_combining_marks_on_their_base_in_rtl_runs() {
        // Hebrew Bet + Dagesh (NSM U+05BC) followed by Shin: reversal must move Shin before
        // [Bet, Dagesh] rather than reversing [Dagesh, Bet].
        let input = "\u{05D1}\u{05BC}\u{05E9}";
        assert_eq!(display(input).as_ref(), "\u{05E9}\u{05D1}\u{05BC}");
    }
}
