// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

use std::{fmt, fs, io};

use cldib::Quantize;
use grit_lz77::Compressor;
use libgrit::{Host, Level};

/// Files, the terminal and the clock of this computer.
#[derive(Debug)]
pub struct Computer {
    /// Messages that are less important are not printed.
    pub level: Level,
    compressor: Compressor,
}

impl Computer {
    pub fn new(level: Level) -> Self {
        Self {
            level,
            compressor: Compressor::new(),
        }
    }
}

impl Host for Computer {
    fn log(&mut self, level: Level, message: fmt::Arguments<'_>) {
        if level > self.level {
            return;
        }
        let name = match level {
            Level::Error => "ERROR",
            Level::Warning => "WARNING",
            Level::Status => "STATUS",
        };
        eprint!("{name}: {message}");
    }

    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        fs::read(path).ok()
    }

    fn write(&mut self, path: &str, content: &[u8]) -> io::Result<()> {
        fs::write(path, content)
    }

    fn time_stamp(&self) -> String {
        jiff::Zoned::now()
            .strftime("%Y-%m-%d, %H:%M:%S")
            .to_string()
    }

    fn quantize(&self) -> Quantize {
        grit_wu::quantize
    }

    fn lz77(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        self.compressor.compress(data)
    }

    fn gbfs(&mut self, base: &str, files: &[(&str, &[u8])], old: &[u8]) -> Result<Vec<u8>, String> {
        let files: Vec<_> = files
            .iter()
            .map(|&(affix, data)| (grit_gbfs::file_name(base, affix), data))
            .collect();
        grit_gbfs::write(&files, old).map_err(|error| error.to_string())
    }
}
