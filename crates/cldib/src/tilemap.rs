// SPDX-License-Identifier: MIT
// Copyright (c) 2007-2010 J Vijn

use std::collections::HashMap;

use crate::Bitmap;

/// How [`Tilemap::new`] looks for tiles that it has already.
#[doc(alias = "ETmapFlags")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapFlags {
    /// Use a tile again. Without this, every place gets its own tile.
    pub tiles: bool,
    /// Use mirrored tiles too.
    pub flips: bool,
    /// Use tiles that differ only in the upper four bits of the pixels.
    pub palettes: bool,
    /// Go through the bitmap column by column.
    pub columns: bool,
}

/// One place in a [`Tilemap`].
#[doc(alias = "Mapsel")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub tile: u16,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub palette: u8,
}

/// A bitmap taken apart into different tiles and a map that says where they
/// go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tilemap {
    pub width: usize,
    pub height: usize,
    pub entries: Vec<Entry>,
    /// The tiles below each other.
    pub tiles: Bitmap,
    tile_height: usize,
}

impl Tilemap {
    /// Takes a bitmap with 8 bits per pixel apart. Rows and columns that do
    /// not fill a tile are left out.
    ///
    /// New tiles go behind the ones in `tileset`, whose palette is kept. The
    /// first tile is empty if there is no tileset.
    ///
    /// Returns `None` if the bitmap is smaller than a tile.
    #[doc(alias = "tmap_init_from_dib")]
    pub fn new(
        bitmap: &Bitmap,
        tile_width: usize,
        tile_height: usize,
        flags: MapFlags,
        tileset: Option<&Bitmap>,
    ) -> Option<Self> {
        if bitmap.depth() != 8 || tile_width == 0 || tile_height == 0 {
            return None;
        }
        let (width, height) = (bitmap.width() / tile_width, bitmap.height() / tile_height);
        if width == 0 || height == 0 {
            return None;
        }

        let tileset =
            tileset.filter(|tileset| tileset.depth() == 8 && tileset.width() >= tile_width);
        let mut set = TileSet {
            tiles: Vec::new(),
            size: tile_width * tile_height,
            flags,
            known: HashMap::new(),
        };
        match tileset {
            Some(tileset) => {
                for rows in tileset.pixels().chunks_exact(tileset.pitch() * tile_height) {
                    set.push(
                        rows.chunks(tileset.pitch())
                            .flat_map(|row| &row[..tile_width])
                            .copied()
                            .collect(),
                    );
                }
            }
            None => set.push(vec![0; set.size]),
        }

        let mut entry = |x: usize, y: usize| {
            let rows = bitmap
                .pixels()
                .chunks(bitmap.pitch())
                .skip(y * tile_height)
                .take(tile_height);
            let start = x * tile_width;
            set.find_or_push(
                rows.flat_map(|row| &row[start..start + tile_width])
                    .copied()
                    .collect(),
                tile_width,
            )
        };
        let (width, height, entries) = if flags.columns {
            let entries = (0..width).flat_map(|x| (0..height).map(move |y| (x, y)));
            (height, width, entries.map(|(x, y)| entry(x, y)).collect())
        } else {
            let entries = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
            (width, height, entries.map(|(x, y)| entry(x, y)).collect())
        };

        let mut tiles = Bitmap::new(tile_width, set.count() * tile_height, 8)?;
        tiles.copy_palette(tileset.unwrap_or(bitmap));
        let pitch = tiles.pitch();
        for (row, tile) in tiles
            .pixels_mut()
            .chunks_mut(pitch)
            .zip(set.tiles.chunks(tile_width))
        {
            row[..tile_width].copy_from_slice(tile);
        }
        Some(Self {
            width,
            height,
            entries,
            tiles,
            tile_height,
        })
    }

    #[doc(alias = "tmap_get_tilecount")]
    pub fn tile_count(&self) -> usize {
        self.tiles.height() / self.tile_height
    }

    /// The map in the layout of `format`.
    ///
    /// Maps with 8 bits per entry have the lower bits of the tile number and
    /// nothing else. In all other maps, `format.base` is added to each entry.
    #[doc(alias = "tmap_pack")]
    pub fn pack(&self, format: &MapFormat) -> Vec<u8> {
        if format.depth == 8 {
            return self.entries.iter().map(|entry| entry.tile as u8).collect();
        }
        let values = self.entries.iter().map(|entry| {
            let mut value = 0;
            format.tile.set(&mut value, entry.tile.into());
            format.mirror_x.set(&mut value, entry.mirror_x.into());
            format.mirror_y.set(&mut value, entry.mirror_y.into());
            format.palette.set(&mut value, entry.palette.into());
            value.wrapping_add(format.base)
        });
        if format.depth > 8 {
            let bytes = (usize::from(format.depth) / 8).min(4);
            return values
                .flat_map(|value: u32| value.to_le_bytes().into_iter().take(bytes))
                .collect();
        }
        let depth = u32::from(format.depth).max(1);
        let values: Vec<u32> = values.collect();
        let byte = |values: &[u32]| {
            values.iter().rev().fold(0, |byte, value| {
                byte << depth | (value & ((1 << depth) - 1)) as u8
            })
        };
        values.chunks(8 / depth as usize).map(byte).collect()
    }
}

struct TileSet {
    tiles: Vec<u8>,
    size: usize,
    flags: MapFlags,
    /// The first tile with these pixels.
    known: HashMap<Vec<u8>, u16>,
}

impl TileSet {
    fn count(&self) -> usize {
        self.tiles.len() / self.size
    }

    fn push(&mut self, tile: Vec<u8>) {
        let index = self.count() as u16;
        self.tiles.extend(&tile);
        if self.flags.tiles {
            self.known.entry(self.key(tile)).or_insert(index);
        }
    }

    fn key(&self, mut tile: Vec<u8>) -> Vec<u8> {
        if self.flags.palettes {
            tile.iter_mut().for_each(|pixel| *pixel &= 0x0F);
        }
        tile
    }

    #[doc(alias = "dib_find")]
    fn find_or_push(&mut self, tile: Vec<u8>, width: usize) -> Entry {
        let mut entry = Entry::default();
        if self.flags.palettes {
            entry.palette = tile
                .iter()
                .find(|&&pixel| pixel & 0x0F != 0)
                .map_or(0, |pixel| pixel >> 4);
        }
        if self.flags.tiles {
            let mut key = self.key(tile.clone());
            let mirrors: &[_] = if self.flags.flips {
                &[(false, false), (true, false), (true, true), (false, true)]
            } else {
                &[(false, false)]
            };
            for &(mirror_x, mirror_y) in mirrors {
                if entry.mirror_x != mirror_x {
                    key.chunks_mut(width).for_each(<[u8]>::reverse);
                }
                if entry.mirror_y != mirror_y {
                    key.reverse();
                    key.chunks_mut(width).for_each(<[u8]>::reverse);
                }
                (entry.mirror_x, entry.mirror_y) = (mirror_x, mirror_y);
                if let Some(&tile) = self.known.get(&key) {
                    return Entry { tile, ..entry };
                }
            }
            (entry.mirror_x, entry.mirror_y) = (false, false);
        }
        // Tile numbers have 16 bits. Tiles that do not fit are left out.
        entry.tile = self.count() as u16;
        if self.count() <= usize::from(u16::MAX) {
            self.push(tile);
        }
        entry
    }
}

/// Position and length of a value in a map entry, in bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub shift: u8,
    pub length: u8,
}

impl Field {
    pub const fn new(shift: u8, length: u8) -> Self {
        Self { shift, length }
    }

    const fn mask(self) -> u32 {
        if self.length >= 32 {
            !0
        } else {
            (1 << self.length) - 1
        }
    }

    /// Reads the field.
    #[doc(alias = "bfGet")]
    pub const fn get(self, value: u32) -> u32 {
        match value.checked_shr(self.shift as u32) {
            Some(value) => value & self.mask(),
            None => 0,
        }
    }

    /// Replaces the field and keeps the other bits.
    #[doc(alias = "bfSet")]
    pub const fn set(self, value: &mut u32, field: u32) {
        if self.shift < 32 {
            *value = *value & !(self.mask() << self.shift) | (field & self.mask()) << self.shift;
        }
    }
}

/// The layout of a map entry in the output.
#[doc(alias = "MapselFormat")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapFormat {
    /// Is added to every entry.
    pub base: u32,
    /// Bits per entry: 1, 2, 4, 8, 16, 24 or 32.
    pub depth: u8,
    pub tile: Field,
    pub mirror_x: Field,
    pub mirror_y: Field,
    pub palette: Field,
}

impl MapFormat {
    /// Maps of regular backgrounds.
    #[doc(alias = "c_mapselGbaText")]
    pub const REGULAR: Self = Self {
        base: 0,
        depth: 16,
        tile: Field::new(0, 10),
        mirror_x: Field::new(10, 1),
        mirror_y: Field::new(11, 1),
        palette: Field::new(12, 4),
    };

    /// Maps of affine backgrounds.
    #[doc(alias = "c_mapselGbaAffine")]
    pub const AFFINE: Self = Self {
        base: 0,
        depth: 8,
        tile: Field::new(0, 8),
        mirror_x: Field::new(10, 0),
        mirror_y: Field::new(11, 0),
        palette: Field::new(12, 0),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    const ALL: MapFlags = MapFlags {
        tiles: true,
        flips: true,
        palettes: true,
        columns: false,
    };

    fn bitmap(width: usize, rows: &[&[u8]]) -> Bitmap {
        let mut bitmap = Bitmap::new(width, rows.len(), 8).unwrap();
        let pitch = bitmap.pitch();
        for (target, row) in bitmap.pixels_mut().chunks_mut(pitch).zip(rows) {
            target[..width].copy_from_slice(row);
        }
        bitmap
    }

    fn entry(tile: u16, mirror_x: bool, mirror_y: bool, palette: u8) -> Entry {
        Entry {
            tile,
            mirror_x,
            mirror_y,
            palette,
        }
    }

    #[test]
    fn finds_mirrored_and_recolored_tiles() {
        let source = bitmap(
            10,
            &[
                &[1, 2, 2, 1, 3, 4, 0x24, 0x23, 0, 0],
                &[3, 4, 4, 3, 1, 2, 0x22, 0x21, 0, 0],
            ],
        );
        let map = Tilemap::new(&source, 2, 2, ALL, None).unwrap();
        assert_eq!((map.width, map.height, map.tile_count()), (5, 1, 2));
        assert_eq!(
            map.entries,
            [
                entry(1, false, false, 0),
                entry(1, true, false, 0),
                entry(1, false, true, 0),
                entry(1, true, true, 2),
                entry(0, false, false, 0),
            ]
        );
        assert_eq!(
            map.tiles.pixels(),
            [0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0, 0, 3, 4, 0, 0]
        );
        let packed = map.pack(&MapFormat {
            base: 0x100,
            ..MapFormat::REGULAR
        });
        assert_eq!(
            packed,
            [0x01, 0x01, 0x01, 0x05, 0x01, 0x09, 0x01, 0x2D, 0x00, 0x01]
        );
        assert_eq!(
            map.pack(&MapFormat {
                base: 9,
                ..MapFormat::AFFINE
            }),
            [1, 1, 1, 1, 0]
        );
    }

    #[test]
    fn without_reduction_every_place_has_its_tile() {
        let source = bitmap(4, &[&[0, 0, 0, 0], &[0, 0, 0, 0]]);
        let map = Tilemap::new(&source, 2, 2, MapFlags::default(), None).unwrap();
        assert_eq!(
            map.entries
                .iter()
                .map(|entry| entry.tile)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(map.tile_count(), 3);
        assert!(Tilemap::new(&source, 5, 2, ALL, None).is_none());
    }

    #[test]
    fn columns_swap_the_sides() {
        let source = bitmap(2, &[&[1, 2], &[3, 4], &[1, 5]]);
        let flags = MapFlags {
            tiles: true,
            columns: true,
            ..MapFlags::default()
        };
        let map = Tilemap::new(&source, 1, 1, flags, None).unwrap();
        assert_eq!((map.width, map.height), (3, 2));
        assert_eq!(
            map.entries
                .iter()
                .map(|entry| entry.tile)
                .collect::<Vec<_>>(),
            [1, 2, 1, 3, 4, 5]
        );
    }

    #[test]
    fn a_tileset_is_extended() {
        let mut tileset = bitmap(2, &[&[7, 7], &[1, 2], &[7, 7]]);
        tileset.set_color(5, Color::rgb(1, 2, 3));
        let source = bitmap(2, &[&[2, 1], &[7, 7], &[9, 9]]);
        let map = Tilemap::new(&source, 2, 1, ALL, Some(&tileset)).unwrap();
        let expected = [
            entry(1, true, false, 0),
            entry(0, false, false, 0),
            entry(3, false, false, 0),
        ];
        assert_eq!(map.entries, expected);
        assert_eq!(map.tiles.pixels()[12..], [9, 9, 0, 0]);
        assert_eq!(map.tiles.color(5), Color::rgb(1, 2, 3));
    }

    #[test]
    fn other_map_formats() {
        let source = bitmap(3, &[&[1, 2, 3]]);
        let flags = MapFlags {
            tiles: true,
            ..MapFlags::default()
        };
        let map = Tilemap::new(&source, 1, 1, flags, None).unwrap();
        let format = |depth, shift| MapFormat {
            depth,
            tile: Field::new(shift, depth - shift),
            ..MapFormat::AFFINE
        };
        assert_eq!(map.pack(&format(2, 0)), [0b11_10_01]);
        assert_eq!(map.pack(&format(4, 0)), [0x21, 0x03]);
        assert_eq!(
            map.pack(&format(24, 12)),
            [0, 0x10, 0, 0, 0x20, 0, 0, 0x30, 0]
        );
        assert_eq!(
            map.pack(&format(32, 28)),
            [0, 0, 0, 0x10, 0, 0, 0, 0x20, 0, 0, 0, 0x30]
        );
    }

    #[test]
    fn fields() {
        let mut value = 0xFFFF_FFFF;
        Field::new(4, 8).set(&mut value, 0x123);
        assert_eq!((value, Field::new(4, 8).get(value)), (0xFFFF_F23F, 0x23));
        Field::new(40, 8).set(&mut value, 1);
        Field::new(0, 200).set(&mut value, 1);
        assert_eq!((value, Field::new(40, 8).get(value)), (1, 0));
    }
}
