//! JPEG XL images, through JFLib, written with its full encoder (a port of
//! libjxl's).

use std::io::{self, Write};

use img_core::{IOF_LOSSLESS, ImgOpt};
use openpaintr_core::Document;

use crate::{
    Alpha, Blocks, Capabilities, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, Probe, Source, invalid_option, jflib, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.jxl",
    name_key: "jxl-image",
    name: "JPEG XL image",
    extensions: &["jxl"],
    media_type: "image/jxl",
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
        key: "lossless",
        label_key: "lossless",
        heading_key: None,
        kind: OptionKind::Toggle { default: false },
    },
    OptionSpec {
        key: "effort",
        label_key: "encoder-effort",
        heading_key: None,
        kind: OptionKind::Integer {
            min: 1,
            max: 9,
            default: 7,
        },
    },
];

pub struct JxlCodec;

impl Codec for JxlCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        const CONTAINER: &[u8] = b"\0\0\0\x0cJXL \r\n\x87\n";
        if head.starts_with(&[0xff, 0x0a]) || head.starts_with(CONTAINER) {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode_with_metadata(
            input,
            job,
            img_jxl::decode,
            Loss::Animation,
            FORMAT.capabilities.metadata,
        )
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        if options.toggle("lossless").unwrap_or(false)
            || options.integer("quality").unwrap_or(0) >= 100
        {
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
        // Without it, JFLib writes with its compact writer, which has no
        // effort. Installing it again is harmless.
        img_jxl_enc::use_static();
        let settings = ImgOpt {
            quality: jflib::quality(options)?,
            effort: u32::try_from(options.integer("effort")?).map_err(|_| invalid_option())?,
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
            img_jxl::enc::encode,
            output,
            job,
            FORMAT.capabilities.metadata,
        )
    }
}
