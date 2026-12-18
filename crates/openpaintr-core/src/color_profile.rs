//! Color profiles: the spaces OpenPaintR provides itself, and the conversion of
//! pixels between two profiles.
//!
//! A document's pixels are in the space its profile describes; without one,
//! in sRGB. Layers hold straight (not premultiplied) alpha, which a conversion
//! leaves as it is.

use std::io;

use img_core::icc_xform::{self, IccXform};

use crate::{
    Document, MAX_METADATA_BLOCK, Metadata, Pixel, diagnostic::msg, for_each_row_with,
    invalid_input,
};

/// A color space with a profile built into the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinProfile {
    Srgb,
    AdobeRgb,
    DisplayP3,
    ProPhotoRgb,
}

impl BuiltinProfile {
    pub const ALL: [Self; 4] = [
        Self::Srgb,
        Self::AdobeRgb,
        Self::DisplayP3,
        Self::ProPhotoRgb,
    ];

    /// The key that names the space in the translation catalogs.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Srgb => "color-profile-srgb",
            Self::AdobeRgb => "color-profile-adobe-rgb",
            Self::DisplayP3 => "color-profile-display-p3",
            Self::ProPhotoRgb => "color-profile-prophoto-rgb",
        }
    }

    /// The bytes of the ICC profile.
    pub fn bytes(self) -> &'static [u8] {
        let id = match self {
            Self::Srgb => icc_xform::ICC_BI_SRGB,
            Self::AdobeRgb => icc_xform::ICC_BI_A98,
            Self::DisplayP3 => icc_xform::ICC_BI_P3,
            Self::ProPhotoRgb => icc_xform::ICC_BI_ROMM,
        };
        icc_xform::icc_builtin(id).expect("the library holds every built-in profile")
    }
}

/// A conversion of pixels from one profile to another.
///
/// Rendering intent is relative colorimetric. An empty profile stands for the
/// built-in sRGB.
pub struct ProfileTransform {
    xform: IccXform,
}

impl ProfileTransform {
    /// A transform from `source` to `target`, both ICC profile bytes (empty for
    /// sRGB). Profiles that are damaged, too large, or not RGB or gray (CMYK,
    /// Lab, device links) are refused.
    pub fn new(source: &[u8], target: &[u8], black_point_compensation: bool) -> io::Result<Self> {
        fn profile(bytes: &[u8]) -> Option<&[u8]> {
            (!bytes.is_empty()).then_some(bytes)
        }
        if source.len() > MAX_METADATA_BLOCK || target.len() > MAX_METADATA_BLOCK {
            return Err(invalid_input(msg::METADATA_TOO_LARGE));
        }
        let flags = if black_point_compensation {
            icc_xform::ICF_BPC
        } else {
            0
        };
        IccXform::build(
            profile(source),
            profile(target),
            icc_xform::ICC_RELATIVE,
            flags,
        )
        .map(|xform| Self { xform })
        .map_err(|_| invalid_input(msg::UNSUPPORTED_PROFILE))
    }

    /// Whether the conversion leaves every pixel as it is.
    pub fn is_identity(&self) -> bool {
        self.xform.kind() == icc_xform::ICX_IDENTITY
    }

    /// Converts the color of each pixel of `pixels`, which `width` pixels make a
    /// row of, and leaves the alpha.
    pub fn apply(&self, pixels: &mut [Pixel], width: usize) {
        if self.is_identity() {
            return;
        }
        for_each_row_with(pixels, width.max(1), Vec::<u8>::new, |bytes, _, row| {
            // The library reads blue first.
            bytes.clear();
            bytes.extend(row.iter().flat_map(|Pixel([r, g, b, a])| [*b, *g, *r, *a]));
            self.xform.row_in_place(bytes);
            let (converted, _) = bytes.as_chunks::<4>();
            for (pixel, [b, g, r, _]) in row.iter_mut().zip(converted) {
                *pixel = Pixel([*r, *g, *b, pixel.0[3]]);
            }
        });
    }
}

/// Whether the profiles `a` and `b` name the same space by their bytes: equal
/// bytes, or no profile (which means sRGB) and the built-in sRGB. Different
/// profiles are never taken for the same, even where a conversion between
/// them would leave the pixels as they are.
pub fn same_profile(a: &[u8], b: &[u8]) -> bool {
    let srgb = |profile: &[u8]| profile.is_empty() || profile == BuiltinProfile::Srgb.bytes();
    a == b || (srgb(a) && srgb(b))
}

/// The profile as the program uses it: one that cannot be used counts as sRGB,
/// which is empty, as the view shows it.
fn effective(profile: &[u8]) -> &[u8] {
    if check_profile(profile).is_ok() {
        profile
    } else {
        &[]
    }
}

/// Converts `pixels`, rows of `width`, from the space of the profile `from` to
/// that of `to`, so that the colors look the same. A profile that cannot be used
/// counts as sRGB. Returns whether any pixel could change.
pub fn convert_pixels(
    pixels: &mut [Pixel],
    width: usize,
    from: &[u8],
    to: &[u8],
) -> io::Result<bool> {
    let Some(transform) = paste_transform(from, to)? else {
        return Ok(false);
    };
    transform.apply(pixels, width);
    Ok(true)
}

/// The transform that [`convert_pixels`] uses from `from` to `to`, or `None`
/// where it would leave every pixel as it is.
fn paste_transform(from: &[u8], to: &[u8]) -> io::Result<Option<ProfileTransform>> {
    let (from, to) = (effective(from), effective(to));
    if same_profile(from, to) {
        return Ok(None);
    }
    let transform = ProfileTransform::new(from, to, true)?;
    Ok((!transform.is_identity()).then_some(transform))
}

/// Whether `profile` can be used to show and convert pixels.
pub fn check_profile(profile: &[u8]) -> io::Result<()> {
    ProfileTransform::new(profile, &[], false).map(drop)
}

impl Document {
    /// Whether giving the document `profile` would change nothing: it names the
    /// space the document has (see [`same_profile`]) and the file's chunks
    /// already say that space.
    pub fn has_profile(&self, profile: &[u8]) -> bool {
        same_profile(&self.metadata().color_profile, profile)
            && crate::cicp::corrected(&self.metadata().blocks, profile) == self.metadata().blocks
    }

    /// The metadata with `profile`, and a `cICP` chunk that states the new
    /// space.
    fn metadata_with(&self, profile: &[u8]) -> Metadata {
        let mut metadata = self.metadata().clone();
        // A chunk left as it was would contradict the profile, so the chunks
        // follow it; the ones that already agree stay.
        metadata.blocks = crate::cicp::corrected(&metadata.blocks, profile);
        metadata.color_profile = profile.to_vec();
        metadata
    }

    /// Gives the document `profile` (empty for none, which means sRGB) and keeps
    /// the pixel values, so that the colors look different. A profile that
    /// cannot be used is refused and nothing changes.
    pub fn assign_profile(&mut self, profile: &[u8]) -> io::Result<()> {
        check_profile(profile)?;
        self.set_metadata(self.metadata_with(profile))
    }

    /// Converts the pixels of every layer from the document's profile to the
    /// `target` one, as [`convert_pixels`] does, and gives the document that
    /// profile: for layers that arrive from another document. Returns whether
    /// any pixel could change. On failure nothing changes.
    pub fn adopt_profile(&mut self, target: &[u8]) -> io::Result<bool> {
        let source = &self.metadata().color_profile;
        if source == target {
            return Ok(false);
        }
        // One transform for every layer; the layers are copied only when it
        // writes them.
        let transform = paste_transform(source, target)?;
        let Some(transform) = transform else {
            self.set_metadata(self.metadata_with(target))?;
            return Ok(false);
        };
        self.convert_layers(&transform, target)?;
        Ok(true)
    }

    /// Converts the pixels of every layer from the document's profile to
    /// `target`, so that the colors look the same, and gives the document that
    /// profile. On failure nothing changes.
    pub fn convert_profile(
        &mut self,
        target: &[u8],
        black_point_compensation: bool,
    ) -> io::Result<()> {
        let transform = ProfileTransform::new(
            &self.metadata().color_profile,
            target,
            black_point_compensation,
        )?;
        self.convert_layers(&transform, target)
    }

    /// Applies `transform` to every layer and gives the document `target`. On
    /// failure nothing changes.
    fn convert_layers(&mut self, transform: &ProfileTransform, target: &[u8]) -> io::Result<()> {
        if transform.is_identity() {
            // The layers stay shared with whoever holds them.
            return self.set_metadata(self.metadata_with(target));
        }
        let width = self.dimensions().0 as usize;
        let before: Vec<_> = (0..self.layer_count())
            .filter_map(|layer| self.layer_pixels_shared(layer))
            .collect();
        let result = (0..self.layer_count()).try_for_each(|layer| {
            transform.apply(self.layer_pixels_mut(layer)?, width);
            Ok(())
        });
        let result = result.and_then(|()| self.set_metadata(self.metadata_with(target)));
        if result.is_err() {
            for (layer, mut pixels) in before.into_iter().enumerate() {
                let _ = self.swap_layer_pixels(layer, &mut pixels);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_profile_has_bytes_and_a_name() {
        for profile in BuiltinProfile::ALL {
            let bytes = profile.bytes();
            assert!(bytes.len() > 128, "{profile:?}");
            let metadata = crate::Metadata {
                color_profile: bytes.to_vec(),
                ..crate::Metadata::default()
            };
            assert!(metadata.profile_name().is_some(), "{profile:?}");
        }
    }

    fn pixels() -> Vec<Pixel> {
        // Inside the sRGB gamut, so that a trip through Display P3 loses nothing.
        (0..4096_u32)
            .map(|i| {
                let [r, g, b, a] = i.wrapping_mul(2_654_435_761).to_le_bytes();
                Pixel([40 + r / 2, 40 + g / 2, 40 + b / 2, a])
            })
            .collect()
    }

    #[test]
    fn srgb_to_srgb_changes_nothing() {
        let transform = ProfileTransform::new(&[], BuiltinProfile::Srgb.bytes(), false).unwrap();
        assert!(transform.is_identity());
        let mut converted = pixels();
        transform.apply(&mut converted, 64);
        assert_eq!(converted, pixels());
    }

    #[test]
    fn srgb_red_in_display_p3_is_less_saturated() {
        let transform =
            ProfileTransform::new(&[], BuiltinProfile::DisplayP3.bytes(), false).unwrap();
        let mut red = [Pixel([255, 0, 0, 77]), Pixel([0, 255, 0, 255])];
        transform.apply(&mut red, 2);
        // The known coordinates of sRGB red and green in Display P3, within two
        // levels; the alpha stays.
        let close =
            |got: [u8; 3], want: [u8; 3]| got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2);
        let [r, g] = red;
        assert!(close([r.0[0], r.0[1], r.0[2]], [234, 51, 35]), "{r:?}");
        assert_eq!(r.0[3], 77);
        assert!(close([g.0[0], g.0[1], g.0[2]], [117, 251, 76]), "{g:?}");
    }

    /// Four levels, not two: the middle space holds 8 bits, and near black a
    /// gamma 2.2 space has fewer steps than sRGB. The comparison with LittleCMS
    /// is a separate test.
    #[test]
    fn a_round_trip_through_every_built_in_space_stays_within_four_levels() {
        for profile in BuiltinProfile::ALL {
            let there = ProfileTransform::new(&[], profile.bytes(), false).unwrap();
            let back = ProfileTransform::new(profile.bytes(), &[], false).unwrap();
            let mut converted = pixels();
            there.apply(&mut converted, 64);
            back.apply(&mut converted, 64);
            for (got, want) in converted.iter().zip(pixels()) {
                for channel in 0..3 {
                    assert!(
                        got.0[channel].abs_diff(want.0[channel]) <= 4,
                        "{profile:?} {got:?} {want:?}"
                    );
                }
                assert_eq!(got.0[3], want.0[3]);
            }
        }
    }

    #[test]
    fn profiles_that_cannot_be_used_are_refused() {
        for bytes in [&[1_u8; 10][..], &[0; 4000][..]] {
            assert!(check_profile(bytes).is_err());
            assert!(ProfileTransform::new(bytes, &[], false).is_err());
        }
        assert!(check_profile(&[]).is_ok());
    }

    fn document(count: usize) -> io::Result<Document> {
        let mut document = Document::new(64, 64)?;
        document.swap_layer_pixels(0, &mut pixels()[..count].to_vec().into())?;
        Ok(document)
    }

    #[test]
    fn convert_changes_the_pixels_and_the_profile_and_assign_only_the_profile() -> io::Result<()> {
        let original = pixels();
        let p3 = BuiltinProfile::DisplayP3.bytes();

        let mut assigned = document(4096)?;
        assigned.assign_profile(p3)?;
        assert_eq!(assigned.metadata().color_profile, p3);
        assert_eq!(assigned.layer_pixels(0), Some(&original[..]));

        let mut converted = document(4096)?;
        converted.convert_profile(p3, false)?;
        assert_eq!(converted.metadata().color_profile, p3);
        assert_ne!(converted.layer_pixels(0), Some(&original[..]));
        converted.convert_profile(&[], false)?;
        let back = converted.layer_pixels(0).unwrap();
        assert!(back.iter().zip(&original).all(|(a, b)| {
            a.0[..3]
                .iter()
                .zip(&b.0[..3])
                .all(|(x, y)| x.abs_diff(*y) <= 2)
        }));
        Ok(())
    }

    #[test]
    fn a_refused_profile_leaves_the_document_as_it_was() -> io::Result<()> {
        let mut document = document(4096)?;
        assert!(document.convert_profile(&[7; 300], false).is_err());
        assert!(document.assign_profile(&[7; 300]).is_err());
        assert_eq!(document.layer_pixels(0), Some(&pixels()[..]));
        assert!(document.metadata().color_profile.is_empty());
        Ok(())
    }

    #[test]
    fn convert_pixels_moves_colors_only_between_different_spaces() -> io::Result<()> {
        let p3 = BuiltinProfile::DisplayP3.bytes();
        let mut same = pixels();
        // Neither side has a profile, or both have the same one, or sRGB is
        // named on one side and absent on the other.
        assert!(!convert_pixels(&mut same, 64, &[], &[])?);
        assert!(!convert_pixels(&mut same, 64, p3, p3)?);
        assert!(!convert_pixels(
            &mut same,
            64,
            &[],
            BuiltinProfile::Srgb.bytes()
        )?);
        assert_eq!(same, pixels());

        let mut moved = pixels();
        assert!(convert_pixels(&mut moved, 64, &[], p3)?);
        assert_ne!(moved, pixels());
        Ok(())
    }

    #[test]
    fn a_profile_that_cannot_be_used_counts_as_srgb() -> io::Result<()> {
        let p3 = BuiltinProfile::DisplayP3.bytes();
        let (mut odd, mut srgb) = (pixels(), pixels());
        assert!(convert_pixels(&mut odd, 64, &[3; 300], p3)?);
        convert_pixels(&mut srgb, 64, &[], p3)?;
        assert_eq!(odd, srgb);
        // The same the other way: the target counts as sRGB.
        let (mut to_odd, mut to_srgb) = (pixels(), pixels());
        assert!(convert_pixels(&mut to_odd, 64, p3, &[3; 300])?);
        convert_pixels(&mut to_srgb, 64, p3, &[])?;
        assert_eq!(to_odd, to_srgb);
        Ok(())
    }

    #[test]
    fn adopting_a_profile_converts_every_layer_and_sets_it() -> io::Result<()> {
        let p3 = BuiltinProfile::DisplayP3.bytes();
        let mut document = document(4096)?;
        document.add_layer("Second")?;
        document.swap_layer_pixels(1, &mut pixels().into())?;
        assert!(document.adopt_profile(p3)?);
        assert_eq!(document.metadata().color_profile, p3);
        for layer in 0..2 {
            assert_ne!(document.layer_pixels(layer), Some(&pixels()[..]), "{layer}");
        }
        // Already in that space: nothing moves.
        let before = document.layer_pixels(0).unwrap().to_vec();
        assert!(!document.adopt_profile(p3)?);
        assert_eq!(document.layer_pixels(0), Some(&before[..]));
        Ok(())
    }

    #[test]
    fn no_profile_and_the_built_in_srgb_are_the_same_and_others_are_not() {
        let srgb = BuiltinProfile::Srgb.bytes();
        let p3 = BuiltinProfile::DisplayP3.bytes();
        assert!(same_profile(&[], &[]));
        assert!(same_profile(&[], srgb));
        assert!(same_profile(srgb, &[]));
        assert!(same_profile(p3, p3));
        assert!(!same_profile(&[], p3));
        assert!(!same_profile(srgb, p3));
        // A different profile is not sRGB, even one that cannot be used.
        assert!(!same_profile(&[], &[3; 300]));
    }

    #[test]
    fn has_profile_needs_the_chunks_to_agree() -> io::Result<()> {
        use crate::{Block, BlockFormat, BlockPlace};

        let srgb = BuiltinProfile::Srgb.bytes();
        let mut document = document(4096)?;
        assert!(document.has_profile(&[]));
        assert!(document.has_profile(srgb));
        // An HDR chunk states another space, whatever the profile says.
        document.set_metadata(Metadata {
            blocks: vec![Block {
                format: BlockFormat::Png,
                kind: u32::from_be_bytes(*b"cICP"),
                place: BlockPlace::Before,
                data: vec![9, 16, 0, 1],
            }],
            ..Metadata::default()
        })?;
        assert!(!document.has_profile(srgb));
        assert!(!document.has_profile(&[]));
        Ok(())
    }

    fn shared(document: &Document) -> Vec<crate::Pixels> {
        (0..document.layer_count())
            .filter_map(|layer| document.layer_pixels_shared(layer))
            .collect()
    }

    fn still_shared(document: &Document, held: &[crate::Pixels]) -> bool {
        held.iter().enumerate().all(|(layer, pixels)| {
            document
                .layer_pixels_shared(layer)
                .is_some_and(|now| now.shares_buffer(pixels))
        })
    }

    #[test]
    fn adopting_the_same_space_copies_no_layer() -> io::Result<()> {
        let srgb = BuiltinProfile::Srgb.bytes();
        let p3 = BuiltinProfile::DisplayP3.bytes();
        for (source, target) in [(&[][..], &[][..]), (p3, p3), (&[], srgb), (srgb, &[])] {
            let mut document = document(4096)?;
            document.add_layer("Second")?;
            document.assign_profile(source)?;
            let held = shared(&document);
            assert!(!document.adopt_profile(target)?);
            assert!(still_shared(&document, &held), "{}", source.len());
            assert_eq!(document.metadata().color_profile, target);
        }
        Ok(())
    }

    #[test]
    fn a_conversion_between_different_spaces_still_copies_and_converts() -> io::Result<()> {
        let p3 = BuiltinProfile::DisplayP3.bytes();
        let mut document = document(4096)?;
        let held = shared(&document);
        document.convert_profile(p3, true)?;
        // A real conversion copies the layers, so whoever holds them keeps the
        // pixels it was given and the document moves on.
        assert!(!still_shared(&document, &held));
        assert_ne!(document.layer_pixels(0), Some(&pixels()[..]));
        assert_eq!(document.metadata().color_profile, p3);
        Ok(())
    }

    #[test]
    fn a_conversion_that_moves_no_pixel_copies_no_layer() -> io::Result<()> {
        let mut document = document(4096)?;
        let held = shared(&document);
        document.convert_profile(BuiltinProfile::Srgb.bytes(), true)?;
        assert!(still_shared(&document, &held));
        assert_eq!(
            document.metadata().color_profile,
            BuiltinProfile::Srgb.bytes()
        );
        Ok(())
    }
}
