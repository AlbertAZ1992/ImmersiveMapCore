// Copyright (c) 2025-2026 Artem Bobkin & Albert Zhang.
// SPDX-License-Identifier: MIT

//! Synthesizes block-accurate urban commercial zones (`layers.commercial`) at
//! street zooms (`z >= 13`) from commercial POI vitality and high-rise / tagged
//! commercial buildings, bounded by the tile's street, rail, water, greenery
//! and civic/industrial barriers.
//!
//! OpenStreetMap mappers frequently omit block-wide `landuse=commercial`
//! polygons in dense global business districts (Lower Manhattan, Soho London,
//! Kabukicho / Shinjuku Tokyo), mapping individual shops, restaurants, offices
//! and towers instead. Carving the tile into street-bounded blocks on a padded
//! grid and extracting an antialiased Marching Squares contour reproduces
//! atlas-grade commercial districts globally with sub-millisecond worker cost.

use map_style::schema::{Feature as SchemaFeature, FeatureFacts};
use map_style::style::{FeatureStyle, FillStyle, LinePlacement, MapStyleRuntime, RoadLevel};
use mvt::{GeometryType, Value};

use crate::coordinate_space::{TILE_EXTENT, render_point};
use crate::geom::V2;
use crate::parsed_polygon::ParsedPolygon;
use crate::reading::{PreparedLayer, ReadFeature, to_style_tile};
use crate::tile::Tile;
use crate::unification::{BakedStyle, ReadingStageResult};

const INNER: usize = 256;
const PAD: usize = 8;
const GRID: usize = INNER + PAD * 2; // 272 x 272 covering [-128 .. 4224]
const CELL: f32 = TILE_EXTENT / INNER as f32; // 16.0 tile units (~7.5m at z14)
const INV_CELL: f32 = 1.0 / CELL;
const ISO: f32 = 0.375;

/// Appends synthesized commercial street-block polygons onto `result` when
/// `tile.z >= 13` and the active theme differentiates `commercial` from
/// `residential`.
pub fn append_synthesized_commercial_zones(
    layers: &[PreparedLayer<'_>],
    tile: Tile,
    style: &MapStyleRuntime,
    result: &mut ReadingStageResult,
) {
    if tile.z < 13 {
        return;
    }
    let Some(commercial_fill) = active_commercial_fill(tile, style) else {
        return;
    };

    let mut barrier = vec![false; GRID * GRID];
    let mut poi_points: Vec<(usize, usize, f32)> = Vec::new();
    let mut building_points: Vec<(usize, usize, f32)> = Vec::new();

    for layer in layers {
        let lname = layer.name;
        let is_poi_layer = lname.eq_ignore_ascii_case("poi") || lname.eq_ignore_ascii_case("pois");
        let is_building_layer =
            lname.eq_ignore_ascii_case("building") || lname.eq_ignore_ascii_case("buildings");
        let is_road_layer =
            lname.eq_ignore_ascii_case("roads") || lname.eq_ignore_ascii_case("transportation");

        for f in &layer.features {
            match f.feature.geometry_type {
                GeometryType::LineString if is_road_layer => {
                    if is_street_or_rail_barrier(f) {
                        for line in layer.geometry.lines(&f.feature) {
                            for seg in line.windows(2) {
                                rasterize_barrier_segment(
                                    seg[0].x,
                                    seg[0].y,
                                    seg[1].x,
                                    seg[1].y,
                                    &mut barrier,
                                );
                            }
                        }
                    }
                }
                GeometryType::Polygon => {
                    if is_building_layer {
                        let weight = commercial_building_weight(f);
                        if weight > 0.0 {
                            for poly in layer.geometry.polygons(&f.feature) {
                                if let Some((gx, gy)) = ring_centroid_cell(&poly.exterior) {
                                    building_points.push((gx, gy, weight));
                                }
                            }
                        }
                    } else if let FeatureStyle::Fill(fill) = &f.style {
                        // Exclude industrial (11), civic/campus/hospital (12),
                        // woods/parks/grass (15..18), aeroway (21), and water (30).
                        if matches!(fill.key, 11 | 12 | 15..=18 | 21 | 30) {
                            for poly in layer.geometry.polygons(&f.feature) {
                                rasterize_polygon_barrier(&poly.exterior, &mut barrier);
                            }
                        }
                    }
                }
                GeometryType::Point if is_poi_layer => {
                    let weight = commercial_poi_weight(f);
                    if weight > 0.0 {
                        for pt in layer.geometry.points(&f.feature) {
                            if let Some((gx, gy)) = to_grid(pt.x, pt.y) {
                                poi_points.push((gx, gy, weight));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if poi_points.is_empty() && building_points.is_empty() {
        return;
    }

    // Connected-component flood fill of non-barrier urban street blocks.
    let mut block_id = vec![0u32; GRID * GRID];
    let mut block_cells: Vec<u32> = vec![0]; // 1-indexed
    let mut queue: Vec<usize> = Vec::with_capacity(512);

    for start in 0..(GRID * GRID) {
        if barrier[start] || block_id[start] != 0 {
            continue;
        }
        let id = block_cells.len() as u32;
        block_id[start] = id;
        queue.clear();
        queue.push(start);
        let mut count = 0u32;
        let mut head = 0;
        while head < queue.len() {
            let idx = queue[head];
            head += 1;
            count += 1;
            let gx = idx % GRID;
            let gy = idx / GRID;
            if gx > 0 {
                let n = idx - 1;
                if !barrier[n] && block_id[n] == 0 {
                    block_id[n] = id;
                    queue.push(n);
                }
            }
            if gx + 1 < GRID {
                let n = idx + 1;
                if !barrier[n] && block_id[n] == 0 {
                    block_id[n] = id;
                    queue.push(n);
                }
            }
            if gy > 0 {
                let n = idx - GRID;
                if !barrier[n] && block_id[n] == 0 {
                    block_id[n] = id;
                    queue.push(n);
                }
            }
            if gy + 1 < GRID {
                let n = idx + GRID;
                if !barrier[n] && block_id[n] == 0 {
                    block_id[n] = id;
                    queue.push(n);
                }
            }
        }
        block_cells.push(count);
    }

    let mut block_score = vec![0.0f32; block_cells.len()];
    for &(gx, gy, w) in poi_points.iter().chain(building_points.iter()) {
        let b = nearest_non_barrier_block(gx, gy, &block_id);
        if b != 0 {
            block_score[b as usize] += w;
        }
    }

    let max_cells: u32 = if tile.z <= 13 { 950 } else { 2600 };
    let min_cells: u32 = 2;
    let mut block_active = vec![false; block_cells.len()];
    let mut any_active = false;
    for b in 1..block_cells.len() {
        let cells = block_cells[b];
        if cells < min_cells || cells > max_cells {
            continue;
        }
        let s = block_score[b];
        if s >= 4.2 && s >= 0.42 * (cells as f32).sqrt() {
            block_active[b] = true;
            any_active = true;
        }
    }

    if !any_active {
        return;
    }

    let Some(mut polygon) = extract_marching_squares_mesh(&block_id, &block_active) else {
        return;
    };
    polygon.wind_counter_clockwise();

    result.register_style(
        BakedStyle::from_fill(&commercial_fill, &style.palette),
        commercial_fill.key,
        LinePlacement::Ground,
    );
    result.append_ground(polygon, commercial_fill.key, LinePlacement::Ground);
}

fn active_commercial_fill(tile: Tile, style: &MapStyleRuntime) -> Option<FillStyle> {
    let style_tile = to_style_tile(tile);
    let com_attrs = [("kind", Value::String("commercial"))];
    let res_attrs = [("kind", Value::String("residential"))];
    let com_feature = SchemaFeature::new("landuse", style_tile, GeometryType::Polygon, &com_attrs);
    let res_feature = SchemaFeature::new("landuse", style_tile, GeometryType::Polygon, &res_attrs);
    let com_style = style.make_style(&com_feature, &FeatureFacts::None);
    let res_style = style.make_style(&res_feature, &FeatureFacts::None);
    let FeatureStyle::Fill(com_fill) = com_style else {
        return None;
    };
    if style.palette.get(com_fill.color).resolved(0.0)[3] <= 0.0 {
        return None;
    }
    if let FeatureStyle::Fill(res_fill) = res_style
        && style.palette.get(com_fill.color) == style.palette.get(res_fill.color)
    {
        return None;
    }
    Some(com_fill)
}

#[inline]
fn to_grid(tile_x: i32, tile_y: i32) -> Option<(usize, usize)> {
    let gx = (tile_x as f32 * INV_CELL).floor() as i32 + PAD as i32;
    let gy = (tile_y as f32 * INV_CELL).floor() as i32 + PAD as i32;
    if gx >= 0 && gx < GRID as i32 && gy >= 0 && gy < GRID as i32 {
        Some((gx as usize, gy as usize))
    } else {
        None
    }
}

#[inline]
fn to_grid_clamped(tile_x: i32, tile_y: i32) -> (i32, i32) {
    let gx = ((tile_x as f32 * INV_CELL).floor() as i32 + PAD as i32).clamp(-64, GRID as i32 + 64);
    let gy = ((tile_y as f32 * INV_CELL).floor() as i32 + PAD as i32).clamp(-64, GRID as i32 + 64);
    (gx, gy)
}

fn is_street_or_rail_barrier(f: &ReadFeature<'_>) -> bool {
    if let Some(road_facts) = f.facts.road()
        && road_facts.layer < 0
    {
        return false;
    }
    if let FeatureStyle::Road(road_style) = &f.style {
        if road_style.level == RoadLevel::Tunnel {
            return false;
        }
        // Automobile streets (`minor` = 50 and up) carve city blocks; parking
        // aisles (`service` = 45..46) and footpaths (`path` = 35) do not.
        if road_style.class_priority >= 50 {
            return true;
        }
    }
    // Surface rail lines also separate commercial blocks cleanly (e.g. Shinjuku Station).
    let class_or_kind = attr_str(&f.attributes, "class").or_else(|| attr_str(&f.attributes, "kind"));
    let brunnel = attr_str(&f.attributes, "brunnel");
    let is_tunnel = attr_bool(&f.attributes, "is_tunnel") || brunnel == Some("tunnel");
    !is_tunnel && matches!(class_or_kind, Some("rail" | "transit"))
}

/// 4-connected supercover Bresenham segment so 4-connected block flood-fill
/// never leaks diagonally across 45-degree streets.
fn rasterize_barrier_segment(x0: i32, y0: i32, x1: i32, y1: i32, barrier: &mut [bool]) {
    let (mut gx0, mut gy0) = to_grid_clamped(x0, y0);
    let (gx1, gy1) = to_grid_clamped(x1, y1);
    let dx = (gx1 - gx0).abs();
    let dy = -(gy1 - gy0).abs();
    let sx = if gx0 < gx1 { 1 } else { -1 };
    let sy = if gy0 < gy1 { 1 } else { -1 };
    let mut err = dx + dy;

    let mark = |x: i32, y: i32, buf: &mut [bool]| {
        if x >= 0 && x < GRID as i32 && y >= 0 && y < GRID as i32 {
            buf[y as usize * GRID + x as usize] = true;
        }
    };

    loop {
        mark(gx0, gy0, barrier);
        if gx0 == gx1 && gy0 == gy1 {
            break;
        }
        let e2 = 2 * err;
        let step_x = e2 >= dy;
        let step_y = e2 <= dx;
        if step_x && step_y {
            // Seal diagonal step corner so 4-connected flood-fill cannot cross.
            mark(gx0 + sx, gy0, barrier);
        }
        if step_x {
            err += dy;
            gx0 += sx;
        }
        if step_y {
            err += dx;
            gy0 += sy;
        }
    }
}

fn rasterize_polygon_barrier(ring: &[mvt::geometry::Point], barrier: &mut [bool]) {
    if ring.len() < 3 {
        return;
    }
    let mut min_gy = GRID as i32;
    let mut max_gy = -1i32;
    for pt in ring {
        let gy = (pt.y as f32 * INV_CELL).floor() as i32 + PAD as i32;
        min_gy = min_gy.min(gy);
        max_gy = max_gy.max(gy);
    }
    let y_start = min_gy.clamp(0, GRID as i32 - 1);
    let y_end = max_gy.clamp(0, GRID as i32 - 1);
    if y_start > y_end {
        return;
    }

    let mut xs: Vec<f32> = Vec::with_capacity(16);
    for gy in y_start..=y_end {
        let sample_y = ((gy - PAD as i32) as f32 + 0.5) * CELL;
        xs.clear();
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            let ay = a.y as f32;
            let by = b.y as f32;
            if (ay <= sample_y && by > sample_y) || (by <= sample_y && ay > sample_y) {
                let t = (sample_y - ay) / (by - ay);
                xs.push(a.x as f32 + t * (b.x as f32 - a.x as f32));
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for pair in xs.chunks_exact(2) {
            let gx0 = ((pair[0] * INV_CELL).floor() as i32 + PAD as i32).clamp(0, GRID as i32 - 1);
            let gx1 = ((pair[1] * INV_CELL).ceil() as i32 + PAD as i32).clamp(0, GRID as i32 - 1);
            let row = gy as usize * GRID;
            for gx in gx0..=gx1 {
                barrier[row + gx as usize] = true;
            }
        }
    }
}

fn ring_centroid_cell(ring: &[mvt::geometry::Point]) -> Option<(usize, usize)> {
    if ring.is_empty() {
        return None;
    }
    let mut sx = 0i64;
    let mut sy = 0i64;
    for pt in ring {
        sx += pt.x as i64;
        sy += pt.y as i64;
    }
    let n = ring.len() as i64;
    to_grid((sx / n) as i32, (sy / n) as i32)
}

fn nearest_non_barrier_block(gx: usize, gy: usize, block_id: &[u32]) -> u32 {
    let direct = block_id[gy * GRID + gx];
    if direct != 0 {
        return direct;
    }
    for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
        let nx = gx as i32 + dx;
        let ny = gy as i32 + dy;
        if nx >= 0 && nx < GRID as i32 && ny >= 0 && ny < GRID as i32 {
            let b = block_id[ny as usize * GRID + nx as usize];
            if b != 0 {
                return b;
            }
        }
    }
    0
}

fn commercial_poi_weight(f: &ReadFeature<'_>) -> f32 {
    let sub = attr_str(&f.attributes, "subclass");
    let cls = attr_str(&f.attributes, "class");
    let knd = attr_str(&f.attributes, "kind");
    for tag in [sub, knd, cls].into_iter().flatten() {
        match tag.to_ascii_lowercase().as_str() {
            "mall" | "department_store" | "marketplace" | "shopping_centre" => return 3.5,
            "office" | "commercial" | "company" | "bank" | "bureau_de_change" | "hotel"
            | "motel" | "hostel" | "guest_house" | "lodging" | "cinema" | "theatre"
            | "arts_centre" | "art_gallery" | "music_venue" | "events_venue"
            | "conference_centre" | "pharmacy" | "chemist" | "car_rental" => return 1.35,
            "shop" | "retail" | "supermarket" | "convenience" | "clothes" | "clothing_store"
            | "grocery" | "bakery" | "butcher" | "alcohol" | "alcohol_shop" | "wine" | "deli"
            | "confectionery" | "greengrocer" | "seafood" | "florist" | "books" | "stationery"
            | "gift" | "jewelry" | "watches" | "shoes" | "bag" | "fashion_accessories"
            | "cosmetics" | "perfumery" | "beauty" | "hairdresser" | "electronics"
            | "mobile_phone" | "hifi" | "furniture" | "houseware" | "hardware"
            | "doityourself" | "toys" | "optician" | "pet" | "kiosk" | "variety_store"
            | "baby_goods" | "laundry" | "dry_cleaning" | "copyshop" | "second_hand"
            | "antiques" | "musical_instrument" | "photo" | "fabric" | "tobacco" | "newsagent"
            | "travel_agency" => return 1.25,
            "restaurant" | "fast_food" | "cafe" | "coffee" | "bar" | "pub" | "beer"
            | "biergarten" | "food_court" | "ice_cream" | "nightclub" | "pastry" | "tea"
            | "juice_bar" => return 1.0,
            _ => {}
        }
    }
    0.0
}

fn commercial_building_weight(f: &ReadFeature<'_>) -> f32 {
    let detail = attr_str(&f.attributes, "kind_detail")
        .or_else(|| attr_str(&f.attributes, "subclass"))
        .or_else(|| attr_str(&f.attributes, "class"));
    if let Some(tag) = detail {
        let lower = tag.to_ascii_lowercase();
        match lower.as_str() {
            "mall" | "department_store" | "retail" | "commercial" | "supermarket" => return 2.8,
            "office" | "hotel" => return 2.4,
            "apartments" | "residential" | "house" | "detached" | "dormitory" | "terrace" => {
                return 0.0;
            }
            _ => {}
        }
    }
    if let Some(b) = f.facts.building()
        && let Some(h) = b.height_metres
    {
        if h >= 65.0 {
            return 3.0;
        }
        if h >= 40.0 {
            return 1.8;
        }
    }
    0.0
}

fn attr_str<'a>(attrs: &[(&str, Value<'a>)], key: &str) -> Option<&'a str> {
    for &(k, v) in attrs {
        if k == key
            && let Value::String(s) = v
        {
            return Some(s);
        }
    }
    None
}

fn attr_bool(attrs: &[(&str, Value<'_>)], key: &str) -> bool {
    for &(k, v) in attrs {
        if k == key {
            return match v {
                Value::Bool(b) => b,
                Value::Int(n) => n != 0,
                Value::UInt(n) => n != 0,
                Value::String(s) => s == "true" || s == "1" || s == "yes",
                _ => false,
            };
        }
    }
    false
}

/// Extracts a smooth, 45°-beveled triangle mesh over `[0..4096, 0..4096]`
/// (`INNER x INNER` interior cells) from the `2x2` corner-averaged occupancy
/// field, merging contiguous interior `case == 15` row runs into single quads.
fn extract_marching_squares_mesh(block_id: &[u32], block_active: &[bool]) -> Option<ParsedPolygon> {
    let is_on = |gx: usize, gy: usize| -> f32 {
        let b = block_id[gy * GRID + gx] as usize;
        if b != 0 && block_active[b] { 1.0 } else { 0.0 }
    };

    // Corner scalar field `v[(INNER + 1) * (INNER + 1)]` for interior corners `0..=INNER`.
    let stride = INNER + 1;
    let mut corner = vec![0.0f32; stride * stride];
    for cy in 0..=INNER {
        let gy = cy + PAD;
        for cx in 0..=INNER {
            let gx = cx + PAD;
            corner[cy * stride + cx] = 0.25
                * (is_on(gx - 1, gy - 1)
                    + is_on(gx, gy - 1)
                    + is_on(gx - 1, gy)
                    + is_on(gx, gy));
        }
    }

    let mut vertices: Vec<V2> = Vec::with_capacity(1024);
    let mut indices: Vec<u32> = Vec::with_capacity(2048);

    fn push_tri(vertices: &mut Vec<V2>, indices: &mut Vec<u32>, a: V2, b: V2, c: V2) {
        let base = vertices.len() as u32;
        vertices.push(render_point(a));
        vertices.push(render_point(b));
        vertices.push(render_point(c));
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    fn push_quad(vertices: &mut Vec<V2>, indices: &mut Vec<u32>, a: V2, b: V2, c: V2, d: V2) {
        let base = vertices.len() as u32;
        vertices.push(render_point(a));
        vertices.push(render_point(b));
        vertices.push(render_point(c));
        vertices.push(render_point(d));
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    let interp = |p0: V2, p1: V2, v0: f32, v1: f32| -> V2 {
        let denom = v1 - v0;
        let t = if denom.abs() < 1e-5 { 0.5 } else { ((ISO - v0) / denom).clamp(0.0, 1.0) };
        V2::new(p0.x + (p1.x - p0.x) * t, p0.y + (p1.y - p0.y) * t)
    };

    for cy in 0..INNER {
        let y0 = cy as f32 * CELL;
        let y1 = (cy + 1) as f32 * CELL;
        let mut cx = 0;
        while cx < INNER {
            let v00 = corner[cy * stride + cx]; // top-left
            let v10 = corner[cy * stride + cx + 1]; // top-right
            let v11 = corner[(cy + 1) * stride + cx + 1]; // bottom-right
            let v01 = corner[(cy + 1) * stride + cx]; // bottom-left

            let mask = ((v00 >= ISO) as u8)
                | (((v10 >= ISO) as u8) << 1)
                | (((v11 >= ISO) as u8) << 2)
                | (((v01 >= ISO) as u8) << 3);

            if mask == 0 {
                cx += 1;
                continue;
            }

            // Fast-path: merge contiguous horizontal runs of full interior cells (`mask == 15`).
            if mask == 15 {
                let start_cx = cx;
                cx += 1;
                while cx < INNER {
                    let nv10 = corner[cy * stride + cx + 1];
                    let nv11 = corner[(cy + 1) * stride + cx + 1];
                    if nv10 >= ISO && nv11 >= ISO {
                        cx += 1;
                    } else {
                        break;
                    }
                }
                let rx0 = start_cx as f32 * CELL;
                let rx1 = cx as f32 * CELL;
                push_quad(
                    &mut vertices,
                    &mut indices,
                    V2::new(rx0, y0),
                    V2::new(rx1, y0),
                    V2::new(rx1, y1),
                    V2::new(rx0, y1),
                );
                continue;
            }

            let x0 = cx as f32 * CELL;
            let x1 = (cx + 1) as f32 * CELL;
            let p00 = V2::new(x0, y0);
            let p10 = V2::new(x1, y0);
            let p11 = V2::new(x1, y1);
            let p01 = V2::new(x0, y1);

            let top = interp(p00, p10, v00, v10);
            let right = interp(p10, p11, v10, v11);
            let bottom = interp(p01, p11, v01, v11);
            let left = interp(p00, p01, v00, v01);

            match mask {
                1 => push_tri(&mut vertices, &mut indices, p00, top, left),
                2 => push_tri(&mut vertices, &mut indices, top, p10, right),
                3 => push_quad(&mut vertices, &mut indices, p00, p10, right, left),
                4 => push_tri(&mut vertices, &mut indices, right, p11, bottom),
                5 => {
                    push_quad(&mut vertices, &mut indices, p00, top, right, bottom);
                    push_quad(&mut vertices, &mut indices, p00, bottom, p11, left);
                }
                6 => push_quad(&mut vertices, &mut indices, top, p10, p11, bottom),
                7 => {
                    push_quad(&mut vertices, &mut indices, p00, p10, p11, bottom);
                    push_tri(&mut vertices, &mut indices, p00, bottom, left);
                }
                8 => push_tri(&mut vertices, &mut indices, left, bottom, p01),
                9 => push_quad(&mut vertices, &mut indices, p00, top, bottom, p01),
                10 => {
                    push_quad(&mut vertices, &mut indices, top, p10, right, bottom);
                    push_quad(&mut vertices, &mut indices, top, bottom, p01, left);
                }
                11 => {
                    push_quad(&mut vertices, &mut indices, p00, p10, right, bottom);
                    push_tri(&mut vertices, &mut indices, p00, bottom, p01);
                }
                12 => push_quad(&mut vertices, &mut indices, left, right, p11, p01),
                13 => {
                    push_quad(&mut vertices, &mut indices, p00, top, right, p11);
                    push_tri(&mut vertices, &mut indices, p00, p11, p01);
                }
                14 => {
                    push_quad(&mut vertices, &mut indices, top, p10, p11, p01);
                    push_tri(&mut vertices, &mut indices, top, p01, left);
                }
                _ => {}
            }
            cx += 1;
        }
    }

    if indices.is_empty() {
        None
    } else {
        Some(ParsedPolygon::new(vertices, indices))
    }
}
