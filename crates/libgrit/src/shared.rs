// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Tilesets and palettes that several images share.

use cldib::{Bitmap, Color};

use crate::{
    Block, Compression, Host, Job, Mode, Options, Result, compress, export,
    prepare::{Data, prepare_gfx, prepare_palette},
    warning,
};

/// A color of the shared palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedColor {
    pub color: Color,
    /// The color was read from an output file. Only the upper five bits of each
    /// channel are left.
    pub loaded: bool,
}

impl SharedColor {
    fn matches(&self, color: Color) -> bool {
        if self.loaded {
            self.color.to_bgr15() == color.to_bgr15()
        } else {
            self.color == color
        }
    }
}

/// Data for all images of a run.
#[doc(alias = "GritShared")]
#[derive(Clone, Debug, Default)]
pub struct Shared {
    /// The file of the external tileset.
    pub tileset_path: Option<String>,
    /// Tiles or metatiles below each other.
    pub tileset: Option<Bitmap>,
    pub palette: Option<Vec<SharedColor>>,
    pub target_path: String,
    pub symbol: String,
}

impl Shared {
    /// Adds the used colors of a bitmap with 8 bits per pixel to the shared
    /// palette. The bitmap gets the new palette. Returns the number of colors,
    /// which can be more than the 256 that a bitmap has.
    #[doc(alias = "dib_pal_reduce")]
    pub fn merge_palette(&mut self, bitmap: &mut Bitmap) -> usize {
        let new = |color| SharedColor {
            color,
            loaded: false,
        };
        let palette = self
            .palette
            .get_or_insert_with(|| vec![new(bitmap.color(0))]);

        let mut used = [false; 256];
        for row in bitmap.pixels().chunks(bitmap.pitch()) {
            for &pixel in &row[..bitmap.width()] {
                used[usize::from(pixel)] = true;
            }
        }
        let mut indices: [u8; 256] = std::array::from_fn(|index| index as u8);
        for (old, index) in indices.iter_mut().enumerate().filter(|&(old, _)| used[old]) {
            let color = bitmap.color(old);
            let place = palette.iter().position(|entry| entry.matches(color));
            *index = place.unwrap_or(palette.len()) as u8;
            if place.is_none() {
                palette.push(new(color));
            }
        }

        for index in 0..256 {
            let color = palette.get(index).map(|entry| entry.color);
            bitmap.set_color(index, color.unwrap_or_default());
        }
        for pixel in bitmap.pixels_mut() {
            *pixel = indices[usize::from(*pixel)];
        }
        palette.len()
    }

    /// Starts with the palette that an earlier run wrote into an assembler
    /// file. The palette is empty if the file has none.
    #[doc(alias = "im_data_gas")]
    pub fn load_palette(&mut self, file: &[u8], host: &mut dyn Host) {
        let palette = parse_palette(&String::from_utf8_lossy(file), &self.symbol, host);
        let colors = palette.as_deref().unwrap_or_default().as_chunks().0.iter();
        self.palette = Some(
            colors
                .map(|&bytes| {
                    let color = u16::from_le_bytes(bytes);
                    let channel = |shift| (color >> shift << 3) as u8;
                    SharedColor {
                        color: Color::rgb(channel(0), channel(5), channel(10)),
                        loaded: true,
                    }
                })
                .collect(),
        );
    }
}

/// Reads the palette of a symbol from the output of [`run_shared`].
fn parse_palette(file: &str, symbol: &str, host: &mut dyn Host) -> Option<Vec<u8>> {
    let block = Block {
        comment: "@",
        symbol,
    };
    let (start, end) = (block.start(), block.end());
    let mut lines = file
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != start)
        .take_while(|line| !line.starts_with(&end));

    let description = lines.find_map(|line| line.strip_prefix("@\t+ palette "))?;
    let (entries, rest) = description.split_once(' ')?;
    let entries: usize = entries.parse().ok()?;
    let compression = Compression::ALL
        .into_iter()
        .find(|compression| rest.contains(&format!(" {} compressed", compression.name())))?;

    let label = format!("{symbol}Pal:");
    lines.find(|line| *line == label)?;
    let mut data = Vec::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let Some((kind, numbers)) = line.split_once(' ') else {
            break;
        };
        let size = match kind {
            ".byte" => 1,
            ".hword" => 2,
            ".word" => 4,
            _ => break,
        };
        for number in numbers.split(',') {
            let number = number.strip_prefix("0x")?;
            let number = u32::from_str_radix(number, 16).ok()?;
            data.extend_from_slice(&number.to_le_bytes()[..size]);
        }
    }
    if compression == Compression::Off {
        data.truncate(entries * 2);
        return Some(data);
    }
    let unpacked = compress::unpack(&data);
    if unpacked.is_none() {
        warning!(host, "\tThe shared palette is damaged.\n");
    }
    unpacked
}

/// Converts and writes the shared data. The path of an image is needed for the
/// name of the output if `shared` has none.
#[doc(alias = "grs_run")]
pub fn run_shared(
    options: Options,
    source_path: String,
    shared: &Shared,
    host: &mut dyn Host,
) -> Result {
    if shared.tileset.is_none() && shared.palette.is_none() {
        warning!(host, "No shared data to run with!\n");
        return Ok(());
    }
    let tileset = shared.tileset.clone();
    let mut job = Job {
        source_path,
        source: tileset.unwrap_or_else(|| palette_bitmap(shared)),
        target_path: shared.target_path.clone(),
        symbol: shared.symbol.clone(),
        options: Options {
            texture: None,
            textures: false,
            palette_end_set: false,
            ..options
        },
    };

    job.validate(host)?;
    let options = &job.options;
    let mut data = Data {
        work: job.source.clone(),
        gfx: None,
        map: None,
        meta: None,
        palette: None,
    };
    if options.gfx.mode != Mode::Exclude {
        data.gfx = prepare_gfx(options, &data.work, None, host).ok();
    }
    if options.palette.mode != Mode::Exclude {
        let count = options.palette_end - options.palette_start;
        let colors = shared.palette.iter().flatten().map(|entry| entry.color);
        let colors = colors.take(count.max(0) as usize);
        data.palette = Some(prepare_palette(options, colors, host));
    }
    if options.export {
        export::export(&job, &data, shared, host)?;
    }
    Ok(())
}

/// Stands in for the tileset if only the palette is shared.
fn palette_bitmap(shared: &Shared) -> Bitmap {
    let mut bitmap = Bitmap::new(16, 16, 8).expect("the size is valid");
    for index in 0..256 {
        bitmap.set_color(index, Color::default());
    }
    for (index, entry) in shared.palette.iter().flatten().enumerate() {
        bitmap.set_color(index, entry.color);
    }
    bitmap
}
