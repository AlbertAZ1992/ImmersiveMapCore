// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The assets are the files their READMEs describe.

use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_overview_is_the_archive_its_readme_records() {
    let readme = include_str!("../overview/README.md");
    let digest = hex(&Sha256::digest(map_assets::OVERVIEW.bytes));
    assert!(readme.contains(&format!("`{digest}`")), "overview.pmtiles changed without its README: its SHA-256 is now {digest}");
    let size = map_assets::OVERVIEW.bytes.len().to_string();
    let grouped: String = size.chars().rev().collect::<Vec<_>>().chunks(3).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join(",").chars().rev().collect();
    assert!(readme.contains(&format!("{grouped} bytes")), "the README's size is not {grouped} bytes");
}

#[test]
fn the_overview_is_a_pmtiles_archive_of_zooms_0_to_7() {
    let bytes = map_assets::OVERVIEW.bytes;
    assert_eq!(&bytes[..7], b"PMTiles");
    assert_eq!(bytes[7], 3, "version 3");
    // The v3 header: min_zoom at byte 100, max_zoom at 101.
    assert_eq!((bytes[100], bytes[101]), (0, 7));
}

#[test]
fn every_asset_has_its_own_name() {
    let mut names: Vec<_> = map_assets::ASSETS.iter().map(|asset| asset.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), map_assets::ASSETS.len());
}
