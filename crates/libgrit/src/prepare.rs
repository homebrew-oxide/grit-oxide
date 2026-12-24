// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! From bitmaps to the data of the consoles.

use cldib::{
    Bitmap, Color, MapFlags, MapFormat, Tilemap, pack_bits, row_bytes, swap_red_blue, unpack_bits,
};

use crate::{
    Compression, Failed, GfxMode, Host, Job, MapLayout, Mode, Options, Result, Shared, Texture,
    compress, error, status, warning,
};

/// The alpha bit of 16 bit colors.
const NDS_ALPHA: u16 = 0x8000;
/// A color of the palette counts as the transparent one up to this distance.
const MAX_COLOR_DISTANCE: u32 = 576;

/// The converted parts of an image. Parts that were not converted are `None`.
#[derive(Debug)]
pub struct Data {
    /// The bitmap or tileset with 8 or 16 bits per pixel.
    pub work: Bitmap,
    pub gfx: Option<Vec<u8>>,
    /// The map, or the metatiles if there is a metamap.
    pub map: Option<Vec<u8>>,
    pub meta: Option<Vec<u8>>,
    pub palette: Option<Vec<u8>>,
}

#[doc(alias = "grit_prep")]
pub fn prepare(job: &mut Job, shared: &mut Shared, host: &mut dyn Host) -> Result<Data> {
    status!(host, "Preparing data.\n");
    let Some(work) = work_bitmap(job, shared, host) else {
        error!(host, "  No work DIB D: .\n");
        return Err(Failed);
    };
    let options = &job.options;
    let mut alpha = texture_alpha(options, &job.source);
    let mut data = Data {
        work,
        gfx: None,
        map: None,
        meta: None,
        palette: None,
    };

    if options.is_mapped() {
        prepare_map(options, &mut data, shared, host)?;
    } else if options.is_tiled() {
        data.work = tile(options, &data.work, Some(host))?;
        if let Some(alpha) = &mut alpha {
            *alpha = tile(options, alpha, None)?;
        }
    }
    if options.gfx.mode != Mode::Exclude {
        data.gfx = Some(prepare_gfx(options, &data.work, alpha.as_ref(), host)?);
    }
    if options.palette.mode != Mode::Exclude {
        let count = (options.palette_end - options.palette_start).max(0) as usize;
        let start = options.palette_start as usize;
        let colors = (0..count.min(data.work.colors())).map(|index| data.work.color(start + index));
        data.palette = Some(prepare_palette(options, colors, host));
    }
    status!(host, "Data preparation complete.\n");
    Ok(data)
}

/// Cuts out the area and converts it to 8 or 16 bits per pixel.
#[doc(alias = "grit_prep_work_dib")]
fn work_bitmap(job: &mut Job, shared: &mut Shared, host: &mut dyn Host) -> Option<Bitmap> {
    status!(host, "Work-DIB creation.\n");
    let options = &mut job.options;
    let area = options.area;
    let source = &job.source;
    let Some(bitmap) = source.crop(area.left, area.top, area.right, area.bottom) else {
        error!(host, "  Work-DIB creation failed.\n");
        return None;
    };

    let bitmap = if options.gfx_depth == 16 && !options.is_tiled() {
        true_color_bitmap(options, bitmap, host)?
    } else if bitmap.depth() != 8 {
        warning!(
            host,
            "  converting from {} bpp to {} bpp.\n",
            bitmap.depth(),
            options.gfx_depth
        );
        let converted = bitmap.to_8bpp(host.quantize());
        if converted.is_none() {
            error!(host, "  Bpp conversion failed.\n");
        }
        converted?
    } else {
        bitmap
    };
    let bitmap = if bitmap.depth() == 8 {
        prepare_colors(options, bitmap, shared, host)
    } else {
        bitmap
    };
    status!(
        host,
        "Work-DIB creation complete: {}x{}@{}.\n",
        bitmap.width(),
        bitmap.height(),
        bitmap.depth()
    );
    Some(bitmap)
}

fn true_color_bitmap(
    options: &mut Options,
    mut bitmap: Bitmap,
    host: &mut dyn Host,
) -> Option<Bitmap> {
    if bitmap.depth() != 16 {
        warning!(
            host,
            "  converting from {} bpp to {} bpp.\n",
            bitmap.depth(),
            options.gfx_depth
        );
        if let Some(index) = options.transparent_index
            && bitmap.depth() <= 8
            && options.transparent_color.is_none()
        {
            let color = bitmap.color(index as usize);
            warning!(
                host,
                "  pal->true-color conversion with transp pal-id option.\n    \
                 using color {:02X}{:02X}{:02X}",
                color.red,
                color.green,
                color.blue
            );
            options.transparent_color = Some(color);
        }
        let Some(converted) = bitmap.to_16bpp() else {
            error!(host, "prep: Bpp conversion failed.\n");
            return None;
        };
        bitmap = converted;
    }

    // The padding of the rows is in the output as well.
    let mut change = |convert: &dyn Fn(u16) -> u16| {
        for pixel in bitmap.pixels_mut().as_chunks_mut().0 {
            *pixel = convert(swap_red_blue(u16::from_le_bytes(*pixel))).to_le_bytes();
        }
    };
    if let Some(color) = options.transparent_color {
        let transparent = color.to_bgr15();
        status!(
            host,
            "  converting to: 16bpp BGR, alpha=1, except for 0x{transparent:04X}.\n"
        );
        change(&|pixel| {
            if pixel == transparent {
                pixel
            } else {
                pixel | NDS_ALPHA
            }
        });
    } else if options.gfx_mode == GfxMode::AlphaBitmap {
        status!(host, "converting to: 16bpp BGR, alpha=1.\n");
        change(&|pixel| pixel | NDS_ALPHA);
    } else {
        status!(host, "converting to: 16bpp, BGR.\n");
        change(&|pixel| pixel);
    }
    Some(bitmap)
}

/// Moves the transparent color to the start of the palette and merges the
/// palette with the shared one.
fn prepare_colors(
    options: &mut Options,
    mut bitmap: Bitmap,
    shared: &mut Shared,
    host: &mut dyn Host,
) -> Bitmap {
    if let Some(color) = options.transparent_color
        && options.transparent_index.is_none()
    {
        warning!(
            host,
            "  tru/pal -> pal conversion with transp color option.\n    \
             looking for color {:02X}{:02X}{:02X} in palette.\n",
            color.red,
            color.green,
            color.blue
        );
        let distances = (0..256).map(|index| (color.distance(bitmap.color(index)), index as u32));
        options.transparent_index = distances
            .min()
            .filter(|&(distance, _)| distance < MAX_COLOR_DISTANCE)
            .map(|(_, index)| index);
    }

    if let Some(index) = options.transparent_index {
        status!(host, "  Palette transparency: pal[{}].\n", index as i32);
        for pixel in bitmap.pixels_mut() {
            if *pixel == 0 {
                *pixel = index as u8;
            } else if u32::from(*pixel) == index {
                *pixel = 0;
            }
        }
        let index = index as usize;
        let (first, other) = (bitmap.color(0), bitmap.color(index));
        bitmap.set_color(0, other);
        bitmap.set_color(index, first);
    }

    if options.palette_shared {
        status!(host, "  Palette merging\n");
        if shared.merge_palette(&mut bitmap) > 256 {
            warning!(host, "    New palette exceeds 256. Truncating.\n");
        }
    }
    bitmap
}

/// The alpha values that go into the free bits of the pixels of a texture. They
/// are opaque if the image has none.
fn texture_alpha(options: &Options, source: &Bitmap) -> Option<Bitmap> {
    let mask = match options.texture? {
        Texture::A5i3 => 0xF8,
        Texture::A3i5 => 0xE0,
        Texture::Blocks4x4 => return None,
    };
    let area = options.area;
    let source = source.crop(area.left, area.top, area.right, area.bottom)?;
    let mut alpha = Bitmap::new(source.width(), source.height(), 8)?;
    if source.depth() != 32 {
        alpha.pixels_mut().fill(mask);
        return Some(alpha);
    }
    let pitch = alpha.pitch();
    let rows = source.pixels().chunks(source.pitch());
    for (row, source) in alpha.pixels_mut().chunks_mut(pitch).zip(rows) {
        for (alpha, pixel) in row.iter_mut().zip(source.chunks(4)) {
            *alpha = pixel[3] & mask;
        }
    }
    Some(alpha)
}

/// Puts metatiles and then tiles below each other.
#[doc(alias = "grit_prep_tiles")]
fn tile(options: &Options, bitmap: &Bitmap, mut host: Option<&mut dyn Host>) -> Result<Bitmap> {
    let mut log = |level, message: std::fmt::Arguments<'_>| {
        if let Some(host) = &mut host {
            host.log(level, message);
        }
    };
    log(crate::Level::Status, format_args!("Tile preparation.\n"));
    let (tile_width, mut tile_height) = (
        usize::from(options.tile_width),
        usize::from(options.tile_height),
    );
    let (frame_width, mut frame_height) = options.metatile_size();
    let is_metatiled = options.is_metatiled();
    if options.columns {
        // Every step keeps the order of the one before inside of its tiles.
        let mut last_height = bitmap.height();
        if is_metatiled {
            std::mem::swap(&mut frame_height, &mut last_height);
        }
        tile_height = last_height;
    }

    let mut steps = Vec::new();
    if is_metatiled {
        steps.push((frame_width, frame_height, "  meta-tiling failed.\n"));
    }
    if tile_width * usize::from(options.tile_height) > 1 {
        steps.push((tile_width, tile_height, "  tiling failed.\n"));
    }
    let mut tiled = bitmap.clone();
    for (width, height, message) in steps {
        log(
            crate::Level::Status,
            format_args!("  tiling to {width}x{height} tiles.\n"),
        );
        let Some(next) = tiled.retile(width, height) else {
            log(crate::Level::Error, format_args!("{message}"));
            return Err(Failed);
        };
        tiled = next;
    }
    log(
        crate::Level::Status,
        format_args!("Tile preparation complete.\n"),
    );
    Ok(tiled)
}

/// Splits the bitmap into a map and a tileset, or a metamap, metatiles and a
/// tileset.
#[doc(alias = "grit_prep_map")]
fn prepare_map(
    options: &Options,
    data: &mut Data,
    shared: &mut Shared,
    host: &mut dyn Host,
) -> Result {
    let mut work = data.work.clone();
    if options.layout == MapLayout::ScreenBlocks {
        status!(host, "  tiling to Screenblock size (256x256p).\n");
        let tiled = if options.columns {
            work.retile(256, work.height())
                .and_then(|tiled| tiled.retile(work.width(), work.height()))
        } else {
            work.retile(256, 256)
        };
        let Some(tiled) = tiled else {
            error!(host, "  SBB tiling failed.\n");
            return Err(Failed);
        };
        work = tiled;
    }

    let tile_width = usize::from(options.tile_width);
    let tile_height = usize::from(options.tile_height);
    let external = shared.tileset.as_ref().filter(|_| options.gfx_shared);
    let external_width = external.map_or(0, Bitmap::width);
    let create = |bitmap: &Bitmap, (width, height), flags| {
        let tileset = external.filter(|tileset| tileset.width() == width);
        Tilemap::new(bitmap, width, height, flags, tileset).ok_or(Failed)
    };

    let mut meta_tiles = None;
    let mut meta_count = 0;
    if options.is_metatiled() {
        let reduce_palettes = options.reduction.meta_palettes;
        status!(
            host,
            "  Performing metatile reduction: tiles{}\n",
            if reduce_palettes { ", palette" } else { "" }
        );
        let (width, height) = options.metatile_size();
        if external_width == width {
            status!(host, "  Using external metatileset.\n");
        }
        let flags = MapFlags {
            tiles: true,
            flips: false,
            palettes: reduce_palettes,
            columns: options.columns,
        };
        let map = create(&work, (width, height), flags)
            .inspect_err(|_| error!(host, "  meta-tiling failed.\n"))?;
        meta_count = map.tile_count();
        let format = MapFormat::REGULAR;
        let limit = 1_usize << format.tile.length;
        if meta_count >= limit {
            warning!(
                host,
                "  Number of metatiles ({meta_count}) exceeds field limit ({limit}).\n"
            );
        }
        data.meta = Some(map.pack(&format));
        work = if options.columns {
            let row = map.tiles.retile(meta_count * width, height);
            row.ok_or(Failed)
                .inspect_err(|_| error!(host, "  meta-tiling failed.\n"))?
        } else {
            map.tiles.clone()
        };
        meta_tiles = Some(map.tiles);
    }

    let reduction = options.reduction;
    status!(
        host,
        "  Performing tile reduction: {}{}{}\n",
        if reduction.tiles {
            "unique tiles; "
        } else {
            ""
        },
        if reduction.flips { "flip; " } else { "" },
        if reduction.palettes { "palswap; " } else { "" }
    );
    if external_width == tile_width {
        status!(host, "  Using external tileset.\n");
    }
    let flags = MapFlags {
        tiles: reduction.tiles,
        flips: reduction.flips,
        palettes: reduction.palettes,
        columns: options.columns,
    };
    let map = create(&work, (tile_width, tile_height), flags)
        .inspect_err(|_| error!(host, "  tiling failed.\n"))?;

    // grit compares the number of metatiles with the limit here.
    let format = options.map_format;
    let limit = 1_i32.wrapping_shl(u32::from(format.tile.length));
    if meta_count as i64 >= i64::from(limit) {
        warning!(
            host,
            "  Number of tiles ({meta_count}) exceeds field limit ({limit}).\n"
        );
    }
    data.map = Some(compress(map.pack(&format), options.map.compression, host));

    if options.gfx_shared {
        shared.tileset = Some(match meta_tiles {
            Some(tiles) if external_width != tile_width => tiles,
            _ => map.tiles.clone(),
        });
    }
    data.work = map.tiles;
    status!(host, "Map preparation complete.\n");
    Ok(())
}

/// Converts pixels to their final number of bits.
#[doc(alias = "grit_prep_gfx")]
pub fn prepare_gfx(
    options: &Options,
    work: &Bitmap,
    alpha: Option<&Bitmap>,
    host: &mut dyn Host,
) -> Result<Vec<u8>> {
    status!(host, "Graphics preparation.\n");
    if options.textures {
        // The height can be anything, as in grit.
        if !work.width().is_power_of_two() {
            error!(host, "  graphics for texture is not a power of 2.\n");
            return Err(Failed);
        }
        let sizes = 8..=1024;
        if !sizes.contains(&work.width()) || !sizes.contains(&work.height()) {
            error!(
                host,
                "  one of texture dimensions violates 8 <= n <= 1024\n"
            );
            return Err(Failed);
        }
    }

    let depth = usize::from(options.gfx_depth);
    let mut gfx = if work.depth() == 8 && depth != 8 {
        status!(host, "  Bitpacking: 8 -> {depth}.\n");
        let mut offset = options.gfx_offset;
        if options.gfx_offset_on_zero {
            offset |= cldib::OFFSET_ON_ZERO;
        }
        if depth == 16 {
            unpack_bits(work.pixels(), offset)
        } else {
            pack_bits(work.pixels(), depth as u32, offset)
        }
    } else {
        // An external tileset can have more than 16 bits per pixel.
        let size = row_bytes(work.pixels().len() * 8 / work.depth(), depth);
        let offset = options.gfx_offset as u8;
        let bytes = work.pixels().iter().take(size).map(|&byte| {
            if byte != 0 || options.gfx_offset_on_zero {
                byte.wrapping_add(offset)
            } else {
                byte
            }
        });
        bytes.collect()
    };
    for (pixel, alpha) in gfx.iter_mut().zip(alpha.map_or(&[][..], Bitmap::pixels)) {
        *pixel |= alpha;
    }

    let gfx = compress(gfx, options.gfx.compression, host);
    status!(host, "Graphics preparation complete.\n");
    Ok(gfx)
}

#[doc(alias = "grit_prep_pal")]
pub fn prepare_palette(
    options: &Options,
    colors: impl Iterator<Item = Color>,
    host: &mut dyn Host,
) -> Vec<u8> {
    status!(host, "Palette preparation.\n");
    let palette = colors
        .flat_map(|color| color.to_bgr15().to_le_bytes())
        .collect();
    let palette = compress(palette, options.palette.compression, host);
    status!(host, "Palette preparation complete.\n");
    palette
}

/// Compresses data. It stays as it is if that is not possible.
#[doc(alias = "grit_compress")]
fn compress(data: Vec<u8>, compression: Compression, host: &mut dyn Host) -> Vec<u8> {
    if compression == Compression::Off {
        return data;
    }
    status!(host, "Compressing: {:02x}\n", compression as u8);
    let packed = match compression {
        Compression::Lz77 => host.lz77(&data),
        Compression::Huffman => compress::huffman(&data),
        Compression::Rle => compress::rle(&data),
        Compression::Off | Compression::Header => compress::store(&data),
    };
    packed.unwrap_or_else(|| {
        warning!(host, "  Compression failed\n");
        data
    })
}
