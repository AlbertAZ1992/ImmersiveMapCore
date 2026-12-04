// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The images the labels are drawn from, as textures (the web's
//! `labels/drawers/label-gpu.ts`, the Swift `TextRenderer` atlases and
//! `PoiSpriteAtlas`): the bold and the thin text atlas, and the POI
//! sprites. The host hands over their files (`map_assets::TEXT_ATLAS`,
//! `THIN_TEXT_ATLAS`, `POI_SPRITES`), lossless WebP decoded with no
//! premultiplication and no colour conversion: every channel of a distance
//! field is data. One mip level and a linear sampler, as on the web.

use std::io::Cursor;
use std::sync::Arc;

/// The files of the label images, as a host ships them.
#[derive(Clone, PartialEq)]
pub struct LabelImages {
    /// The bold text atlas, `map_assets::TEXT_ATLAS`.
    pub text_atlas: Arc<[u8]>,
    /// The thin text atlas, `map_assets::THIN_TEXT_ATLAS`.
    pub thin_text_atlas: Arc<[u8]>,
    /// The POI sprites, `map_assets::POI_SPRITES`.
    pub poi_sprites: Arc<[u8]>,
}

/// The files by their sizes: their bytes are not for a log.
impl std::fmt::Debug for LabelImages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LabelImages")
            .field("text_atlas", &format!("{} bytes", self.text_atlas.len()))
            .field("thin_text_atlas", &format!("{} bytes", self.thin_text_atlas.len()))
            .field("poi_sprites", &format!("{} bytes", self.poi_sprites.len()))
            .finish()
    }
}

/// An image's pixels, RGBA with straight alpha, the top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Decodes a WebP file into RGBA as it is stored: an image without alpha
/// takes an opaque one.
pub fn decode_webp(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    let length = decoder.output_buffer_size().ok_or("too large")?;
    let mut pixels = vec![0u8; length];
    decoder.read_image(&mut pixels).map_err(|error| error.to_string())?;
    if !decoder.has_alpha() {
        pixels = pixels.as_chunks::<3>().0.iter().flat_map(|rgb| [rgb[0], rgb[1], rgb[2], u8::MAX]).collect();
    }
    Ok(RgbaImage { width, height, pixels })
}

/// The label images on the GPU.
pub struct LabelAtlases {
    pub text: wgpu::TextureView,
    pub thin_text: wgpu::TextureView,
    pub poi_sprites: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
}

impl LabelAtlases {
    /// Decodes the images, each on its own thread (about 50 ms an atlas on
    /// a desktop, all before the first frame), and uploads them; an image
    /// that does not decode fails them all.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, images: &LabelImages) -> Result<LabelAtlases, String> {
        let named = [("label text atlas", &images.text_atlas), ("label thin text atlas", &images.thin_text_atlas), ("label POI sprites", &images.poi_sprites)];
        let decoded: Vec<Result<RgbaImage, String>> = std::thread::scope(|scope| {
            let threads: Vec<_> = named.iter().map(|(name, bytes)| scope.spawn(move || decode_webp(bytes).map_err(|why| format!("{name}: {why}")))).collect();
            threads.into_iter().map(|thread| thread.join().unwrap_or_else(|_| Err("the decoder panicked".to_owned()))).collect()
        });
        let [text, thin_text, poi_sprites]: [Result<RgbaImage, String>; 3] = decoded.try_into().map_err(|_| "three images".to_owned())?;
        let upload = |name: &str, image: RgbaImage| -> wgpu::TextureView {
            let size = wgpu::Extent3d { width: image.width, height: image.height, depth_or_array_layers: 1 };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(name),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &image.pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(image.width * 4), rows_per_image: Some(image.height) },
                size,
            );
            texture.create_view(&wgpu::TextureViewDescriptor::default())
        };
        Ok(LabelAtlases {
            text: upload(named[0].0, text?),
            thin_text: upload(named[1].0, thin_text?),
            poi_sprites: upload(named[2].0, poi_sprites?),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor { label: Some("label atlas"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_atlases_decode_to_their_sizes_with_every_channel_kept() {
        for (bytes, side) in [(map_assets::TEXT_ATLAS.bytes, 2048), (map_assets::THIN_TEXT_ATLAS.bytes, 2048), (map_assets::POI_SPRITES.bytes, 640)] {
            let image = decode_webp(bytes).expect("a WebP image");
            assert_eq!((image.width, image.height, image.pixels.len()), (side, side, (side * side * 4) as usize));
        }
        // A distance field keeps colour under a clear alpha: a decoder that
        // premultiplied would zero it. The bold atlas has such texels.
        let atlas = decode_webp(map_assets::TEXT_ATLAS.bytes).expect("the bold atlas");
        assert!(atlas.pixels.as_chunks::<4>().0.iter().any(|texel| texel[3] == 0 && texel[..3].iter().any(|&channel| channel > 0)));
    }

    #[test]
    fn junk_is_no_image() {
        assert!(decode_webp(b"not an image").is_err());
    }
}
