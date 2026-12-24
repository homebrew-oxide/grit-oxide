// SPDX-License-Identifier: MIT

//! Runs the program on files.

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use cldib::{Bitmap, Color};
use grit_image::Format;

/// A directory for one test.
struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        // It can be left from the last run.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), content).unwrap();
    }

    /// Writes a tile where every pixel is `pixel`.
    fn write_tile(&self, name: &str, pixel: u8, color: Color) {
        let mut bitmap = Bitmap::new(8, 8, 8).unwrap();
        bitmap.pixels_mut().fill(pixel);
        bitmap.set_color(pixel.into(), color);
        let format = Format::from_path(name).unwrap();
        self.write(name, format.encode(&bitmap).unwrap());
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }

    fn grit(&self, args: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_grit"))
            .args(args.split_whitespace())
            .current_dir(&self.0)
            .output()
            .unwrap()
    }

    fn convert(&self, args: &str) {
        let output = self.grit(args);
        let messages = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args}: {messages}");
        assert_eq!(messages, "", "{args}");
    }
}

#[test]
fn help_without_arguments() {
    let output = Directory::new("help").grit("");
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"---grit v0.9.2 ---\n"));
}

#[test]
fn wrong_arguments() {
    let directory = Directory::new("wrong_arguments");
    directory.write_tile("a.png", 1, Color::rgb(255, 0, 0));
    directory.write("broken.png", b"\x89PNG");
    for (args, messages) in [
        ("-gt", "ERROR: No source files.\n"),
        ("b.png", "ERROR: \"b.png\" not found or can't be read.\n"),
        (
            "broken.png",
            "ERROR: \"broken.png\" not found or can't be read.\n",
        ),
        (
            "a.png -gt -gb",
            "ERROR: Illegal option: -gt and -gb.\nERROR: Bad arguments\n",
        ),
        (
            "a.png -gt -gB7",
            "ERROR:   Bad bpp (7).\nERROR: Conversion failed for a.png :( \n",
        ),
    ] {
        let output = directory.grit(args);
        assert_eq!(output.status.code(), Some(1), "{args}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), messages);
    }
}

#[test]
fn options_from_a_file() {
    let directory = Directory::new("options_from_a_file");
    directory.write_tile("a.png", 1, Color::rgb(255, 0, 0));
    directory.write("a.grit", "# One tile\n-gt -gB4\n-ftb -pn2 # two colors\n");
    directory.convert("a.png -fh!");
    assert_eq!(directory.read("a.img.bin"), [0x11; 32]);
    assert_eq!(directory.read("a.pal.bin"), [0, 0, 0x1F, 0]);
    assert!(!directory.0.join("a.h").exists());
}

#[test]
fn compression_and_archives() {
    let directory = Directory::new("compression_and_archives");
    directory.write_tile("a.bmp", 1, Color::rgb(255, 0, 0));
    directory.convert("a.bmp -gt -gzl -p! -ftb");
    let tiles = directory.read("a.img.bin");
    // Two single bytes, and then copies of what was before.
    let packed = [0x3C, 1, 1, 0xF0, 1, 0xF0, 1, 0xF0, 1, 0x50, 9, 0];
    assert_eq!(tiles[..4], [0x10, 64, 0, 0]);
    assert_eq!(tiles[4..], packed);

    directory.convert("a.bmp -gt -gzl -pn2 -ftg");
    let archive = directory.read("a.gbfs");
    assert_eq!(archive[..16], *b"PinEightGBFS\r\n\x1A\n");
    let position = archive.windows(tiles.len()).position(|part| part == tiles);
    assert!(position.is_some_and(|position| position % 16 == 0));
}

#[test]
fn shared_palette_grows() {
    let directory = Directory::new("shared_palette_grows");
    directory.write_tile("a.png", 1, Color::rgb(255, 0, 0));
    directory.write_tile("b.png", 2, Color::rgb(0, 255, 0));
    for (image, colors) in [
        ("a.png", "0x0000,0x001F"),
        ("b.png", "0x0000,0x001F,0x03E0"),
    ] {
        directory.convert(&format!("{image} -gt -pS -fts -Oall -Sall"));
        let text = String::from_utf8(directory.read("all.s")).unwrap();
        let (_, palette) = text.split_once("allPal:\n\t.hword ").unwrap();
        assert_eq!(palette.lines().next(), Some(colors));
    }
    let text = String::from_utf8(directory.read("b.s")).unwrap();
    assert!(text.contains("\n\t.word 0x02020202,0x02020202"));
}

#[test]
fn shared_tileset_is_an_image() {
    let directory = Directory::new("shared_tileset_is_an_image");
    directory.write_tile("a.png", 1, Color::rgb(255, 0, 0));
    directory.write_tile("b.png", 2, Color::rgb(0, 255, 0));
    for tileset in ["tiles.bmp", "tiles.gif", "tiles.png", "tiles.tga"] {
        directory.convert(&format!("a.png b.png -gt -m -ftb -fx{tileset} -Oall -Sall"));
        assert_eq!(directory.read("a.map.bin"), [1, 0]);
        assert_eq!(directory.read("b.map.bin"), [2, 0]);
        let format = Format::from_path(tileset).unwrap();
        let bitmap = format.decode(&directory.read(tileset)).unwrap();
        assert_eq!((bitmap.width(), bitmap.height()), (8, 24));
        // Nothing is added when the tiles are in the file already.
        directory.convert(&format!("b.png a.png -gt -m -ftb -fx{tileset} -Oall -Sall"));
        assert_eq!(directory.read("a.map.bin"), [1, 0]);
    }
}
