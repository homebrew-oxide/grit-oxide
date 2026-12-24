// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Bitmaps in memory, as grit works with them.
//!
//! A [`Bitmap`] is a palette followed by rows of pixels, top row first. Each
//! row is padded to four bytes. The padding is part of the picture data that
//! ends up in the output, so it is kept exactly.

#![forbid(unsafe_code)]

mod convert;
mod retile;
mod tilemap;

pub use convert::{pack_bits, swap_red_blue, unpack_bits};
pub use tilemap::{Entry, Field, MapFlags, MapFormat, Tilemap};

/// The largest bitmap in bytes. Sizes come from files and options, which may
/// be wrong.
const MAX_BYTES: u64 = 1 << 30;

/// A palette entry in the byte order of a Windows bitmap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub blue: u8,
    pub green: u8,
    pub red: u8,
    pub reserved: u8,
}

impl Color {
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self {
            blue,
            green,
            red,
            reserved: 0,
        }
    }

    pub const fn from_bytes([blue, green, red, reserved]: [u8; 4]) -> Self {
        Self {
            blue,
            green,
            red,
            reserved,
        }
    }

    pub const fn to_bytes(self) -> [u8; 4] {
        [self.blue, self.green, self.red, self.reserved]
    }

    /// The color as `0rrrrrgggggbbbbb`, the order inside of 16 bit bitmaps.
    #[doc(alias = "RGB16")]
    pub const fn to_rgb15(self) -> u16 {
        (self.red as u16 >> 3) << 10 | (self.green as u16 >> 3) << 5 | self.blue as u16 >> 3
    }

    /// The color as `0bbbbbgggggrrrrr`, the order of the consoles.
    pub const fn to_bgr15(self) -> u16 {
        (self.blue as u16 >> 3) << 10 | (self.green as u16 >> 3) << 5 | self.red as u16 >> 3
    }

    /// The square of the distance between two colors.
    #[doc(alias = "rgb_dist")]
    pub fn distance(self, other: Self) -> u32 {
        let square = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
        square(self.red, other.red)
            + square(self.green, other.green)
            + square(self.blue, other.blue)
    }
}

/// Reduces true color pixels to a palette.
pub trait Quantizer {
    /// Returns a palette index for every pixel and at most `colors` colors.
    /// The pixels are red, green, blue.
    fn quantize(
        &mut self,
        width: usize,
        pixels: &[[u8; 3]],
        colors: usize,
    ) -> (Vec<u8>, Vec<[u8; 3]>);
}

/// A bitmap with 1, 4, 8, 16, 24 or 32 bits per pixel.
#[doc(alias = "CLDIB")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    width: usize,
    height: usize,
    depth: usize,
    /// Four bytes for each palette entry, then the rows.
    data: Vec<u8>,
}

impl Bitmap {
    /// Creates a black bitmap. The palette of a bitmap with up to 8 bits per
    /// pixel is a ramp of reds, because that is what grit shows for entries
    /// that the source does not have.
    ///
    /// Returns `None` for another depth and for sizes that are too large.
    #[doc(alias = "dib_alloc")]
    pub fn new(width: usize, height: usize, depth: usize) -> Option<Self> {
        if !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32) {
            return None;
        }
        let row = (width as u64).checked_mul(depth as u64)?.div_ceil(32) * 4;
        let size = row
            .checked_mul(height as u64)
            .filter(|&size| size <= MAX_BYTES)?;
        let colors = if depth > 8 { 0 } else { 1 << depth };
        let mut data = vec![0; colors * 4 + size as usize];
        for index in 0..colors {
            data[index * 4 + 2] = index as u8;
        }
        Some(Self {
            width,
            height,
            depth,
            data,
        })
    }

    #[doc(alias = "dib_get_width")]
    pub fn width(&self) -> usize {
        self.width
    }

    #[doc(alias = "dib_get_height")]
    pub fn height(&self) -> usize {
        self.height
    }

    /// Bits per pixel.
    #[doc(alias = "dib_get_bpp")]
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// Bytes per row, padding included.
    #[doc(alias = "dib_get_pitch")]
    pub fn pitch(&self) -> usize {
        row_bytes(self.width, self.depth)
    }

    /// The number of palette entries. Zero for true color.
    #[doc(alias = "dib_get_nclrs")]
    pub fn colors(&self) -> usize {
        if self.depth > 8 { 0 } else { 1 << self.depth }
    }

    /// The rows of the bitmap, padding included.
    #[doc(alias = "dib_get_img")]
    pub fn pixels(&self) -> &[u8] {
        &self.data[self.colors() * 4..]
    }

    #[doc(alias = "dib_get_img")]
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        let start = self.colors() * 4;
        &mut self.data[start..]
    }

    /// A palette entry. The pixels lie behind the palette in memory, and an
    /// index behind the palette reads from there. Black behind the pixels.
    #[doc(alias = "dib_get_pal")]
    pub fn color(&self, index: usize) -> Color {
        let bytes = index
            .checked_mul(4)
            .and_then(|at| self.data.get(at..)?.first_chunk());
        bytes.map_or_else(Color::default, |bytes| Color::from_bytes(*bytes))
    }

    /// Changes a palette entry, with the same rule for the index as
    /// [`color`](Self::color).
    pub fn set_color(&mut self, index: usize, color: Color) {
        let bytes = index
            .checked_mul(4)
            .and_then(|at| self.data.get_mut(at..)?.first_chunk_mut());
        if let Some(bytes) = bytes {
            *bytes = color.to_bytes();
        }
    }

    /// Copies the palette entries that both bitmaps have.
    #[doc(alias = "dib_pal_cpy")]
    pub fn copy_palette(&mut self, source: &Self) {
        let size = self.colors().min(source.colors()) * 4;
        self.data[..size].copy_from_slice(&source.data[..size]);
    }

    /// Cuts out a rectangle. It may reach over the edges, those parts are 0.
    ///
    /// Returns `None` if the rectangle is empty or too large.
    #[doc(alias = "dib_copy")]
    pub fn crop(&self, left: i32, top: i32, right: i32, bottom: i32) -> Option<Self> {
        if left == right || top == bottom {
            return None;
        }
        let (left, right) = (i64::from(left.min(right)), i64::from(left.max(right)));
        let (top, bottom) = (i64::from(top.min(bottom)), i64::from(top.max(bottom)));
        let mut target = Self::new((right - left) as usize, (bottom - top) as usize, self.depth)?;
        target.copy_palette(self);

        let depth = self.depth as i64;
        let columns = right.min(self.width as i64) - left.max(0);
        let rows = bottom.min(self.height as i64) - top.max(0);
        if columns <= 0 || rows <= 0 {
            return Some(target);
        }
        let split = |bytes: i64| (bytes.max(0) as usize, (-bytes).max(0) as usize);
        let (source_x, target_x) = split((left * depth) >> 3);
        let (source_y, target_y) = split(top);
        let length = ((columns * depth + 7) / 8) as usize;
        let shift = if left > 0 { (left * depth) & 7 } else { 0 };
        let (source_pitch, target_pitch) = (self.pitch(), target.pitch());
        let pixels = target.pixels_mut();
        for y in 0..rows as usize {
            let from = (source_y + y) * source_pitch + source_x;
            let to = (target_y + y) * target_pitch + target_x;
            if shift == 0 {
                copy(pixels, to, self.pixels(), from, length);
                continue;
            }
            // A pixel of less than 8 bits starts in the middle of a byte.
            let byte = |at: usize| u16::from(self.pixels().get(at).copied().unwrap_or(0));
            for x in 0..length {
                pixels[to + x] = ((byte(from + x) << 8 | byte(from + x + 1)) >> (8 - shift)) as u8;
            }
        }
        Some(target)
    }
}

/// Bytes in a row that is padded to four bytes.
#[doc(alias = "dib_align")]
pub fn row_bytes(width: usize, depth: usize) -> usize {
    (width * depth).div_ceil(32) * 4
}

/// Copies bytes and leaves out what lies outside of either slice.
fn copy(target: &mut [u8], to: usize, source: &[u8], from: usize, length: usize) {
    let target = target.get_mut(to..).unwrap_or_default();
    let source = source.get(from..).unwrap_or_default();
    let length = length.min(target.len()).min(source.len());
    target[..length].copy_from_slice(&source[..length]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(width: usize, height: usize, depth: usize) -> Bitmap {
        let mut bitmap = Bitmap::new(width, height, depth).unwrap();
        for (index, byte) in bitmap.pixels_mut().iter_mut().enumerate() {
            *byte = index as u8 + 1;
        }
        bitmap
    }

    #[test]
    fn a_new_bitmap_has_padded_rows_and_a_red_palette() {
        let bitmap = Bitmap::new(5, 2, 4).unwrap();
        assert_eq!(
            (bitmap.pitch(), bitmap.colors(), bitmap.pixels().len()),
            (4, 16, 8)
        );
        assert_eq!(bitmap.color(7), Color::rgb(7, 0, 0));
        assert_eq!(Bitmap::new(5, 2, 24).unwrap().colors(), 0);
        assert!(Bitmap::new(5, 2, 2).is_none());
        assert!(Bitmap::new(100_000, 100_000, 8).is_none());
        assert!(Bitmap::new(usize::MAX, usize::MAX, 32).is_none());
    }

    #[test]
    fn colors_behind_the_palette_are_pixels() {
        let mut bitmap = numbered(8, 1, 8);
        assert_eq!(bitmap.color(256).to_bytes(), [1, 2, 3, 4]);
        assert_eq!(bitmap.color(258), Color::default());
        bitmap.set_color(257, Color::from_bytes([9, 8, 7, 6]));
        bitmap.set_color(usize::MAX, Color::default());
        assert_eq!(bitmap.pixels(), [1, 2, 3, 4, 9, 8, 7, 6]);
    }

    #[test]
    fn color_formats() {
        let color = Color::rgb(0xFF, 0x47, 0x08);
        assert_eq!(color.to_rgb15(), 31 << 10 | 8 << 5 | 1);
        assert_eq!(color.to_bgr15(), 1 << 10 | 8 << 5 | 31);
        assert_eq!(color.distance(Color::rgb(0xFE, 0x49, 0x0B)), 1 + 4 + 9);
    }

    #[test]
    fn crop_cuts_and_extends() {
        let bitmap = numbered(4, 2, 8);
        assert_eq!(bitmap.crop(1, 1, 3, 2).unwrap().pixels(), [6, 7, 0, 0]);
        assert_eq!(bitmap.crop(3, 2, 1, 1).unwrap().pixels(), [6, 7, 0, 0]);
        assert_eq!(
            bitmap.crop(-1, -1, 3, 1).unwrap().pixels(),
            [0, 0, 0, 0, 0, 1, 2, 3]
        );
        assert_eq!(bitmap.crop(2, 0, 6, 1).unwrap().pixels(), [3, 4, 0, 0]);
        assert_eq!(bitmap.crop(9, 9, 13, 10).unwrap().pixels(), [0; 4]);
        assert!(bitmap.crop(1, 0, 1, 2).is_none());
    }

    #[test]
    fn crop_shifts_small_pixels() {
        let mut bitmap = Bitmap::new(8, 1, 4).unwrap();
        bitmap
            .pixels_mut()
            .copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        assert_eq!(
            bitmap.crop(1, 0, 5, 1).unwrap().pixels(),
            [0x23, 0x45, 0, 0]
        );
        assert_eq!(
            bitmap.crop(2, 0, 6, 1).unwrap().pixels(),
            [0x34, 0x56, 0, 0]
        );
        assert_eq!(
            bitmap.crop(5, 0, 8, 1).unwrap().pixels(),
            [0x67, 0x80, 0, 0]
        );
    }
}
