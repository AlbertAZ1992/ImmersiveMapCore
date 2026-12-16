// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT
// requires: ../../shadows/shaders/shadow.wgsl ../../ground-fog/shaders/ground-fog.wgsl standing-frame.wgsl

// The extruded buildings of the flat map, a port of the Swift engine's
// TileExtruded.metal: opaque, with a regular depth test, into the world
// pass, and the same geometry depth-only from the light's camera into the
// shadow map. Faces keep their flat base colour and darken where the
// shadow map says the sun is occluded, with two tonal cues on top. On the
// ground relief (kExtrudedRelief) each building stands level at the
// terrain's height under its anchor.

// The CPU quantizes positions to quarter tile units (14.2 fixed point).
const kExtrudedPositionInverseScale: f32 = 0.25;

/// The ground relief (GroundReliefStore): the building rises by its lift,
/// one per building of the tile (buildingLifts, the terrain's metres under
/// its anchor, BuildingReliefLifts), the metres less the frame's datum,
/// times the frame's strength and the world units a metre spans, so it
/// stands level on the slope under it.
override kExtrudedRelief: bool = false;

// What a tile's lifts are drawn with this frame: the world units a metre
// spans, the datum in metres (the terrain under the point the camera looks
// at) and the frame's strength, as the ground's (ground-relief.wgsl).
struct BuildingLift {
    unitsPerMetre: f32,
    datumMetres: f32,
    strength: f32,
    padding: f32,
}

// One draw, read at the draw's instance index (its firstInstance): the
// tile's model matrix with the rise in its z scale (the world pass), or the
// light's projection-view times it (the casters), the world units a metre
// of height spans for the depth cue, and the model's z scale, which a lift
// in world units is divided by to rise in the tile's own units.
struct BuildingDraw {
    model: mat4x4f,
    metersToWorldZ: f32,
    modelZScale: f32,
    // Zero keeps the original style. Otherwise styles[facadeStart + ordinal]
    // carries (anchorX, anchorY, roofHeight, persistent feature seed).
    facadeStart: f32,
    facadeMode: f32,
}

@group(1) @binding(0) var<storage, read> draws: array<BuildingDraw>;
// The tile's extruded style table: each building style's place in the
// frame's palette (the Swift `TilePolygonStyle`), and its flags.
struct ExtrudedStyle {
    paletteIndex: u32,
    flags: u32,
}

// The frame's palette, in the standing frame (group 0): the colour every
// style names, resolved for the frame.
@group(0) @binding(7) var<storage, read> palette: array<vec4f>;
@group(2) @binding(0) var<storage, read> styles: array<ExtrudedStyle>;
@group(3) @binding(0) var<storage, read> buildingLifts: array<f32>;
@group(3) @binding(1) var<uniform> buildingLift: BuildingLift;

// The tile-local z a building rises by on the relief: its lift's metres
// over the datum at the frame's strength, in world units, over the model's
// z scale. Zero on the plane.
fn buildingLiftLocalZ(ordinal: u32, modelZScale: f32) -> f32 {
    if (!kExtrudedRelief || modelZScale <= 0.0) {
        return 0.0;
    }
    let lift = buildingLifts[min(ordinal, arrayLength(&buildingLifts) - 1u)];
    return (lift - buildingLift.datumMetres) * buildingLift.strength * buildingLift.unitsPerMetre / modelZScale;
}

// The 12-byte ExtrudedVertexIn: the position as raw sint16 (fetched as four,
// the fourth the normal's first bytes, unused), the normal as snorm8, the
// style index and the building's ordinal (the relief's lifts).
struct ExtrudedVertexIn {
    @location(0) position: vec4i,
    @location(1) normalXY: vec2f,
    @location(2) normalZ: f32,
    @location(3) styleIndex: u32,
    @location(4) buildingOrdinal: u32,
}

struct ExtrudedVertexOut {
    @builtin(position) position: vec4f,
    @location(0) worldPosition: vec3f,
    @location(1) worldNormal: vec3f,
    @location(2) @interpolate(flat) color: vec3f,
    @location(3) @interpolate(flat) metersToWorldZ: f32,
    // The world z of the ground the building stands on, its lift: the depth cue counts the height from it.
    @location(4) @interpolate(flat) groundZ: f32,
    @location(5) local: vec3f,
    @location(6) @interpolate(flat) facade: vec3f,
}

@vertex
fn tileExtrudedVertex(in: ExtrudedVertexIn, @builtin(instance_index) drawIndex: u32) -> ExtrudedVertexOut {
    let draw = draws[drawIndex];
    var localPosition = vec3f(in.position.xyz) * kExtrudedPositionInverseScale;
    localPosition.z += buildingLiftLocalZ(in.buildingOrdinal, draw.modelZScale);
    let worldPosition = draw.model * vec4f(localPosition, 1.0);
    let normalMatrix = mat3x3f(draw.model[0].xyz, draw.model[1].xyz, draw.model[2].xyz);
    var out: ExtrudedVertexOut;
    out.position = camera.matrix * worldPosition;
    out.worldPosition = worldPosition.xyz;
    out.worldNormal = normalize(normalMatrix * vec3f(in.normalXY, in.normalZ));
    out.color = palette[styles[in.styleIndex].paletteIndex].rgb;
    let address = u32(draw.facadeStart) + in.buildingOrdinal;
    if (draw.facadeMode > 0.0 && draw.facadeStart > 0.0 && address < arrayLength(&styles) / 2u) {
        let a = styles[2u * address];
        let b = styles[2u * address + 1u];
        let record = bitcast<vec4f>(vec4u(a.paletteIndex, a.flags, b.paletteIndex, b.flags));
        // The default parser expands each metre to eight z units at anchor zoom 16.
        let metres = draw.model[0].x / max(8.0 * draw.metersToWorldZ, 1e-9);
        let local = vec3f(localPosition.xy - record.xy, f32(in.position.z) * 0.25);
        out.local = local * metres;
        out.facade = vec3f(record.z * metres, record.w, draw.facadeMode);
    }
    out.metersToWorldZ = draw.metersToWorldZ;
    out.groundZ = buildingLiftLocalZ(in.buildingOrdinal, draw.modelZScale) * draw.modelZScale;
    return out;
}

// Depth cues without a lighting model: roofs keep the base colour, walls
// darken a step, the sun-facing side of a wall lighter than the far side,
// so roof, lit wall, side wall and shaded wall are four distinct tones, and
// walls darken toward the ground over the first 30 m (the ambient occlusion
// of street canyons). Both never exceed 1.
const kWallShadeBase: f32 = 0.90;
const kWallShadeSunSwing: f32 = 0.07;
const kBaseDarkening: f32 = 0.88;
const kGradientRampMeters: f32 = 30.0;

fn extrudedDepthCueShade(worldNormal: vec3f, heightMeters: f32, lightDirection: vec3f) -> f32 {
    let upness = saturate(worldNormal.z);
    var sunSide = 0.0;
    let normalLength = length(worldNormal.xy);
    let sunLength = length(lightDirection.xy);
    if (normalLength > 1.0e-3 && sunLength > 1.0e-3) {
        sunSide = dot(worldNormal.xy / normalLength, lightDirection.xy / sunLength);
    }
    let wallShade = kWallShadeBase + kWallShadeSunSwing * sunSide;
    let orientationShade = mix(wallShade, 1.0, upness);
    let gradient = mix(kBaseDarkening, 1.0, smoothstep(0.0, kGradientRampMeters, heightMeters));
    return orientationShade * gradient;
}

// Keep the glass and masonry legible without aliasing when a storey falls below a pixel.
fn facadeBand(x: f32, centre: f32, width: f32, aa: f32) -> f32 {
    return 1.0 - smoothstep(width - aa, width + aa, abs(x - centre));
}

fn facadeRandom(cell: vec2f, seed: f32) -> f32 {
    var p = fract(vec3f(cell.xyx) * vec3f(0.1031, 0.1030, 0.0973) + seed);
    p += dot(p, p.yzx + vec3f(33.33));
    return fract((p.x + p.y) * p.z);
}

struct FacadeSample {
    local: vec3f,
    top: f32,
    seed: f32,
    mode: f32,
    normal: vec3f,
    pixel: vec3f,
    view: vec3f,
}

// Keep short, single-storey volumes legible without inventing extra floors.
// Bays fade before they become subpixel. A continuous fascia survives longer.
fn streetFront(f: FacadeSample, base: vec3f) -> vec3f {
    let axis = vec2f(-f.normal.y, f.normal.x);
    let u = dot(f.local.xy, axis);
    let shop = f.seed < 0.32;
    let workshop = f.seed > 0.81;
    let span = select(select(3.7, 4.6, shop), 6.2, workshop);
    let pixel = vec2f(dot(abs(axis), f.pixel.xy), f.pixel.z);
    let top = max(1.0, f.top);
    let aa = clamp(0.55 * pixel / vec2f(span, top), vec2f(0.02), vec2f(0.48));
    let visible = (1.0 - smoothstep(0.12, 0.38, max(aa.x, aa.y))) * smoothstep(2.0, 3.4, top);
    let bay = u / span + f.seed;
    let x = fract(bay);
    let z = f.local.z / top;
    let seed = facadeRandom(vec2f(floor(bay), 1.0), f.seed);
    let entrance = seed > 0.83 && !workshop;
    let bottom = select(select(0.27, 0.11, shop), 0.02, entrance);
    let sill = select(bottom, 0.54, workshop);
    let paneX = facadeBand(x, 0.5, select(0.29, 0.427, shop || workshop), aa.x);
    let paneY = facadeBand(z, (0.745 + sill) * 0.5, (0.745 - sill) * 0.5, aa.y);
    let seam = facadeBand(x, 0.5, 0.023, aa.x) * select(0.34, 0.0, entrance);
    let panes = paneX * paneY * (1.0 - seam);
    let eave = facadeBand(z, 0.81, 0.045, aa.y);
    let plinth = 1.0 - smoothstep(0.0, 0.21, z);
    let wall = base * (1.0 - 0.17 * plinth - 0.115 * eave);
    let daylight = mix(vec3f(0.36, 0.46, 0.53), vec3f(0.61, 0.73, 0.78), seed);
    var pane = mix(wall, daylight, select(0.56, 0.72, shop));
    if (f.mode > 1.5) {
        let lit = smoothstep(select(0.68, 0.38, shop), 0.93, seed);
        let warm = mix(vec3f(0.99, 0.69, 0.36), vec3f(1.0, 0.9, 0.68), f.seed);
        pane = mix(wall * 0.74, warm, lit * select(0.51, 0.18, workshop));
    }
    // The lintel casts a shallow shadow inside the opening. Keep the raised
    // sill off doorways and let the moulding fade before the window itself.
    let detail = 1.0 - smoothstep(0.025, 0.105, max(aa.x, aa.y));
    let head = facadeBand(z, 0.714, 0.034, aa.y) * panes;
    let sillLip = facadeBand(z, sill - 0.025, 0.024, aa.y) * paneX;
    let ledge = select(sillLip, 0.0, entrance || shop);
    let transom = facadeBand(z, 0.595, 0.018, aa.y) * panes;
    let rail = select(0.0, transom, shop || entrance);
    let face = mix(wall, pane, panes);
    let depth = (0.115 * ledge - 0.17 * head - 0.26 * rail) * detail;
    return mix(base, face * (1.0 + depth), visible);
}

// Recess the window head on masonry. On curtain walls, a fine vertical fin
// catches the light only while it still spans enough screen pixels.
fn windowDepth(p: vec2f, aa: vec2f, pane: f32, tower: f32, width: f32) -> f32 {
    let clear = 1.0 - smoothstep(0.04, 0.21, max(aa.x, aa.y));
    let fin = facadeBand(p.x, 0.5, 0.017, aa.x) * pane;
    let jamb = facadeBand(p.x, 0.5 - width + 0.035, 0.04, aa.x) * pane;
    let sill = facadeBand(p.y, 0.16, 0.034, aa.y) * pane;
    return clear * mix(0.10 * sill - 0.14 * jamb, 0.18 * fin - 0.095 * jamb, tower);
}

// Group bays in threes on framed towers and keep the slab lip separate
// from the shadow beneath it. A group survives longer than a single pane.
fn facadeCourses(uv: vec2f, aa: vec2f, vertical: bool, tower: f32) -> f32 {
    let px = aa.x / 3.0;
    let x = fract((uv.x + 1.0) / 3.0);
    let pier = facadeBand(x, 0.5, 0.045, px);
    let recess = facadeBand(x, 0.564, 0.028, px);
    let reveal = (0.13 * pier - 0.17 * recess) * (1.0 - smoothstep(0.03, 0.14, px));
    let y = fract(uv.y);
    let ledge = facadeBand(y, 0.112, 0.037, aa.y);
    let shadow = facadeBand(y, 0.041, 0.058, aa.y);
    let course = (0.09 * ledge - 0.18 * shadow) * (1.0 - smoothstep(0.07, 0.28, aa.y));
    let ribs = select(0.17, 0.86, vertical) * tower;
    return mix(course, reveal, ribs);
}

// Place horizontal courses between a ground-floor shopfront and a parapet.
// The coordinate frame belongs to the building, so panning never scrolls the windows.
fn facadeFinish(f: FacadeSample, base: vec3f) -> vec3f {
    if (f.top <= 6.4) {
        if (f.normal.z > 0.38) { return base; }
        return streetFront(f, base);
    }
    let u = dot(f.local.xy, vec2f(-f.normal.y, f.normal.x));
    let finish = fract(f.seed * 11.3);
    let porcelain = finish < 0.31;
    let sandstone = finish > 0.76;
    let jade = finish >= 0.31 && finish < 0.49;
    let z = f.local.z;
    let top = max(1.0, f.top);
    let t = saturate(z / top);
    let tall = smoothstep(19.0, 61.0, top);
    let tower = smoothstep(42.0, 114.0, top);
    let night = f.mode > 2.5;
    let dusk = f.mode > 1.5 && !night;
    let vertical = f.seed > 0.64;
    let ribbon = f.seed < 0.27;
    let bay = mix(3.8, 5.2, fract(f.seed * 13.7)) * select(1.0, 0.69, vertical);
    let lobby = mix(3.3, 6.0, tall);
    let floors = max(1.0, round((top - lobby) / mix(3.65, 4.65, tower)));
    let floorHeight = max(2.4, (top - lobby) / floors);
    let uv = vec2f(u / bay + 0.5, (z - lobby) / floorHeight);
    let tile = floor(uv);
    let p = fract(uv);
    let pixel = vec2f(dot(abs(f.normal.yx), f.pixel.xy), f.pixel.z);
    let aa = clamp(0.54 * pixel / vec2f(bay, floorHeight), vec2f(0.012), vec2f(0.52));
    let visible = 1.0 - smoothstep(0.18, 0.54, max(aa.x, aa.y));
    let width = select(select(0.35, 0.475, ribbon), 0.395, vertical);
    let height = select(mix(0.32, 0.412, tower), 0.485, vertical);
    let windowX = facadeBand(p.x, 0.5, width, aa.x);
    let windowY = facadeBand(p.y, 0.51, height, aa.y);
    let pane = windowX * windowY;
    let glazing = mix(0.25, select(0.87, 0.42, porcelain || sandstone), tall);
    let floorPane = facadeBand(fract(u / 4.1), 0.5, 0.434, aa.x);
    let aboveShop = smoothstep(lobby - 0.45, lobby + 0.12, z);
    let front = mix(floorPane * 0.82, pane, aboveShop);
    let rim = 1.0 - smoothstep(0.25, mix(0.8, 1.72, tall), top - z);
    let cornice = facadeBand(z, lobby, 0.43, max(0.08, pixel.y * 0.6));
    let band = facadeBand(fract(uv.y / 8.0), 0.04, 0.043, max(0.007, aa.y / 8.0));
    let frame = max(max(rim, cornice), band * 0.8 * tall);
    let shade = smoothstep(0.0, min(16.0, top * 0.8), z);
    let reflectance = pow(1.0 - saturate(dot(f.view, f.normal)), 2.0);
    let floorSeed = facadeRandom(vec2f(0.0, tile.y), f.seed);
    let variation = facadeRandom(tile, f.seed);
    // A steep lower roof plane must not inherit the storey's illuminated windows.
    let roof = smoothstep(0.22, 0.48, f.normal.z);
    let detail = smoothstep(3.0, 8.0, top);
    let glassRatio = mix(0.33, 0.9, tall) * mix(0.54, 1.0, tower);
    if (night || dusk) {
        // Occupied rooms span several bays. Floors share a little ambient light
        // as individual window frames shrink below a pixel.
        let suite = vec2f(floor((tile.x + floorSeed * 3.0) / 4.0), tile.y);
        let pool = facadeRandom(suite, f.seed);
        // Office floors light up in strips while lower flats retain individual rooms.
        // Offset the tenancy pattern by building, never by the moving camera.
        let office = tall * smoothstep(0.28, 0.66, finish);
        let apartment = 0.20 * variation + 0.52 * pool + 0.28 * floorSeed;
        let tenancy = 0.09 * variation + 0.24 * pool + 0.67 * floorSeed;
        let occupancy = mix(apartment, tenancy, office);
        let lit = smoothstep(0.56, 0.82, occupancy);
        let light = mix(vec3f(1.0, 0.72, 0.38), vec3f(1.0, 0.93, 0.75), floorSeed);
        let cool = select(light, vec3f(0.56, 0.79, 0.99), jade);
        let glow = lit * mix(0.35, 0.86, variation) * (1.0 - frame) * front;
        let sky = select(vec3f(0.34, 0.38, 0.52), vec3f(0.16, 0.26, 0.42), night);
        let wall = mix(base, sky, (0.10 + 0.37 * t) * (0.35 + 0.54 * tall));
        let paneShade = mix(0.13, 0.32, tall) * front * visible;
        let crown = rim * tower * select(0.04, 0.34, f.seed > 0.59);
        let lobbyLight = (1.0 - aboveShop) * (0.07 + 0.12 * pool) * floorPane;
        let ambient = (1.0 - visible) * (0.012 + 0.022 * f.seed) * tall;
        let lantern = tower * smoothstep(0.74, 0.98, f.seed);
        let topFloor = smoothstep(top - 3.6 * floorHeight, top - 1.5 * floorHeight, z);
        let penthouse = topFloor * lantern * front * (1.0 - rim) * visible;
        let lamps = (max(glow, lobbyLight) * visible + ambient) * detail;
        let occupied = max(lamps, 0.42 * penthouse) + crown * visible;
        let facade = mix(wall * (1.0 - paneShade), cool, saturate(occupied));
        return mix(facade, wall * 1.06, roof);
    }

    let wallWarm = vec3f(0.917, 0.894, 0.853);
    let wallCool = vec3f(0.855, 0.911, 0.922);
    let stone = mix(wallCool, wallWarm, smoothstep(0.26, 0.82, finish));
    let enamel = mix(stone, vec3f(0.967, 0.976, 0.974), 0.42 * tall);
    let reveal = facadeBand(p.y, 0.5 + height - 0.03, 0.062, aa.y) * windowX;
    let roofColor = mix(base, mix(stone, wallCool, 0.54), 0.64 + 0.20 * tall);
    let azure = mix(vec3f(0.35, 0.54, 0.68), vec3f(0.64, 0.81, 0.92), t);
    let teal = mix(vec3f(0.415, 0.60, 0.64), vec3f(0.69, 0.84, 0.85), t);
    let silver = mix(vec3f(0.61, 0.676, 0.728), wallCool, t);
    let bronze = mix(vec3f(0.5, 0.546, 0.56), vec3f(0.824, 0.816, 0.793), t);
    let panes = select(select(azure, teal, jade), silver, porcelain);
    let gradient = mix(silver, select(panes, bronze, sandstone), 0.44 + 0.56 * tall);
    let glass = mix(gradient, vec3f(0.96, 0.97, 0.99), 0.38 * reflectance);
    let glint = facadeBand(t + u * 0.006, 0.74 + 0.21 * f.seed, 0.094, 0.07);
    let highlight = glint * tower * select(0.092, 0.025, sandstone || porcelain);
    let depth = windowDepth(p, aa, pane, tower, width) * aboveShop;
    let grain = 0.941 + 0.07 * variation + 0.036 * floorSeed;
    let sky = glass * (grain - 0.13 * reveal + highlight + depth);
    let masonry = mix(base, enamel, 0.55 + 0.41 * tall);
    let courses = facadeCourses(uv, aa, vertical, tower) * aboveShop * (1.0 - rim);
    let facade = mix(masonry, sky, glazing * front * (1.0 - frame)) * (1.0 + courses);
    let far = mix(base, mix(enamel, gradient, 0.52), glassRatio);
    let surface = mix(far, facade, visible * detail) * (0.905 + 0.095 * shade);
    return mix(surface, roofColor, roof);
}

// Project seams along the fall line, courses along the ridge. Work in the
// building's local frame so neither camera motion nor a tile reload moves them.
fn pitchedFinish(f: FacadeSample) -> f32 {
    let run = length(f.normal.xy);
    let fall = f.normal.xy / max(run, 0.001);
    let ridge = vec3f(-fall.y, fall.x, 0.0);
    let slope = vec3f(fall * f.normal.z, -run);
    let metal = f.seed < 0.61;
    let axis = select(slope, ridge, metal);
    let spacing = select(0.46, 0.77, metal);
    let coverage = dot(abs(axis), f.pixel) / spacing;
    if (coverage >= 0.44) { return 1.0; }
    let phase = fract(dot(f.local, axis) / spacing + f.seed);
    let aa = max(0.015, 0.5 * coverage);
    let edge = facadeBand(phase, 0.41, 0.052, aa);
    let shadow = facadeBand(phase, 0.55, 0.074, aa);
    let detail = 1.0 - smoothstep(0.09, 0.44, coverage);
    let contrast = select(0.46, 1.0, f.mode < 1.5);
    return 1.0 + detail * contrast * (0.055 * edge - 0.085 * shadow);
}

// A shared roof and plinth treatment. The seed belongs to an OSM feature,
// so adjoining pieces of a footprint keep the same finish across tile edges.
fn blockFinish(f: FacadeSample, base: vec3f) -> vec3f {
    let height = f.top;
    if (height <= 0.0) { return base; }
    let seed = f.seed;
    let roof = smoothstep(0.22, 0.48, f.normal.z);
    let low = 1.0 - smoothstep(9.0, 48.0, height);
    let wall = saturate(f.local.z / max(1.0, min(12.0, height)));
    let relief = 1.0 - (1.0 - wall) * (1.0 - roof) * 0.085;
    let light = (seed - 0.53) * (0.065 + low * 0.085);
    let gain = relief * (1.0 + light * mix(0.48, 1.0, roof));

    // Warm clay and cool zinc are restricted to the day facade material.
    var surface = base;
    if (f.mode < 1.5) {
        let warm = smoothstep(0.68, 0.96, seed);
        let mineral = mix(vec3f(0.68, 0.78, 0.81), vec3f(0.86, 0.78, 0.69), warm);
        surface = mix(base, mineral, roof * (0.12 + 0.23 * low));
    }
    if (roof == 0.0) { return surface * gain; }
    if (height <= 24.1 && f.normal.z < 0.998) {
        return surface * gain * mix(1.0, pitchedFinish(f), roof);
    }
    let reveal = 1.0 - smoothstep(0.15, 1.35, max(f.pixel.x, f.pixel.y));
    let along = select(f.local.x, f.local.y, seed > 0.51);
    let seam = abs(fract(along * (0.29 + 0.11 * seed) + seed) - 0.5);
    let projected = select(f.pixel.x, f.pixel.y, seed > 0.51);
    let rib = 1.0 - smoothstep(0.02, 0.06 + projected * 0.35, seam);
    let zinc = 1.0 - smoothstep(0.52, 0.87, seed);
    let shade = 1.0 - roof * low * rib * reveal * 0.06 * zinc;
    return surface * shade * gain;
}

// The flat base colour darkened where the static sun is occluded: walls
// turned from the sun are self-shadowed by the same factor as cast shadows.
// The cues fade out with the shadow, so a shadowed face keeps the pure
// shadow colour, tinted as the ground under it is.
@fragment
fn tileExtrudedFragment(in: ExtrudedVertexOut) -> @location(0) vec4f {
    let normal = normalize(in.worldNormal);
    let shadowFactor = sampleShadowFactor(shadow, shadowMap, shadowSampler, in.worldPosition, normal);
    let heightMeters = (in.worldPosition.z - in.groundZ) / max(in.metersToWorldZ, 1e-9);
    let depthCueShade = extrudedDepthCueShade(normal, min(heightMeters, 1.0e4), shadow.lightDirection.xyz);
    let appliedCue = mix(1.0, depthCueShade, shadowFactor);
    let footprint = fwidth(in.local);
    var finish = in.color;
    var cue = appliedCue;
    if (in.facade.z > 0.0) {
        let view = normalize(camera.eye - in.worldPosition);
        let f = FacadeSample(in.local, in.facade.x, in.facade.y, in.facade.z, normal, footprint, view);
        finish = blockFinish(f, facadeFinish(f, in.color));
        cue = mix(1.0, appliedCue, select(0.72, 0.35, in.facade.z > 1.5));
        // Keep the two pitches legible without drawing outlines along the ridge.
        if (in.facade.x <= 24.1 && normal.z > 0.38 && normal.z < 0.998) {
            let aspect = dot(normal.xy, shadow.lightDirection.xy);
            finish *= 0.92 + clamp(aspect * 0.38, -0.14, 0.10);
        }
    }
    let color = finish * cue * shadowColorMultiplier(shadow, shadowFactor);
    return vec4f(applyGroundFog(color, in.worldPosition, buildingFog), 1.0);
}

// The casters: the record's matrix is the light's projection-view times the
// tile's, and a caster nearer than the fitted near plane is pancaked onto
// it (the Metal depth clamp), so a tower taller than the fit still casts.
@vertex
fn tileExtrudedShadowVertex(@location(0) position: vec4i, @location(4) buildingOrdinal: u32, @builtin(instance_index) drawIndex: u32) -> @builtin(position) vec4f {
    let draw = draws[drawIndex];
    var localPosition = vec3f(position.xyz) * kExtrudedPositionInverseScale;
    localPosition.z += buildingLiftLocalZ(buildingOrdinal, draw.modelZScale);
    let clip = draw.model * vec4f(localPosition, 1.0);
    return vec4f(clip.xy, clamp(clip.z, 0.0, clip.w), clip.w);
}
