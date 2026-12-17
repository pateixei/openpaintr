//! The Text tool's family list: a search field over the installed families, and
//! a preview of the family under the pointer drawn in its own face.

use std::collections::HashMap;

use eframe::egui;
use openpaintr_engine::text_tool::{FontCatalog, family_label_key};

use super::i18n::text as tr;

/// The list shows this many rows at a time.
const VISIBLE_ROWS: usize = 12;
/// A preview is drawn on this many pixels.
const PREVIEW_SIZE: (u32, u32) = (260, 40);
const PREVIEW_TEXT: &str = "Aa Bb Cc 0123 \u{3042}\u{4e2d}";
/// The most installed families that a preview keeps loaded before it starts
/// over, so that sweeping a long list does not keep every font in memory.
const PREVIEW_LOADED: usize = 8;

#[derive(Default)]
pub(super) struct FontPicker {
    search: String,
    scratch: Option<FontCatalog>,
    previews: HashMap<String, Option<egui::TextureHandle>>,
}

fn label(family: &str) -> &str {
    family_label_key(family).map_or(family, tr)
}

/// Whether `family` matches what was typed: all of its words, in any case, in
/// the family's name or in the translated name.
fn matches(family: &str, search: &str) -> bool {
    let name = label(family).to_lowercase();
    search
        .to_lowercase()
        .split_whitespace()
        .all(|word| name.contains(word))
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
        let mut text = label(family).to_owned();
        if missing {
            text = tr("font-missing-mark").replace("{0}", &text);
        }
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
                let shown: Vec<&String> = catalog
                    .families
                    .iter()
                    .filter(|name| matches(name, &self.search))
                    .collect();
                let mut hovered = None;
                if shown.is_empty() {
                    ui.label(tr("font-no-match"));
                }
                let row = ui.text_style_height(&egui::TextStyle::Button) + 4.0;
                egui::ScrollArea::vertical()
                    .max_height(row * VISIBLE_ROWS as f32)
                    .auto_shrink([false, true])
                    .show_rows(ui, row, shown.len(), |ui, rows| {
                        for name in &shown[rows] {
                            let response = ui.selectable_label(*family == **name, label(name));
                            if response.hovered() {
                                hovered = Some((*name).clone());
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
        if let Some(texture) = self.previews.get(family) {
            return texture.clone();
        }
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
            .insert(family.to_owned(), Some(texture.clone()));
        Some(texture)
    }

    /// Forgets the previews, after the list of families changed.
    pub(super) fn reset(&mut self) {
        self.scratch = None;
        self.previews.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn the_search_takes_words_in_any_order_and_case() {
        assert!(matches("DejaVu Sans Mono", ""));
        assert!(matches("DejaVu Sans Mono", "mono dEJA"));
        assert!(!matches("DejaVu Sans Mono", "serif"));
        // Built-in families are found by the name they are shown with.
        assert!(matches("Monospace", "mono"));
    }
}
