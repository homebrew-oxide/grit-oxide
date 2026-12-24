// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

use crate::{Bitmap, copy, row_bytes};

impl Bitmap {
    /// Rearranges the bitmap to another width.
    ///
    /// A smaller width cuts the bitmap into tiles of `width` by `tile_height`
    /// and puts them below each other. A larger width does the reverse and
    /// puts tiles of the old width next to each other.
    ///
    /// Returns `None` if the pixels do not fill whole bytes, or if the bitmap
    /// is lower than a tile.
    #[doc(alias = "dib_redim_copy")]
    #[doc(alias = "data_redim")]
    pub fn retile(&self, width: usize, tile_height: usize) -> Option<Self> {
        if width == self.width {
            return Some(self.clone());
        }
        if !(width * self.depth).is_multiple_of(8)
            || width == 0
            || tile_height == 0
            || self.height < tile_height
        {
            return None;
        }
        let source_row = self.width * self.depth / 8;
        let target_row = width * self.depth / 8;
        let source: Vec<u8> = self
            .pixels()
            .chunks(self.pitch())
            .flat_map(|row| &row[..source_row])
            .copied()
            .collect();

        let tile_row = source_row.min(target_row);
        let (columns, rows) = (source_row / tile_row, self.height / tile_height);
        let tiles = columns * rows;
        let target_columns = target_row / tile_row;
        let height = tiles.div_ceil(target_columns) * tile_height;
        let mut target = Self::new(width, height, self.depth)?;
        target.copy_palette(self);

        let mut packed = vec![0; target_row * height];
        for tile in 0..tiles {
            let from = tile / columns * source_row * tile_height + tile % columns * tile_row;
            let to =
                tile / target_columns * target_row * tile_height + tile % target_columns * tile_row;
            for y in 0..tile_height {
                copy(
                    &mut packed,
                    to + y * target_row,
                    &source,
                    from + y * source_row,
                    tile_row,
                );
            }
        }
        // The padding shows the start of the next row.
        let pitch = row_bytes(width, self.depth);
        for (y, row) in target.pixels_mut().chunks_mut(pitch).enumerate() {
            copy(row, 0, &packed, y * target_row, pitch);
        }
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Bitmap, Color};

    fn numbered(width: usize, height: usize) -> Bitmap {
        let mut bitmap = Bitmap::new(width, height, 8).unwrap();
        let pitch = bitmap.pitch();
        for (y, row) in bitmap.pixels_mut().chunks_mut(pitch).enumerate() {
            for (x, pixel) in row[..width].iter_mut().enumerate() {
                *pixel = (y * width + x) as u8;
            }
        }
        bitmap
    }

    #[test]
    fn a_matrix_becomes_a_column_and_back() {
        let mut matrix = numbered(8, 4);
        matrix.set_color(3, Color::rgb(1, 2, 3));
        let column = matrix.retile(4, 2).unwrap();
        assert_eq!((column.width(), column.height()), (4, 8));
        assert_eq!(
            column.pixels()[..12],
            [0, 1, 2, 3, 8, 9, 10, 11, 4, 5, 6, 7]
        );
        assert_eq!(column.color(3), Color::rgb(1, 2, 3));
        assert_eq!(column.retile(8, 2).unwrap(), matrix);
    }

    #[test]
    fn incomplete_tiles() {
        let column = numbered(10, 5).retile(4, 2).unwrap();
        assert_eq!((column.width(), column.height()), (4, 8));
        assert_eq!(column.pixels()[16..24], [20, 21, 22, 23, 30, 31, 32, 33]);
        let matrix = numbered(4, 3).retile(8, 1).unwrap();
        assert_eq!(
            matrix.pixels(),
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0, 0, 0, 0]
        );
        assert!(numbered(8, 1).retile(4, 2).is_none());
        assert!(Bitmap::new(8, 8, 4).unwrap().retile(3, 2).is_none());
    }

    #[test]
    fn padding_repeats_the_next_row() {
        let column = numbered(6, 2).retile(3, 1).unwrap();
        assert_eq!(
            column.pixels(),
            [0, 1, 2, 3, 3, 4, 5, 6, 6, 7, 8, 9, 9, 10, 11, 0]
        );
    }
}
