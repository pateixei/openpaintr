pub use super::floating::Image;
use super::i18n::text as tr;
use std::{borrow::Cow, io};

use openpaintr_core::Pixel;
use std::hash::{DefaultHasher, Hash, Hasher};

use super::color_view::DisplayTransform;
use super::selection::{Point, Selection};

use super::platform::SystemClipboard;

pub struct Clipboard {
    system: Option<arboard::Clipboard>,
    /// What the operating system needs beyond `arboard`.
    desktop: SystemClipboard,
    local: Option<Image>,
    /// A hash of the pixels of `local`, used to reject other images quickly.
    local_hash: Option<u64>,
    /// The color profile of the document `local` was copied from; empty for none.
    local_profile: Vec<u8>,
    /// The state that the layer `local` was cut from in part has after the cut.
    local_cut: Option<u64>,
    /// A hash of the pixels of `local` as the system clipboard was given them,
    /// in sRGB, when they differ from those of `local`: an image read back with
    /// these is `local` itself, with its own pixels and profile.
    exported: Option<u64>,
    /// What tests read and write in place of the system clipboard.
    #[cfg(test)]
    pub fake_system: Option<(Point, Vec<Pixel>)>,
    pub mask: Option<(Selection, Point)>,
}

/// A hash that stands for the `pixels` of an image of `size`.
fn fingerprint(size: Point, pixels: &[Pixel]) -> u64 {
    let mut hasher = DefaultHasher::new();
    size.hash(&mut hasher);
    pixels.iter().for_each(|pixel| pixel.0.hash(&mut hasher));
    hasher.finish()
}

impl Clipboard {
    pub fn new() -> Self {
        Self {
            system: None,
            desktop: SystemClipboard::new(),
            local: None,
            local_hash: None,
            local_profile: Vec::new(),
            local_cut: None,
            exported: None,
            #[cfg(test)]
            fake_system: None,
            mask: None,
        }
    }

    pub(super) fn attach_window(&mut self, window: &eframe::CreationContext<'_>) {
        self.desktop.attach_window(window);
    }

    /// Keeps up with the system clipboard; called on every frame.
    pub(super) fn poll(&mut self) {
        self.desktop.poll();
    }

    fn system(&mut self) -> Option<&mut arboard::Clipboard> {
        // Tests run together and would paste what one another copy, over what
        // the person running them copied: each keeps to its own clipboard.
        if cfg!(test) {
            return None;
        }
        if self.system.is_none() {
            self.system = arboard::Clipboard::new().ok();
        }
        self.system.as_mut()
    }

    #[cfg(test)]
    pub fn put(&mut self, image: Image) -> bool {
        self.put_with_profile(image, Vec::new())
    }

    /// Puts `image`, whose colors are in the space of `profile` (empty for
    /// sRGB). Other programs take what they find on the system clipboard for
    /// sRGB, so it is given the pixels converted to sRGB; this one keeps the
    /// pixels as they are, with their profile.
    pub fn put_with_profile(&mut self, image: Image, profile: Vec<u8>) -> bool {
        self.desktop.supersede_selection();
        // Other programs take what they find on the system clipboard for sRGB,
        // so they are given the pixels the canvas shows, converted as it
        // converts them and with no black point compensation.
        let mut transform = DisplayTransform::default();
        let mut srgb = Vec::new();
        // Where the picture is in sRGB already it goes as it is, without a copy.
        let converted = !openpaintr_core::same_profile(&profile, &[]);
        if converted {
            srgb = image.pixels.clone();
            transform.convert_to_srgb(&profile, &mut srgb, image.size.0 as usize);
        }
        let exported = self.export(image.size, if converted { &srgb } else { &image.pixels });
        // What the system holds is worth keeping only where it differs from the
        // pixels of `image`; a hash of those pixels tells them apart.
        let kept = (converted && srgb != image.pixels).then(|| fingerprint(image.size, &srgb));
        let local_hash = fingerprint(image.size, &image.pixels);
        self.local = Some(image);
        self.local_hash = Some(local_hash);
        self.local_profile = profile;
        self.local_cut = None;
        self.exported = kept;
        exported
    }

    /// Gives the system clipboard `pixels`; returns whether it took them.
    fn export(&mut self, size: Point, pixels: &[Pixel]) -> bool {
        #[cfg(test)]
        {
            self.fake_system = Some((size, pixels.to_vec()));
        }
        self.system().is_some_and(|system| {
            let Ok(bytes) = Pixel::to_rgba_bytes(pixels) else {
                return false;
            };
            system
                .set_image(arboard::ImageData {
                    width: size.0 as usize,
                    height: size.1 as usize,
                    bytes: Cow::Owned(bytes),
                })
                .is_ok()
        })
    }

    /// Whether the system clipboard's `pixels` of `size` are those this one put
    /// there last. The system says nothing of where an image came from, so the
    /// pixels are compared: another program that put the very same pixels
    /// counts as this one.
    fn is_local(&self, size: Point, pixels: &[Pixel]) -> bool {
        let Some(local) = self.local.as_ref() else {
            return false;
        };
        if local.size != size {
            return false;
        }
        let hash = fingerprint(size, pixels);
        self.exported == Some(hash) || (self.local_hash == Some(hash) && local.pixels == pixels)
    }

    /// Records that the image just put was cut with partly covered pixels,
    /// leaving its layer in the state `stamp`.
    pub fn mark_cut(&mut self, stamp: u64) {
        self.local_cut = Some(stamp);
    }

    /// The mark of [`Self::mark_cut`], if `image` is the one cut, still where it
    /// was: what comes from other programs has other pixels.
    pub fn cut_of(&self, image: &Image) -> Option<u64> {
        self.local_cut.filter(|_| {
            self.local.as_ref().is_some_and(|local| {
                local.size == image.size
                    && self.local_hash == Some(fingerprint(image.size, &image.pixels))
                    && local.origin == image.origin
                    && local.pixels == image.pixels
            })
        })
    }

    /// The color profile of `image`, if it is the one put here and still the
    /// one on the clipboard: what comes from other programs has no profile, and
    /// counts as sRGB.
    pub fn profile_of(&self, image: &Image) -> Vec<u8> {
        self.local
            .as_ref()
            .filter(|local| {
                local.size == image.size
                    && self.local_hash == Some(fingerprint(image.size, &image.pixels))
                    && local.pixels == image.pixels
            })
            .map_or_else(Vec::new, |_| self.local_profile.clone())
    }

    /// The image on the clipboard. The one this program put there comes back
    /// with the pixels it was put with, where it was, whatever the system was
    /// given; one from another program comes as it is, in sRGB.
    pub fn get(&mut self) -> io::Result<Image> {
        if let Some((size, pixels)) = self.system_image()?
            && !self.is_local(size, &pixels)
        {
            return Ok(Image {
                size,
                origin: (0, 0),
                pixels,
            });
        }
        let local = self
            .local
            .as_ref()
            .ok_or_else(|| io::Error::other(tr("clipboard-image-missing")))?;
        Ok(Image {
            size: local.size,
            origin: local.origin,
            pixels: local.pixels.clone(),
        })
    }

    fn system_image(&mut self) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        #[cfg(test)]
        if self.fake_system.is_some() {
            return Ok(self.fake_system.clone());
        }
        if let Some(image) = self.desktop.get_image()? {
            return Ok(Some(image));
        }
        if self.system().is_none() {
            return Ok(None);
        }
        let Self {
            system: Some(system),
            desktop,
            ..
        } = self
        else {
            return Ok(None);
        };
        let image = system.get_image();
        if matches!(image, Err(arboard::Error::ContentNotAvailable)) {
            return desktop.image_from_files(system);
        }
        let image = image.map_err(io::Error::other)?;
        let w = u32::try_from(image.width).map_err(io::Error::other)?;
        let h = u32::try_from(image.height).map_err(io::Error::other)?;
        if w == 0
            || h == 0
            || u64::from(w)
                .checked_mul(u64::from(h))
                .and_then(|size| size.checked_mul(4))
                != Some(image.bytes.len() as u64)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                tr("clipboard-image-invalid"),
            ));
        }
        openpaintr_core::check_image_dimensions(w, h, 1)?;
        Ok(Some(((w, h), Pixel::from_rgba_bytes(&image.bytes)?)))
    }
}

#[cfg(test)]
mod tests {
    use openpaintr_core::BuiltinProfile;

    use super::*;

    fn image() -> Image {
        Image {
            size: (4, 2),
            origin: (7, 3),
            pixels: (0..8_u8)
                .map(|i| Pixel([60 + 20 * i, 140 - 10 * i, 90, 128 + i]))
                .collect(),
        }
    }

    #[test]
    fn other_programs_get_srgb_and_this_one_gets_back_what_it_copied() -> io::Result<()> {
        let p3 = BuiltinProfile::DisplayP3.bytes();
        let mut clipboard = Clipboard::new();
        clipboard.put_with_profile(image(), p3.to_vec());
        clipboard.mark_cut(42);

        // The system holds the colors as the canvas shows them, in sRGB.
        let mut srgb = image().pixels;
        DisplayTransform::default().convert_to_srgb(p3, &mut srgb, 4);
        assert_ne!(srgb, image().pixels);
        assert_eq!(clipboard.fake_system, Some(((4, 2), srgb)));

        // Read back, it is the copied image, with its profile and its cut.
        let back = clipboard.get()?;
        assert_eq!(back.pixels, image().pixels);
        assert_eq!(back.origin, image().origin);
        assert_eq!(clipboard.profile_of(&back), p3);
        assert_eq!(clipboard.cut_of(&back), Some(42));
        Ok(())
    }

    #[test]
    fn an_image_from_another_program_is_srgb() -> io::Result<()> {
        let mut clipboard = Clipboard::new();
        clipboard.put_with_profile(image(), BuiltinProfile::DisplayP3.bytes().to_vec());
        let other = vec![Pixel([1, 2, 3, 255]); 8];
        clipboard.fake_system = Some(((4, 2), other.clone()));

        let pasted = clipboard.get()?;
        assert_eq!(pasted.pixels, other);
        assert_eq!(pasted.origin, (0, 0));
        assert!(clipboard.profile_of(&pasted).is_empty());
        Ok(())
    }

    #[test]
    fn srgb_pixels_go_to_the_system_as_they_are() -> io::Result<()> {
        let mut clipboard = Clipboard::new();
        clipboard.put(image());
        assert_eq!(clipboard.fake_system, Some(((4, 2), image().pixels)));
        let back = clipboard.get()?;
        assert_eq!(back.origin, image().origin);
        assert_eq!(back.pixels, image().pixels);
        Ok(())
    }

    #[test]
    fn local_hash_rejects_different_pixels_of_the_same_size() {
        let mut clipboard = Clipboard::new();
        clipboard.put_with_profile(image(), BuiltinProfile::DisplayP3.bytes().to_vec());
        clipboard.mark_cut(42);
        let mut different = image();
        different.pixels[0] = Pixel([1, 2, 3, 4]);
        assert_ne!(
            fingerprint(different.size, &different.pixels),
            fingerprint(image().size, &image().pixels)
        );

        assert!(!clipboard.is_local(different.size, &different.pixels));
        assert_eq!(clipboard.cut_of(&different), None);
        assert!(clipboard.profile_of(&different).is_empty());
    }

    #[test]
    fn local_hash_keeps_exact_identical_pixels() {
        let mut clipboard = Clipboard::new();
        let profile = BuiltinProfile::DisplayP3.bytes().to_vec();
        clipboard.put_with_profile(image(), profile.clone());
        clipboard.mark_cut(42);
        let identical = image();

        assert!(clipboard.is_local(identical.size, &identical.pixels));
        assert_eq!(clipboard.cut_of(&identical), Some(42));
        assert_eq!(clipboard.profile_of(&identical), profile);
    }
}
