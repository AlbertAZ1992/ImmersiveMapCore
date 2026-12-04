// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The labels: place names, POIs, route signs, road names and the names
//! painted on the map (the web's `labels/`). So far their images on the
//! GPU ([`atlases`]); the tiles lay their labels out when a host ships the
//! images (`TileSettings::with_labels`).

pub mod atlases;
