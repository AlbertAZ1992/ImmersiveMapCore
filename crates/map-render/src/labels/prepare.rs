// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The frame's label decisions on the CPU: which base labels show, and how
//! far each has faded (the web's `subsystems/base-label-prepare.ts`, the
//! Swift `BaseLabelPrepareSubsystem`).
//!
//! The working set (the labels of the frame's tiles) is packed when the
//! tiles change and reused since; the per-label state of a tile that stays
//! is carried by copying its run. A frame with a moving camera projects the
//! anchors, solves the collisions in one rank order
//! (`map_frame::collisions`), advances the fades in place and writes the
//! records the label shaders read. A frame with a still camera and no fade
//! in flight keeps the last decision. The decision for a pose is made in the
//! frame that renders it, from the numbers that frame draws.
//!
//! Base labels so far: the road names join the solve with step 4c.

use map_camera::CameraState;
use map_frame::collisions::LabelCollisionSolver;
use map_geo::{FlatRenderState, GlobeUniform};

use super::cache::{BaseLabelCache, LabelSource, record, same_sources};
use super::projection::{GlobeLabelFrame, LabelProjectionFrame, LabelProjectionOutputs, project_flat_labels, project_globe_labels};
use crate::globe::GlobeFrameConstants;
use super::visibility::{self, ACTIVE_ALPHA_THRESHOLD, DEFAULT_DISTANCE_RULES, LabelFrameColumns, LocalDetailReach};
use super::working_set::{BaseLabelFadeState, LabelActiveSpans};

/// How the base labels place, fade and reach (the web's `LabelBaseSettings`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelBaseSettings {
    /// The collision grid's cell in layout points.
    pub grid_cell_size_points: f64,
    pub fade_in_seconds: f64,
    pub fade_out_seconds: f64,
    /// The least room between two kept labels, in layout points.
    pub collision_spacing_points: f64,
    /// The smallest a far label shrinks to, 1 for no shrink.
    pub perspective_minimum_scale: f64,
    /// How far from the camera local detail shows, in metres.
    pub local_detail_maximum_distance_meters: f64,
}

impl Default for LabelBaseSettings {
    fn default() -> Self {
        LabelBaseSettings { grid_cell_size_points: 16.0, fade_in_seconds: 0.15, fade_out_seconds: 0.25, collision_spacing_points: 10.0, perspective_minimum_scale: 0.75, local_detail_maximum_distance_meters: 400.0 }
    }
}

/// What the label decisions read of a frame.
pub struct LabelFrameInput<'a> {
    pub sources: &'a [LabelSource],
    /// Whether the frame draws the flat map, rather than the globe or its unroll.
    pub flat: bool,
    /// The CPU's projection-view, column-major.
    pub projection_view: &'a [f64; 16],
    pub eye: [f64; 3],
    pub camera_state: CameraState,
    pub draw_width: f64,
    pub draw_height: f64,
    /// The zoom the tiles are planned by, which the labels answer too.
    pub planning_zoom: f64,
    pub pixels_per_point: f64,
    pub time_seconds: f64,
    pub flat_render_state: FlatRenderState,
    pub globe: GlobeUniform,
}

/// Everything the projection is a function of.
type CameraFingerprint = [f64; 13];

fn camera_fingerprint(frame: &LabelFrameInput) -> CameraFingerprint {
    let state = &frame.camera_state;
    [
        state.center_world_mercator[0],
        state.center_world_mercator[1],
        state.zoom,
        state.bearing,
        state.pitch,
        frame.draw_width.round(),
        frame.draw_height.round(),
        f64::from(u8::from(frame.flat)),
        // The projection also depends on the globe, which can change with an unchanged camera.
        frame.globe.transition,
        frame.globe.radius,
        frame.globe.pan_x,
        frame.globe.pan_y,
        frame.flat_render_state.render_map_size,
    ]
}

/// The frame's label decisions, kept between frames.
#[derive(Default)]
pub struct BaseLabelPrepare {
    settings: LabelBaseSettings,
    pub cache: BaseLabelCache,
    solver: LabelCollisionSolver,
    fade: BaseLabelFadeState,
    spans: LabelActiveSpans,
    sources: Option<Vec<LabelSource>>,
    projected: Option<(CameraFingerprint, f64)>,
    solved: Option<CameraFingerprint>,
    solved_pixels_per_point: f64,
    /// Whether any fade is in flight: the host draws again while it is.
    pub fades_active: bool,

    // Index-aligned with the set, sized at a topology change.
    horizon_visible: Vec<u8>,
    local_suppressed: Vec<u8>,
    screen_visible: Vec<u8>,
    anchors: Vec<[f32; 3]>,
    perspective_scales: Vec<f32>,
    centers: Vec<f32>,
    half_sizes_px: Vec<f32>,
    scaled_half_sizes_px: Vec<f32>,
    reserves_space: Vec<u8>,
    collision_visible: Vec<u8>,
    target_visible: Vec<u8>,
}

impl BaseLabelPrepare {
    pub fn new(settings: LabelBaseSettings) -> BaseLabelPrepare {
        BaseLabelPrepare { settings, ..BaseLabelPrepare::default() }
    }

    /// Whether the frame has labels to draw.
    pub fn has_renderable_labels(&self) -> bool {
        self.cache.label_count > 0
    }

    /// The labels the last solve kept, index-aligned with the set.
    pub fn collision_visibility(&self) -> &[u8] {
        &self.collision_visible
    }

    /// The labels' fades, index-aligned with the set.
    pub fn alphas(&self) -> &[f32] {
        &self.fade.current_alphas
    }

    /// One frame's decisions.
    pub fn update(&mut self, frame: &LabelFrameInput) {
        let fingerprint = camera_fingerprint(frame);
        let topology_changed = !self.sources.as_deref().is_some_and(|sources| same_sources(sources, frame.sources));
        if topology_changed {
            self.sources = Some(frame.sources.to_vec());
            let change = self.cache.repack(frame.sources);
            let seeded = change.seeded(&self.fade.current_alphas, ACTIVE_ALPHA_THRESHOLD);
            self.fade.rebind(&seeded, frame.time_seconds);
            // One feature draws once: a copy hands its fade to the kept one and goes out at once.
            for &index in &self.cache.copy_indices {
                if let Some(kept) = self.cache.copy_of[index] {
                    self.fade.transfer(index, kept);
                }
            }
            self.spans.rebind(&self.cache.tile_runs());
            self.solver.rebind_base(&self.cache.ranks.priority, &self.cache.rank_order);
            let count = self.cache.label_count;
            self.horizon_visible = vec![0; count];
            self.local_suppressed = vec![0; count];
            self.screen_visible = vec![0; count];
            self.anchors = vec![[0.0; 3]; count];
            self.perspective_scales = vec![1.0; count];
            self.centers = vec![0.0; count * 2];
            self.half_sizes_px = vec![0.0; count * 2];
            self.scaled_half_sizes_px = vec![0.0; count * 2];
            self.reserves_space = vec![0; count];
            self.collision_visible = vec![0; count];
            self.target_visible = vec![0; count];
            self.solved_pixels_per_point = 0.0;
            self.projected = None;
            self.solved = None;
        }

        // The labels the camera's zoom shows, and those still fading out: every pass below works on them alone.
        let zoom = frame.planning_zoom;
        self.spans.resolve(&self.cache.min_camera_zoom, &self.fade.current_alphas, zoom);
        let spans = std::mem::take(&mut self.spans.spans);

        let distance_scale = visibility::distance_scale(&DEFAULT_DISTANCE_RULES, zoom);
        let camera_changed = self.projected != Some((fingerprint, distance_scale));
        let mut local_changed = false;
        if camera_changed || topology_changed {
            self.project(frame, distance_scale, &spans);
            self.projected = Some((fingerprint, distance_scale));
            local_changed = self.resolve_local_detail(frame, &spans);
        }
        if frame.pixels_per_point != self.solved_pixels_per_point {
            self.rescale_half_sizes(frame.pixels_per_point);
        }
        // The solve depends on the pose, the set and the fades (a label fading
        // out keeps its space): a frame with none of them changing keeps the
        // previous decision.
        if camera_changed || topology_changed || self.fades_active || local_changed || self.solved.is_none() {
            self.solve_collisions(frame, &spans);
            self.solved = Some(fingerprint);
            self.solved_pixels_per_point = frame.pixels_per_point;
        }

        let columns = LabelFrameColumns { screen_visible: &self.screen_visible, horizon_visible: &self.horizon_visible, local_suppressed: &self.local_suppressed };
        visibility::target_visibility(&self.cache, &columns, &self.collision_visible, zoom, &spans, &mut self.target_visible);
        self.fades_active = self.fade.advance(&self.target_visible, frame.time_seconds, self.settings.fade_in_seconds, self.settings.fade_out_seconds, &spans);
        let overview_alpha = visibility::overview_fade_alpha(zoom) as f32;
        self.cache.update_fade_alphas(&self.fade.current_alphas, overview_alpha, &spans);
        self.spans.update_lit_ends(&self.fade.current_alphas, &self.target_visible);
        self.spans.spans = spans;
    }

    /// The anchors on screen for this camera, written in place into the records.
    fn project(&mut self, frame: &LabelFrameInput, distance_scale: f64, spans: &[usize]) {
        if self.cache.label_count == 0 {
            return;
        }
        let projection = LabelProjectionFrame {
            projection_view: frame.projection_view,
            viewport_width: frame.draw_width,
            viewport_height: frame.draw_height,
            minimum_perspective_scale: self.settings.perspective_minimum_scale.clamp(0.0, 1.0),
            maximum_distance_scale: distance_scale,
        };
        let mut out = LabelProjectionOutputs { horizon_visible: &mut self.horizon_visible, perspective_scales: &mut self.perspective_scales, anchors: &mut self.anchors };
        if frame.flat {
            project_flat_labels(&mut self.cache, &projection, &frame.flat_render_state, spans, &mut out);
        } else {
            // The sphere's frame constants; its world matrix does not depend on the camera.
            let constants = GlobeFrameConstants::new(&frame.globe, &map_geo::matrix::IDENTITY);
            let globe = GlobeLabelFrame { globe: frame.globe, sphere_world: constants.sphere_world, map_size: constants.map_size, pan_mercator_y: constants.pan_mercator_y, eye: frame.eye };
            project_globe_labels(&mut self.cache, &projection, &globe, spans, &mut out);
        }
        for pair in spans.as_chunks::<2>().0 {
            for index in pair[0]..pair[1].min(self.cache.label_count) {
                let r = index * record::FLOATS;
                self.centers[index * 2] = self.cache.frame_records[r + record::SCREEN_X];
                self.centers[index * 2 + 1] = self.cache.frame_records[r + record::SCREEN_Y];
                self.screen_visible[index] = u8::from(self.cache.frame_records[r + record::VISIBLE] != 0.0);
                self.cache.frame_records[r + record::PERSPECTIVE_SCALE] = self.perspective_scales[index];
            }
        }
    }

    /// Which local labels are out of reach this frame: outside the three by
    /// three tiles around the look-at point, or, on the flat map, farther
    /// from the camera than the setting.
    fn resolve_local_detail(&mut self, frame: &LabelFrameInput, spans: &[usize]) -> bool {
        let center = frame.camera_state.center_world_mercator;
        let units_per_meter = frame
            .flat
            .then(|| map_geo::projection::world_units_per_meter(map_geo::projection::latitude_from_normalized_world_y(center[1]), frame.flat_render_state.render_map_size))
            .filter(|units| *units > 0.0 && units.is_finite());
        let reach = LocalDetailReach { eye: frame.eye, units_per_meter, maximum_distance_meters: self.settings.local_detail_maximum_distance_meters };
        visibility::local_suppression(&self.cache, &self.anchors, center, &reach, spans, &mut self.local_suppressed)
    }

    /// Every label's half size in pixels with half the spacing around it, so two kept labels never touch.
    fn rescale_half_sizes(&mut self, pixels_per_point: f64) {
        let margin = (self.settings.collision_spacing_points.max(0.0) * 0.5) as f32;
        for (index, half) in self.cache.half_sizes.iter().enumerate() {
            self.half_sizes_px[index * 2] = (half[0] + margin) * pixels_per_point as f32;
            self.half_sizes_px[index * 2 + 1] = (half[1] + margin) * pixels_per_point as f32;
        }
    }

    fn solve_collisions(&mut self, frame: &LabelFrameInput, spans: &[usize]) {
        let columns = LabelFrameColumns { screen_visible: &self.screen_visible, horizon_visible: &self.horizon_visible, local_suppressed: &self.local_suppressed };
        visibility::reserves_space(&self.cache, &columns, &self.fade.current_alphas, frame.planning_zoom, spans, &mut self.reserves_space);
        // The box shrinks with the label, the spacing between two labels does not: the margin is added after the scale.
        let margin = (self.settings.collision_spacing_points.max(0.0) * 0.5 * frame.pixels_per_point) as f32;
        for pair in spans.as_chunks::<2>().0 {
            for index in pair[0]..pair[1].min(self.cache.label_count) {
                let scale = self.cache.frame_records[index * record::FLOATS + record::PERSPECTIVE_SCALE];
                for axis in 0..2 {
                    self.scaled_half_sizes_px[index * 2 + axis] = (self.half_sizes_px[index * 2 + axis] - margin) * scale + margin;
                }
            }
        }
        let cell = (self.settings.grid_cell_size_points.max(4.0) * frame.pixels_per_point) as f32;
        self.solver.solve(frame.draw_width as f32, frame.draw_height as f32, cell, &self.centers, &self.scaled_half_sizes_px, &self.reserves_space, &[], &[], &[], &mut self.collision_visible, &mut []);
    }
}
