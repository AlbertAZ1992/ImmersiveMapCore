//! Pack a small gzip XYZ release from its checksummed manifest.
//! cargo run -p pmtiles --example pack_region -- <release-directory> <output.pmtiles>
use pmtiles::{Compression, TileType, WriterTile, tile_id, write_archive_with_metadata};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn coordinates(path: &str) -> Result<(u8, u32, u32)> {
    let path = path.strip_suffix(".pbf").ok_or("expected a .pbf tile")?;
    let mut parts = path.split('/');
    let z = parts.next().ok_or("missing zoom")?.parse()?;
    let x = parts.next().ok_or("missing x")?.parse()?;
    let y = parts.next().ok_or("missing y")?.parse()?;
    if tile_id(z, x, y).is_none() || path != format!("{z}/{x}/{y}") {
        return Err("invalid tile path".into());
    }
    Ok((z, x, y))
}

fn checked_tile(directory: &Path, row: &Value) -> Result<WriterTile> {
    let path = row["path"].as_str().ok_or("missing tile path")?;
    let (z, x, y) = coordinates(path)?;
    let data = fs::read(directory.join(path))?;
    if !data.starts_with(&[31, 139, 8])
        || row["gzipSha256"] != format!("{:x}", Sha256::digest(&data))
    {
        return Err(format!("invalid compressed tile: {path}").into());
    }
    Ok(WriterTile { z, x, y, data })
}

fn pack(directory: &Path) -> Result<Vec<u8>> {
    let manifest: Value = serde_json::from_slice(&fs::read(directory.join("manifest.json"))?)?;
    if manifest["contentEncoding"] != "gzip" || !manifest["vector_layers"].is_array() {
        return Err("expected a gzip vector release with a layer schema".into());
    }
    let rows = manifest["tiles"].as_array().ok_or("missing tiles")?;
    let mut tiles = Vec::new();
    let mut size = 0;
    for row in rows {
        let tile = checked_tile(directory, row)?;
        size += tile.data.len();
        if size > 512 * 1024 * 1024 {
            return Err("split releases larger than 512 MiB before packing".into());
        }
        tiles.push(tile);
    }
    let metadata = json!({
        "name": "EveryCityMap",
        "attribution": manifest["attribution"],
        "sources": manifest["sources"],
        "vector_layers": manifest["vector_layers"]
    });
    Ok(write_archive_with_metadata(
        tiles,
        Compression::Gzip,
        TileType::Mvt,
        &metadata.to_string(),
    )?)
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, output] = args.as_slice() else {
        return Err("expected release directory and output.pmtiles".into());
    };
    let bytes = pack(Path::new(source))?;
    let mut file = File::create_new(output)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    println!("Wrote {} bytes", bytes.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::coordinates;
    #[test]
    fn accepts_only_canonical_xyz_paths() {
        assert_eq!(coordinates("14/45/80.pbf").unwrap(), (14, 45, 80));
        for bad in [
            "../1/1.pbf",
            "1/2/0.pbf",
            "01/0/0.pbf",
            "1/0/0/1.pbf",
            "1/0/0.png",
        ] {
            assert!(coordinates(bad).is_err());
        }
    }
}
