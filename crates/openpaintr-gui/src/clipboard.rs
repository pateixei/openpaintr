pub use super::floating::Image;
use super::i18n::text as tr;
use std::{borrow::Cow, io};

use openpaintr_core::Pixel;

use super::selection::{Point, Selection};

use super::platform::SystemClipboard;

pub struct Clipboard {
    system: Option<arboard::Clipboard>,
    /// What the operating system needs beyond `arboard`.
    desktop: SystemClipboard,
    local: Option<Image>,
    /// The color profile of the document `local` was copied from; empty for none.
    local_profile: Vec<u8>,
    /// The state that the layer `local` was cut from in part has after the cut.
    local_cut: Option<u64>,
    pub mask: Option<(Selection, Point)>,
}

impl Clipboard {
    pub fn new() -> Self {
        Self {
            system: None,
            desktop: SystemClipboard::new(),
            local: None,
            local_profile: Vec::new(),
            local_cut: None,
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
    /// sRGB). The system clipboard holds only the pixels, as sRGB does.
    pub fn put_with_profile(&mut self, image: Image, profile: Vec<u8>) -> bool {
        self.desktop.supersede_selection();
        let system = self.system();
        let exported = system.is_some_and(|system| {
            let Ok(bytes) = Pixel::to_rgba_bytes(&image.pixels) else {
                return false;
            };
            system
                .set_image(arboard::ImageData {
                    width: image.size.0 as usize,
                    height: image.size.1 as usize,
                    bytes: Cow::Owned(bytes),
                })
                .is_ok()
        });
        self.local = Some(image);
        self.local_profile = profile;
        self.local_cut = None;
        exported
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
            .filter(|local| local.size == image.size && local.pixels == image.pixels)
            .map_or_else(Vec::new, |_| self.local_profile.clone())
    }

    pub fn get(&mut self) -> io::Result<Image> {
        if let Some((size, pixels)) = self.system_image()? {
            let origin = self
                .local
                .as_ref()
                .filter(|local| local.size == size && local.pixels == pixels)
                .map_or((0, 0), |local| local.origin);
            return Ok(Image {
                size,
                origin,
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
