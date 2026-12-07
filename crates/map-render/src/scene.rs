// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! What surrounds the map: space behind the globe and its stars, the
//! globe's atmosphere, the flat map's sky and the fog on its ground. The
//! web's `SpaceSettings`, `StarfieldSettings`, `AtmosphereSettings`,
//! `FogSettings` and `GroundFogSettings` (`configuration/scene-settings.ts`)
//! with their defaults, and the world pass's clear colour
//! (`render/frame-clear-color.ts`, the Swift `RenderFrameClearColor`).

use map_style::support::ZoomCurve;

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

/// The globe's atmosphere: a dense band hugging the limb, a wide faint
/// glow into space, a whitening at the edge and a narrow rim over the
/// surface, brighter on the sun's side.
#[derive(Debug, Clone, PartialEq)]
pub struct AtmosphereSettings {
    pub is_enabled: bool,
    /// Its colour, RGB in 0...1.
    pub color: [f64; 3],
    pub intensity: f64,
    /// The shell's thickness by the camera zoom, a scale of its widths:
    /// thick round the whole planet, thin as the camera comes down.
    pub thickness: ZoomCurve,
    /// How much darker the halo is on the night side, 0 to 1.
    pub sun_influence: f64,
}

impl Default for AtmosphereSettings {
    fn default() -> Self {
        AtmosphereSettings { is_enabled: true, color: [0.008, 0.18, 0.482], intensity: 1.2, thickness: ZoomCurve::new([(2.0, 3.0), (6.0, 0.25)]), sun_influence: 0.69 }
    }
}

/// The flat map's sky above the horizon line: the horizon's colour at the
/// line, glowing into the sky's colour above it. Off, nothing is painted
/// above the line but the map's colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogSettings {
    pub is_enabled: bool,
    pub sky_color: [f64; 3],
    pub horizon_color: [f64; 3],
}

impl FogSettings {
    /// The day's air: a blue sky whitening toward the line.
    pub fn day() -> FogSettings {
        FogSettings { is_enabled: true, sky_color: [0.4, 0.66, 1.0], horizon_color: [0.97, 0.97, 0.98] }
    }

    /// The night's air (the web's `nightFogSettings`): a navy sky and horizon.
    pub fn night() -> FogSettings {
        FogSettings { is_enabled: true, sky_color: [0.03, 0.05, 0.11], horizon_color: [0.09, 0.12, 0.22] }
    }
}

impl Default for FogSettings {
    fn default() -> Self {
        FogSettings::day()
    }
}

/// The fog on the flat map's ground: thickest at the ground, thinning by e
/// every `height_meters` up, gathered along the view ray past
/// `start_distance_meters` and coming in over `start_softness_meters`. The
/// lengths and the density follow the camera zoom (read geometrically
/// between their stops), so the far ground fades into the air at every
/// scale. The globe has none.
#[derive(Debug, Clone, PartialEq)]
pub struct GroundFogSettings {
    pub is_enabled: bool,
    pub density_per_kilometer: ZoomCurve,
    pub height_meters: ZoomCurve,
    pub start_distance_meters: ZoomCurve,
    pub start_softness_meters: ZoomCurve,
    /// Its colour; `None` for the air's horizon colour (`FogSettings`).
    pub color: Option<[f64; 3]>,
    /// The most it veils, 0 to 1, by the camera zoom.
    pub maximum_opacity: ZoomCurve,
    /// Whether it veils the buildings and the models too.
    pub veils_buildings: bool,
    /// Whether the fog takes the sky's colour above the horizon line, as
    /// the sky behind a veiled building is.
    pub takes_sky_color: bool,
    /// Whether its heights are from sea level rather than the plane the
    /// ground is drawn from (the same until the relief is drawn).
    pub heights_from_sea_level: bool,
    /// The altitude the density is stated at, with the heights from sea level.
    pub base_altitude_meters: f64,
}

impl Default for GroundFogSettings {
    fn default() -> Self {
        GroundFogSettings {
            is_enabled: true,
            density_per_kilometer: ZoomCurve::new([(7.0, 0.0019), (12.0, 0.06), (16.0, 1.4), (22.0, 6.0)]),
            height_meters: ZoomCurve::new([(7.0, 256_000.0), (12.0, 8000.0), (16.0, 150.0), (22.0, 60.0)]),
            start_distance_meters: ZoomCurve::new([(7.0, 1_280_000.0), (12.0, 40_000.0), (16.0, 400.0), (22.0, 250.0)]),
            start_softness_meters: ZoomCurve::new([(7.0, 4_800_000.0), (12.0, 150_000.0), (16.0, 800.0), (22.0, 950.0)]),
            color: None,
            maximum_opacity: ZoomCurve::new([(8.0, 0.0), (10.0, 1.0)]),
            veils_buildings: true,
            takes_sky_color: false,
            heights_from_sea_level: true,
            base_altitude_meters: 0.0,
        }
    }
}

/// The extruded buildings of the flat map (the web's `ExtrusionSettings`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtrusionSettings {
    /// The camera zoom the buildings stand from. Infinity draws none.
    pub buildings_minimum_zoom: f64,
    /// How long a tile's buildings take to rise out of the ground, from the
    /// frame they first draw in. Zero stands them up at once.
    pub rise_seconds: f64,
}

impl Default for ExtrusionSettings {
    fn default() -> Self {
        ExtrusionSettings { buildings_minimum_zoom: 14.0, rise_seconds: 0.6 }
    }
}

/// What surrounds the map: the scene group of the map's settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SceneSettings {
    pub space: SpaceSettings,
    pub starfield: StarfieldSettings,
    pub atmosphere: AtmosphereSettings,
    /// The flat map's sky. `MapEngine::set_night` sets the day's or the night's.
    pub fog: FogSettings,
    pub ground_fog: GroundFogSettings,
    pub extrusion: ExtrusionSettings,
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
