//! The drop-down color picker below the color ribbon.

use crate::colors::PaletteAction;
use crate::file_actions::filter_patterns;
use crate::file_dialog::{Purpose, Request};
use crate::glass;
use crate::i18n::text as tr;
use crate::{App, Tool, colors, i18n};
use eframe::egui;
use eframe::egui::pos2;
use std::path::{Path, PathBuf};

impl App {
    pub(crate) fn color_dropdown_popup(
        &mut self,
        ctx: &egui::Context,
        ribbon: colors::RibbonOutput,
    ) {
        if !self.colors_open {
            self.color_popup_rect = None;
            return;
        }
        let card_w = if self.palette.expanded { 242.0 } else { 214.0 };
        let screen = ctx.content_rect();
        let x = (ribbon.chevron_rect.right() - card_w)
            .min(screen.right() - card_w - 4.0)
            .max(4.0);
        let y = (ribbon.chevron_rect.bottom() + 6.0).min((screen.bottom() - 80.0).max(4.0));
        let appearance = self.active_appearance();
        let theme = appearance.theme;
        let eraser_active = self.tool == Tool::Eraser;
        let checker = self.checker.clone();
        let mut palette_action = PaletteAction::None;
        let area_resp = egui::Area::new(egui::Id::new("color_card_dropdown"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, y))
            .show(ctx, |ui| {
                glass::Material::frame_for(appearance, appearance.settings.corners.bar_radius())
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(card_w - 20.0);
                        ui.add_enabled_ui(!eraser_active, |ui| {
                            palette_action = colors::picker(
                                ui,
                                &mut self.palette,
                                &self.shortcuts.mouse,
                                theme,
                                &checker,
                            );
                        });
                    });
            });
        let popup_rect = area_resp.response.rect;
        self.color_popup_rect = Some(popup_rect);

        if !ribbon.toggle_clicked
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|i| i.pointer.any_pressed())
            && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
        {
            let inside = popup_rect.contains(pos) || ribbon.rect.contains(pos);
            if !inside {
                self.colors_open = false;
                self.color_popup_rect = None;
                ctx.request_repaint();
            }
        }

        match palette_action {
            PaletteAction::SavePalette => {
                let name = i18n::logical_text("palette-export-name");
                let request = palette_request(tr("save-file"), Some(name.to_owned()));
                self.ask_for_file(ctx, Purpose::SavePalette, request);
            }
            PaletteAction::LoadPalette => {
                let request = palette_request(tr("load-file"), None);
                self.ask_for_file(ctx, Purpose::LoadPalette, request);
            }
            PaletteAction::None => {}
        }
    }

    /// Writes the palette to the file chosen, with its extension if it has none.
    pub(crate) fn save_palette(&mut self, mut path: PathBuf) {
        if path.extension().is_none() {
            path.set_extension("txt");
        }
        let result = self.palette.save_to(&path);
        self.report(result, tr("palette-saved"));
    }

    pub(crate) fn load_palette(&mut self, path: &Path) {
        let result = self.palette.load_from(path);
        self.report(result, tr("palette-loaded"));
    }
}

fn palette_request(title: &str, save_name: Option<String>) -> Request {
    Request {
        title: title.to_owned(),
        filters: vec![(
            tr("paint-net-palette").to_owned(),
            filter_patterns(&["txt"]),
        )],
        save_name,
    }
}
