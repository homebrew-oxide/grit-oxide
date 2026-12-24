// SPDX-License-Identifier: MIT

use std::io::Cursor;

use cldib::{Bitmap, Color};
use png::{BitDepth, ColorType, Decoder, Encoder, Limits, PixelDimensions, Transformations, Unit};

use crate::{DOTS_PER_METER, new_bitmap};

/// The gamma of the screen that images are corrected for, times 100000.
const SCREEN_GAMMA: f64 = 220_000.0;

/// Compressed data is never smaller than this part of the original.
const DEFLATE_LIMIT: usize = 1032;

pub fn decode(file: &[u8]) -> Option<Bitmap> {
    let limits = Limits { bytes: 1 << 30 };
    let mut decoder = Decoder::new_with_limits(Cursor::new(file), limits);
    decoder.set_transformations(Transformations::IDENTITY);
    let mut reader = decoder.read_info().ok()?;
    let size = reader.output_buffer_size()?;
    if file.len().saturating_mul(DEFLATE_LIMIT) < size {
        return None;
    }
    let mut samples = vec![0; size];
    let frame = reader.next_frame(&mut samples).ok()?;
    reader.finish().ok()?;
    let info = reader.info();

    let (width, height) = (info.width as usize, info.height as usize);
    let gamma = Gamma::new(info);
    let correct: [u8; 256] =
        std::array::from_fn(|sample| gamma.correct(sample as f64, 255.0) as u8);
    let transparent = info.trns.as_deref();
    let bits = info.bit_depth as usize;
    let depth = match (info.color_type, bits) {
        (ColorType::Grayscale, 16) if transparent.is_some() => return None,
        (ColorType::Grayscale, 16) => 16,
        (ColorType::Grayscale | ColorType::Indexed, 2) => 8,
        (ColorType::Grayscale | ColorType::Indexed, _) if transparent.is_some() => 8,
        (ColorType::Grayscale | ColorType::Indexed, bits) => bits,
        (_, 16) => return None,
        (ColorType::Rgb, _) if transparent.is_none() => 24,
        _ => 32,
    };

    let mut bitmap = new_bitmap(width, height, depth)?;
    match info.color_type {
        ColorType::Indexed => {
            let palette = info.palette.as_deref()?.as_chunks().0;
            for (index, color) in palette.iter().take(bitmap.colors()).enumerate() {
                let [red, green, blue] = color.map(|value| correct[usize::from(value)]);
                bitmap.set_color(index, Color::rgb(red, green, blue));
            }
        }
        ColorType::Grayscale if depth <= 8 => {
            for index in 0..bitmap.colors() {
                let grey = (index * 255 / (bitmap.colors() - 1)) as u8;
                bitmap.set_color(index, Color::rgb(grey, grey, grey));
            }
        }
        _ => {}
    }

    let is_grey = info.color_type == ColorType::Grayscale;
    let key = transparent.and_then(|key| key.first_chunk::<3>());
    let pitch = bitmap.pitch();
    let rows = bitmap.pixels_mut().chunks_mut(pitch);
    for (row, source) in rows.zip(samples.chunks(frame.line_size)) {
        match (info.color_type, bits) {
            (ColorType::Grayscale | ColorType::Indexed, 1..8) => {
                // Grey levels of 8 bits use the whole range.
                let factor = if is_grey && depth == 8 {
                    255 / ((1 << bits) - 1)
                } else {
                    1
                };
                for x in 0..width {
                    let shift = 8 - bits - x * bits % 8;
                    let mut sample = source[x * bits / 8] >> shift & ((1 << bits) - 1);
                    sample *= factor;
                    if is_grey && depth == 8 {
                        sample = correct[usize::from(sample)];
                    } else if is_grey && depth == 4 {
                        sample = correct[usize::from(sample * 17)] >> 4;
                    }
                    row[x * depth / 8] |= sample << (8 - depth - x * depth % 8);
                }
            }
            (ColorType::Grayscale, 8) => {
                for (pixel, &sample) in row.iter_mut().zip(source) {
                    *pixel = correct[usize::from(sample)];
                }
            }
            (ColorType::Grayscale, _) => {
                for (pixel, sample) in row.chunks_mut(2).zip(source.as_chunks().0) {
                    let sample = gamma.correct(u16::from_be_bytes(*sample).into(), 65535.0);
                    pixel.copy_from_slice(&(sample as u16).to_le_bytes());
                }
            }
            (ColorType::Indexed, _) => row[..width].copy_from_slice(&source[..width]),
            (color_type, _) => {
                let samples = source.chunks(color_type.samples());
                for (pixel, sample) in row.chunks_mut(depth / 8).zip(samples) {
                    let (color, alpha) = match *sample {
                        [red, green, blue] => {
                            let alpha = if key == Some(&[red, green, blue]) {
                                0
                            } else {
                                255
                            };
                            ([red, green, blue], alpha)
                        }
                        [red, green, blue, alpha] => ([red, green, blue], alpha),
                        [grey, alpha] => ([grey; 3], alpha),
                        _ => return None,
                    };
                    let [red, green, blue] = color.map(|value| correct[usize::from(value)]);
                    pixel.copy_from_slice(&[blue, green, red, alpha][..depth / 8]);
                }
            }
        }
    }
    Some(bitmap)
}

/// The exponent for all samples, if the file says which gamma it has.
struct Gamma(Option<f64>);

impl Gamma {
    fn new(info: &png::Info<'_>) -> Self {
        Self(Self::exponent(info))
    }

    /// Differences of up to 5 % do not count, and wrong values neither.
    fn exponent(info: &png::Info<'_>) -> Option<f64> {
        let gamma = info.gama_chunk.map(png::ScaledFloat::into_scaled)?;
        if info.srgb.is_some() || !(16..=625_000_000).contains(&gamma) {
            return None;
        }
        let gamma = f64::from(gamma);
        let is_significant = |gamma: f64| !(95_000.0..=105_000.0).contains(&gamma);
        let exponent = (1e15 / gamma / SCREEN_GAMMA + 0.5).floor();
        let product = (gamma * SCREEN_GAMMA / 100_000.0 + 0.5).floor();
        (is_significant(product) && is_significant(exponent)).then_some(exponent * 0.00001)
    }

    fn correct(&self, sample: f64, max: f64) -> f64 {
        self.0.map_or(sample, |exponent| {
            (max * (sample / max).powf(exponent) + 0.5).floor()
        })
    }
}

pub fn encode(bitmap: &Bitmap) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    let (width, height) = (bitmap.width(), bitmap.height());
    let mut encoder = Encoder::new(&mut file, width as u32, height as u32);
    let bytes = match bitmap.depth() {
        8 => {
            let colors = (0..256).map(|index| bitmap.color(index));
            let palette: Vec<u8> = colors
                .flat_map(|color| [color.red, color.green, color.blue])
                .collect();
            encoder.set_color(ColorType::Indexed);
            encoder.set_palette(palette);
            1
        }
        24 => {
            encoder.set_color(ColorType::Rgb);
            3
        }
        32 => {
            encoder.set_color(ColorType::Rgba);
            4
        }
        _ => return None,
    };
    encoder.set_depth(BitDepth::Eight);
    encoder.set_pixel_dims(Some(PixelDimensions {
        xppu: DOTS_PER_METER,
        yppu: DOTS_PER_METER,
        unit: Unit::Meter,
    }));
    let mut writer = encoder.write_header().ok()?;
    let mut samples = Vec::with_capacity(width * height * bytes);
    for row in bitmap.pixels().chunks(bitmap.pitch()) {
        samples.extend_from_slice(&row[..width * bytes]);
    }
    if bytes > 1 {
        for pixel in samples.chunks_mut(bytes) {
            pixel.swap(0, 2);
        }
    }
    writer.write_image_data(&samples).ok()?;
    writer.finish().ok()?;
    Some(file)
}
