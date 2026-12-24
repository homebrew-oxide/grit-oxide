// SPDX-License-Identifier: MIT

use cldib::{Bitmap, Color};

use crate::{Reader, new_bitmap};

/// The size of the header. It can have a comment behind it.
const HEADER_SIZE: usize = 18;
/// The end of a file of version 2.
const SIGNATURE: &[u8] = b"TRUEVISION-XFILE.\0";
const RIGHT_TO_LEFT: u8 = 0x10;
const TOP_TO_BOTTOM: u8 = 0x20;

pub fn decode(file: &[u8]) -> Option<Bitmap> {
    let mut reader = Reader::new(file);
    let [comment_size, has_palette, kind] = reader.bytes()?;
    let first_color = usize::from(reader.u16()?);
    let color_count = usize::from(reader.u16()?);
    let [color_depth] = reader.bytes()?;
    let _origin: [u8; 4] = reader.bytes()?;
    let width = usize::from(reader.u16()?);
    let height = usize::from(reader.u16()?);
    let [depth, flags] = reader.bytes()?;
    reader.position += usize::from(comment_size);

    let depth = match (kind & !8, depth) {
        (1 | 3, 8) => 8,
        (2, 15 | 16) => 16,
        (2, 24 | 32) => usize::from(depth),
        _ => return None,
    };
    let is_packed = kind & 8 != 0;

    let color_size = usize::from(color_depth).div_ceil(8);
    let colors = if has_palette == 0 {
        &[]
    } else {
        reader.rest().get(..color_count * color_size)?
    };
    reader.position += colors.len();
    let data = reader.rest();
    let size = width * height * depth / 8;
    // A run of 128 pixels takes one byte more than a pixel.
    let factor = if is_packed { 128 } else { 1 };
    if data.len().saturating_mul(factor) < size {
        return None;
    }

    let mut bitmap = new_bitmap(width, height, depth)?;
    if depth == 8 && has_palette != 0 {
        for (index, bytes) in colors.chunks(color_size.max(1)).enumerate() {
            let color = match (color_depth, bytes) {
                (15 | 16, &[low, high]) => {
                    let color = u16::from_le_bytes([low, high]);
                    let channel = |shift: u32| ((color >> shift & 31) * 255 / 31) as u8;
                    Color::rgb(channel(10), channel(5), channel(0))
                }
                (24 | 32, &[blue, green, red, ..]) => Color::rgb(red, green, blue),
                _ => return None,
            };
            if first_color + index < 256 {
                bitmap.set_color(first_color + index, color);
            }
        }
    }

    let unpacked;
    let pixels = if is_packed {
        unpacked = unpack(data, depth / 8, size)?;
        &unpacked
    } else {
        &data[..size]
    };
    let pitch = bitmap.pitch();
    let size = width * depth / 8;
    let is_top_down = flags & TOP_TO_BOTTOM != 0;
    let rows = bitmap.pixels_mut().chunks_mut(pitch).enumerate();
    for (y, row) in rows {
        let line = if is_top_down { y } else { height - 1 - y };
        let line = &pixels[line * size..][..size];
        if flags & RIGHT_TO_LEFT == 0 {
            row[..size].copy_from_slice(line);
        } else {
            let pixels = line.rchunks(depth / 8);
            for (target, pixel) in row.chunks_mut(depth / 8).zip(pixels) {
                target.copy_from_slice(pixel);
            }
        }
        if depth == 16 {
            // The highest bit is the alpha value.
            row.iter_mut()
                .skip(1)
                .step_by(2)
                .for_each(|byte| *byte &= 0x7F);
        }
    }
    Some(bitmap)
}

/// A packet is up to 128 pixels, or one pixel that is repeated.
fn unpack(mut data: &[u8], pixel_size: usize, size: usize) -> Option<Vec<u8>> {
    let mut unpacked = Vec::with_capacity(size);
    while unpacked.len() < size {
        let (&packet, rest) = data.split_first()?;
        let count = usize::from(packet & 0x7F) + 1;
        let is_run = packet & 0x80 != 0;
        let (pixels, rest) = rest.split_at_checked(if is_run {
            pixel_size
        } else {
            (count * pixel_size).min(size - unpacked.len())
        })?;
        if is_run {
            let count = count.min((size - unpacked.len()) / pixel_size);
            unpacked.extend(pixels.iter().cycle().take(count * pixel_size));
        } else {
            unpacked.extend_from_slice(pixels);
        }
        data = rest;
    }
    Some(unpacked)
}

pub fn encode(bitmap: &Bitmap) -> Option<Vec<u8>> {
    let depth = bitmap.depth();
    let colors = bitmap.colors();
    if !matches!(depth, 8 | 24 | 32) {
        return None;
    }
    let (width, height) = (bitmap.width(), bitmap.height());
    let mut file = Vec::with_capacity(HEADER_SIZE + colors * 3 + bitmap.pixels().len());
    let (has_palette, kind, color_depth) = if colors > 0 { (1, 1, 24) } else { (0, 2, 0) };
    file.extend([0, has_palette, kind, 0, 0]);
    file.extend((colors as u16).to_le_bytes());
    file.extend([color_depth, 0, 0, 0, 0]);
    file.extend(u16::try_from(width).ok()?.to_le_bytes());
    file.extend(u16::try_from(height).ok()?.to_le_bytes());
    file.extend([depth as u8, 0]);
    for index in 0..colors {
        let color = bitmap.color(index);
        file.extend([color.blue, color.green, color.red]);
    }
    for row in bitmap.pixels().rchunks(bitmap.pitch()) {
        file.extend_from_slice(&row[..width * depth / 8]);
    }
    file.extend([0; 8]);
    file.extend(SIGNATURE);
    Some(file)
}
