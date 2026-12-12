// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! Shoreline, shelf and blueprint outline ribbons derived from
//! polygon rings, skipping clipped tile boundaries so oceans, bays, harbors,
//! and lakes read with crisp coastal edges instead of flat cutouts.

use map_style::style::default::ProtomapsBasemapDefaultMapStyle as Style;
use map_style::style::{
    FillStyle, LineGeometryStyle, LinePass, LinePlacement, WidthRamp, ZoomFade,
};
use mvt::geometry::{Point, Polygon};

use crate::coordinate_space::TILE_EXTENT;
use crate::geom::V2;
use crate::options::TileParseOptions;
use crate::parse_line::{LineClipper, LineOptions, ParseLine};
use crate::tile::Tile;
use crate::unification::{BakedStyle, ReadingStageResult};

/// Ground line keys reserved for shorelines.
///
/// At street zooms (`tile.z >= 8`, `!overview_paints_land`), keys `22..=29` are
/// unused by any ground fill, so `(28, 29)` sit right after all Sweep-0 fills
/// and cleanly underneath waterways (`31/32`), ferries (`33`), and borders.
/// At overview zooms (`tile.z <= 7`), `28..=29` hold wetland/glacier fills, so
/// we use `36` above `30..=33`.
const STREET_SHELF_KEY: u8 = 28;
const STREET_RIM_KEY: u8 = 29;
const OVERVIEW_RIM_KEY: u8 = 36;

const MINIMUM_TILE_ZOOM: i32 = 5;
const STREET_TILE_ZOOM: i32 = 8;
const BORDER_EPSILON: f32 = 2.0;
const DUPLICATE_EPSILON_SQ: f32 = 0.04;
const MIN_RING_SPAN: f32 = 8.0;

pub fn append_polygon_edges(
    fill: &FillStyle,
    polygons: &[Polygon],
    tile: Tile,
    options: &TileParseOptions,
    result: &mut ReadingStageResult,
) {
    let (rim_key, shelf_key_opt, rim_pass, shelf_pass_opt) = match fill.key {
        Style::WATER_KEY if tile.z >= MINIMUM_TILE_ZOOM => shoreline_passes(fill, tile.z),
        Style::BLUEPRINT_FILL if tile.z >= 12 => {
            (Style::BLUEPRINT_EDGE, None, blueprint_pass(), None)
        }
        _ => return,
    };

    let clipper = LineClipper::new();
    let parse_line = ParseLine::new();
    let mut interior_runs: Vec<(Vec<V2>, bool)> = Vec::new();
    for polygon in polygons {
        for ring in std::iter::once(&polygon.exterior).chain(polygon.interiors.iter()) {
            collect_interior_runs(ring, &mut interior_runs);
        }
    }
    if interior_runs.is_empty() {
        return;
    }

    let subdivision_step = options.relief_subdivision_step(tile.z);

    result.register_style(BakedStyle::from_pass(&rim_pass), rim_key, LinePlacement::Ground);
    if let (Some(shelf_key), Some(shelf_pass)) = (shelf_key_opt, &shelf_pass_opt) {
        result.register_style(BakedStyle::from_pass(shelf_pass), shelf_key, LinePlacement::Ground);
    }

    for (run, closed_loop) in &interior_runs {
        if *closed_loop {
            append_ribbon(
                run,
                false,
                false,
                true,
                &rim_pass,
                rim_key,
                subdivision_step,
                &parse_line,
                result,
            );
            if let (Some(shelf_key), Some(shelf_pass)) = (shelf_key_opt, &shelf_pass_opt) {
                append_ribbon(
                    run,
                    false,
                    false,
                    true,
                    shelf_pass,
                    shelf_key,
                    subdivision_step,
                    &parse_line,
                    result,
                );
            }
            continue;
        }

        for frag in clipper.clip(run, TILE_EXTENT, 0.0) {
            let Some(&first) = frag.points.first() else { continue };
            let Some(&last) = frag.points.last() else { continue };
            let start_internal = !frag.start_clipped && !LineClipper::is_on_tile_boundary(first, TILE_EXTENT);
            let end_internal = !frag.end_clipped && !LineClipper::is_on_tile_boundary(last, TILE_EXTENT);

            append_ribbon(
                &frag.points,
                start_internal,
                end_internal,
                true,
                &rim_pass,
                rim_key,
                subdivision_step,
                &parse_line,
                result,
            );
            if let (Some(shelf_key), Some(shelf_pass)) = (shelf_key_opt, &shelf_pass_opt) {
                append_ribbon(
                    &frag.points,
                    start_internal,
                    end_internal,
                    true,
                    shelf_pass,
                    shelf_key,
                    subdivision_step,
                    &parse_line,
                    result,
                );
            }
        }
    }
}

fn blueprint_pass() -> LinePass {
    let ink = [124.0 / 255.0, 180.0 / 255.0, 238.0 / 255.0, 0.78];
    LinePass {
        line_width_points: 0.95,
        point_width_ramp: Some(WidthRamp {
            start_width_points: 0.45,
            start_zoom: 12.35,
            end_zoom: 15.35,
            start_alpha: 0.35 / 0.78,
        }),
        zoom_fade: ZoomFade::fade_in(12.25, 12.35),
        ..LinePass::new(Style::BLUEPRINT_EDGE, ink, LineGeometryStyle::new(48.0))
    }
}

#[allow(clippy::too_many_arguments)]
fn append_ribbon(
    points: &[V2],
    start_cap_round: bool,
    end_cap_round: bool,
    clip_geometry_to_tile_bounds: bool,
    pass: &LinePass,
    style_key: u8,
    subdivision_step: Option<f32>,
    parse_line: &ParseLine,
    result: &mut ReadingStageResult,
) {
    let line_options = LineOptions {
        start_cap_round,
        end_cap_round,
        line_join_round: pass.key != Style::BLUEPRINT_EDGE,
        feather_start: false,
        feather_end: false,
        emits_arc_length: false,
        extend_clipped_start: false,
        extend_clipped_end: false,
        clip_padding: 0.0,
        clip_geometry_to_tile_bounds,
        deferred_extrusion: false,
        subdivision_step,
        ..LineOptions::new(pass.line_geometry.line_width, TILE_EXTENT)
    };
    if let Some(polygon) = parse_line.parse(points, &line_options) {
        result.append_ground(polygon, style_key, LinePlacement::Ground);
    }
}

fn collect_interior_runs(ring: &[Point], out: &mut Vec<(Vec<V2>, bool)>) {
    if ring.len() < 3 {
        return;
    }

    let mut pts: Vec<V2> = Vec::with_capacity(ring.len());
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;

    for pt in ring {
        let v = V2::new(pt.x as f32, pt.y as f32);
        if let Some(&prev) = pts.last()
            && (v - prev).length_squared() <= DUPLICATE_EPSILON_SQ
        {
            continue;
        }
        min_x = min_x.min(v.x);
        max_x = max_x.max(v.x);
        min_y = min_y.min(v.y);
        max_y = max_y.max(v.y);
        pts.push(v);
    }
    if pts.len() >= 2 && (pts[0] - pts[pts.len() - 1]).length_squared() <= DUPLICATE_EPSILON_SQ {
        pts.pop();
    }
    if pts.len() < 3 || (max_x - min_x).max(max_y - min_y) < MIN_RING_SPAN {
        return;
    }

    let n = pts.len();
    let mut first_border_edge: Option<usize> = None;
    for i in 0..n {
        let j = (i + 1) % n;
        if is_tile_border_edge(pts[i], pts[j]) {
            first_border_edge = Some(i);
            break;
        }
    }

    // Whole ring sits inside the tile (an island or inland lake): stitch at
    // midpoint of edge (p0, p1) so every ring vertex receives a seamless round
    // join with zero double-blended overlap.
    let Some(border_idx) = first_border_edge else {
        let mid = (pts[0] + pts[1]) * 0.5;
        let mut closed = Vec::with_capacity(n + 2);
        closed.push(mid);
        closed.extend_from_slice(&pts[1..]);
        closed.push(pts[0]);
        closed.push(mid);
        out.push((closed, true));
        return;
    };

    let mut current: Vec<V2> = Vec::new();
    for step in 1..=n {
        let i = (border_idx + step) % n;
        let j = (i + 1) % n;
        if is_tile_border_edge(pts[i], pts[j]) {
            if current.len() >= 2 {
                out.push((std::mem::take(&mut current), false));
            } else {
                current.clear();
            }
            continue;
        }
        if current.is_empty() {
            current.push(pts[i]);
        }
        current.push(pts[j]);
    }
    if current.len() >= 2 {
        out.push((current, false));
    }
}

#[inline(always)]
fn is_tile_border_edge(a: V2, b: V2) -> bool {
    (a.x <= BORDER_EPSILON && b.x <= BORDER_EPSILON)
        || (a.x >= TILE_EXTENT - BORDER_EPSILON && b.x >= TILE_EXTENT - BORDER_EPSILON)
        || (a.y <= BORDER_EPSILON && b.y <= BORDER_EPSILON)
        || (a.y >= TILE_EXTENT - BORDER_EPSILON && b.y >= TILE_EXTENT - BORDER_EPSILON)
}

fn shoreline_passes(fill: &FillStyle, tile_zoom: i32) -> (u8, Option<u8>, LinePass, Option<LinePass>) {
    let [r, g, b, a] = fill.color;
    let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let is_watercolor = (a - 0.996).abs() < 0.0015;
    let is_wash = (a - 0.988).abs() < 0.0015;

    let (rim_color, shelf_color) = if lum < 0.35 {
        (
            [blend(r, 0.56, 0.30), blend(g, 0.78, 0.30), blend(b, 0.96, 0.30), 0.64],
            [blend(r, 0.42, 0.16), blend(g, 0.66, 0.16), blend(b, 0.86, 0.16), 0.16],
        )
    } else if is_watercolor {
        (
            [r * 0.72, g * 0.80, b * 0.90, 0.56],
            [r * 0.84, g * 0.90, b * 0.96, 0.16],
        )
    } else if is_wash {
        (
            [r * 0.68, g * 0.76, b * 0.84, 0.54],
            [r * 0.84, g * 0.89, b * 0.93, 0.14],
        )
    } else {
        (
            [r * 0.72, g * 0.77, b * 0.87, 0.66],
            [r * 0.86, g * 0.90, b * 0.96, 0.18],
        )
    };

    let sphere_rim = fill.sphere_color.map(|sc| {
        let slum = 0.2126 * sc[0] + 0.7152 * sc[1] + 0.0722 * sc[2];
        if slum < 0.35 {
            [blend(sc[0], 0.56, 0.34), blend(sc[1], 0.78, 0.34), blend(sc[2], 0.96, 0.34)]
        } else {
            [sc[0] * 0.66, sc[1] * 0.72, sc[2] * 0.84]
        }
    });

    if tile_zoom < STREET_TILE_ZOOM {
        let rim_pass = LinePass {
            line_width_points: 0.60,
            minimum_width_points: 0.45,
            zoom_fade: ZoomFade::fade_in(4.5, 5.5),
            sphere_color: sphere_rim,
            ..LinePass::new(OVERVIEW_RIM_KEY, rim_color, LineGeometryStyle::rounded(48.0, true, true))
        };
        return (OVERVIEW_RIM_KEY, None, rim_pass, None);
    }

    let rim_pass = LinePass {
        line_width_points: 0.68,
        minimum_width_points: 0.50,
        zoom_fade: ZoomFade::NONE,
        sphere_color: sphere_rim,
        ..LinePass::new(STREET_RIM_KEY, rim_color, LineGeometryStyle::rounded(48.0, true, true))
    };
    let shelf_pass = LinePass {
        line_width_points: 2.20,
        minimum_width_points: 0.9,
        zoom_fade: ZoomFade::NONE,
        sphere_color: sphere_rim,
        ..LinePass::new(STREET_SHELF_KEY, shelf_color, LineGeometryStyle::rounded(84.0, true, true))
    };
    (STREET_RIM_KEY, Some(STREET_SHELF_KEY), rim_pass, Some(shelf_pass))
}

#[inline(always)]
fn blend(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blueprint_ink_has_its_own_slot_and_a_print_width_ramp() {
        let ink = blueprint_pass();
        assert!(ink.key > Style::BLUEPRINT_FILL);
        let ramp = ink.point_width_ramp.unwrap();
        assert_eq!(ramp.width_points(12.0, ink.line_width_points), 0.45);
        assert!((ramp.width_points(16.0, ink.line_width_points) - 0.95).abs() < 0.001);
    }

    #[test]
    fn skips_tile_boundary_edges_and_keeps_interior_coastline() {
        let ocean_tile = vec![
            Point { x: 0, y: 0 },
            Point { x: 4096, y: 0 },
            Point { x: 4096, y: 4096 },
            Point { x: 0, y: 4096 },
        ];
        let mut runs = Vec::new();
        collect_interior_runs(&ocean_tile, &mut runs);
        assert!(runs.is_empty(), "pure tile-quad ocean must emit zero border seams");

        let coast = vec![
            Point { x: 0, y: 1200 },
            Point { x: 1800, y: 1600 },
            Point { x: 4096, y: 2400 },
            Point { x: 4096, y: 4096 },
            Point { x: 0, y: 4096 },
        ];
        collect_interior_runs(&coast, &mut runs);
        assert_eq!(runs.len(), 1);
        assert!(!runs[0].1, "coastal run clipped at tile border should be open");
        assert_eq!(runs[0].0.len(), 3);
    }

    #[test]
    fn closes_island_or_lake_strictly_inside_tile() {
        let pond = vec![
            Point { x: 1000, y: 1000 },
            Point { x: 1400, y: 1000 },
            Point { x: 1400, y: 1400 },
            Point { x: 1000, y: 1400 },
            Point { x: 1000, y: 1000 },
        ];
        let mut runs = Vec::new();
        collect_interior_runs(&pond, &mut runs);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].1, "interior lake must be closed loop");
        assert_eq!(runs[0].0.first(), runs[0].0.last());
    }
}
