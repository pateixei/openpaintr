use std::io;

use crate::{mul_u8, try_vec_with_capacity};

/// An RGBA pixel, laid out exactly as its four bytes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(transparent)]
pub struct Pixel(pub [u8; 4]);

impl Pixel {
    #[inline]
    pub fn scale_alpha(self, factor: u8) -> Self {
        match factor {
            0 => Self::default(),
            255 => self,
            _ => {
                let alpha = mul_u8(self.0[3], factor);
                if alpha == 0 {
                    Self::default()
                } else {
                    Self([self.0[0], self.0[1], self.0[2], alpha])
                }
            }
        }
    }

    #[inline]
    pub fn premul_channels(self) -> [u8; 4] {
        let [r, g, b, a] = self.0;
        match a {
            0 => [0, 0, 0, 0],
            255 => [r, g, b, 255],
            _ => [mul_u8(r, a), mul_u8(g, a), mul_u8(b, a), a],
        }
    }

    #[inline]
    pub fn from_bgra([b, g, r, a]: [u8; 4]) -> Self {
        Self([r, g, b, a])
    }

    #[inline]
    pub fn to_bgra(self) -> [u8; 4] {
        let [r, g, b, a] = self.0;
        [b, g, r, a]
    }

    #[inline]
    pub fn to_argb_u32(self) -> u32 {
        let [r, g, b, a] = self.0;
        (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    }

    /// Borrows the pixels directly as packed RGBA bytes without copying.
    #[inline]
    pub fn as_rgba_bytes(pixels: &[Self]) -> &[u8] {
        bytemuck::cast_slice(pixels)
    }

    /// Borrows the pixels mutably as packed RGBA bytes without copying.
    #[inline]
    pub fn as_rgba_bytes_mut(pixels: &mut [Self]) -> &mut [u8] {
        bytemuck::cast_slice_mut(pixels)
    }

    /// A copy of the pixels' bytes. To only read them, borrow them with
    /// [`Self::as_rgba_bytes`].
    pub fn to_rgba_bytes(pixels: &[Self]) -> io::Result<Vec<u8>> {
        let bytes: &[u8] = bytemuck::cast_slice(pixels);
        let mut copy = try_vec_with_capacity(bytes.len())?;
        copy.extend_from_slice(bytes);
        Ok(copy)
    }

    /// A copy of the bytes as pixels. Trailing bytes that don't make a pixel
    /// are ignored.
    pub fn from_rgba_bytes(bytes: &[u8]) -> io::Result<Vec<Self>> {
        let whole: &[Self] = bytemuck::cast_slice(&bytes[..bytes.len() / 4 * 4]);
        let mut pixels = try_vec_with_capacity(whole.len())?;
        pixels.extend_from_slice(whole);
        Ok(pixels)
    }

    /// Like [`Self::from_rgba_bytes`], reusing the allocation when possible.
    pub fn from_rgba_vec(bytes: Vec<u8>) -> io::Result<Vec<Self>> {
        bytemuck::allocation::try_cast_vec(bytes)
            .or_else(|(_, bytes)| Self::from_rgba_bytes(&bytes))
    }

    /// This pixel merged over `background` as parts of one picture that do not
    /// overlap: their opacities add, and past full opacity the background gives
    /// only what this pixel leaves free. Over an opaque background that is
    /// Normal.
    pub fn merge(self, background: Self, opacity: u8) -> Self {
        let front = mul_u8(self.0[3], opacity);
        if front == 0 {
            return background;
        }
        let back = background.0[3].min(255 - front);
        let alpha = front + back;
        let (front, back, total) = (u32::from(front), u32::from(back), u32::from(alpha));
        let mut channels = [0, 0, 0, alpha];
        for (index, channel) in channels[..3].iter_mut().enumerate() {
            let value = u32::from(self.0[index]) * front + u32::from(background.0[index]) * back;
            *channel = ((value + total / 2) / total) as u8;
        }
        Self(channels)
    }

    pub fn over(self, background: Self, opacity: u8) -> Self {
        let front_alpha = u32::from(self.0[3]) * u32::from(opacity);
        let front_weight = front_alpha * 255;
        let back_weight = u32::from(background.0[3]) * (255 * 255 - front_alpha);
        let weight = front_weight + back_weight;
        let alpha = ((weight + 32_512) / 65_025) as u8;

        if alpha == 0 {
            return Self::default();
        }

        let mut channels = [0, 0, 0, alpha];
        for (index, channel) in channels[..3].iter_mut().enumerate() {
            let value = u32::from(self.0[index]) * front_weight
                + u32::from(background.0[index]) * back_weight;
            *channel = ((value + weight / 2) / weight) as u8;
        }
        Self(channels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_rgba_bytes_borrows_and_mutates_in_place() {
        let mut pixels = [Pixel([1, 2, 3, 4]), Pixel([5, 6, 7, 8])];
        assert_eq!(Pixel::as_rgba_bytes(&pixels), &[1, 2, 3, 4, 5, 6, 7, 8]);
        Pixel::as_rgba_bytes_mut(&mut pixels)[4..8].copy_from_slice(&[9, 10, 11, 12]);
        assert_eq!(pixels, [Pixel([1, 2, 3, 4]), Pixel([9, 10, 11, 12])]);
    }
}
