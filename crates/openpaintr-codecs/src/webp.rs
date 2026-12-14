//! WebP images, through JFLib.

use std::io::{self, Write};

use img_core::{IOF_LOSSLESS, ImgOpt};
use openpaintr_core::Document;

use crate::{
    Alpha, Blocks, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds,
    OptionKind, OptionSpec, Options, Probe, Source, invalid_option, jflib, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.webp",
    name_key: "webp-image",
    name: "WebP image",
    extensions: &["webp"],
    media_type: "image/webp",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::Full,
        // Only the first frame of an animation opens.
        animation: false,
        // Unless the Lossless option is on; see `losses`.
        lossy: true,
        metadata: MetadataKinds {
            resolution: false,
            color_profile: true,
            exif: true,
            xmp: true,
            iptc: false,
            blocks: Blocks::None,
        },
        max_side: Some(16383),
    },
};

/// Paint.NET 5.2's options, names, ranges, and defaults.
const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "preset",
        label_key: "webp-preset",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: "default",
                    label_key: "webp-preset-default",
                },
                Choice {
                    value: "picture",
                    label_key: "webp-preset-picture",
                },
                Choice {
                    value: "photo",
                    label_key: "webp-preset-photo",
                },
                Choice {
                    value: "drawing",
                    label_key: "webp-preset-drawing",
                },
                Choice {
                    value: "icon",
                    label_key: "webp-preset-icon",
                },
                Choice {
                    value: "text",
                    label_key: "webp-preset-text",
                },
            ],
            default: "photo",
        },
    },
    QUALITY,
    OptionSpec {
        key: "effort",
        label_key: "encoder-effort",
        heading_key: None,
        kind: OptionKind::Integer {
            min: 0,
            max: 9,
            default: 7,
        },
    },
    LOSSLESS,
];

const QUALITY: OptionSpec = OptionSpec {
    key: "quality",
    label_key: "jpeg-quality",
    heading_key: None,
    kind: OptionKind::Integer {
        min: 0,
        max: 100,
        default: 95,
    },
};

const LOSSLESS: OptionSpec = OptionSpec {
    key: "lossless",
    label_key: "lossless",
    heading_key: None,
    kind: OptionKind::Toggle { default: false },
};

pub struct WebpCodec;

impl Codec for WebpCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode_with_metadata(
            input,
            job,
            img_webp::container::decode,
            Loss::Animation,
            FORMAT.capabilities.metadata,
        )
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        if options.toggle("lossless").unwrap_or(false) {
            losses.retain(|loss| *loss != Loss::Lossy);
        }
        if crate::meta::thumbnail_stays_old(document) {
            losses.push(Loss::StalePreview);
        }
        if crate::meta::maker_note_moved(document.metadata()) {
            losses.push(Loss::MakerNote);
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
        let preset = match options.choice("preset")? {
            "default" => img_webp::WPP_DEFAULT,
            "picture" => img_webp::WPP_PICTURE,
            "photo" => img_webp::WPP_PHOTO,
            "drawing" => img_webp::WPP_DRAWING,
            "icon" => img_webp::WPP_ICON,
            "text" => img_webp::WPP_TEXT,
            _ => return Err(invalid_option()),
        };
        let settings = ImgOpt {
            quality: jflib::quality(options)?,
            // JFLib's efforts are 1 to 9, 0 meaning its default; 0 and 1 both
            // pick libwebp's fastest method.
            effort: jflib::one_or_more(options.integer("effort")?)?,
            ddsfmt: preset,
            flags: if options.toggle("lossless")? {
                IOF_LOSSLESS
            } else {
                0
            },
            ..ImgOpt::default()
        };
        jflib::encode_with_metadata(
            document,
            None,
            settings,
            img_webp::container::encode,
            output,
            job,
            FORMAT.capabilities.metadata,
        )
    }
}
