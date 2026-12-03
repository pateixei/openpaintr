use std::{
    borrow::Cow,
    io::{self, Read, Write},
    sync::Arc,
};

use gfx::FMT_ARGB;
use img_core::{ERR_LIMIT, ERR_NOMEM, ERR_UNSUPPORTED, ImgDec, Surface};
use img_pdn::{DocRef, LayerRef};

use crate::{
    BlendMode, CancelToken, CutEdge, Document, Layer, LayerData, MAX_IMAGE_SIDE, MAX_PIXELS,
    Metadata, Pixel, ReadLimits, Resolution, ResolutionUnit, check_layer_pixel_limit,
    diagnostic::msg, image_too_large, pdn_metadata, try_vec_with_capacity,
};

// Satisfy JFLib's platform linker without using its application entry point.
rt::test_main!();

const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

impl Document {
    pub fn read_pdn(input: impl Read) -> io::Result<Self> {
        Self::read_pdn_within(input, &ReadLimits::default(), &CancelToken::new())
    }

    /// [`Self::read_pdn`] under stricter limits, stopping when cancelled.
    pub fn read_pdn_within(
        input: impl Read,
        limits: &ReadLimits,
        cancel: &CancelToken,
    ) -> io::Result<Self> {
        cancel.check()?;
        let bytes = limits.read(input, MAX_FILE_BYTES, msg::PDN_FILE_SIZE)?;
        cancel.check()?;
        let pixels = limits.max_pixels.clamp(1, MAX_PIXELS);
        // Leave headroom for NRBF/gzip metadata tables on small images while
        // still capping multi-layer pixel allocations to the caller's budget.
        let maxmem = pixels.saturating_mul(4).clamp(1024 * 1024, MAX_PIXELS * 4);
        let options = ImgDec {
            maxpx: pixels,
            maxmem,
            cancel: Some(cancel.flag()),
            ..ImgDec::default()
        };
        let map_pdn_err = |code: i32| {
            let (kind, message) = match code {
                ERR_UNSUPPORTED => (io::ErrorKind::Unsupported, msg::PDN_VARIANT),
                ERR_LIMIT => (io::ErrorKind::InvalidData, msg::PDN_DECODE_LIMIT),
                ERR_NOMEM => (io::ErrorKind::OutOfMemory, msg::PDN_OUT_OF_MEMORY),
                _ => (io::ErrorKind::InvalidData, msg::PDN_INVALID),
            };
            crate::Diagnostic::io(kind, message)
        };
        let probe =
            img_pdn::decode_ex(&bytes, Some(&options), img_pdn::PDND_PROBE).map_err(map_pdn_err);
        cancel.check()?;
        let probe = probe?;
        if probe.w == 0 || probe.h == 0 {
            return Err(crate::Diagnostic::io(
                io::ErrorKind::InvalidData,
                msg::PDN_EMPTY,
            ));
        }
        if probe.w > MAX_IMAGE_SIDE || probe.h > MAX_IMAGE_SIDE {
            return Err(image_too_large());
        }
        limits.check_image(probe.w, probe.h, 1)?;

        let decoded = img_pdn::decode(&bytes, Some(&options)).map_err(map_pdn_err);
        cancel.check()?;
        let source = decoded?;
        drop(bytes);
        if source.w == 0 || source.h == 0 || source.layers.is_empty() {
            return Err(crate::Diagnostic::io(
                io::ErrorKind::InvalidData,
                msg::PDN_EMPTY,
            ));
        }
        if source.w > MAX_IMAGE_SIDE || source.h > MAX_IMAGE_SIDE {
            return Err(image_too_large());
        }
        let pixel_count = check_layer_pixel_limit(
            source.w,
            source.h,
            source.layers.len(),
            io::ErrorKind::InvalidData,
            msg::PDN_LAYER_LIMIT,
        )?;
        limits.check_image(source.w, source.h, source.layers.len())?;

        // As the file has them: its own size is limited.
        let found = Metadata {
            resolution: Resolution {
                unit: ResolutionUnit::from_exif(source.unit),
                x: source.dpux,
                y: source.dpuy,
            },
            color_profile: source.meta.map_or_else(Vec::new, |metadata| metadata.icc),
            ..Metadata::default()
        };
        let (items, metadata, source_picture) = pdn_metadata::take(source.nvc, found);
        let mut document = Self {
            width: source.w,
            height: source.h,
            layers: Vec::new(),
            metadata: Arc::new(metadata),
            pdn_items: Arc::new(items),
            source_picture: None,
        };
        let row_bytes = document.width as usize * 4;
        for layer in source.layers {
            let surface = layer.sf;
            let stride = usize::try_from(surface.stride).unwrap_or_default();
            if surface.w as u32 != document.width
                || surface.h as u32 != document.height
                || stride < row_bytes
                || surface.px.len() / stride < document.height as usize
            {
                return Err(crate::Diagnostic::io(
                    io::ErrorKind::InvalidData,
                    msg::PDN_LAYER_SIZE,
                ));
            }
            let name = layer.name.strip_suffix(&[0]).unwrap_or(&layer.name);
            let mut pixels = try_vec_with_capacity(pixel_count as usize)?;
            for row in surface
                .px
                .chunks_exact(stride)
                .take(document.height as usize)
            {
                for &bgra in row[..row_bytes].as_chunks::<4>().0 {
                    pixels.push(Pixel::from_bgra(bgra));
                }
            }
            let (layer_items, merge) = pdn_metadata::take_blend(layer.meta);
            let (layer_items, cut_edge) = pdn_metadata::take_cut_edge(layer_items);
            let stored = BlendMode::from_pdn_id(layer.blend).unwrap_or_default();
            document.layers.push(Layer::new(LayerData {
                name: String::from_utf8_lossy(name).into_owned(),
                visible: layer.visible != 0,
                opacity: layer.opacity,
                // The decoder reads modes it does not know as Normal.
                // The item holds only while no other program changed the mode.
                blend: if merge && stored == BlendMode::Normal {
                    BlendMode::Merge
                } else {
                    stored
                },
                pixels: pixels.into(),
                pdn_background: layer.isbg,
                pdn_metadata: layer_items,
                cut_edge,
            }));
        }
        if source_picture {
            document.mark_source_picture();
        }
        Ok(document)
    }

    pub fn write_pdn(&self, output: impl Write) -> io::Result<()> {
        self.write_pdn_with_effort(output, 1)
    }

    pub fn write_pdn_with_effort(&self, output: impl Write, effort: u32) -> io::Result<()> {
        self.write_pdn_cancellable(output, effort, &CancelToken::new())
    }

    /// [`Self::write_pdn_with_effort`], stopping when cancelled. Nothing is
    /// written to `output` then.
    pub fn write_pdn_cancellable(
        &self,
        mut output: impl Write,
        effort: u32,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        cancel.check()?;
        check_layer_pixel_limit(
            self.width,
            self.height,
            self.layers.len(),
            io::ErrorKind::InvalidInput,
            msg::PDN_LAYER_LIMIT,
        )?;

        let mut surfaces = Vec::new();
        for layer in &self.layers {
            if layer.name.contains('\0') {
                return Err(crate::Diagnostic::io(
                    io::ErrorKind::InvalidInput,
                    msg::PDN_LAYER_NAME_MODE,
                ));
            }
            let source: &[Pixel] = &layer.pixels;
            let mut px = try_vec_with_capacity(source.len() * 4)?;
            for &pixel in source {
                px.extend_from_slice(&pixel.to_bgra());
            }
            surfaces.push(Surface {
                w: self.width as _,
                h: self.height as _,
                stride: (self.width * 4) as _,
                fmt: FMT_ARGB,
                px,
                ..Surface::default()
            });
        }
        let metadata = &self.metadata;
        let items = pdn_metadata::with(&self.pdn_items, metadata, self.has_source_picture())?;
        let layer_items: Vec<_> = self
            .layers
            .iter()
            .map(|layer| {
                let merge = layer.blend == BlendMode::Merge;
                if !merge && layer.cut_edge == CutEdge::No {
                    return Cow::Borrowed(&layer.pdn_metadata[..]);
                }
                let mut items = if merge {
                    pdn_metadata::with_blend(&layer.pdn_metadata)
                } else {
                    layer.pdn_metadata.clone()
                };
                pdn_metadata::push_cut_edge(&mut items, layer.cut_edge);
                Cow::Owned(items)
            })
            .collect();
        let source = DocRef {
            w: self.width,
            h: self.height,
            unit: metadata.resolution.unit.exif(),
            dpux: metadata.resolution.x,
            dpuy: metadata.resolution.y,
            nvc: &items,
            icc: &metadata.color_profile,
            layers: self
                .layers
                .iter()
                .zip(&surfaces)
                .zip(&layer_items)
                .map(|((layer, sf), meta)| LayerRef {
                    sf,
                    name: layer.name.as_bytes(),
                    visible: u8::from(layer.visible),
                    opacity: layer.opacity,
                    blend: layer.blend.pdn_id(),
                    isbg: layer.pdn_background,
                    meta,
                })
                .collect(),
        };
        let options = img_core::ImgOpt {
            effort: effort.clamp(1, 9),
            cancel: Some(cancel.flag()),
            ..Default::default()
        };
        let encoded =
            img_pdn::encode_ex(&source, Some(&options), img_pdn::PDNE_BLENDOP).map_err(|code| {
                match code {
                    ERR_NOMEM => {
                        crate::Diagnostic::io(io::ErrorKind::OutOfMemory, msg::PDN_SAVE_MEMORY)
                    }
                    _ => crate::Diagnostic::io(io::ErrorKind::InvalidInput, msg::PDN_ENCODE),
                }
            });
        cancel.check()?;
        let bytes = encoded?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(crate::Diagnostic::io(
                io::ErrorKind::InvalidInput,
                msg::PDN_FILE_SIZE,
            ));
        }
        output.write_all(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use gfx::FMT_ARGB;
    use img_core::Surface;
    use img_pdn::{PDNB_MULTIPLY, PdnDoc, PdnLayer};

    use super::*;
    use crate::LayerProps;

    #[test]
    fn reads_layer_order_visibility_opacity_and_bgra_pixels() -> io::Result<()> {
        let layer = |name: &str, color: [u8; 4], visible, opacity, blend| PdnLayer {
            name: name.as_bytes().to_vec(),
            visible,
            opacity,
            blend,
            sf: Surface {
                w: 1,
                h: 1,
                stride: 4,
                fmt: FMT_ARGB,
                px: color.to_vec(),
                ..Surface::default()
            },
            ..PdnLayer::default()
        };
        let fixture = PdnDoc {
            w: 1,
            h: 1,
            layers: vec![
                layer("Fundo", [64, 128, 255, 255], 1, 255, 0),
                layer("Sobreposição", [0, 255, 0, 255], 0, 128, PDNB_MULTIPLY),
            ],
            ..PdnDoc::default()
        };
        let encoded = img_pdn::encode(&fixture.view(), None).expect("encode test fixture");
        let mut document = Document::read_pdn(encoded.as_slice())?;
        assert_eq!(document.layer_count(), 2);
        assert_eq!(document.layer_name(0), Some("Fundo"));
        assert_eq!(document.layer_name(1), Some("Sobreposição"));
        assert_eq!(
            document.layer_properties(1),
            Some(LayerProps {
                visible: false,
                opacity: 128
            })
        );
        assert_eq!(document.layer_blend_mode(1), Some(BlendMode::Multiply));
        assert_eq!(document.pixel(1, 0, 0), Some(Pixel([0, 255, 0, 255])));
        assert_eq!(document.composite()?, [Pixel([255, 128, 64, 255])]);
        document.set_layer_properties(
            1,
            LayerProps {
                visible: true,
                opacity: 128,
            },
        )?;
        assert_eq!(document.composite()?, [Pixel([127, 128, 31, 255])]);

        document.set_pixel(1, 0, 0, Pixel([23, 42, 66, 139]))?;
        let mut saved = Vec::new();
        document.write_pdn(&mut saved)?;
        assert!(saved.starts_with(b"PDN3"));
        let reopened = Document::read_pdn(saved.as_slice())?;
        assert_eq!(reopened.dimensions(), (1, 1));
        assert_eq!(reopened.layer_name(0), Some("Fundo"));
        assert_eq!(reopened.layer_name(1), Some("Sobreposição"));
        assert_eq!(
            reopened.layer_properties(1),
            Some(LayerProps {
                visible: true,
                opacity: 128
            })
        );
        assert_eq!(reopened.layer_blend_mode(1), Some(BlendMode::Multiply));
        assert_eq!(reopened.pixel(1, 0, 0), Some(Pixel([23, 42, 66, 139])));
        assert_eq!(reopened.composite()?, document.composite()?);
        Ok(())
    }

    #[test]
    fn rejects_truncated_pdn() {
        assert_eq!(
            Document::read_pdn(&b"PDN3\x7f\0\0"[..])
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
