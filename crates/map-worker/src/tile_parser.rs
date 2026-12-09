// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The tile parser a worker runs: the full Swift-engine parse (`tile-parse`)
//! behind one call that takes a tile's MVT bytes and returns its GPU arena
//! and the metadata JSON beside it. The labels are laid out with the
//! atlases bundled in `text-layout`, or with the source of glyphs a host
//! brings (`TileParser::with_glyph_source`).

use std::collections::BTreeMap;
use std::sync::Arc;

use map_style::adaptation::{GlyphCoverage, TileLabelDecisions};
use map_style::style::default::{ProtomapsBasemapMapStyle, ProtomapsBasemapTheme};
use map_style::style::{AnyMapStyle, MapStyleRuntime};
use map_style::support::{LabelFallbackPolicy, LabelLanguage};
use serde::{Deserialize, Serialize};
use text_layout::{GlyphSource, TextLayout};
use tile_parse::options::TileParseOptions;
use tile_parse::parser::TileMvtParser;
use tile_parse::tile::Tile;
use tile_parse::unification::TileArenaMeta;

/// What a worker is configured with, as JSON (camelCase).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ParserConfig {
    /// "light" or "night": the built-in palette the theme starts from.
    palette: String,
    /// A whole theme, in place of the palette's.
    theme: Option<ProtomapsBasemapTheme>,
    language: LabelLanguage,
    fallback_policy: LabelFallbackPolicy,
    /// The code points the label atlases carry. Not read where the host
    /// brings its own source of glyphs, which says what it can draw.
    glyphs: Vec<u32>,
    options: OptionsConfig,
}

impl Default for ParserConfig {
    fn default() -> Self {
        ParserConfig { palette: "light".into(), theme: None, language: LabelLanguage::default(), fallback_policy: LabelFallbackPolicy::default(), glyphs: Vec::new(), options: OptionsConfig::default() }
    }
}

/// `TileParseOptions` as the settings tree states it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct OptionsConfig {
    labels_enabled: bool,
    add_test_borders: bool,
    building_minimum_source_zoom: i32,
    building_deepest_source_zoom: Option<i32>,
    ground_flattening_from_tile_zoom: Option<i32>,
    ground_flattening_grid: i32,
    ground_flattening_grid_by_tile_zoom: BTreeMap<String, i32>,
    ground_relief_enabled: bool,
    tree_minimum_source_zoom: Option<i32>,
    tree_maximum_per_tile: i32,
}

impl Default for OptionsConfig {
    fn default() -> Self {
        let basic = TileParseOptions::basic(true, 14);
        OptionsConfig {
            labels_enabled: basic.labels_enabled,
            add_test_borders: basic.add_test_borders,
            building_minimum_source_zoom: basic.building_minimum_source_zoom,
            building_deepest_source_zoom: basic.building_deepest_source_zoom,
            ground_flattening_from_tile_zoom: basic.ground_flattening_from_tile_zoom,
            ground_flattening_grid: basic.ground_flattening_grid,
            ground_flattening_grid_by_tile_zoom: basic.ground_flattening_grid_by_tile_zoom.iter().map(|(z, g)| (z.to_string(), *g)).collect(),
            ground_relief_enabled: basic.ground_relief_enabled,
            tree_minimum_source_zoom: basic.tree_minimum_source_zoom,
            tree_maximum_per_tile: basic.tree_maximum_per_tile,
        }
    }
}

impl OptionsConfig {
    fn build(self) -> Result<TileParseOptions, String> {
        let mut grids = BTreeMap::new();
        for (zoom, grid) in self.ground_flattening_grid_by_tile_zoom {
            grids.insert(zoom.parse::<i32>().map_err(|_| format!("groundFlatteningGridByTileZoom: {zoom} is not a zoom"))?, grid);
        }
        Ok(TileParseOptions::new(
            self.labels_enabled,
            self.add_test_borders,
            self.building_minimum_source_zoom,
            self.building_deepest_source_zoom,
            self.ground_flattening_from_tile_zoom,
            self.ground_flattening_grid,
            grids,
            self.ground_relief_enabled,
            self.tree_minimum_source_zoom,
            self.tree_maximum_per_tile,
        ))
    }
}

/// The metadata beside the arena: the arena's own, its labels among it,
/// and what the planners read.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MetaOut<'a> {
    #[serde(flatten)]
    arena: &'a TileArenaMeta,
    ground_is_flattened: bool,
}

/// The parser as a host's settings configure it.
pub struct TileParser {
    parser: TileMvtParser,
    revision: u32,
    text_revision: u32,
}

/// A parsed tile: the arena the GPU takes and the metadata beside it, as JSON.
pub struct ParsedTile {
    pub arena: Vec<u8>,
    pub meta: String,
}

impl TileParser {
    /// `config` is the JSON of `ParserConfig`. An empty string takes every
    /// default. The labels are set with the bundled atlases' glyphs.
    pub fn new(config: &str) -> Result<TileParser, String> {
        Self::build(config, None)
    }

    /// The parser whose labels are set with a host's own source of glyphs
    /// (`GlyphSource`): a system's fonts, in every script it has a font for.
    pub fn with_glyph_source(config: &str, source: Arc<dyn GlyphSource>) -> Result<TileParser, String> {
        Self::build(config, Some(source))
    }

    fn build(config: &str, source: Option<Arc<dyn GlyphSource>>) -> Result<TileParser, String> {
        let config: ParserConfig = if config.trim().is_empty() { ParserConfig::default() } else { serde_json::from_str(config).map_err(|e| format!("parser config: {e}"))? };
        let style = match (config.theme, config.palette.as_str()) {
            (Some(theme), _) => ProtomapsBasemapMapStyle::new(theme),
            (None, "night") => ProtomapsBasemapMapStyle::night(),
            (None, _) => ProtomapsBasemapMapStyle::default(),
        };
        let runtime = MapStyleRuntime::new(&AnyMapStyle::new(&style));
        let (layout, coverage) = match source {
            Some(source) => {
                let coverage = source.glyph_coverage();
                (Arc::new(TextLayout::with_source(source)), coverage)
            }
            None => (text_layout::bundled(), GlyphCoverage::new(config.glyphs)),
        };
        let decisions = TileLabelDecisions::new(runtime.style.as_ref(), coverage, &config.language, config.fallback_policy);
        let options = config.options.build()?;
        let revision = runtime.prepared_tile_style_revision();
        let text_revision = layout.prepared_tile_text_revision();
        Ok(TileParser { parser: TileMvtParser::with_text_layout(runtime, decisions, options, layout), revision, text_revision })
    }

    /// The version of the prepared arena format: part of the disk cache's identity.
    pub fn format_version(&self) -> u32 {
        tile_parse::unification::PREPARED_FORMAT_VERSION
    }

    /// What tells apart how label text is laid out into a prepared tile,
    /// the source of its glyphs included: part of the disk cache's identity.
    pub fn text_revision(&self) -> u32 {
        self.text_revision
    }

    /// The revision of what the style bakes into a prepared tile: part of the disk cache's identity.
    pub fn style_revision(&self) -> u32 {
        self.revision
    }

    pub fn parse(&self, mvt: &[u8], z: i32, x: i32, y: i32) -> Result<ParsedTile, String> {
        let prepared = self.parser.parse(Tile { x, y, z }, mvt).map_err(|e| format!("{e:?}"))?;
        let meta = MetaOut { arena: &prepared.meta, ground_is_flattened: prepared.result.ground_is_flattened };
        let meta = serde_json::to_string(&meta).map_err(|e| e.to_string())?;
        Ok(ParsedTile { arena: prepared.arena, meta })
    }
}
