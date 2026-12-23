//! The entries of the registry and the providers that add them.

use std::{io, sync::Arc};

use openpaintr_core::{CancelToken, Pixel};

use super::{
    host::{OperationContext, RenderPlan, SourceRect, TileView},
    schema::{ParamBag, Text, UiSchema},
};
use crate::engine_messages::{
    DUPLICATE_OPERATION, INVALID_OPERATION, RESERVED_OPERATION_ID, invalid_input,
};

/// Identifiers that start with this belong to OpenPaintR's own entries.
pub const NATIVE_PREFIX: &str = "openpaintr.";

/// Stable identifier of an entry, also its key for Repeat.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperationId(Text);

impl OperationId {
    pub const fn native(id: &'static str) -> Self {
        Self(Text::Borrowed(id))
    }

    pub fn new(id: impl Into<Text>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Adjustment,
    Effect,
}

/// What choosing the entry in a menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    /// Nothing: the entry applies at once.
    None,
    /// The dialog that the interface draws from the schema.
    Schema,
    /// A dialog of its own, for controls the schema cannot express.
    Native(NativeDialog),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeDialog {
    Levels,
    Curves,
}

/// Default bindings of the entry's action in each shortcut profile, written as
/// the shortcut system writes them (`"Ctrl+Shift+I"`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefaultShortcuts {
    pub paint_net: Vec<Text>,
    pub adobe: Vec<Text>,
}

/// What the menus, the shortcuts, and the command line know about an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationDescriptor {
    pub id: OperationId,
    /// Translation key of the menu label, also the label of its history entry.
    pub label_key: Text,
    pub kind: OperationKind,
    /// Translation key of the submenu; effects always have one.
    pub category_key: Option<Text>,
    /// Stable action identifier in the shortcut system.
    pub shortcut_action: Option<Text>,
    pub shortcuts: DefaultShortcuts,
    pub dialog: DialogKind,
    pub supports_repeat: bool,
    pub order: u32,
}

/// One entry: its descriptor, parameters, and execution.
pub trait Operation: Send + Sync {
    fn descriptor(&self) -> &OperationDescriptor;

    fn schema(&self) -> &UiSchema;

    /// A complete and valid set of parameters, or an error.
    fn validate(
        &self,
        _ctx: &OperationContext,
        params: &ParamBag,
        _cancel: &CancelToken,
    ) -> io::Result<ParamBag> {
        self.schema().validate(params)
    }

    /// How tiles are read: the halo around each one and how the canvas edge is
    /// extended.
    fn plan(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        _cancel: &CancelToken,
    ) -> io::Result<RenderPlan> {
        Ok(RenderPlan::default())
    }

    /// The optional global reduction over the source pixels, such as a histogram.
    fn reduction(&self) -> Option<&dyn Reduction> {
        None
    }

    /// Source rectangles in document coordinates needed beyond the halo.
    fn source_regions(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        _origin: crate::selection::Point,
        _size: crate::selection::Point,
        _halo: u32,
        _cancel: &CancelToken,
    ) -> io::Result<Vec<SourceRect>> {
        Ok(Vec::new())
    }

    /// Optional parameter-only precomputation run once per render when
    /// [`Self::reduction`] is `None` (for example, lookup tables). Passed to
    /// [`Self::render_tile`] as `reduction`.
    fn precompute(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
    ) -> io::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    /// Writes the result for `src`'s output area into `out`, row by row.
    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        reduction: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        cancel: &CancelToken,
    ) -> io::Result<()>;

    /// Writes the result for one ordered strip into `out` and returns the carry
    /// bytes passed to the next strip.
    #[allow(clippy::too_many_arguments)]
    fn render_strip(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        _reduction: Option<&[u8]>,
        _src: &TileView<'_>,
        _carry: Option<&[u8]>,
        _out: &mut [Pixel],
        _cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        Err(invalid_input(INVALID_OPERATION))
    }
}

/// A reduction runs over every tile, then once over the tiles' results. Its
/// results are opaque bytes, so that every provider passes through the same host.
pub trait Reduction: Send + Sync {
    /// `coverage` holds the selection's coverage of each pixel of the tile's
    /// output area, row by row, or is `None` without a selection.
    fn reduce_tile(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        src: &TileView<'_>,
        coverage: Option<&[u8]>,
        cancel: &CancelToken,
    ) -> io::Result<Vec<u8>>;

    fn finish(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        partials: Vec<Vec<u8>>,
        cancel: &CancelToken,
    ) -> io::Result<Vec<u8>>;
}

/// A source of entries: the native adjustments, or installed packages.
pub trait OperationProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>>;
}

/// Whether a provider is OpenPaintR's own, which may use the reserved prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Native,
    External,
}

/// Every entry, sorted by `(order, registration index)`.
#[derive(Clone, Default)]
pub struct Registry {
    entries: Vec<Arc<dyn Operation>>,
}

impl Registry {
    /// A registry with OpenPaintR's own entries.
    pub fn builtin() -> Self {
        let mut registry = Self::default();
        let rejected = registry.add(&super::native::Adjustments, Origin::Native);
        debug_assert!(rejected.is_empty(), "native entries collide");
        registry
    }

    /// Builds a registry starting from [`Self::builtin`] and adding each
    /// provider in order, returning the registry and every refused entry.
    pub fn from_providers(
        providers: &[(&dyn OperationProvider, Origin)],
    ) -> (Registry, Vec<(OperationId, io::Error)>) {
        let mut registry = Self::builtin();
        let mut rejected = Vec::new();
        for &(provider, origin) in providers {
            rejected.extend(registry.add(provider, origin));
        }
        (registry, rejected)
    }

    /// Adds a provider's entries and returns those refused, with the reason: a
    /// reserved or registered identifier, or a schema that fails its check.
    pub fn add(
        &mut self,
        provider: &dyn OperationProvider,
        origin: Origin,
    ) -> Vec<(OperationId, io::Error)> {
        let mut rejected = Vec::new();
        for entry in provider.entries() {
            let descriptor = entry.descriptor();
            let id = descriptor.id.clone();
            let valid_effect = descriptor.kind != OperationKind::Effect
                || (origin == Origin::External
                    && descriptor
                        .category_key
                        .as_ref()
                        .is_some_and(|key| !key.trim().is_empty()));
            if id.as_str().is_empty() || !valid_effect {
                rejected.push((id, invalid_input(INVALID_OPERATION)));
            } else if origin == Origin::External && id.as_str().starts_with(NATIVE_PREFIX) {
                rejected.push((id, invalid_input(RESERVED_OPERATION_ID)));
            } else if self.get(id.as_str()).is_some() {
                rejected.push((id, invalid_input(DUPLICATE_OPERATION)));
            } else if let Err(error) = entry.schema().check() {
                rejected.push((id, error));
            } else {
                self.entries.push(entry);
            }
        }
        self.entries.sort_by_key(|entry| entry.descriptor().order);
        rejected
    }

    pub fn get(&self, id: &str) -> Option<&Arc<dyn Operation>> {
        self.entries
            .iter()
            .find(|entry| entry.descriptor().id.as_str() == id)
    }

    pub fn entries(&self) -> impl Iterator<Item = &Arc<dyn Operation>> {
        self.entries.iter()
    }

    pub fn of_kind(&self, kind: OperationKind) -> impl Iterator<Item = &Arc<dyn Operation>> {
        self.entries
            .iter()
            .filter(move |entry| entry.descriptor().kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(OperationDescriptor, UiSchema);

    impl Operation for Fixed {
        fn descriptor(&self) -> &OperationDescriptor {
            &self.0
        }

        fn schema(&self) -> &UiSchema {
            &self.1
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

    struct Provider(Vec<&'static str>);

    impl OperationProvider for Provider {
        fn entries(&self) -> Vec<Arc<dyn Operation>> {
            self.0
                .iter()
                .map(|id| -> Arc<dyn Operation> {
                    Arc::new(Fixed(
                        OperationDescriptor {
                            id: OperationId::native(id),
                            label_key: "test".into(),
                            kind: OperationKind::Effect,
                            category_key: Some("test".into()),
                            shortcut_action: None,
                            shortcuts: DefaultShortcuts::default(),
                            dialog: DialogKind::Schema,
                            supports_repeat: true,
                            order: 0,
                        },
                        UiSchema::default(),
                    ))
                })
                .collect()
        }
    }

    #[test]
    fn builtin_entries_are_adjustments_in_menu_order() {
        let registry = Registry::builtin();
        let ids: Vec<_> = registry
            .of_kind(OperationKind::Adjustment)
            .map(|entry| entry.descriptor().id.as_str().to_owned())
            .collect();
        assert_eq!(
            ids,
            [
                "openpaintr.auto_level",
                "openpaintr.black_and_white",
                "openpaintr.brightness_contrast",
                "openpaintr.curves",
                "openpaintr.exposure",
                "openpaintr.hue_saturation",
                "openpaintr.invert_alpha",
                "openpaintr.invert_colors",
                "openpaintr.levels",
                "openpaintr.posterize",
                "openpaintr.sepia",
                "openpaintr.temperature_tint",
            ]
        );
        assert_eq!(registry.of_kind(OperationKind::Effect).count(), 0);
    }

    #[test]
    fn external_entries_cannot_take_reserved_or_registered_identifiers() {
        let mut registry = Registry::builtin();
        let rejected = registry.add(
            &Provider(vec![
                "openpaintr.blur",
                "com.example.blur",
                "com.example.blur",
            ]),
            Origin::External,
        );
        let ids: Vec<_> = rejected.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["openpaintr.blur", "com.example.blur"]);
        assert!(registry.get("com.example.blur").is_some());
        assert_eq!(registry.of_kind(OperationKind::Effect).count(), 1);
    }

    #[test]
    fn add_rejects_empty_ids_uncategorized_effects_and_invalid_schemas() {
        struct Custom(Vec<(OperationDescriptor, UiSchema)>);
        impl OperationProvider for Custom {
            fn entries(&self) -> Vec<Arc<dyn Operation>> {
                self.0
                    .iter()
                    .map(|(desc, schema)| -> Arc<dyn Operation> {
                        Arc::new(Fixed(desc.clone(), schema.clone()))
                    })
                    .collect()
            }
        }

        let base = |id: &'static str, kind, category: Option<&'static str>| OperationDescriptor {
            id: OperationId::native(id),
            label_key: "test".into(),
            kind,
            category_key: category.map(Into::into),
            shortcut_action: None,
            shortcuts: DefaultShortcuts::default(),
            dialog: DialogKind::Schema,
            supports_repeat: true,
            order: 0,
        };
        let bad_schema = UiSchema {
            nodes: vec![crate::operations::UiNode::Control(
                crate::operations::ControlSpec {
                    key: "k".into(),
                    label_key: "k".into(),
                    enabled_if: Some(("k".into(), crate::operations::ParamValue::Bool(true))),
                    kind: crate::operations::ControlKind::Checkbox { default: false },
                },
            )],
        };
        let mut registry = Registry::builtin();
        let rejected = registry.add(
            &Custom(vec![
                (
                    base("", OperationKind::Effect, Some("cat")),
                    UiSchema::default(),
                ),
                (
                    base("com.example.native_effect", OperationKind::Effect, None),
                    UiSchema::default(),
                ),
                (
                    base("com.example.bad_schema", OperationKind::Adjustment, None),
                    bad_schema,
                ),
            ]),
            Origin::External,
        );
        let ids: Vec<_> = rejected.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            ["", "com.example.native_effect", "com.example.bad_schema"]
        );
    }

    #[test]
    fn entries_sort_by_order_then_registration_order() {
        struct Ordered(Vec<(&'static str, u32)>);
        impl OperationProvider for Ordered {
            fn entries(&self) -> Vec<Arc<dyn Operation>> {
                self.0
                    .iter()
                    .map(|&(id, order)| -> Arc<dyn Operation> {
                        Arc::new(Fixed(
                            OperationDescriptor {
                                id: OperationId::new(id),
                                label_key: "test".into(),
                                kind: OperationKind::Adjustment,
                                category_key: None,
                                shortcut_action: None,
                                shortcuts: DefaultShortcuts::default(),
                                dialog: DialogKind::Schema,
                                supports_repeat: true,
                                order,
                            },
                            UiSchema::default(),
                        ))
                    })
                    .collect()
            }
        }

        let mut registry = Registry::builtin();
        assert!(
            registry
                .add(
                    &Ordered(vec![
                        ("com.example.early", 5),
                        ("com.example.tie_a", 20),
                        ("com.example.tie_b", 20),
                    ]),
                    Origin::External,
                )
                .is_empty()
        );
        assert!(
            registry
                .add(&Ordered(vec![("com.example.tie_c", 20)]), Origin::External)
                .is_empty()
        );

        let ids: Vec<_> = registry
            .entries()
            .map(|entry| entry.descriptor().id.as_str())
            .collect();
        assert_eq!(
            &ids[..7],
            &[
                "com.example.early",
                "openpaintr.auto_level",
                "openpaintr.black_and_white",
                "com.example.tie_a",
                "com.example.tie_b",
                "com.example.tie_c",
                "openpaintr.brightness_contrast",
            ]
        );
    }
}
