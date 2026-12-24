// SPDX-License-Identifier: FreeImage OR GPL-2.0-only
// C implementation of Wu's color quantizer (v. 2) by Xiaolin Wu,
// see Graphics Gems vol. II, pp. 126-133.
// C++ version for FreeImage by Herve Drolon, July 2000 and March 2004.

//! Reduces the number of colors of an image with the method of Xiaolin Wu.
//!
//! The color space is cut into boxes with as little variance as possible. The
//! average of a box is a color of the palette.

#![forbid(unsafe_code)]

use std::ops::{AddAssign, Sub};

/// Steps of a color channel, and one more in front that stays empty.
const SIDE: usize = 33;

const fn index(red: usize, green: usize, blue: usize) -> usize {
    (red * SIDE + green) * SIDE + blue
}

/// Sums over the pixels of a part of the color space.
#[derive(Clone, Copy, Default)]
struct Moments {
    channels: [i32; 3],
    count: i32,
}

impl AddAssign for Moments {
    fn add_assign(&mut self, other: Self) {
        for (sum, value) in self.channels.iter_mut().zip(other.channels) {
            *sum = sum.wrapping_add(value);
        }
        self.count = self.count.wrapping_add(other.count);
    }
}

impl Sub for Moments {
    type Output = Self;

    fn sub(mut self, other: Self) -> Self {
        for (sum, value) in self.channels.iter_mut().zip(other.channels) {
            *sum = sum.wrapping_sub(value);
        }
        self.count = self.count.wrapping_sub(other.count);
        self
    }
}

impl Moments {
    /// The square of the sum of all colors, divided by their number.
    fn weight(self) -> f32 {
        let [red, green, blue] = self.channels.map(|sum| sum as f32);
        (red * red + green * green + blue * blue) / self.count as f32
    }
}

/// A box has the colors above `low`, up to and with `high`.
#[derive(Clone, Copy, Default)]
struct ColorBox {
    low: [usize; 3],
    high: [usize; 3],
}

impl ColorBox {
    fn is_one_cell(&self) -> bool {
        self.low
            .iter()
            .zip(self.high)
            .all(|(low, high)| high - low == 1)
    }

    /// The corners with their signs, for a sum over the box.
    fn corners(&self) -> [(bool, usize); 8] {
        let ([r0, g0, b0], [r1, g1, b1]) = (self.low, self.high);
        [
            (true, index(r1, g1, b1)),
            (false, index(r1, g1, b0)),
            (false, index(r1, g0, b1)),
            (true, index(r1, g0, b0)),
            (false, index(r0, g1, b1)),
            (true, index(r0, g1, b0)),
            (true, index(r0, g0, b1)),
            (false, index(r0, g0, b0)),
        ]
    }
}

/// Sums from the origin up to each cell of the color space.
struct Histogram {
    moments: Vec<Moments>,
    /// Sums of the squares of the colors.
    squares: Vec<f32>,
}

impl Histogram {
    fn new(pixels: &[[u8; 3]]) -> Self {
        let mut moments = vec![Moments::default(); SIDE * SIDE * SIDE];
        let mut squares = vec![0.0; SIDE * SIDE * SIDE];
        for &pixel in pixels {
            let cell = cell(pixel);
            moments[cell] += Moments {
                channels: pixel.map(i32::from),
                count: 1,
            };
            let square: u32 = pixel.iter().map(|&value| u32::from(value).pow(2)).sum();
            squares[cell] += square as f32;
        }

        for red in 1..SIDE {
            let mut area = [Moments::default(); SIDE];
            let mut area_squares = [0.0; SIDE];
            for green in 1..SIDE {
                let mut line = Moments::default();
                let mut line_squares = 0.0;
                for blue in 1..SIDE {
                    let cell = index(red, green, blue);
                    let below = index(red - 1, green, blue);
                    line += moments[cell];
                    line_squares += squares[cell];
                    area[blue] += line;
                    area_squares[blue] += line_squares;
                    moments[cell] = moments[below];
                    moments[cell] += area[blue];
                    squares[cell] = squares[below] + area_squares[blue];
                }
            }
        }
        Self { moments, squares }
    }

    fn sum(&self, cube: &ColorBox) -> Moments {
        let mut sum = Moments::default();
        for (plus, corner) in cube.corners() {
            if plus {
                sum += self.moments[corner];
            } else {
                sum = sum - self.moments[corner];
            }
        }
        sum
    }

    /// The variance of a box, multiplied with the number of its pixels.
    fn variance(&self, cube: &ColorBox) -> f32 {
        if cube.is_one_cell() {
            return 0.0;
        }
        let squares = cube.corners().iter().fold(0.0, |sum, &(plus, corner)| {
            if plus {
                sum + self.squares[corner]
            } else {
                sum - self.squares[corner]
            }
        });
        squares - self.sum(cube).weight()
    }

    /// The best place to cut a box along an axis, and how good it is.
    fn best_cut(&self, cube: &ColorBox, axis: usize, whole: Moments) -> (f32, Option<usize>) {
        let mut best = (0.0, None);
        for at in cube.low[axis] + 1..cube.high[axis] {
            let mut part = *cube;
            part.high[axis] = at;
            let lower = self.sum(&part);
            let upper = whole - lower;
            if lower.count == 0 || upper.count == 0 {
                continue;
            }
            let weight = lower.weight() + upper.weight();
            if weight > best.0 {
                best = (weight, Some(at));
            }
        }
        best
    }

    /// Cuts a box in two. The upper part is returned.
    fn cut(&self, cube: &mut ColorBox) -> Option<ColorBox> {
        let whole = self.sum(cube);
        let [red, green, blue] = [0, 1, 2].map(|axis| self.best_cut(cube, axis, whole));
        let (axis, at) = if red.0 >= green.0 && red.0 >= blue.0 {
            (0, red.1)
        } else if green.0 >= red.0 && green.0 >= blue.0 {
            (1, green.1)
        } else {
            (2, blue.1)
        };
        let at = at?;
        let mut upper = *cube;
        upper.low[axis] = at;
        cube.high[axis] = at;
        Some(upper)
    }
}

fn cell(pixel: [u8; 3]) -> usize {
    let [red, green, blue] = pixel.map(|value| usize::from(value / 8) + 1);
    index(red, green, blue)
}

/// Reduces an image to at most `colors` colors, which is limited to 256.
///
/// Pixels and colors are red, green and blue. Returns an index for each pixel,
/// and the palette.
#[doc(alias = "dibWuQuantizer")]
pub fn quantize(pixels: &[[u8; 3]], colors: usize) -> (Vec<u8>, Vec<[u8; 3]>) {
    let histogram = Histogram::new(pixels);
    let mut cubes = vec![ColorBox {
        low: [0; 3],
        high: [SIDE - 1; 3],
    }];
    let mut variances = vec![0.0];
    let mut next = 0;
    while cubes.len() < colors.min(256) {
        if let Some(upper) = histogram.cut(&mut cubes[next]) {
            variances[next] = histogram.variance(&cubes[next]);
            variances.push(histogram.variance(&upper));
            cubes.push(upper);
        } else {
            variances[next] = 0.0;
        }
        next = 0;
        for (index, &variance) in variances.iter().enumerate() {
            if variance > variances[next] {
                next = index;
            }
        }
        if variances[next] <= 0.0 {
            break;
        }
    }

    let mut labels = vec![0; SIDE * SIDE * SIDE];
    let mut palette = Vec::with_capacity(cubes.len());
    for (label, cube) in cubes.iter().enumerate() {
        for red in cube.low[0] + 1..=cube.high[0] {
            for green in cube.low[1] + 1..=cube.high[1] {
                let row = index(red, green, 0);
                labels[row + cube.low[2] + 1..=row + cube.high[2]].fill(label as u8);
            }
        }
        let sum = histogram.sum(cube);
        palette.push(match sum.count {
            0 => [0; 3],
            count => sum.channels.map(|channel| (channel / count) as u8),
        });
    }
    let indices = pixels.iter().map(|&pixel| labels[cell(pixel)]).collect();
    (indices, palette)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_colors_stay_exact() {
        let pixels = [[255, 0, 0], [0, 0, 255], [255, 0, 0], [8, 16, 24]];
        let (indices, palette) = quantize(&pixels, 256);
        assert_eq!(palette.len(), 3);
        for (pixel, index) in pixels.iter().zip(indices) {
            assert_eq!(palette[usize::from(index)], *pixel);
        }
    }

    #[test]
    fn close_colors_share_the_average() {
        let pixels = [[0, 0, 0], [4, 2, 6], [200, 200, 200], [202, 204, 206]];
        let (indices, palette) = quantize(&pixels, 2);
        assert_eq!(indices, [0, 0, 1, 1]);
        assert_eq!(palette, [[2, 1, 3], [201, 202, 203]]);
    }

    #[test]
    fn many_colors_fill_the_palette() {
        let pixels: Vec<[u8; 3]> = (0..4096_u32)
            .map(|n| [n as u8, (n >> 4) as u8, (n * 7) as u8])
            .collect();
        let (indices, palette) = quantize(&pixels, 256);
        assert_eq!((indices.len(), palette.len()), (4096, 256));
        assert_eq!(quantize(&pixels, 1).1.len(), 1);
    }

    #[test]
    fn no_pixels() {
        assert_eq!(quantize(&[], 256), (vec![], vec![[0; 3]]));
    }
}
