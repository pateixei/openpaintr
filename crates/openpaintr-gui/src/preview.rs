//! The canvas while a session previews a change to the active layer: only the
//! region that can differ from the previous frame is rendered, composited, and
//! uploaded.

use super::engine_messages::{MISSING_ACTIVE_LAYER, failed};
use std::io;

use openpaintr_core::{CompositeCache, Pixel};

pub use super::paint::{Paint, apply, crop, union, whole};
use super::{
    app_settings::GlobalSettings,
    canvas::refresh::align_bounds,
    editor::Editor,
    geometry::Area,
    selection::{Bounds, Point},
    session::ActiveSession,
    text_tool::FontCatalog,
    transform::TransformTarget,
};

/// What a previewed layer holds outside the content of the preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backdrop {
    /// The layer as it is.
    Layer,
    Transparent,
}

/// What the texture shows.
struct Shown {
    size: Point,
    layer: usize,
    /// The stamps of all layers.
    revisions: Vec<u64>,
    backdrop: Backdrop,
    content: Option<Bounds>,
}

/// A region of the canvas ready to upload; `pixels` are its composite.
pub struct Frame {
    pub region: Bounds,
    pub pixels: Vec<Pixel>,
}

#[derive(Default)]
pub struct PreviewState {
    cache: CompositeCache,
    shown: Option<Shown>,
}

impl PreviewState {
    /// Forgets the previous frame and releases the cached layers.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Renders what changed since the previous frame, or the whole canvas if
    /// the texture holds no preview frame of this document state. `None` means
    /// the texture is already up to date. When `align > 1` (a power of two),
    /// any partial dirty region is expanded outward to multiples of `align` so
    /// zoomed-out display mipmaps can update incrementally from the same pixels.
    pub fn render(
        &mut self,
        editor: &Editor,
        session: &mut ActiveSession,
        fonts: &mut FontCatalog,
        settings: GlobalSettings,
        align: u32,
    ) -> io::Result<Option<Frame>> {
        let size = editor.document.dimensions();
        let layer = editor.selected;
        let source = editor
            .document
            .layer_pixels(layer)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))?;
        let selection = editor.selection.as_ref();
        let revisions: Vec<u64> = (0..editor.document.layer_count())
            .filter_map(|index| editor.document.layer_revision(index))
            .collect();
        let previous = self.shown.take().filter(|shown| {
            shown.size == size && shown.layer == layer && shown.revisions == revisions
        });
        // The region to render: the content now and in the previous frame,
        // expanded to mip-block boundaries when downsampling is active.
        let align = align.max(1);
        let region_of = |backdrop: Backdrop, content: Option<Bounds>| match &previous {
            Some(shown) if shown.backdrop == backdrop => {
                union(shown.content, content).map(|bounds| align_bounds(bounds, align, size))
            }
            _ => Some(whole(size)),
        };

        // The mode the layer will have once the paste in progress is committed.
        let blend = match session {
            ActiveSession::Transform(transform) => transform
                .floating
                .as_ref()
                .and_then(|floating| editor.floating_blend(floating, transform.affine)),
            _ => None,
        };

        let (backdrop, content, region, pixels) = match session {
            ActiveSession::Transform(transform) => {
                let selected = transform.target == TransformTarget::Pixels;
                let plan = match &transform.floating {
                    Some(floating) => {
                        let area = Area::new(floating.origin, floating.size);
                        let content = editor.destination_bounds(transform.affine, area);
                        (Backdrop::Layer, content)
                    }
                    None => match selection.filter(|_| selected) {
                        Some(selection) => {
                            // The moved pixels and the hole they leave.
                            let source = selection.coverage_area(size);
                            let moved = source.and_then(|(min, max)| {
                                let area = Area::new(min, (max.0 - min.0 + 1, max.1 - min.1 + 1));
                                editor.destination_bounds(transform.affine, area)
                            });
                            (Backdrop::Layer, union(source, moved))
                        }
                        None => {
                            let area = Area::new((0, 0), size);
                            let content = editor.destination_bounds(transform.affine, area);
                            (Backdrop::Transparent, content)
                        }
                    },
                };
                let (backdrop, content) = plan;
                let region = region_of(backdrop, content);
                let pixels = match region {
                    Some(region) => Some(match &transform.floating {
                        Some(floating) => editor.preview_floating_region(
                            floating,
                            transform.affine,
                            transform.method,
                            region,
                        )?,
                        // Dropped where they were, the pixels stay as they
                        // are, as the commit leaves them.
                        None if transform.affine.is_identity() && !transform.clone_source => {
                            crop(source, size, region)?
                        }
                        None => editor.transform_region(
                            transform.affine,
                            transform.method,
                            selected,
                            transform.clone_source,
                            region,
                        )?,
                    }),
                    None => None,
                };
                (backdrop, content, region, pixels)
            }
            // An adjustment or effect changes the selection's bounds at most.
            ActiveSession::Operation(operation) => {
                let content = operation.area();
                let region = region_of(Backdrop::Layer, content);
                let pixels = match region {
                    Some(region) => Some(operation.region(size, region)?),
                    None => None,
                };
                (Backdrop::Layer, content, region, pixels)
            }
            // A gradient covers the whole canvas, or the whole selection.
            ActiveSession::Gradient(gradient) => {
                let content = match selection {
                    Some(sel) => sel.bounds(size),
                    None => Some(whole(size)),
                };
                let region = region_of(Backdrop::Layer, content);
                let pixels = match region {
                    Some(region) => Some(gradient.render_region(source, size, selection, region)?),
                    None => None,
                };
                (Backdrop::Layer, content, region, pixels)
            }
            session => {
                let paints = session.paints(fonts, size, settings);
                let content = paints
                    .iter()
                    .fold(None, |all, paint| union(all, paint.coverage.bounds()));
                let region = region_of(Backdrop::Layer, content);
                let pixels = match region {
                    Some(region) => {
                        let mut pixels = crop(source, size, region)?;
                        apply(&mut pixels, region, selection, &paints);
                        Some(pixels)
                    }
                    None => None,
                };
                (Backdrop::Layer, content, region, pixels)
            }
        };

        let frame = match (region, pixels) {
            (Some(region), Some(pixels)) => Some(Frame {
                region,
                pixels: editor.document.composite_with_override_as(
                    region.0,
                    region.1,
                    layer,
                    &pixels,
                    blend,
                    &mut self.cache,
                )?,
            }),
            _ => None,
        };
        self.shown = Some(Shown {
            size,
            layer,
            revisions,
            backdrop,
            content,
        });
        Ok(frame)
    }
}
