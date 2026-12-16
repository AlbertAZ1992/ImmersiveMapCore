# ImmersiveMap Core

[![License](https://img.shields.io/github/license/artembobkin/ImmersiveMapCore?style=flat-square)](LICENSE)

ImmersiveMap Core is the Rust code the ports of [ImmersiveMap](https://github.com/artembobkin/ImmersiveMap), the Swift and Metal map engine for Apple platforms, have in common. Most of it knows nothing of a host: no browser, no GPU API, no IO. A host fetches the bytes and draws the result, and everything between is here. `map-render` is the exception: the native renderer, which draws with wgpu and loads the tiles itself, for the hosts that have no renderer of their own.

It is used by [ImmersiveMap Web](https://github.com/artembobkin/ImmersiveMapWeb), where it is compiled to WebAssembly and draws with its own TypeScript renderer, and by [ImmersiveMap Android](https://github.com/artembobkin/ImmersiveMapAndroid), which draws with `map-render`.

## Crates

| Crate | What it does |
| --- | --- |
| `pmtiles` | The PMTiles v3 format: the header, the directories, the Hilbert tile id, the walk of an archive's directories, a writer. |
| `mvt` | A zero-copy Mapbox Vector Tile decoder. |
| `map-style` | The tile schema, the map style with its themes, and the adaptation of labels (language, romanization, glyph coverage). |
| `tile-parse` | The whole parse of a map tile into the arena the GPU takes: ground, buildings, trees, lines, roads, labels. |
| `tile-flattening` | The ground flattener: stacked painted rings in, one layer of triangles that do not overlap out. |
| `tile-prep` | A small MVT to vertex and index buffer preparer. |
| `text-layout` | The layout of label text over the bundled font atlases' metrics. |
| `system-glyphs` | The glyphs of the system's fonts for a host that names no glyph of a font (a browser's canvas, Android's `Paint`): the map's text cut into pieces, a character with its marks or a word of a script that joins its letters, that the host measures and draws whole, in reading order, numbered per tile or for the process. |
| `ground-relief` | The decode of terrain tiles (Terrarium and Mapbox, WebP or PNG) to half-float heights. |
| `layer-mesh` | The layers of an app's own data: GeoJSON to flat shapes, shapes to a mesh, the mesh file. |
| `model-tile` | The model tile's format, read and written. |
| `map-frame` | The per-frame logic: the tile placement planner, the label collision solve, the pin collision layout, the tile grid's frame. |
| `tile-loading` | The rules of loading the tiles that no host owns: when a tile that failed is asked for again, by pauses that grow with its failures, and what the network coming back frees. No network, no clock and no timer. |
| `map-worker` | What a host's worker runs: the tile parse as the settings configure it, the decode of a model tile. |
| `map-render` | The native renderer: the tiles loaded by address, the hosted ones by default, or from a PMTiles archive (a file, or HTTP range requests), with a cache on disk, parsed on loader threads and drawn with wgpu on the shaders of `map-shaders`: the ground and the roads, the labels, the buildings and the trees among them (with the tree model a host hands it, `TileSettings::with_tree_model`). The labels' text comes from the baked atlases, or from the host's fonts (`TileSettings::with_system_glyphs`), drawn into an atlas as the tiles first show it. A tile that failed is asked for again by the rules of `tile-loading`. A host hands it a surface and the gestures, draws a frame when `MapEngine::retry_after` is up, and tells it of the network's return (`network_returned`). Not built for WebAssembly. |
| `map-shaders` | The map's WGSL shaders, the one copy the web and the native renderer read, and the rule that puts a module together from the files it requires. |
| `map-assets` | The files the ports read that are not code, one copy each: the overview archive of the globe, laid into the tiles of zooms 0 to 7, the label atlases and the POI sprites, and the tree model. |
| `map-style-file` | The .imstyle file, the map's settings as protobuf: the schema in `proto/` (the one description every port reads and checks a file by, each setting's range in it), the read, the write and the check of a file, and the schema's table for the ports without protobuf reflection. |

The shaders are the one part that is not Rust. They live in `crates/map-shaders/wgsl`, at the paths they have in ImmersiveMap Web's `packages/immersive-map/src`, and a shader is changed here, never in a port. The crate's tests run every module, in each of its clip-distance variants, through naga's parser and validator.

The same goes for the assets in `crates/map-assets`: whatever more than one port reads has one copy, here. Each asset's folder has a README saying where the file comes from and under which licence. The overview archive (`overview/overview.pmtiles`) is baked here by `overview/bake/bake_overview.sh`, so a change to it starts here, and its README's digest changes with it. The label atlases and the POI sprites are baked in `labels/bake` the same way, and the tree model (`trees/tree_broadleaf.immtree`) was made once and is kept, with no bake. The Swift repository keeps a copy of the file and checks it against that digest. The renderers don't depend on the crate: a host ships the archive and hands its bytes to `map-render` (`TileSettings::with_overview`), with `OverviewSettings` for whether it is laid in and up to which zoom its credit (`Biomes © RESOLVE, CC BY 4.0`) is shown, 8 by default.

## Building and testing

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --exclude map-render --target wasm32-unknown-unknown
```

`map-render`'s tests draw on the machine's GPU (Vulkan first; `WGPU_BACKEND` names another) and skip themselves without one. `cargo run -p map-render --example frame` draws one frame of any place into an image, to look at what it draws without a device. `cargo run --release -p map-render --example loading` measures how long the tiles of a camera take to load, and how long a map takes to fill in after the network comes back.

Some tests read real tiles from a `fixtures` directory at the root of the workspace and skip themselves without it. ImmersiveMap Web downloads them (`npm run fixtures` there), and a symbolic link to its `fixtures` directory is enough. `FIXTURES` names another directory.

### On an Android device

```sh
rustup target add aarch64-linux-android
scripts/test-android.sh
```

The script builds the tests for `aarch64-linux-android` with the NDK's clang (`ANDROID_NDK_HOME`, else the newest NDK in `$ANDROID_HOME/ndk`), pushes them and the fixtures to the device `adb` sees, and runs each one there with `FIXTURES` naming the pushed fixtures. It fails if a test fails, if a fixture test skips although the fixtures were pushed, or if a GPU test skips: there `map-render` draws on the device's GPU and driver and builds every shader into pipelines.

## Using it from a host

The crates are not on crates.io. A host names them as git dependencies:

```toml
[dependencies]
tile-parse = { git = "https://github.com/artembobkin/ImmersiveMapCore" }
```

To work on the core and a host together, point the host at a local checkout with a `[patch]` section in its `Cargo.toml`:

```toml
[patch."https://github.com/artembobkin/ImmersiveMapCore"]
tile-parse = { path = "../ImmersiveMapCore/crates/tile-parse" }
```

## License

MIT, see [LICENSE](LICENSE).
