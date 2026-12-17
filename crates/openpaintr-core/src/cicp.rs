//! The `cICP` chunk of a PNG file: the color space of its pixels as four ITU-T
//! H.273 code points (primaries, transfer function, matrix, and range).
//!
//! A file that names sRGB or Display P3 this way is opened with the matching
//! profile, and a profile change keeps the chunk true.

use crate::{Block, BlockFormat, BuiltinProfile};

/// The kind of a PNG `cICP` chunk, as a block of metadata.
const KIND: u32 = u32::from_be_bytes(*b"cICP");

/// What a `cICP` chunk says of the colors of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cicp {
    /// sRGB: BT.709 primaries and the sRGB curve.
    Srgb,
    /// Display P3: P3 primaries with a D65 white and the sRGB curve.
    DisplayP3,
    /// A high dynamic range transfer function: PQ or HLG.
    Hdr,
    /// Anything else, or a chunk that cannot be read.
    Other,
}

/// What the data of a `cICP` chunk says.
pub fn describe(data: &[u8]) -> Cicp {
    let Some(&[primaries, transfer, matrix, range]) = data.first_chunk::<4>() else {
        return Cicp::Other;
    };
    if matches!(transfer, 16 | 18) {
        return Cicp::Hdr;
    }
    // Pixels of RGB, in the full range.
    if matrix != 0 || range != 1 {
        return Cicp::Other;
    }
    match (primaries, transfer) {
        (1, 13) => Cicp::Srgb,
        (12, 13) => Cicp::DisplayP3,
        _ => Cicp::Other,
    }
}

/// The profile that a file stating `cicp` is opened with, if there is one. sRGB
/// is what a document without a profile is.
pub fn profile_of(cicp: Cicp) -> Option<&'static [u8]> {
    match cicp {
        Cicp::DisplayP3 => Some(BuiltinProfile::DisplayP3.bytes()),
        _ => None,
    }
}

/// The data of the `cICP` chunk that states the space of `profile` (empty for
/// sRGB), if the space has a code.
fn stating(profile: &[u8]) -> Option<[u8; 4]> {
    if profile.is_empty() || profile == BuiltinProfile::Srgb.bytes() {
        Some([1, 13, 0, 1])
    } else if profile == BuiltinProfile::DisplayP3.bytes() {
        Some([12, 13, 0, 1])
    } else {
        None
    }
}

/// `blocks` after the document has taken `profile`: a `cICP` chunk of sRGB or
/// Display P3 states the new space, or goes if the space has no code, since the
/// profile now says it. Other chunks, those of HDR included, stay as they are.
pub(crate) fn corrected(blocks: &[Block], profile: &[u8]) -> Vec<Block> {
    blocks
        .iter()
        .filter_map(|block| {
            let describes = block.format == BlockFormat::Png
                && block.kind == KIND
                && matches!(describe(&block.data), Cicp::Srgb | Cicp::DisplayP3);
            if !describes {
                return Some(block.clone());
            }
            stating(profile).map(|data| Block {
                data: data.to_vec(),
                ..block.clone()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_points_name_srgb_display_p3_and_hdr() {
        assert_eq!(describe(&[1, 13, 0, 1]), Cicp::Srgb);
        assert_eq!(describe(&[12, 13, 0, 1]), Cicp::DisplayP3);
        assert_eq!(describe(&[9, 16, 0, 1]), Cicp::Hdr);
        assert_eq!(describe(&[9, 18, 0, 1]), Cicp::Hdr);
        // Not RGB or not the full range, an unknown space, or cut short.
        assert_eq!(describe(&[1, 13, 1, 1]), Cicp::Other);
        assert_eq!(describe(&[1, 13, 0, 0]), Cicp::Other);
        assert_eq!(describe(&[9, 14, 0, 1]), Cicp::Other);
        assert_eq!(describe(&[1, 13]), Cicp::Other);
        assert_eq!(describe(&[]), Cicp::Other);
    }

    fn chunk(data: &[u8]) -> Block {
        Block {
            format: BlockFormat::Png,
            kind: KIND,
            place: crate::BlockPlace::Before,
            data: data.to_vec(),
        }
    }

    #[test]
    fn a_profile_change_keeps_the_chunk_true() {
        let p3 = BuiltinProfile::DisplayP3.bytes();
        let srgb = [chunk(&[1, 13, 0, 1])];
        assert_eq!(corrected(&srgb, p3)[0].data, [12, 13, 0, 1]);
        assert_eq!(corrected(&srgb, &[])[0].data, [1, 13, 0, 1]);
        assert_eq!(
            corrected(&[chunk(&[12, 13, 0, 1])], &[])[0].data,
            [1, 13, 0, 1]
        );
        // A space without a code: the profile says it, and the chunk goes.
        assert!(corrected(&srgb, BuiltinProfile::AdobeRgb.bytes()).is_empty());
        // HDR and unknown chunks stay.
        let hdr = [chunk(&[9, 16, 0, 1]), chunk(&[9, 14, 0, 1])];
        assert_eq!(corrected(&hdr, p3), hdr);
    }
}
