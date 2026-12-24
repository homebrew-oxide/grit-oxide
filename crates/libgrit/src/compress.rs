// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Compression for the BIOS of Game Boy Advance and Nintendo DS.
//!
//! Compressed data starts with a word that has the type in the lowest byte and
//! the size of the data above it. LZ77 is not here, see [`Host::lz77`].
//!
//! [`Host::lz77`]: crate::Host::lz77

use crate::huffman;

const TAG_STORED: u8 = 0x00;
const TAG_LZ77: u8 = 0x10;
const TAG_HUFFMAN_4: u8 = 0x24;
const TAG_HUFFMAN_8: u8 = 0x28;
const TAG_RLE: u8 = 0x30;

/// How data is compressed.
#[doc(alias = "EGritCompression")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compression {
    #[default]
    Off,
    Lz77,
    Huffman,
    Rle,
    /// Not compressed, but with the word in front.
    Header,
}

impl Compression {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Lz77,
        Self::Huffman,
        Self::Rle,
        Self::Header,
    ];

    /// The name in the comments of the output.
    #[doc(alias = "c_cprsNames")]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "not",
            Self::Lz77 => "lz77",
            Self::Huffman => "huf",
            Self::Rle => "rle",
            Self::Header => "fake",
        }
    }
}

/// Starts compressed data. The word has no room for 16 MiB and more.
#[doc(alias = "cprs_create_header")]
fn header(tag: u8, size: usize) -> Option<Vec<u8>> {
    let size = u32::try_from(size).ok().filter(|size| size >> 24 == 0)?;
    Some((size << 8 | u32::from(tag)).to_le_bytes().to_vec())
}

/// Puts the word in front of the data.
#[doc(alias = "fake_compress")]
pub fn store(data: &[u8]) -> Option<Vec<u8>> {
    let mut packed = header(TAG_STORED, data.len())?;
    packed.extend_from_slice(data);
    Some(pad(packed))
}

/// Run length encoding.
#[doc(alias = "rle8gba_compress")]
pub fn rle(data: &[u8]) -> Option<Vec<u8>> {
    let mut packed = header(TAG_RLE, data.len())?;
    if data.is_empty() {
        return Some(packed);
    }
    let literals = |packed: &mut Vec<u8>, bytes: &[u8]| {
        packed.push((bytes.len() - 1) as u8);
        packed.extend_from_slice(bytes);
    };

    // The data before `at` ends with `run` equal bytes. In front of them are
    // `waiting - 1` bytes that are not written yet.
    let (mut run, mut waiting) = (1, 1);
    for at in 1..=data.len() {
        let end = at == data.len();
        if run < 3 && (waiting + run > 0x80 || end) {
            literals(&mut packed, &data[at + 1 - waiting - run..at]);
            (run, waiting) = (1, 1);
        } else if !end && run < 0x82 && data[at] == data[at - 1] {
            run += 1;
            if run == 3 && waiting > 1 {
                literals(&mut packed, &data[at - 1 - waiting..at - 2]);
                waiting = 1;
            }
        } else {
            if run >= 3 {
                packed.extend([0x80 | (run - 3) as u8, data[at - 1]]);
                (run, waiting) = (1, 0);
            }
            waiting += run;
            run = 1;
        }
    }
    Some(pad(packed))
}

/// Huffman encoding with units of 4 or 8 bits, whichever is smaller. Returns
/// `None` for empty data, which has no tree.
#[doc(alias = "huffgba_compress")]
pub fn huffman(data: &[u8]) -> Option<Vec<u8>> {
    let pack = |tag, small| {
        let mut packed = header(tag, data.len())?;
        huffman::encode(data, small, &mut packed)?;
        Some(packed)
    };
    let small = pack(TAG_HUFFMAN_4, true)?;
    let large = pack(TAG_HUFFMAN_8, false)?;
    Some(if small.len() < large.len() {
        small
    } else {
        large
    })
}

fn pad(mut data: Vec<u8>) -> Vec<u8> {
    data.resize(data.len().next_multiple_of(4), 0);
    data
}

/// Unpacks data of every type. Returns `None` if it is damaged.
#[doc(alias = "cprs_decompress")]
pub fn unpack(packed: &[u8]) -> Option<Vec<u8>> {
    let (header, packed) = packed.split_first_chunk::<4>()?;
    let header = u32::from_le_bytes(*header);
    let (tag, size) = (header as u8, (header >> 8) as usize);
    match tag {
        TAG_STORED => packed.get(..size).map(<[u8]>::to_vec),
        TAG_LZ77 => unpack_lz77(packed, size),
        TAG_HUFFMAN_4 | TAG_HUFFMAN_8 => huffman::decode(packed, size, tag == TAG_HUFFMAN_4),
        TAG_RLE => unpack_rle(packed, size),
        _ => None,
    }
}

#[doc(alias = "lz77gba_decompress")]
fn unpack_lz77(packed: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut input = packed.iter().copied();
    let mut data = Vec::new();
    while data.len() < size {
        let flags = input.next()?;
        for bit in (0..8).rev() {
            if data.len() >= size {
                break;
            }
            let byte = input.next()?;
            if flags >> bit & 1 == 0 {
                data.push(byte);
                continue;
            }
            let distance = (usize::from(byte & 15) << 8 | usize::from(input.next()?)) + 1;
            let start = data.len().checked_sub(distance)?;
            for at in start..start + usize::from(byte >> 4) + 3 {
                data.push(data[at]);
            }
        }
    }
    data.truncate(size);
    Some(data)
}

#[doc(alias = "rle8gba_decompress")]
fn unpack_rle(mut packed: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    while data.len() < size {
        let (&flag, rest) = packed.split_first()?;
        if flag & 0x80 != 0 {
            let (&byte, rest) = rest.split_first()?;
            data.resize(data.len() + usize::from(flag & 0x7F) + 3, byte);
            packed = rest;
        } else {
            let (bytes, rest) = rest.split_at_checked(usize::from(flag) + 1)?;
            data.extend_from_slice(bytes);
            packed = rest;
        }
    }
    data.truncate(size);
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(length: usize, mask: u32) -> Vec<u8> {
        let mut state = 1_u32;
        let mut next = || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16 & mask) as u8
        };
        (0..length).map(|_| next()).collect()
    }

    #[test]
    fn stored_data_has_a_header() {
        assert_eq!(store(&[1, 2, 3]).unwrap(), [0, 3, 0, 0, 1, 2, 3, 0]);
        assert_eq!(store(&vec![0; 1 << 24]), None);
    }

    #[test]
    fn rle_output() {
        assert_eq!(rle(&[]).unwrap(), [0x30, 0, 0, 0]);
        assert_eq!(rle(&[5]).unwrap(), [0x30, 1, 0, 0, 0, 5, 0, 0]);
        assert_eq!(
            rle(&[1, 2, 2, 2, 2, 3]).unwrap(),
            [0x30, 6, 0, 0, 0, 1, 0x81, 2, 0, 3, 0, 0]
        );
    }

    #[test]
    fn unpacks_to_the_same_data() {
        let samples = [
            vec![7; 1000],
            vec![0],
            noise(1, 255),
            noise(300, 1),
            noise(1000, 3),
            noise(5000, 255),
            (0..=255).collect(),
        ];
        for data in samples {
            for packed in [store(&data), rle(&data), huffman(&data)] {
                let packed = packed.unwrap();
                assert_eq!(packed.len() % 4, 0);
                assert_eq!(unpack(&packed).unwrap(), data);
            }
        }
    }

    #[test]
    fn unpacks_lz77() {
        let packed = [0x10, 24, 0, 0, 0x30, 7, 7, 0xF0, 1, 0x10, 13, 0];
        assert_eq!(unpack(&packed).unwrap(), [7; 24]);
    }

    #[test]
    fn damaged_data() {
        assert_eq!(unpack(&[0x10, 9]), None);
        assert_eq!(unpack(&[0x10, 9, 0, 0, 0x80, 0, 0]), None);
        assert_eq!(unpack(&[0x30, 9, 0, 0, 0x04, 0]), None);
        assert_eq!(unpack(&[0x28, 9, 0, 0, 0xFF, 0]), None);
        assert_eq!(unpack(&[0x99, 0, 0, 0]), None);
        for length in [5, 300, 515, 520] {
            let packed = huffman(&noise(1000, 63)).unwrap();
            assert_eq!(unpack(&packed[..length]), None);
        }
    }
}
