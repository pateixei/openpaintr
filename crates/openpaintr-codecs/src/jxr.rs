//! JPEG XR images, through JFLib.

use std::io::{self, Write};

use img_core::{IOF_LOSSLESS, ImgOpt};
use openpaintr_core::{Document, Pixel};

use crate::{
    Alpha, Blocks, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds,
    OptionKind, OptionSpec, Options, Probe, Source, jflib, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.jxr",
    name_key: "jxr-image",
    name: "JPEG XR image",
    extensions: &["jxr", "wdp", "wmp"],
    media_type: "image/jxr",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        // Unless the bit depth is 24; see `losses`.
        alpha: Alpha::Full,
        animation: false,
        // Unless the quality is 100; see `losses`.
        lossy: true,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: true,
            exif: false,
            xmp: true,
            iptc: false,
            blocks: Blocks::None,
        },
        max_side: Some(65535),
    },
};

/// Paint.NET 5.2's options, names, ranges, and defaults.
const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "quality",
        label_key: "jpeg-quality",
        heading_key: None,
        kind: OptionKind::Integer {
            min: 0,
            max: 100,
            default: 90,
        },
    },
    OptionSpec {
        key: "depth",
        label_key: "color-depth",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: "auto",
                    label_key: "jxr-depth-auto",
                },
                Choice {
                    value: "32",
                    label_key: "png-rgba32",
                },
                Choice {
                    value: "24",
                    label_key: "depth-24",
                },
            ],
            default: "auto",
        },
    },
];

/// Quality 100 is lossless, as in Windows' JPEG XR encoder, which Paint.NET
/// uses.
const LOSSLESS_QUALITY: i64 = 100;

/// What 24 bits flatten transparency onto; Paint.NET offers no choice.
const WHITE: [u8; 3] = [255, 255, 255];

pub struct JxrCodec;

impl Codec for JxrCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(b"II\xbc\x01") || head.starts_with(b"II\xbc\x00") {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode_with_metadata(
            input,
            job,
            img_jxr::decode,
            Loss::Animation,
            FORMAT.capabilities.metadata,
        )
    }

    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        if options.choice("depth").is_ok_and(|depth| depth == "24") {
            crate::flatten_onto(pixels, WHITE);
        }
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        if options.integer("quality").unwrap_or(0) >= LOSSLESS_QUALITY {
            losses.retain(|loss| *loss != Loss::Lossy);
        }
        if options.choice("depth").is_ok_and(|depth| depth == "24")
            && !document
                .composite()
                .is_ok_and(|pixels| pixels.iter().all(|pixel| pixel.0[3] == 255))
        {
            losses.push(Loss::TransparencyRemoved);
        }
        losses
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
        let (bitdepth, background) = match options.choice("depth")? {
            "32" => (32, None),
            // Without an alpha channel, transparency is flattened onto white.
            "24" => (24, Some(WHITE)),
            _ => (0, None),
        };
        let lossless = options.integer("quality")? >= LOSSLESS_QUALITY;
        let settings = ImgOpt {
            quality: jflib::quality(options)?,
            bitdepth,
            flags: if lossless { IOF_LOSSLESS } else { 0 },
            ..ImgOpt::default()
        };
        jflib::encode_with_metadata(
            document,
            background,
            settings,
            img_jxr::enc::encode,
            output,
            job,
            FORMAT.capabilities.metadata,
        )
    }
}
