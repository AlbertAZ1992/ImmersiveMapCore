// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! A glyph's picture as an atlas of one channel keeps it, from the glyph
//! as a rasterizer drew it: the coverage of every pixel in, a distance
//! field out. A texel is 0.5 on the glyph's edge, more inside and less
//! outside, the whole range of the byte spanning the atlas's distance
//! range in texels.
//!
//! The distances are Felzenszwalb and Huttenlocher's transform of the
//! squared distance, a pass along the columns and one along the rows, and
//! the antialiasing of the coverage is kept: a pixel partly covered lies
//! that share of a pixel from the edge, which is where the transform
//! starts from, so the field of a small glyph is not stepped. A distance
//! is measured between pixel centres, so where an edge runs exactly
//! between two pixels, with none partly covered, both read a whole pixel
//! from it and not a half: the edge stays where it is and the field is
//! half a texel steeper across it.

const FAR: f64 = 1e20;

/// The field of a glyph drawn as `coverage`, a byte a pixel, row major,
/// the top row first, 255 fully inside. The glyph is drawn with a margin
/// of half of `range` on every side, the outer half of the range. Returns
/// a byte a texel in the same order.
pub fn distance_field(coverage: &[u8], width: usize, height: usize, range: f32) -> Vec<u8> {
    assert_eq!(coverage.len(), width * height, "a byte of coverage a pixel");
    if width == 0 || height == 0 {
        return Vec::new();
    }
    // The squared distance to the glyph (0 inside) and to what is not the
    // glyph (0 outside), each started a share of a pixel off at the edge.
    let mut outer = vec![0.0f64; width * height];
    let mut inner = vec![0.0f64; width * height];
    for (index, &byte) in coverage.iter().enumerate() {
        match byte {
            255 => inner[index] = FAR,
            0 => outer[index] = FAR,
            _ => {
                let offset = 0.5 - f64::from(byte) / 255.0;
                if offset > 0.0 {
                    outer[index] = offset * offset;
                } else {
                    inner[index] = offset * offset;
                }
            }
        }
    }
    let mut scratch = Scratch::new(width.max(height));
    transform(&mut outer, width, height, &mut scratch);
    transform(&mut inner, width, height, &mut scratch);
    let range = f64::from(range.max(1.0));
    outer
        .iter()
        .zip(&inner)
        .map(|(outer, inner)| {
            let distance = outer.sqrt() - inner.sqrt();
            ((0.5 - distance / range) * 255.0).round().clamp(0.0, 255.0) as u8
        })
        .collect()
}

struct Scratch {
    values: Vec<f64>,
    out: Vec<f64>,
    hull: Vec<usize>,
    bounds: Vec<f64>,
}

impl Scratch {
    fn new(length: usize) -> Scratch {
        Scratch { values: vec![0.0; length], out: vec![0.0; length], hull: vec![0; length], bounds: vec![0.0; length + 1] }
    }
}

/// The squared distance transform of a grid, in place.
fn transform(grid: &mut [f64], width: usize, height: usize, scratch: &mut Scratch) {
    for x in 0..width {
        for y in 0..height {
            scratch.values[y] = grid[y * width + x];
        }
        transform_line(scratch, height);
        for y in 0..height {
            grid[y * width + x] = scratch.out[y];
        }
    }
    for y in 0..height {
        scratch.values[..width].copy_from_slice(&grid[y * width..(y + 1) * width]);
        transform_line(scratch, width);
        grid[y * width..(y + 1) * width].copy_from_slice(&scratch.out[..width]);
    }
}

/// One line: the lower envelope of the parabolas rooted at its values.
fn transform_line(scratch: &mut Scratch, length: usize) {
    let Scratch { values, out, hull, bounds } = scratch;
    let mut last = 0usize;
    hull[0] = 0;
    bounds[0] = -FAR;
    bounds[1] = FAR;
    for q in 1..length {
        loop {
            let root = hull[last];
            let crossing = (values[q] - values[root] + (q * q) as f64 - (root * root) as f64) / (2.0 * (q as f64 - root as f64));
            if crossing <= bounds[last] && last > 0 {
                last -= 1;
                continue;
            }
            last += 1;
            hull[last] = q;
            bounds[last] = crossing;
            bounds[last + 1] = FAR;
            break;
        }
    }
    let mut at = 0usize;
    for (q, value) in out.iter_mut().enumerate().take(length) {
        while bounds[at + 1] < q as f64 {
            at += 1;
        }
        let root = hull[at];
        let offset = q as f64 - root as f64;
        *value = offset * offset + values[root];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of ink of `ink` pixels in the middle of a square of `side`.
    fn square(side: usize, ink: usize) -> Vec<u8> {
        let start = (side - ink) / 2;
        (0..side * side).map(|index| if (start..start + ink).contains(&(index % side)) && (start..start + ink).contains(&(index / side)) { 255 } else { 0 }).collect()
    }

    #[test]
    fn the_field_is_half_at_the_edge_and_falls_a_texel_for_a_texel() {
        let (side, ink, range) = (32usize, 12usize, 16.0f32);
        let field = distance_field(&square(side, ink), side, side, range);
        let at = |x: usize, y: usize| f32::from(field[y * side + x]) / 255.0;
        let row = side / 2;
        // The edge runs between pixel 9 (out) and pixel 10 (in), as far from the one as from the other.
        let step = 1.0 / range;
        assert!((at(10, row) - (0.5 + step)).abs() < 0.01, "{}", at(10, row));
        assert!((at(9, row) - (0.5 - step)).abs() < 0.01, "{}", at(9, row));
        assert!(((at(10, row) + at(9, row)) * 0.5 - 0.5).abs() < 0.01);
        // A texel farther is a texel of the range less.
        assert!((at(5, row) - at(6, row) + step).abs() < 0.01);
        assert!((at(12, row) - at(11, row) - step).abs() < 0.01);
        // The middle is the deepest, six pixels from the nearest one outside.
        assert!((at(15, 15) - (0.5 + 6.0 * step)).abs() < 0.01, "{}", at(15, 15));
        // Off a corner the distance is the diagonal's.
        let corner = 0.5 - 2.0f32.sqrt() * 5.0 * step;
        assert!((at(5, 5) - corner).abs() < 0.01, "{} {corner}", at(5, 5));
    }

    #[test]
    fn a_pixel_partly_covered_moves_the_edge_by_its_share() {
        // A column of pixels half covered between ink and nothing.
        let (width, height) = (9usize, 3usize);
        let coverage: Vec<u8> = (0..width * height).map(|index| match index % width { 0..=3 => 0, 4 => 128, _ => 255 }).collect();
        let field = distance_field(&coverage, width, height, 8.0);
        // The half-covered pixel is on the edge.
        assert!((i32::from(field[width + 4]) - 128).abs() <= 1, "{}", field[width + 4]);
        assert!(field[width + 3] < field[width + 4] && field[width + 4] < field[width + 5]);
    }

    #[test]
    fn the_field_is_clamped_past_its_range_and_empty_for_no_pixels() {
        let field = distance_field(&square(40, 2), 40, 40, 4.0);
        assert_eq!(field[0], 0);
        assert!(distance_field(&[], 0, 0, 8.0).is_empty());
        assert!(distance_field(&[255; 16], 4, 4, 2.0).iter().all(|&texel| texel == 255));
    }
}
