// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The map's WGSL shaders: the one copy ImmersiveMap Web and the native
//! renderer read. They sit under `wgsl/` at the paths they have in the web's
//! `packages/immersive-map/src`, which takes them from here.
//!
//! A shader is put together as a pipeline compiles it ([`module`]): a file
//! that starts with `// requires: a.wgsl b.wgsl` is prepended with those
//! files, in that order, each by its path from the file's own directory. A
//! file marked `// library` is only ever part of another ([`is_library`]).
//! A module with the clip-distances markers comes in two variants
//! ([`clip_distance_variant`]): the lines that end in `// clip-distances`
//! are kept where the device has the feature, those that end in
//! `// no-clip-distances` where it has not.

use std::fmt;

/// One shader file: its path under `wgsl/`, with `/` between its parts, and its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shader {
    pub path: &'static str,
    pub source: &'static str,
}

/// Every shader file, sorted by path.
pub static SHADERS: &[Shader] = include!(concat!(env!("OUT_DIR"), "/shaders.rs"));

/// The marker of a line kept only where the device has `clip-distances`.
pub const CLIP_DISTANCES_MARKER: &str = "// clip-distances";
/// The marker of a line kept only where it has not.
pub const NO_CLIP_DISTANCES_MARKER: &str = "// no-clip-distances";

/// Why a module could not be put together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShaderError {
    /// No shader has this path.
    Unknown(String),
    /// A shader requires a file there is not.
    MissingRequire { shader: String, require: String },
}

impl fmt::Display for ShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(path) => write!(f, "no shader {path}"),
            Self::MissingRequire { shader, require } => write!(f, "{shader} requires {require}, which there is not"),
        }
    }
}

impl std::error::Error for ShaderError {}

/// The text of the shader at `path`.
pub fn source(path: &str) -> Option<&'static str> {
    SHADERS.binary_search_by(|shader| shader.path.cmp(path)).ok().map(|index| SHADERS[index].source)
}

/// Whether a shader's text marks it as a library: a part of others, never a module of its own.
pub fn is_library(source: &str) -> bool {
    source.lines().any(|line| line == "// library")
}

/// The paths of the files the shader at `path` requires, in order, resolved
/// from its directory. Only the shader's own line counts: a required file's
/// requires are not followed.
pub fn requires(path: &str) -> Result<Vec<String>, ShaderError> {
    let text = source(path).ok_or_else(|| ShaderError::Unknown(path.to_owned()))?;
    let Some(line) = text.lines().find_map(|line| line.strip_prefix("// requires: ")) else {
        return Ok(Vec::new());
    };
    let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
    Ok(line.split_whitespace().map(|name| resolve(directory, name)).collect())
}

/// `name` read from `directory`, its `.` and `..` parts folded away.
fn resolve(directory: &str, name: &str) -> String {
    let mut parts: Vec<&str> = directory.split('/').filter(|part| !part.is_empty()).collect();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// The shader at `path` as a pipeline compiles it: the files it requires,
/// then its own text, joined by a newline.
pub fn module(path: &str) -> Result<String, ShaderError> {
    let own = source(path).ok_or_else(|| ShaderError::Unknown(path.to_owned()))?;
    let mut parts = Vec::new();
    for require in requires(path)? {
        parts.push(source(&require).ok_or_else(|| ShaderError::MissingRequire { shader: path.to_owned(), require: require.clone() })?);
    }
    parts.push(own);
    Ok(parts.join("\n"))
}

/// The shaders that are modules of their own, not libraries.
pub fn modules() -> impl Iterator<Item = &'static Shader> {
    SHADERS.iter().filter(|shader| !is_library(shader.source))
}

/// Whether a module's text has lines of the clip-distances variants.
pub fn has_clip_distance_variants(code: &str) -> bool {
    code.lines().map(str::trim_end).any(|line| line.ends_with(CLIP_DISTANCES_MARKER) || line.ends_with(NO_CLIP_DISTANCES_MARKER))
}

/// A module's text for a device with or without `clip-distances`: each line
/// that ends in the other variant's marker is dropped.
pub fn clip_distance_variant(code: &str, clip_distances: bool) -> String {
    let drop = if clip_distances { NO_CLIP_DISTANCES_MARKER } else { CLIP_DISTANCES_MARKER };
    code.split('\n').filter(|line| !line.trim_end().ends_with(drop)).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_from_the_shader_directory() {
        assert_eq!(resolve("tile/shaders", "../../globe/shaders/globe.wgsl"), "globe/shaders/globe.wgsl");
        assert_eq!(resolve("tile/shaders", "../relief/shaders/ground-relief.wgsl"), "tile/relief/shaders/ground-relief.wgsl");
        assert_eq!(resolve("shadows/shaders", "shadow.wgsl"), "shadows/shaders/shadow.wgsl");
        assert_eq!(resolve("", "./a.wgsl"), "a.wgsl");
    }

    #[test]
    fn the_shaders_are_sorted_and_found_by_path() {
        assert!(SHADERS.windows(2).all(|pair| pair[0].path < pair[1].path));
        assert!(source("tile/shaders/tile.wgsl").is_some());
        assert_eq!(source("tile/shaders/none.wgsl"), None);
        assert_eq!(module("none.wgsl"), Err(ShaderError::Unknown("none.wgsl".to_owned())));
    }

    #[test]
    fn a_module_is_its_requires_then_itself() {
        let path = "shadows/shaders/ground-shadow-mask.wgsl";
        assert_eq!(requires(path).unwrap(), ["shadows/shaders/shadow.wgsl"]);
        assert_eq!(module(path).unwrap(), format!("{}\n{}", source("shadows/shaders/shadow.wgsl").unwrap(), source(path).unwrap()));
    }

    #[test]
    fn the_variants_keep_their_own_lines() {
        let code = "a\nb // clip-distances\nc // no-clip-distances  \nd";
        assert!(has_clip_distance_variants(code));
        assert_eq!(clip_distance_variant(code, true), "a\nb // clip-distances\nd");
        assert_eq!(clip_distance_variant(code, false), "a\nc // no-clip-distances  \nd");
        assert!(!has_clip_distance_variants("a\nb"));
    }
}
