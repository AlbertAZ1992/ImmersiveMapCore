// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! Every shader module, put together as a pipeline compiles it and in each
//! of its clip-distance variants, parsed and validated by naga, the shader
//! compiler of wgpu. This is the front end alone, with every capability
//! allowed: the renderer's own tests build the pipelines on a GPU, where a
//! driver and the device's features have their say.

use naga::valid::{Capabilities, ValidationFlags, Validator};

/// Every module's text with its label, both variants where it has them.
fn modules() -> Vec<(String, String)> {
    let mut modules = Vec::new();
    for shader in map_shaders::modules() {
        let code = map_shaders::module(shader.path).unwrap_or_else(|error| panic!("{error}"));
        if map_shaders::has_clip_distance_variants(&code) {
            modules.push((format!("{} (clip distances)", shader.path), map_shaders::clip_distance_variant(&code, true)));
            modules.push((format!("{} (no clip distances)", shader.path), map_shaders::clip_distance_variant(&code, false)));
        } else {
            modules.push((shader.path.to_owned(), code));
        }
    }
    modules
}

#[test]
fn every_module_parses_and_validates() {
    let modules = modules();
    assert!(modules.len() > 20, "only {} modules", modules.len());
    let mut failures = Vec::new();
    for (label, code) in &modules {
        let parsed = match naga::front::wgsl::parse_str(code) {
            Ok(parsed) => parsed,
            Err(error) => {
                failures.push(format!("{label}: {}", error.emit_to_string(code)));
                continue;
            }
        };
        if let Err(error) = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&parsed) {
            failures.push(format!("{label}: {}", error.emit_to_string(code)));
        }
    }
    assert!(failures.is_empty(), "{} of {} modules fail:\n{}", failures.len(), modules.len(), failures.join("\n"));
}

#[test]
fn every_library_is_required_and_every_require_exists() {
    let mut required = std::collections::BTreeSet::new();
    for shader in map_shaders::SHADERS {
        for require in map_shaders::requires(shader.path).unwrap() {
            assert!(map_shaders::source(&require).is_some(), "{} requires {require}, which there is not", shader.path);
            required.insert(require);
        }
    }
    for shader in map_shaders::SHADERS.iter().filter(|shader| map_shaders::is_library(shader.source)) {
        assert!(required.contains(shader.path), "the library {} is required by no shader", shader.path);
    }
}
