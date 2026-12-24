// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! From arguments to options.

use cldib::{Color, Field, MapFormat};
use grit_image::Format;
use libgrit::{
    Compression, DataType, Failed, FileType, GfxMode, Host, Level, MapLayout, Mode, Options,
    Reduction, Result, Shared, Texture, path,
};

use crate::args::{Args, parse_number};

/// What the arguments say about an output.
#[derive(Debug, Default)]
pub struct Settings {
    pub options: Options,
    pub target_path: String,
    pub symbol: String,
}

impl Settings {
    #[doc(alias = "grit_parse")]
    pub fn parse(&mut self, args: &Args, shared: &mut Shared, host: &mut dyn Host) -> Result {
        let options = &mut self.options;
        if let Some(data_type) = data_type("-U", args, host)? {
            options.palette.data_type = data_type;
            options.gfx.data_type = data_type;
            options.map.data_type = data_type;
        }
        if let Some(compression) = compression("-Z", args) {
            options.palette.compression = compression;
            options.gfx.compression = compression;
            options.map.compression = compression;
        }
        parse_palette(options, args, host)?;
        parse_gfx(options, args, host)?;
        parse_map(options, args, host)?;

        let edge = |start: i32, size, end| {
            let size = args.number(size).filter(|&size| size != -1);
            size.map(|size| start.wrapping_add(size))
                .or_else(|| args.number(end).filter(|&end| end != -1))
        };
        let area = &mut options.area;
        area.left = args.number("-al").unwrap_or(0);
        area.right = edge(area.left, "-aw", "-ar").unwrap_or(area.right);
        area.top = args.number("-at").unwrap_or(0);
        area.bottom = edge(area.top, "-ah", "-ab").unwrap_or(area.bottom);

        options.columns = args.has("-tc");
        let size = |key, default| args.number(key).map_or(default, |size| size as u8);
        let default = if args.has("-gb") { 1 } else { 8 };
        options.tile_width = size("-tw", default);
        options.tile_height = size("-th", default);
        options.meta_width = size("-Mw", 1);
        options.meta_height = size("-Mh", 1);
        if args.has("-MRp") {
            options.reduction.meta_palettes = true;
        }
        self.parse_files(args, shared, host);
        Ok(())
    }

    /// Options for the shared data, and where it goes.
    #[doc(alias = "grit_parse_shared")]
    pub fn parse_shared(
        &mut self,
        args: &Args,
        shared: &mut Shared,
        host: &mut dyn Host,
    ) -> Result {
        let options = &mut self.options;
        if let Some(data_type) = data_type("-U", args, host)? {
            options.palette.data_type = data_type;
            options.gfx.data_type = data_type;
        }
        if let Some(compression) = compression("-Z", args) {
            options.palette.compression = compression;
            options.gfx.compression = compression;
        }
        parse_palette(options, args, host)?;
        parse_gfx(options, args, host)?;
        self.parse_files(args, shared, host);

        let (target, symbol) = (args.text("-O", ""), args.text("-S", ""));
        (shared.target_path, shared.symbol) = match (target.is_empty(), symbol.is_empty()) {
            (false, false) => (target.to_owned(), symbol.to_owned()),
            (false, true) => (target.to_owned(), self.symbol.clone()),
            (true, false) if self.target_path.is_empty() => (symbol.to_owned(), symbol.to_owned()),
            (true, false) => (self.target_path.clone(), symbol.to_owned()),
            (true, true) => {
                let symbol = format!("{}Shared", path::title(&self.target_path));
                host.log(
                    Level::Warning,
                    format_args!("No -O or -S in shared run. Using \"{symbol}\".\n"),
                );
                self.options.append = true;
                (self.target_path.clone(), symbol)
            }
        };
        Ok(())
    }

    #[doc(alias = "grit_parse_file")]
    fn parse_files(&mut self, args: &Args, shared: &mut Shared, host: &mut dyn Host) {
        let options = &mut self.options;
        options.header = !args.has("-fh!");
        options.append = args.has("-fa");
        options.file_type = match args.text("-ft", "").bytes().next() {
            Some(b'!') => {
                options.export = false;
                options.file_type
            }
            Some(b'b') => FileType::Binary,
            Some(b'g') => FileType::Gbfs,
            Some(b'c') => FileType::C,
            Some(b'r') => FileType::Grf,
            _ => FileType::Asm,
        };
        if args.has("-ftr") || args.has("-fr") {
            options.riff = true;
            for part in [&mut options.gfx, &mut options.map, &mut options.palette] {
                if part.compression == Compression::Off {
                    part.compression = Compression::Header;
                }
            }
        }

        args.text("-s", "").clone_into(&mut self.symbol);
        let target = args.text("-o", "");
        if !target.is_empty() {
            self.target_path = path::fix_separators(target);
            if !args.has("-ft") {
                let extension = path::extension(&self.target_path).unwrap_or_default();
                let file_type = FileType::ALL
                    .into_iter()
                    .find(|file_type| file_type.extension().eq_ignore_ascii_case(extension));
                options.file_type = file_type.unwrap_or(options.file_type);
            }
            host.log(
                Level::Status,
                format_args!("Output file: '{}'.\n", self.target_path),
            );
        }

        let tileset = args.text("-fx", "");
        if !tileset.is_empty() {
            let mut tileset = path::fix_separators(tileset);
            if !Format::from_path(&tileset).is_some_and(Format::can_write) {
                host.log(
                    Level::Warning,
                    format_args!(
                        "Filetype of {} doesn't allow 8bpp export. Switching to bmp.\n",
                        path::name(&tileset)
                    ),
                );
                tileset = path::with_extension(&tileset, "bmp");
            }
            host.log(Level::Status, format_args!("Ext file: {tileset}.\n"));
            shared.tileset_path = Some(tileset);
            options.gfx_shared = true;
        }
    }
}

/// The type for a size of 8, 16 or 32 bits. Sizes in between are rounded down.
fn data_type(key: &str, args: &Args, host: &mut dyn Host) -> Result<Option<DataType>> {
    match args.number(key).map(|size| (size, size >> 4)) {
        None => Ok(None),
        Some((0, _)) if key == "-U" => Ok(None),
        Some((_, 0)) => Ok(Some(DataType::U8)),
        Some((_, 1)) => Ok(Some(DataType::U16)),
        Some((_, 2)) => Ok(Some(DataType::U32)),
        Some((size, _)) => {
            host.log(
                Level::Error,
                format_args!("  Bad data type ({key}{size}).\n"),
            );
            Err(Failed)
        }
    }
}

#[doc(alias = "grit_parse_cprs")]
fn compression(key: &str, args: &Args) -> Option<Compression> {
    match args.text(key, "").bytes().next()? {
        b'h' => Some(Compression::Huffman),
        b'l' => Some(Compression::Lz77),
        b'r' => Some(Compression::Rle),
        b'!' => Some(Compression::Off),
        b'0' => Some(Compression::Header),
        _ => None,
    }
}

#[doc(alias = "grit_parse_pal")]
fn parse_palette(options: &mut Options, args: &Args, host: &mut dyn Host) -> Result {
    if args.has("-p!") {
        options.palette.mode = Mode::Exclude;
    } else {
        options.palette.mode = Mode::Export;
        options.palette.data_type = data_type("-pu", args, host)?.unwrap_or(DataType::U16);
        if let Some(compression) = compression("-pz", args) {
            options.palette.compression = compression;
        }
        options.palette_start = args.number("-ps").unwrap_or(0);
        if let Some(count) = args.number("-pn").filter(|&count| count >= 0) {
            options.palette_end = options.palette_start.wrapping_add(count);
            options.palette_end_set = true;
        } else if let Some(end) = args.number("-pe").filter(|&end| end >= 0) {
            options.palette_end = end;
        }
    }
    if let Some(index) = args.number("-pT").filter(|&index| index >= 0) {
        options.transparent_index = Some(index as u32);
    }
    if args.has("-pS") {
        options.palette_shared = true;
    }
    Ok(())
}

#[doc(alias = "grit_parse_gfx")]
fn parse_gfx(options: &mut Options, args: &Args, host: &mut dyn Host) -> Result {
    if args.has("-g!") {
        options.gfx.mode = Mode::Exclude;
    } else {
        options.gfx.mode = Mode::Export;
        options.gfx.data_type = data_type("-gu", args, host)?.unwrap_or(DataType::U32);
        if let Some(compression) = compression("-gz", args) {
            options.gfx.compression = compression;
        }
        let on_all = args.number("-gA").filter(|&offset| offset != 0);
        options.gfx_offset_on_zero = on_all.is_some();
        options.gfx_offset = on_all.or_else(|| args.number("-ga")).unwrap_or(0) as u32;
    }

    options.gfx_mode = if args.has("-gb") {
        GfxMode::Bitmap
    } else {
        if !args.has("-gt") {
            host.log(
                Level::Warning,
                format_args!("No main mode specified (-gt/-gb).\n"),
            );
        }
        GfxMode::Tiles
    };
    if args.has("-gx") {
        options.textures = true;
    }

    match args.text("-gB", "").to_ascii_lowercase().as_str() {
        "a3i5" => options.texture = Some(Texture::A3i5),
        "a5i3" => options.texture = Some(Texture::A5i3),
        "4x4" => options.texture = Some(Texture::Blocks4x4),
        _ => {
            if let Some(depth) = args.number("-gB").filter(|&depth| depth != 0) {
                options.gfx_depth = depth as u8;
            }
        }
    }

    if args.has("-gT") {
        let color = args.text("-gT", "FF00FF");
        if color.starts_with('!') {
            options.gfx_mode = GfxMode::AlphaBitmap;
        } else {
            options.transparent_color = Some(parse_color(color));
        }
    }
    if args.has("-gS") {
        options.gfx_shared = true;
    }
    Ok(())
}

/// Up to four digits are a 15 bit color of the console, more are red, green and
/// blue with 8 bits each.
#[doc(alias = "str2rgb")]
fn parse_color(text: &str) -> Color {
    let value = parse_number(text, 16).0 as u32;
    let has_prefix = matches!(text.as_bytes().get(1), Some(b'x' | b'X'));
    let digits = text.len() - if has_prefix { 2 } else { 0 };
    if digits <= 4 {
        let channel = |shift: u32| ((value >> shift & 31) * 255 / 31) as u8;
        Color::rgb(channel(0), channel(5), channel(10))
    } else {
        Color::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }
}

#[doc(alias = "grit_parse_map")]
fn parse_map(options: &mut Options, args: &Args, host: &mut dyn Host) -> Result {
    if !args.has("-m") || args.has("-m!") {
        options.map.mode = Mode::Exclude;
        return Ok(());
    }
    options.map.mode = Mode::Export;
    options.map.data_type = data_type("-mu", args, host)?.unwrap_or(DataType::U16);
    if let Some(compression) = compression("-mz", args) {
        options.map.compression = compression;
    }

    let reduce = |tiles, flips, palettes| Reduction {
        tiles,
        flips,
        palettes,
        meta_palettes: false,
    };
    let reduction = args.text("-mR", "");
    options.reduction = match reduction.bytes().next() {
        None => options.reduction,
        Some(b'!') => Reduction::default(),
        Some(b'4') => reduce(true, true, true),
        Some(b'8') => reduce(true, true, false),
        Some(b'a') => reduce(true, false, false),
        Some(_) => reduce(true, reduction.contains('f'), reduction.contains('p')),
    };
    options.layout = match args.text("-mL", "").bytes().next() {
        Some(b'f') => MapLayout::Flat,
        Some(b's') => MapLayout::ScreenBlocks,
        Some(b'a') => MapLayout::Affine,
        _ => options.layout,
    };

    let mut format = match options.layout {
        MapLayout::Affine => MapFormat::AFFINE,
        MapLayout::Flat | MapLayout::ScreenBlocks => MapFormat::REGULAR,
    };
    let fields = args.text("-mB", "");
    if !fields.is_empty() {
        format = parse_map_format(fields, host);
    }
    format.base = args.number("-ma").unwrap_or(0) as u32;
    if let Some(palette) = args.number("-mp").filter(|&palette| palette >= 0) {
        let old = format.palette.get(format.base);
        if old != 0 {
            host.log(
                Level::Warning,
                format_args!(
                    "Option conflict: '-ma {old:04X}' and '-mp{palette:04X}'\n'. Using -mp.\n"
                ),
            );
        }
        format.palette.set(&mut format.base, palette as u32);
        if options.reduction.palettes {
            host.log(
                Level::Warning,
                format_args!("Option conflict: -mRp and -mp. Disabling palette reduction\n"),
            );
        }
        options.reduction.palettes = false;
    }
    options.map_format = format;
    Ok(())
}

/// Reads something like `16:p4v1h1i10`: the size of an entry, and the fields
/// from the highest bit down.
#[doc(alias = "grit_parse_mapsel_format")]
fn parse_map_format(text: &str, host: &mut dyn Host) -> MapFormat {
    let mut format = MapFormat {
        base: 0,
        depth: 0,
        tile: Field::default(),
        mirror_x: Field::default(),
        mirror_y: Field::default(),
        palette: Field::default(),
    };
    let (size, rest) = parse_number(text, 0);
    let mut rest = rest.strip_prefix(':').unwrap_or(rest);

    // Fields are placed from the highest bit, but the total is known only at
    // the end.
    let mut position = 0_i32;
    while let Some(name) = rest.chars().next() {
        let (length, behind) = parse_number(&rest[name.len_utf8()..], 0);
        rest = behind;
        let length = (length as i32).max(1);
        let field = match name {
            'i' => &mut format.tile,
            'p' => &mut format.palette,
            'h' => &mut format.mirror_x,
            'v' => &mut format.mirror_y,
            '_' => &mut Field::default(),
            _ => {
                host.log(
                    Level::Warning,
                    format_args!("Unknown mapsel option {name}.\n"),
                );
                continue;
            }
        };
        *field = Field::new(position as u8, length as u8);
        position = position.wrapping_add(length);
    }
    for field in [
        &mut format.tile,
        &mut format.palette,
        &mut format.mirror_x,
        &mut format.mirror_y,
    ] {
        field.shift = (position as u8)
            .wrapping_sub(field.length)
            .wrapping_sub(field.shift);
    }

    let mut bits = size as i32;
    if bits < position || bits > 8 {
        bits = position;
    }
    format.depth = if bits < 8 {
        (bits as u32).next_power_of_two() as u8
    } else {
        (bits.wrapping_add(7) / 8).wrapping_mul(8) as u8
    };
    format
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("FF8001"), Color::rgb(255, 128, 1));
        assert_eq!(parse_color("0x7C1F"), Color::rgb(255, 0, 255));
        assert_eq!(parse_color("20"), Color::rgb(0, 8, 0));
        assert_eq!(parse_color("x"), Color::rgb(0, 0, 0));
    }
}
