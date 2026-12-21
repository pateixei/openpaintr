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

    /// Converts RGBA pixels into packed BGRA bytes, reusing the allocation in
    /// place when possible.
    pub fn into_bgra_bytes(mut pixels: Vec<Self>) -> io::Result<Vec<u8>> {
        for pixel in &mut pixels {
            pixel.0.swap(0, 2);
        }
        bytemuck::allocation::try_cast_vec(pixels)
            .or_else(|(_, pixels)| Self::to_rgba_bytes(&pixels))
    }

    /// Converts a BGRA byte surface into RGBA pixels, swizzling in place when
    /// rows are contiguous (`stride == width * 4`).
    pub fn from_bgra_surface_bytes(
        mut bytes: Vec<u8>,
        width: u32,
        height: u32,
        stride: usize,
        force_opaque: bool,
    ) -> io::Result<Vec<Self>> {
        let row_bytes = width as usize * 4;
        let pixel_count = width as usize * height as usize;
        if stride == row_bytes && bytes.len() >= pixel_count * 4 {
            bytes.truncate(pixel_count * 4);
            for px in bytes.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                if force_opaque {
                    px[3] = 255;
                }
            }
            return Self::from_rgba_vec(bytes);
        }
        let mut pixels = try_vec_with_capacity(pixel_count)?;
        for line in bytes.chunks_exact(stride).take(height as usize) {
            for &bgra in line[..row_bytes].as_chunks::<4>().0 {
                let mut pixel = Self::from_bgra(bgra);
                if force_opaque {
                    pixel.0[3] = 255;
                }
                pixels.push(pixel);
            }
        }
        Ok(pixels)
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

    #[test]
    fn into_bgra_bytes_and_from_bgra_surface_bytes_handle_contiguous_stride_padding_and_opaque()
    -> io::Result<()> {
        let pixels = vec![Pixel([10, 20, 30, 40]), Pixel([200, 150, 100, 255])];
        assert_eq!(
            Pixel::into_bgra_bytes(pixels)?,
            vec![30, 20, 10, 40, 100, 150, 200, 255]
        );

        // Contiguous buffer with trailing garbage padding bytes, force_opaque = false.
        let contiguous = vec![30, 20, 10, 40, 100, 150, 200, 255, 0xDE, 0xAD, 0xBE, 0xEF];
        let decoded = Pixel::from_bgra_surface_bytes(contiguous, 2, 1, 8, false)?;
        assert_eq!(
            decoded,
            vec![Pixel([10, 20, 30, 40]), Pixel([200, 150, 100, 255])]
        );

        // Contiguous buffer with force_opaque = true.
        let opaque = vec![30, 20, 10, 40, 100, 150, 200, 0];
        let decoded_opaque = Pixel::from_bgra_surface_bytes(opaque, 2, 1, 8, true)?;
        assert_eq!(
            decoded_opaque,
            vec![Pixel([10, 20, 30, 255]), Pixel([200, 150, 100, 255])]
        );

        // Non-contiguous 2x2 surface (stride = 12, row_bytes = 8) with 0xDE,0xAD,0xBE,0xEF row padding.
        let strided = vec![
            1, 2, 3, 4, 5, 6, 7, 8, 0xDE, 0xAD, 0xBE, 0xEF, 9, 10, 11, 12, 13, 14, 15, 16, 0xDE,
            0xAD, 0xBE, 0xEF,
        ];
        let decoded_strided = Pixel::from_bgra_surface_bytes(strided, 2, 2, 12, false)?;
        assert_eq!(
            decoded_strided,
            vec![
                Pixel([3, 2, 1, 4]),
                Pixel([7, 6, 5, 8]),
                Pixel([11, 10, 9, 12]),
                Pixel([15, 14, 13, 16]),
            ]
        );
        Ok(())
    }
}
