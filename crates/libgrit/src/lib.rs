// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Converts bitmaps to graphics, maps and palettes for the Nintendo DS and Game
//! Boy Advance.
//!
//! Fill in a [`Job`] and call [`run`]. Everything that is outside of this crate
//! comes through [`Host`]: files, messages, the clock, and the parts that have
//! another license. Images that share a tileset or a palette use the same
//! [`Shared`], and [`run_shared`] writes it at the end.

#![forbid(unsafe_code)]

pub mod compress;
mod export;
mod huffman;
mod job;
pub mod path;
mod prepare;
mod shared;
mod sort;

use std::{fmt, io};

use cldib::Quantize;

pub use compress::Compression;
pub use export::{Block, replace_block};
pub use job::{
    Area, DataType, FileType, GfxMode, Job, MapLayout, Mode, Options, Part, Reduction, Texture,
};
pub use shared::{Shared, SharedColor, run_shared};

/// The version of grit that this crate behaves like. It is in the comments of
/// the output.
pub const GRIT_VERSION: &str = "0.9.2";

/// The importance of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    #[doc(alias = "LOG_ERROR")]
    Error = 1,
    #[doc(alias = "LOG_WARNING")]
    Warning,
    #[doc(alias = "LOG_STATUS")]
    Status,
}

/// The conversion failed. The reason went to [`Host::log`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed;

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the conversion failed")
    }
}

impl std::error::Error for Failed {}

pub type Result<T = ()> = std::result::Result<T, Failed>;

/// The surroundings of a conversion.
pub trait Host {
    /// Prints a message. It has its own line break at the end.
    #[doc(alias = "lprintf")]
    fn log(&mut self, level: Level, message: fmt::Arguments<'_>);

    /// Reads a file. `None` if there is none.
    fn read(&mut self, path: &str) -> Option<Vec<u8>>;

    fn write(&mut self, path: &str, content: &[u8]) -> io::Result<()>;

    /// The local time, like `2009-12-31, 23:59:59`.
    fn time_stamp(&self) -> String;

    /// The function that reduces true color images to a palette.
    fn quantize(&self) -> Quantize;

    /// Compresses data for the LZ77 functions of the BIOS, header included.
    /// `None` if there is too much of it.
    fn lz77(&mut self, data: &[u8]) -> Option<Vec<u8>>;

    /// Writes files into the GBFS archive `old`, which can be empty. The name
    /// of a file is `base` and the first part of the pair.
    fn gbfs(
        &mut self,
        base: &str,
        files: &[(&str, &[u8])],
        old: &[u8],
    ) -> std::result::Result<Vec<u8>, String>;
}

macro_rules! error {
    ($host:expr, $($message:tt)*) => {
        $host.log(crate::Level::Error, format_args!($($message)*))
    };
}
macro_rules! warning {
    ($host:expr, $($message:tt)*) => {
        $host.log(crate::Level::Warning, format_args!($($message)*))
    };
}
macro_rules! status {
    ($host:expr, $($message:tt)*) => {
        $host.log(crate::Level::Status, format_args!($($message)*))
    };
}
use {error, status, warning};

/// Converts an image and writes the output files.
#[doc(alias = "grit_run")]
pub fn run(job: &mut Job, shared: &mut Shared, host: &mut dyn Host) -> Result {
    status!(host, "Started run at: {}\n", host.time_stamp());
    job.validate(host)?;
    let data = prepare::prepare(job, shared, host)?;
    if job.options.export {
        export::export(job, &data, shared, host)?;
    }
    status!(host, "Run completed :).\n");
    Ok(())
}
