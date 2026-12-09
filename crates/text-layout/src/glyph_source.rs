// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! Where the glyphs of the map's text come from (the Swift `GlyphSource`):
//! what a string is set as, by a source the layout knows nothing more of.
//! The layout ([`crate::layout`]) measures, wraps, aligns and builds
//! vertices from what a source sets, so a new source of glyphs is an
//! implementation of [`GlyphSource`] and no change to the layout or to
//! what reads it.

use map_style::adaptation::GlyphCoverage;
use map_style::style::LabelFontWeight;

/// One glyph of one face, in the 32 bits a glyph's vertices carry it in
/// (`LabelVertex::glyph`): the face's number over the glyph's number in
/// the face. What a face and a glyph's number mean is the source's own: a
/// font's glyph, a character of a baked atlas, a word a host drew whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct GlyphKey(pub u32);

impl GlyphKey {
    pub const GLYPH_BITS: u32 = 21;
    pub const GLYPH_MASK: u32 = (1 << Self::GLYPH_BITS) - 1;
    /// The faces a key can number.
    pub const MAXIMUM_FACE_COUNT: u32 = 1 << (32 - Self::GLYPH_BITS);

    pub fn new(face: u32, glyph: u32) -> GlyphKey {
        GlyphKey(face << Self::GLYPH_BITS | glyph & Self::GLYPH_MASK)
    }

    pub fn face(self) -> u32 {
        self.0 >> Self::GLYPH_BITS
    }

    pub fn glyph(self) -> u32 {
        self.0 & Self::GLYPH_MASK
    }
}

/// Where a glyph's picture lies on the line and how large the atlas keeps it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphPicture {
    /// The picture's box from the glyph's place on the baseline, in ems:
    /// left, bottom, right, top.
    pub plane: [f32; 4],
    /// The picture's size in the atlas, in texels.
    pub texels: [f32; 2],
    /// The picture's place in an atlas made before the map runs, as the
    /// UVs of its box: left, bottom, right, top, v down from the top.
    /// `None` for a picture an atlas places when a tile first shows it:
    /// its vertices then carry the picture's own texels and wait for the
    /// place (`LabelVertex::uv`).
    pub atlas_uv: Option<[f32; 4]>,
}

/// One glyph of a line of text as its source set it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    pub key: GlyphKey,
    /// The glyph's place on the line, in ems: x from the line's start, y
    /// up from the baseline.
    pub position: [f32; 2],
    /// How far the pen moves past the glyph, in ems.
    pub advance: f32,
    /// `None` for a glyph that draws nothing and only moves the pen: a
    /// space, or a character the source has no glyph for.
    pub picture: Option<GlyphPicture>,
    /// The unit of the line the glyph belongs to, counted along the line
    /// from 0. The glyphs of one unit are never moved apart: a road name
    /// bends between its units and not inside one. A unit is a letter
    /// with its marks, or a whole word of a script whose letters join.
    pub unit: i32,
}

/// The line measures of a weight, in ems.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphLineMetrics {
    pub em_size: f32,
    pub line_height: f32,
}

/// What the shaders need to know of the atlas a weight's glyphs are in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphAtlasGeometry {
    /// Atlas texels per em: what a width stated in ems spans in the distance field.
    pub em_texels: f32,
    /// The width of the distance field's range, in atlas texels.
    pub distance_range: f32,
}

/// A source of the glyphs of the map's text. Setting text is arithmetic
/// over state that does not change: the tile parse calls it from its own
/// threads.
pub trait GlyphSource: Send + Sync {
    /// Sets one line of `text` in `weight`, appending its glyphs to
    /// `glyphs` from the left of the line to its right, whichever way the
    /// text reads. A line break in the text is no glyph: the layout
    /// breaks the lines.
    ///
    /// `letter_spacing` is extra room after every letter, in ems.
    fn shape(&self, text: &str, weight: LabelFontWeight, letter_spacing: f32, glyphs: &mut Vec<ShapedGlyph>);

    /// Where a line of `text` may be broken besides its spaces and
    /// hyphens, which the layout breaks at by itself: the offsets, in
    /// characters, a new line may start at.
    fn extra_line_breaks(&self, _text: &str) -> Vec<usize> {
        Vec::new()
    }

    fn line_metrics(&self, weight: LabelFontWeight) -> GlyphLineMetrics;

    fn atlas_geometry(&self, weight: LabelFontWeight) -> GlyphAtlasGeometry;

    /// Which names the source can draw, for the choice of a name the map
    /// can show (`TileLabelDecisions`).
    fn glyph_coverage(&self) -> GlyphCoverage;

    /// What tells the tiles prepared with this source apart from another
    /// source's, and from the same source's where its glyphs differ (a
    /// system's fonts change with the system). Part of the prepared
    /// tiles' cache identity.
    fn prepared_tile_identity(&self) -> String;
}

/// What the layout needs to know of a script to set it, by the character:
/// a few ranges of the Unicode blocks, not a table of every script (the
/// Swift `TextScripts`).
pub mod scripts {
    /// A script whose letters join or stack into the shape of a word:
    /// Arabic and the scripts written like it, the scripts of India and
    /// those descended from them. A word of such a script is drawn as one
    /// piece: moved apart or turned letter by letter it falls to pieces.
    pub fn joins_letters(c: char) -> bool {
        matches!(c as u32,
            0x0600..=0x08FF     // Arabic, Syriac, Thaana, N'Ko and their supplements
            | 0x0900..=0x0DFF   // Devanagari to Sinhala
            | 0x0F00..=0x0FFF   // Tibetan
            | 0x1000..=0x109F   // Myanmar
            | 0x1780..=0x17FF   // Khmer
            | 0x1800..=0x18AF   // Mongolian
            | 0xFB50..=0xFDFF   // Arabic presentation forms A
            | 0xFE70..=0xFEFF)  // Arabic presentation forms B
    }

    /// A script written without spaces between its words, whose lines
    /// break inside what looks like one word: Chinese, Japanese, Thai,
    /// Lao, Khmer, Myanmar.
    pub fn writes_without_spaces(c: char) -> bool {
        matches!(c as u32,
            0x0E00..=0x0EFF       // Thai, Lao
            | 0x1000..=0x109F     // Myanmar
            | 0x1780..=0x17FF     // Khmer
            | 0x2E80..=0x303F     // CJK radicals, symbols and punctuation
            | 0x3040..=0x30FF     // Hiragana, Katakana
            | 0x3400..=0x4DBF     // CJK extension A
            | 0x4E00..=0x9FFF     // CJK unified ideographs
            | 0xF900..=0xFAFF     // CJK compatibility ideographs
            | 0xFF00..=0xFFEF     // Fullwidth forms
            | 0x20000..=0x323AF)  // CJK extensions B and on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_keeps_its_face_and_its_glyph() {
        let key = GlyphKey::new(5, 0x4E2D);
        assert_eq!((key.face(), key.glyph()), (5, 0x4E2D));
        let last = GlyphKey::new(GlyphKey::MAXIMUM_FACE_COUNT - 1, GlyphKey::GLYPH_MASK);
        assert_eq!(last.0, u32::MAX);
    }

    #[test]
    fn the_scripts_that_join_and_those_written_without_spaces() {
        assert!(scripts::joins_letters('ب') && scripts::joins_letters('द') && !scripts::joins_letters('a') && !scripts::joins_letters('中'));
        assert!(scripts::writes_without_spaces('中') && scripts::writes_without_spaces('ก') && !scripts::writes_without_spaces('a'));
    }
}
