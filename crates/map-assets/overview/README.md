# The overview archive

`overview.pmtiles` is the overview of the globe the renderers lay into the map's tiles at tile zooms 0 to 7. This is its source: `bake/bake_overview.sh` bakes it (mapshaper and tippecanoe over the RESOLVE and Natural Earth files, with the Python steps beside it), and every port reads this copy. A change to the archive starts here: bake it, commit it with this file's new size and digest, and the ports follow. The web and Android take the file from their pin of this repository. The Swift repository, [artembobkin/ImmersiveMap](https://github.com/artembobkin/ImmersiveMap), keeps a copy, since SwiftPM takes a package's resources from the package alone, and a test there (`OverviewTileSourceTests`) holds the size and the digest below, so the copy and those two values change together.

| | |
| --- | --- |
| Baked by | `bake/bake_overview.sh`. This file was baked by the same script while it lived in the Swift repository, `Tools/Overview/bake_overview.sh` at [`62acae78`](https://github.com/artembobkin/ImmersiveMap/commit/62acae78c1c45ca1f4247697a90ca4e21edd36fc) |
| The Swift copy | `Sources/ImmersiveMap/Tile/Overview/Resources/overview.pmtiles` |
| Size | 5,554,160 bytes |
| SHA-256 | `14ee3851c8e13700402f51e01ea276ab0a1871e34795e9c4c1cd5706aa9d54b2` |

The crate's tests check the file against this digest.

## Baking it

```sh
crates/map-assets/overview/bake/bake_overview.sh <work dir> crates/map-assets/overview/overview.pmtiles
```

It needs mapshaper (npm, with `mapshaper-xl`), tippecanoe, python3 with shapely, curl and unzip. It downloads about 250 MB of sources into the work directory and takes a few minutes.

## What it holds

| Layer | Data | Tile zooms |
| --- | --- | --- |
| `biome` | The 846 ecoregions of RESOLVE Ecoregions 2017 dissolved into 14 biomes, fitted to the Natural Earth 1:50m coast | 0–7 |
| `lake` | The Natural Earth 1:110m lakes | 0 |
| `road` | The Natural Earth 1:10m roads, by rank | 2–5 |

The archive is a contract with the built-in style: its layer names, kinds and ranks are the style's rules (`map-style`'s ground and roads). A new archive that changes them changes the style with it.

## Licences

- **RESOLVE Ecoregions 2017:** [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The map shows the credit `Biomes © RESOLVE, CC BY 4.0` (`map_assets::OVERVIEW_CREDIT`) while it draws the biomes: from zoom 0 up to the overview's `credit_maximum_zoom`, 8 by default.
- **Natural Earth:** public domain. No credit is required.
