//! JPEG images, through JFLib.

use std::io::{self, Write};

use img_core::ImgOpt;
use openpaintr_core::{BlockFormat, BlockPlace, Document, Pixel};

use crate::{
    Alpha, Blocks, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds,
    OptionKind, OptionSpec, Options, Probe, Source, invalid_option, jflib, losses_of, meta,
};

const FORMAT: Format = Format {
    id: "openpaintr.jpeg",
    name_key: "jpeg-image",
    name: "JPEG image",
    extensions: &["jpg", "jpeg", "jpe", "jfif"],
    media_type: "image/jpeg",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::None,
        animation: false,
        lossy: true,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: true,
            exif: true,
            xmp: true,
            iptc: true,
            blocks: Blocks::Of(BlockFormat::Jpeg),
        },
        max_side: Some(65535),
    },
};

const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "quality",
        label_key: "jpeg-quality",
        heading_key: None,
        kind: OptionKind::Integer {
            min: 1,
            max: 100,
            default: 90,
        },
    },
    OptionSpec {
        key: "chroma",
        label_key: "chroma",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: "420",
                    label_key: "chroma-420",
                },
                Choice {
                    value: "444",
                    label_key: "chroma-444",
                },
            ],
            default: "420",
        },
    },
    OptionSpec {
        key: "background",
        label_key: "background-color",
        heading_key: None,
        kind: OptionKind::Color {
            default: [255, 255, 255],
        },
    },
];

pub struct JpegCodec;

impl Codec for JpegCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(&[0xff, 0xd8, 0xff]) {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        job.cancel.check()?;
        let bytes = job.limits.read_file(input)?;
        let mut decoded = jflib::decode_bytes(&bytes, job, img_jpeg::decode_ex, Loss::Pages)?;
        let metadata = meta::jpeg::read(&bytes, &mut decoded.losses);
        meta::attach(&mut decoded.document, metadata, &mut decoded.losses);
        Ok(decoded)
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let _ = options;
        let mut losses = losses_of(&FORMAT, document);
        if meta::jpeg::cannot_hold(document.metadata()) && !losses.contains(&Loss::Metadata) {
            losses.push(Loss::Metadata);
        }
        let trailer =
            document.metadata().blocks.iter().any(|block| {
                block.format == BlockFormat::Jpeg && block.place == BlockPlace::Trailer
            });
        if trailer && !document.has_source_picture() || meta::thumbnail_stays_old(document) {
            losses.push(Loss::StalePreview);
        }
        if meta::maker_note_moved(document.metadata()) {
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
        let settings = ImgOpt {
            quality: u32::try_from(options.integer("quality")?).map_err(|_| invalid_option())?,
            chroma: options
                .choice("chroma")?
                .parse()
                .map_err(|_| invalid_option())?,
            ..ImgOpt::default()
        };
        let background = Some(options.color("background")?);
        let mut encoded = Vec::new();
        jflib::encode(
            document,
            background,
            settings,
            img_jpeg::encode_opt,
            &mut encoded,
            job,
        )?;
        output.write_all(&meta::jpeg::write(encoded, document)?)
    }

    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        crate::flatten_preview(options, pixels);
    }
}
