//! Keeping the textures of the active document up to date.

use crate::App;
use crate::i18n::text as tr;
use crate::selection::Bounds;
use crate::session::ActiveSession;
use crate::widgets::pixels_to_color_image;
use eframe::egui::{self, Color32, ColorImage, Rect, TextureFilter, TextureOptions, pos2};
use openpaintr_core::Pixel;

/// Effective physical display scale (`zoom * pixels_per_point`) at which canvas
/// magnification switches from smooth bilinear filtering to crisp nearest-neighbor
/// pixels for pixel-level inspection and pixel-grid editing.
pub(crate) const NEAREST_MAGNIFICATION_THRESHOLD: f32 = 3.0;

/// Maximum power-of-two downsampling level (`2^6 = 64x`) used when zoomed far out.
const MAX_MIP_LEVEL: u32 = 6;

/// Sanitizes `ctx.pixels_per_point()` so non-finite or non-positive values
/// fall back to `1.0` while preserving valid fractional UI scales (including `< 1.0`).
pub(crate) fn sanitize_scale_factor(ppp: f32) -> f32 {
    if ppp.is_finite() && ppp > 0.0 {
        ppp
    } else {
        1.0
    }
}

/// Chooses the GPU texture sampler options for the given effective physical scale
/// (`zoom * pixels_per_point`). Keeps `mipmap_mode: None` so OpenGL (`glow`)
/// never runs a full-canvas `glGenerateMipmap` on incremental partial uploads;
/// zoomed-out minification (`physical_scale < 0.5`) is handled by CPU box
/// downsampling in [`downsample_box_premul`].
pub(crate) fn canvas_texture_options(physical_scale: f32) -> TextureOptions {
    let magnification = if physical_scale >= NEAREST_MAGNIFICATION_THRESHOLD {
        TextureFilter::Nearest
    } else {
        TextureFilter::Linear
    };
    TextureOptions {
        magnification,
        minification: TextureFilter::Linear,
        ..TextureOptions::LINEAR
    }
}

/// Power-of-two box-downsampling level needed so GPU bilinear minification never
/// undersamples thin outlines when zoomed out (`physical_scale < 0.5`).
pub(crate) fn desired_mip_level(physical_scale: f32, width: u32, height: u32) -> u32 {
    if !physical_scale.is_finite()
        || physical_scale <= 0.0
        || physical_scale >= 0.5
        || width == 0
        || height == 0
    {
        return 0;
    }
    let ratio = (1.0 / physical_scale).floor().max(1.0) as u32;
    let mut level = 0_u32;
    let max_dim = width.max(height);
    while level < MAX_MIP_LEVEL && (1_u32 << (level + 1)) <= ratio && (max_dim >> (level + 1)) >= 1
    {
        level += 1;
    }
    level
}

/// UV bounds mapping the document onto its active GPU texture so padded
/// downsampled textures on odd document dimensions align exactly with vector
/// handles and guides.
pub(crate) fn canvas_uv_rect(
    source_size: (u32, u32),
    tex_size: [usize; 2],
    mip_level: u32,
) -> Rect {
    if mip_level == 0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let stride = 1_u32 << mip_level;
    let denom_x = (tex_size[0] as u32).saturating_mul(stride).max(1);
    let denom_y = (tex_size[1] as u32).saturating_mul(stride).max(1);
    let u = (source_size.0 as f32 / denom_x as f32).min(1.0);
    let v = (source_size.1 as f32 / denom_y as f32).min(1.0);
    Rect::from_min_max(pos2(0.0, 0.0), pos2(u, v))
}

pub(crate) fn align_bounds((min, max): Bounds, stride: u32, (width, height): (u32, u32)) -> Bounds {
    let stride = stride.max(1);
    debug_assert!(stride.is_power_of_two());
    if stride <= 1 {
        return (min, max);
    }
    let mask = stride - 1;
    (
        (min.0 & !mask, min.1 & !mask),
        (
            (max.0 | mask).min(width.saturating_sub(1)),
            (max.1 | mask).min(height.saturating_sub(1)),
        ),
    )
}

/// Premultiplied-alpha box average over a single `x0..x1` × `y0..y1` block.
#[inline]
fn box_premul_block(
    pixels: &[Pixel],
    rect_w: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> Color32 {
    let mut sum_r = 0_u64;
    let mut sum_g = 0_u64;
    let mut sum_b = 0_u64;
    let mut sum_a = 0_u64;
    let count = ((y1 - y0) * (x1 - x0)) as u64;
    for y in y0..y1 {
        let row = &pixels[y * rect_w + x0..y * rect_w + x1];
        for px in row {
            let a = u64::from(px.0[3]);
            sum_a += a;
            sum_r += u64::from(px.0[0]) * a;
            sum_g += u64::from(px.0[1]) * a;
            sum_b += u64::from(px.0[2]) * a;
        }
    }
    if sum_a == 0 {
        return Color32::TRANSPARENT;
    }
    let out_a = ((sum_a + count / 2) / count) as u8;
    let half = sum_a / 2;
    let r = ((sum_r + half) / sum_a) as u8;
    let g = ((sum_g + half) / sum_a) as u8;
    let b = ((sum_b + half) / sum_a) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, out_a)
}

/// Premultiplied-alpha box filter downsampling by `stride` (a power of two).
pub(crate) fn downsample_box_premul(
    pixels: &[Pixel],
    rect_w: usize,
    rect_h: usize,
    stride: usize,
) -> ColorImage {
    if rect_w == 0 || rect_h == 0 || stride == 0 {
        return ColorImage::default();
    }
    let mip_w = rect_w.div_ceil(stride).max(1);
    let mip_h = rect_h.div_ceil(stride).max(1);
    let mut out = vec![Color32::TRANSPARENT; mip_w * mip_h];
    if stride == 2 {
        let full_pairs = rect_w / 2;
        openpaintr_core::for_each_row(&mut out, mip_w, |my, out_row| {
            let y0 = my * 2;
            if y0 + 1 < rect_h {
                let row0 = &pixels[y0 * rect_w..(y0 + 1) * rect_w];
                let row1 = &pixels[(y0 + 1) * rect_w..(y0 + 2) * rect_w];
                for (mx, dst) in out_row[..full_pairs].iter_mut().enumerate() {
                    let x = mx * 2;
                    let p0 = row0[x].0;
                    let p1 = row0[x + 1].0;
                    let p2 = row1[x].0;
                    let p3 = row1[x + 1].0;
                    let and_a = p0[3] & p1[3] & p2[3] & p3[3];
                    if and_a == 255 {
                        let r = ((u32::from(p0[0])
                            + u32::from(p1[0])
                            + u32::from(p2[0])
                            + u32::from(p3[0])
                            + 2)
                            >> 2) as u8;
                        let g = ((u32::from(p0[1])
                            + u32::from(p1[1])
                            + u32::from(p2[1])
                            + u32::from(p3[1])
                            + 2)
                            >> 2) as u8;
                        let b = ((u32::from(p0[2])
                            + u32::from(p1[2])
                            + u32::from(p2[2])
                            + u32::from(p3[2])
                            + 2)
                            >> 2) as u8;
                        *dst = Color32::from_rgb(r, g, b);
                    } else if (p0[3] | p1[3] | p2[3] | p3[3]) == 0 {
                        *dst = Color32::TRANSPARENT;
                    } else {
                        let a0 = u32::from(p0[3]);
                        let a1 = u32::from(p1[3]);
                        let a2 = u32::from(p2[3]);
                        let a3 = u32::from(p3[3]);
                        let sum_a = a0 + a1 + a2 + a3;
                        let out_a = ((sum_a + 2) >> 2) as u8;
                        let half = sum_a >> 1;
                        let r = ((u32::from(p0[0]) * a0
                            + u32::from(p1[0]) * a1
                            + u32::from(p2[0]) * a2
                            + u32::from(p3[0]) * a3
                            + half)
                            / sum_a) as u8;
                        let g = ((u32::from(p0[1]) * a0
                            + u32::from(p1[1]) * a1
                            + u32::from(p2[1]) * a2
                            + u32::from(p3[1]) * a3
                            + half)
                            / sum_a) as u8;
                        let b = ((u32::from(p0[2]) * a0
                            + u32::from(p1[2]) * a1
                            + u32::from(p2[2]) * a2
                            + u32::from(p3[2]) * a3
                            + half)
                            / sum_a) as u8;
                        *dst = Color32::from_rgba_unmultiplied(r, g, b, out_a);
                    }
                }
                if full_pairs < mip_w {
                    out_row[full_pairs] =
                        box_premul_block(pixels, rect_w, rect_w - 1, rect_w, y0, y0 + 2);
                }
            } else {
                for (mx, dst) in out_row.iter_mut().enumerate() {
                    let x0 = mx * 2;
                    let x1 = (x0 + 2).min(rect_w);
                    *dst = box_premul_block(pixels, rect_w, x0, x1, y0, rect_h);
                }
            }
        });
    } else {
        openpaintr_core::for_each_row(&mut out, mip_w, |my, out_row| {
            let y0 = my * stride;
            let y1 = (y0 + stride).min(rect_h);
            for (mx, dst) in out_row.iter_mut().enumerate() {
                let x0 = mx * stride;
                let x1 = (x0 + stride).min(rect_w);
                *dst = box_premul_block(pixels, rect_w, x0, x1, y0, y1);
            }
        });
    }
    ColorImage::new([mip_w, mip_h], out)
}

fn build_upload_image(pixels: &[Pixel], rw: usize, rh: usize, mip_level: u32) -> ColorImage {
    if mip_level == 0 {
        pixels_to_color_image(rw, rh, pixels)
    } else {
        downsample_box_premul(pixels, rw, rh, 1_usize << mip_level)
    }
}

impl App {
    /// Redraws the thumbnails of what changed in the active document.
    pub(crate) fn refresh_thumbnails(&mut self, ctx: &egui::Context) {
        let busy = self.has_active_session() || ctx.input(|input| input.pointer.any_down());
        let backdrop_matte = self
            .active_appearance()
            .settings
            .checker_style
            .average_luma();
        let tab = &mut self.tabs[self.active_tab];
        let changes = tab.editor.take_layer_changes();
        tab.thumbnails.layers_changed(changes);
        tab.thumbnails.refresh(
            ctx,
            &tab.editor.document,
            &mut tab.display,
            busy,
            backdrop_matte,
        );
    }

    pub(crate) fn refresh_image(&mut self, ctx: &egui::Context, physical_scale: f32) {
        let font_catalog = &mut self.font_catalog;
        let rendering = self.settings;
        let tab = &mut self.tabs[self.active_tab];
        let mut dirty = tab.editor.take_dirty();
        let (width, height) = tab.editor.document.dimensions();
        let mip_level = desired_mip_level(physical_scale, width, height);
        let stride = 1_u32 << mip_level;
        let expected_size = [
            width.div_ceil(stride) as usize,
            height.div_ceil(stride) as usize,
        ];
        let options = if mip_level > 0 {
            TextureOptions::LINEAR
        } else {
            canvas_texture_options(physical_scale)
        };

        let needs_rebuild = tab
            .image
            .as_ref()
            .is_none_or(|texture| texture.size() != expected_size)
            || tab.image_mip_level != mip_level
            || tab.image_source_size != (width, height);
        let options_changed =
            !needs_rebuild && tab.image.is_some() && tab.image_options != Some(options);

        if !dirty.full && dirty.rect.is_none() && !needs_rebuild {
            if options_changed && let Some(texture) = &mut tab.image {
                let corner = tab.image_corner.unwrap_or(Color32::TRANSPARENT);
                texture.set_partial([0, 0], ColorImage::new([1, 1], vec![corner]), options);
                tab.image_options = Some(options);
            }
            return;
        }
        if needs_rebuild {
            dirty.full = true;
            tab.preview.clear();
        }

        let preview_active = tab
            .session
            .as_ref()
            .is_some_and(ActiveSession::needs_layer_preview);

        if !dirty.full
            && !preview_active
            && let Some(rect) = dirty.rect
            && let Some(texture) = &mut tab.image
            && texture.size() == expected_size
        {
            tab.preview.clear();
            let (min, max) = align_bounds(rect, stride, (width, height));
            match tab.editor.document.composite_rect(min, max) {
                Ok(mut pixels) => {
                    tab.display.convert_to_srgb(
                        &tab.editor.document.metadata().color_profile,
                        &mut pixels,
                        (max.0 - min.0 + 1) as usize,
                    );
                    tab.thumbnails
                        .composited((width, height), min, max, &pixels);
                    let rw = (max.0 - min.0 + 1) as usize;
                    let rh = (max.1 - min.1 + 1) as usize;
                    let sub = build_upload_image(&pixels, rw, rh, mip_level);
                    if min == (0, 0)
                        && let Some(&first) = sub.pixels.first()
                    {
                        tab.image_corner = Some(first);
                    }
                    texture.set_partial(
                        [min.0 as usize >> mip_level, min.1 as usize >> mip_level],
                        sub,
                        options,
                    );
                    tab.image_options = Some(options);
                }
                Err(error) => {
                    self.report(Err(error), "");
                }
            }
            return;
        }

        if preview_active {
            let session = tab.session.as_mut().expect("active session");
            match tab
                .preview
                .render(&tab.editor, session, font_catalog, rendering, stride)
            {
                Ok(None) => {
                    if options_changed && let Some(texture) = &mut tab.image {
                        let corner = tab.image_corner.unwrap_or(Color32::TRANSPARENT);
                        texture.set_partial([0, 0], ColorImage::new([1, 1], vec![corner]), options);
                        tab.image_options = Some(options);
                    }
                }
                Ok(Some(mut frame)) => {
                    let (min, max) = frame.region;
                    tab.display.convert_to_srgb(
                        &tab.editor.document.metadata().color_profile,
                        &mut frame.pixels,
                        (max.0 - min.0 + 1) as usize,
                    );
                    tab.thumbnails
                        .composited((width, height), min, max, &frame.pixels);
                    let rw = (max.0 - min.0 + 1) as usize;
                    let rh = (max.1 - min.1 + 1) as usize;
                    let image = build_upload_image(&frame.pixels, rw, rh, mip_level);
                    if min == (0, 0)
                        && let Some(&first) = image.pixels.first()
                    {
                        tab.image_corner = Some(first);
                    }
                    match &mut tab.image {
                        Some(texture) if !needs_rebuild && texture.size() == expected_size => {
                            texture.set_partial(
                                [min.0 as usize >> mip_level, min.1 as usize >> mip_level],
                                image,
                                options,
                            );
                        }
                        Some(texture) => {
                            texture.set(image, options);
                        }
                        None => {
                            tab.image = Some(ctx.load_texture(tr("document"), image, options));
                        }
                    }
                    tab.image_options = Some(options);
                    tab.image_mip_level = mip_level;
                    tab.image_source_size = (width, height);
                }
                Err(error) => {
                    tab.image = None;
                    tab.image_options = None;
                    tab.image_corner = None;
                    tab.image_mip_level = 0;
                    tab.image_source_size = (0, 0);
                    self.report(Err(error), "");
                }
            }
            return;
        }
        // The cache holds a copy of the canvas.
        tab.preview.clear();
        let composite = tab.editor.document.composite();
        match composite {
            Ok(mut pixels) => {
                tab.display.convert_to_srgb(
                    &tab.editor.document.metadata().color_profile,
                    &mut pixels,
                    width as usize,
                );
                let last = (width - 1, height - 1);
                tab.thumbnails
                    .composited((width, height), (0, 0), last, &pixels);
                let image = build_upload_image(&pixels, width as usize, height as usize, mip_level);
                tab.image_corner = image.pixels.first().copied();
                if let Some(texture) = &mut tab.image {
                    texture.set(image, options);
                } else {
                    tab.image = Some(ctx.load_texture(tr("document"), image, options));
                }
                tab.image_options = Some(options);
                tab.image_mip_level = mip_level;
                tab.image_source_size = (width, height);
            }
            Err(error) => {
                tab.image = None;
                tab.image_options = None;
                tab.image_corner = None;
                tab.image_mip_level = 0;
                tab.image_source_size = (0, 0);
                self.report(Err(error), "");
            }
        }
    }
}
