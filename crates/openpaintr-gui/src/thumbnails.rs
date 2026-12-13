//! The tab and layer thumbnails of a document, redrawn only where it changed.

use eframe::egui::{self, TextureHandle, TextureOptions};
use openpaintr_core::{Document, Pixel, ThumbnailGrid};

use super::{
    color_view::DisplayTransform, editor::LayerChanges, glass, widgets::pixels_to_color_image,
};

const TAB_SIDE: u32 = 24;
const LAYER_SIDE: u32 = 28;
/// The longer side of the blurred copy of the image behind glass panels.
const BACKDROP_SIDE: u32 = 48;
/// Shortest interval between redraws while the pointer or a session is busy.
const BUSY_INTERVAL: f64 = 0.25;

#[derive(Default)]
pub struct Thumbnails {
    pub tab: Option<TextureHandle>,
    pub layers: Vec<Option<TextureHandle>>,
    /// A small, blurred copy of the image, which shows through glass panels.
    pub backdrop: Option<TextureHandle>,
    backdrop_samples: Vec<Pixel>,
    backdrop_grid: Option<ThumbnailGrid>,
    backdrop_matte_bits: u32,
    /// The state of the layer each of `layers` was drawn from.
    drawn: Vec<Option<u64>>,
    /// The tab thumbnail's pixels, taken from the composites on display.
    samples: Vec<Pixel>,
    grid: Option<ThumbnailGrid>,
    tab_changed: bool,
    changed_layers: LayerChanges,
    drawn_at: f64,
}

impl Thumbnails {
    /// Takes the tab thumbnail's samples from a composite of the region from
    /// `min` to `max`, both included, of a `size` canvas.
    pub fn composited(
        &mut self,
        size: (u32, u32),
        min: (u32, u32),
        max: (u32, u32),
        pixels: &[Pixel],
    ) {
        let grid = ThumbnailGrid::new(size.0, size.1, TAB_SIDE);
        if self.grid != Some(grid) {
            self.grid = Some(grid);
            self.samples = vec![Pixel::default(); (grid.width * grid.height) as usize];
        }
        let backdrop = ThumbnailGrid::new(size.0, size.1, BACKDROP_SIDE);
        if self.backdrop_grid != Some(backdrop) {
            self.backdrop_grid = Some(backdrop);
            self.backdrop_samples =
                vec![Pixel::default(); (backdrop.width * backdrop.height) as usize];
        }
        let stride = (max.0 - min.0 + 1) as usize;
        for (samples, grid) in [
            (&mut self.samples, grid),
            (&mut self.backdrop_samples, backdrop),
        ] {
            for (sample, (x, y)) in samples.iter_mut().zip(grid.positions()) {
                if (min.0..=max.0).contains(&x) && (min.1..=max.1).contains(&y) {
                    *sample = pixels[(y - min.1) as usize * stride + (x - min.0) as usize];
                }
            }
        }
        self.tab_changed = true;
    }

    #[cfg(test)]
    pub fn tab_pixels(&self) -> &[Pixel] {
        &self.samples
    }

    #[cfg(test)]
    pub fn backdrop_matte(&self) -> f32 {
        f32::from_bits(self.backdrop_matte_bits)
    }

    pub fn layers_changed(&mut self, changes: LayerChanges) {
        self.changed_layers.merge(changes);
    }

    /// Redraws what changed, immediately when idle and at intervals when busy.
    pub fn refresh(
        &mut self,
        ctx: &egui::Context,
        document: &Document,
        display: &mut DisplayTransform,
        busy: bool,
        backdrop_matte: f32,
    ) {
        // At once: waiting would show other layers' thumbnails beside the names.
        self.follow_layers(document);
        let matte_changed =
            self.backdrop_grid.is_some() && self.backdrop_matte_bits != backdrop_matte.to_bits();
        if !self.tab_changed && !matte_changed && self.changed_layers.is_empty() {
            return;
        }
        let now = ctx.input(|input| input.time);
        let wait = self.drawn_at + BUSY_INTERVAL - now;
        if busy && wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        self.drawn_at = now;
        let redraw_tab = std::mem::take(&mut self.tab_changed);
        if redraw_tab && let Some(grid) = self.grid {
            let size = (grid.width, grid.height);
            update(ctx, &mut self.tab, "tab_thumb", size, &self.samples);
        }
        if (redraw_tab || matte_changed)
            && let Some(grid) = self.backdrop_grid
        {
            let size = (grid.width, grid.height);
            let pixels = backdrop_pixels(size, &self.backdrop_samples, backdrop_matte);
            update(ctx, &mut self.backdrop, "glass_backdrop", size, &pixels);
            self.backdrop_matte_bits = backdrop_matte.to_bits();
        }
        let changes = std::mem::take(&mut self.changed_layers);
        let count = document.layer_count();
        self.layers.resize_with(count, || None);
        self.drawn.resize(count, None);
        for (index, texture) in self.layers.iter_mut().enumerate() {
            if (changes.contains(index) || texture.is_none())
                && let Some((width, height, mut pixels)) =
                    document.layer_thumbnail(index, LAYER_SIDE)
            {
                display.convert_to_srgb(
                    &document.metadata().color_profile,
                    &mut pixels,
                    width as usize,
                );
                let name = format!("layer_thumb_{index}");
                update(ctx, texture, &name, (width, height), &pixels);
                self.drawn[index] = document.layer_revision(index);
            }
        }
        // Panels drawn earlier in this frame show the new thumbnails next time.
        ctx.request_repaint();
    }
}

impl Thumbnails {
    /// Keeps each texture with its layer when layers change places. Moving
    /// textures instead of redrawing them leaves what this frame has already
    /// painted as it was.
    fn follow_layers(&mut self, document: &Document) {
        for index in 0..self.layers.len().min(document.layer_count()) {
            let wanted = document.layer_revision(index);
            if self.drawn[index] == wanted {
                continue;
            }
            if let Some(from) = (index + 1..self.layers.len()).find(|&at| self.drawn[at] == wanted)
            {
                self.layers.swap(index, from);
                self.drawn.swap(index, from);
            }
        }
    }
}

fn update(
    ctx: &egui::Context,
    texture: &mut Option<TextureHandle>,
    name: &str,
    (width, height): (u32, u32),
    pixels: &[Pixel],
) {
    let image = pixels_to_color_image(width as usize, height as usize, pixels);
    match texture {
        Some(texture) => texture.set(image, TextureOptions::LINEAR),
        None => *texture = Some(ctx.load_texture(name, image, TextureOptions::LINEAR)),
    }
}

/// The image's samples over the checkerboard's average, blurred and a little
/// more saturated, as glass shows them.
fn backdrop_pixels((width, height): (u32, u32), samples: &[Pixel], matte: f32) -> Vec<Pixel> {
    let mut colors: Vec<[f32; 3]> = samples
        .iter()
        .map(|Pixel([r, g, b, a])| {
            let alpha = f32::from(*a) / 255.0;
            let over = |c: u8| f32::from(c) / 255.0 * alpha + matte * (1.0 - alpha);
            [over(*r), over(*g), over(*b)]
        })
        .collect();
    glass::soften(
        &mut colors,
        width as usize,
        height as usize,
        1,
        glass::BACKDROP_SATURATION,
    );
    colors
        .into_iter()
        .map(|[r, g, b]| {
            let byte = |c: f32| (c * 255.0).round() as u8;
            Pixel([byte(r), byte(g), byte(b), 255])
        })
        .collect()
}
