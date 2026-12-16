// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The glyphs of the system's fonts as a host gives them that names no
//! glyph of a font (the web's canvas, Android's `Paint`): the map's text in
//! every script the system has a font for. The Swift `CoreTextGlyphSource`
//! for hosts without glyph ids.
//!
//! Such a host draws text with the system's fonts and tells how wide it is,
//! but names no glyph. So a glyph here is a piece of text the host draws
//! whole: a character with its marks, or a whole word of a script whose
//! letters join, which the host shapes as it draws it. Those are the units
//! of a line already (`ShapedGlyph::unit`), so a road name bends between
//! them as it does in the Swift engine.
//!
//! The host ([`GlyphHost`]) measures a piece and says where its picture
//! lies. Nothing is drawn here: a renderer draws the pictures when a tile
//! first shows them, into its atlas (`text_layout::glyph_atlas`), and reads
//! a vertex's key back into its piece with [`SystemGlyphSource::glyph`] or
//! [`glyph_of_key`].
//!
//! A piece of one character is named by the character, under its weight's
//! face (0 bold, 1 thin). A longer one is named by a number under the faces
//! after those (2 bold, 3 thin), from one of two lists ([`Numbering`]):
//! the source's own, for as long as the process runs, or the list of the
//! tile being parsed, which goes with the tile.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use map_style::adaptation::GlyphCoverage;
use map_style::style::LabelFontWeight;
use text_layout::glyph_source::scripts;
use text_layout::{GlyphAtlasGeometry, GlyphKey, GlyphLineMetrics, GlyphPicture, GlyphSource, ShapedGlyph};
use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;

/// Atlas texels per em: the size a host sets its font at.
pub const EM_TEXELS: f32 = 48.0;
/// The width of the distance field's range in texels. Half of it lies
/// outside a glyph, which is how wide a halo can be drawn: a sixth of the
/// text's size.
pub const DISTANCE_RANGE: f32 = 16.0;
/// The texels a picture reaches past the glyph's ink on every side: the
/// outer half of the range. A host's box ([`GlyphHost::measure`]) has it.
pub const MARGIN: f32 = DISTANCE_RANGE / 2.0;
/// The widest and the tallest picture a host draws, in texels: a longer
/// word is measured with an empty box and not shown.
pub const MAXIMUM_PICTURE_WIDTH: f32 = 1536.0;
pub const MAXIMUM_PICTURE_HEIGHT: f32 = 256.0;

/// The faces of the pieces of more than one character, after the two of
/// the single characters (the weight's own number).
const TEXT_FACE: u32 = 2;

/// The host's side: what measures the pieces of text in the system's fonts.
/// Called from the threads that parse the tiles, each piece once.
pub trait GlyphHost: Send + Sync {
    /// A piece's advance and the box of its picture from its place on the
    /// baseline, y up, in pixels at the atlas's em ([`EM_TEXELS`]):
    /// advance, left, bottom, right, top. The box is whole pixels and has
    /// the picture's margin ([`MARGIN`]). It is empty for a piece that
    /// draws nothing, or is larger than a picture may be
    /// ([`MAXIMUM_PICTURE_WIDTH`], [`MAXIMUM_PICTURE_HEIGHT`]).
    fn measure(&self, text: &str, bold: bool) -> [f32; 5];

    /// The starts of the words of a text, as UTF-16 offsets.
    fn word_starts(&self, text: &str) -> Vec<u32>;

    /// The height of a line in ems.
    fn line_height(&self, bold: bool) -> f32;

    /// What tells this system's fonts from another's.
    fn identity(&self) -> String;
}

impl<H: GlyphHost + ?Sized> GlyphHost for Arc<H> {
    fn measure(&self, text: &str, bold: bool) -> [f32; 5] {
        (**self).measure(text, bold)
    }

    fn word_starts(&self, text: &str) -> Vec<u32> {
        (**self).word_starts(text)
    }

    fn line_height(&self, bold: bool) -> f32 {
        (**self).line_height(bold)
    }

    fn identity(&self) -> String {
        (**self).identity()
    }
}

/// Which list numbers the pieces of more than one character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Numbering {
    /// The source's own list, shared by every thread that parses with it
    /// and kept while the source lives: a number names the same piece in
    /// every tile. It means nothing past the process, so a prepared tile
    /// kept on disk would have to carry its texts beside its numbers.
    Global,
    /// The list of the tile being parsed ([`SystemGlyphSource::begin_tile`],
    /// [`SystemGlyphSource::take_tile_texts`]), which travels with the
    /// tile: for a source one thread parses with, a tile at a time.
    PerTile,
}

/// A piece of text and the weight it is drawn in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SystemGlyph {
    pub text: String,
    pub bold: bool,
}

/// The glyph a vertex's key names, `None` for a key that names none: a
/// single character by itself, a longer piece from `texts`, the list the
/// key was numbered in.
pub fn glyph_of_key(key: u32, texts: &[String]) -> Option<SystemGlyph> {
    let key = GlyphKey(key);
    match key.face() {
        0 | 1 => char::from_u32(key.glyph()).map(|c| SystemGlyph { text: c.to_string(), bold: key.face() == 0 }),
        2 | 3 => texts.get(key.glyph() as usize).map(|text| SystemGlyph { text: text.clone(), bold: key.face() == TEXT_FACE }),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Measured {
    advance: f32,
    picture: Option<GlyphPicture>,
}

#[derive(Default)]
struct Texts {
    list: Vec<String>,
    numbers: HashMap<String, u32>,
}

impl Texts {
    /// The number of a text, given the next one if it has none: `None` when the list is full.
    fn number(&mut self, text: &str) -> Option<u32> {
        if let Some(number) = self.numbers.get(text) {
            return Some(*number);
        }
        let number = u32::try_from(self.list.len()).ok().filter(|&number| number <= GlyphKey::GLYPH_MASK)?;
        self.list.push(text.to_owned());
        self.numbers.insert(text.to_owned(), number);
        Some(number)
    }

    fn clear(&mut self) {
        self.list.clear();
        self.numbers.clear();
    }
}

#[derive(Default)]
struct State {
    measured: [HashMap<String, Measured>; 2],
    /// The same for the plain letters (`is_plain`), by their code point: most of a map's text.
    plain: [Vec<Option<Measured>>; 2],
    texts: Texts,
}

/// The glyphs of the system's fonts, measured by a host.
pub struct SystemGlyphSource<H: GlyphHost> {
    host: H,
    numbering: Numbering,
    identity: String,
    line_heights: [f32; 2],
    state: Mutex<State>,
}

/// The end of the code points of the plain letters.
const PLAIN_END: u32 = 0x530;

/// Whether a character is a piece by itself wherever it stands, and reads
/// from the left: Latin and Cyrillic with their digits and punctuation,
/// but not the marks that join the letter before them.
fn is_plain(c: char) -> bool {
    let c = c as u32;
    (0x20..0x300).contains(&c) && c != 0xad || (0x400..PLAIN_END).contains(&c) && !(0x483..=0x489).contains(&c)
}

fn weight_number(weight: LabelFontWeight) -> usize {
    match weight {
        LabelFontWeight::Bold => 0,
        LabelFontWeight::Thin => 1,
    }
}

/// Whether a character reads from the right, roughly: enough to know a
/// line needs its order worked out.
fn reads_from_the_right(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

impl<H: GlyphHost> SystemGlyphSource<H> {
    pub fn new(host: H, numbering: Numbering) -> SystemGlyphSource<H> {
        let identity = host.identity();
        let line_heights = [host.line_height(true), host.line_height(false)].map(|height| if height.is_finite() && height > 0.0 { height } else { 1.2 });
        SystemGlyphSource { host, numbering, identity, line_heights, state: Mutex::new(State::default()) }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn numbering(&self) -> Numbering {
        self.numbering
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        // The state is caches and a list that only grows: a panic part way leaves it usable.
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Forgets the pieces the last tile named: the next tile's list starts
    /// empty. Nothing to forget with the source's own list.
    pub fn begin_tile(&self) {
        if self.numbering == Numbering::PerTile {
            self.state().texts.clear();
        }
    }

    /// The pieces of more than one character the tile's glyphs name, by
    /// their number. Empty with the source's own list.
    pub fn take_tile_texts(&self) -> Vec<String> {
        if self.numbering != Numbering::PerTile {
            return Vec::new();
        }
        let mut state = self.state();
        state.texts.numbers.clear();
        std::mem::take(&mut state.texts.list)
    }

    /// The glyph a vertex's key names, with the source's own list: `None`
    /// for a key that names none. With a tile's list, read the key with
    /// [`glyph_of_key`] and the tile's texts.
    pub fn glyph(&self, key: u32) -> Option<SystemGlyph> {
        let face = GlyphKey(key).face();
        if face < TEXT_FACE {
            return glyph_of_key(key, &[]);
        }
        if self.numbering != Numbering::Global {
            return None;
        }
        let state = self.state();
        let text = state.texts.list.get(GlyphKey(key).glyph() as usize)?;
        Some(SystemGlyph { text: text.clone(), bold: face == TEXT_FACE })
    }

    /// The pieces the source's own list numbers.
    pub fn text_count(&self) -> usize {
        self.state().texts.list.len()
    }

    /// A plain letter's measure, kept by its code point. The host is asked
    /// with the state let go, so the threads that parse do not wait on it.
    fn measured_plain(&self, letter: char, weight: LabelFontWeight) -> Measured {
        let at = letter as usize;
        if let Some(known) = self.state().plain[weight_number(weight)].get(at).copied().flatten() {
            return known;
        }
        let measured = self.measure(letter.encode_utf8(&mut [0; 4]), weight);
        let mut state = self.state();
        let table = &mut state.plain[weight_number(weight)];
        if table.is_empty() {
            table.resize(PLAIN_END as usize, None);
        }
        table[at] = Some(measured);
        measured
    }

    fn measured(&self, text: &str, weight: LabelFontWeight) -> Measured {
        if let Some(known) = self.state().measured[weight_number(weight)].get(text) {
            return *known;
        }
        let measured = self.measure(text, weight);
        self.state().measured[weight_number(weight)].insert(text.to_owned(), measured);
        measured
    }

    fn measure(&self, text: &str, weight: LabelFontWeight) -> Measured {
        let [advance, left, bottom, right, top] = self.host.measure(text, weight == LabelFontWeight::Bold);
        if !advance.is_finite() {
            return Measured { advance: 0.25, picture: None };
        }
        let picture = (right > left && top > bottom).then_some(GlyphPicture {
            plane: [left / EM_TEXELS, bottom / EM_TEXELS, right / EM_TEXELS, top / EM_TEXELS],
            texels: [right - left, top - bottom],
            atlas_uv: None,
        });
        Measured { advance: advance / EM_TEXELS, picture }
    }

    fn key(&self, text: &str, weight: LabelFontWeight) -> GlyphKey {
        let face = weight_number(weight) as u32;
        let mut characters = text.chars();
        if let (Some(only), None) = (characters.next(), characters.next()) {
            return GlyphKey::new(face, only as u32);
        }
        // A list that is full names no more pieces: they draw nothing.
        self.state().texts.number(text).map_or_else(GlyphKey::default, |number| GlyphKey::new(TEXT_FACE + face, number))
    }
}

/// The pieces of a line in the order of the text, with where each starts
/// (in bytes) and whether any of them joins its letters: a character with
/// its marks, or the whole run of characters of a script that joins them.
fn pieces(line: &str) -> (Vec<(usize, String)>, bool) {
    let mut pieces: Vec<(usize, String)> = Vec::new();
    let mut previous_joins = false;
    let mut any_joins = false;
    for (start, cluster) in line.grapheme_indices(true) {
        let joins = cluster.chars().any(scripts::joins_letters);
        match pieces.last_mut() {
            Some((_, piece)) if joins && previous_joins => piece.push_str(cluster),
            _ => pieces.push((start, cluster.to_owned())),
        }
        previous_joins = joins;
        any_joins = any_joins || joins;
    }
    (pieces, any_joins)
}

/// The order the pieces stand in from the left of the line, each with
/// whether it reads from the right: the order of the text, but for the
/// runs that read from the right.
fn visual_order(line: &str, pieces: &[(usize, String)]) -> Vec<(usize, bool)> {
    if !line.chars().any(reads_from_the_right) {
        return (0..pieces.len()).map(|index| (index, false)).collect();
    }
    let info = BidiInfo::new(line, None);
    let levels: Vec<Level> = pieces.iter().map(|(start, _)| info.levels[*start]).collect();
    BidiInfo::reorder_visual(&levels).into_iter().map(|index| (index, levels[index].is_rtl())).collect()
}

/// The pairs of brackets, each of which is drawn as the other in a run
/// that reads from the right: it opens toward the text it holds.
const MIRRORED: [(char, char); 10] =
    [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>'), ('«', '»'), ('‹', '›'), ('⟨', '⟩'), ('（', '）'), ('［', '］'), ('《', '》')];

/// The character a bracket is drawn as in a run that reads from the right.
fn mirrored(c: char) -> Option<char> {
    MIRRORED.iter().find_map(|&(open, close)| if c == open { Some(close) } else if c == close { Some(open) } else { None })
}

impl<H: GlyphHost> GlyphSource for SystemGlyphSource<H> {
    fn shape(&self, text: &str, weight: LabelFontWeight, letter_spacing: f32, glyphs: &mut Vec<ShapedGlyph>) {
        let line: Cow<'_, str> = if text.contains('\n') { text.replace('\n', "").into() } else { text.into() };
        if line.is_empty() {
            return;
        }
        // Latin and Cyrillic, most of a map's text: every letter is a piece, in the order written.
        if line.chars().all(is_plain) {
            let face = weight_number(weight) as u32;
            let mut x = 0.0f32;
            for (unit, letter) in line.chars().enumerate() {
                let measured = self.measured_plain(letter, weight);
                let key = if measured.picture.is_some() { GlyphKey::new(face, letter as u32) } else { GlyphKey::default() };
                glyphs.push(ShapedGlyph { key, position: [x, 0.0], advance: measured.advance, picture: measured.picture, unit: unit as i32 });
                x += measured.advance + letter_spacing;
            }
            return;
        }
        let (pieces, any_joins) = pieces(&line);
        // Room between the letters of a script that joins them would take the word apart.
        let letter_spacing = if any_joins { 0.0 } else { letter_spacing };
        let mut x = 0.0f32;
        let mut mirror = [0u8; 4];
        for (unit, (index, from_the_right)) in visual_order(&line, &pieces).into_iter().enumerate() {
            let mut piece = pieces[index].1.as_str();
            // A piece is drawn alone, so the host does not turn a bracket to its run.
            if from_the_right {
                let mut characters = piece.chars();
                if let (Some(only), None) = (characters.next(), characters.next())
                    && let Some(other) = mirrored(only)
                {
                    piece = other.encode_utf8(&mut mirror);
                }
            }
            let measured = self.measured(piece, weight);
            let key = match measured.picture {
                Some(_) => self.key(piece, weight),
                None => GlyphKey::default(),
            };
            // A piece the list has no room for draws nothing, and keeps its room on the line.
            let picture = if key == GlyphKey::default() { None } else { measured.picture };
            glyphs.push(ShapedGlyph { key, position: [x, 0.0], advance: measured.advance, picture, unit: unit as i32 });
            x += measured.advance + letter_spacing;
        }
    }

    /// The starts of the words of a script written without spaces, as the
    /// host's segmenter finds them.
    fn extra_line_breaks(&self, text: &str) -> Vec<usize> {
        if !text.chars().any(scripts::writes_without_spaces) {
            return Vec::new();
        }
        let starts: HashSet<u32> = self.host.word_starts(text).into_iter().filter(|&start| start > 0).collect();
        if starts.is_empty() {
            return Vec::new();
        }
        // The layout counts in characters.
        let mut breaks = Vec::new();
        let mut utf16_offset = 0u32;
        let mut previous: Option<char> = None;
        for (offset, c) in text.chars().enumerate() {
            if starts.contains(&utf16_offset)
                && let Some(previous) = previous
                && (scripts::writes_without_spaces(previous) || scripts::writes_without_spaces(c))
            {
                breaks.push(offset);
            }
            utf16_offset += c.len_utf16() as u32;
            previous = Some(c);
        }
        breaks
    }

    fn line_metrics(&self, weight: LabelFontWeight) -> GlyphLineMetrics {
        GlyphLineMetrics { em_size: 1.0, line_height: self.line_heights[weight_number(weight)] }
    }

    fn atlas_geometry(&self, _: LabelFontWeight) -> GlyphAtlasGeometry {
        GlyphAtlasGeometry { em_texels: EM_TEXELS, distance_range: DISTANCE_RANGE }
    }

    fn glyph_coverage(&self) -> GlyphCoverage {
        GlyphCoverage::everything()
    }

    /// A system's fonts change with the system.
    fn prepared_tile_identity(&self) -> String {
        format!("system-{}-{EM_TEXELS}-{DISTANCE_RANGE}", self.identity)
    }
}

#[cfg(test)]
mod tests;
