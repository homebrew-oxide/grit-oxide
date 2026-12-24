// SPDX-License-Identifier: MIT
// Copyright (c) 2009-2016 by the contributors listed in CREDITS.TXT of
// the LLVM Compiler Infrastructure (libc++, include/algorithm)

//! The unstable sort of libc++ up to version 13, for elements that are not
//! trivial to copy.
//!
//! The order of equal nodes decides about the shape of a Huffman tree. The same
//! output as grit needs the same order.

/// Longest slice for a plain insertion sort.
const INSERTION_LIMIT: usize = 6;
/// Elements that [`finish`] moves before it gives up.
const MOVE_LIMIT: usize = 8;

pub fn sort<T>(mut items: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    loop {
        if items.len() <= INSERTION_LIMIT {
            finish(items, less, usize::MAX);
            return;
        }
        let (middle, swaps) = match partition(items, less) {
            Partition::Sorted => return,
            Partition::EqualFront(count) => {
                items = &mut items[count..];
                continue;
            }
            Partition::Around { middle, swaps } => (middle, swaps),
        };

        let (low, high) = items.split_at_mut(middle);
        let high = &mut high[1..];
        if swaps == 0 {
            // It may be sorted already.
            let low_done = finish(low, less, MOVE_LIMIT);
            let high_done = finish(high, less, MOVE_LIMIT);
            match (low_done, high_done) {
                (true, true) => return,
                (false, true) => {
                    items = low;
                    continue;
                }
                (true, false) => {
                    items = high;
                    continue;
                }
                (false, false) => {}
            }
        }
        if low.len() < high.len() + 1 {
            sort(low, less);
            items = high;
        } else {
            sort(high, less);
            items = low;
        }
    }
}

enum Partition {
    Sorted,
    /// The first elements are the smallest ones and equal.
    EqualFront(usize),
    /// Everything before `middle` is smaller, nothing behind it is.
    Around {
        middle: usize,
        swaps: usize,
    },
}

fn partition<T>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) -> Partition {
    let last = items.len() - 1;
    let mut pivot = items.len() / 2;
    let mut swaps = if items.len() >= 1000 {
        let quarter = pivot / 2;
        sort_few(items, &[0, quarter, pivot, pivot + quarter, last], less)
    } else {
        sort_few(items, &[0, pivot, last], less)
    };

    let (mut low, mut high) = (0, last);
    if !less(&items[0], &items[pivot]) {
        // The first element is equal to the pivot. Find a smaller one for it.
        loop {
            high -= 1;
            if high == 0 {
                return equal_front(items, less);
            }
            if less(&items[high], &items[pivot]) {
                items.swap(0, high);
                swaps += 1;
                break;
            }
        }
    }
    low += 1;
    if low < high {
        loop {
            while less(&items[low], &items[pivot]) {
                low += 1;
            }
            high -= 1;
            while !less(&items[high], &items[pivot]) {
                high -= 1;
            }
            if low > high {
                break;
            }
            items.swap(low, high);
            swaps += 1;
            if pivot == low {
                pivot = high;
            }
            low += 1;
        }
    }
    if low != pivot && less(&items[pivot], &items[low]) {
        items.swap(low, pivot);
        swaps += 1;
    }
    Partition::Around { middle: low, swaps }
}

/// No element is smaller than the first one. Moves all equal ones to it.
fn equal_front<T>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) -> Partition {
    let (mut low, mut high) = (1, items.len() - 1);
    if !less(&items[0], &items[high]) {
        loop {
            if low == high {
                return Partition::Sorted;
            }
            low += 1;
            if less(&items[0], &items[low - 1]) {
                items.swap(low - 1, high);
                break;
            }
        }
    }
    if low == high {
        return Partition::Sorted;
    }
    loop {
        while !less(&items[0], &items[low]) {
            low += 1;
        }
        high -= 1;
        while less(&items[0], &items[high]) {
            high -= 1;
        }
        if low >= high {
            return Partition::EqualFront(low);
        }
        items.swap(low, high);
        low += 1;
    }
}

/// Sorts up to five elements at the given places. Returns the number of swaps.
fn sort_few<T>(items: &mut [T], at: &[usize], less: &impl Fn(&T, &T) -> bool) -> usize {
    let mut swaps = 0;
    if let &[x, y, z, ..] = at {
        if less(&items[y], &items[x]) {
            swaps = 1;
            if less(&items[z], &items[y]) {
                items.swap(x, z);
            } else {
                items.swap(x, y);
                if less(&items[z], &items[y]) {
                    items.swap(y, z);
                    swaps = 2;
                }
            }
        } else if less(&items[z], &items[y]) {
            items.swap(y, z);
            swaps = 1;
            if less(&items[y], &items[x]) {
                items.swap(x, y);
                swaps = 2;
            }
        }
    } else if let &[x, y] = at
        && less(&items[y], &items[x])
    {
        items.swap(x, y);
    }
    for end in 3..at.len() {
        for pair in at[..=end].windows(2).rev() {
            if !less(&items[pair[1]], &items[pair[0]]) {
                break;
            }
            items.swap(pair[0], pair[1]);
            swaps += 1;
        }
    }
    swaps
}

/// Insertion sort. Returns `false` if it gave up after moving `limit` elements.
fn finish<T>(items: &mut [T], less: &impl Fn(&T, &T) -> bool, limit: usize) -> bool {
    if items.len() <= 5 {
        sort_few(items, &[0, 1, 2, 3, 4][..items.len()], less);
        return true;
    }
    sort_few(items, &[0, 1, 2], less);
    let mut moved = 0;
    for index in 3..items.len() {
        let mut at = index;
        while at > 0 && less(&items[at], &items[at - 1]) {
            items.swap(at, at - 1);
            at -= 1;
        }
        if at != index {
            moved += 1;
            if moved == limit {
                return index + 1 == items.len();
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_everything() {
        let mut state = 1_u32;
        for length in [0, 1, 2, 3, 4, 5, 6, 7, 8, 20, 100, 256, 999, 1000, 1500] {
            for range in [1, 2, 5, 1000] {
                let mut items: Vec<u32> = (0..length)
                    .map(|_| {
                        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        (state >> 16) % range
                    })
                    .collect();
                let mut expected = items.clone();
                expected.sort_unstable();
                for _ in 0..2 {
                    sort(&mut items, &|a, b| a < b);
                    assert_eq!(items, expected);
                }
                items.reverse();
                sort(&mut items, &|a, b| a < b);
                assert_eq!(items, expected);
            }
        }
    }

    #[test]
    fn equal_elements_change_places() {
        let mut items: Vec<(u32, u32)> = [1, 0, 1, 0, 1, 0, 1, 0].into_iter().zip(0..).collect();
        sort(&mut items, &|a, b| a.0 < b.0);
        let order: Vec<u32> = items.iter().map(|item| item.1).collect();
        assert_eq!(order[4..].iter().sum::<u32>(), 12);
        assert_ne!(order, [1, 3, 5, 7, 0, 2, 4, 6]);
    }
}
