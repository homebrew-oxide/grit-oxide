# grit-oxide

[![Sponsor](https://img.shields.io/badge/Sponsor-DevYukine-EA4AAA?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/DevYukine)

grit-oxide converts images to tiles, maps, bitmaps and palettes for the Nintendo DS and Game Boy Advance, a Rust rewrite of [grit](https://github.com/devkitPro/grit) and not a binding to it.

[Features](#supported-features) · [Install](#install) · [Quick start](#quick-start) · [Options](#options) · [Differences](#differences-from-grit) · [Crates](#crates)

## Supported features

| Area | What is there |
|---|---|
| Input | PNG, BMP, GIF (first frame), TGA, PCX and JPEG |
| Graphics | Tiles and bitmaps with 1, 2, 4, 8 or 16 bits per pixel, A3I5 and A5I3 textures of the DS |
| Maps | Regular and affine, flat or in screen blocks, custom entry formats |
| Tile reduction | Repeated, mirrored and recolored tiles are stored once |
| Metatiles | Blocks of tiles with a map of their own |
| Palettes | Ranges, transparent color, reduction of true color images to 256 colors |
| Shared data | One tileset or palette for several images |
| Compression | LZ77, Huffman and run-length encoding for the functions of the BIOS |
| Output | C, GNU assembler, binary files, GBFS archives, GRF files, C headers |
| Option files | `ball.grit` holds the options for `ball.png` |

Name, arguments, messages and output files are those of grit 0.9.2, so makefiles that call it keep working.

## Install

You need [rustup](https://rustup.rs/). Then run:

```sh
cargo install --locked --git https://github.com/homebrew-oxide/grit-oxide grit
```

The program goes to `~/.cargo/bin`. Put that folder in your `PATH` before `/opt/devkitpro/tools/bin` to use it instead of the devkitPro one.

## Quick start

```sh
# Tiles with 16 colors for a sprite, in ball.s and ball.h
grit ball.png -gt -gB4 -pn16

# Background with 256 colors: compressed tiles and map, in level.c and level.h
grit level.png -gt -gB8 -m -mRtf -gzl -mzl -ftc

# Bitmap with 16 bits per pixel for the DS, in photo.img.bin
grit photo.jpg -gb -gB16 -gT! -ftb -fh!

# Two backgrounds with one tileset and palette, which are in tiles.s
grit cave.png forest.png -gt -gB8 -m -gS -pS -Otiles -Stiles
```

Images come first, then the options. Options can also be in a file next to the image, for example `level.grit`:

```text
# Background with 256 colors
-gt -gB8
-m -mRtf
```

## Options

A value follows its option with or without a space. Run `grit` without arguments for the full list.

| Option | Use it to |
|---|---|
| `-gt`, `-gb` | Make tiles or a bitmap |
| `-gB{n}` | Set the bits per pixel: `1`, `2`, `4`, `8`, `16`, or `a3i5` and `a5i3` with `-gx` |
| `-gT{color}` | Set the transparent color, as `RRGGBB`. `-gT!` sets the alpha bit of all pixels |
| `-m` | Make a map |
| `-mR{tpf}` | Store repeated tiles once: equal (`t`), in other palettes (`p`), mirrored (`f`) |
| `-mL{f,s,a}` | Choose a flat, screen block or affine map |
| `-Mw{n}`, `-Mh{n}` | Set the size of a metatile in tiles |
| `-ps{n}`, `-pn{n}` | Set the first color and the number of colors |
| `-g!`, `-p!`, `-fh!` | Leave out graphics, palette or header |
| `-gz`, `-mz`, `-pz` | Compress graphics, map or palette: `l` (LZ77), `h` (Huffman), `r` (run-length) |
| `-gu`, `-mu`, `-pu` | Set the type of the array elements: `8`, `16` or `32` |
| `-al`, `-at`, `-aw`, `-ah` | Convert a part of the image: left, top, width, height |
| `-ft{c,s,b,g,r}` | Write C, assembler, binary, GBFS or GRF |
| `-o{file}`, `-s{name}` | Set the output file and the name of the symbols |
| `-fa` | Add to the output file, or replace the same symbol in it |
| `-gS`, `-pS` | Share the tileset or the palette |
| `-fx{file}` | Keep the shared tileset in an image: BMP, PNG, GIF or TGA |
| `-ff{file}` | Read options from another file |
| `-W3` | Print every step |

## Differences from grit

The output is the same for the same input, except where grit crashes or writes a broken file:

| Area | Here |
|---|---|
| Input formats | TIFF, PSD and the other formats of FreeImage are not supported |
| JPEG | Colors can differ a little, most at sharp edges |
| Errors | An output that can't be written, data types above 32 bits, a failed tiling and damaged images end with a message and exit code 1 |
| Padding | Bytes that fill data up to a multiple of 4 are zero |
| Empty data | Huffman compression of an empty palette gives a warning |
| Ranges | Pixels outside of the image and colors outside of the palette are 0 |
| Textures | The alpha values of A3I5 and A5I3 follow `-al`, `-at` and the tiles |
| Shared palettes | `-pS` reads the palette of the last run from the assembler file with any data type and compression |
| Maps | Entries with fewer than 8 bits, or with 24 or 32 bits, are written in full |
| Option files | An empty file has no effect, and long lines stay in one piece |
| BMP | Files with an OS/2 header, or with a gap before the pixels, have the right colors |
| GIF | Interlaced images with fewer than 5 rows are complete |
| TGA | Palettes with 15 bits per color, or with a first color other than 0, are read |
| PCX | Images with 16 colors and an odd width have their last column, and images can be one pixel wide or high |

In `-fr` files, the size in the header is 4 larger than the data, as in grit.

The tool is tested on macOS. Its output is compared with that of grit 0.9.2, but not shown on a real console.

## Crates

| Crate | Contents | License |
|---|---|---|
| `grit` | The program | MIT |
| `libgrit` | The conversion as a library | MIT |
| `cldib` | Bitmaps and tile maps | MIT |
| `grit-image` | Image files | MIT |
| `grit-wu` | Reduction to 256 colors | FreeImage or GPL-2.0 |
| `grit-lz77` | LZ77 compression | GPL-2.0 |
| `grit-gbfs` | GBFS archives | GPL-2.0 |

`libgrit` uses none of the GPL crates. The program hands them to it.

## Development

```sh
cargo test
```

The tests run on your computer and need nothing else.

## Built with

- **Rust**, without unsafe code in this repository.
- **png**, **weezl** and **zune-jpeg** for image files, **jiff** for the local time.

## Contributing

Issues are welcome, and so are changes with a test. Run `cargo test` first. Commit subjects follow [Conventional Commits](https://www.conventionalcommits.org/).

## License

[MIT](LICENSE), except for the crates that the [table](#crates) names. A built `grit` contains GPL code, so GPL-2.0 applies to it as a whole. [NOTICE](NOTICE) names the upstream version and all authors.

## Acknowledgments

The tool comes from [grit](https://github.com/devkitPro/grit) by J Vijn (cearn), maintained by devkitPro.
