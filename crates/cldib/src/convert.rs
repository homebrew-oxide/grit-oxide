// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

use crate::{Bitmap, Color, Quantizer};

/// Bit 31 of the offset of [`pack_bits`]: pixels that are 0 change too.
#[doc(alias = "BUP_BASE0")]
const OFFSET_ZERO: u32 = 1 << 31;
/// Bit 30 of the offset of [`pack_bits`]: the first pixel is in the high bits.
#[doc(alias = "BUP_BEBIT")]
const HIGH_BITS_FIRST: u32 = 1 << 30;

/// Red and blue of 15 bit colors change places.
#[doc(alias = "swap_rgb16")]
pub const fn swap_red_blue(color: u16) -> u16 {
    color & 0x83E0 | (color & 0x1F) << 10 | color >> 10 & 0x1F
}

/// Packs pixels of 8 bits into 1, 2, 3, 4 or 5 bits.
///
/// Pixels of 3 and 5 bits take a whole byte. The offset is subtracted from
/// every pixel that is not 0, and from all of them if bit 31 is set. Whether a
/// pixel is 0 depends on the pixels behind it in the same four bytes as well.
#[doc(alias = "data_bit_pack")]
pub fn pack_bits(source: &[u8], depth: u32, offset: u32) -> Vec<u8> {
    let mask = !0 >> (32 - depth);
    let step = if depth == 3 || depth == 5 { 8 } else { depth };
    let flip = if offset & HIGH_BITS_FIRST != 0 {
        8 - depth
    } else {
        0
    };
    let every = offset & OFFSET_ZERO != 0;
    let offset = offset & !(OFFSET_ZERO | HIGH_BITS_FIRST);

    let mut packed = Vec::with_capacity(source.len() * step as usize / 8 + 4);
    let (mut buffer, mut shift) = (0, 0);
    for word in words(source) {
        for at in (0..32).step_by(8) {
            let mut pixels: u32 = word >> at;
            if pixels != 0 || every {
                pixels = pixels.wrapping_sub(offset);
            }
            buffer |= (pixels & mask) << (shift ^ flip);
            shift += step;
        }
        if shift >= 32 {
            packed.extend(buffer.to_le_bytes());
            (buffer, shift) = (0, 0);
        }
    }
    if shift != 0 {
        packed.extend(buffer.to_le_bytes());
    }
    packed
}

/// Widens pixels from 8 to 16 bits. The offset is added, with the same rule as
/// in [`pack_bits`].
#[doc(alias = "data_bit_unpack")]
pub fn unpack_bits(source: &[u8], offset: u32) -> Vec<u8> {
    let every = offset & OFFSET_ZERO != 0;
    let offset = offset & !(OFFSET_ZERO | HIGH_BITS_FIRST);
    let widen = |pixel: u32| {
        if pixel != 0 || every {
            pixel.wrapping_add(offset)
        } else {
            0
        }
    };
    let mut wide = Vec::with_capacity(source.len() * 2 + 4);
    for pair in source.chunks(2) {
        let second = pair.get(1).copied().unwrap_or(0);
        wide.extend((widen(pair[0].into()) | widen(second.into()) << 16).to_le_bytes());
    }
    wide
}

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> {
    bytes.chunks(4).map(|chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        u32::from_le_bytes(word)
    })
}

impl Bitmap {
    /// Converts to 8 bits per pixel. True color goes through the quantizer.
    #[doc(alias = "dib_convert")]
    pub fn to_8bpp(&self, quantizer: &mut dyn Quantizer) -> Option<Self> {
        let mut target = Self::new(self.width, self.height, 8)?;
        if self.depth > 8 {
            let (indices, palette) = quantizer.quantize(self.width, &self.true_color(), 256);
            for index in 0..256 {
                let [red, green, blue] = palette.get(index).copied().unwrap_or_default();
                target.set_color(index, Color::rgb(red, green, blue));
            }
            let pitch = target.pitch();
            for (row, indices) in target
                .pixels_mut()
                .chunks_mut(pitch)
                .zip(indices.chunks(self.width))
            {
                row[..self.width].copy_from_slice(indices);
            }
            return Some(target);
        }

        target.copy_palette(self);
        let (source_pitch, target_pitch, depth) = (self.pitch(), target.pitch(), self.depth);
        let mask = (1u16 << depth) - 1;
        let rows = target.pixels_mut().chunks_mut(target_pitch);
        for (row, source) in rows.zip(self.pixels().chunks(source_pitch)) {
            // The bits behind the last pixel end up in the padding.
            for (x, pixel) in row.iter_mut().enumerate() {
                let bit = x * depth;
                *pixel = (u16::from(source[bit / 8]) >> (8 - depth - bit % 8) & mask) as u8;
            }
        }
        Some(target)
    }

    /// Converts to 16 bits per pixel, `0rrrrrgggggbbbbb`.
    #[doc(alias = "dib_convert")]
    pub fn to_16bpp(&self) -> Option<Self> {
        let mut target = Self::new(self.width, self.height, 16)?;
        let (source_pitch, target_pitch) = (self.pitch(), target.pitch());
        if self.depth <= 8 {
            // A padding pixel that both rows have is converted as well.
            let columns = if self.width % 4 == 3 {
                self.width + 1
            } else {
                self.width
            };
            let mask = (1u16 << self.depth) - 1;
            let rows = target.pixels_mut().chunks_mut(target_pitch);
            for (row, source) in rows.zip(self.pixels().chunks(source_pitch)) {
                for (x, pixel) in row
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .take(columns)
                    .enumerate()
                {
                    let bit = x * self.depth;
                    let index = u16::from(source[bit / 8]) >> (8 - self.depth - bit % 8) & mask;
                    pixel.copy_from_slice(&self.color(index.into()).to_rgb15().to_le_bytes());
                }
            }
            return Some(target);
        }
        if self.depth == 16 {
            return Some(self.clone());
        }
        let bytes = self.depth / 8;
        let rows = target.pixels_mut().chunks_mut(target_pitch);
        for (row, source) in rows.zip(self.pixels().chunks(source_pitch)) {
            for (pixel, source) in row
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(source.chunks_exact(bytes))
            {
                let color = Color::rgb(source[2], source[1], source[0]);
                pixel.copy_from_slice(&color.to_rgb15().to_le_bytes());
            }
        }
        Some(target)
    }

    /// The pixels of a true color bitmap as red, green, blue.
    fn true_color(&self) -> Vec<[u8; 3]> {
        let expand = |value: u16| ((value & 31) * 255 / 31) as u8;
        let mut pixels = Vec::with_capacity(self.width * self.height);
        for row in self.pixels().chunks(self.pitch()) {
            let row = row.chunks_exact(self.depth / 8).take(self.width);
            pixels.extend(row.map(|pixel| match *pixel {
                [low, high] => {
                    let color = u16::from_le_bytes([low, high]);
                    [expand(color >> 10), expand(color >> 5), expand(color)]
                }
                _ => [pixel[2], pixel[1], pixel[0]],
            }));
        }
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Quantizer for Fixed {
        fn quantize(
            &mut self,
            width: usize,
            pixels: &[[u8; 3]],
            colors: usize,
        ) -> (Vec<u8>, Vec<[u8; 3]>) {
            assert_eq!((width, colors), (3, 256));
            ((1..=pixels.len() as u8).collect(), pixels.to_vec())
        }
    }

    #[test]
    fn packing() {
        let pixels = [0x01, 0x12, 0x23, 0x34, 0x45, 0x56, 0x67, 0x78];
        assert_eq!(pack_bits(&pixels, 4, 0), [0x21, 0x43, 0x65, 0x87]);
        assert_eq!(pack_bits(&pixels, 2, 0), [0b0011_1001, 0b0011_1001, 0, 0]);
        assert_eq!(pack_bits(&pixels[..4], 5, 0), [0x01, 0x12, 0x03, 0x14]);
        assert_eq!(
            pack_bits(&pixels[..4], 4, HIGH_BITS_FIRST),
            [0x12, 0x34, 0, 0]
        );
    }

    #[test]
    fn the_offset_leaves_the_last_zeros_alone() {
        assert_eq!(pack_bits(&[0, 5, 0, 0], 4, 1), [0x4F, 0, 0, 0]);
        assert_eq!(
            pack_bits(&[0, 5, 0, 0], 4, 1 | OFFSET_ZERO),
            [0x4F, 0xFF, 0, 0]
        );
        assert_eq!(unpack_bits(&[0, 5, 1], 0x100), [0, 0, 5, 1, 1, 1, 0, 0]);
        assert_eq!(unpack_bits(&[0, 5], 0x100 | OFFSET_ZERO), [0, 1, 5, 1]);
    }

    #[test]
    fn small_pixels_to_8_bits() {
        let mut bitmap = Bitmap::new(3, 1, 4).unwrap();
        bitmap
            .pixels_mut()
            .copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        bitmap.set_color(1, Color::rgb(8, 16, 24));
        let converted = bitmap.to_8bpp(&mut Fixed).unwrap();
        assert_eq!(converted.pixels(), [1, 2, 3, 4]);
        assert_eq!(converted.color(1), Color::rgb(8, 16, 24));
        assert_eq!(converted.color(16), Color::rgb(16, 0, 0));

        let mut bitmap = Bitmap::new(3, 1, 1).unwrap();
        bitmap.pixels_mut()[0] = 0b1010_0000;
        assert_eq!(bitmap.to_8bpp(&mut Fixed).unwrap().pixels(), [1, 0, 1, 0]);
    }

    #[test]
    fn padding_becomes_a_color_only_at_three_pixels() {
        for (width, padding) in [(1, 0), (3, 0x7FFF)] {
            let mut bitmap = Bitmap::new(width, 1, 8).unwrap();
            bitmap.set_color(0, Color::rgb(255, 255, 255));
            let converted = bitmap.to_16bpp().unwrap();
            let last = converted.pixels().last_chunk().unwrap();
            assert_eq!(u16::from_le_bytes(*last), padding);
        }
    }

    #[test]
    fn true_color() {
        let mut bitmap = Bitmap::new(3, 1, 24).unwrap();
        bitmap.pixels_mut()[..9].copy_from_slice(&[8, 16, 24, 0, 0, 255, 255, 0, 0]);
        let converted = bitmap.to_16bpp().unwrap();
        assert_eq!(converted.pixels(), [0x41, 0x0C, 0, 0x7C, 0x1F, 0, 0, 0]);
        let reduced = bitmap.to_8bpp(&mut Fixed).unwrap();
        assert_eq!(reduced.pixels(), [1, 2, 3, 0]);
        assert_eq!(reduced.color(1), Color::rgb(255, 0, 0));
        assert_eq!(reduced.color(3), Color::default());
        assert_eq!(converted.true_color()[0], [24, 16, 8]);
        assert_eq!(converted.true_color()[1], [255, 0, 0]);
    }

    #[test]
    fn red_and_blue_change_places() {
        assert_eq!(
            swap_red_blue(0x8000 | 1 << 10 | 2 << 5 | 3),
            0x8000 | 3 << 10 | 2 << 5 | 1
        );
    }
}
