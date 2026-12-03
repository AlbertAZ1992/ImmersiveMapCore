# The overview archive

`overview.pmtiles` is the overview of the globe the renderers lay into the map's tiles at tile zooms 0 to 7. It is a copy: its source is the bake in the Swift repository, [artembobkin/ImmersiveMap](https://github.com/artembobkin/ImmersiveMap), `Tools/Overview/bake_overview.sh` (mapshaper and tippecanoe over the RESOLVE and Natural Earth files). A change to the archive starts there: bake it, commit it in the Swift repository, then copy it here and update this file's digest and commit.

| | |
| --- | --- |
| Baked by | `Tools/Overview/bake_overview.sh` at [`62acae78`](https://github.com/artembobkin/ImmersiveMap/commit/62acae78c1c45ca1f4247697a90ca4e21edd36fc) |
| The Swift copy | `Sources/ImmersiveMap/Tile/Overview/Resources/overview.pmtiles` |
| Size | 5,554,160 bytes |
| SHA-256 | `14ee3851c8e13700402f51e01ea276ab0a1871e34795e9c4c1cd5706aa9d54b2` |

The crate's tests check the file against this digest.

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
