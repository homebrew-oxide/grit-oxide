// SPDX-License-Identifier: MIT

use std::io::Cursor;

use cldib::Bitmap;
use zune_core::{colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;

use crate::new_bitmap;

/// Images with one channel become 8 bits per pixel, all others 24.
pub fn decode(file: &[u8]) -> Option<Bitmap> {
    let mut decoder = JpegDecoder::new(Cursor::new(file));
    decoder.decode_headers().ok()?;
    let is_grey = decoder.input_colorspace()? == ColorSpace::Luma;
    let (colorspace, bytes) = if is_grey {
        (ColorSpace::Luma, 1)
    } else {
        (ColorSpace::BGR, 3)
    };
    decoder.set_options(DecoderOptions::default().jpeg_set_out_colorspace(colorspace));
    let (width, height) = decoder.dimensions()?;
    // A block of 64 pixels takes one bit or more.
    if file.len().saturating_mul(8 * 64) < width * height {
        return None;
    }
    let samples = decoder.decode().ok()?;

    let mut bitmap = new_bitmap(width, height, bytes * 8)?;
    let pitch = bitmap.pitch();
    let rows = bitmap.pixels_mut().chunks_mut(pitch);
    for (row, samples) in rows.zip(samples.chunks(width * bytes)) {
        row[..samples.len()].copy_from_slice(samples);
    }
    Some(bitmap)
}
