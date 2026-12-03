//! GIF images, through JFLib.

use std::io::{self, Write};

use img_core::ImgOpt;
use openpaintr_core::{Document, Pixel};

use crate::{
    Alpha, Blocks, Capabilities, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, Probe, Source, invalid_option, jflib, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.gif",
    name_key: "gif-image",
    name: "GIF image",
    extensions: &["gif"],
    media_type: "image/gif",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::Binary,
        // Only the first frame of an animation opens.
        animation: false,
        lossy: false,
        metadata: MetadataKinds {
            resolution: false,
            color_profile: false,
            exif: false,
            xmp: false,
            iptc: false,
            blocks: Blocks::None,
        },
        max_side: Some(65535),
    },
};

const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "dithering",
        label_key: "dithering",
        heading_key: None,
        kind: OptionKind::Integer {
            min: 0,
            max: 8,
            default: 7,
        },
    },
    OptionSpec {
        key: "threshold",
        label_key: "transparency-threshold",
        heading_key: None,
        kind: OptionKind::Integer {
            min: 0,
            max: 255,
            default: 128,
        },
    },
];

/// The value of an option, which JFLib numbers from one.
fn biased(options: &Options, key: &str) -> io::Result<u32> {
    u32::try_from(options.integer(key)?)
        .ok()
        .and_then(|value| value.checked_add(1))
        .ok_or_else(invalid_option)
}

pub struct GifCodec;

impl Codec for GifCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode(input, job, img_gif::decode_ex, Loss::Animation)
    }

    fn options(&self) -> &[OptionSpec] {
        OPTIONS
    }

    fn encode(
        &self,
        document: &Document,
        options: &Options,
        output: &mut dyn Write,
        job: &Job,
    ) -> io::Result<()> {
        let settings = ImgOpt {
            dither: biased(options, "dithering")?,
            athresh: biased(options, "threshold")?,
            ..ImgOpt::default()
        };
        jflib::encode(document, None, settings, img_gif::encode_opt, output, job)
    }

    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        let threshold = options.integer("threshold").unwrap_or(128);
        for pixel in pixels {
            pixel.0[3] = if i64::from(pixel.0[3]) < threshold {
                0
            } else {
                255
            };
        }
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        if matches!(options.integer("threshold"), Ok(0)) {
            for loss in &mut losses {
                if *loss == Loss::TransparencyReduced {
                    *loss = Loss::TransparencyRemoved;
                }
            }
        }
        losses.push(Loss::Colors);
        losses
    }
}
