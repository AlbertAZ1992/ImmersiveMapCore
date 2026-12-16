// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

fn texts(line: &str) -> Vec<String> {
    pieces(line).0.into_iter().map(|(_, piece)| piece).collect()
}

#[test]
fn a_piece_is_a_character_with_its_marks_or_a_word_that_joins() {
    assert_eq!(texts("ab"), ["a", "b"]);
    assert_eq!(texts("e\u{301}x"), ["e\u{301}", "x"]);
    assert_eq!(texts("北京"), ["北", "京"]);
    assert_eq!(texts("a سلام b"), ["a", " ", "سلام", " ", "b"]);
    assert_eq!(texts("नमस्ते दिल्ली"), ["नमस्ते", " ", "दिल्ली"]);
    assert!(pieces("سلام").1 && !pieces("abc").1);
}

#[test]
fn the_runs_that_read_from_the_right_stand_from_the_right() {
    let order = |line: &str| -> Vec<String> {
        let (pieces, _) = pieces(line);
        visual_order(line, &pieces).into_iter().map(|(index, _)| pieces[index].1.clone()).collect()
    };
    assert_eq!(order("abc"), ["a", "b", "c"]);
    // Two words of Arabic: the second stands to the left of the first.
    assert_eq!(order("شارع الملك"), ["الملك", " ", "شارع"]);
    // Hebrew letters do not join: each is a piece, and they run from the right.
    assert_eq!(order("אבג"), ["ג", "ב", "א"]);
    // A Latin word in a line of Arabic keeps its own order.
    assert_eq!(order("شارع AB"), ["A", "B", " ", "شارع"]);
}

#[test]
fn a_bracket_in_a_run_from_the_right_is_its_pair() {
    assert_eq!(mirrored('('), Some(')'));
    assert_eq!(mirrored('»'), Some('«'));
    assert_eq!(mirrored('a'), None);
    // The brackets round Hebrew letters read from the right, the ones round Latin do not.
    let turned = |line: &str| -> Vec<bool> {
        let (pieces, _) = pieces(line);
        visual_order(line, &pieces).into_iter().filter(|(index, _)| pieces[*index].1 == "(").map(|(_, from_the_right)| from_the_right).collect()
    };
    assert_eq!(turned("אב (גד)"), [true]);
    assert_eq!(turned("ab (cd)"), [false]);
}

/// A host whose every character is 24 px wide and inks a box above the
/// baseline, a space none; it counts what it is asked.
#[derive(Default)]
struct BoxHost {
    measures: AtomicUsize,
}

impl GlyphHost for BoxHost {
    fn measure(&self, text: &str, _bold: bool) -> [f32; 5] {
        self.measures.fetch_add(1, Ordering::SeqCst);
        let width = 24.0 * text.chars().count() as f32;
        if text.trim().is_empty() { [width, 0.0, 0.0, 0.0, 0.0] } else { [width, -MARGIN, -MARGIN, width + MARGIN, 36.0 + MARGIN] }
    }

    /// A word of Chinese is two characters.
    fn word_starts(&self, text: &str) -> Vec<u32> {
        (0..text.encode_utf16().count() as u32).step_by(2).collect()
    }

    fn line_height(&self, bold: bool) -> f32 {
        if bold { 1.25 } else { f32::NAN }
    }

    fn identity(&self) -> String {
        "box".to_owned()
    }
}

fn shaped(source: &SystemGlyphSource<BoxHost>, text: &str, weight: LabelFontWeight) -> Vec<ShapedGlyph> {
    let mut glyphs = Vec::new();
    source.shape(text, weight, 0.0, &mut glyphs);
    glyphs
}

#[test]
fn a_letter_is_named_by_itself_and_a_word_by_the_sources_own_number() {
    let source = SystemGlyphSource::new(BoxHost::default(), Numbering::Global);
    let latin = shaped(&source, "Ab c", LabelFontWeight::Bold);
    assert_eq!(latin.iter().map(|glyph| glyph.key).collect::<Vec<_>>(), [GlyphKey::new(0, 'A' as u32), GlyphKey::new(0, 'b' as u32), GlyphKey::default(), GlyphKey::new(0, 'c' as u32)]);
    assert_eq!(latin[1].position, [0.5, 0.0]);
    assert!(latin[2].picture.is_none());
    let picture = latin[0].picture.expect("A has a picture");
    assert_eq!(picture.texels, [24.0 + DISTANCE_RANGE, 36.0 + DISTANCE_RANGE]);
    assert_eq!(picture.plane[0], -MARGIN / EM_TEXELS);

    // Two tiles, two threads: the same word is the same number in both, and reads back.
    let words: Vec<Vec<GlyphKey>> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..2).map(|_| scope.spawn(|| shaped(&source, "شارع الملك", LabelFontWeight::Thin).iter().map(|glyph| glyph.key).collect())).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    assert_eq!(words[0], words[1]);
    let thin_text = TEXT_FACE + 1;
    assert!(words[0][0].face() == thin_text && words[0][2].face() == thin_text);
    assert_eq!(source.glyph(words[0][0].0), Some(SystemGlyph { text: "الملك".into(), bold: false }));
    assert_eq!(source.glyph(words[0][2].0), Some(SystemGlyph { text: "شارع".into(), bold: false }));
    assert_eq!(source.glyph(GlyphKey::new(0, 'A' as u32).0), Some(SystemGlyph { text: "A".into(), bold: true }));
    assert_eq!(source.text_count(), 2);
    // The same word in bold is another glyph, under the same number.
    let bold = shaped(&source, "شارع", LabelFontWeight::Bold);
    assert_eq!(bold[0].key, GlyphKey::new(TEXT_FACE, words[0][2].glyph()));
    // The source's own list goes with no tile.
    source.begin_tile();
    assert!(source.take_tile_texts().is_empty());
    assert_eq!(source.text_count(), 2);
    assert_eq!(source.glyph(GlyphKey::new(TEXT_FACE, 7).0), None);
}

#[test]
fn a_tiles_own_list_starts_empty_and_goes_with_the_tile() {
    let source = SystemGlyphSource::new(BoxHost::default(), Numbering::PerTile);
    source.begin_tile();
    let keys: Vec<GlyphKey> = shaped(&source, "दिल्ली नमस्ते", LabelFontWeight::Bold).iter().map(|glyph| glyph.key).collect();
    assert_eq!(keys, [GlyphKey::new(TEXT_FACE, 0), GlyphKey::default(), GlyphKey::new(TEXT_FACE, 1)]);
    let texts = source.take_tile_texts();
    assert_eq!(texts, ["दिल्ली", "नमस्ते"]);
    assert_eq!(glyph_of_key(keys[2].0, &texts), Some(SystemGlyph { text: "नमस्ते".into(), bold: true }));
    assert_eq!(source.glyph(keys[2].0), None);
    // The next tile numbers from 0 again.
    source.begin_tile();
    assert_eq!(shaped(&source, "नमस्ते", LabelFontWeight::Bold)[0].key, GlyphKey::new(TEXT_FACE, 0));
}

#[test]
fn a_piece_is_measured_once() {
    let source = SystemGlyphSource::new(BoxHost::default(), Numbering::Global);
    for _ in 0..3 {
        shaped(&source, "aa سلام", LabelFontWeight::Bold);
        shaped(&source, "Moscow", LabelFontWeight::Bold);
    }
    // a, space and سلام; M, o, s, c, w.
    assert_eq!(source.host().measures.load(Ordering::SeqCst), 8);
}

#[test]
fn a_key_reads_back_or_names_nothing() {
    let texts = ["北京".to_owned()];
    assert_eq!(glyph_of_key(GlyphKey::new(1, '中' as u32).0, &texts), Some(SystemGlyph { text: "中".into(), bold: false }));
    assert_eq!(glyph_of_key(GlyphKey::new(2, 0).0, &texts), Some(SystemGlyph { text: "北京".into(), bold: true }));
    assert_eq!(glyph_of_key(GlyphKey::new(3, 1).0, &texts), None);
    assert_eq!(glyph_of_key(GlyphKey::new(0, 0xD800).0, &texts), None);
    assert_eq!(glyph_of_key(GlyphKey::new(4, 0).0, &texts), None);
}

#[test]
fn the_lines_break_where_the_host_finds_words() {
    let source = SystemGlyphSource::new(BoxHost::default(), Numbering::Global);
    // Words of two at 0, 2, 4 in UTF-16; an astral character counts two.
    assert_eq!(source.extra_line_breaks("北京上海"), [2]);
    assert_eq!(source.extra_line_breaks("𠀀北京"), [1]);
    assert!(source.extra_line_breaks("Moscow").is_empty());
    assert_eq!(source.line_metrics(LabelFontWeight::Bold).line_height, 1.25);
    // A host with no height of a line gets the usual one.
    assert_eq!(source.line_metrics(LabelFontWeight::Thin).line_height, 1.2);
    assert_eq!(source.prepared_tile_identity(), "system-box-48-16");
    assert_eq!(source.atlas_geometry(LabelFontWeight::Bold), GlyphAtlasGeometry { em_texels: EM_TEXELS, distance_range: DISTANCE_RANGE });
}
