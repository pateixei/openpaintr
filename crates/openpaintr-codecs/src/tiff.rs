//! TIFF images, through JFLib.

use std::io::{self, Write};

use img_core::{ImgOpt, TIFC_DEFLATE, TIFC_LZW, TIFC_NONE, TIFC_PACKBITS};
use openpaintr_core::Document;

use crate::{
    Alpha, Blocks, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds,
    OptionKind, OptionSpec, Options, Probe, Source, invalid_option, jflib, losses_of, meta,
};

const FORMAT: Format = Format {
    id: "openpaintr.tiff",
    name_key: "tiff-image",
    name: "TIFF image",
    extensions: &["tif", "tiff"],
    media_type: "image/tiff",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::Full,
        animation: false,
        lossy: false,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: true,
            exif: true,
            xmp: true,
            iptc: true,
            blocks: Blocks::None,
        },
        max_side: None,
    },
};

/// Classic and big files, in either byte order.
const SIGNATURES: [&[u8]; 4] = [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"];

const COMPRESSIONS: [(&str, u32); 4] = [
    ("none", TIFC_NONE),
    ("lzw", TIFC_LZW),
    ("deflate", TIFC_DEFLATE),
    ("packbits", TIFC_PACKBITS),
];

const OPTIONS: &[OptionSpec] = &[OptionSpec {
    key: "compression",
    label_key: "tiff-compression",
    heading_key: None,
    kind: OptionKind::Choice {
        choices: &[
            Choice {
                value: COMPRESSIONS[0].0,
                label_key: "compression-none",
            },
            Choice {
                value: COMPRESSIONS[1].0,
                label_key: "compression-lzw",
            },
            Choice {
                value: COMPRESSIONS[2].0,
                label_key: "compression-deflate",
            },
            Choice {
                value: COMPRESSIONS[3].0,
                label_key: "compression-packbits",
            },
        ],
        default: "lzw",
    },
}];

pub struct TiffCodec;

impl Codec for TiffCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if SIGNATURES
            .iter()
            .any(|signature| head.starts_with(signature))
        {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        job.cancel.check()?;
        let bytes = job.limits.read_file(input)?;
        let mut decoded = jflib::decode_bytes(&bytes, job, img_tiff::dec::decode, Loss::Pages)?;
        let metadata = meta::tiff::read(&bytes, &mut decoded.losses);
        meta::attach(&mut decoded.document, metadata, &mut decoded.losses);
        Ok(decoded)
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let _ = options;
        let mut losses = losses_of(&FORMAT, document);
        let metadata = document.metadata();
        if (meta::tiff::drops_thumbnail(metadata) || meta::tiff::drops_packet(metadata))
            && !losses.contains(&Loss::Metadata)
        {
            losses.push(Loss::Metadata);
        }
        if meta::exif::has_maker_note(&metadata.exif) {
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
        let chosen = options.choice("compression")?;
        let (_, compression) = COMPRESSIONS
            .into_iter()
            .find(|(name, _)| *name == chosen)
            .ok_or_else(invalid_option)?;
        let settings = ImgOpt {
            tiffcomp: compression,
            ..ImgOpt::default()
        };
        let mut encoded = Vec::new();
        jflib::encode(
            document,
            None,
            settings,
            img_tiff::enc::encode,
            &mut encoded,
            job,
        )?;
        output.write_all(&meta::tiff::write(encoded, document)?)
    }
}
