// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The screen labels: the frame's decisions, their upload and their draws in
//! the overlay pass (the web's `ScreenLabelSubsystem` and `LabelGpu`, the
//! Swift `ScreenLabelSubsystem`), with `label-text.wgsl`.
//!
//! The tile subsystem hands the frame's label sources over
//! ([`SharedLabelSources`]) as it plans its placements; this subsystem,
//! updated after it, decides the labels ([`BaseLabelPrepare`]) and draws
//! every visible tile's label runs: the POIs' discs first, then the route
//! plates over them, then every name's text over both (a sign's number is a
//! glyph run of its own), then the road names, one draw per road tile, with
//! the glyphs laid along their roads by the frame's road glyph records.
//! Each draw is one instance whose record (80 bytes, `LabelDraw`) carries
//! its style and the first label (or road glyph) of its tile.
//!
//! The road names hide behind nothing yet: the scene test against the
//! world's depth waits for the buildings (step 5), so the road scene is
//! bound switched off.

use std::future::Future;
use std::sync::{Arc, Mutex};

use map_style::style::{LabelFontWeight, LabelOpacity, LabelOpacityFrame, LabelTextStyle, RouteShieldShape};
use tile_parse::prepared_labels::RouteShieldRunStyle;

use super::atlases::LabelAtlases;
use super::cache::{LabelSource, record};
use super::prepare::{BaseLabelPrepare, LabelBaseSettings, LabelFrameInput, ROAD_GLYPH_FLOATS};
use super::tile_labels::{LABEL_VERTEX_BYTES, TileLabels};
use crate::frame::{FrameContext, FrameFormats, RenderSubsystem};
use crate::render_layer::{RenderLayer, RenderPassAvailability};

/// The frame's label sources, written by the tile subsystem as it plans and
/// read by the labels after it.
pub type SharedLabelSources = Arc<Mutex<Vec<LabelSource>>>;

/// `LabelFrame`: the screen matrix and the pixels per point, padded to 80 bytes.
pub const LABEL_FRAME_BYTES: u64 = 80;
/// `LabelDraw`.
pub const LABEL_DRAW_BYTES: u64 = 80;
/// `RoadLabelScene`: two matrices, the eye and the switch, the viewport, padded.
pub const ROAD_LABEL_SCENE_BYTES: u64 = 160;
/// A road glyph's record (`RoadGlyphRecord`).
const ROAD_GLYPH_RECORD_BYTES: u64 = (ROAD_GLYPH_FLOATS * 4) as u64;

/// The four pipelines of `label-text.wgsl`'s screen labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pipeline {
    Poi,
    RouteShield,
    Text,
    RoadText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Atlas {
    Bold,
    Thin,
    Poi,
}

/// One draw of the frame: a run of a tile's label vertices.
struct DrawCall {
    pipeline: Pipeline,
    atlas: Atlas,
    tile: Arc<TileLabels>,
    byte_offset: u64,
    vertex_count: u32,
    instance: u32,
}

/// The two lines of `label-text.wgsl` that read the road names' scene
/// depth, and what they become to read it as a float texture.
const SCENE_DEPTH_AS_FLOAT: [(&str, &str); 2] = [("var sceneDepth: texture_depth_2d;", "var sceneDepth: texture_2d<f32>;"), ("textureLoad(sceneDepth, min(pixel, size - 1u), 0);", "textureLoad(sceneDepth, min(pixel, size - 1u), 0).r;")];

/// `label-text.wgsl` with the road names' scene depth read as a float
/// texture where it can be: GLSL cannot load from a depth texture, and a
/// depth texture binds as an unfilterable float one on every backend. The
/// rest of the shader is the web's, unchanged. Returns the source and
/// whether it reads the depth as a float: a shader whose lines changed is
/// taken as it is, with its depth binding, and the road names are dropped
/// with a warning where a backend cannot build it.
fn label_text_source(source: &str) -> (String, bool) {
    if SCENE_DEPTH_AS_FLOAT.iter().any(|(from, _)| source.matches(from).count() != 1) {
        log::warn!("label-text.wgsl reads its scene depth in a new way: it is taken as it is, and the road names need a backend that loads depth textures");
        return (source.to_string(), false);
    }
    (SCENE_DEPTH_AS_FLOAT.iter().fold(source.to_string(), |source, (from, to)| source.replace(from, to)), true)
}

fn storage(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(16), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
}

/// A buffer `current` bytes long grown to hold `needed`: doubled until it does.
fn grown_size(current: u64, needed: u64) -> u64 {
    let mut size = current.max(256);
    while size < needed {
        size *= 2;
    }
    size
}

/// The colour a label wears at a point of the globe's handover to the plane:
/// the globe's at 0, its own at 1 and wherever it states no globe colour.
pub fn color_at_handover(sphere: Option<[f32; 3]>, own: [f32; 3], handover: f64) -> [f32; 3] {
    let Some(sphere) = sphere else { return own };
    let t = handover.clamp(0.0, 1.0) as f32;
    [0, 1, 2].map(|channel| sphere[channel] + (own[channel] - sphere[channel]) * t)
}

/// A text style's draw record: fill, halo, halo width and fill bias in pixels, opacity, halo softness.
pub fn text_style_record(style: &LabelTextStyle, handover: f64, pixels_per_point: f64, opacity: f32) -> [f32; 16] {
    let fill = color_at_handover(style.sphere_fill_color, style.fill_color, handover);
    let stroke = color_at_handover(style.sphere_stroke_color, style.stroke_color, handover);
    let ppp = pixels_per_point as f32;
    let mut f = [0.0; 16];
    f[..3].copy_from_slice(&fill);
    f[3] = 1.0;
    f[4..7].copy_from_slice(&stroke);
    f[7] = 1.0;
    f[12] = style.halo_em * style.size_points * ppp;
    f[13] = style.embolden_points * ppp;
    f[14] = opacity;
    f[15] = style.halo_softness.clamp(0.0, 1.0);
    f
}

/// A POI disc's draw record: the plate's colour, the icon white, the opacity.
pub fn poi_style_record(style: &LabelTextStyle, opacity: f32) -> [f32; 16] {
    let mut f = [0.0; 16];
    f[..3].copy_from_slice(&style.fill_color);
    f[3] = 1.0;
    f[4..8].fill(1.0);
    f[14] = opacity;
    f
}

/// A route plate's draw record: fill, border, band, border width, corner radius, band share, shape.
pub fn route_shield_record(style: &RouteShieldRunStyle) -> [f32; 16] {
    let header = style.header_color.unwrap_or(style.fill_color);
    let mut f = [0.0; 16];
    f[..3].copy_from_slice(&style.fill_color);
    f[3] = 1.0;
    f[4..7].copy_from_slice(&style.border_color);
    f[7] = 1.0;
    f[8..11].copy_from_slice(&header);
    f[11] = 1.0;
    f[12] = style.border_width_points;
    f[13] = style.corner_radius_points;
    f[14] = if style.header_color.is_some() { style.header_fraction } else { 0.0 };
    f[15] = match style.shape {
        RouteShieldShape::Rectangle => 0.0,
        RouteShieldShape::Capsule => 1.0,
        RouteShieldShape::Escutcheon => 2.0,
    };
    f
}

/// The screen labels.
pub struct ScreenLabelSubsystem {
    device: wgpu::Device,
    sources: SharedLabelSources,
    prepare: BaseLabelPrepare,
    label_opacity: LabelOpacity,
    pipelines: [wgpu::RenderPipeline; 3],
    /// `None` where the backend could not build it: the map draws no road names.
    road_pipeline: Option<wgpu::RenderPipeline>,
    frame_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    atlas_groups: [wgpu::BindGroup; 3],
    scene_group: wgpu::BindGroup,
    frame_uniform: wgpu::Buffer,
    label_buffer: wgpu::Buffer,
    road_glyph_buffer: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    draw_buffer: wgpu::Buffer,
    draw_group: wgpu::BindGroup,
    draw_records: Vec<u8>,
    draws: Vec<DrawCall>,
}

impl ScreenLabelSubsystem {
    pub fn new(device: &wgpu::Device, formats: FrameFormats, atlases: LabelAtlases, sources: SharedLabelSources) -> ScreenLabelSubsystem {
        let (source, depth_as_float) = label_text_source(map_shaders::source("labels/shaders/label-text.wgsl").expect("map-shaders has the label shader"));
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("labels"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let scene_sample_type = if depth_as_float { wgpu::TextureSampleType::Float { filterable: false } } else { wgpu::TextureSampleType::Depth };
        let read_only = |binding: u32, visibility: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let uniform = |binding: u32, visibility: wgpu::ShaderStages, size: u64| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(size) },
            count: None,
        };
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("label frame"),
            entries: &[uniform(0, wgpu::ShaderStages::VERTEX, LABEL_FRAME_BYTES), read_only(1, wgpu::ShaderStages::VERTEX), read_only(2, wgpu::ShaderStages::VERTEX)],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("label draws"), entries: &[read_only(0, wgpu::ShaderStages::VERTEX_FRAGMENT)] });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("label atlas"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("road label scene"),
            entries: &[
                uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT, ROAD_LABEL_SCENE_BYTES),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: scene_sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("labels"), bind_group_layouts: &[Some(&frame_layout), Some(&draw_layout), Some(&texture_layout), Some(&scene_layout)], immediate_size: 0 });
        let attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 8, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Sint32, offset: 16, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 3 },
        ];
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        };
        let make = |label: &str, vertex: &str, fragment: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: LABEL_VERTEX_BYTES, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes })],
                },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                // The overlay's own depth, cleared to 1: the fill and halo depths order the glyphs.
                depth_stencil: Some(wgpu::DepthStencilState { format: formats.overlay_depth, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: formats.color, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipelines = [make("labels poi", "labelVertex", "poiSpriteFragment"), make("labels route shield", "labelVertex", "routeShieldFragment"), make("labels text", "labelVertex", "labelTextFragment")];
        // The road names' pipeline is the one a backend may refuse: the map keeps its other labels without it.
        // A shader a backend cannot translate is an internal error, a wrong layout a validation one.
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let road_pipeline = make("labels road text", "roadLabelVertex", "roadLabelTextFragment");
        // Native wgpu settles an error scope as it is popped: one poll reads it.
        let settled = |scope: wgpu::ErrorScopeGuard| {
            let mut popped = std::pin::pin!(scope.pop());
            match popped.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(error) => error,
                std::task::Poll::Pending => None,
            }
        };
        let errors = [settled(internal), settled(validation)];
        let road_pipeline: Option<wgpu::RenderPipeline> = match errors.into_iter().flatten().next() {
            Some(error) => {
                log::warn!("no road names: {error}");
                None
            }
            None => Some(road_pipeline),
        };
        let road_names = road_pipeline.is_some();
        let atlas_group = |view: &wgpu::TextureView, label: &str| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &texture_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&atlases.sampler) }],
            })
        };
        let atlas_groups = [atlas_group(&atlases.text, "label atlas bold"), atlas_group(&atlases.thin_text, "label atlas thin"), atlas_group(&atlases.poi_sprites, "poi sprites")];
        // The road names' scene: off, over a one-texel depth, until there are buildings to hide behind.
        let scene_uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("road label scene"), size: ROAD_LABEL_SCENE_BYTES, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let fallback_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("road label scene fallback"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let fallback_view = fallback_depth.create_view(&wgpu::TextureViewDescriptor::default());
        let scene_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("road label scene"),
            layout: &scene_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: scene_uniform.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&fallback_view) }],
        });
        let frame_uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("label frame"), size: LABEL_FRAME_BYTES, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let label_buffer = storage(device, "label records", 32 * 1024);
        let road_glyph_buffer = storage(device, "road glyph records", ROAD_GLYPH_RECORD_BYTES * 1024);
        let frame_group = Self::frame_group(device, &frame_layout, &frame_uniform, &label_buffer, &road_glyph_buffer);
        let draw_buffer = storage(device, "label draws", 16 * 1024);
        let draw_group = Self::draw_group(device, &draw_layout, &draw_buffer);
        ScreenLabelSubsystem {
            device: device.clone(),
            sources,
            prepare: BaseLabelPrepare::new(LabelBaseSettings { road_names, ..LabelBaseSettings::default() }),
            label_opacity: LabelOpacity::default(),
            pipelines,
            road_pipeline,
            frame_layout,
            draw_layout,
            atlas_groups,
            scene_group,
            frame_uniform,
            label_buffer,
            road_glyph_buffer,
            frame_group,
            draw_buffer,
            draw_group,
            draw_records: Vec::new(),
            draws: Vec::new(),
        }
    }

    fn frame_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: &wgpu::Buffer, labels: &wgpu::Buffer, road_glyphs: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("label frame"),
            layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: labels.as_entire_binding() }, wgpu::BindGroupEntry { binding: 2, resource: road_glyphs.as_entire_binding() }],
        })
    }

    fn draw_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buffer: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("label draws"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] })
    }

    /// The style's label opacity by zoom.
    pub fn set_label_opacity(&mut self, opacity: LabelOpacity) {
        self.label_opacity = opacity;
    }

    /// Whether a label is still fading: the host draws again while one is.
    pub fn is_fading(&self) -> bool {
        self.prepare.fades_active()
    }

    /// The labels the last frame showed, at least partly: the base labels and the road names' instances.
    pub fn shown_count(&self) -> usize {
        self.prepare.alphas().iter().chain(self.prepare.road_alphas()).filter(|&&alpha| alpha > 0.0).count()
    }

    /// The road names the last frame showed, at least partly, one per road and anchor.
    pub fn road_names_shown(&self) -> usize {
        self.prepare.road_alphas().iter().filter(|&&alpha| alpha > 0.0).count()
    }

    fn push_draw(&mut self, pipeline: Pipeline, atlas: Atlas, tile: &Arc<TileLabels>, span: super::tile_labels::LabelVertexSpan, values: [f32; 16], shift: usize) {
        let instance = (self.draw_records.len() as u64 / LABEL_DRAW_BYTES) as u32;
        for value in values {
            self.draw_records.extend_from_slice(&value.to_le_bytes());
        }
        self.draw_records.extend_from_slice(&(shift as i32).to_le_bytes());
        self.draw_records.extend_from_slice(&[0u8; 12]);
        self.draws.push(DrawCall { pipeline, atlas, tile: tile.clone(), byte_offset: span.byte_offset, vertex_count: span.vertex_count, instance });
    }

    /// The frame's draws in their order, with their records.
    fn record_draws(&mut self, handover: f64, pixels_per_point: f64, opacity: LabelOpacityFrame) {
        self.draw_records.clear();
        self.draws.clear();
        let tiles: Vec<(Arc<TileLabels>, usize)> = self.prepare.cache.records.iter().filter(|record| record.count > 0).map(|record| (record.labels.clone(), record.start)).collect();
        for (tile, shift) in &tiles {
            let text = &tile.meta.text;
            for (span, style) in tile.runs.poi_icon_runs.iter().zip(&text.poi_icon_run_styles).filter(|(span, _)| span.vertex_count > 0) {
                self.push_draw(Pipeline::Poi, Atlas::Poi, tile, *span, poi_style_record(style, opacity.opacity(style)), *shift);
            }
        }
        for (tile, shift) in &tiles {
            let text = &tile.meta.text;
            for (span, style) in tile.runs.route_shield_runs.iter().zip(&text.route_shield_run_styles).filter(|(span, _)| span.vertex_count > 0) {
                self.push_draw(Pipeline::RouteShield, Atlas::Poi, tile, *span, route_shield_record(style), *shift);
            }
        }
        for (tile, shift) in &tiles {
            let text = &tile.meta.text;
            for (span, style) in tile.runs.glyph_runs.iter().zip(&text.glyph_run_styles).filter(|(span, _)| span.vertex_count > 0) {
                let atlas = match style.weight {
                    LabelFontWeight::Bold => Atlas::Bold,
                    LabelFontWeight::Thin => Atlas::Thin,
                };
                self.push_draw(Pipeline::Text, atlas, tile, *span, text_style_record(style, handover, pixels_per_point, opacity.opacity(style)), *shift);
            }
        }
        // The road names, after every base label: their shift is the record's first glyph in the frame's glyph records.
        let roads: Vec<(Arc<TileLabels>, LabelTextStyle, usize)> = self.prepare.road_draws.iter().map(|&(index, shift)| {
            let record = &self.prepare.road.records[index];
            (record.labels.clone(), record.style, shift)
        }).collect();
        for (tile, style, shift) in &roads {
            let atlas = match style.weight {
                LabelFontWeight::Bold => Atlas::Bold,
                LabelFontWeight::Thin => Atlas::Thin,
            };
            // The road names stand on the plane alone: the plane's colours.
            self.push_draw(Pipeline::RoadText, atlas, tile, tile.runs.road_glyphs, text_style_record(style, 1.0, pixels_per_point, opacity.opacity(style)), *shift);
        }
    }
}

impl RenderSubsystem for ScreenLabelSubsystem {
    fn name(&self) -> &'static str {
        "screen labels"
    }

    fn layers(&self) -> &'static [RenderLayer] {
        &[RenderLayer::Labels]
    }

    fn update(&mut self, context: &FrameContext, queue: &wgpu::Queue) {
        let sources = std::mem::take(&mut *self.sources.lock().expect("the label sources"));
        let view = context.view;
        let presentation = &view.presentation;
        let input = LabelFrameInput {
            sources: &sources,
            flat: presentation.surface_mode == map_camera::SurfaceMode::Flat,
            projection_view: &view.camera.projection_view,
            eye: view.camera.eye,
            camera_state: presentation.camera_state,
            draw_width: f64::from(context.draw_width),
            draw_height: f64::from(context.draw_height),
            planning_zoom: context.planning_zoom,
            // The targets come finest first.
            tile_zoom_level: view.content.targets.first().map_or(0, |target| target.tile.z),
            pixels_per_point: context.pixels_per_point,
            time_seconds: context.time_seconds,
            flat_render_state: presentation.flat,
            globe: presentation.globe,
        };
        self.prepare.update(&input);
        *self.sources.lock().expect("the label sources") = sources;
        if !self.prepare.has_renderable_labels() {
            self.draws.clear();
            return;
        }
        let opacity = self.label_opacity.frame(context.planning_zoom);
        self.record_draws(context.globe_handover, context.pixels_per_point, opacity);

        // The frame: the screen matrix and the pixels per point, then the records.
        let mut frame = [0u8; LABEL_FRAME_BYTES as usize];
        for (bytes, value) in frame.as_chunks_mut::<4>().0.iter_mut().zip(view.camera.screen.iter().map(|&value| value as f32).chain([context.pixels_per_point as f32])) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        queue.write_buffer(&self.frame_uniform, 0, &frame);
        let records = &self.prepare.cache.frame_records[..self.prepare.cache.label_count * record::FLOATS];
        let record_bytes: Vec<u8> = records.iter().flat_map(|value| value.to_le_bytes()).collect();
        if record_bytes.len() as u64 > self.label_buffer.size() {
            self.label_buffer = storage(&self.device, "label records", grown_size(self.label_buffer.size(), record_bytes.len() as u64));
            self.frame_group = Self::frame_group(&self.device, &self.frame_layout, &self.frame_uniform, &self.label_buffer, &self.road_glyph_buffer);
        }
        queue.write_buffer(&self.label_buffer, 0, &record_bytes);
        let road_records = &self.prepare.road_glyph_records[..self.prepare.road_glyph_count * ROAD_GLYPH_FLOATS];
        if !road_records.is_empty() {
            let road_bytes: Vec<u8> = road_records.iter().flat_map(|value| value.to_le_bytes()).collect();
            if road_bytes.len() as u64 > self.road_glyph_buffer.size() {
                self.road_glyph_buffer = storage(&self.device, "road glyph records", grown_size(self.road_glyph_buffer.size(), road_bytes.len() as u64));
                self.frame_group = Self::frame_group(&self.device, &self.frame_layout, &self.frame_uniform, &self.label_buffer, &self.road_glyph_buffer);
            }
            queue.write_buffer(&self.road_glyph_buffer, 0, &road_bytes);
        }
        if self.draw_records.len() as u64 > self.draw_buffer.size() {
            self.draw_buffer = storage(&self.device, "label draws", grown_size(self.draw_buffer.size(), self.draw_records.len() as u64));
            self.draw_group = Self::draw_group(&self.device, &self.draw_layout, &self.draw_buffer);
        }
        queue.write_buffer(&self.draw_buffer, 0, &self.draw_records);

    }

    fn contribute_availability(&self, availability: &mut RenderPassAvailability) {
        if !self.draws.is_empty() {
            availability.labels_enabled = true;
        }
    }

    fn encode(&self, layer: RenderLayer, pass: &mut wgpu::RenderPass<'_>, _context: &FrameContext) {
        if layer != RenderLayer::Labels || self.draws.is_empty() {
            return;
        }
        pass.set_bind_group(0, &self.frame_group, &[]);
        pass.set_bind_group(1, &self.draw_group, &[]);
        pass.set_bind_group(3, &self.scene_group, &[]);
        let (mut bound_pipeline, mut bound_atlas) = (None, None);
        for draw in &self.draws {
            if bound_pipeline != Some(draw.pipeline) {
                let pipeline = match draw.pipeline {
                    Pipeline::RoadText => self.road_pipeline.as_ref().expect("a road draw has its pipeline"),
                    other => &self.pipelines[other as usize],
                };
                pass.set_pipeline(pipeline);
                bound_pipeline = Some(draw.pipeline);
            }
            if bound_atlas != Some(draw.atlas) {
                pass.set_bind_group(2, &self.atlas_groups[draw.atlas as usize], &[]);
                bound_atlas = Some(draw.atlas);
            }
            pass.set_vertex_buffer(0, draw.tile.buffer.slice(draw.byte_offset..draw.byte_offset + u64::from(draw.vertex_count) * LABEL_VERTEX_BYTES));
            pass.draw(0..draw.vertex_count, draw.instance..draw.instance + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_shader_reads_its_scene_depth_as_the_rewrite_expects() {
        // An edit to these lines of label-text.wgsl shows here, not as road names missing on a GL device.
        let (source, depth_as_float) = label_text_source(map_shaders::source("labels/shaders/label-text.wgsl").expect("the label shader"));
        assert!(depth_as_float);
        assert!(source.contains("var sceneDepth: texture_2d<f32>;") && !source.contains("texture_depth_2d"));
        // A shader read another way is taken as it is.
        assert_eq!(label_text_source("fn main() {}"), ("fn main() {}".to_string(), false));
    }
}
