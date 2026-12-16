// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The settings the tests move the camera by: the ones of the day's style
//! file (`map-style-file/presets/day.json`), the one place they are stated.

#![allow(dead_code)]

use map_camera::settings::{BoundsEdgeBehavior, CameraBounds, PullCurve};
use map_camera::{CameraSettings, PresentationSettings};

fn day() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../map-style-file/presets/day.json")).expect("the day's settings")
}

fn number(group: &serde_json::Value, key: &str) -> f64 {
    group[key].as_f64().unwrap_or_else(|| panic!("the day's file holds no number {key}"))
}

fn flag(group: &serde_json::Value, key: &str) -> bool {
    group[key].as_bool().unwrap_or_else(|| panic!("the day's file holds no flag {key}"))
}

/// The day's camera: its ranges, its gestures' factors, and no bounds.
pub fn day_camera() -> CameraSettings {
    let day = day();
    let camera = &day["camera"];
    assert!(camera["bounds"].is_null(), "the day holds the camera to no bounds");
    CameraSettings {
        maximum_pitch: number(camera, "maximumPitch"),
        minimum_pitch: number(camera, "minimumPitch"),
        minimum_zoom: number(camera, "minimumZoom"),
        maximum_zoom: number(camera, "maximumZoom"),
        bounds: None,
        high_zoom_pitch_extension: number(camera, "highZoomPitchExtension"),
        high_zoom_pitch_extension_start_zoom: number(camera, "highZoomPitchExtensionStartZoom"),
        high_zoom_pitch_extension_end_zoom: number(camera, "highZoomPitchExtensionEndZoom"),
        extra_high_zoom_pitch_extension: number(camera, "extraHighZoomPitchExtension"),
        extra_high_zoom_pitch_extension_start_zoom: number(camera, "extraHighZoomPitchExtensionStartZoom"),
        extra_high_zoom_pitch_extension_end_zoom: number(camera, "extraHighZoomPitchExtensionEndZoom"),
        gesture_pan_translation_scale: number(camera, "gesturePanTranslationScale"),
        world_pan_sensitivity: number(camera, "worldPanSensitivity"),
        world_pan_speed: number(camera, "worldPanSpeed"),
        pinch_zoom_factor: number(camera, "pinchZoomFactor"),
        pinch_zoom_velocity_factor: number(camera, "pinchZoomVelocityFactor"),
        pinch_zoom_velocity_limit: number(camera, "pinchZoomVelocityLimit"),
        globe_pan_inertia_enabled: flag(camera, "globePanInertiaEnabled"),
        globe_pan_inertia_half_life: number(camera, "globePanInertiaHalfLife"),
        globe_pan_inertia_activation_velocity: number(camera, "globePanInertiaActivationVelocity"),
        globe_pan_inertia_stop_velocity: number(camera, "globePanInertiaStopVelocity"),
        globe_pan_inertia_max_initial_velocity: number(camera, "globePanInertiaMaxInitialVelocity"),
    }
}

/// The day's presentation: where the globe unrolls into the plane.
pub fn day_presentation() -> PresentationSettings {
    let day = day();
    let presentation = &day["presentation"];
    PresentationSettings {
        automatic_transition_start_zoom: number(presentation, "automaticTransitionStartZoom"),
        automatic_transition_span: number(presentation, "automaticTransitionSpan"),
        globe_radius_scale: number(presentation, "globeRadiusScale"),
        is_globe_enabled: flag(presentation, "isGlobeEnabled"),
        air_handover_start: number(presentation, "airHandoverStart"),
        air_handover_end: number(presentation, "airHandoverEnd"),
    }
}

/// A region of the tests' own: it closes in between zooms 1 and 2, eased in and out.
pub fn bounds(south_west: [f64; 2], north_east: [f64; 2], edge_behavior: BoundsEdgeBehavior) -> CameraBounds {
    CameraBounds { south_west, north_east, pull_zoom_range: (1.0, 2.0), pull_curve: PullCurve::EASE_IN_OUT, edge_behavior }
}

/// An elastic edge of the tests' own.
pub const ELASTIC: BoundsEdgeBehavior = BoundsEdgeBehavior::Elastic { maximum_stretch: 200.0, pull_half_life: 0.35, pull_progression: 2.0 };
