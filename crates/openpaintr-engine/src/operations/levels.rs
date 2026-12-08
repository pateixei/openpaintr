//! Levels: each channel's input range is stretched to an output range, with a
//! gamma between them. The arithmetic is in single precision, in the order that
//! reproduces the files Paint.NET 5.2 wrote.

use std::io;

use openpaintr_core::{CancelToken, Pixel, math};

use super::{
    auto_level::{Histogram, auto_limits, count},
    host::{OperationContext, TileView},
    registry::{Operation, OperationDescriptor},
    schema::{ControlKind, ControlSpec, ParamBag, ParamValue, UiNode, UiSchema},
};
use crate::selection::Selection;

/// The channels Levels adjusts, as they begin its parameter keys.
pub const CHANNELS: [&str; 3] = ["red", "green", "blue"];

pub const MIN_GAMMA: f32 = 0.1;
pub const MAX_GAMMA: f32 = 10.0;

/// The settings of one channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelLevels {
    /// Values up to this one become `output_low`.
    pub input_low: u8,
    /// Values from this one up become `output_high`.
    pub input_high: u8,
    /// The exponent applied between the limits: below 1 brightens.
    pub gamma: f32,
    pub output_low: u8,
    pub output_high: u8,
}

impl Default for ChannelLevels {
    fn default() -> Self {
        Self {
            input_low: 0,
            input_high: 255,
            gamma: 1.0,
            output_low: 0,
            output_high: 255,
        }
    }
}

impl ChannelLevels {
    /// The settings the Auto button gives a channel with this histogram, which
    /// do what Auto-Level does; the defaults where that leaves it as it is.
    pub fn auto(histogram: &[u64; 256]) -> Self {
        auto_limits(histogram).map_or_else(Self::default, |(input_low, input_high, gamma)| Self {
            input_low,
            input_high,
            gamma: gamma as f32,
            ..Self::default()
        })
    }

    /// The input limits at least one level apart and the output limits in order.
    pub fn ordered(self) -> Self {
        let input_low = self.input_low.min(254);
        Self {
            input_low,
            input_high: self.input_high.max(input_low + 1),
            output_high: self.output_high.max(self.output_low),
            ..self
        }
    }

    pub fn table(self) -> [u8; 256] {
        let levels = self.ordered();
        let scale = 1.0 / f32::from(levels.input_high - levels.input_low);
        let output_low = f32::from(levels.output_low) / 255.0;
        let output_range = f32::from(levels.output_high) / 255.0 - output_low;
        std::array::from_fn(|value| {
            let position = ((value as f32 - f32::from(levels.input_low)) * scale).clamp(0.0, 1.0);
            let out = output_low + output_range * math::powf_f32(position, levels.gamma);
            (out * 255.0).round_ties_even() as u8
        })
    }

    /// `channel`'s settings among `params`, ordered.
    pub fn read(params: &ParamBag, channel: &str) -> Self {
        let default = Self::default();
        let value = |name: &str, default: u8| {
            params
                .int(&format!("{channel}_{name}"))
                .map_or(default, |value| value.clamp(0, 255) as u8)
        };
        Self {
            input_low: value("input_low", default.input_low),
            input_high: value("input_high", default.input_high),
            gamma: params
                .float(&format!("{channel}_gamma"))
                .unwrap_or(default.gamma),
            output_low: value("output_low", default.output_low),
            output_high: value("output_high", default.output_high),
        }
        .ordered()
    }

    /// Writes these settings as `channel`'s parameters.
    pub fn write(self, params: &mut ParamBag, channel: &str) {
        let mut set = |name: &str, value| params.set(format!("{channel}_{name}"), value);
        set("input_low", ParamValue::Int(self.input_low.into()));
        set("input_high", ParamValue::Int(self.input_high.into()));
        set("gamma", ParamValue::Float(self.gamma));
        set("output_low", ParamValue::Int(self.output_low.into()));
        set("output_high", ParamValue::Int(self.output_high.into()));
    }
}

/// The counts of each channel's values among the pixels of `source` that
/// Levels would change: those the selection covers at all.
pub fn histogram(
    ctx: &OperationContext,
    source: &[Pixel],
    selection: Option<&Selection>,
) -> Histogram {
    let mut histogram = [[0; 256]; 3];
    if let Some((first, last)) = ctx.area() {
        for y in first.1..=last.1 {
            let row = y as usize * ctx.size.0 as usize;
            for x in first.0..=last.0 {
                if selection.is_none_or(|selection| selection.coverage_u8((x, y)) > 0)
                    && let Some(&pixel) = source.get(row + x as usize)
                {
                    count(&mut histogram, pixel);
                }
            }
        }
    }
    histogram
}

pub(super) fn schema() -> UiSchema {
    let nodes = CHANNELS
        .iter()
        .map(|&channel| {
            let int = |name: &str, min, max, default| {
                control(channel, name, ControlKind::Int { min, max, default })
            };
            UiNode::Section {
                title_key: channel.into(),
                children: vec![
                    int("input_low", 0, 254, 0),
                    int("input_high", 1, 255, 255),
                    control(
                        channel,
                        "gamma",
                        ControlKind::Float {
                            min: MIN_GAMMA,
                            max: MAX_GAMMA,
                            default: 1.0,
                            decimals: 2,
                        },
                    ),
                    int("output_low", 0, 255, 0),
                    int("output_high", 0, 255, 255),
                ],
            }
        })
        .collect();
    UiSchema { nodes }
}

fn control(channel: &str, name: &str, kind: ControlKind) -> UiNode {
    UiNode::Control(ControlSpec {
        key: format!("{channel}_{name}").into(),
        label_key: format!("levels-{}", name.replace('_', "-")).into(),
        enabled_if: None,
        kind,
    })
}

pub(super) struct Levels {
    pub(super) descriptor: OperationDescriptor,
    pub(super) schema: UiSchema,
}

impl Operation for Levels {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    /// Complete parameters, with each channel's limits in order.
    fn validate(
        &self,
        _: &OperationContext,
        params: &ParamBag,
        _cancel: &CancelToken,
    ) -> io::Result<ParamBag> {
        let mut valid = self.schema.validate(params)?;
        for channel in CHANNELS {
            ChannelLevels::read(&valid, channel).write(&mut valid, channel);
        }
        Ok(valid)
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
        let tables = CHANNELS.map(|channel| ChannelLevels::read(params, channel).table());
        for (out, &Pixel([r, g, b, a])) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([
                tables[0][usize::from(r)],
                tables[1][usize::from(g)],
                tables[2][usize::from(b)],
                a,
            ]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use openpaintr_core::Document;

    use super::*;
    use crate::{
        editor::Editor,
        operations::{Registry, adjustments::tests::fixture, apply_to_editor},
        selection::Shape,
    };

    /// The gamma Paint.NET's dialog holds when `gamma` is typed: it keeps the
    /// output's middle handle on a whole level, `middle` of `range`.
    fn held_gamma(middle: u16, range: u16) -> f32 {
        (f64::from(middle) / f64::from(range)).log(0.5) as f32
    }

    #[test]
    fn matches_paint_net_exactly() {
        let source = fixture("cube.png");
        let levels = |input_low, input_high, gamma, output_low, output_high| ChannelLevels {
            input_low,
            input_high,
            gamma,
            output_low,
            output_high,
        };
        for (name, settings) in [
            ("in-low", levels(30, 255, 1.0, 0, 255)),
            ("in-high", levels(0, 200, 1.0, 0, 255)),
            ("out-low", levels(0, 255, 1.0, 40, 255)),
            ("out-high", levels(0, 255, 1.0, 0, 200)),
            // Typed 0.50.
            ("gamma", levels(0, 255, held_gamma(180, 255), 0, 255)),
            // Typed 1.40 while the output range was 0 to 230.
            ("combined", levels(20, 220, held_gamma(87, 230), 30, 230)),
        ] {
            let table = settings.table();
            let expected = fixture(&format!("levels-{name}-cube-pdn52.png"));
            assert_eq!(expected.len(), source.len(), "{name}: size");
            for (index, (pixel, want)) in source.iter().zip(&expected).enumerate() {
                // Some files have a stray mark that the trial painted.
                let (x, y) = (index % 512, index / 512);
                if (386..=388).contains(&x) && (264..=266).contains(&y) {
                    continue;
                }
                let Pixel([r, g, b, a]) = *pixel;
                let [r, g, b] = [r, g, b].map(|v| table[usize::from(v)]);
                assert_eq!(
                    Pixel([r, g, b, a]),
                    *want,
                    "{name}: pixel ({x}, {y}) {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn limits_that_cross_are_put_in_order() -> io::Result<()> {
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.levels").expect("registered");
        let params = ParamBag::new()
            .with("red_input_low", ParamValue::Int(200))
            .with("red_input_high", ParamValue::Int(100))
            .with("red_output_low", ParamValue::Int(90))
            .with("red_output_high", ParamValue::Int(10));
        let ctx = OperationContext {
            size: (1, 1),
            dpi_x: 96.0,
            dpi_y: 96.0,
            primary: Pixel::default(),
            secondary: Pixel::default(),
            selection_bounds: None,
            seed: 0,
        };
        let valid = entry.validate(&ctx, &params, &CancelToken::default())?;
        let red = ChannelLevels::read(&valid, "red");
        assert_eq!((red.input_low, red.input_high), (200, 201));
        assert_eq!((red.output_low, red.output_high), (90, 90));
        assert_eq!(valid.int("red_input_high"), Some(201));
        Ok(())
    }

    #[test]
    fn each_channel_follows_its_own_settings_as_one_entry() -> io::Result<()> {
        let mut document = Document::new(300, 2)?;
        document
            .layer_pixels_mut(0)?
            .fill(Pixel([100, 100, 100, 200]));
        let mut editor = Editor::new(document);
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.levels").expect("registered");
        let params = ParamBag::new()
            .with("red_input_low", ParamValue::Int(100))
            .with("blue_output_low", ParamValue::Int(255));
        apply_to_editor(
            &mut editor,
            entry.as_ref(),
            (Pixel::default(), Pixel::default(), 0),
            &params,
            &CancelToken::default(),
        )?;
        assert!(
            editor
                .active_pixels()?
                .iter()
                .all(|&pixel| pixel == Pixel([0, 100, 255, 200]))
        );
        assert_eq!(editor.history().collect::<Vec<_>>(), ["levels"]);
        Ok(())
    }

    /// The dialog counts its histogram apart from the host's reduction: under a
    /// soft selection both must lead to what Auto-Level does.
    #[test]
    fn auto_under_a_selection_does_what_auto_level_does() -> io::Result<()> {
        let source: Vec<Pixel> = (0..300 * 40)
            .map(|index: usize| {
                let (x, y) = (index % 300, index / 300);
                Pixel([(x % 200) as u8, (y * 5) as u8, (x / 2 + y) as u8, 255])
            })
            .collect();
        let registry = Registry::builtin();
        let run = |id: &str, params: &dyn Fn(&Editor) -> ParamBag| -> io::Result<Vec<Pixel>> {
            let mut document = Document::new(300, 40)?;
            document.layer_pixels_mut(0)?.copy_from_slice(&source);
            let mut editor = Editor::new(document);
            editor.selection = Some(Selection::new(Shape::Ellipse, (3, 2), (290, 37)));
            let params = params(&editor);
            apply_to_editor(
                &mut editor,
                registry.get(id).expect("registered").as_ref(),
                (Pixel::default(), Pixel::default(), 0),
                &params,
                &CancelToken::default(),
            )?;
            Ok(editor.active_pixels()?.to_vec())
        };
        let auto_level = run("openpaintr.auto_level", &|_| ParamBag::new())?;
        let levels = run("openpaintr.levels", &|editor| {
            let ctx = OperationContext::for_editor(editor, Pixel::default(), Pixel::default(), 0);
            let pixels = editor.active_pixels().expect("layer");
            let counts = histogram(&ctx, pixels, editor.selection.as_ref());
            let mut params = ParamBag::new();
            for (channel, counts) in CHANNELS.iter().zip(&counts) {
                ChannelLevels::auto(counts).write(&mut params, channel);
            }
            params
        })?;
        assert_ne!(auto_level, source);
        assert!(auto_level == levels);
        Ok(())
    }

    #[test]
    fn the_histogram_counts_the_selected_pixels() -> io::Result<()> {
        let mut document = Document::new(8, 8)?;
        document.layer_pixels_mut(0)?.fill(Pixel([1, 2, 3, 255]));
        let selection = Selection::new(Shape::Rectangle, (2, 2), (4, 5));
        let mut editor = Editor::new(document);
        editor.selection = Some(selection);
        let ctx = OperationContext::for_editor(&editor, Pixel::default(), Pixel::default(), 0);
        let counts = histogram(&ctx, editor.active_pixels()?, editor.selection.as_ref());
        assert_eq!((counts[0][1], counts[1][2], counts[2][3]), (12, 12, 12));
        assert_eq!(counts[0].iter().sum::<u64>(), 12);
        Ok(())
    }
}
