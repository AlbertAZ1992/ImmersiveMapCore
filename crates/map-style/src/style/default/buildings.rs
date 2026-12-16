// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The buildings: extruded from the heights the schema reading states, or,
//! with the theme's extrusion off, the footprints as flat fills.

use crate::schema::{FeatureFacts, FeatureProperties};
use crate::style::default::{BasemapColor, ProtomapsBasemapDefaultMapStyle};
use crate::style::{ExtrusionStyle, FeatureStyle, FillStyle, ZoomFade};

impl ProtomapsBasemapDefaultMapStyle {
    pub const BLUEPRINT_FILL: u8 = 60;
    pub const BLUEPRINT_EDGE: u8 = 61;
    const FIGURE_FILL: u8 = 62;
    pub const FIGURE_LOW: u8 = 63;
    pub const HOUSE: u8 = 64;
    pub const GABLED: u8 = 65;
    pub const HIPPED: u8 = 66;
    pub const GAMBREL: u8 = 67;
    pub const MANSARD: u8 = 68;
    pub const PYRAMIDAL: u8 = 69;

    // The paint key also carries the roof form until the mesh is built.
    const MATERIAL_START: u8 = 128;
    const ROOF_KEYS: [u8; 7] = [
        40, Self::HOUSE, Self::GABLED, Self::HIPPED, Self::GAMBREL, Self::MANSARD, Self::PYRAMIDAL,
    ];
    const MATERIAL_STRIDE: u8 = Self::ROOF_KEYS.len() as u8;

    pub fn roof_key(key: u8) -> u8 {
        let end = Self::MATERIAL_START + 4 * Self::MATERIAL_STRIDE;
        if (Self::MATERIAL_START..end).contains(&key) {
            let shape = (key - Self::MATERIAL_START) % Self::MATERIAL_STRIDE;
            return Self::ROOF_KEYS[usize::from(shape)];
        }
        key
    }

    fn facade_tint(walls: &mut ExtrusionStyle, material: &str) {
        let (bucket, tint) = match material {
            "brick" | "clay" => (0, BasemapColor::Brick),
            "glass" => (1, BasemapColor::Glass),
            "wood" | "timber" => (2, BasemapColor::Timber),
            "stone" | "limestone" => (3, BasemapColor::Stone),
            _ => return,
        };
        let Some(shape) = Self::ROOF_KEYS.iter().position(|key| *key == walls.key) else {
            return;
        };
        walls.key = Self::MATERIAL_START + Self::MATERIAL_STRIDE * bucket + shape as u8;
        walls.color = tint.id();
    }

    // Compare opts in via a subpixel ground alpha. The ordinary wall
    // colour, the print styles and the style-file format stay independent.
    pub(super) fn house_roofs(&self) -> bool {
        let f = &self.theme.features;
        f.building_extrusion && (f.building_fill_color.value(0.0)[3] - 0.0015).abs() < 0.00005
    }

    pub(super) fn district_building(
        &self,
        facts: &FeatureFacts<'_>,
        kind: Option<&str>,
        props: &FeatureProperties<'_, '_>,
    ) -> FeatureStyle {
        let mut style = self.building_style(facts, kind);
        if !self.house_roofs() {
            return style;
        }
        let usage = kind.or_else(|| props.str("building")).or_else(|| props.str("subtype"));
        let shape = props.str("roof_shape").or_else(|| props.str("roof:shape"));
        let FeatureStyle::Extrusion(walls) = &mut style else {
            return style;
        };
        if Self::housing(usage) || (usage == Some("apartments") && shape.is_some()) {
            walls.key = Self::residential_roof(shape, walls.key);
        }
        let finish = props.str("facade_material").or_else(|| props.str("building:material"));
        if let Some(material) = finish {
            Self::facade_tint(walls, material);
        }
        style
    }

    fn residential_roof(shape: Option<&str>, flat: u8) -> u8 {
        match shape {
            Some("hipped") => Self::HIPPED,
            Some("gabled") => Self::GABLED,
            Some("gambrel") => Self::GAMBREL,
            Some("mansard") => Self::MANSARD,
            Some("pyramidal") => Self::PYRAMIDAL,
            Some(_) => flat,
            None => Self::HOUSE,
        }
    }

    fn housing(usage: Option<&str>) -> bool {
        match usage {
            None | Some("building" | "yes" | "house" | "residential" | "detached"
                | "semidetached_house" | "terrace" | "bungalow") => true,
            Some(_) => false,
        }
    }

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
            ..FillStyle::new(key, BasemapColor::Building.id())
        })
    }

    pub fn extrusion_plan(style: &ExtrusionStyle, palette: &crate::style::Palette) -> Option<FillStyle> {
        let fill = Self::diagram_fill(palette.get(style.color).resolved(0.0), style.edge_radius)?;
        Some(Self::scale_plan(fill, style.key == Self::FIGURE_LOW))
    }

    // At district scale, five-metre footprints (including the common source
    // default) can fill entire blocks. Bring them back before walls rise.
    fn scale_plan(mut fill: FillStyle, low: bool) -> FillStyle {
        if low && fill.key == Self::FIGURE_FILL {
            fill.key = Self::FIGURE_LOW;
            fill.zoom_fade = ZoomFade::fade_in(13.5, 14.1);
            // A flattened ground mesh is opaque and cuts the paper away.
            // The blended line pass lets the low ink fade over intact paper.
            fill.draws_among_ground_lines = true;
        }
        fill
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
        let Some(building) = facts.building() else {
            return FeatureStyle::Hidden;
        };
        let features = &self.theme.features;
        if features.building_fill_color.value(0.0)[3] <= 0.0 {
            return FeatureStyle::Hidden;
        }
        let plan = Self::diagram_fill(features.building_fill_color.value(0.0), features.building_edge_radius)
            .map(|fill| Self::scale_plan(fill, building.height_metres.is_none_or(|h| h <= 5.0)));
        if !features.building_extrusion {
            if let Some(fill) = plan {
                return FeatureStyle::Fill(fill);
            }
            let layers = &self.theme.layers;
            if layers.commercial.as_ref().is_some_and(|tone| tone != &layers.industrial)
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
                return FeatureStyle::Fill(FillStyle::new(41, BasemapColor::Commercial.id()));
            }
            if layers.civic.as_ref().is_some_and(|tone| tone != &layers.industrial)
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
                return FeatureStyle::Fill(FillStyle::new(42, BasemapColor::Civic.id()));
            }
            // Subtle translucent 2D building footprints (`alpha < 0.55`, used by
            // Atlas / Watercolor / Wash / Ink / Paper) fade in smoothly at street
            // zoom (`14.0..14.6` camera zoom ≈ Mapbox `14.65..15.25`) so city-wide
            // overviews stay pure crisp white + golden commercial blocks while
            // close-in street views reveal architectural footprints like Mapbox Standard.
            let fade = if features.building_fill_color.value(0.0)[3] < 0.7 && self.theme.layers.land.value(0.0)[0] > 0.5 {
                ZoomFade::fade_in(14.0, 14.6)
            } else {
                ZoomFade::NONE
            };
            return FeatureStyle::Fill(FillStyle {
                zoom_fade: fade,
                ..FillStyle::new(40, BasemapColor::Building.id())
            });
        }
        let key = if plan.is_some_and(|p| p.key == Self::FIGURE_LOW) {
            Self::FIGURE_LOW
        } else {
            40
        };
        FeatureStyle::Extrusion(ExtrusionStyle {
            height_scale: 8.0 * features.building_height_scale.unwrap_or(1.0).max(0.0),
            anchor_zoom: 16,
            fallback_height: features.building_fallback_height.unwrap_or(8.0).max(0.0),
            edge_radius: features.building_edge_radius,
            ..ExtrusionStyle::new(key, BasemapColor::Building.id())
        })
    }
}
