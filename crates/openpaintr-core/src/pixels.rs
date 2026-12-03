//! The pixels of a layer, shared between layers and snapshots until written.

use std::{io, ops::Deref, sync::Arc};

use crate::{Pixel, try_vec_filled, try_vec_with_capacity};

/// The pixels of a layer, row by row. Clones share one buffer, which is copied
/// when one of them is written.
#[derive(Clone, Debug)]
pub struct Pixels {
    buffer: Arc<Vec<Pixel>>,
    /// Whether every pixel is known to be transparent.
    blank: bool,
}

impl Pixels {
    /// `count` transparent pixels.
    pub(crate) fn blank(count: usize) -> io::Result<Self> {
        Ok(Self {
            buffer: Arc::new(try_vec_filled(count, Pixel::default())?),
            blank: true,
        })
    }

    /// Wraps an already-allocated buffer whose pixels are all transparent.
    pub(crate) fn from_blank(pixels: Vec<Pixel>) -> Self {
        Self {
            buffer: Arc::new(pixels),
            blank: true,
        }
    }

    /// Whether the pixels were never written since they were created
    /// transparent.
    pub(crate) fn is_blank(&self) -> bool {
        self.blank
    }

    /// Whether the two share one buffer, so that the second costs no memory.
    pub fn shares_buffer(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.buffer, &other.buffer)
    }

    /// The pixels to write, copied first if they are shared. On failure nothing
    /// changes.
    pub fn make_mut(&mut self) -> io::Result<&mut [Pixel]> {
        if Arc::get_mut(&mut self.buffer).is_none() {
            let mut copy = try_vec_with_capacity(self.buffer.len())?;
            copy.extend_from_slice(&self.buffer);
            self.buffer = Arc::new(copy);
        }
        self.blank = false;
        // The buffer is this one's alone by now, so nothing more is copied.
        Ok(Arc::make_mut(&mut self.buffer).as_mut_slice())
    }
}

impl Deref for Pixels {
    type Target = [Pixel];

    fn deref(&self) -> &[Pixel] {
        &self.buffer
    }
}

impl From<Vec<Pixel>> for Pixels {
    fn from(pixels: Vec<Pixel>) -> Self {
        Self {
            buffer: Arc::new(pixels),
            blank: false,
        }
    }
}

/// Equal pixels, whether shared or not.
impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        self.shares_buffer(other) || self.buffer == other.buffer
    }
}

impl Eq for Pixels {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_until_one_is_written() -> io::Result<()> {
        let mut first = Pixels::blank(6)?;
        let address = first.as_ptr();
        // A buffer of its own is written in place.
        first.make_mut()?[0] = Pixel([1, 2, 3, 4]);
        assert_eq!(first.as_ptr(), address);
        assert!(!first.is_blank());

        let mut second = first.clone();
        assert!(second.shares_buffer(&first));
        second.make_mut()?[1] = Pixel([5, 6, 7, 8]);
        assert!(!second.shares_buffer(&first));
        assert_eq!(first[1], Pixel::default());
        assert_eq!(second[0], first[0]);
        assert_eq!(first.as_ptr(), address);
        Ok(())
    }
}
