// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

// requires: tile-shading.wgsl ../../ground-fog/shaders/ground-fog.wgsl ../../shadows/shaders/shadow.wgsl ../../shadows/shaders/ground-shadow-receiver.wgsl ../relief/shaders/ground-relief.wgsl
// The flat map's tile geometry: the ground fills, the ground's line ribbons,
// the road buckets and the bridge overlay. A port of the Swift engine's
// Tile.metal. Prepended with tile-shading.wgsl.
//
// The Metal function constants are override constants here, so each pipeline
// variant compiles only what it draws. Every ground fragment is darkened
// by the ground shadow mask (ground-shadow-receiver.wgsl), or on the relief
// by the shadow map's windows at its raised point, and fogged.

/// The pass carries the analytic line fields (the ribbons class, the road
/// buckets and the bridge overlay). The fills classes carry a resolved colour.
override kTileLineFields: bool = false;
/// The road ribbons: deferred (the centreline and a direction, extruded here),
/// hard-edged, ordered by their rank depth.
override kTileRoadRibbons: bool = false;
/// The road ribbons that are not opaque this frame: blended, the gaps of a
/// dashed style discarded.
override kTileRoadBlended: bool = false;
/// The flattened ground raised by a heightmap (GroundReliefStore): the
/// vertex rises by the terrain's height under it, read from the relief's
/// texture (ground-relief.wgsl). The fills on the relief shade their slopes
/// (groundReliefHillshade) and darken where the terrain hides the sky.
override kTileGroundRelief: bool = false;
/// How far the relief's line primitives (the roads' edge lines) are pulled
/// toward the eye, a share of the clip w: WebGPU gives a line no depth bias,
/// which the relief's other classes over the ground draw with.
override kTileReliefLineDepthPull: f32 = 0.0;

struct Camera {
    matrix: mat4x4f,
    eye: vec3f,
}

/// One draw, read at the draw's instance index (its firstInstance): the tile's model matrix and its place in the rank-depth band
/// (the group's offset, and the step from one style rank to the next, 0 for a
/// flattened ground whose fills overlap nowhere).
struct TileDraw {
    model: mat4x4f,
    depthOffset: f32,
    depthRankStep: f32,
    // The road edge lines draw at a share of the road's alpha.
    alphaScale: f32,
    // Tile units per layout point at the source tile's nominal display scale:
    // the dash pattern stays anchored to the geometry (the Swift LineDashUniform).
    dashUnitsPerPoint: f32,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> overviewFade: OverviewFade;
@group(0) @binding(2) var<uniform> groundFog: GroundFog;
@group(1) @binding(0) var<storage, read> draws: array<TileDraw>;
@group(2) @binding(0) var<storage, read> styles: array<Style>;
@group(2) @binding(1) var<storage, read> styleZoomFades: array<vec2f>;
@group(2) @binding(2) var<storage, read> lineStyles: array<LineStyle>;

// The flat rank-depth step, one value with the sphere's.
const kFlatTileLayerDepthStep: f32 = 3.2e-6;
// The camera's near plane in view units (RenderCamera.nearPlane).
const kFlatCameraNearPlane: f32 = 0.01;
// The scale the camera's projection applies to the z of everything real: the
// ground divides it out and applies its own layer's scale.
const kFlatRealDepthScale: f32 = 1.0 - 1536.0 * kFlatTileLayerDepthStep;
// The farthest a deferred ribbon's vertex moves, in tile units.
const kTileDeferredRibbonMaximumUnits: f32 = 1024.0;
// The narrowest a road ribbon is extruded, in pixels from the centreline.
const kTileRoadMinimumHalfWidthPx: f32 = 0.24;
// The style ranks of one road band: a style past the last shares it.
const kTileRoadBandRanks: f32 = 12.0;
// The ground relief's depth (kTileGroundRelief): a hill has to hide the
// buildings behind it, so a flattened tile raised by its terrain keeps the
// real geometry's depth scale, which the camera applied (kFlatRealDepthScale
// is not divided out), and its band shrinks to a quarter and sits two steps
// behind the real geometry: the ground loses to a wall's base at its own
// depth as before, the roads and the lines over it keep their order among
// themselves. The pipelines give the roads and the lines over such a ground
// a slope-scaled depth bias, which keeps them over it where their triangles
// sample the terrain apart from the ground's.
const kReliefBandScale: f32 = 0.25;
const kReliefGroundBehind: f32 = 2.0 * kFlatTileLayerDepthStep;

struct VertexIn {
    @location(0) position: vec2f,
    @location(1) styleIndex: u32,
    @location(2) lineDistance: i32,
    @location(3) lineParameter: i32,
    @location(4) normal: vec2f,
}

struct VertexOut {
    @builtin(position) position: vec4f,
    @location(0) worldPos: vec3f,
    @location(1) color: vec4f,
    @location(2) @interpolate(flat) styleIndex: u32,
    @location(3) lineDistance: f32,
    @location(4) lineParameterRaw: f32,
    @location(5) @interpolate(flat) deferredEdgePx: f32,
    @location(6) widthAxis: vec2f,
    @location(7) @interpolate(flat) drawIndex: u32,
    // Where the point lies in the terrain its slopes are shaded by (the relief's fills).
    @location(8) reliefUV: vec2f,
    @location(9) tileUV: vec2f,
}

@vertex
fn tileVertex(in: VertexIn, @builtin(instance_index) drawIndex: u32) -> VertexOut {
    let draw = draws[drawIndex];
    var localPosition = in.position;
    var deferredEdgePx = 0.0;
    var widthAxis = vec2f(0.0);
    let model = draw.model;
    if (kTileLineFields) {
        // A deferred ribbon: the vertex is a point of the centreline and
        // carries the direction to extrude along, by the style's width
        // resolved in pixels right here.
        var normal = in.normal;
        if (dot(normal, normal) > 0.25) {
            normal = normalize(normal);
            widthAxis = normal;
            let lineStyle = lineStyles[in.styleIndex];
            let clipCentre = camera.matrix * (model * vec4f(localPosition, 0.0, 1.0));
            let clipAlong = camera.matrix * (model * vec4f(normal, 0.0, 0.0));
            let w0 = max(clipCentre.w, kFlatCameraNearPlane);
            let w1 = max(clipCentre.w + clipAlong.w, kFlatCameraNearPlane);
            let screenSpan = ((clipCentre.xy + clipAlong.xy) / w1 - clipCentre.xy / w0) * overviewFade.viewportSizePx * 0.5;
            let pixelsPerUnit = max(length(screenSpan), 1e-4);
            deferredEdgePx = tileLineEdgePixels(lineStyle, pixelsPerUnit, overviewFade.pixelsPerPoint, overviewFade.cameraZoom);
            var isotropicPixelsPerUnit = pixelsPerUnit;
            let modelScale = max(length(model[0].xyz), 1e-9);
            let groundWidths = overviewFade.pointWidthReferenceDepth > 0.0 && overviewFade.pointWidthCentrePixelsPerWorldUnit > 0.0;
            if (groundWidths) {
                isotropicPixelsPerUnit = max(overviewFade.pointWidthCentrePixelsPerWorldUnit * overviewFade.pointWidthReferenceDepth / w0 * modelScale, 1e-4);
            }
            var units: f32;
            if (lineStyle.widthPoints > 0.0 && groundWidths) {
                // A point-locked width lies on the ground: one ground half-width
                // per style, stated directly in tile units.
                units = deferredEdgePx / overviewFade.pointWidthCentrePixelsPerWorldUnit / modelScale;
            } else {
                var rimEdgePx = deferredEdgePx;
                if (lineStyle.widthPoints > 0.0) {
                    rimEdgePx *= tilePointWidthPerspectiveScale(overviewFade, w0, normal, clipCentre.xy / w0);
                }
                units = rimEdgePx / pixelsPerUnit;
            }
            if (kTileRoadRibbons) {
                units = max(units, kTileRoadMinimumHalfWidthPx / isotropicPixelsPerUnit);
            } else {
                units += kTileDeferredRibbonFeatherPx / isotropicPixelsPerUnit;
            }
            units = min(units, kTileDeferredRibbonMaximumUnits);
            localPosition += normal * units;
        }
    }
    var worldPosition = model * vec4f(localPosition, 0.0, 1.0);
    if (kTileGroundRelief) {
        worldPosition.z += groundReliefLift(localPosition);
    }
    var out: VertexOut;
    out.position = camera.matrix * worldPosition;
    // The flat surface lies on one plane: its depth is the projection's z of
    // that plane scaled by the layer's rank, under the real geometry's scale.
    var styleRank = f32(in.styleIndex);
    if (kTileRoadRibbons) {
        styleRank = min(styleRank, kTileRoadBandRanks - 1.0);
    }
    let layerDepthScale = 1.0 - draw.depthOffset - styleRank * draw.depthRankStep - kFlatTileLayerDepthStep;
    if (kTileGroundRelief) {
        out.position.z *= 1.0 + kReliefGroundBehind - (1.0 - layerDepthScale) * kReliefBandScale;
        out.position.z -= kTileReliefLineDepthPull * out.position.w;
        out.reliefUV = groundReliefShadingUV(localPosition);
    } else {
        out.position.z *= layerDepthScale / kFlatRealDepthScale;
        out.reliefUV = vec2f(0.0);
    }
    out.worldPos = worldPosition.xyz;
    out.tileUV = in.position / 4096.0;
    out.styleIndex = in.styleIndex;
    out.lineParameterRaw = f32(in.lineParameter);
    out.lineDistance = f32(in.lineDistance) / 127.0;
    out.deferredEdgePx = deferredEdgePx;
    out.widthAxis = widthAxis;
    out.drawIndex = drawIndex;
    out.color = vec4f(0.0);
    if (kTileRoadRibbons) {
        // The road's colour is final here: the style's, with its fade and ramp alpha.
        var color = tileLineZoomLook(lineStyles[in.styleIndex], styles[in.styleIndex].color, overviewFade.cameraZoom);
        color.a *= tileStyleFade(styleZoomFades[in.styleIndex], overviewFade.cameraZoom);
        color.a *= tilePointWidthRampAlpha(lineStyles[in.styleIndex], overviewFade.cameraZoom);
        out.color = color;
        // A road invisible this frame is cut whole: every vertex of its
        // polygons shares its style, so pushing them out of the clip volume
        // drops its triangles (the Swift clip distance).
        if (color.a <= 0.0) {
            out.position = vec4f(0.0, 0.0, -2.0, 1.0);
        }
    } else if (!kTileLineFields) {
        // The fills fold the zoom fade into the colour here.
        var color = styles[in.styleIndex].color;
        color.a *= tileStyleFade(styleZoomFades[in.styleIndex], overviewFade.cameraZoom);
        out.color = color;
    }
    return out;
}

/// The point-locked width of a deferred ribbon at this pixel's depth.
/// `position.w` is one over the view depth.
fn tileFragmentDeferredEdgePx(in: VertexOut) -> f32 {
    var deferredEdgePx = in.deferredEdgePx;
    if (deferredEdgePx > 0.0 && lineStyles[in.styleIndex].widthPoints > 0.0) {
        let ndc = in.position.xy / max(overviewFade.viewportSizePx, vec2f(1.0)) * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
        deferredEdgePx *= tilePointWidthPerspectiveScale(overviewFade, 1.0 / max(in.position.w, 1e-6), in.widthAxis, ndc);
    }
    return deferredEdgePx;
}

/// The fills and the ribbons. Nothing discards: a retained substitute is kept
/// out of covered slots by the tile-priority stencil test.
fn tileFragmentColor(in: VertexOut) -> vec4f {
    let draw = draws[in.drawIndex];
    if (kTileLineFields) {
        let edgePx = tileFragmentDeferredEdgePx(in);
        return tileLineFragmentColor(styles[in.styleIndex], styleZoomFades[in.styleIndex], lineStyles[in.styleIndex],
                                     in.lineDistance, in.lineParameterRaw, overviewFade, draw.dashUnitsPerPoint, edgePx);
    }
    return in.color;
}

/// The shadow over a ground fragment: the plane's mask at its pixel, or on
/// the relief the shadow map's windows at the raised point itself (the mask
/// is the plane's shadow).
fn tileShadowMultiplier(in: VertexOut) -> vec3f {
    if (kTileGroundRelief) {
        return tileReliefShadowMultiplier(in.worldPos);
    }
    return tileGroundShadowMultiplier(in.position);
}

fn ecmWaterRippleWave(p: vec2f) -> f32 {
    let p1 = p * 0.14;
    let p2 = vec2f(p.x * 0.8 - p.y * 0.6, p.x * 0.6 + p.y * 0.8) * 0.31;
    return sin(p1.x + cos(p1.y * 0.9) * 0.8) * 0.55 + cos(p2.y + sin(p2.x * 1.1) * 0.7) * 0.45;
}

fn ecmShadeWater3D(rgb: vec3f, worldPos: vec3f, eyePos: vec3f, fog: GroundFog, sunDir: vec3f) -> vec3f {
    let toEye = eyePos - worldPos;
    let distUnits = length(toEye);
    let V = toEye / max(distUnits, 1e-6);
    // Keep top-down 2D maps strictly true to their flat palette.
    let tilt = smoothstep(0.97, 0.72, V.z);
    if (tilt <= 0.001) {
        return rgb;
    }
    let metersPerUnit = max(fog.eyeAndMetersPerUnit.w, 1.0);
    let posMeters = worldPos.xy * metersPerUnit;
    let distMeters = distUnits * metersPerUnit;
    let rippleFade = 1.0 - smoothstep(900.0, 4800.0, distMeters);
    var N = vec3f(0.0, 0.0, 1.0);
    if (rippleFade > 0.005) {
        let eps = 0.65;
        let h0 = ecmWaterRippleWave(posMeters);
        let hx = ecmWaterRippleWave(posMeters + vec2f(eps, 0.0)) - h0;
        let hy = ecmWaterRippleWave(posMeters + vec2f(0.0, eps)) - h0;
        let slopeScale = 0.055 * rippleFade;
        N = normalize(vec3f(-hx * slopeScale, -hy * slopeScale, 1.0));
    }
    let lum = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
    let ndotv = clamp(dot(N, V), 0.0, 1.0);
    let fresnel = (0.04 + 0.34 * pow(1.0 - ndotv, 2.7)) * tilt;
    let hasFogSky = fog.parameters.w > 0.0;
    let horizonCol = select(mix(rgb, vec3f(0.86, 0.92, 0.98), 0.50), fog.colorAndDensity.rgb, hasFogSky);
    let zenithCol = select(mix(rgb, vec3f(0.70, 0.84, 0.96), 0.35), fog.skyColorAndGradient.rgb, hasFogSky);
    let skyRefl = mix(horizonCol, zenithCol, smoothstep(0.04, 0.55, V.z));
    let deepWater = rgb * mix(1.0, select(0.90, 0.98, lum > 0.42), tilt);
    var outRgb = mix(deepWater, skyRefl, fresnel * select(0.45, 0.48, lum > 0.42));
    let L = normalize(sunDir);
    let H = normalize(L + V);
    let spec = pow(clamp(dot(N, H), 0.0, 1.0), 38.0) * 0.16 * tilt * mix(0.35, 1.0, rippleFade);
    let sunTint = mix(vec3f(0.75, 0.84, 0.96), vec3f(1.0, 0.97, 0.91), smoothstep(0.15, 0.45, lum));
    outRgb += sunTint * spec * smoothstep(0.06, 0.40, lum);
    return clamp(outRgb, vec3f(0.0), vec3f(1.0));
}

@fragment
fn tileFragment(in: VertexOut) -> @location(0) vec4f {
    var color = tileFragmentColor(in);
    let isWater = !kTileLineFields && ecmIsWaterAlpha(color.a);
    if (!kTileLineFields) {
        color = ecmApplyWatercolorFill(color, in.tileUV);
    }
    var rgb = color.rgb;
    if (kTileGroundRelief && !kTileLineFields) {
        if (isWater) {
            let gentleSlope = groundReliefHillshade(rgb, in.reliefUV, in.worldPos);
            rgb = mix(rgb, gentleSlope, 0.06);
        } else {
            rgb = groundReliefHillshade(rgb, in.reliefUV, in.worldPos);
        }
        rgb = groundReliefOcclude(rgb, in.reliefUV);
    }
    if (isWater) {
        var sunDir = vec3f(-0.45, 0.55, 0.70);
        if (kTileGroundRelief && dot(relief.hillshadeLight.xyz, relief.hillshadeLight.xyz) > 0.01) {
            sunDir = relief.hillshadeLight.xyz;
        }
        rgb = ecmShadeWater3D(rgb, in.worldPos, camera.eye, groundFog, sunDir);
    }
    let shaded = rgb * tileShadowMultiplier(in);
    return vec4f(applyGroundFog(shaded, in.worldPos, groundFog), color.a);
}

/// The road ribbons: the geometry is the road, so there is no coverage. Which
/// road owns a pixel is the depth test's work, over the rank the vertex wrote.
@fragment
fn tileRoadFragment(in: VertexOut) -> @location(0) vec4f {
    let draw = draws[in.drawIndex];
    var color = in.color;
    if (kTileRoadBlended) {
        color.a *= draw.alphaScale;
        // The derivative before the discard: fwidth needs the whole quad.
        let parameterSpan = fwidth(in.lineParameterRaw);
        let lineStyle = lineStyles[in.styleIndex];
        if (lineStyle.dashLengthPoints > 0.0 && parameterSpan > 2e-5) {
            let unitScale = select(draw.dashUnitsPerPoint, 1.0, lineStyle.dashInTileUnits > 0.0);
            let dashUnits = lineStyle.dashLengthPoints * unitScale;
            let gapUnits = lineStyle.dashGapPoints * unitScale;
            if (dashUnits > 0.0 && gapUnits > 0.0 && tileDashEdgeDistance(in.lineParameterRaw * 0.5, dashUnits, dashUnits + gapUnits) < 0.0) {
                discard;
            }
        }
    } else {
        color.a = 1.0;
    }
    let shaded = color.rgb * tileShadowMultiplier(in);
    return vec4f(applyGroundFog(shaded, in.worldPos, groundFog), color.a);
}
