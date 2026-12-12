//! Screen-sized Pulse station marks using the same antialiased, point-locked
//! round caps as roads. No font, text placement or external POI feed required.
use map_style::style::default::ProtomapsBasemapDefaultMapStyle as Style;
use map_style::style::{
    FillStyle, LineGeometryStyle, LinePass, LinePlacement, WidthRamp, ZoomFade,
};
use mvt::geometry::Point;

use crate::coordinate_space::TILE_EXTENT;
use crate::geom::V2;
use crate::parse_line::{LineOptions, ParseLine};
use crate::unification::{BakedStyle, ReadingStageResult};

fn pass(key: u8, color: [f32; 4], first: f32, last: f32) -> LinePass {
    LinePass {
        line_width_points: last,
        point_width_ramp: Some(WidthRamp {
            start_width_points: first,
            start_zoom: 8.35,
            end_zoom: 16.35,
            start_alpha: 0.85 / 0.95,
        }),
        zoom_fade: ZoomFade::fade_in(8.25, 8.35),
        ..LinePass::new(key, color, LineGeometryStyle::rounded(160.0, true, true))
    }
}

pub fn append_stops(
    fill: &FillStyle,
    points: &[Point],
    mut paper: [f32; 4],
    result: &mut ReadingStageResult,
) {
    if fill.key != Style::TRANSIT_DOT_KEY {
        return;
    }
    paper[3] = 0.95;
    let outline = pass(fill.key - 1, paper, 4.3, 13.6);
    let dot = pass(fill.key, fill.color, 3.2, 10.4);
    let placement = LinePlacement::BridgeOverlay;
    for stroke in [outline, dot] {
        result.register_style(BakedStyle::from_pass(&stroke), stroke.key, placement);
    }
    let options = LineOptions {
        start_cap_round: true,
        end_cap_round: true,
        ..LineOptions::new(dot.line_geometry.line_width, TILE_EXTENT)
    };
    let parser = ParseLine::new();
    for point in points {
        let center = V2::new(point.x as f32, point.y as f32);
        // A sub-unit centreline lets the existing cap mesh form a disk. Clip
        // to the tile so buffered points do not overpaint the neighbouring tile.
        let dx = V2::new(0.015625, 0.0);
        if let Some(mark) = parser.parse(&[center - dx, center + dx], &options) {
            result.append_ground(mark.clone(), outline.key, placement);
            result.append_ground(mark, dot.key, placement);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FillStyle, Point, ReadingStageResult, Style, append_stops};

    #[test]
    fn station_has_a_paper_rim_and_foreground_without_any_labels() {
        let mut result = ReadingStageResult::default();
        let points = [Point { x: 1234, y: 1000 }];
        let fill = FillStyle::new(Style::TRANSIT_DOT_KEY, [0.9, 0.4, 0.2, 0.95]);
        append_stops(&fill, &points, [1.0; 4], &mut result);
        assert_eq!(result.bridge_styles.len(), 2);
        for key in [fill.key - 1, fill.key] {
            let geometry = &result.bridge_polygon_by_style[&key][0];
            assert!(geometry.indices.len() >= 24);
            assert_eq!(geometry.vertices.len(), geometry.line_distances.len());
        }
    }
}
