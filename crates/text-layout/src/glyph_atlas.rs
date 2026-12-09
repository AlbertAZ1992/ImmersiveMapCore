// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The bookkeeping of an atlas that draws a glyph when it is first shown
//! (the Swift `GlyphAtlasAllocator` and `DynamicGlyphAtlas`): where each
//! picture lies in a square of texels of one side, and who holds it.
//! Arithmetic alone, with no texture: a host draws the pictures and writes
//! them to its texture at the cells this gives out.
//!
//! A glyph is in the atlas while something holds it: a tile holds its
//! glyphs from its upload to its release. A glyph nothing holds any more
//! stays where it is, so a tile that comes back finds it. Its cell is
//! given up only when the atlas is full: then every glyph nothing holds
//! goes at once.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// A cell: its top left corner and its size, in texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

struct Shelf {
    y: u32,
    height: u32,
    next_x: u32,
}

/// Where the pictures go: a square laid out in shelves, each shelf a row
/// of cells of one height. A cell is the picture and a texel of gutter,
/// rounded up to the granule, so the pictures fall into few sizes and a
/// cell given back is taken again by the next picture of its size.
pub struct GlyphAtlasAllocator {
    side: u32,
    shelves: Vec<Shelf>,
    next_y: u32,
    free_cells: HashMap<(u32, u32), Vec<(u32, u32)>>,
}

impl GlyphAtlasAllocator {
    /// What every cell's size is a multiple of, and the band at the top
    /// that is never given out: the atlas keeps it empty for a glyph it
    /// cannot show ([`EMPTY_TEXEL`]).
    pub const GRANULE: u32 = 4;

    pub fn new(side: u32) -> GlyphAtlasAllocator {
        GlyphAtlasAllocator { side: side.max(Self::GRANULE * 4), shelves: Vec::new(), next_y: Self::GRANULE, free_cells: HashMap::new() }
    }

    pub fn side(&self) -> u32 {
        self.side
    }

    /// A cell for a picture of `width` by `height` texels, `None` when the
    /// square has no room for it.
    pub fn allocate(&mut self, width: u32, height: u32) -> Option<Cell> {
        if width == 0 || height == 0 {
            return None;
        }
        let cell_width = Self::rounded(width + 1);
        let cell_height = Self::rounded(height + 1);
        if let Some((x, y)) = self.free_cells.get_mut(&(cell_width, cell_height)).and_then(Vec::pop) {
            return Some(Cell { x, y, width: cell_width, height: cell_height });
        }
        let side = self.side;
        if let Some(shelf) = self.shelves.iter_mut().find(|shelf| shelf.height == cell_height && shelf.next_x + cell_width <= side) {
            let cell = Cell { x: shelf.next_x, y: shelf.y, width: cell_width, height: cell_height };
            shelf.next_x += cell_width;
            return Some(cell);
        }
        if cell_width > side || self.next_y + cell_height > side {
            return None;
        }
        self.shelves.push(Shelf { y: self.next_y, height: cell_height, next_x: cell_width });
        self.next_y += cell_height;
        Some(Cell { x: 0, y: self.next_y - cell_height, width: cell_width, height: cell_height })
    }

    /// Takes a cell back, for the next picture of its size.
    pub fn release(&mut self, cell: Cell) {
        self.free_cells.entry((cell.width, cell.height)).or_default().push((cell.x, cell.y));
    }

    fn rounded(value: u32) -> u32 {
        value.div_ceil(Self::GRANULE) * Self::GRANULE
    }
}

/// The texel a glyph the atlas cannot show is drawn from: the atlas keeps
/// its top left corner empty, so the glyph draws nothing.
pub const EMPTY_TEXEL: [f32; 2] = [0.5, 0.5];

/// What asking to hold a glyph came to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hold {
    /// The glyph is in and held once more: where its picture starts, in
    /// texels from the atlas's top left corner.
    Held([f32; 2]),
    /// The glyph draws nothing. It is not held.
    Blank,
    /// The glyph is still to be drawn.
    Absent,
}

/// What handing a drawn picture in came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// The picture's cell: its pixels go to the texture from the cell's corner.
    Cell(Cell),
    /// The glyph was in already, or has no picture: nothing to write.
    Nothing,
    /// The atlas has no room for the picture now. It is not blank: the
    /// next tile asks for it again, once something was released.
    NoRoom,
}

struct Entry {
    cell: Cell,
    holds: u32,
}

/// The glyphs of an atlas by a host's key for them, their cells and their holds.
pub struct GlyphAtlasBook<K> {
    allocator: GlyphAtlasAllocator,
    entries: HashMap<K, Entry>,
    /// The glyphs nothing holds, which a full atlas gives up.
    idle: HashSet<K>,
    /// The glyphs their source draws nothing for.
    blank: HashSet<K>,
}

impl<K: Hash + Eq + Clone> GlyphAtlasBook<K> {
    pub fn new(side: u32) -> GlyphAtlasBook<K> {
        GlyphAtlasBook { allocator: GlyphAtlasAllocator::new(side), entries: HashMap::new(), idle: HashSet::new(), blank: HashSet::new() }
    }

    /// The side of the atlas, in texels.
    pub fn side(&self) -> u32 {
        self.allocator.side()
    }

    /// The glyphs that have a picture in the atlas.
    pub fn glyph_count(&self) -> usize {
        self.entries.len()
    }

    /// Whether the glyph was drawn already: it has a picture in, or is known to have none.
    pub fn is_known(&self, key: &K) -> bool {
        self.entries.contains_key(key) || self.blank.contains(key)
    }

    /// One more hold of a glyph that is in.
    pub fn hold(&mut self, key: &K) -> Hold {
        match self.entries.get_mut(key) {
            Some(entry) => {
                entry.holds += 1;
                self.idle.remove(key);
                Hold::Held([entry.cell.x as f32, entry.cell.y as f32])
            }
            None if self.blank.contains(key) => Hold::Blank,
            None => Hold::Absent,
        }
    }

    /// Gives back one hold of a glyph.
    pub fn release(&mut self, key: &K) {
        if let Some(entry) = self.entries.get_mut(key)
            && entry.holds > 0
        {
            entry.holds -= 1;
            if entry.holds == 0 {
                self.idle.insert(key.clone());
            }
        }
    }

    /// Takes a picture just drawn in, of `width` by `height` texels, held
    /// by nothing yet: zero by zero for a glyph with nothing to draw,
    /// which is remembered as blank. The room comes from what the atlas
    /// has left, then from the glyphs nothing holds, all given up at once.
    pub fn place(&mut self, key: K, width: u32, height: u32) -> Placed {
        if self.entries.contains_key(&key) {
            return Placed::Nothing;
        }
        if width == 0 || height == 0 {
            self.blank.insert(key);
            return Placed::Nothing;
        }
        let Some(cell) = self.make_room(width, height) else {
            return Placed::NoRoom;
        };
        self.blank.remove(&key);
        self.idle.insert(key.clone());
        self.entries.insert(key, Entry { cell, holds: 0 });
        Placed::Cell(cell)
    }

    fn make_room(&mut self, width: u32, height: u32) -> Option<Cell> {
        if let Some(cell) = self.allocator.allocate(width, height) {
            return Some(cell);
        }
        if self.idle.is_empty() {
            return None;
        }
        for key in self.idle.drain() {
            if let Some(entry) = self.entries.remove(&key) {
                self.allocator.release(entry.cell);
            }
        }
        self.allocator.allocate(width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_fill_a_shelf_then_start_another_below_the_empty_band() {
        let mut allocator = GlyphAtlasAllocator::new(64);
        // 20 texels and the gutter round up to 24: two fit a row of 64.
        let first = allocator.allocate(20, 10).unwrap();
        assert_eq!(first, Cell { x: 0, y: 4, width: 24, height: 12 });
        assert_eq!(allocator.allocate(20, 10).unwrap(), Cell { x: 24, y: 4, width: 24, height: 12 });
        assert_eq!(allocator.allocate(20, 10).unwrap(), Cell { x: 0, y: 16, width: 24, height: 12 });
        // Another height is another shelf.
        assert_eq!(allocator.allocate(20, 20).unwrap().y, 28);
        assert_eq!(allocator.allocate(0, 5), None);
        assert_eq!(allocator.allocate(100, 5), None);
    }

    #[test]
    fn a_cell_given_back_is_the_next_one_of_its_size() {
        let mut allocator = GlyphAtlasAllocator::new(64);
        let cell = allocator.allocate(20, 10).unwrap();
        allocator.allocate(20, 10).unwrap();
        allocator.release(cell);
        // Another picture of the cell's size, after the rounding.
        assert_eq!(allocator.allocate(21, 9).unwrap(), cell);
    }

    #[test]
    fn a_glyph_is_absent_until_drawn_then_held_from_its_cell() {
        let mut book: GlyphAtlasBook<&str> = GlyphAtlasBook::new(64);
        assert_eq!(book.hold(&"a"), Hold::Absent);
        assert!(!book.is_known(&"a"));
        let Placed::Cell(cell) = book.place("a", 20, 10) else { panic!("room") };
        assert_eq!(book.place("a", 20, 10), Placed::Nothing);
        assert_eq!(book.hold(&"a"), Hold::Held([cell.x as f32, cell.y as f32]));
        assert_eq!(book.place(" ", 0, 0), Placed::Nothing);
        assert_eq!(book.hold(&" "), Hold::Blank);
        assert!(book.is_known(&" "));
        assert_eq!(book.glyph_count(), 1);
    }

    #[test]
    fn a_full_atlas_gives_up_the_glyphs_nothing_holds_and_keeps_the_held() {
        // Rows of 16 texels below the band of 4: three rows of four cells of 16.
        let mut book: GlyphAtlasBook<u32> = GlyphAtlasBook::new(64);
        for key in 0..12 {
            assert!(matches!(book.place(key, 12, 12), Placed::Cell(_)), "{key}");
            book.hold(&key);
        }
        assert_eq!(book.place(12, 12, 12), Placed::NoRoom);
        // Released, a glyph stays where it is: a tile that comes back finds it.
        for key in 0..6 {
            book.release(&key);
        }
        assert!(matches!(book.hold(&0), Hold::Held(_)));
        // The atlas is full: the five nothing holds go at once for the new one.
        assert!(matches!(book.place(12, 12, 12), Placed::Cell(_)));
        assert_eq!(book.hold(&1), Hold::Absent);
        assert!(matches!(book.hold(&0), Hold::Held(_)));
        assert!(matches!(book.hold(&11), Hold::Held(_)));
        assert_eq!(book.glyph_count(), 8);
    }
}
