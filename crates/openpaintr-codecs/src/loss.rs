//! What is lost between a file and a document, in either direction.

use openpaintr_core::{Document, Message, Metadata, Resolution};

use crate::{Alpha, Blocks, Format, MetadataKinds};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    LayersMerged,
    TransparencyRemoved,
    TransparencyReduced,
    Lossy,
    Resolution,
    TooLarge,
    /// Only the first frame of an animation was opened.
    Animation,
    /// Only the first page of a file was opened.
    Pages,
    /// Only the full-size image of a texture was opened.
    Mipmaps,
    /// Samples of more than 8 bits were reduced.
    Depth,
    /// A save keeps at most 256 colors.
    Colors,
    /// A save does not keep the color profile.
    ColorProfile,
    /// A save does not keep all of the metadata.
    Metadata,
    /// The color profile of a file does not describe the opened image.
    ProfileDiscarded,
    /// Some of a file's metadata could not be kept.
    MetadataDiscarded,
    /// A save carries previews that show another picture.
    StalePreview,
    /// A save moves data of a camera maker, which may depend on its place.
    MakerNote,
    /// Paint.NET shows a layer's mode as Normal.
    MergeMode,
    /// A save carries a hidden layer with part of a picture that was cut.
    CutEdge,
    /// The colors are for a high dynamic range display and are shown without
    /// tone mapping.
    HdrNotToneMapped,
}

impl Loss {
    pub const ALL: [Self; 20] = [
        Self::LayersMerged,
        Self::TransparencyRemoved,
        Self::TransparencyReduced,
        Self::Lossy,
        Self::Resolution,
        Self::TooLarge,
        Self::Animation,
        Self::Pages,
        Self::Mipmaps,
        Self::Depth,
        Self::Colors,
        Self::ColorProfile,
        Self::Metadata,
        Self::ProfileDiscarded,
        Self::MetadataDiscarded,
        Self::StalePreview,
        Self::MakerNote,
        Self::MergeMode,
        Self::CutEdge,
        Self::HdrNotToneMapped,
    ];

    /// Whether the loss takes nothing the document holds: a warning about what
    /// a save carries.
    pub fn is_warning(self) -> bool {
        matches!(
            self,
            Self::StalePreview | Self::MakerNote | Self::MergeMode | Self::CutEdge
        )
    }

    /// The translation key and the English text.
    pub fn message(self) -> Message {
        let (key, text) = match self {
            Self::LayersMerged => (
                "loss.layers-merged",
                "The visible layers will be merged into one.",
            ),
            Self::TransparencyRemoved => {
                ("loss.transparency-removed", "Transparency will be removed.")
            }
            Self::TransparencyReduced => (
                "loss.transparency-reduced",
                "Partial transparency will become fully transparent or opaque.",
            ),
            Self::Lossy => ("loss.lossy", "Compression will discard image detail."),
            Self::Resolution => ("loss.resolution", "The print resolution will not be saved."),
            Self::TooLarge => ("loss.too-large", "The image is too large for this format."),
            Self::Colors => ("loss.colors", "Colors will be reduced to 256."),
            Self::ColorProfile => ("loss.color-profile", "The color profile will not be saved."),
            Self::Metadata => ("loss.metadata", "Some metadata will not be saved."),
            Self::ProfileDiscarded => (
                "loss.profile-discarded",
                "The file's color profile does not fit the opened image and was not kept.",
            ),
            Self::MetadataDiscarded => (
                "loss.metadata-discarded",
                "Some of the file's metadata could not be kept.",
            ),
            Self::StalePreview => (
                "loss.stale-preview",
                "Previews and other pictures in the metadata will still show the original image.",
            ),
            Self::MakerNote => (
                "loss.maker-note",
                "Camera maker data will move and may no longer be readable.",
            ),
            Self::MergeMode => (
                "loss.merge-mode",
                "Paint.NET has no Merge mode and will show these layers as Normal; show the cut edge layer there, or merge them down, to keep the picture.",
            ),
            Self::CutEdge => (
                "loss.cut-edge",
                "A hidden layer keeps the edges of cut pieces, with that part of the picture, even if the pieces were deleted; delete the layer to remove it.",
            ),
            Self::Animation => ("loss.animation", "Only the first frame was opened."),
            Self::Pages => ("loss.pages", "Only the first page was opened."),
            Self::Mipmaps => (
                "loss.mipmaps",
                "Only the first full-size image of the texture was opened, without its mipmaps, other faces, or other array elements.",
            ),
            Self::Depth => ("loss.depth", "Colors were reduced to 8 bits per channel."),
            Self::HdrNotToneMapped => (
                "loss.hdr-not-tone-mapped",
                "The file's colors are for a high dynamic range display and are shown without tone mapping, so they look dull.",
            ),
        };
        Message { key, text }
    }
}

/// What the capabilities of `format` say a save of `document` would not keep.
pub fn losses_of(format: &Format, document: &Document) -> Vec<Loss> {
    let capabilities = format.capabilities;
    let (width, height) = document.dimensions();
    let metadata = document.metadata();
    [
        (
            !capabilities.layers && document.layer_count() > 1,
            Loss::LayersMerged,
        ),
        (capabilities.alpha == Alpha::None, Loss::TransparencyRemoved),
        (
            capabilities.alpha == Alpha::Binary,
            Loss::TransparencyReduced,
        ),
        (capabilities.lossy, Loss::Lossy),
        (
            !capabilities.metadata.resolution && metadata.resolution != Resolution::default(),
            Loss::Resolution,
        ),
        (
            capabilities
                .max_side
                .is_some_and(|side| width.max(height) > side),
            Loss::TooLarge,
        ),
        (
            !capabilities.metadata.color_profile && !metadata.color_profile.is_empty(),
            Loss::ColorProfile,
        ),
        (
            loses_metadata(capabilities.metadata, metadata)
                || capabilities.metadata.blocks != Blocks::All && document.has_unread_pdn_items(),
            Loss::Metadata,
        ),
    ]
    .into_iter()
    .filter_map(|(lost, loss)| lost.then_some(loss))
    .collect()
}

/// Whether `metadata` holds something, besides resolution and profile, that a
/// format keeping `kinds` leaves out.
fn loses_metadata(kinds: MetadataKinds, metadata: &Metadata) -> bool {
    !kinds.exif && !metadata.exif.is_empty()
        || !kinds.xmp && !metadata.xmp.is_empty()
        || !kinds.iptc && !(metadata.iptc.is_empty() && metadata.photoshop.is_empty())
        || metadata.blocks.iter().any(|block| match kinds.blocks {
            Blocks::All => false,
            Blocks::Of(format) => block.format != format,
            Blocks::None => true,
        })
}
