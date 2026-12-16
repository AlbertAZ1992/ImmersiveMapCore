//! Pulse station marks use a screen-facing quad anchored at the mapped point.
use map_style::style::default::ProtomapsBasemapDefaultMapStyle as Style;
use map_style::style::default::BasemapColor;
use map_style::style::{
    ColorId, Palette,
    FillStyle, LineGeometryStyle, LinePass, LinePlacement, WidthRamp, ZoomFade,
};
use mvt::geometry::Point;

use crate::coordinate_space::render_point;
use crate::geom::V2;
use crate::parsed_polygon::ParsedPolygon;
use crate::unification::{BakedStyle, ReadingStageResult};

fn pass(key: u8, color: ColorId, first: f32, last: f32) -> LinePass {
    LinePass {
        // Negative world lock reserves a screen-space disk in the flat tile shader.
        point_width_world_lock_zoom: -1.0,
        line_width_points: last,
        point_width_ramp: Some(WidthRamp {
            start_width_points: first,
            start_zoom: 8.35,
            end_zoom: 16.35,
            start_alpha: 0.85 / 0.95,
        }),
        zoom_fade: ZoomFade::fade_in(8.25, 8.35),
        ..LinePass::new(key, color, LineGeometryStyle::new(1.0))
    }
}

pub fn append_stops(
    fill: &FillStyle,
    points: &[Point],
    palette: &Palette,
    result: &mut ReadingStageResult,
) {
    if fill.key != Style::TRANSIT_DOT_KEY {
        return;
    }
    let paper = BasemapColor::TransitPaper.id();
    let outline = pass(fill.key - 1, paper, 4.3, 13.6);
    let dot = pass(fill.key, fill.color, 3.2, 10.4);
    let placement = LinePlacement::BridgeOverlay;
    for stroke in [outline, dot] {
        result.register_style(BakedStyle::from_pass(&stroke, palette), stroke.key, placement);
    }
    for point in points {
        let anchor = render_point(V2::new(point.x as f32, point.y as f32));
        let mark = ParsedPolygon {
            vertices: vec![anchor; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            line_normals: vec![[-127, -127], [127, -127], [127, 127], [-127, 127]],
            line_distances: vec![0; 4],
            line_parameters: vec![i16::MAX; 4],
            ..ParsedPolygon::default()
        };
        result.append_ground(mark.clone(), outline.key, placement);
        result.append_ground(mark, dot.key, placement);
    }
}

#[cfg(test)]
mod tests {
    use super::{BasemapColor, Palette};
    use crate::ground_subdivider;

    use super::{FillStyle, Point, ReadingStageResult, Style, V2, append_stops};

    #[test]
    fn station_has_a_paper_rim_and_foreground_without_any_labels() {
        let mut result = ReadingStageResult::default();
        let points = [Point { x: 1234, y: 1000 }];
        let fill = FillStyle::new(Style::TRANSIT_DOT_KEY, BasemapColor::TransitDot.id());
        append_stops(&fill, &points, &Palette::new(Vec::new()), &mut result);
        assert_eq!(result.bridge_styles.len(), 2);
        for key in [fill.key - 1, fill.key] {
            let geometry = &result.bridge_polygon_by_style[&key][0];
            assert_eq!(geometry.indices.len(), 6);
            assert_eq!(geometry.vertices, vec![V2::new(1234.0, 3096.0); 4]);
            assert_eq!(geometry.line_normals.len(), 4);
            assert_eq!(&ground_subdivider::subdivide(geometry, 128), geometry);
            assert_eq!(result.bridge_styles[&key].line.world_lock_zoom, -1.0);
            assert_eq!(geometry.vertices.len(), geometry.line_distances.len());
        }
    }
}
