// SPDX-License-Identifier: MIT

use cldib::{Bitmap, Color};
use weezl::{BitOrder, LzwStatus, decode::Decoder, encode::Encoder};

use crate::{Reader, new_bitmap};

const EXTENSION: u8 = 0x21;
const IMAGE: u8 = 0x2C;
const END: u8 = 0x3B;
const HAS_PALETTE: u8 = 0x80;
const INTERLACED: u8 = 0x40;
/// First row and distance of the rows in the parts of an interlaced image.
const PARTS: [(usize, usize); 4] = [(0, 8), (4, 8), (2, 4), (1, 2)];

/// Reads the first frame. Its position on the screen does not matter.
pub fn decode(file: &[u8]) -> Option<Bitmap> {
    let mut reader = Reader::new(file);
    if !matches!(&reader.bytes()?, b"GIF87a" | b"GIF89a") {
        return None;
    }
    let _screen_size: [u8; 4] = reader.bytes()?;
    let [flags, _background, _aspect_ratio] = reader.bytes()?;
    let screen_palette = palette(&mut reader, flags)?;
    loop {
        match reader.bytes()? {
            [EXTENSION] => {
                let [_label] = reader.bytes()?;
                sub_blocks(&mut reader)?;
            }
            [IMAGE] => break,
            _ => return None,
        }
    }

    let _position: [u8; 4] = reader.bytes()?;
    let width = usize::from(reader.u16()?);
    let height = usize::from(reader.u16()?);
    let [flags] = reader.bytes()?;
    let palette = palette(&mut reader, flags)?.or(screen_palette);
    let depth = match palette.map(<[_]>::len) {
        Some(..=2) => 1,
        Some(..=16) => 4,
        _ => 8,
    };
    let [code_size @ 1..=8] = reader.bytes()? else {
        return None;
    };
    let packed = sub_blocks(&mut reader)?;
    // A code has at least two bits, and no string is longer than the table.
    if packed.len().saturating_mul(4 * 4096) < width * height {
        return None;
    }

    let mut bitmap = new_bitmap(width, height, depth)?;
    for (index, &[red, green, blue]) in palette.into_iter().flatten().enumerate() {
        bitmap.set_color(index, Color::rgb(red, green, blue));
    }
    let indices = unpack(&packed, code_size, width * height)?;
    let mut lines = indices.chunks(width);
    let parts = if flags & INTERLACED != 0 {
        &PARTS[..]
    } else {
        &[(0, 1)]
    };
    let pitch = bitmap.pitch();
    let pixels = bitmap.pixels_mut();
    for &(first, distance) in parts {
        let rows = pixels.chunks_mut(pitch).skip(first).step_by(distance);
        for (row, line) in rows.zip(&mut lines) {
            for (x, index) in line.iter().enumerate() {
                let index = index & (0xFF >> (8 - depth));
                row[x * depth / 8] |= index << (8 - depth - x * depth % 8);
            }
        }
    }
    Some(bitmap)
}

/// The outer `None` stands for a file that is too short.
fn palette<'a>(reader: &mut Reader<'a>, flags: u8) -> Option<Option<&'a [[u8; 3]]>> {
    if flags & HAS_PALETTE == 0 {
        return Some(None);
    }
    let palette = reader.rest().as_chunks().0.get(..2 << (flags & 7))?;
    reader.position += palette.as_flattened().len();
    Some(Some(palette))
}

/// Data is in blocks of up to 255 bytes. An empty one is the last.
fn sub_blocks(reader: &mut Reader<'_>) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let [size] = reader.bytes()?;
        let block = reader.rest().get(..usize::from(size))?;
        if block.is_empty() {
            return Some(data);
        }
        data.extend_from_slice(block);
        reader.position += block.len();
    }
}

fn unpack(mut packed: &[u8], code_size: u8, size: usize) -> Option<Vec<u8>> {
    let mut decoder = Decoder::new(BitOrder::Lsb, code_size);
    let mut unpacked = vec![0; size];
    let mut filled = 0;
    while filled < size {
        let result = decoder.decode_bytes(packed, &mut unpacked[filled..]);
        filled += result.consumed_out;
        packed = &packed[result.consumed_in..];
        let is_last = !matches!(result.status, Ok(LzwStatus::Ok));
        if is_last && filled < size {
            return None;
        }
    }
    Some(unpacked)
}

/// Only images with a palette can be GIF files.
pub fn encode(bitmap: &Bitmap) -> Option<Vec<u8>> {
    if bitmap.depth() != 8 {
        return None;
    }
    let width = u16::try_from(bitmap.width()).ok()?.to_le_bytes();
    let height = u16::try_from(bitmap.height()).ok()?.to_le_bytes();
    let rows = bitmap.pixels().chunks(bitmap.pitch());
    let indices: Vec<u8> = rows
        .flat_map(|row| &row[..bitmap.width()])
        .copied()
        .collect();
    let packed = Encoder::new(BitOrder::Lsb, 8).encode(&indices).ok()?;

    let mut file = b"GIF89a".to_vec();
    file.extend([width, height].as_flattened());
    // 256 colors with 8 bits per channel.
    file.extend([HAS_PALETTE | 0x77, 0, 0]);
    for index in 0..256 {
        let color = bitmap.color(index);
        file.extend([color.red, color.green, color.blue]);
    }
    file.extend([IMAGE, 0, 0, 0, 0]);
    file.extend([width, height].as_flattened());
    file.extend([0, 8]);
    for block in packed.chunks(255) {
        file.push(block.len() as u8);
        file.extend_from_slice(block);
    }
    file.extend([0, END]);
    Some(file)
}
