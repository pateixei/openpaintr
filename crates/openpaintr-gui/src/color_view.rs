//! The color-managed view: what the canvas, the thumbnails, and the previews
//! show is the document's pixels converted from its profile to sRGB.
//!
//! A document without a profile, or in sRGB, is shown as it is and pays
//! nothing. A profile that cannot be used is kept in the document and shown as
//! sRGB.

use openpaintr_core::{Pixel, ProfileTransform};

/// The conversion from one document's profile to sRGB, built once and reused
/// until the profile changes.
#[derive(Default)]
pub struct DisplayTransform {
    profile: Vec<u8>,
    transform: Option<ProfileTransform>,
}

impl DisplayTransform {
    /// Converts `pixels`, rows of `width`, from `profile` to sRGB.
    pub fn convert_to_srgb(&mut self, profile: &[u8], pixels: &mut [Pixel], width: usize) {
        if profile.is_empty() {
            return;
        }
        if self.profile != profile {
            self.profile = profile.to_vec();
            self.transform = ProfileTransform::new(profile, &[], false).ok();
        }
        if let Some(transform) = &self.transform {
            transform.apply(pixels, width);
        }
    }
}
