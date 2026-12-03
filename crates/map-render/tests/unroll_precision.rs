// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The unroll's chart (`globeUnrollChartAE` in `globe/shaders/globe.wgsl`)
//! run on this machine's GPU over the points a vertex stage gives it (a
//! world uv, its unit direction, `sphereWorld` for a camera over southern
//! Germany), against the same chain in f64. Near the view centre a point's
//! angle from it is tiny and its cosine all but 1: there `acos(z / radius)`
//! turns any rounding in the direction's length into a large angle, or
//! into none once the cosine is clamped to 1, more or less of it by driver.
//! On Mesa's drivers (Intel's OpenGL here, llvmpipe, and the web's
//! Chromium on Linux too) every point within about 18 pixels of the centre
//! was charted at it, and the unroll drew wedges fanning out from the
//! centre at zoom 6.1; Mali's were right. The angle is taken with `atan2`,
//! which the direction's length does not change.
//!
//! A vertex stage, not a compute pass: the same function in a compute
//! pass was right on the same driver, which compiles each stage its own
//! way.

use map_render::globe::rotation_matrix;
use map_render::gpu::GpuContext;

/// The camera's pan, 48° N and 10° E as `rotation_matrix` takes them,
/// over the region where the wedges showed.
const CENTRE: (f64, f64) = (48.0, 10.0);

/// A world uv's unit direction, as `globeWorldUVUnitDirection` makes it.
fn unit_direction(u: f64, v: f64) -> [f64; 3] {
    let latitude = (std::f64::consts::PI * (1.0 - 2.0 * v)).sinh().atan();
    let longitude = u * 2.0 * std::f64::consts::PI - std::f64::consts::PI;
    [latitude.cos() * longitude.sin(), latitude.sin(), latitude.cos() * longitude.cos()]
}

/// The world uv of a latitude and longitude, degrees.
fn world_uv(latitude: f64, longitude: f64) -> (f64, f64) {
    let y = latitude.to_radians().tan().asinh();
    ((longitude + 180.0) / 360.0, (1.0 - y / std::f64::consts::PI) / 2.0)
}

/// The sphere's render radius at zoom 6.1 (`globe_radius_scale` 0.14 times 2^floor(zoom)).
fn radius() -> f64 {
    0.14 * 6f64.exp2()
}

/// A screen pixel at zoom 6.1 in world units: the map's width over its pixels.
fn pixel() -> f64 {
    2.0 * std::f64::consts::PI * radius() / (256.0 * 6.1f64.exp2())
}

#[test]
fn the_unroll_chart_is_right_near_the_view_centre() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    // The adapter the engine draws with (`MapEngine::offscreen`).
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })) else {
        eprintln!("no GPU adapter, the unroll precision check is skipped");
        return;
    };
    let gpu = pollster::block_on(GpuContext::new(&adapter)).expect("a device");
    let device = &gpu.device;

    // `sphereWorld` as `GlobeFrameConstants` makes it: the rotation that
    // brings the centre to the view's axis, scaled by the radius, the
    // sphere a radius behind the view.
    let radius = radius();
    let rotation = rotation_matrix(CENTRE.0.to_radians(), CENTRE.1.to_radians());
    let mut sphere_world = [0.0f64; 16];
    for column in 0..4 {
        for row in 0..4 {
            sphere_world[row * 4 + column] = rotation[column * 4 + row];
        }
    }
    for value in &mut sphere_world[..12] {
        *value *= radius;
    }
    sphere_world[14] -= radius;
    let world = |d: [f64; 3]| -> [f64; 3] { std::array::from_fn(|row| sphere_world[row] * d[0] + sphere_world[4 + row] * d[1] + sphere_world[8 + row] * d[2] + sphere_world[12 + row]) };

    // The centre, and points from a thousandth of a pixel to 600 pixels
    // from it, in eight directions, as world uvs. The centre is the
    // direction `sphereWorld` takes to the origin: the rotation's third
    // column.
    let centre = [rotation[8], rotation[9], rotation[10]];
    let (u0, v0) = world_uv(centre[1].asin().to_degrees(), centre[0].atan2(centre[2]).to_degrees());
    let uv_per_pixel = 1.0 / (256.0 * 6.1f64.exp2());
    let mut uvs: Vec<(f64, f64)> = vec![(u0, v0)];
    for step in 0..100 {
        let distance = 1e-3 * (step as f64 / 99.0 * 6e5f64.ln()).exp() * uv_per_pixel;
        for direction in 0..8 {
            let angle = direction as f64 * std::f64::consts::FRAC_PI_4 + 0.1;
            uvs.push((u0 + distance * angle.cos(), v0 + distance * angle.sin()));
        }
    }
    // And the whole planet, the far side too: the coarse tiles there are
    // charted (and cut) in the unroll as well.
    for row in 0..=60 {
        for column in 0..120 {
            uvs.push(((column as f64 + 0.5) / 120.0, 0.02 + 0.96 * row as f64 / 60.0));
        }
    }
    let inputs: Vec<f32> = uvs.iter().flat_map(|&(u, v)| [u as f32, v as f32]).collect();
    let matrix: Vec<f32> = sphere_world.iter().map(|&value| value as f32).collect();
    let globe = map_shaders::module("globe/shaders/globe.wgsl").expect("the globe library");
    // The chart in a vertex stage, as the surfaces take it there (drivers
    // compile a vertex stage on its own terms: a compute pass of the same
    // function was right where the frame's vertices were not): one point
    // a pixel, its chart's bits carried to an integer target.
    const WIDTH: u32 = 128;
    let height = (uvs.len() as u32).div_ceil(WIDTH);
    let code = format!(
        "{globe}
@group(0) @binding(0) var<uniform> frame: ChartFrame;

struct ChartFrame {{
    sphereWorld: mat4x4f,
    radius: vec4f,
}}

struct Charted {{
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) chart: vec2f,
}}

@vertex
fn chartVertex(@location(0) uv: vec2f, @builtin(vertex_index) index: u32) -> Charted {{
    // As globeSurfacePoint takes a vertex to the sphere's world position.
    let unitDirection = globeWorldUVUnitDirection(uv);
    let sphereWorldPosition = (frame.sphereWorld * vec4f(unitDirection, 1.0)).xyz;
    var out: Charted;
    out.chart = globeUnrollChartAE(sphereWorldPosition, frame.radius.x);
    let pixel = vec2f(f32(index % {WIDTH}u), f32(index / {WIDTH}u)) + 0.5;
    let size = vec2f({WIDTH}.0, {height}.0);
    out.position = vec4f(pixel.x / size.x * 2.0 - 1.0, 1.0 - pixel.y / size.y * 2.0, 0.0, 1.0);
    return out;
}}

@fragment
fn chartFragment(in: Charted) -> @location(0) vec4u {{
    return vec4u(bitcast<vec2u>(in.chart), 0u, 1u);
}}
"
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("unroll chart"), source: wgpu::ShaderSource::Wgsl(code.into()) });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("unroll chart"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("chartVertex"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x2] })],
        },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::PointList, ..Default::default() },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("chartFragment"), compilation_options: Default::default(), targets: &[Some(wgpu::TextureFormat::Rgba32Uint.into())] }),
        multiview_mask: None,
        cache: None,
    });
    use wgpu::util::DeviceExt as _;
    let bytes = |values: &[f32]| values.iter().flat_map(|value| value.to_le_bytes()).collect::<Vec<u8>>();
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &bytes(&inputs), usage: wgpu::BufferUsages::VERTEX });
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &bytes(&[matrix.as_slice(), &[radius as f32, 0.0, 0.0, 0.0]].concat()), usage: wgpu::BufferUsages::UNIFORM });
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("charts"),
        size: wgpu::Extent3d { width: WIDTH, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Uint,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row_bytes = WIDTH * 16;
    let readback = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row_bytes * height), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipeline.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
    let view = target.create_view(&Default::default());
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.draw(0..uvs.len() as u32, 0..1);
    }
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row_bytes), rows_per_image: None } },
        wgpu::Extent3d { width: WIDTH, height, depth_or_array_layers: 1 },
    );
    gpu.queue.submit([encoder.finish()]);
    if let Some(error) = pollster::block_on(scope.pop()) {
        panic!("the chart's draw is not valid: {error}");
    }
    readback.slice(..).map_async(wgpu::MapMode::Read, |result| result.expect("mapped"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("the charts drawn");
    let data = readback.slice(..).get_mapped_range().expect("the charts mapped");
    let texels: Vec<f32> = data.as_chunks::<4>().0.iter().map(|word| f32::from_bits(u32::from_le_bytes(*word))).collect();
    let charts: Vec<f32> = texels.as_chunks::<4>().0.iter().take(uvs.len()).flat_map(|texel| [texel[0], texel[1]]).collect();

    // The chart is the arc from the centre along its departure bearing.
    let mut worst = (0.0f64, 0.0f64);
    for (index, &(u, v)) in uvs.iter().enumerate() {
        // The same chain in f64: the arc from the centre along its departure bearing.
        let position = world(unit_direction(u, v));
        let from_centre = [position[0], position[1], position[2] + radius];
        let across = from_centre[0].hypot(from_centre[1]);
        let arc = radius * across.atan2(from_centre[2]);
        let expected = if across > 0.0 { [from_centre[0] / across * arc, from_centre[1] / across * arc] } else { [0.0, 0.0] };
        let got = [f64::from(charts[2 * index]), f64::from(charts[2 * index + 1])];
        assert!(got.iter().all(|value| value.is_finite()), "the chart of a point {:.3} pixels from the centre is {got:?}", (u - u0).hypot(v - v0) / uv_per_pixel);
        let error = (got[0] - expected[0]).hypot(got[1] - expected[1]) / pixel();
        if error > worst.0 {
            worst = (error, arc / pixel());
        }
        // Within the view, half a pixel; past it, where the far side is
        // charted only to be cut, a share of the distance as f32 allows.
        let distance = arc / pixel();
        let allowed = 0.5f64.max(5e-4 * distance);
        assert!(error <= allowed, "the unroll's chart is off by {error:.2} pixels {distance:.1} pixels from the view centre ({u:.5}, {v:.5})");
    }
    eprintln!("{} ({:?}): the chart's worst error is {:.2} pixels, {:.0} pixels from the centre", gpu.adapter_info.name, gpu.adapter_info.backend, worst.0, worst.1);
}
