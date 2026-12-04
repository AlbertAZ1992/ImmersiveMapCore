// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The assets are the files their READMEs describe.

use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The README records the asset's SHA-256 and its size in bytes.
fn assert_recorded(readme: &str, asset: &map_assets::Asset) {
    let digest = hex(&Sha256::digest(asset.bytes));
    assert!(readme.contains(&format!("`{digest}`")), "{} changed without its README: its SHA-256 is now {digest}", asset.name);
    let size = asset.bytes.len().to_string();
    let grouped: String = size.chars().rev().collect::<Vec<_>>().chunks(3).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join(",").chars().rev().collect();
    assert!(readme.contains(&format!("{grouped} bytes")), "the README's size of {} is not {grouped} bytes", asset.name);
}

#[test]
fn the_overview_is_the_archive_its_readme_records() {
    assert_recorded(include_str!("../overview/README.md"), &map_assets::OVERVIEW);
}

#[test]
fn the_label_images_are_the_files_their_readme_records() {
    let readme = include_str!("../labels/README.md");
    for asset in [&map_assets::TEXT_ATLAS, &map_assets::TEXT_ATLAS_METRICS, &map_assets::THIN_TEXT_ATLAS, &map_assets::THIN_TEXT_ATLAS_METRICS, &map_assets::POI_SPRITES, &map_assets::POI_SPRITES_LAYOUT] {
        assert_recorded(readme, asset);
    }
}

/// An image's pixels as a renderer uploads them: RGBA with straight alpha,
/// the top row first, 4 bytes a pixel.
fn rgba_pixels(asset: &map_assets::Asset) -> (u32, u32, Vec<u8>) {
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(asset.bytes)).unwrap_or_else(|why| panic!("{}: {why}", asset.name));
    assert!(decoder.has_alpha(), "{} has alpha", asset.name);
    let (width, height) = decoder.dimensions();
    let mut pixels = vec![0u8; decoder.output_buffer_size().expect("a size")];
    decoder.read_image(&mut pixels).unwrap_or_else(|why| panic!("{}: {why}", asset.name));
    (width, height, pixels)
}

/// The digest a port that keeps the pixels themselves checks its copy
/// against (Swift's `.bgra`, in its own byte order): an encoder that changes
/// the file but not the pixels leaves it as it is.
#[test]
fn the_label_images_decode_to_the_pixels_their_readme_records() {
    let readme = include_str!("../labels/README.md");
    for (asset, side) in [(&map_assets::TEXT_ATLAS, 2048), (&map_assets::THIN_TEXT_ATLAS, 2048), (&map_assets::POI_SPRITES, 640)] {
        let (width, height, pixels) = rgba_pixels(asset);
        assert_eq!((width, height), (side, side), "{}", asset.name);
        let digest = hex(&Sha256::digest(&pixels));
        assert!(readme.contains(&format!("`{digest}`")), "{}'s pixels changed without its README: their SHA-256 is now {digest}", asset.name);
    }
}

#[test]
fn the_metrics_describe_their_images() {
    for (metrics, image) in [(&map_assets::TEXT_ATLAS_METRICS, &map_assets::TEXT_ATLAS), (&map_assets::THIN_TEXT_ATLAS_METRICS, &map_assets::THIN_TEXT_ATLAS)] {
        let text = std::str::from_utf8(metrics.bytes).expect("UTF-8");
        let (width, height, _) = rgba_pixels(image);
        // msdf-atlas-gen's header: the atlas's kind and size, its origin at the bottom.
        for field in ["\"type\":\"mtsdf\"".to_owned(), format!("\"width\":{width}"), format!("\"height\":{height}"), "\"yOrigin\":\"bottom\"".to_owned()] {
            assert!(text.contains(&field), "{} has {field}", metrics.name);
        }
    }
}

#[test]
fn the_label_images_are_lossless_webp() {
    for asset in [&map_assets::TEXT_ATLAS, &map_assets::THIN_TEXT_ATLAS, &map_assets::POI_SPRITES] {
        let bytes = asset.bytes;
        assert_eq!((&bytes[..4], &bytes[8..12]), (&b"RIFF"[..], &b"WEBP"[..]), "{} is a WebP file", asset.name);
        // The first chunk of a simple lossless file is VP8L.
        assert_eq!(&bytes[12..16], b"VP8L", "{} is lossless", asset.name);
    }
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
