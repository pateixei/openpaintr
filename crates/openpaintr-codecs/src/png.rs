//! PNG images, through the core's reader and writer.

use std::io::{self, Cursor, Write};

use openpaintr_core::{BlockFormat, Document, Pixel, PngCompression, PngDepth};

use crate::{
    Alpha, Blocks, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds,
    OptionKind, OptionSpec, Options, Probe, Source, invalid_option, losses_of, meta,
};

const FORMAT: Format = Format {
    id: "openpaintr.png",
    name_key: "png-image",
    name: "PNG image",
    extensions: &["png"],
    media_type: "image/png",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::Full,
        // Only the first image of an animation opens.
        animation: false,
        lossy: false,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: true,
            exif: true,
            xmp: true,
            iptc: false,
            blocks: Blocks::Of(BlockFormat::Png),
        },
        max_side: None,
    },
};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

const DEPTHS: [(&str, PngDepth); 3] = [
    ("rgba32", PngDepth::Rgba32),
    ("rgb24-white", PngDepth::Rgb24White),
    ("rgb24-black", PngDepth::Rgb24Black),
];

/// The depth that stores a palette of 256 colors.
const PALETTE: &str = "palette";

const COMPRESSIONS: [(&str, PngCompression); 4] = [
    ("none", PngCompression::None),
    ("fast", PngCompression::Fast),
    ("balanced", PngCompression::Balanced),
    ("high", PngCompression::High),
];

const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "depth",
        label_key: "color-depth",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: DEPTHS[0].0,
                    label_key: "png-rgba32",
                },
                Choice {
                    value: DEPTHS[1].0,
                    label_key: "png-rgb-white",
                },
                Choice {
                    value: DEPTHS[2].0,
                    label_key: "png-rgb-black",
                },
                Choice {
                    value: PALETTE,
                    label_key: "png-palette",
                },
            ],
            default: "rgba32",
        },
    },
    OptionSpec {
        key: "compression",
        label_key: "png-compression",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: COMPRESSIONS[0].0,
                    label_key: "compression-none",
                },
                Choice {
                    value: COMPRESSIONS[1].0,
                    label_key: "compression-fast",
                },
                Choice {
                    value: COMPRESSIONS[2].0,
                    label_key: "compression-balanced",
                },
                Choice {
                    value: COMPRESSIONS[3].0,
                    label_key: "compression-high",
                },
            ],
            default: "balanced",
        },
    },
];

/// What the value chosen for `key` stands for.
fn chosen<T: Copy>(options: &Options, key: &str, values: &[(&str, T)]) -> io::Result<T> {
    let choice = options.choice(key)?;
    values
        .iter()
        .find(|(name, _)| *name == choice)
        .map(|&(_, value)| value)
        .ok_or_else(invalid_option)
}

pub struct PngCodec;

impl Codec for PngCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(SIGNATURE) {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        job.cancel.check()?;
        let bytes = job.limits.read_file(input)?;
        let (mut document, animated) =
            Document::read_png_within(Cursor::new(&bytes), &job.limits, job.cancel)?;
        let mut losses = if animated {
            vec![Loss::Animation]
        } else {
            Vec::new()
        };
        let profile = document.metadata().color_profile.clone();
        let metadata = meta::png::read(&bytes, &profile, &mut losses);
        meta::attach(&mut document, metadata, &mut losses);
        Ok(Decoded { document, losses })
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
        let compression = chosen(options, "compression", &COMPRESSIONS)?;
        let mut encoded = Vec::new();
        if options.choice("depth")? == PALETTE {
            document.write_png_palette(&mut encoded, compression, job.cancel)?;
        } else {
            document.write_png_cancellable(
                &mut encoded,
                chosen(options, "depth", &DEPTHS)?,
                compression,
                job.cancel,
                job.progress,
            )?;
        }
        output.write_all(&meta::png::write(encoded, document)?)
    }

    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        if options.choice("depth").is_ok_and(|depth| depth == PALETTE) {
            for pixel in pixels {
                pixel.0[3] = if pixel.0[3] < 128 { 0 } else { 255 };
            }
        } else if let Ok(depth) = chosen(options, "depth", &DEPTHS) {
            for pixel in pixels {
                *pixel = depth.flatten_pixel(*pixel);
            }
        }
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        if chosen(options, "depth", &DEPTHS).is_ok_and(|depth| depth.background().is_some()) {
            losses.push(Loss::TransparencyRemoved);
        }
        if options.choice("depth").is_ok_and(|depth| depth == PALETTE) {
            losses.extend([Loss::TransparencyReduced, Loss::Colors]);
        }
        if meta::png::drops_chunks(document) && !losses.contains(&Loss::Metadata) {
            losses.push(Loss::Metadata);
        }
        if meta::png::has_trailer(document) && !document.has_source_picture()
            || meta::thumbnail_stays_old(document)
        {
            losses.push(Loss::StalePreview);
        }
        if meta::maker_note_moved(document.metadata()) {
            losses.push(Loss::MakerNote);
        }
        losses
    }
}
