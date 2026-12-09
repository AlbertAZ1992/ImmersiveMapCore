// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The step between the layout and a draw for the glyphs of an atlas that
//! places a picture when it is first shown (the Swift
//! `GlyphAtlasPlacement`): the glyphs a tile's vertices name are found, and
//! each vertex's `uv` moves from its picture's own texels to the picture's
//! place in the atlas. A set of vertices takes the step once. It works on
//! the vertices as the arena keeps them (`LabelVertex::write`).

use crate::glyph_atlas::EMPTY_TEXEL;
use crate::layout::LabelVertex;

const UV_OFFSET: usize = 8;
const GLYPH_OFFSET: usize = 20;

fn glyph_of(vertex: &[u8; LabelVertex::STRIDE]) -> u32 {
    u32::from_le_bytes([vertex[GLYPH_OFFSET], vertex[GLYPH_OFFSET + 1], vertex[GLYPH_OFFSET + 2], vertex[GLYPH_OFFSET + 3]])
}

/// The glyphs the vertices name, each once, in the order they first come.
pub fn glyph_keys(vertices: &[u8]) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    let mut keys = Vec::new();
    let mut last = None;
    for vertex in vertices.as_chunks::<{ LabelVertex::STRIDE }>().0 {
        let key = glyph_of(vertex);
        if last != Some(key) {
            last = Some(key);
            if seen.insert(key) {
                keys.push(key);
            }
        }
    }
    keys
}

/// Moves every vertex's `uv` to its glyph's place: `origin` answers where a
/// glyph's picture starts, in texels from the top left corner of an atlas
/// of `side` texels, or `None` for a glyph the atlas does not show, whose
/// vertices then draw from the atlas's empty corner. The `uv` leaves as a
/// share of the atlas, as the baked atlases' is.
pub fn place(vertices: &mut [u8], side: f32, mut origin: impl FnMut(u32) -> Option<[f32; 2]>) {
    let mut last: Option<(u32, Option<[f32; 2]>)> = None;
    for vertex in vertices.as_chunks_mut::<{ LabelVertex::STRIDE }>().0 {
        let key = glyph_of(vertex);
        let place = match last {
            Some((known, place)) if known == key => place,
            _ => {
                let place = origin(key);
                last = Some((key, place));
                place
            }
        };
        let read = |at: usize| f32::from_le_bytes([vertex[at], vertex[at + 1], vertex[at + 2], vertex[at + 3]]);
        let uv = match place {
            Some([x, y]) => [(x + read(UV_OFFSET)) / side, (y + read(UV_OFFSET + 4)) / side],
            None => [EMPTY_TEXEL[0] / side, EMPTY_TEXEL[1] / side],
        };
        vertex[UV_OFFSET..UV_OFFSET + 4].copy_from_slice(&uv[0].to_le_bytes());
        vertex[UV_OFFSET + 4..UV_OFFSET + 8].copy_from_slice(&uv[1].to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(vertices: &[LabelVertex]) -> Vec<u8> {
        let mut out = Vec::new();
        for vertex in vertices {
            vertex.write(&mut out);
        }
        out
    }

    fn vertex(uv: [f32; 2], glyph: u32) -> LabelVertex {
        LabelVertex { position: [1.0, 2.0], uv, label_index: 3, glyph, sprite_uv: [0.0, 0.0] }
    }

    fn uv_of(bytes: &[u8], index: usize) -> [f32; 2] {
        let at = index * LabelVertex::STRIDE + UV_OFFSET;
        [f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()), f32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap())]
    }

    #[test]
    fn the_glyphs_of_the_vertices_come_once_each_in_their_order() {
        let data = bytes(&[vertex([0.0, 0.0], 9), vertex([1.0, 0.0], 9), vertex([0.0, 0.0], 4), vertex([0.0, 0.0], 9)]);
        assert_eq!(glyph_keys(&data), vec![9, 4]);
        assert!(glyph_keys(&[]).is_empty());
    }

    #[test]
    fn a_vertex_moves_to_its_glyphs_place_as_a_share_of_the_atlas() {
        let mut data = bytes(&[vertex([0.0, 30.0], 9), vertex([20.0, 0.0], 9), vertex([20.0, 30.0], 4)]);
        let before = data.clone();
        place(&mut data, 1024.0, |key| (key == 9).then_some([512.0, 256.0]));
        assert_eq!(uv_of(&data, 0), [0.5, 286.0 / 1024.0]);
        assert_eq!(uv_of(&data, 1), [532.0 / 1024.0, 0.25]);
        // A glyph the atlas does not show draws from the empty corner.
        assert_eq!(uv_of(&data, 2), [0.5 / 1024.0, 0.5 / 1024.0]);
        // Nothing but the uv is touched.
        for index in 0..3 {
            let at = index * LabelVertex::STRIDE;
            assert_eq!(data[at..at + 8], before[at..at + 8]);
            assert_eq!(data[at + 16..at + 32], before[at + 16..at + 32]);
        }
    }
}
