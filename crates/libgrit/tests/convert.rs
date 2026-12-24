// SPDX-License-Identifier: MIT

//! Conversions of small images, from the bitmap to the output files.

use std::{collections::HashMap, fmt, io};

use cldib::{Bitmap, Color, Quantize};
use libgrit::{
    Compression, DataType, Failed, FileType, GfxMode, Host, Job, Level, MapLayout, Mode, Options,
    Reduction, Shared, Texture, run, run_shared,
};

#[derive(Default)]
struct Memory {
    files: HashMap<String, Vec<u8>>,
    errors: String,
}

impl Memory {
    fn text(&self, path: &str) -> &str {
        str::from_utf8(&self.files[path]).unwrap()
    }
}

impl Host for Memory {
    fn log(&mut self, level: Level, message: fmt::Arguments<'_>) {
        if level == Level::Error {
            self.errors += &message.to_string();
        }
    }

    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        self.files.get(path).cloned()
    }

    fn write(&mut self, path: &str, content: &[u8]) -> io::Result<()> {
        if path.starts_with("missing/") {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.files.insert(path.to_owned(), content.to_vec());
        Ok(())
    }

    fn time_stamp(&self) -> String {
        "2009-12-31, 23:59:59".to_owned()
    }

    fn quantize(&self) -> Quantize {
        |pixels, _| (vec![0; pixels.len()], vec![[0; 3]])
    }

    fn lz77(&mut self, _: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn gbfs(&mut self, base: &str, files: &[(&str, &[u8])], old: &[u8]) -> Result<Vec<u8>, String> {
        let mut archive = old.to_vec();
        for (affix, data) in files {
            archive.extend(format!("{base}{affix}:{};", data.len()).bytes());
        }
        Ok(archive)
    }
}

/// The first four colors are black, red, green and blue.
fn bitmap(width: usize, height: usize, pixel: impl Fn(usize, usize) -> u8) -> Bitmap {
    let mut bitmap = Bitmap::new(width, height, 8).unwrap();
    let pitch = bitmap.pitch();
    for (y, row) in bitmap.pixels_mut().chunks_mut(pitch).enumerate() {
        for (x, target) in row[..width].iter_mut().enumerate() {
            *target = pixel(x, y);
        }
    }
    for index in 0..256 {
        let grey = index as u8 & 0xF8;
        bitmap.set_color(index, Color::rgb(grey, grey, grey));
    }
    bitmap.set_color(0, Color::rgb(0, 0, 0));
    bitmap.set_color(1, Color::rgb(255, 0, 0));
    bitmap.set_color(2, Color::rgb(0, 255, 0));
    bitmap.set_color(3, Color::rgb(0, 0, 255));
    bitmap
}

/// Every tile has pixels of its own number.
fn numbered_tiles(width: usize, height: usize) -> Bitmap {
    bitmap(width, height, |x, y| (y / 8 * width / 8 + x / 8) as u8)
}

fn job(source: Bitmap, change: impl FnOnce(&mut Options)) -> Job {
    let mut options = Options::for_bitmap(&source);
    options.file_type = FileType::Binary;
    options.header = false;
    options.palette_end = 4;
    options.palette_end_set = true;
    change(&mut options);
    Job {
        source_path: "gfx/ball.png".to_owned(),
        source,
        target_path: String::new(),
        symbol: String::new(),
        options,
    }
}

fn convert(source: Bitmap, change: impl FnOnce(&mut Options)) -> Memory {
    let mut host = Memory::default();
    run(&mut job(source, change), &mut Shared::default(), &mut host).unwrap();
    host
}

fn halfwords(file: &[u8]) -> Vec<u16> {
    let (pairs, _) = file.as_chunks();
    pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect()
}

fn with_map(options: &mut Options) {
    options.map.mode = Mode::Export;
}

#[test]
fn tiles_of_four_bits() {
    let source = bitmap(16, 8, |x, y| if y == 0 { x as u8 } else { 0 });
    let host = convert(source, |options| options.gfx_depth = 4);
    let tiles = &host.files["ball.img.bin"];
    assert_eq!(tiles.len(), 64);
    assert_eq!(tiles[..4], [0x10, 0x32, 0x54, 0x76]);
    assert_eq!(tiles[32..36], [0x98, 0xBA, 0xDC, 0xFE]);
    let palette = halfwords(&host.files["ball.pal.bin"]);
    assert_eq!(palette, [0, 0x001F, 0x03E0, 0x7C00]);
}

#[test]
fn bitmaps_keep_their_rows() {
    let source = bitmap(16, 2, |x, y| (y * 16 + x) as u8);
    let host = convert(source, |options| options.gfx_mode = GfxMode::Bitmap);
    assert!(host.files["ball.img.bin"].iter().copied().eq(0..32));
}

#[test]
fn offset_leaves_zero_alone() {
    let source = || bitmap(8, 8, |x, _| x as u8 % 2);
    let host = convert(source(), |options| options.gfx_offset = 16);
    assert_eq!(host.files["ball.img.bin"][..4], [0, 17, 0, 17]);
    let host = convert(source(), |options| {
        options.gfx_offset = 16;
        options.gfx_offset_on_zero = true;
    });
    assert_eq!(host.files["ball.img.bin"][..4], [16, 17, 16, 17]);
}

#[test]
fn transparent_color_moves_to_the_front() {
    let host = convert(bitmap(8, 8, |x, _| x as u8 % 4), |options| {
        options.transparent_color = Some(Color::rgb(0, 0, 255));
    });
    assert_eq!(host.files["ball.img.bin"][..4], [3, 1, 2, 0]);
    let palette = halfwords(&host.files["ball.pal.bin"]);
    assert_eq!(palette, [0x7C00, 0x001F, 0x03E0, 0]);
}

#[test]
fn true_color_has_alpha_where_it_is_not_transparent() {
    let host = convert(bitmap(4, 1, |x, _| x as u8), |options| {
        options.gfx_mode = GfxMode::Bitmap;
        options.gfx_depth = 16;
        options.transparent_color = Some(Color::rgb(0, 0, 0));
    });
    let pixels = halfwords(&host.files["ball.img.bin"]);
    assert_eq!(pixels, [0, 0x801F, 0x83E0, 0xFC00]);
    assert!(!host.files.contains_key("ball.pal.bin"));
}

#[test]
fn texture_alpha_is_from_the_area() {
    let mut source = Bitmap::new(16, 8, 32).unwrap();
    for (index, pixel) in source.pixels_mut().chunks_mut(4).enumerate() {
        pixel[3] = if index % 16 < 8 { 0 } else { 255 };
    }
    let host = convert(source, |options| {
        options.gfx_mode = GfxMode::Bitmap;
        options.textures = true;
        options.texture = Some(Texture::A3i5);
        options.area.left = 8;
    });
    assert_eq!(host.files["ball.img.bin"], [0xE0; 64]);
}

#[test]
fn map_finds_mirrored_tiles() {
    // An empty tile, a slope, and its three mirrored forms.
    let slope = |x: usize, y: usize| u8::from(x > y);
    let source = bitmap(40, 8, |x, y| match x / 8 {
        0 => 0,
        1 => slope(x % 8, y),
        2 => slope(7 - x % 8, y),
        3 => slope(x % 8, 7 - y),
        _ => slope(7 - x % 8, 7 - y),
    });
    let host = convert(source.clone(), with_map);
    let map = halfwords(&host.files["ball.map.bin"]);
    assert_eq!(map, [0, 1, 0x401, 0x801, 0xC01]);
    assert_eq!(host.files["ball.img.bin"].len(), 2 * 64);

    let host = convert(source, |options| {
        with_map(options);
        options.reduction = Reduction::default();
    });
    let map = halfwords(&host.files["ball.map.bin"]);
    assert_eq!(map, [1, 2, 3, 4, 5]);
}

#[test]
fn map_finds_tiles_in_other_palettes() {
    let source = bitmap(24, 8, |x, y| (x / 8 * 16) as u8 + (x + y) as u8 % 2 + 1);
    let host = convert(source, |options| {
        with_map(options);
        options.gfx_depth = 4;
        options.reduction.palettes = true;
    });
    let map = halfwords(&host.files["ball.map.bin"]);
    assert_eq!(map, [1, 0x1001, 0x2001]);
}

#[test]
fn screen_blocks_follow_each_other() {
    let source = bitmap(512, 256, |x, y| (x / 8 + 1) as u8 * u8::from(y == 0));
    let host = convert(source, |options| {
        with_map(options);
        options.layout = MapLayout::ScreenBlocks;
    });
    let map = halfwords(&host.files["ball.map.bin"]);
    assert_eq!(map.len(), 2048);
    assert!(map[..32].iter().copied().eq(1..33));
    assert!(map[1024..1056].iter().copied().eq(33..65));
}

#[test]
fn metatiles_have_a_map_of_their_own() {
    let source = bitmap(48, 16, |x, y| {
        if (16..32).contains(&x) {
            0
        } else {
            (y / 8 * 2 + x / 8 % 2 + 1) as u8
        }
    });
    let host = convert(source, |options| {
        with_map(options);
        (options.meta_width, options.meta_height) = (2, 2);
    });
    assert_eq!(halfwords(&host.files["ball.meta.bin"]), [1, 0, 1]);
    let meta_tiles = halfwords(&host.files["ball.map.bin"]);
    assert_eq!(meta_tiles, [0, 0, 0, 0, 1, 2, 3, 4]);
}

#[test]
fn assembler_file() {
    let host = convert(bitmap(8, 8, |x, _| x as u8), |options| {
        options.file_type = FileType::Asm;
        options.gfx_depth = 1;
    });
    let expected = "
@{{BLOCK(ball)

@=======================================================================
@
@\tball, 8x8@1, 
@\t+ palette 4 entries, not compressed
@\t+ 1 tiles not compressed
@\tTotal size: 8 + 8 = 16
@
@\tTime-stamp: 2009-12-31, 23:59:59
@\tExported by Cearn's GBA Image Transmogrifier, v0.9.2
@\t( http://www.coranac.com/projects/#grit )
@
@=======================================================================

\t.section .rodata
\t.align\t2
\t.global ballTiles\t\t@ 8 unsigned chars
\t.hidden ballTiles
ballTiles:
\t.word 0xAAAAAAAA,0xAAAAAAAA

\t.section .rodata
\t.align\t2
\t.global ballPal\t\t@ 8 unsigned chars
\t.hidden ballPal
ballPal:
\t.hword 0x0000,0x001F,0x03E0,0x7C00

@}}BLOCK(ball)
";
    assert_eq!(host.text("ball.s"), expected);
}

#[test]
fn c_file_and_header() {
    let host = convert(bitmap(8, 8, |_, _| 0), |options| {
        options.file_type = FileType::C;
        options.header = true;
        options.gfx_depth = 1;
        options.palette.data_type = DataType::U8;
        options.palette_end = 3;
    });
    let (_, arrays) = host.text("ball.c").split_once("==\n\n").unwrap();
    let expected = "\
const unsigned int ballTiles[2] __attribute__((aligned(4))) __attribute__((visibility(\"hidden\")))=
{
\t0x00000000,0x00000000,
};

const unsigned char ballPal[8] __attribute__((aligned(4))) __attribute__((visibility(\"hidden\")))=
{
\t0x00,0x00,0x1F,0x00,0xE0,0x03,
};

//}}BLOCK(ball)
";
    assert_eq!(arrays, expected);
    let (_, declarations) = host.text("ball.h").split_once("==\n\n").unwrap();
    let expected = "\
#ifndef GRIT_BALL_H
#define GRIT_BALL_H

#define ballTilesLen 8
extern const unsigned int ballTiles[2];

#define ballPalLen 6
extern const unsigned char ballPal[8];

#endif // GRIT_BALL_H

//}}BLOCK(ball)
";
    assert_eq!(declarations, expected);
}

#[test]
fn riff_file() {
    let host = convert(bitmap(8, 8, |_, _| 1), |options| {
        options.file_type = FileType::Grf;
        options.gfx_depth = 1;
        options.palette_end = 1;
    });
    let expected = [
        b"RIFF".as_slice(),
        &[56, 0, 0, 0],
        b"GRF HDR ",
        &[16, 0, 0, 0],
        &[1, 0, 0, 16, 8, 8, 0, 0, 8, 0, 0, 0, 8, 0, 0, 0],
        b"GFX ",
        &[8, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255],
        b"PAL ",
        &[4, 0, 0, 0, 0, 0, 0, 0],
    ];
    assert_eq!(host.files["ball.grf"], expected.concat());
}

#[test]
fn append_replaces_only_its_own_block() {
    let mut host = Memory::default();
    let mut append = |symbol: &str, pixel| {
        let mut job = job(bitmap(8, 8, |_, _| pixel), |options| {
            options.file_type = FileType::Asm;
            options.append = true;
        });
        job.target_path = "all.s".to_owned();
        job.symbol = symbol.to_owned();
        run(&mut job, &mut Shared::default(), &mut host).unwrap();
        host.text("all.s").to_owned()
    };
    let first = append("a", 1);
    let both = append("b", 2);
    assert_eq!(
        both.strip_prefix(&first)
            .unwrap()
            .matches("BLOCK(b)")
            .count(),
        2
    );
    let changed = append("a", 3);
    assert_eq!(changed, both.replace("0x01010101", "0x03030303"));
    assert_eq!(append("a", 1), both);
}

#[test]
fn archive_gets_all_parts() {
    let host = convert(bitmap(8, 8, |_, _| 1), |options| {
        with_map(options);
        options.file_type = FileType::Gbfs;
    });
    assert_eq!(host.text("ball.gbfs"), "ballTiles:128;ballMap:2;ballPal:8;");
}

#[test]
fn images_share_a_tileset() {
    let mut host = Memory::default();
    let mut shared = Shared {
        tileset: Some(numbered_tiles(8, 8)),
        target_path: "shared".to_owned(),
        ..Shared::default()
    };
    let share = |options: &mut Options| {
        with_map(options);
        options.gfx_shared = true;
        options.gfx.mode = Mode::Process;
    };
    for name in ["a", "b"] {
        let mut job = job(numbered_tiles(24, if name == "a" { 8 } else { 16 }), share);
        job.source_path = format!("{name}.png");
        run(&mut job, &mut shared, &mut host).unwrap();
    }
    assert_eq!(halfwords(&host.files["a.map.bin"]), [0, 1, 2]);
    assert_eq!(halfwords(&host.files["b.map.bin"]), [0, 1, 2, 3, 4, 5]);

    let tileset = shared.tileset.as_ref().unwrap();
    let mut options = Options::for_bitmap(tileset);
    options.file_type = FileType::Binary;
    options.palette.mode = Mode::Exclude;
    run_shared(options, "a.png".to_owned(), &shared, &mut host).unwrap();
    let tiles = &host.files["shared.img.bin"];
    assert!(tiles.iter().copied().step_by(64).eq(0..6));
}

#[test]
fn shared_palette_survives_its_file() {
    let palette_options = |data_type, compression| {
        let mut options = Options::default();
        options.gfx.mode = Mode::Exclude;
        options.palette.data_type = data_type;
        options.palette.compression = compression;
        options
    };
    for data_type in [DataType::U8, DataType::U16, DataType::U32] {
        for compression in [Compression::Off, Compression::Rle, Compression::Huffman] {
            let mut host = Memory::default();
            let mut shared = Shared {
                target_path: "all".to_owned(),
                symbol: "all".to_owned(),
                ..Shared::default()
            };
            let mut first = bitmap(8, 8, |x, _| x as u8 % 3);
            assert_eq!(shared.merge_palette(&mut first), 3);
            let options = palette_options(data_type, compression);
            run_shared(options, "a.png".to_owned(), &shared, &mut host).unwrap();

            shared.palette = None;
            shared.load_palette(&host.files["all.s"].clone(), &mut host);
            let mut second = bitmap(8, 8, |x, _| 3 - x as u8 % 4);
            assert_eq!(shared.merge_palette(&mut second), 4);
            assert_eq!(second.pixels()[..4], [3, 2, 1, 0]);
            assert_eq!(second.color(3), Color::rgb(0, 0, 255));
        }
    }
}

#[test]
fn errors_have_a_message() {
    type Change = fn(&mut Job);
    let cases: [(Change, &str); 4] = [
        (|job| job.options.gfx_depth = 7, "  Bad bpp (7).\n"),
        (
            |job| {
                job.options.textures = true;
                job.options.texture = Some(Texture::Blocks4x4);
            },
            " 4x4 is not supported yet. how did you know to try it?\n",
        ),
        (
            |job| {
                job.source_path.clear();
                job.target_path.clear();
            },
            "  No input or output paths. Validation failed.\n",
        ),
        (
            |job| job.target_path = "missing/ball".to_owned(),
            "  Can't write \"missing/ball.img.bin\": entity not found\n",
        ),
    ];
    for (change, message) in cases {
        let mut job = job(numbered_tiles(8, 8), |_| {});
        change(&mut job);
        let mut host = Memory::default();
        let result = run(&mut job, &mut Shared::default(), &mut host);
        assert_eq!(result, Err(Failed));
        assert_eq!(host.errors, message);
        assert!(host.files.is_empty());
    }
}
