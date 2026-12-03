// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The files the map's ports read that are not code, one copy each, as the
//! shaders are in `map-shaders`: whatever more than one port reads lives
//! here. So far the overview archive of the globe ([`OVERVIEW`]); the
//! labels' font atlases join at the labels step.
//!
//! The renderers do not depend on this crate: a host hands them the bytes
//! (the native renderer's `TileSettings::overview_archive`), so no library
//! carries an asset it does not ship. What reads it is the tools that write
//! the files into a port: the web's sync, which puts them in
//! `packages/immersive-map/assets`, and Android's build, which puts them in
//! the APK's assets.
//!
//! Each asset's folder has a README saying where the file comes from and
//! under which licence; a change to an asset starts at its source, and the
//! README's digest changes with it (the crate's tests check it).

/// One file: its name in a port's assets folder, and its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// The file's name where a port keeps it, as the web's `assets/overview.pmtiles`.
    pub name: &'static str,
    pub bytes: &'static [u8],
}

/// The overview of the globe: a PMTiles archive whose tiles the renderers
/// lay into the map's own at tile zooms 0 to 7 (the web's
/// `OverviewTileSource`). Three layers: `biome` (the fourteen biomes of
/// RESOLVE Ecoregions 2017, CC BY 4.0, fitted to the Natural Earth coast),
/// `lake` (the Natural Earth 1:110m lakes, zoom 0) and `road` (the Natural
/// Earth 1:10m roads, zooms 2 to 5). Baked by the Swift repository's
/// `Tools/Overview/bake_overview.sh` (`overview/README.md`).
pub static OVERVIEW: Asset = Asset { name: "overview.pmtiles", bytes: include_bytes!("../overview/overview.pmtiles") };

/// The credit the overview's biomes ask for (CC BY 4.0), shown while the
/// map draws them (the web's `overviewCreditText`).
pub const OVERVIEW_CREDIT: &str = "Biomes © RESOLVE, CC BY 4.0";

/// Every asset, the list a port's sync writes.
pub static ASSETS: &[Asset] = &[OVERVIEW];
