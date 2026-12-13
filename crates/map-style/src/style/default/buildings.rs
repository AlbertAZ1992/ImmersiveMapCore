// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The buildings: extruded from the heights the schema reading states, or,
//! with the theme's extrusion off, the footprints as flat fills.

use crate::schema::FeatureFacts;
use crate::style::default::ProtomapsBasemapDefaultMapStyle;
use crate::style::{ExtrusionStyle, FeatureStyle, FillStyle, ZoomFade};

impl ProtomapsBasemapDefaultMapStyle {
    pub const BLUEPRINT_FILL: u8 = 60;
    pub const BLUEPRINT_EDGE: u8 = 61;
    const FIGURE_FILL: u8 = 62;

    // Compare sends the print palette's alpha and square corners for its two
    // diagram styles. Keep these footprints independent of land-use colours.
    pub fn diagram_fill(color: [f32; 4], edge_radius: f32) -> Option<FillStyle> {
        if edge_radius != 0.0 {
            return None;
        }
        let key = if (color[3] - 0.72).abs() < 0.001 {
            Self::BLUEPRINT_FILL
        } else if (color[3] - 0.96).abs() < 0.001 {
            Self::FIGURE_FILL
        } else {
            return None;
        };
        // The Immersive camera trails the reference zoom by 0.65.
        Some(FillStyle {
            zoom_fade: ZoomFade::fade_in(11.55, 12.55),
            ..FillStyle::new(key, color)
        })
    }

    /// The height, in metres, of a building the tile states no height for.
    /// The basemap leaves `height` out when the source tags neither a height
    /// nor a storey count, which is common for low buildings, and without a
    /// fallback such a footprint stayed flat among its raised neighbours.
    /// Two storeys, the way the basemap itself converts a storey count
    /// (three metres a storey plus two).
    pub const BUILDING_FALLBACK_HEIGHT_METRES: f32 = 8.0;

    /// A footprint on every tile that ships one: the basemap's merged blocks
    /// of z12 and z13 draw too, flat or raised as the engine's building
    /// coverage decides.
    pub fn building_style(&self, facts: &FeatureFacts<'_>, kind_detail: Option<&str>) -> FeatureStyle {
        if facts.building().is_none() {
            return FeatureStyle::Hidden;
        }
        let features = &self.theme.features;
        if features.building_fill_color[3] <= 0.0 {
            return FeatureStyle::Hidden;
        }
        if !features.building_extrusion {
            if let Some(fill) = Self::diagram_fill(
                features.building_fill_color,
                features.building_edge_radius,
            ) {
                return FeatureStyle::Fill(fill);
            }
            let layers = &self.theme.layers;
            if layers.commercial != layers.industrial
                && matches!(
                    kind_detail,
                    Some(
                        "commercial"
                            | "retail"
                            | "office"
                            | "hotel"
                            | "supermarket"
                            | "department_store"
                            | "mall"
                            | "kiosk"
                    )
                )
            {
                return FeatureStyle::Fill(FillStyle::new(41, layers.commercial));
            }
            if layers.civic != layers.industrial
                && matches!(
                    kind_detail,
                    Some(
                        "civic"
                            | "government"
                            | "public"
                            | "hospital"
                            | "school"
                            | "university"
                            | "college"
                            | "train_station"
                    )
                )
            {
                return FeatureStyle::Fill(FillStyle::new(42, layers.civic));
            }
            // Subtle translucent 2D building footprints (`alpha < 0.55`, used by
            // Atlas / Watercolor / Wash / Ink / Paper) fade in smoothly at street
            // zoom (`14.0..14.6` camera zoom ≈ Mapbox `14.65..15.25`) so city-wide
            // overviews stay pure crisp white + golden commercial blocks while
            // close-in street views reveal architectural footprints like Mapbox Standard.
            let fade = if features.building_fill_color[3] < 0.7 && self.theme.layers.land[0] > 0.5 {
                ZoomFade::fade_in(14.0, 14.6)
            } else {
                ZoomFade::NONE
            };
            return FeatureStyle::Fill(FillStyle {
                zoom_fade: fade,
                ..FillStyle::new(40, features.building_fill_color)
            });
        }
        FeatureStyle::Extrusion(ExtrusionStyle {
            height_scale: 8.0 * features.building_height_scale.max(0.0),
            anchor_zoom: 16,
            fallback_height: features.building_fallback_height.max(0.0),
            edge_radius: features.building_edge_radius,
            ..ExtrusionStyle::new(40, features.building_fill_color)
        })
    }
}
