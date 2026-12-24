// SPDX-License-Identifier: MIT
// Copyright (c) 2022 Michael Theall

//! Huffman encoding in the format of the BIOS.

use std::collections::VecDeque;

use crate::sort::sort;

/// Bytes for the tree in front of the data. grit always uses the largest size.
const TREE_SIZE: usize = 512;
/// The children of a node are at most this many pairs behind it.
const MAX_OFFSET: u8 = 0x3F;
const LEFT_IS_DATA: u8 = 0x80;
const RIGHT_IS_DATA: u8 = 0x40;

struct Node {
    children: Option<[usize; 2]>,
    count: usize,
    leaves: usize,
    /// The data of a leaf. In other nodes the distance to the children.
    value: u8,
}

struct Tree {
    nodes: Vec<Node>,
    root: usize,
}

impl Tree {
    /// `None` for empty data.
    fn new(units: impl Iterator<Item = u8>) -> Option<Self> {
        let mut histogram = [0_usize; 256];
        for unit in units {
            histogram[usize::from(unit)] += 1;
        }
        let leaf = |(value, count)| Node {
            children: None,
            count,
            leaves: 1,
            value,
        };
        let used = (0..=255).zip(histogram).filter(|&(_, count)| count > 0);
        let mut tree = Self {
            nodes: used.map(leaf).collect(),
            root: 0,
        };

        let mut open: Vec<usize> = (0..tree.nodes.len()).collect();
        while open.len() > 1 {
            let key = |node: usize| (tree.nodes[node].count, tree.nodes[node].value);
            sort(&mut open, &|&a, &b| key(a) < key(b));
            open[0] = tree.join(open[0], open[1]);
            open.swap_remove(1);
        }
        tree.root = *open.first()?;
        if tree.nodes[tree.root].children.is_none() {
            tree.nodes.push(leaf((0, 0)));
            tree.root = tree.join(tree.root, 1);
        }
        Some(tree)
    }

    fn join(&mut self, left: usize, right: usize) -> usize {
        self.nodes.push(Node {
            children: Some([left, right]),
            count: self.nodes[left].count + self.nodes[right].count,
            leaves: self.nodes[left].leaves + self.nodes[right].leaves,
            value: 0,
        });
        self.nodes.len() - 1
    }

    fn is_leaf(&self, node: usize) -> bool {
        self.nodes[node].children.is_none()
    }

    /// The bits and their number for each unit.
    fn codes(&self) -> [(u64, u32); 256] {
        let mut codes = [(0, 0); 256];
        let mut open = vec![(self.root, 0, 0)];
        while let Some((node, code, length)) = open.pop() {
            match self.nodes[node].children {
                Some([left, right]) => {
                    open.push((right, code << 1 | 1, length + 1));
                    open.push((left, code << 1, length + 1));
                }
                None => codes[usize::from(self.nodes[node].value)] = (code, length),
            }
        }
        codes
    }

    /// Finds a place for each node below `node`, the first two at `next`.
    #[doc(alias = "serializeTree")]
    fn place(&mut self, places: &mut [usize], node: usize, mut next: usize) {
        let Some([left, right]) = self.nodes[node].children else {
            return;
        };
        if self.nodes[node].leaves > 0x40 {
            // Breadth first would put the children too far away.
            (places[next], places[next + 1]) = (left, right);
            let (small, large) = if self.nodes[right].leaves < self.nodes[left].leaves {
                (right, left)
            } else {
                (left, right)
            };
            let leaves = self.nodes[small].leaves;
            if !self.is_leaf(small) {
                self.nodes[small].value = 0;
                self.place(places, small, next + 2);
            }
            if !self.is_leaf(large) {
                self.nodes[large].value = (leaves - 1) as u8;
                self.place(places, large, next + 2 * leaves);
            }
            return;
        }

        let mut queue = VecDeque::from([left, right]);
        while let Some(node) = queue.pop_front() {
            places[next] = node;
            next += 1;
            if let Some(children) = self.nodes[node].children {
                self.nodes[node].value = (queue.len() / 2) as u8;
                queue.extend(children);
            }
        }
    }

    /// Moves children that are still too far away from their parent.
    #[doc(alias = "fixupTree")]
    fn move_closer(&mut self, places: &mut [usize]) {
        let mut at = 1;
        while at < places.len() {
            let value = self.nodes[places[at]].value;
            if self.is_leaf(places[at]) || value <= MAX_OFFSET {
                at += 1;
                continue;
            }
            let mut shift = usize::from(value - MAX_OFFSET);
            let sibling = places[at - 1];
            if at % 2 == 1 && !self.is_leaf(sibling) && self.nodes[sibling].value == MAX_OFFSET {
                // The children of the left sibling would get too far away.
                // Move them first.
                at -= 1;
                shift = 1;
            }

            let end = at / 2 + 1 + usize::from(self.nodes[places[at]].value);
            let begin = end - shift;
            places[2 * begin..2 * end + 2].rotate_right(2);

            self.nodes[places[at]].value -= shift as u8;
            for index in at + 1..2 * begin {
                let target = self.target(places, index);
                if target.is_some_and(|target| (begin..end).contains(&target)) {
                    self.nodes[places[index]].value += 1;
                }
            }
            for index in [2 * begin, 2 * begin + 1] {
                if !self.is_leaf(places[index]) {
                    self.nodes[places[index]].value += shift as u8;
                }
            }
            for index in 2 * begin + 2..2 * end + 2 {
                if self
                    .target(places, index)
                    .is_some_and(|target| target > end)
                {
                    self.nodes[places[index]].value -= 1;
                }
            }
            at += 1;
        }
    }

    /// The pair with the children of the node at a place.
    fn target(&self, places: &[usize], index: usize) -> Option<usize> {
        let node = &self.nodes[places[index]];
        node.children?;
        Some(index / 2 + 1 + usize::from(node.value))
    }

    #[doc(alias = "encodeTree")]
    fn encode(&mut self) -> Vec<u8> {
        // The first byte is the size of the tree and has no node.
        let mut places = vec![self.root; self.nodes.len() + 1];
        self.place(&mut places, self.root, 2);
        self.move_closer(&mut places);

        let nodes = places[1..].iter().map(|&place| {
            let node = &self.nodes[place];
            let mut byte = node.value;
            if let Some([left, right]) = node.children {
                if self.is_leaf(left) {
                    byte |= LEFT_IS_DATA;
                }
                if self.is_leaf(right) {
                    byte |= RIGHT_IS_DATA;
                }
            }
            byte
        });
        let size = (TREE_SIZE / 2 - 1) as u8;
        let mut bytes: Vec<u8> = std::iter::once(size).chain(nodes).collect();
        bytes.resize(TREE_SIZE, 0);
        bytes
    }
}

/// Splits bytes into units of 4 bits, the lower half first, or 8 bits.
fn units(data: &[u8], small: bool) -> impl Iterator<Item = u8> {
    data.iter().flat_map(move |&byte| {
        let (first, second) = if small {
            (byte & 15, Some(byte >> 4))
        } else {
            (byte, None)
        };
        std::iter::once(first).chain(second)
    })
}

/// Appends the tree and the encoded data. Returns `None` if there is no data.
#[doc(alias = "huffEncode")]
pub fn encode(data: &[u8], small: bool, packed: &mut Vec<u8>) -> Option<()> {
    let mut tree = Tree::new(units(data, small))?;
    let codes = tree.codes();
    packed.extend(tree.encode());

    let (mut word, mut free) = (0_u32, 32);
    for unit in units(data, small) {
        let (code, length) = codes[usize::from(unit)];
        for bit in (0..length).rev() {
            free -= 1;
            word |= ((code >> bit & 1) as u32) << free;
            if free == 0 {
                packed.extend(word.to_le_bytes());
                (word, free) = (0, 32);
            }
        }
    }
    if free < 32 {
        packed.extend(word.to_le_bytes());
    }
    Some(())
}

/// Unpacks `size` bytes. Returns `None` if the data is damaged.
#[doc(alias = "huffDecode")]
pub fn decode(packed: &[u8], size: usize, small: bool) -> Option<Vec<u8>> {
    let (tree, words) = packed.split_at_checked((usize::from(*packed.first()?) + 1) * 2)?;
    let mut bits = words.as_chunks().0.iter().flat_map(|&word| {
        let word = u32::from_le_bytes(word);
        (0..32).rev().map(move |bit| (word >> bit & 1) as usize)
    });
    let mut next = || {
        let mut at = 1;
        loop {
            let (node, bit) = (*tree.get(at)?, bits.next()?);
            let is_data = node & [LEFT_IS_DATA, RIGHT_IS_DATA][bit] != 0;
            at = (at & !1) + usize::from(node & MAX_OFFSET) * 2 + 2 + bit;
            if is_data {
                return tree.get(at).copied();
            }
        }
    };
    let mut data = Vec::new();
    for _ in 0..size {
        data.push(if small {
            let low = next()? & 15;
            low | next()? << 4
        } else {
            next()?
        });
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Data where the number of each value depends on `weight`.
    fn weighted(values: usize, weight: impl Fn(usize) -> usize) -> Vec<u8> {
        (0..values)
            .flat_map(|value| std::iter::repeat_n((value * 77) as u8, weight(value)))
            .collect()
    }

    fn check(data: &[u8]) {
        for small in [false, true] {
            let mut packed = Vec::new();
            encode(data, small, &mut packed).unwrap();
            assert!(decode(&packed, data.len(), small).unwrap() == data);
        }
    }

    #[test]
    fn one_value() {
        let mut packed = Vec::new();
        encode(&[7, 7, 7], false, &mut packed).unwrap();
        assert_eq!(packed[..5], [0xFF, 0xC0, 7, 0, 0]);
        assert_eq!(packed[512..], [0; 4]);
        check(&[0; 40]);
    }

    #[test]
    fn four_values() {
        let mut packed = Vec::new();
        encode(&[1, 2, 2, 3, 3, 3, 4, 4, 4, 4], false, &mut packed).unwrap();
        assert_eq!(packed[..9], [0xFF, 0x80, 4, 0x40, 0xC0, 3, 1, 2, 0]);
        assert_eq!(packed[512..], 0x96FE_0000_u32.to_le_bytes());
    }

    #[test]
    fn all_shapes_of_trees() {
        for values in [2, 3, 65, 129, 140, 200, 256] {
            check(&weighted(values, |_| 1));
            check(&weighted(values, |value| value + 1));
            check(&weighted(values, |value| value % 7 + 1));
            check(&weighted(values, |value| 1 << (value % 11)));
            check(&weighted(values, |value| 1 + 3000 / (value + 1)));
            check(&weighted(values, |value| value * value % 97 * 5 + 1));
        }
    }

    #[test]
    fn long_codes() {
        let fibonacci = |value| (0..value).fold((1, 1), |(a, b), _| (b, a + b)).0;
        check(&weighted(18, fibonacci));
    }

    #[test]
    fn no_data() {
        assert_eq!(encode(&[], true, &mut Vec::new()), None);
    }
}
