// SPDX-License-Identifier: GPL-2.0-only
// Original code by Haruhiko Okumura, 4/6/1989.
// Changed by Damian Yerrick, 2002, and J Vijn, 2005.

//! LZ77 compression for the BIOS of Game Boy Advance and Nintendo DS.
//!
//! The result is safe to unpack into video memory, which can not be written in
//! single bytes: no match starts at the byte right before the current one.

#![forbid(unsafe_code)]

use std::fmt;

/// Size of the window in which matches are found.
const RING: usize = 4096;
/// The longest match.
const FRAME: usize = 18;
/// A match must be longer than this.
const THRESHOLD: usize = 2;
/// Marks the end of a branch, and the node above a root.
const NIL: usize = RING;
/// The first byte of compressed data.
const TAG: u8 = 0x10;

/// The compressor.
///
/// Matches are found in binary trees, one for each value of the first byte.
/// Comparisons at the end of the data see what is behind it in the window.
/// That can be from the previous data, and it decides between matches of equal
/// length. To get the same bytes as the original, compress all parts of a
/// conversion with the same compressor.
pub struct Compressor {
    /// The window. Its first bytes are repeated at the end, so that a string
    /// that wraps around is in one piece.
    window: Vec<u8>,
    left: Vec<usize>,
    /// Entries behind the window are the roots of the trees.
    right: Vec<usize>,
    parent: Vec<usize>,
    match_position: usize,
    match_length: usize,
}

impl fmt::Debug for Compressor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Compressor").finish_non_exhaustive()
    }
}

impl Default for Compressor {
    fn default() -> Self {
        Self::new()
    }
}

impl Compressor {
    pub fn new() -> Self {
        Self {
            window: vec![0; RING + FRAME - 1],
            left: vec![NIL; RING + 1],
            right: vec![NIL; RING + 257],
            parent: vec![NIL; RING + 1],
            match_position: 0,
            match_length: 0,
        }
    }

    /// Compresses `source` and puts the header in front. The length of the
    /// result is a multiple of four.
    ///
    /// Returns `None` for 16 MiB and more, which the header can not hold.
    #[doc(alias = "lz77gba_compress")]
    pub fn compress(&mut self, source: &[u8]) -> Option<Vec<u8>> {
        let size = u32::try_from(source.len())
            .ok()
            .filter(|size| size >> 24 == 0)?;
        let mut packed = Vec::with_capacity(source.len() + source.len() / 8 + 16);
        packed.extend((size << 8 | u32::from(TAG)).to_le_bytes());
        if !source.is_empty() {
            self.run(source, &mut packed);
        }
        packed.resize(packed.len().next_multiple_of(4), 0);
        Some(packed)
    }

    fn run(&mut self, source: &[u8], packed: &mut Vec<u8>) {
        self.right[RING + 1..].fill(NIL);
        self.parent.fill(NIL);

        // `tail` leaves the window while `head` is compressed.
        let (mut tail, mut head) = (0, RING - FRAME);
        self.window[..head].fill(0);
        let (first, rest) = source.split_at(source.len().min(FRAME));
        self.window[head..head + first.len()].copy_from_slice(first);
        let mut ahead = first.len();
        let mut input = rest.iter();
        self.insert(head);

        // Eight units share a byte of flags in front of them.
        let mut units = Vec::with_capacity(17);
        units.push(0);
        let mut flag = 0x80;
        while ahead > 0 {
            let mut length = self.match_length.min(ahead);
            if length <= THRESHOLD {
                length = 1;
                units.push(self.window[head]);
            } else {
                units[0] |= flag;
                let distance = (head.wrapping_sub(self.match_position) & (RING - 1)) - 1;
                units.push((distance >> 8) as u8 | ((length - THRESHOLD - 1) << 4) as u8);
                units.push(distance as u8);
            }
            flag >>= 1;
            if flag == 0 {
                packed.append(&mut units);
                units.push(0);
                flag = 0x80;
            }

            for _ in 0..length {
                self.delete(tail);
                match input.next() {
                    Some(&byte) => {
                        self.window[tail] = byte;
                        if tail < FRAME - 1 {
                            self.window[tail + RING] = byte;
                        }
                    }
                    None => ahead -= 1,
                }
                tail = (tail + 1) % RING;
                head = (head + 1) % RING;
                if ahead > 0 {
                    self.insert(head);
                }
            }
        }
        if units.len() > 1 {
            packed.append(&mut units);
        }
    }

    /// Adds the string at `node` to its tree and finds the longest match for
    /// it. A match of full length takes the place of the older string.
    fn insert(&mut self, node: usize) {
        self.left[node] = NIL;
        self.right[node] = NIL;
        self.match_length = 0;
        let mut at = RING + 1 + usize::from(self.window[node]);
        let mut greater = true;
        loop {
            let branch = if greater {
                &mut self.right
            } else {
                &mut self.left
            };
            if branch[at] == NIL {
                branch[at] = node;
                self.parent[node] = at;
                return;
            }
            at = branch[at];

            let key = &self.window[node..node + FRAME];
            let other = &self.window[at..at + FRAME];
            let same = (1..FRAME).find(|&index| key[index] != other[index]);
            if let Some(index) = same {
                greater = key[index] > other[index];
            }
            let length = same.unwrap_or(FRAME);
            if length > self.match_length {
                // The byte right before is not in video memory yet.
                if at != node.wrapping_sub(1) % RING {
                    self.match_length = length;
                    self.match_position = at;
                }
                if self.match_length >= FRAME {
                    break;
                }
            }
            if same.is_none() {
                greater = true;
            }
        }

        let (parent, left, right) = (self.parent[at], self.left[at], self.right[at]);
        self.parent[node] = parent;
        self.left[node] = left;
        self.right[node] = right;
        self.parent[left] = node;
        self.parent[right] = node;
        self.replace_child(parent, at, node);
        self.parent[at] = NIL;
    }

    fn delete(&mut self, node: usize) {
        if self.parent[node] == NIL {
            return;
        }
        let (left, right) = (self.left[node], self.right[node]);
        let next = if right == NIL {
            left
        } else if left == NIL {
            right
        } else {
            let mut next = left;
            if self.right[next] != NIL {
                while self.right[next] != NIL {
                    next = self.right[next];
                }
                let (above, below) = (self.parent[next], self.left[next]);
                self.right[above] = below;
                self.parent[below] = above;
                self.left[next] = left;
                self.parent[left] = next;
            }
            self.right[next] = right;
            self.parent[right] = next;
            next
        };
        let parent = self.parent[node];
        self.parent[next] = parent;
        self.replace_child(parent, node, next);
        self.parent[node] = NIL;
    }

    fn replace_child(&mut self, parent: usize, old: usize, new: usize) {
        if self.right[parent] == old {
            self.right[parent] = new;
        } else {
            self.left[parent] = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(packed: &[u8]) -> Vec<u8> {
        let size = u32::from_le_bytes(packed[..4].try_into().unwrap()) >> 8;
        let (mut input, mut data) = (packed[4..].iter().copied(), Vec::new());
        while data.len() < size as usize {
            let flags = input.next().unwrap();
            for bit in (0..8).rev() {
                if data.len() == size as usize {
                    break;
                }
                let byte = input.next().unwrap();
                if flags >> bit & 1 == 0 {
                    data.push(byte);
                    continue;
                }
                let distance = usize::from(byte & 15) << 8 | usize::from(input.next().unwrap());
                assert!(distance > 0, "not safe for video memory");
                for _ in 0..usize::from(byte >> 4) + THRESHOLD + 1 {
                    data.push(data[data.len() - distance - 1]);
                }
            }
        }
        data
    }

    fn noise(length: usize, mask: u32) -> Vec<u8> {
        let mut state = 1_u32;
        let mut next = || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16 & mask) as u8
        };
        (0..length).map(|_| next()).collect()
    }

    #[test]
    fn repeats_become_matches() {
        let packed = Compressor::new().compress(&[7; 24]).unwrap();
        assert_eq!(packed, [0x10, 24, 0, 0, 0x30, 7, 7, 0xF0, 1, 0x10, 13, 0]);
    }

    #[test]
    fn empty_data_has_only_a_header() {
        assert_eq!(Compressor::new().compress(&[]).unwrap(), [0x10, 0, 0, 0]);
    }

    #[test]
    fn unpacks_to_the_same_data() {
        let mut compressor = Compressor::new();
        for (length, mask) in [(1, 255), (17, 1), (18, 0), (19, 3), (5000, 1), (20_000, 7)] {
            let data = noise(length, mask);
            let packed = compressor.compress(&data).unwrap();
            assert_eq!(packed.len() % 4, 0);
            assert_eq!(unpack(&packed), data);
        }
    }

    #[test]
    fn sixteen_megabytes_are_too_much() {
        assert_eq!(Compressor::new().compress(&vec![0; 1 << 24]), None);
    }
}
