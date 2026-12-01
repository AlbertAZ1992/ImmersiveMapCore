// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! Lists every `.wgsl` file under `wgsl/` into `$OUT_DIR/shaders.rs`, each
//! as its path and its text, so the crate carries the shaders it is given
//! with no list kept by hand.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
    for path in std::fs::read_dir(dir).expect("a readable directory").map(|entry| entry.expect("an entry").path()) {
        if path.is_dir() {
            walk(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "wgsl") {
            files.push(path);
        }
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("wgsl");
    println!("cargo::rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    walk(&root, &mut files);
    // Sorted by the path as the crate names it, so a search by path can halve.
    let mut shaders: Vec<(String, &PathBuf)> = files.iter().map(|file| (file.strip_prefix(&root).expect("under wgsl/").components().map(|part| part.as_os_str().to_str().expect("a UTF-8 path")).collect::<Vec<_>>().join("/"), file)).collect();
    shaders.sort();
    let mut out = String::from("&[\n");
    for (path, file) in &shaders {
        writeln!(out, "    Shader {{ path: {path:?}, source: include_str!({:?}) }},", file.display().to_string()).expect("a string takes writes");
    }
    out.push_str("]\n");
    std::fs::write(Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("shaders.rs"), out).expect("a writable OUT_DIR");
}
