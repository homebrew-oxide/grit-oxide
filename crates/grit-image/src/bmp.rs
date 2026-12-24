// SPDX-License-Identifier: MIT

use cldib::{Bitmap, Color, row_bytes};

use crate::{DOTS_PER_METER, Reader, new_bitmap};

const FILE_HEADER_SIZE: usize = 14;
/// `BITMAPCOREHEADER` of OS/2 1.x.
const CORE_HEADER: u32 = 12;
/// `BITMAPINFOHEADER2` of OS/2 2.x.
const OS2_HEADER: u32 = 64;
/// `BITMAPINFOHEADER` and its longer versions.
const INFO_HEADERS: [u32; 6] = [40, 52, 56, OS2_HEADER, 108, 124];

const RLE8: u32 = 1;
const RLE4: u32 = 2;

pub fn decode(file: &[u8]) -> Option<Bitmap> {
    if !file.starts_with(b"BM") {
        return None;
    }
    let mut reader = Reader::new(file);
    reader.position = 10;
    let pixels_at = reader.u32()? as usize;

    let header_size = reader.u32()?;
    let (width, height, bits, compression, mut used);
    if header_size == CORE_HEADER {
        (width, height) = (i32::from(reader.u16()?), i32::from(reader.u16()?));
        reader.u16()?;
        bits = reader.u16()?;
        (compression, used) = (0, 0);
    } else if INFO_HEADERS.contains(&header_size) {
        (width, height) = (reader.u32()? as i32, reader.u32()? as i32);
        reader.u16()?;
        bits = reader.u16()?;
        compression = reader.u32()?;
        reader.position += 12;
        used = reader.u32()?;
    } else {
        return None;
    }

    let depth = usize::from(bits);
    if !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32) {
        return None;
    }
    let rows = height.unsigned_abs() as usize;
    let source = file.get(pixels_at..).unwrap_or_default();
    let width = width.unsigned_abs() as usize;
    let pitch = row_bytes(width, depth);
    let is_packed = depth <= 8 && compression != 0;
    let complete = if is_packed {
        // Every two bytes are up to 255 pixels, but blank space takes none.
        (source.len() * 128).max(1 << 24)
    } else if depth <= 8 {
        source.len()
    } else {
        // The end of the last row can be missing.
        source.len() + pitch - 1
    };
    if pitch.checked_mul(rows)? > complete {
        return None;
    }
    let mut bitmap = new_bitmap(width, rows, depth)?;
    if depth <= 8 {
        let colors = bitmap.colors();
        if used == 0 || used as usize > colors {
            used = colors as u32;
        }
        let palette_at = FILE_HEADER_SIZE + header_size as usize;
        let palette = file.get(palette_at..).unwrap_or_default();
        // Files of OS/2 can have both.
        let is_short = header_size == CORE_HEADER
            || header_size == OS2_HEADER && palette_at + used as usize * 3 == pixels_at;
        let entry = if is_short { 3 } else { 4 };
        for (index, color) in palette.chunks_exact(entry).take(used as usize).enumerate() {
            let reserved = color.get(3).copied().unwrap_or(0);
            let color = Color::from_bytes([color[0], color[1], color[2], reserved]);
            bitmap.set_color(index, color);
        }
    }

    match (compression, depth) {
        (RLE8, 8) | (RLE4, 4) => unpack(&mut bitmap, source)?,
        _ if is_packed => return None,
        _ => {
            let target = bitmap.pixels_mut();
            for (y, row) in source.chunks(pitch).take(rows).enumerate() {
                let y = if height > 0 { rows - 1 - y } else { y };
                target[y * pitch..][..row.len()].copy_from_slice(row);
            }
        }
    }
    Some(bitmap)
}

/// Unpacks run length encoding, which is always from bottom to top. `None` if
/// the data ends too early. What lies outside of the bitmap is left out.
fn unpack(bitmap: &mut Bitmap, source: &[u8]) -> Option<()> {
    let (width, height, depth) = (bitmap.width(), bitmap.height(), bitmap.depth());
    let pitch = row_bytes(width, depth);
    let pixels = bitmap.pixels_mut();
    let mut set = |x: usize, y: usize, pixel: u8| {
        if x < width && y < height {
            let byte = &mut pixels[(height - 1 - y) * pitch + x * depth / 8];
            let shift = 8 - depth - x * depth % 8;
            *byte = *byte & !(0xFF >> (8 - depth) << shift) | pixel << shift;
        }
    };
    let pixel = |bytes: &[u8], index: usize| {
        if depth == 8 {
            bytes[index]
        } else {
            bytes[index / 2] >> (4 - index % 2 * 4) & 0x0F
        }
    };

    let mut reader = Reader::new(source);
    let (mut x, mut y) = (0, 0);
    while y * width + x < height * width {
        let [count, value] = reader.bytes()?;
        match (count, value) {
            (0, 0) => (x, y) = (0, y + 1),
            (0, 1) => return Some(()),
            (0, 2) => {
                let [right, up] = reader.bytes()?;
                x += usize::from(right);
                y += usize::from(up);
            }
            (0, count) => {
                let count = usize::from(count);
                let size = (count * depth).div_ceil(8);
                let bytes = reader.rest().get(..size)?;
                for index in 0..count {
                    set(x + index, y, pixel(bytes, index));
                }
                x += count;
                reader.position += size.next_multiple_of(2);
            }
            (count, value) => {
                for index in 0..usize::from(count) {
                    let bytes = [value; 2];
                    set(x + index, y, pixel(&bytes, index % 2));
                }
                x += usize::from(count);
            }
        }
    }
    Some(())
}

pub fn encode(bitmap: &Bitmap) -> Option<Vec<u8>> {
    let depth = bitmap.depth();
    if !matches!(depth, 8 | 24 | 32) {
        return None;
    }
    let colors = bitmap.colors();
    let pixels_at = FILE_HEADER_SIZE + 40 + colors * 4;
    let size = u32::try_from(pixels_at + bitmap.pixels().len()).ok()?;

    let mut file = Vec::with_capacity(size as usize);
    file.extend(b"BM");
    file.extend(size.to_le_bytes());
    file.extend([0; 4]);
    file.extend((pixels_at as u32).to_le_bytes());
    file.extend(40_u32.to_le_bytes());
    file.extend((bitmap.width() as u32).to_le_bytes());
    file.extend((bitmap.height() as u32).to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend((depth as u16).to_le_bytes());
    file.extend([0; 8]);
    file.extend(DOTS_PER_METER.to_le_bytes());
    file.extend(DOTS_PER_METER.to_le_bytes());
    file.extend((colors as u32).to_le_bytes());
    file.extend((colors as u32).to_le_bytes());
    for index in 0..colors {
        file.extend(bitmap.color(index).to_bytes());
    }
    for row in bitmap.pixels().rchunks(bitmap.pitch()) {
        file.extend_from_slice(row);
    }
    Some(file)
}
