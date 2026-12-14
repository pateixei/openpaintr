//! The Credits window: what OpenPaintR is built from, and under which licenses.

use std::sync::OnceLock;

use eframe::egui;
use eframe::egui::RichText;

use super::dialog_chrome::{Button, Chrome};
use super::dialogs::modal;
use super::i18n::{self, text as tr};
use super::renderer::ActiveRenderer;

/// Between the sections of the window.
const SPACE: f32 = 8.0;

/// Every package the program links: name, version, license, and page, one per
/// line. The `third_party` test of the program's crate keeps it current.
const PACKAGES: &str = include_str!("credits/packages.tsv");

/// A part of the program worth naming, with the translation key of what it does.
struct Component {
    name: &'static str,
    role_key: &'static str,
    /// The package whose version, license, and page are shown.
    package: &'static str,
}

const COMPONENTS: &[Component] = &[
    Component {
        name: "egui and eframe",
        role_key: "credits-role-interface",
        package: "egui",
    },
    Component {
        name: "winit",
        role_key: "credits-role-window",
        package: "winit",
    },
    Component {
        name: "JFLib",
        role_key: "credits-role-imaging",
        package: "jflib-img-pdn",
    },
    Component {
        name: "png",
        role_key: "credits-role-png",
        package: "png",
    },
    Component {
        name: "ab_glyph",
        role_key: "credits-role-fonts",
        package: "ab_glyph",
    },
    Component {
        name: "rfd",
        role_key: "credits-role-dialogs",
        package: "rfd",
    },
    Component {
        name: "arboard",
        role_key: "credits-role-clipboard",
        package: "arboard",
    },
];

/// Fonts inside the program: family, license identifier, and page.
const FONTS: &[(&str, &str, &str)] = &[
    (
        "Noto Sans Arabic",
        "OFL-1.1",
        "https://github.com/google/fonts/tree/main/ofl/notosansarabic",
    ),
    (
        "Noto Sans SC, Noto Sans JP",
        "OFL-1.1",
        "https://github.com/notofonts/noto-cjk/tree/main/Sans",
    ),
    (
        "Ubuntu Light",
        "Ubuntu-font-1.0",
        "https://design.ubuntu.com/font",
    ),
    (
        "Noto Emoji",
        "OFL-1.1",
        "https://github.com/googlefonts/noto-emoji",
    ),
    ("Hack", "MIT", "https://github.com/source-foundry/Hack"),
    (
        "emoji-icon-font",
        "MIT",
        "https://github.com/jslegers/emoji-icon-font",
    ),
];

/// The statement that the license of the Independent JPEG Group asks programs
/// to make; it stays in English.
const IJG_STATEMENT: &str =
    "This software is based in part on the work of the Independent JPEG Group.";

#[derive(Clone, Copy)]
pub(super) struct Package {
    pub(super) name: &'static str,
    pub(super) version: &'static str,
    pub(super) license: &'static str,
    pub(super) page: &'static str,
}

fn parsed_packages() -> &'static [Package] {
    static PARSED: OnceLock<Vec<Package>> = OnceLock::new();
    PARSED.get_or_init(|| {
        PACKAGES
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                Some(Package {
                    name: fields.next()?,
                    version: fields.next()?,
                    license: fields.next()?,
                    page: fields.next()?,
                })
            })
            .collect()
    })
}

pub(super) fn packages() -> impl Iterator<Item = Package> {
    parsed_packages().iter().copied()
}

/// The identifiers in a license expression, such as `MIT OR Apache-2.0`. An
/// exception after `WITH` belongs to its license and has no page of its own.
pub(super) fn license_ids(expression: &str) -> Vec<&str> {
    let mut words = expression
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '/'))
        .filter(|word| !word.is_empty());
    let mut ids = Vec::new();
    while let Some(word) = words.next() {
        match word {
            "OR" | "AND" => {}
            "WITH" => {
                words.next();
            }
            id if !ids.contains(&id) => ids.push(id),
            _ => {}
        }
    }
    ids
}

/// The page of the license `id` in the SPDX list.
pub(super) fn license_page(id: &str) -> String {
    format!("https://spdx.org/licenses/{id}.html")
}

/// Opens `page` in the web browser.
fn link(ui: &mut egui::Ui, label: &str, page: &str) {
    ui.hyperlink_to(label, page).on_hover_text(page);
}

fn license_links(ui: &mut egui::Ui, expression: &str) {
    ui.spacing_mut().item_spacing.x = 8.0;
    for id in license_ids(expression) {
        link(ui, id, &license_page(id));
    }
}

/// Draws the window, naming the renderer in use; returns whether it stays open.
pub(super) fn show(ctx: &egui::Context, renderer: &ActiveRenderer) -> bool {
    let response = modal(ctx, "credits").show(ctx, |ui| {
        let screen = ctx.content_rect();
        let width = (screen.width() - 80.0).clamp(300.0, 620.0);
        ui.set_width(width);
        let chrome = Chrome::new(ui, "credits", width);
        let close = chrome.header(ui, tr("credits"));
        ui.label(i18n::format(
            "credits-version",
            &[&env!("CARGO_PKG_VERSION")],
        ));
        ui.label(i18n::format("credits-renderer", &[&renderer.describe()]));
        ui.label(tr("credits-intro"));
        ui.weak(tr("credits-links"));
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height((screen.height() - 220.0).max(120.0))
            .auto_shrink([false, true])
            .show(ui, body);
        let clicked = chrome.footer(ui, |_| {}, &[Button::primary(tr("credits-close"))]);
        chrome.end(ui);
        close || clicked.is_some()
    });
    !(response.inner || response.should_close())
}

fn body(ui: &mut egui::Ui) {
    ui.label(RichText::new(tr("credits-components")).strong());
    for component in COMPONENTS {
        let Some(package) = packages().find(|package| package.name == component.package) else {
            continue;
        };
        ui.horizontal_wrapped(|ui| {
            link(ui, component.name, package.page);
            ui.weak(package.version);
            ui.label(tr(component.role_key));
            license_links(ui, package.license);
        });
    }
    ui.add_space(SPACE);
    ui.label(RichText::new(tr("credits-fonts")).strong());
    for (family, license, page) in FONTS {
        ui.horizontal_wrapped(|ui| {
            link(ui, family, page);
            license_links(ui, license);
        });
    }
    if packages().any(|package| license_ids(package.license).contains(&"IJG")) {
        ui.add_space(SPACE);
        ui.label(IJG_STATEMENT);
    }
    ui.add_space(SPACE);
    let count = packages().count();
    egui::CollapsingHeader::new(i18n::format("credits-libraries", &[&count]))
        .id_salt("credits_libraries")
        .show(ui, |ui| {
            for package in packages() {
                ui.horizontal_wrapped(|ui| {
                    link(ui, package.name, package.page);
                    ui.weak(package.version);
                    license_links(ui, package.license);
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_component_and_package_can_be_shown() {
        for component in COMPONENTS {
            assert!(
                packages().any(|package| package.name == component.package),
                "{}",
                component.package
            );
        }
        assert_eq!(packages().count(), PACKAGES.lines().count());
        for package in packages() {
            assert!(package.page.starts_with("https://"), "{}", package.name);
            assert!(!license_ids(package.license).is_empty(), "{}", package.name);
        }
        assert_eq!(
            license_ids("(MIT OR Apache-2.0) AND OFL-1.1"),
            ["MIT", "Apache-2.0", "OFL-1.1"]
        );
        assert_eq!(
            license_ids("Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT/Apache-2.0"),
            ["Apache-2.0", "MIT"]
        );
    }
}
