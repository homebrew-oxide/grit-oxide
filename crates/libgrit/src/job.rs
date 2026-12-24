// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

use cldib::{Bitmap, Color, MapFormat};

use crate::{Compression, Failed, Host, Result, error, path, status, warning};

/// What happens to graphics, map or palette.
#[doc(alias = "EGritDataProcMode")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Exclude,
    /// Convert, because something else depends on it, but do not write.
    Process,
    Export,
}

impl Mode {
    /// The same without writing.
    pub fn without_output(self) -> Self {
        match self {
            Self::Export => Self::Process,
            other => other,
        }
    }
}

/// The type of the elements in the output.
#[doc(alias = "EGritDataType")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    U8,
    U16,
    U32,
}

impl DataType {
    #[doc(alias = "grit_type_size")]
    pub const fn size(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }
}

/// The options that graphics, map and palette have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub mode: Mode,
    pub data_type: DataType,
    pub compression: Compression,
}

#[doc(alias = "EGritGraphicsMode")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GfxMode {
    Tiles,
    Bitmap,
    /// A bitmap of 16 bits per pixel where all pixels have the alpha bit.
    AlphaBitmap,
}

/// Texture formats of the Nintendo DS with an alpha value for every pixel.
#[doc(alias = "EGritGraphicsTextureFormat")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Texture {
    A5i3,
    A3i5,
    /// Compressed blocks. There is no conversion to this format.
    Blocks4x4,
}

/// Which tiles of a map count as equal.
#[doc(alias = "EGritMapRedux")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reduction {
    pub tiles: bool,
    pub flips: bool,
    pub palettes: bool,
    /// Metatiles can differ in their palette.
    pub meta_palettes: bool,
}

#[doc(alias = "EGritMapLayout")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapLayout {
    Flat,
    /// Regular map in screen blocks of 256x256 pixels.
    ScreenBlocks,
    Affine,
}

#[doc(alias = "EGritFileType")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    C,
    Asm,
    Binary,
    Gbfs,
    /// One RIFF file with everything.
    Grf,
}

impl FileType {
    pub const ALL: [Self; 5] = [Self::C, Self::Asm, Self::Binary, Self::Gbfs, Self::Grf];

    #[doc(alias = "c_fileTypes")]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::C => "c",
            Self::Asm => "s",
            Self::Binary => "bin",
            Self::Gbfs => "gbfs",
            Self::Grf => "grf",
        }
    }
}

/// A part of the image. The right and bottom edges are exclusive, and 0 stands
/// for the edge of the image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn width(&self) -> i32 {
        self.right.wrapping_sub(self.left)
    }

    pub fn height(&self) -> i32 {
        self.bottom.wrapping_sub(self.top)
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub file_type: FileType,
    pub header: bool,
    /// Replace or add the block in an existing file.
    pub append: bool,
    pub export: bool,
    /// Put everything in one RIFF block.
    pub riff: bool,
    pub area: Area,

    pub gfx: Part,
    pub gfx_mode: GfxMode,
    pub gfx_depth: u8,
    pub textures: bool,
    pub texture: Option<Texture>,
    pub transparent_color: Option<Color>,
    /// Is added to the pixels.
    pub gfx_offset: u32,
    /// The offset is for pixels of 0 as well.
    pub gfx_offset_on_zero: bool,
    pub gfx_shared: bool,

    pub map: Part,
    pub reduction: Reduction,
    pub layout: MapLayout,
    pub map_format: MapFormat,

    pub tile_width: u8,
    pub tile_height: u8,
    /// Size of a metatile in tiles.
    pub meta_width: u8,
    pub meta_height: u8,
    pub columns: bool,

    pub palette: Part,
    /// Changes places with color 0.
    pub transparent_index: Option<u32>,
    pub palette_start: i32,
    /// Exclusive.
    pub palette_end: i32,
    /// The end is from the user, not from the image.
    pub palette_end_set: bool,
    pub palette_shared: bool,
}

impl Default for Options {
    #[doc(alias = "grit_init")]
    fn default() -> Self {
        let part = |mode, data_type| Part {
            mode,
            data_type,
            compression: Compression::Off,
        };
        Self {
            file_type: FileType::Asm,
            header: true,
            append: false,
            export: true,
            riff: false,
            area: Area::default(),
            gfx: part(Mode::Export, DataType::U32),
            gfx_mode: GfxMode::Tiles,
            gfx_depth: 8,
            textures: false,
            texture: None,
            transparent_color: None,
            gfx_offset: 0,
            gfx_offset_on_zero: false,
            gfx_shared: false,
            map: part(Mode::Exclude, DataType::U16),
            reduction: Reduction {
                tiles: true,
                flips: true,
                ..Reduction::default()
            },
            layout: MapLayout::Flat,
            map_format: MapFormat::REGULAR,
            tile_width: 0,
            tile_height: 0,
            meta_width: 1,
            meta_height: 1,
            columns: false,
            palette: part(Mode::Export, DataType::U16),
            transparent_index: None,
            palette_start: 0,
            palette_end: 256,
            palette_end_set: false,
            palette_shared: false,
        }
    }
}

impl Options {
    /// The defaults for an image.
    #[doc(alias = "grit_init_from_dib")]
    pub fn for_bitmap(bitmap: &Bitmap) -> Self {
        Self {
            palette_end: match bitmap.colors() {
                0 => 256,
                colors => colors as i32,
            },
            gfx_depth: bitmap.depth().min(16) as u8,
            area: Area {
                right: bitmap.width() as i32,
                bottom: bitmap.height() as i32,
                ..Area::default()
            },
            ..Self::default()
        }
    }

    #[doc(alias = "isTiled")]
    pub fn is_tiled(&self) -> bool {
        self.gfx_mode == GfxMode::Tiles
    }

    #[doc(alias = "isMapped")]
    pub fn is_mapped(&self) -> bool {
        self.is_tiled() && self.map.mode != Mode::Exclude
    }

    #[doc(alias = "isMetaTiled")]
    pub fn is_metatiled(&self) -> bool {
        u32::from(self.meta_width) * u32::from(self.meta_height) > 1
    }

    /// Width and height of a metatile in pixels.
    #[doc(alias = "mtileWidth")]
    #[doc(alias = "mtileHeight")]
    pub fn metatile_size(&self) -> (usize, usize) {
        (
            usize::from(self.meta_width) * usize::from(self.tile_width),
            usize::from(self.meta_height) * usize::from(self.tile_height),
        )
    }
}

/// One conversion.
#[doc(alias = "GritRec")]
#[derive(Clone, Debug)]
pub struct Job {
    pub source_path: String,
    pub source: Bitmap,
    /// If empty, the name of the source.
    pub target_path: String,
    /// If empty, the title of the target, or of the source when appending.
    pub symbol: String,
    pub options: Options,
}

impl Job {
    /// Fills in what is missing and corrects options that do not fit together.
    #[doc(alias = "grit_validate")]
    pub fn validate(&mut self, host: &mut dyn Host) -> Result {
        status!(host, "Validating gr.\n");
        if self.options.export {
            self.validate_paths(host)?;
        }
        self.validate_depth(host)?;

        let options = &mut self.options;
        if options.file_type == FileType::Binary && options.append {
            options.append = false;
            warning!(
                host,
                "  Can't append to binary files. Switching to override mode."
            );
        }
        if options.palette.mode != Mode::Exclude {
            self.validate_palette(host);
        }
        let options = &self.options;
        if options.gfx.mode != Mode::Exclude || options.map.mode != Mode::Exclude {
            self.validate_area(host);
        }
        status!(host, "Validation succeeded.\n");
        Ok(())
    }

    #[doc(alias = "grit_validate_paths")]
    fn validate_paths(&mut self, host: &mut dyn Host) -> Result {
        if self.source_path.is_empty() && self.target_path.is_empty() {
            error!(host, "  No input or output paths. Validation failed.\n");
            return Err(Failed);
        }
        self.source_path = path::fix_separators(&self.source_path);
        if self.target_path.is_empty() {
            path::name(&self.source_path).clone_into(&mut self.target_path);
            warning!(host, "  No explicit dst path. Borrowing from src path.\n");
        }
        let extension = self.options.file_type.extension();
        self.target_path =
            path::fix_separators(&path::with_extension(&self.target_path, extension));

        if self.symbol.is_empty() {
            if self.options.append {
                path::title(&self.source_path).clone_into(&mut self.symbol);
                warning!(
                    host,
                    "  No explicit symbol name. In append mode, so using src title.\n"
                );
            } else {
                path::title(&self.target_path).clone_into(&mut self.symbol);
                warning!(
                    host,
                    "  No explicit symbol name. In overwrite mode, so using dst title.\n"
                );
            }
        }
        self.symbol = path::identifier(&self.symbol);
        Ok(())
    }

    fn validate_depth(&mut self, host: &mut dyn Host) -> Result {
        let options = &mut self.options;
        let (name, depth) = match options.texture {
            None => ("", options.gfx_depth),
            Some(Texture::A5i3) => ("A5I3", 3),
            Some(Texture::A3i5) => ("A3I5", 5),
            Some(Texture::Blocks4x4) => {
                error!(
                    host,
                    " 4x4 is not supported yet. how did you know to try it?\n"
                );
                return Err(Failed);
            }
        };
        if options.texture.is_some() {
            if self.source.depth() != 32 {
                warning!(
                    host,
                    " tex format {name} specified but source graphics contains no alpha\n"
                );
            }
            if !options.textures {
                error!(
                    host,
                    " Specified a texture-only format but did not supply -gx\n"
                );
                return Err(Failed);
            }
        }

        options.gfx_depth = match depth {
            0 => 8,
            24 | 32 => 16,
            depth => depth,
        };
        match options.gfx_depth {
            1 | 2 | 4 | 8 => {}
            16 => {
                options.map.mode = Mode::Exclude;
                options.palette.mode = Mode::Exclude;
            }
            3 | 5 => {
                options.map.mode = Mode::Exclude;
                if !options.palette_end_set {
                    options.palette_end_set = true;
                    status!(host, "Guessing palette size for A3I5/A5I3 texture\n");
                    options.palette_end = options.palette_start.wrapping_add(1 << depth);
                }
            }
            depth => {
                error!(host, "  Bad bpp ({depth}).\n");
                return Err(Failed);
            }
        }
        Ok(())
    }

    fn validate_palette(&mut self, host: &mut dyn Host) {
        let colors = self.source.colors() as i32;
        let (start, end) = (
            &mut self.options.palette_start,
            &mut self.options.palette_end,
        );
        if *start > *end {
            warning!(
                host,
                "  Palette: start ({start}) > end ({end}): swapping.\n"
            );
            std::mem::swap(start, end);
        }
        if *start < 0 {
            warning!(host, "  Palette: start ({start}) < 0. Clamping to 0.\n");
            *start = 0;
        }
        let limit = start.wrapping_add(colors);
        if colors != 0 && *end > limit {
            warning!(
                host,
                "  Palette: end ({end}) > #colors ({colors}). Clamping to {limit}.\n"
            );
            *end = limit;
        }
    }

    #[doc(alias = "grit_validate_area")]
    fn validate_area(&mut self, host: &mut dyn Host) {
        let options = &mut self.options;
        let area = &mut options.area;
        if area.left > area.right {
            warning!(
                host,
                "  Area: left ({}) > right ({}). Swapping.\n",
                area.left,
                area.right
            );
            std::mem::swap(&mut area.left, &mut area.right);
        }
        if area.top > area.bottom {
            warning!(
                host,
                "  Area: top ({}) > bottom ({}). Swapping.\n",
                area.top,
                area.bottom
            );
            std::mem::swap(&mut area.top, &mut area.bottom);
        }
        if area.right == 0 {
            area.right = self.source.width() as i32;
        }
        if area.bottom == 0 {
            area.bottom = self.source.height() as i32;
        }

        options.meta_width = options.meta_width.max(1);
        options.meta_height = options.meta_height.max(1);
        let (smallest, default) = match options.gfx_mode {
            GfxMode::Tiles => (4, 8),
            GfxMode::Bitmap | GfxMode::AlphaBitmap => (1, 1),
        };
        for size in [&mut options.tile_width, &mut options.tile_height] {
            if *size < smallest {
                *size = default;
            }
        }

        let in_screen_blocks =
            options.map.mode == Mode::Export && options.layout == MapLayout::ScreenBlocks;
        let (block_width, block_height) = if in_screen_blocks {
            (256, 256)
        } else {
            options.metatile_size()
        };
        let mut align = |side, size: i32, block: usize| {
            let block = block as i32;
            if size % block == 0 {
                return size;
            }
            warning!(host, "Non-integer tiling in {side} ({size} vs {block})\n");
            let blocks = (size as u32).wrapping_add(block as u32 - 1) / block as u32;
            blocks.wrapping_mul(block as u32) as i32
        };
        let area = &mut options.area;
        let width = align("width", area.width(), block_width);
        let height = align("height", area.height(), block_height);
        area.right = area.left.wrapping_add(width);
        area.bottom = area.top.wrapping_add(height);
    }
}
