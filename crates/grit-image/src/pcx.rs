// SPDX-License-Identifier: MIT

use cldib::{Bitmap, Color};

use crate::{Reader, new_bitmap};

const HEADER_SIZE: usize = 128;
/// The palette with 256 colors is at the end of the file, behind this byte.
const PALETTE_TAG: u8 = 12;
const PALETTE_SIZE: usize = 256 * 3;

pub fn decode(file: &[u8]) -> Option<Bitmap> {
    let mut header = Reader::new(file);
    let [manufacturer, version, encoding, bits] = header.bytes()?;
    if manufacturer != 10 || !matches!(version, 0 | 2..=5) {
        return None;
    }
    let [left, top, right, bottom] = [(); 4].map(|()| header.u16().map(usize::from));
    let width = (right? + 1).checked_sub(left?)?;
    let height = (bottom? + 1).checked_sub(top?)?;
    let _dots_per_inch: [u8; 4] = header.bytes()?;
    let first_colors: [u8; 48] = header.bytes()?;
    let [_, planes] = header.bytes()?;
    let plane_size = usize::from(header.u16()?);

    let depth = match (bits, planes) {
        (1, 1) => 1,
        (1, 4) => 4,
        (8, 1) => 8,
        (8, 3) => 24,
        _ => return None,
    };
    if plane_size * 8 < width * usize::from(bits) {
        return None;
    }

    let mut data = file.get(HEADER_SIZE..)?;
    let size = plane_size * usize::from(planes) * height;
    // A run of 63 bytes takes two bytes.
    if data.len().saturating_mul(32) < size {
        return None;
    }
    let mut bitmap = new_bitmap(width, height, depth)?;
    let colors = match depth {
        1 => &[0, 0, 0, 255, 255, 255][..],
        4 => &first_colors,
        8 => last_colors(file).unwrap_or_default(),
        _ => &[],
    };
    for (index, &[red, green, blue]) in colors.as_chunks().0.iter().enumerate() {
        bitmap.set_color(index, Color::rgb(red, green, blue));
    }

    let unpacked;
    if encoding == 1 {
        unpacked = unpack(data, size)?;
        data = &unpacked;
    }
    let pitch = bitmap.pitch();
    let rows = bitmap.pixels_mut().chunks_mut(pitch);
    let lines = data.get(..size)?.chunks(plane_size * usize::from(planes));
    for (row, line) in rows.zip(lines) {
        match depth {
            1 | 8 => {
                let size = (width * depth).div_ceil(8);
                row[..size].copy_from_slice(&line[..size]);
            }
            4 => {
                for (index, plane) in line.chunks(plane_size).enumerate() {
                    for x in 0..width {
                        let bit = plane[x / 8] >> (7 - x % 8) & 1;
                        row[x / 2] |= bit << index << (4 - x % 2 * 4);
                    }
                }
            }
            _ => {
                for (index, plane) in line.chunks(plane_size).enumerate() {
                    for x in 0..width {
                        row[x * 3 + 2 - index] = plane[x];
                    }
                }
            }
        }
    }
    Some(bitmap)
}

fn last_colors(file: &[u8]) -> Option<&[u8]> {
    let start = file.len().checked_sub(PALETTE_SIZE)?;
    (start > HEADER_SIZE && file[start - 1] == PALETTE_TAG).then(|| &file[start..])
}

/// Bytes from 0xC0 are the length of a run. Runs can go over the end of a line.
fn unpack(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut unpacked = Vec::with_capacity(size);
    let mut data = data.iter();
    while unpacked.len() < size {
        let byte = *data.next()?;
        if byte >= 0xC0 {
            let length = usize::from(byte & 0x3F).min(size - unpacked.len());
            unpacked.resize(unpacked.len() + length, *data.next()?);
        } else {
            unpacked.push(byte);
        }
    }
    Some(unpacked)
}
