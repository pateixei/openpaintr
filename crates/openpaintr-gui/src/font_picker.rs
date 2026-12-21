//! The Text tool's family list: a search field over the installed families, and
//! a preview of the family under the pointer drawn in its own face.

use std::collections::HashMap;

use eframe::egui;
use openpaintr_engine::text_tool::{FontCatalog, family_label_key};

use super::i18n::{self, text as tr};

/// The list shows this many rows at a time.
const VISIBLE_ROWS: usize = 12;
/// A preview is drawn on this many pixels.
const PREVIEW_SIZE: (u32, u32) = (260, 40);
const PREVIEW_TEXT: &str = "Aa Bb Cc 0123 \u{3042}\u{4e2d}";
/// The most installed families that a preview keeps loaded before it starts
/// over, so that sweeping a long list does not keep every font in memory.
const PREVIEW_LOADED: usize = 8;
/// The most previews kept drawn; the one least recently shown goes first. The
/// textures are about 41 KB each.
const PREVIEW_TEXTURES: usize = 64;

#[derive(Default)]
pub(super) struct FontPicker {
    search: String,
    scratch: Option<FontCatalog>,
    /// Each family's preview, if it could be drawn, and when it was last shown.
    previews: HashMap<String, (Option<egui::TextureHandle>, u64)>,
    /// Counts the previews shown, to tell which was shown least recently.
    shown: u64,
    filter: Option<Filter>,
}

/// The families that matched a search, kept until the search, the list, or the
/// language of the interface changes.
struct Filter {
    search: String,
    language: &'static str,
    families: usize,
    matching: Vec<usize>,
}

fn label(family: &str) -> &str {
    family_label_key(family).map_or(family, tr)
}

fn logical_label(family: &str) -> &str {
    family_label_key(family).map_or(family, i18n::logical_text)
}

/// The words of a search, in lower case.
fn search_words(search: &str) -> Vec<String> {
    search.split_whitespace().map(str::to_lowercase).collect()
}

/// Whether `family` matches the `words` typed: all of them, in any case, in the
/// family's name or in the translated name.
fn matches(family: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let name = label(family).to_lowercase();
    words.iter().all(|word| name.contains(word.as_str()))
}

impl FontPicker {
    /// Shows the list and returns whether `family` changed.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &FontCatalog,
        family: &mut String,
    ) -> bool {
        let before = family.clone();
        // A family that is not installed stays chosen and is marked.
        let missing = !catalog.offers(family);
        let text = if missing {
            i18n::format("font-missing-mark", &[&logical_label(family)])
        } else {
            label(family).to_owned()
        };
        egui::ComboBox::from_id_salt("text_family")
            .width(115.0)
            .selected_text(text)
            .show_ui(ui, |ui| {
                ui.set_min_width(260.0);
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(tr("font-search"))
                        .desired_width(f32::INFINITY),
                );
                if !ui.memory(|memory| memory.has_focus(search.id)) && self.search.is_empty() {
                    search.request_focus();
                }
                // Only the count is kept of the matches: the rows come from the
                // filter itself, which holds no names of its own.
                let count = self.matching(catalog).len();
                let mut hovered = None;
                if count == 0 {
                    ui.label(tr("font-no-match"));
                }
                let row = ui.text_style_height(&egui::TextStyle::Button) + 4.0;
                egui::ScrollArea::vertical()
                    .max_height(row * VISIBLE_ROWS as f32)
                    .auto_shrink([false, true])
                    .show_rows(ui, row, count, |ui, rows| {
                        let matching = self
                            .filter
                            .as_ref()
                            .map_or(&[][..], |filter| filter.matching.as_slice());
                        for &index in &matching[rows] {
                            let Some(name) = catalog.families.get(index) else {
                                continue;
                            };
                            let response = ui.selectable_label(*family == *name, label(name));
                            if response.hovered() {
                                hovered = Some(name.clone());
                            }
                            if response.clicked() {
                                (*family).clone_from(name);
                                ui.close();
                            }
                        }
                    });
                let shown_family = hovered.unwrap_or_else(|| family.clone());
                if let Some(texture) = self.preview(ui.ctx(), catalog, &shown_family) {
                    ui.separator();
                    ui.add(
                        egui::Image::new(&texture)
                            .tint(ui.visuals().text_color())
                            .fit_to_exact_size(egui::vec2(
                                PREVIEW_SIZE.0 as f32,
                                PREVIEW_SIZE.1 as f32,
                            )),
                    );
                }
            });
        *family != before
    }

    /// The sample of `family` in its own face, drawn once.
    fn preview(
        &mut self,
        ctx: &egui::Context,
        catalog: &FontCatalog,
        family: &str,
    ) -> Option<egui::TextureHandle> {
        if !catalog.offers(family) {
            return None;
        }
        self.shown += 1;
        if let Some((texture, shown)) = self.previews.get_mut(family) {
            *shown = self.shown;
            return texture.clone();
        }
        self.evict();
        let scratch = self.scratch.get_or_insert_with(|| catalog.scratch());
        if scratch.loaded_count() >= PREVIEW_LOADED {
            *scratch = catalog.scratch();
        }
        let size = PREVIEW_SIZE;
        let pixels = scratch.sample(family, PREVIEW_TEXT, 24.0, size);
        let image = egui::ColorImage {
            size: [size.0 as usize, size.1 as usize],
            source_size: egui::vec2(size.0 as f32, size.1 as f32),
            pixels: pixels
                .iter()
                .map(|pixel| {
                    egui::Color32::from_rgba_premultiplied(
                        pixel.0[3], pixel.0[3], pixel.0[3], pixel.0[3],
                    )
                })
                .collect(),
        };
        let texture = ctx.load_texture(
            format!("font preview {family}"),
            image,
            egui::TextureOptions::LINEAR,
        );
        self.previews
            .insert(family.to_owned(), (Some(texture.clone()), self.shown));
        Some(texture)
    }

    /// Makes room for one more preview, forgetting the least recently shown.
    fn evict(&mut self) {
        while self.previews.len() >= PREVIEW_TEXTURES {
            let Some(oldest) = self
                .previews
                .iter()
                .min_by_key(|(_, (_, shown))| *shown)
                .map(|(family, _)| family.clone())
            else {
                break;
            };
            self.previews.remove(&oldest);
        }
    }

    /// The indices in `catalog.families` of the families that match the search,
    /// worked out again only when something they depend on changed.
    fn matching(&mut self, catalog: &FontCatalog) -> &[usize] {
        let language = i18n::active_code();
        let stale = self.filter.as_ref().is_none_or(|filter| {
            filter.search != self.search
                || filter.language != language
                || filter.families != catalog.families.len()
        });
        if stale {
            let words = search_words(&self.search);
            self.filter = Some(Filter {
                search: self.search.clone(),
                language,
                families: catalog.families.len(),
                matching: (0..catalog.families.len())
                    .filter(|&index| matches(&catalog.families[index], &words))
                    .collect(),
            });
        }
        self.filter
            .as_ref()
            .map_or(&[], |filter| filter.matching.as_slice())
    }

    /// Forgets the previews and the search results, after the list of families
    /// changed.
    pub(super) fn reset(&mut self) {
        self.scratch = None;
        self.previews.clear();
        self.filter = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(family: &str, search: &str) -> bool {
        matches(family, &search_words(search))
    }

    #[test]
    fn the_search_takes_words_in_any_order_and_case() {
        assert!(found("DejaVu Sans Mono", ""));
        assert!(found("DejaVu Sans Mono", "mono dEJA"));
        assert!(!found("DejaVu Sans Mono", "serif"));
        // Built-in families are found by the name they are shown with.
        assert!(found("Monospace", "mono"));
    }

    fn catalog(families: &[&str]) -> FontCatalog {
        let mut catalog = FontCatalog::new();
        catalog.families = families.iter().map(|name| (*name).to_owned()).collect();
        catalog
    }

    #[test]
    fn the_search_is_worked_out_again_only_when_it_or_the_list_changes() {
        let mut picker = FontPicker::default();
        let mut list = catalog(&["Alpha Sans", "Beta Serif", "alpha mono"]);
        picker.search = "ALPHA".to_owned();
        assert_eq!(picker.matching(&list), [0, 2]);
        // Unchanged, the results are those kept.
        let kept = picker.filter.as_ref().unwrap().matching.as_ptr();
        assert_eq!(picker.matching(&list).as_ptr(), kept);

        picker.search = "mono alpha".to_owned();
        assert_eq!(picker.matching(&list), [2]);
        list.families.push("Alpha Mono Bold".to_owned());
        assert_eq!(picker.matching(&list), [2, 3]);
        picker.search.clear();
        assert_eq!(picker.matching(&list), [0, 1, 2, 3]);
        picker.reset();
        assert!(picker.filter.is_none());
    }

    #[test]
    fn an_evicted_preview_is_drawn_again_when_shown() {
        let ctx = egui::Context::default();
        let catalog = FontCatalog::new();
        let mut picker = FontPicker::default();
        let family = catalog.families[0].clone();

        let drawn = picker
            .preview(&ctx, &catalog, &family)
            .map(|texture| texture.id());
        assert!(drawn.is_some(), "{family}");

        // Every other preview was shown after this one, so this is the least
        // recently shown of the too many that are kept.
        for index in 0..PREVIEW_TEXTURES as u64 {
            picker
                .previews
                .insert(format!("F{index}"), (None, picker.shown + 1 + index));
        }
        picker.evict();
        assert!(!picker.previews.contains_key(&family), "{family}");
        assert!(picker.previews.len() < PREVIEW_TEXTURES);

        let again = picker.preview(&ctx, &catalog, &family);
        assert!(again.is_some(), "{family}");
        assert!(picker.previews.contains_key(&family), "{family}");
        assert!(picker.previews.len() <= PREVIEW_TEXTURES);
        // Shown again, the preview counts as the most recent one.
        assert_eq!(picker.previews[&family].1, picker.shown);
        // What was drawn again is what the picker keeps.
        assert_eq!(
            again.as_ref().map(|texture| texture.id()),
            picker.previews[&family]
                .0
                .as_ref()
                .map(|texture| texture.id())
        );
    }

    #[test]
    fn previews_are_kept_up_to_a_number_and_the_least_recent_goes() {
        let ctx = egui::Context::default();
        let texture = |name: &str| {
            Some(ctx.load_texture(
                name,
                egui::ColorImage::new([1, 1], vec![egui::Color32::WHITE]),
                egui::TextureOptions::NEAREST,
            ))
        };
        let mut picker = FontPicker::default();
        for index in 0..PREVIEW_TEXTURES as u64 {
            picker
                .previews
                .insert(format!("F{index}"), (texture("f"), index));
        }
        picker.shown = PREVIEW_TEXTURES as u64;
        picker.evict();
        assert_eq!(picker.previews.len(), PREVIEW_TEXTURES - 1);
        assert!(!picker.previews.contains_key("F0"));
        assert!(picker.previews.contains_key("F1"));
    }
}
