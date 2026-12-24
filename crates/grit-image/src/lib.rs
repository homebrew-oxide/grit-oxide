// SPDX-License-Identifier: MIT

//! Reads and writes image files.
//!
//! The bitmaps are the same that grit gets from FreeImage. Rows are from top to
//! bottom, and the number of bits per pixel is the one of the file wherever
//! that is possible.

#![forbid(unsafe_code)]

mod bmp;
mod gif;
mod jpeg;
mod pcx;
mod png;
mod tga;

use cldib::{Bitmap, Color};

/// The resolution of written files, 72 dots per inch.
const DOTS_PER_METER: u32 = 2835;

/// A file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bmp,
    Gif,
    Jpeg,
    Pcx,
    Png,
    Tga,
}

impl Format {
    /// The format of a file, from its extension. The content does not matter.
    #[doc(alias = "FreeImage_GetFIFFromFilename")]
    pub fn from_path(path: &str) -> Option<Self> {
        let extension = path.rsplit('.').next()?.to_ascii_lowercase();
        match extension.as_str() {
            "bmp" => Some(Self::Bmp),
            "gif" => Some(Self::Gif),
            "jpg" | "jif" | "jpeg" | "jpe" => Some(Self::Jpeg),
            "pcx" => Some(Self::Pcx),
            "png" => Some(Self::Png),
            "tga" | "targa" => Some(Self::Tga),
            _ => None,
        }
    }

    /// Whether [`encode`](Self::encode) works for this format.
    pub fn can_write(self) -> bool {
        matches!(self, Self::Bmp | Self::Gif | Self::Png | Self::Tga)
    }

    /// Reads an image. `None` if it is damaged or has an unusual format.
    #[doc(alias = "cldib_load")]
    pub fn decode(self, file: &[u8]) -> Option<Bitmap> {
        match self {
            Self::Bmp => bmp::decode(file),
            Self::Gif => gif::decode(file),
            Self::Jpeg => jpeg::decode(file),
            Self::Pcx => pcx::decode(file),
            Self::Png => png::decode(file),
            Self::Tga => tga::decode(file),
        }
    }

    /// Writes an image with a palette or with 24 bits per pixel.
    #[doc(alias = "cldib_save")]
    pub fn encode(self, bitmap: &Bitmap) -> Option<Vec<u8>> {
        match self {
            Self::Bmp => bmp::encode(bitmap),
            Self::Gif => gif::encode(bitmap),
            Self::Png => png::encode(bitmap),
            Self::Tga => tga::encode(bitmap),
            Self::Jpeg | Self::Pcx => None,
        }
    }
}

/// A bitmap of a file. Palettes of 8 bits per pixel start as a ramp of greys,
/// all others as black.
fn new_bitmap(width: usize, height: usize, depth: usize) -> Option<Bitmap> {
    if width == 0 || height == 0 {
        return None;
    }
    let mut bitmap = Bitmap::new(width, height, depth)?;
    for index in 0..bitmap.colors() {
        let grey = if depth == 8 { index as u8 } else { 0 };
        bitmap.set_color(index, Color::rgb(grey, grey, grey));
    }
    Some(bitmap)
}

/// Fields of a file, one after the other. All numbers are little endian.
struct Reader<'a> {
    file: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(file: &'a [u8]) -> Self {
        Self { file, position: 0 }
    }

    fn rest(&self) -> &'a [u8] {
        self.file.get(self.position..).unwrap_or_default()
    }

    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes = self.rest().first_chunk()?;
        self.position += N;
        Some(*bytes)
    }

    fn u16(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }
}
