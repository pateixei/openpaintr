//! Pins the Adjustments menu as built from the operation registry (ordered
//! operation identifiers and dialog/no-dialog flags) before plugin-engine
//! changes add ordering, plugin adjustments after a separator, and owned
//! descriptors.

use std::{io, sync::Arc};

use openpaintr_core::CancelToken;

use crate::operations::{
    DefaultShortcuts, DialogKind, Operation, OperationContext, OperationDescriptor, OperationId,
    OperationKind, OperationProvider, Origin, ParamBag, Registry as Operations, TileView, UiSchema,
};

use super::driver::{TestDriver, text_rects};
use super::*;

fn open_adjustments_menu(driver: &mut TestDriver) -> egui::FullOutput {
    let bar = driver.step();
    let rect = *text_rects(&bar, tr("adjustments"))
        .first()
        .expect("adjustments menu button is shown");
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
    driver.step()
}

fn rendered_adjustment_items(
    driver: &TestDriver,
    output: &egui::FullOutput,
) -> Vec<(String, bool)> {
    let mut items: Vec<(f32, String, bool)> = driver
        .app
        .operations
        .of_kind(OperationKind::Adjustment)
        .map(|entry| {
            let desc = entry.descriptor();
            let plain_label = tr(&desc.label_key);
            let ellipsis_label = format!("{plain_label}…");
            let plain = text_rects(output, plain_label);
            let ellipsis = text_rects(output, &ellipsis_label);
            let (top, has_ellipsis) = match (plain.first(), ellipsis.first()) {
                (Some(rect), None) => (rect.top(), false),
                (None, Some(rect)) => (rect.top(), true),
                (Some(_), Some(_)) => {
                    panic!(
                        "operation {} rendered both plain and ellipsis labels",
                        desc.id.as_str()
                    );
                }
                (None, None) => {
                    panic!(
                        "operation {} is missing from Adjustments menu",
                        desc.id.as_str()
                    );
                }
            };
            assert_eq!(
                has_ellipsis,
                !matches!(desc.dialog, DialogKind::None),
                "dialog flag mismatch for {}",
                desc.id.as_str()
            );
            (top, desc.id.as_str().to_owned(), has_ellipsis)
        })
        .collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    items
        .into_iter()
        .map(|(_, id, opens_dialog)| (id, opens_dialog))
        .collect()
}

const EXPECTED_BUILTIN: &[(&str, bool)] = &[
    ("openpaintr.auto_level", false),
    ("openpaintr.black_and_white", false),
    ("openpaintr.brightness_contrast", true),
    ("openpaintr.curves", true),
    ("openpaintr.exposure", true),
    ("openpaintr.hue_saturation", true),
    ("openpaintr.invert_alpha", false),
    ("openpaintr.invert_colors", false),
    ("openpaintr.levels", true),
    ("openpaintr.posterize", true),
    ("openpaintr.sepia", true),
    ("openpaintr.temperature_tint", true),
];

#[test]
fn adjustments_menu_matches_golden_ids_order_and_dialog_flags() {
    let mut driver = TestDriver::new(Document::new(32, 24).expect("document"));
    let output = open_adjustments_menu(&mut driver);
    let actual = rendered_adjustment_items(&driver, &output);
    let actual_refs: Vec<(&str, bool)> = actual
        .iter()
        .map(|(id, dialog)| (id.as_str(), *dialog))
        .collect();
    assert_eq!(
        actual_refs, EXPECTED_BUILTIN,
        "actual menu items:\n{actual_refs:#?}"
    );
}

struct ExternalAdjustment {
    descriptor: OperationDescriptor,
    schema: UiSchema,
}

impl ExternalAdjustment {
    fn new() -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new("com.example.test_adjustment"),
                label_key: "golden-ext-adjustment".into(),
                kind: OperationKind::Adjustment,
                category_key: None,
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::Schema,
                supports_repeat: true,
                order: u32::MAX,
            },
            schema: UiSchema::default(),
        }
    }
}

impl Operation for ExternalAdjustment {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        _: &ParamBag,
        _: Option<&[u8]>,
        _: &TileView<'_>,
        _: &mut [Pixel],
        _: &CancelToken,
    ) -> io::Result<()> {
        Ok(())
    }
}

struct ExternalProvider;

impl OperationProvider for ExternalProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(ExternalAdjustment::new())]
    }
}

#[test]
fn adjustments_menu_places_external_adjustments_after_native_ones() {
    let mut driver = TestDriver::new(Document::new(32, 24).expect("document"));
    let mut operations = Operations::builtin();
    assert!(
        operations
            .add(&ExternalProvider, Origin::External)
            .is_empty()
    );
    driver.app.operations = Arc::new(operations);

    let output = open_adjustments_menu(&mut driver);
    let actual = rendered_adjustment_items(&driver, &output);
    let actual_refs: Vec<(&str, bool)> = actual
        .iter()
        .map(|(id, dialog)| (id.as_str(), *dialog))
        .collect();

    let mut expected = EXPECTED_BUILTIN.to_vec();
    expected.push(("com.example.test_adjustment", true));
    assert_eq!(
        actual_refs, expected,
        "actual menu items:\n{actual_refs:#?}"
    );
}
