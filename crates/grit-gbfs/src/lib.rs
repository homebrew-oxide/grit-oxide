// SPDX-License-Identifier: GPL-2.0-only
// GBFS by Damian Yerrick.
// Copyright (c) 2005-2010 J Vijn

//! Writes GBFS archives and replaces files in them.
//!
//! An archive has a header, a sorted directory and the data of the files. All
//! numbers are little endian.

#![forbid(unsafe_code)]

use std::{error, fmt};

const MAGIC: &[u8; 16] = b"PinEightGBFS\r\n\x1A\n";
const HEADER_SIZE: usize = 32;
const ENTRY_SIZE: usize = 32;

/// The name of a file, filled with zeros.
pub type Name = [u8; 24];

/// Builds the name of a file. `base` is cut to 21 bytes and the whole name to
/// 24, so that something of the affix is always left.
#[doc(alias = "grit_gbfs_entry_init")]
pub fn file_name(base: &str, affix: &str) -> Name {
    let base = &base.as_bytes()[..base.len().min(21)];
    let mut name = [0; 24];
    for (target, &byte) in name.iter_mut().zip(base.iter().chain(affix.as_bytes())) {
        *target = byte;
    }
    name
}

/// Why no archive was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The directory of the old archive points outside of it.
    Damaged,
    /// Too many files or too much data.
    TooLarge,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Damaged => "the GBFS archive is damaged",
            Self::TooLarge => "the GBFS archive is too large",
        })
    }
}

impl error::Error for Error {}

/// A file in an archive.
pub type File<'a> = (Name, &'a [u8]);

/// Reads the directory. `None` means that this is not a GBFS archive.
fn read(archive: &[u8]) -> Option<Result<Vec<File<'_>>, Error>> {
    let header: &[u8; HEADER_SIZE] = archive.first_chunk()?;
    if !header.starts_with(MAGIC) {
        return None;
    }
    let start = usize::from(u16::from_le_bytes([header[20], header[21]]));
    let count = usize::from(u16::from_le_bytes([header[22], header[23]]));
    let directory = archive.get(start..start + count * ENTRY_SIZE);
    let files = directory
        .unwrap_or_default()
        .chunks(ENTRY_SIZE)
        .map(|entry| {
            let (name, rest) = entry.split_first_chunk()?;
            let (length, offset) = rest.split_first_chunk()?;
            let offset = u32::from_le_bytes(offset.try_into().ok()?) as usize;
            let data = archive.get(offset..)?;
            Some((*name, data.get(..u32::from_le_bytes(*length) as usize)?))
        });
    let files: Option<Vec<_>> = directory.and(files.collect());
    Some(files.ok_or(Error::Damaged))
}

/// Writes an archive with `files`.
///
/// The files of the archive `old` are kept if no new one has the same name.
/// Something else than a GBFS archive counts as empty.
#[doc(alias = "grit_xp_gbfs")]
pub fn write(files: &[File<'_>], old: &[u8]) -> Result<Vec<u8>, Error> {
    let mut all = read(old).transpose()?.unwrap_or_default();
    for (name, _) in files {
        if let Some(index) = all.iter().position(|(other, _)| other == name) {
            all.remove(index);
        }
    }
    let kept = all.len();
    all.extend(files);

    let count = u16::try_from(all.len()).map_err(|_| Error::TooLarge)?;
    let mut archive = vec![0; HEADER_SIZE + all.len() * ENTRY_SIZE];
    let mut directory = Vec::with_capacity(all.len());
    for (index, (name, data)) in all.iter().enumerate() {
        let offset = archive.len();
        // Only the length of a new file is rounded up.
        let length = if index < kept {
            data.len()
        } else {
            data.len().next_multiple_of(4)
        };
        archive.extend_from_slice(data);
        archive.resize(archive.len().next_multiple_of(16), 0);
        directory.push((*name, length as u32, offset as u32));
    }
    let size = u32::try_from(archive.len()).map_err(|_| Error::TooLarge)?;

    // Entries of the same name: the new one is first.
    directory.rotate_left(kept);
    directory.sort_by_key(|&(name, ..)| name);
    archive[..16].copy_from_slice(MAGIC);
    archive[16..20].copy_from_slice(&size.to_le_bytes());
    archive[20..22].copy_from_slice(&(HEADER_SIZE as u16).to_le_bytes());
    archive[22..24].copy_from_slice(&count.to_le_bytes());
    let entries = archive[HEADER_SIZE..].chunks_mut(ENTRY_SIZE);
    for (entry, (name, length, offset)) in entries.zip(directory) {
        entry[..24].copy_from_slice(&name);
        entry[24..28].copy_from_slice(&length.to_le_bytes());
        entry[28..].copy_from_slice(&offset.to_le_bytes());
    }
    Ok(archive)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cut() {
        assert_eq!(&file_name("ball", "Pal")[..8], b"ballPal\0");
        assert_eq!(
            &file_name("abcdefghijklmnopqrstuvwxyz", "Tiles"),
            b"abcdefghijklmnopqrstuTil"
        );
    }

    #[test]
    fn layout() {
        let files = [
            (file_name("b", "Tiles"), &[1, 2, 3][..]),
            (file_name("a", "Pal"), &[4; 16][..]),
        ];
        let archive = write(&files, &[]).unwrap();
        assert_eq!(archive.len(), 128);
        assert_eq!(&archive[..16], MAGIC);
        assert_eq!(
            archive[16..32],
            [128, 0, 0, 0, 32, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(&archive[32..36], b"aPal");
        assert_eq!(archive[56..64], [16, 0, 0, 0, 112, 0, 0, 0]);
        assert_eq!(&archive[64..70], b"bTiles");
        assert_eq!(archive[88..96], [4, 0, 0, 0, 96, 0, 0, 0]);
        assert_eq!(archive[96..100], [1, 2, 3, 0]);
        assert_eq!(archive[112..], [4; 16]);
    }

    #[test]
    fn replaces_files_of_the_same_name() {
        let (a, b, c) = (file_name("a", ""), file_name("b", ""), file_name("c", ""));
        let old = write(&[(a, &[1; 4]), (b, &[2; 20])], &[]).unwrap();
        let archive = write(&[(a, &[3; 8]), (c, &[4; 4])], &old).unwrap();
        let files = read(&archive).unwrap().unwrap();
        assert_eq!(files, [(a, &[3; 8][..]), (b, &[2; 20]), (c, &[4; 4])]);
    }

    #[test]
    fn something_else_is_overwritten() {
        let files = [(file_name("a", ""), &[1; 4][..])];
        let archive = write(&files, &[]).unwrap();
        assert_eq!(write(&files, b"text").unwrap(), archive);
        assert_eq!(write(&files, &[0; 100]).unwrap(), archive);
    }

    #[test]
    fn a_damaged_archive_is_an_error() {
        let files = [(file_name("a", ""), &[1; 4][..])];
        let archive = write(&files, &[]).unwrap();
        assert_eq!(write(&files, &archive[..40]), Err(Error::Damaged));
        assert_eq!(write(&files, &archive[..65]), Err(Error::Damaged));
    }
}
