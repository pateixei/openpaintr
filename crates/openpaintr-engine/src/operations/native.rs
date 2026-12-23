//! OpenPaintR's own adjustments, the first provider of the registry. Their
//! algorithms are in [`super::adjustments`].

use std::{io, sync::Arc};

use openpaintr_core::{CancelToken, Pixel};

use super::{
    adjustments,
    auto_level::AutoLevel,
    curves::{self, Curves},
    host::{OperationContext, TileView},
    levels::{self, Levels},
    registry::{
        DefaultShortcuts, DialogKind, NATIVE_PREFIX, NativeDialog, Operation, OperationDescriptor,
        OperationId, OperationKind, OperationProvider,
    },
    schema::{ControlKind, ControlSpec, ParamBag, ParamValue, Text, UiNode, UiSchema},
};

/// The native adjustments, in Paint.NET 5.2's menu order.
pub struct Adjustments;

impl OperationProvider for Adjustments {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![
            Arc::new(AutoLevel {
                descriptor: Info::direct(
                    "auto_level",
                    "auto-level",
                    10,
                    ["Ctrl+Shift+L"],
                    ["Ctrl+Shift+L"],
                )
                .descriptor(),
                schema: UiSchema::default(),
            }),
            Arc::new(Adjustment::new(
                Info::direct(
                    "black_and_white",
                    "black-and-white",
                    20,
                    ["Ctrl+Shift+G"],
                    ["Ctrl+Alt+Shift+B"],
                ),
                UiSchema::default(),
                |_, src, out| map(src, out, adjustments::black_and_white),
            )),
            Arc::new(Adjustment::new(
                Info::dialog(
                    "brightness_contrast",
                    "brightness-contrast",
                    30,
                    ["Ctrl+Shift+T"],
                    [],
                ),
                UiSchema {
                    nodes: vec![
                        int("brightness", "brightness", -100, 100, 0),
                        int("contrast", "contrast", -100, 100, 0),
                    ],
                },
                |params, src, out| {
                    let brightness = params.int("brightness").unwrap_or(0);
                    let contrast = params.int("contrast").unwrap_or(0);
                    map(src, out, |p| {
                        adjustments::brightness_contrast(p, brightness, contrast)
                    });
                },
            )),
            Arc::new(Curves {
                descriptor: Info::native(
                    "curves",
                    "curves",
                    35,
                    NativeDialog::Curves,
                    ["Ctrl+Shift+M"],
                    ["Ctrl+M"],
                )
                .descriptor(),
                schema: curves::schema(),
            }),
            Arc::new(Adjustment::new(
                Info::dialog("exposure", "exposure", 40, [], []),
                UiSchema {
                    nodes: vec![int("exposure", "", -200, 200, 0)],
                },
                |params, src, out| {
                    let stops = f64::from(params.int("exposure").unwrap_or(0)) / 100.0;
                    let table = adjustments::exposure_table(stops);
                    map(src, out, |p| adjustments::exposure(p, &table));
                },
            )),
            Arc::new(Adjustment::new(
                Info::dialog(
                    "hue_saturation",
                    "hue-saturation",
                    50,
                    ["Ctrl+Shift+U"],
                    ["Ctrl+U"],
                ),
                UiSchema {
                    nodes: vec![
                        int("hue", "hue", -180, 180, 0),
                        int("saturation", "saturation", 0, 200, 100),
                        int("lightness", "lightness", -100, 100, 0),
                    ],
                },
                |params, src, out| {
                    let hue = params.int("hue").unwrap_or(0);
                    let saturation = params.int("saturation").unwrap_or(100);
                    let lightness = params.int("lightness").unwrap_or(0);
                    map(src, out, |p| {
                        adjustments::hue_saturation(p, hue, saturation, lightness)
                    });
                },
            )),
            Arc::new(Adjustment::new(
                Info::direct("invert_alpha", "invert-alpha", 60, ["Ctrl+Alt+I"], []),
                UiSchema::default(),
                |_, src, out| map(src, out, adjustments::invert_alpha),
            )),
            Arc::new(Adjustment::new(
                Info::direct(
                    "invert_colors",
                    "invert-colors",
                    70,
                    ["Ctrl+Shift+I"],
                    ["Ctrl+I"],
                ),
                UiSchema::default(),
                |_, src, out| map(src, out, adjustments::invert_colors),
            )),
            Arc::new(Levels {
                descriptor: Info::native(
                    "levels",
                    "levels",
                    80,
                    NativeDialog::Levels,
                    ["Ctrl+L"],
                    ["Ctrl+L"],
                )
                .descriptor(),
                schema: levels::schema(),
            }),
            Arc::new(Adjustment::new(
                Info::dialog("posterize", "posterize", 90, ["Ctrl+Shift+P"], []),
                posterize_schema(),
                |params, src, out| {
                    let tables = POSTERIZE_CHANNELS.map(|(channel, on_key)| {
                        let on = params.bool(on_key).unwrap_or(true);
                        let levels = params.int(channel).unwrap_or(16);
                        on.then(|| adjustments::posterize_table(levels as u32))
                    });
                    map(src, out, |Pixel(c)| {
                        Pixel(std::array::from_fn(|i| match &tables[i] {
                            Some(table) => table[usize::from(c[i])],
                            None => c[i],
                        }))
                    });
                },
            )),
            Arc::new(Adjustment::new(
                Info::dialog("sepia", "sepia", 100, ["Ctrl+Shift+E"], []),
                UiSchema {
                    nodes: vec![int("intensity", "intensity", 0, 100, 50)],
                },
                |params, src, out| {
                    let intensity = f64::from(params.int("intensity").unwrap_or(50)) / 100.0;
                    map(src, out, |p| adjustments::sepia(p, intensity));
                },
            )),
            Arc::new(Adjustment::new(
                Info::dialog("temperature_tint", "temperature-tint", 110, [], []),
                UiSchema {
                    nodes: vec![
                        int("temperature", "temperature", -100, 100, 0),
                        int("tint", "tint", -100, 100, 0),
                    ],
                },
                |params, src, out| {
                    let gains = adjustments::temperature_tint_gains(
                        params.int("temperature").unwrap_or(0),
                        params.int("tint").unwrap_or(0),
                    );
                    map(src, out, |p| adjustments::temperature_tint(p, gains));
                },
            )),
        ]
    }
}

/// Applies `map` to every pixel of a tile; generic, so that it is inlined.
fn map(src: &TileView<'_>, out: &mut [Pixel], map: impl Fn(Pixel) -> Pixel) {
    for (out, &pixel) in out.iter_mut().zip(src.pixels) {
        *out = map(pixel);
    }
}

const POSTERIZE_CHANNELS: [(&str, &str); 4] = [
    ("red", "red_on"),
    ("green", "green_on"),
    ("blue", "blue_on"),
    ("alpha", "alpha_on"),
];

/// Each channel's checkbox and number of levels, linked by default.
fn posterize_schema() -> UiSchema {
    let children = POSTERIZE_CHANNELS
        .iter()
        .flat_map(|&(channel, on_key)| {
            let on: Text = on_key.into();
            [
                UiNode::Control(ControlSpec {
                    key: on.clone(),
                    label_key: channel.into(),
                    enabled_if: None,
                    kind: ControlKind::Checkbox { default: true },
                }),
                UiNode::Control(ControlSpec {
                    key: channel.into(),
                    label_key: "".into(),
                    enabled_if: Some((on, ParamValue::Bool(true))),
                    kind: ControlKind::Int {
                        min: 2,
                        max: 64,
                        default: 16,
                    },
                }),
            ]
        })
        .collect();
    UiSchema {
        nodes: vec![UiNode::Linked {
            toggle: ControlSpec {
                key: "linked".into(),
                label_key: "linked".into(),
                enabled_if: None,
                kind: ControlKind::Checkbox { default: true },
            },
            children,
        }],
    }
}

fn int(key: &'static str, label_key: &'static str, min: i32, max: i32, default: i32) -> UiNode {
    UiNode::Control(ControlSpec {
        key: key.into(),
        label_key: label_key.into(),
        enabled_if: None,
        kind: ControlKind::Int { min, max, default },
    })
}

/// What a native adjustment's descriptor holds: its identifier, label,
/// dialog, and default bindings in the Paint.NET and Adobe profiles.
struct Info {
    name: &'static str,
    label_key: &'static str,
    order: u32,
    dialog: DialogKind,
    paint_net: Vec<&'static str>,
    adobe: Vec<&'static str>,
}

impl Info {
    fn direct<const P: usize, const A: usize>(
        name: &'static str,
        label_key: &'static str,
        order: u32,
        paint_net: [&'static str; P],
        adobe: [&'static str; A],
    ) -> Self {
        Self {
            name,
            label_key,
            order,
            dialog: DialogKind::None,
            paint_net: paint_net.to_vec(),
            adobe: adobe.to_vec(),
        }
    }

    fn dialog<const P: usize, const A: usize>(
        name: &'static str,
        label_key: &'static str,
        order: u32,
        paint_net: [&'static str; P],
        adobe: [&'static str; A],
    ) -> Self {
        Self {
            dialog: DialogKind::Schema,
            ..Self::direct(name, label_key, order, paint_net, adobe)
        }
    }

    /// An entry whose dialog the interface draws for it alone.
    fn native<const P: usize, const A: usize>(
        name: &'static str,
        label_key: &'static str,
        order: u32,
        dialog: NativeDialog,
        paint_net: [&'static str; P],
        adobe: [&'static str; A],
    ) -> Self {
        Self {
            dialog: DialogKind::Native(dialog),
            ..Self::direct(name, label_key, order, paint_net, adobe)
        }
    }

    fn descriptor(self) -> OperationDescriptor {
        OperationDescriptor {
            id: OperationId::new(format!("{NATIVE_PREFIX}{}", self.name)),
            label_key: self.label_key.into(),
            kind: OperationKind::Adjustment,
            category_key: None,
            shortcut_action: Some(format!("adjustments.{}", self.name).into()),
            shortcuts: DefaultShortcuts {
                paint_net: self.paint_net.into_iter().map(Text::from).collect(),
                adobe: self.adobe.into_iter().map(Text::from).collect(),
            },
            dialog: self.dialog,
            supports_repeat: true,
            order: self.order,
        }
    }
}

/// A native adjustment: its descriptor, schema, and the function that renders
/// a tile from the parameters.
struct Adjustment<F> {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    render: F,
}

impl<F: Fn(&ParamBag, &TileView<'_>, &mut [Pixel]) + Send + Sync> Adjustment<F> {
    fn new(info: Info, schema: UiSchema, render: F) -> Self {
        Self {
            descriptor: info.descriptor(),
            schema,
            render,
        }
    }
}

impl<F: Fn(&ParamBag, &TileView<'_>, &mut [Pixel]) + Send + Sync> Operation for Adjustment<F> {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        params: &ParamBag,
        _: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        (self.render)(params, src, out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use openpaintr_core::{CancelToken, Document};

    use super::*;
    use crate::{
        editor::Editor,
        operations::{host::apply_to_editor, registry::Registry},
        selection::{Selection, Shape},
    };

    #[test]
    fn invert_colors_applies_inside_the_selection_as_one_undoable_entry() -> io::Result<()> {
        let mut document = Document::new(8, 8)?;
        let red = Pixel([255, 0, 0, 255]);
        document.layer_pixels_mut(0)?.fill(red);
        let mut editor = Editor::new(document);
        editor.selection = Some(Selection::new(Shape::Rectangle, (2, 2), (4, 4)));
        let registry = Registry::builtin();
        let entry = registry
            .get("openpaintr.invert_colors")
            .expect("registered");
        apply_to_editor(
            &mut editor,
            entry.as_ref(),
            (red, red, 0),
            &ParamBag::new(),
            &CancelToken::default(),
        )?;
        let pixels = editor.active_pixels()?;
        assert_eq!(pixels[3 * 8 + 3], Pixel([0, 255, 255, 255]));
        assert_eq!(pixels[0], red);
        assert_eq!(editor.history().collect::<Vec<_>>(), ["invert-colors"]);
        editor.undo()?;
        assert!(editor.active_pixels()?.iter().all(|&pixel| pixel == red));
        Ok(())
    }

    #[test]
    fn invert_alpha_twice_restores_the_color_of_transparent_pixels() -> io::Result<()> {
        let mut document = Document::new(3, 2)?;
        let pixels = [Pixel([9, 80, 200, 255]), Pixel([30, 40, 50, 0])];
        document.layer_pixels_mut(0)?[..2].copy_from_slice(&pixels);
        let mut editor = Editor::new(document);
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.invert_alpha").expect("registered");
        for _ in 0..2 {
            apply_to_editor(
                &mut editor,
                entry.as_ref(),
                (Pixel::default(), Pixel::default(), 0),
                &ParamBag::new(),
                &CancelToken::default(),
            )?;
        }
        assert_eq!(editor.active_pixels()?[..2], pixels);
        Ok(())
    }
}
