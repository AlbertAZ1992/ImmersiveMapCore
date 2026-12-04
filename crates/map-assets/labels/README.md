# The label atlases and the POI sprites

The files the labels are drawn from: the two text atlases with their glyph metrics, and the POI sprites with their layout. This is their source: `bake/` makes them, and every port reads this copy. The web and Android take the files from their pin of this repository. `text-layout` bundles the two metrics files by path, and the renderers take the images from their hosts. The Swift repository, [artembobkin/ImmersiveMap](https://github.com/artembobkin/ImmersiveMap), converts the text atlases into raw `.bgra` of its own, since SwiftPM takes a package's resources from the package alone, and checks them against the pixel digests below.

| File | What it is | Size | SHA-256 |
| --- | --- | --- | --- |
| `atlas.webp` | The bold text atlas: Noto Sans Bold, MTSDF, 2048×2048 | 835,876 bytes | `e2c351a545e173089125418263e12334ca9ad253583bbb814445766b9363fe73` |
| `atlas.json` | Its glyph metrics | 87,157 bytes | `3a9628711b59aef8fc8a4056bef171c4198e18d59060093a4c8a89b27970fff7` |
| `atlas_thin.webp` | The thin text atlas: Noto Sans Regular, MTSDF, 2048×2048 | 813,724 bytes | `91a5afba707be9e3c21d68a0e3daa7b1a0581eaa278e438bb2e8cc29bacce389` |
| `atlas_thin.json` | Its glyph metrics | 87,152 bytes | `57d66fdc2b9a867bd4c51562a2b441fda45c0ee7646c3fafbd28dc672d8b0c2d` |
| `poi_sprites.webp` | The POI icons: 5×5 cells of 128 texels, white with the coverage in alpha | 9,146 bytes | `32d406fa8c99152d2d158d6e62595ffff38d1b71dae069d74d889ef8fd870af7` |
| `poi_sprites.json` | The sprites' layout and the Maki icon in each cell | 2,097 bytes | `23afb3eaf426d4236c88c7c48d66648f9af8b7e0e10ade7c80ee42ae4e1c1300` |

The images' decoded pixels, as a renderer uploads them: RGBA with straight alpha, the top row first, 4 bytes a pixel. A port that keeps the pixels rather than the file (Swift's `.bgra`, in its own byte order) checks its copy against these, and an encoder that writes a different file of the same pixels leaves them as they are.

| Image | SHA-256 of the RGBA pixels |
| --- | --- |
| `atlas.webp` | `00e366cffe9ed3208f29c424a6a95f92d61cb24811093b073610fdcca9f52e30` |
| `atlas_thin.webp` | `73faaf3050920e8f28523ba121c4287fef9e57a98f60b7c9cd35e84ecda19f97` |
| `poi_sprites.webp` | `6674fe7a3fedbeb651f883e596d03f656123bf45953f1ec81f7e1a21e140dd11` |

The crate's tests check the files and the pixels against these digests.

All three images are lossless WebP with straight (not premultiplied) alpha. Every channel is data: a decoder must neither premultiply nor convert colours. In a text atlas each of the four channels is a distance (three for the multi-channel field, one for the true distance).

## The text atlases

`bake/bake_text_atlases.sh` renders the glyphs of `bake/charsets/labels-basic.txt` with Viktor Chlumsky's [msdf-atlas-gen](https://github.com/Chlumsky/msdf-atlas-gen) (MTSDF, 64 px glyphs, a distance range of 24, 2048×2048, the origin at the bottom) and encodes each image with `cwebp -lossless -exact`:

```sh
crates/map-assets/labels/bake/bake_text_atlases.sh \
  --font /path/to/NotoSans-Bold.ttf --thin-font /path/to/NotoSans-Regular.ttf
```

It needs msdf-atlas-gen and cwebp, and runs on macOS and Linux. The fonts are not kept here: download them from the [Noto project](https://github.com/notofonts/latin-greek-cyrillic).

A new atlas changes how every port lays text out: `text-layout`'s `PREPARED_TILE_TEXT_REVISION` goes up with it, this file takes the new sizes and digests, and Swift converts its `.bgra` again.

**How the committed atlases were made.** The script moved here from the Swift repository, `Tools/TextAtlas/generate_text_atlas.sh` (last changed in [`1a4f2b96`](https://github.com/artembobkin/ImmersiveMap/commit/1a4f2b96)), which wrote raw BGRA from msdf-atlas-gen's PNG. The web repository's `scripts/encode-atlases.mjs` encoded those as these WebP files; decoded, they are Swift's `.bgra` pixels exactly. The metrics are the values msdf-atlas-gen wrote, with its 17-digit decimals shortened (`1.3620000000000001` is `1.362`, the same double); a new bake writes them as msdf-atlas-gen does. **Which release of Noto Sans and of msdf-atlas-gen made them was not recorded.** Baking with Debian's Noto Sans (2020-12-25) and msdf-atlas-gen 1.4 (built without Skia) gives the same glyphs and the same font metrics, but the glyphs' bounds and the pixels differ, so a new bake moves the text a little, and should be made on purpose.

## The POI sprites

`bake/bake_poi_sprites.mjs` rasterises the [Maki](https://github.com/mapbox/maki) icons, v8.0.1 (commit `9fa4d9df8ba25ce84190ecfb237a14d807e7dfbc`), in headless Chrome, one icon a cell, and encodes the result with cwebp. Swift draws SF Symbols instead, which only Apple platforms have; `poi_sprites.json` names the Maki icon standing in for each symbol. In `bake/`:

```sh
npm ci
node bake_poi_sprites.mjs <work dir>
```

The Maki files are downloaded into the work directory. Chrome is `CHROME` when it is set, else Google Chrome's place on macOS, else `chromium` or `google-chrome` on the path. The script moved here from the web repository's `scripts/build-poi-atlas.mjs`; run on Linux with Chromium, it writes the committed files byte for byte.

## Licences

- **Noto Sans:** the [SIL Open Font License 1.1](https://openfontlicense.org), Copyright 2022 The Noto Project Authors. An atlas rendered from the fonts is not itself a font, but the licence travels with it as a courtesy.
- **Maki:** [CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/). No credit is required.
- **msdf-atlas-gen**, used to bake and not shipped: MIT.
