//! Writes what a port of the .imstyle file takes from this crate into a
//! directory: the schema's table (`schema.json`, `schema_json`), the two
//! files an engine ships (`day.imstyle`, `night.imstyle`), and for its
//! tests the example file (`example.imstyle`) with its settings in the
//! engine's shape (`example.json`) and the day's (`day.json`). The Swift
//! engine's `Tools/StyleFile` script runs it:
//!
//! ```sh
//! cargo run -p map-style-file --example port_files -- <directory>
//! ```

use std::path::PathBuf;

fn main() {
    let Some(directory) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: port_files <directory>");
        std::process::exit(2);
    };
    std::fs::create_dir_all(&directory).expect("the directory");
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(directory.join(name), bytes)
            .unwrap_or_else(|error| panic!("{name} not written: {error}"));
    };
    write("schema.json", map_style_file::schema_json().as_bytes());
    write("example.imstyle", map_style_file::example::FILE);
    write("example.json", map_style_file::example::SETTINGS.as_bytes());
    write("day.json", map_style_file::presets::DAY_SETTINGS.as_bytes());
    write("day.imstyle", map_style_file::presets::DAY_FILE);
    write("night.imstyle", map_style_file::presets::NIGHT_FILE);
}
