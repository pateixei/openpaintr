//! DirectDraw Surface (DDS) textures, through JFLib.

use std::io::{self, Write};

use gfx::Surface;
use img_core::{IMF_FLOAT, IOF_CUBE_CROSS, IOF_MIPMAPS, IOF_SRGB, ImgDec, ImgMeta, ImgOpt};
use openpaintr_core::{Diagnostic, Document, Pixel};

use crate::{
    Alpha, Blocks, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds,
    OptionKind, OptionSpec, Options, Probe, Source, invalid_option, jflib, losses_of,
    messages::CUBE_CROSS_SHAPE,
};

const FORMAT: Format = Format {
    id: "openpaintr.dds",
    name_key: "dds-image",
    name: "DirectDraw Surface (DDS)",
    extensions: &["dds"],
    media_type: "image/vnd-ms.dds",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        // Some pixel formats keep less; see `losses`.
        alpha: Alpha::Full,
        animation: false,
        // Block compression and narrow formats; see `losses`.
        lossy: false,
        metadata: MetadataKinds {
            resolution: false,
            color_profile: false,
            exif: false,
            xmp: false,
            iptc: false,
            blocks: Blocks::None,
        },
        max_side: Some(16384),
    },
};

/// The pixel formats of Paint.NET 5.2's list that JFLib writes, in its order.
/// Not offered: BC3 (RXGB), BC4 (ATI1), BC5 (ATI2), R8G8B8X8, signed R8G8, and
/// R32 float.
const PIXEL_FORMATS: &[Choice] = &[
    Choice {
        value: "bc1",
        label_key: "dds-bc1",
    },
    Choice {
        value: "bc1-srgb",
        label_key: "dds-bc1-srgb",
    },
    Choice {
        value: "bc2",
        label_key: "dds-bc2",
    },
    Choice {
        value: "bc2-srgb",
        label_key: "dds-bc2-srgb",
    },
    Choice {
        value: "bc3",
        label_key: "dds-bc3",
    },
    Choice {
        value: "bc3-srgb",
        label_key: "dds-bc3-srgb",
    },
    Choice {
        value: "bc4",
        label_key: "dds-bc4",
    },
    Choice {
        value: "bc5",
        label_key: "dds-bc5",
    },
    Choice {
        value: "bc5-signed",
        label_key: "dds-bc5-signed",
    },
    Choice {
        value: "bc6h",
        label_key: "dds-bc6h",
    },
    Choice {
        value: "bc7",
        label_key: "dds-bc7",
    },
    Choice {
        value: "bc7-srgb",
        label_key: "dds-bc7-srgb",
    },
    Choice {
        value: "bgra8",
        label_key: "dds-bgra8",
    },
    Choice {
        value: "bgra8-srgb",
        label_key: "dds-bgra8-srgb",
    },
    Choice {
        value: "bgrx8",
        label_key: "dds-bgrx8",
    },
    Choice {
        value: "bgrx8-srgb",
        label_key: "dds-bgrx8-srgb",
    },
    Choice {
        value: "rgba8",
        label_key: "dds-rgba8",
    },
    Choice {
        value: "rgba8-srgb",
        label_key: "dds-rgba8-srgb",
    },
    Choice {
        value: "bgr5a1",
        label_key: "dds-bgr5a1",
    },
    Choice {
        value: "bgra4",
        label_key: "dds-bgra4",
    },
    Choice {
        value: "b5g6r5",
        label_key: "dds-b5g6r5",
    },
    Choice {
        value: "bgr8",
        label_key: "dds-bgr8",
    },
    Choice {
        value: "l8",
        label_key: "dds-l8",
    },
    Choice {
        value: "r8g8",
        label_key: "dds-r8g8",
    },
];

const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "format",
        label_key: "dds-format",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: PIXEL_FORMATS,
            default: "bc1",
        },
    },
    OptionSpec {
        key: "speed",
        label_key: "dds-speed",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: "fast",
                    label_key: "compression-fast",
                },
                Choice {
                    value: "medium",
                    label_key: "dds-speed-medium",
                },
                Choice {
                    value: "slow",
                    label_key: "dds-speed-slow",
                },
            ],
            default: "medium",
        },
    },
    OptionSpec {
        key: "metric",
        label_key: "dds-error-metric",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: "perceptual",
                    label_key: "dds-metric-perceptual",
                },
                Choice {
                    value: "uniform",
                    label_key: "dds-metric-uniform",
                },
            ],
            default: "perceptual",
        },
    },
    OptionSpec {
        key: "cube",
        label_key: "dds-cube-map",
        heading_key: None,
        kind: OptionKind::Toggle { default: false },
    },
    OptionSpec {
        key: "mipmaps",
        label_key: "dds-mipmaps",
        heading_key: None,
        kind: OptionKind::Toggle { default: false },
    },
    OptionSpec {
        key: "filter",
        label_key: "dds-mipmap-filter",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: "bicubic",
                    label_key: "bicubic",
                },
                Choice {
                    value: "bilinear",
                    label_key: "bilinear",
                },
                Choice {
                    value: "lanczos",
                    label_key: "dds-filter-lanczos",
                },
                Choice {
                    value: "fant",
                    label_key: "dds-filter-fant",
                },
                Choice {
                    value: "nearest",
                    label_key: "nearest",
                },
            ],
            default: "bicubic",
        },
    },
];

/// JFLib's number for a pixel format, and whether it is the sRGB twin.
fn pixel_format(value: &str) -> io::Result<(u32, bool)> {
    Ok(match value {
        "bc1" => (img_core::DDSF_BC1, false),
        "bc1-srgb" => (img_core::DDSF_BC1, true),
        "bc2" => (img_core::DDSF_BC2, false),
        "bc2-srgb" => (img_core::DDSF_BC2, true),
        "bc3" => (img_core::DDSF_BC3, false),
        "bc3-srgb" => (img_core::DDSF_BC3, true),
        "bc4" => (img_core::DDSF_BC4, false),
        "bc5" => (img_core::DDSF_BC5, false),
        "bc5-signed" => (img_dds::DDSF_BC5S, false),
        "bc6h" => (img_core::DDSF_BC6H, false),
        "bc7" => (img_core::DDSF_BC7, false),
        "bc7-srgb" => (img_core::DDSF_BC7, true),
        "bgra8" => (img_core::DDSF_BGRA8, false),
        "bgra8-srgb" => (img_core::DDSF_BGRA8, true),
        "bgrx8" => (img_core::DDSF_BGRX8, false),
        "bgrx8-srgb" => (img_core::DDSF_BGRX8, true),
        "rgba8" => (img_core::DDSF_RGBA8, false),
        "rgba8-srgb" => (img_core::DDSF_RGBA8, true),
        "bgr5a1" => (img_core::DDSF_BGR5A1, false),
        "bgra4" => (img_core::DDSF_BGRA4, false),
        "b5g6r5" => (img_core::DDSF_B5G6R5, false),
        "bgr8" => (img_dds::DDSF_BGR8, false),
        "l8" => (img_core::DDSF_L8, false),
        "r8g8" => (img_core::DDSF_R8G8, false),
        _ => return Err(invalid_option()),
    })
}

pub struct DdsCodec;

impl Codec for DdsCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(b"DDS ") {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        // Each mipmap level is a frame; the first is the full-size image.
        jflib::decode(input, job, decode_clamped, Loss::Mipmaps)
    }

    /// Layouts without alpha store the colors as they are, opaque.
    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        if options.choice("format").is_ok_and(without_alpha) {
            for pixel in pixels {
                pixel.0[3] = 255;
            }
        }
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        let format = options.choice("format").unwrap_or("bc1");
        let base = format.trim_end_matches("-srgb");
        let alpha = if without_alpha(format) {
            Some(Loss::TransparencyRemoved)
        } else if matches!(base, "bc1" | "bgr5a1") {
            Some(Loss::TransparencyReduced)
        } else {
            None
        };
        if let Some(alpha_loss) = alpha {
            let kept = document.composite().is_ok_and(|pixels| {
                if alpha_loss == Loss::TransparencyReduced {
                    pixels.iter().all(|pixel| matches!(pixel.0[3], 0 | 255))
                } else {
                    pixels.iter().all(|pixel| pixel.0[3] == 255)
                }
            });
            if !kept {
                losses.push(alpha_loss);
            }
        }
        if !matches!(base, "bgra8" | "bgrx8" | "rgba8" | "bgr8") {
            losses.push(Loss::Lossy);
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
        let (ddsfmt, srgb) = pixel_format(options.choice("format")?)?;
        let mut flags = if srgb { IOF_SRGB } else { 0 };
        if options.choice("metric")? == "uniform" {
            flags |= img_dds::IOF_DDS_UNIFORM;
        }
        if options.toggle("mipmaps")? {
            flags |= IOF_MIPMAPS;
        }
        if options.toggle("cube")? {
            // A horizontal cross of 4 x 3 square faces.
            let (width, height) = document.dimensions();
            if width % 4 != 0 || width / 4 * 3 != height {
                return Err(cube_cross_shape());
            }
            flags |= IOF_CUBE_CROSS;
        }
        let settings = ImgOpt {
            ddsfmt,
            flags,
            // JFLib's 1 to 3 are fast, 4 to 6 normal, 7 to 9 slow.
            effort: match options.choice("speed")? {
                "fast" => 2,
                "medium" => 5,
                _ => 8,
            },
            mipfilter: match options.choice("filter")? {
                "bicubic" => img_core::MIPF_CUBIC,
                "bilinear" => img_core::MIPF_LINEAR,
                "lanczos" => img_dds::MIPF_LANCZOS,
                "fant" => img_dds::MIPF_FANT,
                _ => img_core::MIPF_NEAREST,
            },
            ..ImgOpt::default()
        };
        jflib::encode(document, None, settings, img_dds::dds_encode, output, job)
    }
}

/// JFLib's DDS reader, whose floating-point formats (BC6H, half and single
/// floats) come out clamped to 0 to 1, as Paint.NET opens them: reported as
/// reduced to 8 bits rather than refused.
fn decode_clamped(
    bytes: &[u8],
    surface: &mut Surface,
    options: &ImgDec,
    meta: &mut ImgMeta,
) -> i32 {
    let code = img_dds::dds_decode(bytes, surface, options, meta);
    if meta.flags & IMF_FLOAT != 0 {
        meta.flags &= !IMF_FLOAT;
        meta.bits = meta.bits.max(16);
    }
    meta.frames = meta.frames.max(meta.texn);
    code
}

/// Whether the layout `format` has no alpha channel.
fn without_alpha(format: &str) -> bool {
    matches!(
        format.trim_end_matches("-srgb"),
        "bgrx8" | "b5g6r5" | "bgr8" | "l8" | "r8g8" | "bc4" | "bc5" | "bc5-signed" | "bc6h"
    )
}

fn cube_cross_shape() -> io::Error {
    Diagnostic::io(io::ErrorKind::InvalidInput, CUBE_CROSS_SHAPE)
}
