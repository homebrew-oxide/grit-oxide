// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Output files.

use std::fmt::Write;

use crate::{
    DataType, Failed, FileType, GRIT_VERSION, GfxMode, Host, Job, MapLayout, Mode, Part, Result,
    Shared, Texture, error, path, prepare::Data, status, warning,
};

/// An array in the output.
struct Item<'a> {
    affix: &'static str,
    part: Part,
    /// `None` if this part was not converted.
    data: Option<&'a [u8]>,
    /// Name of the chunk in a GRF file, and bits per element.
    chunk: (&'static [u8; 4], u8),
}

impl Item<'_> {
    fn bytes(&self) -> &[u8] {
        self.data.unwrap_or_default()
    }
}

/// Graphics, map, metamap and palette.
#[doc(alias = "grit_prep_item")]
fn items<'a>(job: &Job, data: &'a Data) -> [Item<'a>; 4] {
    let options = &job.options;
    let map_depth = match options.layout {
        MapLayout::Affine => 8,
        MapLayout::Flat | MapLayout::ScreenBlocks => 16,
    };
    let (map_affix, map_chunk, meta_mode) = if options.is_metatiled() {
        ("MetaTiles", b"MTIL", options.map.mode)
    } else {
        ("Map", b"MAP ", Mode::Exclude)
    };
    [
        Item {
            affix: if options.is_tiled() {
                "Tiles"
            } else {
                "Bitmap"
            },
            part: options.gfx,
            data: data.gfx.as_deref(),
            chunk: (b"GFX ", options.gfx_depth),
        },
        Item {
            affix: map_affix,
            part: options.map,
            data: data.map.as_deref(),
            chunk: (map_chunk, map_depth),
        },
        Item {
            affix: "MetaMap",
            part: Part {
                mode: meta_mode,
                ..options.map
            },
            data: data.meta.as_deref(),
            chunk: (b"MMAP", 16),
        },
        Item {
            affix: "Pal",
            part: options.palette,
            data: data.palette.as_deref(),
            chunk: (b"PAL ", 16),
        },
    ]
}

fn exported<'a>(job: &Job, data: &'a Data) -> impl Iterator<Item = Item<'a>> {
    items(job, data)
        .into_iter()
        .filter(|item| item.part.mode == Mode::Export)
}

/// Writes all output files.
#[doc(alias = "grit_export")]
pub fn export(job: &Job, data: &Data, shared: &Shared, host: &mut dyn Host) -> Result {
    let symbol = &job.symbol;
    let target = &job.target_path;
    if job.options.header {
        let path = path::with_extension(target, "h");
        let body = header_body(job, data);
        write_block(&path, "//", &body, (job, data, shared), host)?;
    }
    match job.options.file_type {
        FileType::C => {
            status!(host, "Export to C: {symbol} into {target} .\n");
            let body = arrays(job, data, c_array);
            write_block(target, "//", &body, (job, data, shared), host)
        }
        FileType::Asm => {
            status!(host, "Export to GNU asm: {symbol} into {target} .\n");
            let body = arrays(job, data, asm_array);
            write_block(target, "@", &body, (job, data, shared), host)
        }
        FileType::Binary => {
            status!(host, "Export to binary files.\n");
            let base = path::with_extension(target, "");
            let extensions = ["img.bin", "map.bin", "meta.bin", "pal.bin"];
            for (item, extension) in items(job, data).iter().zip(extensions) {
                if item.part.mode == Mode::Export && !item.bytes().is_empty() {
                    let path = path::with_extension(&base, extension);
                    write_file(&path, item.bytes(), host)?;
                }
            }
            Ok(())
        }
        FileType::Gbfs => {
            status!(host, "Export to GBFS: {symbol} into {target} .\n");
            let items: Vec<_> = exported(job, data).collect();
            let files: Vec<_> = items
                .iter()
                .map(|item| (item.affix, item.bytes()))
                .collect();
            let old = if job.options.append {
                host.read(target).unwrap_or_default()
            } else {
                Vec::new()
            };
            match host.gbfs(symbol, &files, &old) {
                Ok(archive) => write_file(target, &archive, host),
                Err(reason) => {
                    error!(host, "  Can't write \"{target}\": {reason}\n");
                    Err(Failed)
                }
            }
        }
        FileType::Grf => {
            status!(host, "Export to GRF: {symbol} into {target} .\n");
            if job.options.append {
                warning!(host, "  No append mode for GRF yet.\n");
            }
            write_file(target, &grf(job, data), host)
        }
    }
}

fn write_file(path: &str, content: &[u8], host: &mut dyn Host) -> Result {
    host.write(path, content).map_err(|reason| {
        error!(host, "  Can't write \"{path}\": {reason}\n");
        Failed
    })
}

/// Writes a block of source code, or replaces it when appending.
fn write_block(
    path: &str,
    comment: &str,
    body: &str,
    (job, data, shared): (&Job, &Data, &Shared),
    host: &mut dyn Host,
) -> Result {
    let preface = preface(job, data, shared, comment, &host.time_stamp());
    let block = Block {
        comment,
        symbol: &job.symbol,
    };
    let content = format!("{}\n\n{preface}{body}{}\n", block.start(), block.end());
    let old = if job.options.append {
        host.read(path).unwrap_or_default()
    } else {
        Vec::new()
    };
    write_file(path, &replace_block(&old, block, &content), host)
}

/// The lines around the output for one symbol.
#[derive(Clone, Copy, Debug)]
pub struct Block<'a> {
    pub comment: &'a str,
    pub symbol: &'a str,
}

impl Block<'_> {
    pub fn start(&self) -> String {
        format!("{}{{{{BLOCK({})", self.comment, self.symbol)
    }

    pub fn end(&self) -> String {
        format!("{}}}}}BLOCK({})", self.comment, self.symbol)
    }
}

/// Puts `content` in the place of a block, or at the end if there is none.
pub fn replace_block(old: &[u8], block: Block<'_>, content: &str) -> Vec<u8> {
    let (start, end) = (block.start(), block.end());
    let mut lines = old.split_inclusive(|&byte| byte == b'\n');
    let mut new = Vec::with_capacity(old.len() + content.len());
    let mut found = false;
    for line in lines.by_ref() {
        if !line.ends_with(b"\n") {
            new.extend_from_slice(line);
            new.push(b'\n');
        } else if line.trim_ascii() == start.as_bytes() {
            found = true;
            break;
        } else {
            new.extend_from_slice(line);
        }
    }
    if !found {
        new.push(b'\n');
    }
    new.extend_from_slice(content.as_bytes());
    lines.find(|line| line.trim_ascii().starts_with(end.as_bytes()));
    for line in lines {
        new.extend_from_slice(line);
    }
    new
}

/// The comment at the start of a block.
#[doc(alias = "grit_preface")]
fn preface(job: &Job, data: &Data, shared: &Shared, comment: &str, time_stamp: &str) -> String {
    let options = &job.options;
    let line = format!("{comment}{}", "=".repeat(72 - comment.len()));
    let mut text = format!("{line}\n{comment}\n");
    let mut write = |arguments: std::fmt::Arguments<'_>| {
        text.write_fmt(arguments)
            .expect("writing to a string can not fail");
    };

    let depth = match options.texture {
        Some(Texture::A5i3) => "a5i3".to_owned(),
        Some(Texture::A3i5) => "a3i5".to_owned(),
        Some(Texture::Blocks4x4) => "4x4".to_owned(),
        None => options.gfx_depth.to_string(),
    };
    let (width, height) = (options.area.width(), options.area.height());
    let symbol = &job.symbol;
    write(format_args!(
        "{comment}\t{symbol}, {width}x{height}@{depth}, \n"
    ));

    if let Some(color) = options.transparent_color {
        write(format_args!(
            "{comment}\tTransparent color : {:02X},{:02X},{:02X}\n",
            color.red, color.green, color.blue
        ));
    } else if options.gfx_mode == GfxMode::AlphaBitmap {
        write(format_args!("{comment}\tAlphabit on.\n"));
    } else if let Some(index) = options.transparent_index {
        write(format_args!(
            "{comment}\tTransparent palette entry: {}.\n",
            index as i32
        ));
    }

    let mut sizes = Vec::new();
    let mut size = |data: &Option<Vec<u8>>| {
        let size = data.as_ref().map_or(0, Vec::len);
        sizes.push(size);
        size
    };
    if options.palette.mode == Mode::Export {
        let entries = size(&data.palette) / 2;
        let compression = options.palette.compression.name();
        write(format_args!(
            "{comment}\t+ palette {entries} entries, {compression} compressed\n"
        ));
    }

    let (meta_width, meta_height) = (options.meta_width, options.meta_height);
    if options.gfx.mode == Mode::Export {
        write(format_args!("{comment}\t+ "));
        if options.is_tiled() {
            let tiles = data.work.width() * data.work.height() / 64;
            write(format_args!("{tiles} tiles "));
            let reduction = options.reduction;
            if options.map.mode != Mode::Exclude && reduction != crate::Reduction::default() {
                let flips = if reduction.flips { "|f" } else { "" };
                let palettes = if reduction.palettes { "|p" } else { "" };
                write(format_args!("(t{flips}{palettes} reduced) "));
            }
            if options.map.mode != Mode::Export && options.is_metatiled() {
                write(format_args!("Metatiled by {meta_width}x{meta_height} "));
            }
        } else {
            write(format_args!("bitmap "));
        }
        let compression = options.gfx.compression.name();
        write(format_args!("{compression} compressed\n"));
        size(&data.gfx);
    }

    if options.map.mode == Mode::Export {
        let layout = match options.layout {
            MapLayout::Flat => "regular map (flat)",
            MapLayout::ScreenBlocks => "regular map (in SBBs)",
            MapLayout::Affine => "affine map",
        };
        let compression = options.map.compression.name();
        write(format_args!(
            "{comment}\t+ {layout}, {compression} compressed, {}x{} \n",
            width / i32::from(meta_width) / 8,
            height / i32::from(meta_height) / 8
        ));
        size(&data.map);
        if options.is_metatiled() {
            write(format_args!(
                "{comment}\tMetatiled by {meta_width}x{meta_height}\n"
            ));
            size(&data.meta);
        }
        if options.gfx_shared {
            let path = shared.tileset_path.as_deref().unwrap_or("(null)");
            write(format_args!("{comment}\tExternal tile file: {path}.\n"));
        }
    }

    if !sizes.is_empty() {
        let sum: usize = sizes.iter().sum();
        let sizes: Vec<_> = sizes.iter().map(usize::to_string).collect();
        write(format_args!(
            "{comment}\tTotal size: {} = {sum}\n",
            sizes.join(" + ")
        ));
    }
    write(format_args!(
        "{comment}\n\
         {comment}\tTime-stamp: {time_stamp}\n\
         {comment}\tExported by Cearn's GBA Image Transmogrifier, v{GRIT_VERSION}\n\
         {comment}\t( http://www.coranac.com/projects/#grit )\n\
         {comment}\n\
         {line}\n\n"
    ));
    text
}

/// The size of the exported data as the header file has it.
#[doc(alias = "grit_xp_size")]
fn riff_size(job: &Job, data: &Data) -> usize {
    // Four bytes more than the file has.
    40 + exported(job, data)
        .map(|item| item.bytes().len().next_multiple_of(4) + 8)
        .sum::<usize>()
}

#[doc(alias = "grit_xp_h")]
fn header_body(job: &Job, data: &Data) -> String {
    let symbol = &job.symbol;
    let guard = format!("GRIT_{}_H", symbol.to_ascii_uppercase());
    let mut text = format!("#ifndef {guard}\n#define {guard}\n\n");
    let mut declare = |affix: &str, size: usize, data_type: DataType| {
        let name = format!("{symbol}{affix}");
        let count = size.next_multiple_of(4) / data_type.size();
        let c_type = c_type(data_type);
        text += &format!(
            "#define {name}Len {size}\nextern const unsigned {c_type} {name}[{count}];\n\n"
        );
    };
    if job.options.riff {
        declare("Grf", riff_size(job, data), job.options.gfx.data_type);
    } else {
        for item in exported(job, data) {
            declare(item.affix, item.bytes().len(), item.part.data_type);
        }
    }
    text + &format!("#endif // {guard}\n\n")
}

type WriteArray = fn(&mut String, &str, &[u8], DataType);

fn arrays(job: &Job, data: &Data, write: WriteArray) -> String {
    let mut text = String::new();
    let symbol = &job.symbol;
    if job.options.riff {
        let name = format!("{symbol}Grf");
        write(&mut text, &name, &grf(job, data), job.options.gfx.data_type);
        return text;
    }
    for item in exported(job, data) {
        if let Some(data) = item.data {
            let name = format!("{symbol}{}", item.affix);
            write(&mut text, &name, data, item.part.data_type);
        }
    }
    text
}

const fn c_type(data_type: DataType) -> &'static str {
    match data_type {
        DataType::U8 => "char",
        DataType::U16 => "short",
        DataType::U32 => "int",
    }
}

#[doc(alias = "xp_array_c")]
fn c_array(text: &mut String, name: &str, data: &[u8], data_type: DataType) {
    if data.is_empty() {
        return;
    }
    let count = data.len().next_multiple_of(4) / data_type.size();
    *text += &format!(
        "const unsigned {} {name}[{count}] __attribute__((aligned(4))) \
         __attribute__((visibility(\"hidden\")))=\n{{",
        c_type(data_type)
    );
    numbers(text, data, data_type, ["\n\t0x", ",0x", ","]);
    *text += "\n};\n\n";
}

#[doc(alias = "xp_array_gas")]
fn asm_array(text: &mut String, name: &str, data: &[u8], data_type: DataType) {
    let size = data.len().next_multiple_of(4);
    *text += &format!(
        "\t.section .rodata\n\t.align\t2\n\t.global {name}\t\t@ {size} unsigned chars\n\
         \t.hidden {name}\n{name}:"
    );
    let start = match data_type {
        DataType::U8 => "\n\t.byte 0x",
        DataType::U16 => "\n\t.hword 0x",
        DataType::U32 => "\n\t.word 0x",
    };
    numbers(text, data, data_type, [start, ",0x", ""]);
    *text += "\n\n";
}

/// Writes little endian numbers in rows of eight, or 16 bytes, with an empty
/// line after eight rows.
#[doc(alias = "xp_data_c")]
#[doc(alias = "xp_data_gas")]
fn numbers(
    text: &mut String,
    data: &[u8],
    data_type: DataType,
    [start, separator, end]: [&str; 3],
) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let size = data_type.size();
    let columns = if size == 1 { 16 } else { 8 };
    text.reserve(data.len() * 6);
    for (row, bytes) in data.chunks(columns * size).enumerate() {
        if row != 0 && row % 8 == 0 {
            text.push('\n');
        }
        *text += start;
        for (column, number) in bytes.chunks(size).enumerate() {
            if column != 0 {
                *text += separator;
            }
            for at in (0..size).rev() {
                let byte = number.get(at).copied().unwrap_or(0);
                text.push(DIGITS[usize::from(byte >> 4)].into());
                text.push(DIGITS[usize::from(byte & 15)].into());
            }
        }
        *text += end;
    }
}

#[doc(alias = "grit_prep_grf")]
fn grf(job: &Job, data: &Data) -> Vec<u8> {
    let options = &job.options;
    let mut header = [0; 16];
    let mut chunks = Vec::new();
    for (item, attribute) in items(job, data).iter().zip(&mut header) {
        if item.part.mode == Mode::Export {
            let (name, depth) = item.chunk;
            *attribute = depth;
            push_chunk(&mut chunks, name, item.bytes());
        }
    }
    (header[4], header[5]) = (options.tile_width, options.tile_height);
    if options.is_metatiled() {
        (header[6], header[7]) = (options.meta_width, options.meta_height);
    }
    header[8..12].copy_from_slice(&options.area.width().to_le_bytes());
    header[12..].copy_from_slice(&options.area.height().to_le_bytes());

    let mut content = b"GRF ".to_vec();
    push_chunk(&mut content, b"HDR ", &header);
    content.append(&mut chunks);
    let mut file = Vec::with_capacity(content.len() + 8);
    push_chunk(&mut file, b"RIFF", &content);
    file
}

#[doc(alias = "chunk_create")]
fn push_chunk(target: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    let size = data.len().next_multiple_of(4);
    target.extend_from_slice(name);
    target.extend((size as u32).to_le_bytes());
    target.extend_from_slice(data);
    target.resize(target.len() + size - data.len(), 0);
}
