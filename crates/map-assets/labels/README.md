# The label atlases and the POI sprites

The files the labels are drawn from: the two text atlases with their glyph metrics, and the POI sprites with their layout. This is their source: `bake/` makes them, and every port reads this copy. The web and Android take the files from their pin of this repository. `text-layout` bundles the two metrics files by path, and the renderers take the images from their hosts. The Swift repository, [artembobkin/ImmersiveMap](https://github.com/artembobkin/ImmersiveMap), converts the text atlases into raw `.bgra` of its own, since SwiftPM takes a package's resources from the package alone, and checks them against the pixel digests below.

| File | What it is | Size | SHA-256 |
| --- | --- | --- | --- |
| `atlas.webp` | The bold text atlas: Noto Sans Bold, MTSDF, 2048×2048 | 835,908 bytes | `98ede69fb35bdb78ff8e517e9ac838989137debd9dc9dda1c6b4b521ef99e850` |
| `atlas.json` | Its glyph metrics | 95,681 bytes | `7fe1d572a48a74232661fcba7f6c4f1c79baf0179d44aafba65dbdf8a0b384e2` |
| `atlas_thin.webp` | The thin text atlas: Noto Sans Regular, MTSDF, 2048×2048 | 813,756 bytes | `725ebc02b356d678247de97b7044bad9b75739699d3f7f5b9f73bbb2741fbb99` |
| `atlas_thin.json` | Its glyph metrics | 96,416 bytes | `6557b0a4ebdcc1fbfde0784e41d727c6e8c57f2086e0061267b1dc14182560f6` |
| `poi_sprites.webp` | The POI icons: 5×5 cells of 128 texels, white with the coverage in alpha | 9,146 bytes | `32d406fa8c99152d2d158d6e62595ffff38d1b71dae069d74d889ef8fd870af7` |
| `poi_sprites.json` | The sprites' layout and the Maki icon in each cell | 2,097 bytes | `23afb3eaf426d4236c88c7c48d66648f9af8b7e0e10ade7c80ee42ae4e1c1300` |

The images' decoded pixels, as a renderer uploads them: RGBA with straight alpha, the top row first, 4 bytes a pixel. A port that keeps the pixels rather than the file (Swift's `.bgra`, in its own byte order) checks its copy against these, and an encoder that writes a different file of the same pixels leaves them as they are.

| Image | SHA-256 of the RGBA pixels |
| --- | --- |
| `atlas.webp` | `1d29599c52cb0042bd13e2dd5b34af32aba982b2c1a88b27af2626609f6dd149` |
| `atlas_thin.webp` | `62423df3ec01339073c9d1b226f720072ddf4e8bf65c8d34d6c0ea917604b3fe` |
| `poi_sprites.webp` | `6674fe7a3fedbeb651f883e596d03f656123bf45953f1ec81f7e1a21e140dd11` |

The crate's tests check the files and the pixels against these digests.

All three images are lossless WebP with straight (not premultiplied) alpha. Every channel is data: a decoder must neither premultiply nor convert colours. In a text atlas each of the four channels is a distance (three for the multi-channel field, one for the true distance).

## The text atlases

`bake/bake_text_atlases.sh` renders the glyphs of `bake/charsets/labels-basic.txt` with Viktor Chlumsky's [msdf-atlas-gen](https://github.com/Chlumsky/msdf-atlas-gen) (MTSDF, 64 px glyphs, a distance range of 24, 2048×2048, the origin at the bottom) and encodes each image with `cwebp -lossless -exact`:

```sh
crates/map-assets/labels/bake/bake_text_atlases.sh \
  --font /path/to/NotoSans-Bold.ttf --thin-font /path/to/NotoSans-Regular.ttf
```

It needs msdf-atlas-gen and cwebp, and runs on macOS and Linux. The fonts are not kept here: they come from a tagged release of the [Noto project](https://github.com/notofonts/latin-greek-cyrillic), named below with the tools, so a bake on either system starts from the same files.

A new atlas changes how every port lays text out: `text-layout`'s `PREPARED_TILE_TEXT_REVISION` goes up with it, this file takes the new sizes and digests, and Swift converts its `.bgra` again.

**The inputs of the committed atlases.** A bake with these makes the committed files byte for byte, as two bakes on Linux did, one from the release's unhinted fonts and one from its hinted ones. A bake on a Mac has not been tried yet:

- **The fonts:** Noto Sans **v2.010**, the Noto project's release [`NotoSans-v2.010`](https://github.com/notofonts/latin-greek-cyrillic/releases/tag/NotoSans-v2.010), `NotoSans-v2.010.zip` (SHA-256 `450294e605a6b3a163d96ecf60649030a86ec2fe1a2002649811fe20bec77e99`). The bold atlas is `NotoSans/unhinted/ttf/NotoSans-Bold.ttf` (`1609720b19d1e6e8717a34bf7b2fb68fec1f65c3eae6a7382877655bfd68e1a9`), the thin one `NotoSans/unhinted/ttf/NotoSans-Regular.ttf` (`32d4b8fb38b36827079df605879e3d463c348d0058135135c6459824eeb12440`). The release's hinted fonts bake the same files: msdf-atlas-gen reads the outlines unhinted.
- **msdf-atlas-gen 1.4** on **msdfgen 1.13.1**, built as Homebrew builds them (`brew install msdf-atlas-gen`): without Skia (`-DMSDF_ATLAS_USE_SKIA=OFF`, `-DMSDFGEN_USE_SKIA=OFF`), msdfgen as its own library (`-DMSDF_ATLAS_MSDFGEN_EXTERNAL=ON`), no Artery Font. On Linux, the same from the tags' sources, `v1.4.tar.gz` (SHA-256 `57db9548b30905b18640ceab5011144e9d362f33a53748bef6be53dd743c9992`) and msdfgen's `v1.13.1.tar.gz`. Skia changes how overlapping contours are joined, and so the pixels.
- **cwebp 1.6.0.**

These atlases replace the ones moved from the Swift repository (`Tools/TextAtlas/generate_text_atlas.sh`, last changed in [`1a4f2b96`](https://github.com/artembobkin/ImmersiveMap/commit/1a4f2b96)), whose fonts and tools were not recorded. Those were Noto Sans 2.008, from [googlefonts/noto-fonts](https://github.com/googlefonts/noto-fonts) at `c971829a87` (every glyph's advance matches), a version the Noto project tagged in its sources but never released. Noto Sans 2.010 draws the same glyphs: the new atlases have the old metrics and bounds to the last digit, and differ from the old images in 23 texels (5 bold, 18 thin) by at most 14 of 255 in one channel, so no port's text moves and `PREPARED_TILE_TEXT_REVISION` stays. The metrics are written as msdf-atlas-gen writes them, 17 significant digits where the old files had them shortened (`1.3620000000000001` for `1.362`, the same double). The current release, v2.015, respaces many glyphs (286 of the bold atlas's advances change, by up to 0.07 em); moving to it would be a change of its own, made on purpose.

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
