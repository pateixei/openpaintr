//! The controls of the Levels dialog: the histograms before and after, the
//! channels the controls edit, and each one's input range, gamma, and output
//! range. They edit the entry's parameters; the engine does the rest.

use eframe::egui;

use super::{
    i18n::text as tr,
    operations::{
        ParamBag,
        auto_level::Histogram,
        levels::{CHANNELS, ChannelLevels, MAX_GAMMA, MIN_GAMMA},
    },
};

const HISTOGRAM_SIZE: egui::Vec2 = egui::vec2(256.0, 110.0);
const COLORS: [egui::Color32; 3] = [
    egui::Color32::from_rgb(220, 50, 47),
    egui::Color32::from_rgb(60, 170, 60),
    egui::Color32::from_rgb(50, 100, 230),
];

/// What the Levels dialog holds besides the entry's parameters.
pub struct LevelsState {
    /// The layer's histogram where Levels would change it.
    histogram: Histogram,
    /// The channels that the controls edit.
    channels: [bool; 3],
    /// Cached output histogram for the last observed channel levels.
    cached_output: Option<([ChannelLevels; 3], Histogram)>,
}

impl LevelsState {
    pub fn new(histogram: Histogram) -> Self {
        Self {
            histogram,
            channels: [true; 3],
            cached_output: None,
        }
    }

    /// Sets every channel as the Auto button does.
    pub fn auto(&self, params: &mut ParamBag) {
        for (channel, histogram) in CHANNELS.iter().zip(&self.histogram) {
            ChannelLevels::auto(histogram).write(params, channel);
        }
    }

    /// The histogram the settings in `params` leave, cached while levels do not change.
    fn output(&mut self, params: &ParamBag) -> &Histogram {
        let key = CHANNELS.map(|channel| ChannelLevels::read(params, channel));
        let needs_recompute = self
            .cached_output
            .as_ref()
            .is_none_or(|(cached_key, _)| *cached_key != key);
        if needs_recompute {
            let mut output = [[0; 256]; 3];
            for ((levels, input), output) in key.iter().zip(&self.histogram).zip(&mut output) {
                let table = levels.table();
                for (&to, &count) in table.iter().zip(input) {
                    output[usize::from(to)] += count;
                }
            }
            self.cached_output = Some((key, output));
        }
        &self
            .cached_output
            .as_ref()
            .expect("cached output populated")
            .1
    }

    /// Draws the controls and returns whether a parameter changed.
    pub fn ui(&mut self, ui: &mut egui::Ui, params: &mut ParamBag) -> bool {
        ui.horizontal(|ui| {
            for (checked, channel) in self.channels.iter_mut().zip(CHANNELS) {
                ui.checkbox(checked, tr(channel));
            }
        });
        // The controls show the first checked channel and write what changes
        // to every checked one.
        let shown = self.channels.iter().position(|&checked| checked);
        let before = ChannelLevels::read(params, CHANNELS[shown.unwrap_or(0)]);
        let mut levels = before;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.label(tr("levels-input"));
                histogram(ui, &self.histogram, self.channels);
                ui.add_enabled_ui(shown.is_some(), |ui| {
                    limit(ui, "levels-input-high", &mut levels.input_high, 1);
                    ui.label(tr("levels-gamma"));
                    let mut gamma = levels.gamma;
                    let slider = egui::Slider::new(&mut gamma, MIN_GAMMA..=MAX_GAMMA)
                        .logarithmic(true)
                        // Shown with two decimals but not rounded to them, so
                        // that Auto's gamma survives being drawn.
                        .custom_formatter(|value, _| format!("{value:.2}"));
                    if ui.add(slider).changed() {
                        levels.gamma = gamma;
                    }
                    limit(ui, "levels-input-low", &mut levels.input_low, 0);
                });
            });
            // A separator as tall as the histograms: one left to fill the
            // row would take all the height there is, and the dialog would
            // grow on every frame.
            let gap = ui.spacing().item_spacing.x * 2.0;
            ui.add_sized(
                [gap, HISTOGRAM_SIZE.y],
                egui::Separator::default().vertical(),
            );
            ui.vertical(|ui| {
                ui.label(tr("levels-output"));
                let channels = self.channels;
                let output = self.output(params);
                histogram(ui, output, channels);
                ui.add_enabled_ui(shown.is_some(), |ui| {
                    limit(ui, "levels-output-high", &mut levels.output_high, 0);
                    limit(ui, "levels-output-low", &mut levels.output_low, 0);
                });
            });
        });
        if levels == before {
            return false;
        }
        write(params, self.channels, before, levels);
        true
    }
}

/// Writes what differs between `before` and `after`, the settings the controls
/// showed and show now, to every checked channel. Each keeps the rest of its
/// own settings, and a moved limit pushes the other one rather than crossing it.
pub(super) fn write(
    params: &mut ParamBag,
    channels: [bool; 3],
    before: ChannelLevels,
    after: ChannelLevels,
) {
    for (channel, _) in CHANNELS
        .iter()
        .zip(channels)
        .filter(|(_, checked)| *checked)
    {
        let mut own = ChannelLevels::read(params, channel);
        if after.input_low != before.input_low {
            own.input_low = after.input_low.min(254);
            own.input_high = own.input_high.max(own.input_low + 1);
        }
        if after.input_high != before.input_high {
            own.input_high = after.input_high.max(1);
            own.input_low = own.input_low.min(own.input_high - 1);
        }
        if after.gamma != before.gamma {
            own.gamma = after.gamma;
        }
        if after.output_low != before.output_low {
            own.output_low = after.output_low;
            own.output_high = own.output_high.max(own.output_low);
        }
        if after.output_high != before.output_high {
            own.output_high = after.output_high;
            own.output_low = own.output_low.min(own.output_high);
        }
        own.write(params, channel);
    }
}

fn limit(ui: &mut egui::Ui, key: &str, value: &mut u8, min: u8) {
    ui.label(tr(key));
    ui.add(egui::Slider::new(value, min..=255));
}

/// One bar per value for each checked channel, scaled to the tallest one.
fn histogram(ui: &mut egui::Ui, histogram: &Histogram, channels: [bool; 3]) {
    let (rect, _) = ui.allocate_exact_size(HISTOGRAM_SIZE, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
    let shown = || histogram.iter().zip(channels).zip(COLORS);
    let tallest = shown()
        .filter(|((_, checked), _)| *checked)
        .flat_map(|((counts, _), _)| counts.iter().copied())
        .max()
        .unwrap_or(0);
    if tallest == 0 {
        return;
    }
    let width = rect.width() / 256.0;
    let mut mesh = egui::Mesh::default();
    for ((counts, _), color) in shown().filter(|((_, checked), _)| *checked) {
        let fill = color.gamma_multiply(0.55);
        for (value, &count) in counts.iter().enumerate() {
            if count == 0 {
                continue;
            }
            let height = (rect.height() * (count as f32 / tallest as f32)).max(1.0);
            let left = rect.left() + value as f32 * width;
            mesh.add_colored_rect(
                egui::Rect::from_min_max(
                    egui::pos2(left, rect.bottom() - height),
                    egui::pos2(left + width, rect.bottom()),
                ),
                fill,
            );
        }
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}
