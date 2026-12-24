// SPDX-License-Identifier: MIT

//! Small files of every format.

use cldib::{Bitmap, Color};
use grit_image::Format;

const RED: Color = Color::rgb(255, 0, 0);
const GREEN: Color = Color::rgb(0, 255, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn rows(bitmap: &Bitmap) -> Vec<&[u8]> {
    let size = (bitmap.width() * bitmap.depth()).div_ceil(8);
    let rows = bitmap.pixels().chunks(bitmap.pitch());
    rows.map(|row| &row[..size]).collect()
}

/// Every shorter version of a file is an error.
fn assert_needs_all_bytes(format: Format, file: &[u8]) {
    for length in 0..file.len() {
        assert!(format.decode(&file[..length]).is_none(), "{length} bytes");
    }
}

#[test]
fn format_is_from_the_extension() {
    assert_eq!(Format::from_path("a/b.c/ball.PNG"), Some(Format::Png));
    assert_eq!(Format::from_path("ball.jpeg"), Some(Format::Jpeg));
    assert_eq!(Format::from_path("ball.targa"), Some(Format::Tga));
    assert_eq!(Format::from_path("ball.tiff"), None);
    assert_eq!(Format::from_path("png/ball"), None);
}

#[test]
fn written_files_can_be_read() {
    let mut paletted = Bitmap::new(5, 3, 8).unwrap();
    for index in 0..256 {
        paletted.set_color(index, Color::rgb(index as u8, 255 - index as u8, 7));
    }
    let mut true_color = Bitmap::new(5, 3, 24).unwrap();
    for (bitmap, bytes) in [(&mut paletted, 1), (&mut true_color, 3)] {
        let pitch = bitmap.pitch();
        for (y, row) in bitmap.pixels_mut().chunks_mut(pitch).enumerate() {
            for (x, byte) in row[..5 * bytes].iter_mut().enumerate() {
                *byte = (y * 50 + x) as u8;
            }
        }
    }
    let formats = [Format::Bmp, Format::Gif, Format::Png, Format::Tga];
    for format in formats {
        let file = format.encode(&paletted).unwrap();
        assert_eq!(format.decode(&file).as_ref(), Some(&paletted), "{format:?}");
        assert!(format.can_write());
    }
    for format in formats {
        let file = format.encode(&true_color);
        let bitmap = file.and_then(|file| format.decode(&file));
        let expected = (format != Format::Gif).then_some(&true_color);
        assert_eq!(bitmap.as_ref(), expected, "{format:?}");
    }
}

/// A BMP file with a header of 40 bytes.
fn bmp(size: [i32; 2], depth: u16, compression: u32, palette: &[[u8; 4]], data: &[u8]) -> Vec<u8> {
    let start = 54 + palette.len() as u32 * 4;
    let mut file = b"BM".to_vec();
    file.extend((start + data.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(start.to_le_bytes());
    file.extend(40_u32.to_le_bytes());
    file.extend(size.map(i32::to_le_bytes).as_flattened());
    file.extend([1, 0]);
    file.extend(depth.to_le_bytes());
    file.extend(compression.to_le_bytes());
    file.extend([0; 12]);
    file.extend((palette.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(palette.as_flattened());
    file.extend(data);
    file
}

#[test]
fn bmp_rows_can_have_either_order() {
    let palette = [[0, 0, 255, 0], [0, 255, 0, 0]];
    let data = [0x01, 0x10, 0, 0, 0x11, 0x00, 0, 0];
    let file = bmp([3, 2], 4, 0, &palette, &data);
    let bitmap = Format::Bmp.decode(&file).unwrap();
    assert_eq!((bitmap.width(), bitmap.height(), bitmap.depth()), (3, 2, 4));
    assert_eq!((bitmap.color(0), bitmap.color(1)), (RED, GREEN));
    assert_eq!(rows(&bitmap), [[0x11, 0x00], [0x01, 0x10]]);
    assert_needs_all_bytes(Format::Bmp, &file);

    let file = bmp([3, -2], 4, 0, &palette, &data);
    let bitmap = Format::Bmp.decode(&file).unwrap();
    assert_eq!(rows(&bitmap), [[0x01, 0x10], [0x11, 0x00]]);
}

#[test]
fn bmp_runs() {
    // A run, a new line, two pixels as they are, a step to the right.
    let data = [5, 7, 0, 0, 0, 3, 1, 2, 3, 0, 0, 2, 1, 0, 1, 9, 0, 1];
    let bitmap = Format::Bmp.decode(&bmp([5, 2], 8, 1, &[], &data)).unwrap();
    assert_eq!(rows(&bitmap), [[1, 2, 3, 0, 9], [7, 7, 7, 7, 7]]);
}

fn png(color: png::ColorType, depth: png::BitDepth, size: (u32, u32), data: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, size.0, size.1);
    encoder.set_color(color);
    encoder.set_depth(depth);
    if color == png::ColorType::Indexed {
        encoder.set_palette(vec![255, 0, 0, 0, 255, 0, 0, 0, 255]);
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    file
}

#[test]
fn png_depth_is_the_one_of_the_file() {
    use png::{BitDepth, ColorType};
    let decode = |color, depth, size, data: &[u8]| {
        let file = png(color, depth, size, data);
        assert_needs_all_bytes(Format::Png, &file);
        Format::Png.decode(&file).unwrap()
    };
    let bitmap = decode(ColorType::Indexed, BitDepth::Four, (3, 1), &[0x01, 0x20]);
    assert_eq!(bitmap.depth(), 4);
    assert_eq!((bitmap.color(0), bitmap.color(2)), (RED, BLUE));
    assert_eq!(rows(&bitmap), [[0x01, 0x20]]);

    // There are no bitmaps with two bits.
    let bitmap = decode(ColorType::Indexed, BitDepth::Two, (4, 1), &[0b0001_1000]);
    assert_eq!(rows(&bitmap), [[0, 1, 2, 0]]);
    let bitmap = decode(ColorType::Grayscale, BitDepth::Two, (4, 1), &[0b0001_1011]);
    assert_eq!(rows(&bitmap), [[0, 85, 170, 255]]);

    let bitmap = decode(ColorType::Rgb, BitDepth::Eight, (1, 1), &[1, 2, 3]);
    assert_eq!(rows(&bitmap), [[3, 2, 1]]);
    let bitmap = decode(ColorType::Rgba, BitDepth::Eight, (1, 1), &[1, 2, 3, 4]);
    assert_eq!(rows(&bitmap), [[3, 2, 1, 4]]);
}

#[test]
fn png_gamma_is_corrected() {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 4, 1);
    encoder.set_source_gamma(png::ScaledFloat::from_scaled(100_000));
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[0, 64, 128, 255]).unwrap();
    writer.finish().unwrap();
    let bitmap = Format::Png.decode(&file).unwrap();
    // 255 * (sample / 255) ^ (1 / 2.2)
    assert_eq!(rows(&bitmap), [[0, 136, 186, 255]]);
}

#[test]
fn gif_shows_the_first_frame() {
    // Two pixels per row, in the order of an interlaced image. Code 4 clears the
    // table, so that all codes have three bits, and 5 is the end.
    let codes = [4, 1, 0, 4, 0, 1, 4, 1, 1, 4, 0, 0, 4, 1, 0, 5];
    let bits = codes
        .iter()
        .rev()
        .fold(0_u64, |bits, code| bits << 3 | code);
    let mut file = b"GIF89a".to_vec();
    file.extend([9, 0, 9, 0, 0x80, 0, 0, 255, 0, 0, 0, 255, 0]);
    file.extend([0x21, 0xF9, 4, 1, 0, 0, 1, 0]);
    file.extend([0x2C, 3, 0, 3, 0, 2, 0, 5, 0, 0x40, 2, 6]);
    file.extend(&bits.to_le_bytes()[..6]);
    file.push(0);
    assert_needs_all_bytes(Format::Gif, &file);
    file.push(0x3B);

    let bitmap = Format::Gif.decode(&file).unwrap();
    assert_eq!((bitmap.width(), bitmap.height(), bitmap.depth()), (2, 5, 1));
    assert_eq!((bitmap.color(0), bitmap.color(1)), (RED, GREEN));
    assert_eq!(rows(&bitmap), [[0x80], [0x00], [0xC0], [0x80], [0x40]]);
}

fn pcx(bits: u8, planes: u8, [width, height]: [u8; 2], plane_size: u8, data: &[u8]) -> Vec<u8> {
    let mut file = vec![0; 128];
    file[..4].copy_from_slice(&[10, 5, 1, bits]);
    // The last column and row, with an offset of 2.
    file[4..12].copy_from_slice(&[2, 0, 2, 0, width + 1, 0, height + 1, 0]);
    file[16..22].copy_from_slice(&[255, 0, 0, 0, 255, 0]);
    file[65..67].copy_from_slice(&[planes, plane_size]);
    file.extend(data);
    file
}

#[test]
fn pcx_planes() {
    let file = pcx(1, 4, [3, 1], 2, &[0x80, 0, 0x40, 0, 0x20, 0, 0x20, 0]);
    let bitmap = Format::Pcx.decode(&file).unwrap();
    assert_eq!((bitmap.color(0), bitmap.color(1)), (RED, GREEN));
    assert_eq!(rows(&bitmap), [[0x12, 0xC0]]);
    assert_needs_all_bytes(Format::Pcx, &file);

    let file = pcx(8, 3, [2, 1], 2, &[1, 2, 0xC2, 3, 0xC1, 0xC4, 5]);
    let bitmap = Format::Pcx.decode(&file).unwrap();
    assert_eq!(rows(&bitmap), [[0xC4, 3, 1, 5, 3, 2]]);
}

#[test]
fn pcx_palette_is_at_the_end() {
    let mut file = pcx(8, 1, [3, 2], 4, &[0xC3, 1, 0, 5, 6, 7, 0]);
    let bitmap = Format::Pcx.decode(&file).unwrap();
    assert_eq!(bitmap.color(1), Color::rgb(1, 1, 1));
    file.extend([12, 0, 0, 0, 0, 0, 255]);
    file.resize(file.len() + 254 * 3, 0);
    let bitmap = Format::Pcx.decode(&file).unwrap();
    assert_eq!(bitmap.color(1), BLUE);
    assert_eq!(rows(&bitmap), [[1, 1, 1], [5, 6, 7]]);
}

#[test]
fn tga_directions_and_runs() {
    let header = |kind, depth, flags| {
        [
            0, 0, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 2, 0, depth, flags,
        ]
    };
    let decode = |kind, depth, flags, data: &[u8]| {
        let file = [&header(kind, depth, flags), data].concat();
        assert_needs_all_bytes(Format::Tga, &file);
        Format::Tga.decode(&file).unwrap()
    };
    let grey = [1, 2, 3, 4, 5, 6];
    assert_eq!(rows(&decode(3, 8, 0, &grey)), [[4, 5, 6], [1, 2, 3]]);
    assert_eq!(rows(&decode(3, 8, 0x20, &grey)), [[1, 2, 3], [4, 5, 6]]);
    assert_eq!(rows(&decode(3, 8, 0x30, &grey)), [[3, 2, 1], [6, 5, 4]]);

    // Runs go over the end of a row.
    let bitmap = decode(11, 8, 0x20, &[0x83, 7, 1, 8, 9]);
    assert_eq!(rows(&bitmap), [[7, 7, 7], [7, 8, 9]]);
    let bitmap = decode(10, 16, 0x20, &[0x85, 0x34, 0x92]);
    assert_eq!(rows(&bitmap), [[0x34, 0x12, 0x34, 0x12, 0x34, 0x12]; 2]);
}

#[test]
fn tga_palette_starts_at_its_first_color() {
    let mut file = vec![2, 1, 1, 5, 0, 2, 0, 24, 0, 0, 0, 0, 2, 0, 1, 0, 8, 0];
    file.extend(b"hi");
    file.extend([0, 0, 255, 0, 255, 0, 5, 6]);
    let bitmap = Format::Tga.decode(&file).unwrap();
    assert_eq!((bitmap.color(5), bitmap.color(6)), (RED, GREEN));
    assert_eq!(bitmap.color(7), Color::rgb(7, 7, 7));
    assert_eq!(rows(&bitmap), [[5, 6]]);
}

#[test]
fn jpeg_with_one_channel_is_grey() {
    // One block. Each table has a single code, and its value is 0.
    let table = |class| {
        let mut table = vec![0xFF, 0xC4, 0, 20, class, 1];
        table.resize(22, 0);
        table
    };
    let mut file = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    file.resize(file.len() + 64, 1);
    file.extend([0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0]);
    file.extend(table(0x00));
    file.extend(table(0x10));
    file.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0, 0x3F, 0xFF, 0xD9]);
    let bitmap = Format::Jpeg.decode(&file).unwrap();
    assert_eq!(
        (bitmap.depth(), bitmap.color(128)),
        (8, Color::rgb(128, 128, 128))
    );
    assert_eq!(rows(&bitmap), [[128; 8]; 8]);
    assert!(Format::Jpeg.decode(&file[..100]).is_none());
    assert!(Format::Jpeg.encode(&bitmap).is_none());
}
