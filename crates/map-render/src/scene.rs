// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! What surrounds the map: space behind the globe and its stars. The web's
//! `SpaceSettings` and `StarfieldSettings` (`configuration/scene-settings.ts`)
//! with their defaults, and the world pass's clear colour
//! (`render/frame-clear-color.ts`, the Swift `RenderFrameClearColor`).

/// Space behind the globe and the stars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceSettings {
    /// The colour of space behind the globe and the stars, RGBA in 0...1,
    /// in sRGB as the target takes it.
    pub clear_color: [f64; 4],
    /// Leaves everything outside the globe unpainted: the frame is cleared
    /// to a transparent pixel and no star is drawn, so whatever the host
    /// puts behind the map shows through a translucent surface.
    /// `clear_color` is then ignored. The globe itself stays opaque, and
    /// the flat map still covers the view with the map's colour.
    pub is_transparent: bool,
}

impl Default for SpaceSettings {
    fn default() -> Self {
        SpaceSettings { clear_color: [0.008, 0.012, 0.032, 1.0], is_transparent: false }
    }
}

/// The stars around the globe (`starfield::make_stars` reads them).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarfieldSettings {
    /// How many stars; 0 draws none, and space still shows.
    pub star_count: u32,
    /// The sprites' size range, before the scale of the star sphere.
    pub size_min: f64,
    pub size_max: f64,
    pub brightness_min: f64,
    pub brightness_max: f64,
    /// The stars' own projection's planes, apart from the map's, so the
    /// map's depth precision is untouched.
    pub near: f64,
    pub far: f64,
    /// The star sphere's radius, in globe radii.
    pub radius_scale: f64,
}

impl Default for StarfieldSettings {
    fn default() -> Self {
        StarfieldSettings { star_count: 3400, size_min: 0.9, size_max: 5.2, brightness_min: 0.16, brightness_max: 1.05, near: 0.1, far: 6000.0, radius_scale: 10.5 }
    }
}

/// What surrounds the map: the scene group of the map's settings, so far
/// space and the stars. The air (the atmosphere and the flat map's sky)
/// joins it when it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SceneSettings {
    pub space: SpaceSettings,
    pub starfield: StarfieldSettings,
}

/// The world pass's clear colour: space for as long as the surface is the
/// sphere, most of the unroll included, so the stars stay through the
/// morph, and the map's colour from the surface switch on, where it shows
/// under a tile that has not arrived. Over the air handover (`mix`, the
/// presentation's `air_handover` at the frame's transition) space
/// brightens into the map's colour.
///
/// Transparent space clears to a transparent pixel and reaches the map's
/// colour through premultiplied values: a surface composited as
/// premultiplied alpha would be tinted by a colour at zero alpha.
pub fn frame_clear_color(mix: f64, space: &SpaceSettings, map_color: [f64; 4]) -> wgpu::Color {
    let space_color = if space.is_transparent { [0.0; 4] } else { space.clear_color };
    let target = if space.is_transparent { [map_color[0] * map_color[3], map_color[1] * map_color[3], map_color[2] * map_color[3], map_color[3]] } else { map_color };
    let at = |i: usize| space_color[i] + (target[i] - space_color[i]) * mix;
    wgpu::Color { r: at(0), g: at(1), b: at(2), a: at(3) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: [f64; 4] = [0.8, 0.6, 0.4, 1.0];

    #[test]
    fn space_brightens_into_the_map_over_the_handover() {
        let space = SpaceSettings::default();
        assert_eq!(frame_clear_color(0.0, &space, MAP), wgpu::Color { r: 0.008, g: 0.012, b: 0.032, a: 1.0 });
        assert_eq!(frame_clear_color(1.0, &space, MAP), wgpu::Color { r: 0.8, g: 0.6, b: 0.4, a: 1.0 });
        let half = frame_clear_color(0.5, &space, MAP);
        assert!((half.r - 0.404).abs() < 1e-12 && (half.b - 0.216).abs() < 1e-12);
    }

    #[test]
    fn transparent_space_reaches_the_map_through_premultiplied_values() {
        let space = SpaceSettings { is_transparent: true, ..SpaceSettings::default() };
        assert_eq!(frame_clear_color(0.0, &space, MAP), wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
        let translucent = frame_clear_color(1.0, &space, [0.8, 0.6, 0.4, 0.5]);
        assert_eq!(translucent, wgpu::Color { r: 0.4, g: 0.3, b: 0.2, a: 0.5 });
        let half = frame_clear_color(0.5, &space, MAP);
        assert!((half.r - 0.4).abs() < 1e-12 && (half.a - 0.5).abs() < 1e-12);
    }
}
