//! Pins the built-in operation registry's entries, order, and full descriptors
//! before plugin-engine refactoring adds ordering, plugin providers, and
//! owned descriptor fields.

use openpaintr_engine::operations::{
    DefaultShortcuts, DialogKind, NativeDialog, OperationDescriptor, OperationId, OperationKind,
    Registry,
};

fn desc(
    id: &'static str,
    label_key: &'static str,
    shortcut_action: &'static str,
    paint_net: &[&'static str],
    adobe: &[&'static str],
    dialog: DialogKind,
    order: u32,
) -> OperationDescriptor {
    OperationDescriptor {
        id: OperationId::new(id),
        label_key: label_key.into(),
        kind: OperationKind::Adjustment,
        category_key: None,
        shortcut_action: Some(shortcut_action.into()),
        shortcuts: DefaultShortcuts {
            paint_net: paint_net.iter().copied().map(Into::into).collect(),
            adobe: adobe.iter().copied().map(Into::into).collect(),
        },
        dialog,
        supports_repeat: true,
        order,
    }
}

#[test]
fn builtin_registry_entries_and_descriptors_match_golden() {
    let registry = Registry::builtin();
    let actual: Vec<OperationDescriptor> = registry
        .entries()
        .map(|entry| entry.descriptor().clone())
        .collect();
    let expected = vec![
        desc(
            "openpaintr.auto_level",
            "auto-level",
            "adjustments.auto_level",
            &["Ctrl+Shift+L"],
            &["Ctrl+Shift+L"],
            DialogKind::None,
            10,
        ),
        desc(
            "openpaintr.black_and_white",
            "black-and-white",
            "adjustments.black_and_white",
            &["Ctrl+Shift+G"],
            &["Ctrl+Alt+Shift+B"],
            DialogKind::None,
            20,
        ),
        desc(
            "openpaintr.brightness_contrast",
            "brightness-contrast",
            "adjustments.brightness_contrast",
            &["Ctrl+Shift+T"],
            &[],
            DialogKind::Schema,
            30,
        ),
        desc(
            "openpaintr.curves",
            "curves",
            "adjustments.curves",
            &["Ctrl+Shift+M"],
            &["Ctrl+M"],
            DialogKind::Native(NativeDialog::Curves),
            35,
        ),
        desc(
            "openpaintr.exposure",
            "exposure",
            "adjustments.exposure",
            &[],
            &[],
            DialogKind::Schema,
            40,
        ),
        desc(
            "openpaintr.hue_saturation",
            "hue-saturation",
            "adjustments.hue_saturation",
            &["Ctrl+Shift+U"],
            &["Ctrl+U"],
            DialogKind::Schema,
            50,
        ),
        desc(
            "openpaintr.invert_alpha",
            "invert-alpha",
            "adjustments.invert_alpha",
            &["Ctrl+Alt+I"],
            &[],
            DialogKind::None,
            60,
        ),
        desc(
            "openpaintr.invert_colors",
            "invert-colors",
            "adjustments.invert_colors",
            &["Ctrl+Shift+I"],
            &["Ctrl+I"],
            DialogKind::None,
            70,
        ),
        desc(
            "openpaintr.levels",
            "levels",
            "adjustments.levels",
            &["Ctrl+L"],
            &["Ctrl+L"],
            DialogKind::Native(NativeDialog::Levels),
            80,
        ),
        desc(
            "openpaintr.posterize",
            "posterize",
            "adjustments.posterize",
            &["Ctrl+Shift+P"],
            &[],
            DialogKind::Schema,
            90,
        ),
        desc(
            "openpaintr.sepia",
            "sepia",
            "adjustments.sepia",
            &["Ctrl+Shift+E"],
            &[],
            DialogKind::Schema,
            100,
        ),
        desc(
            "openpaintr.temperature_tint",
            "temperature-tint",
            "adjustments.temperature_tint",
            &[],
            &[],
            DialogKind::Schema,
            110,
        ),
    ];
    assert_eq!(actual, expected);
}

#[test]
fn builtin_registry_has_no_effects() {
    let registry = Registry::builtin();
    assert_eq!(registry.of_kind(OperationKind::Effect).count(), 0);
    assert_eq!(
        registry.of_kind(OperationKind::Adjustment).count(),
        registry.entries().count()
    );
}
