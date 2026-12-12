// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT
// requires: ../../shadows/shaders/shadow.wgsl ../../ground-fog/shaders/ground-fog.wgsl standing-frame.wgsl ../relief/shaders/ground-relief.wgsl

// The trees of the flat map, a port of the Swift engine's Trees.metal: the
// tree model (TreeModelContents) drawn once per tree of a tile. A tree is
// turned about its trunk, scaled so the model's height spans the tree's
// height in tile units and stood at its point, all in the tile's space,
// then taken into the world by the tile's matrix as the buildings are.
//
// Their shadows are a soft disc each on the ground under the crown: the
// crown's shadow as a sphere's would fall, its centre moved away from the
// sun by the crown's height and stretched along the sun's azimuth by the
// sun's lowness, multiplied into the ground after the roads with the
// darkening and the tint the shadow map gives every other shadow. No map
// lookup, no caster pass.

// The tile the instances of a draw stand in (a dynamic offset a tile):
// its matrix and what a unit of a tree's height is in the model's metres,
// times the tile's rise.
struct TreeTile {
    modelMatrix: mat4x4f,
    heightScale: f32,
    raised: f32,
    padding1: f32,
    padding2: f32,
}

@group(1) @binding(0) var<uniform> treeTile: TreeTile;

// The model's 20-byte vertex: the position in metres, the normal, and the
// shading (x how far up its part the point lies, y 1 on the trunk).
// The tree's 16-byte instance of the tile's arena: the point, the height in
// tile units, the turn in the low 16 bits and the tint in the next 8.
struct TreeVertexIn {
    @location(0) position: vec3f,
    @location(1) normal: vec4f,
    @location(2) shading: vec4f,
    @location(3) instancePosition: vec2f,
    @location(4) instanceHeight: f32,
    @location(5) instancePacked: u32,
}

struct TreeVertexOut {
    @builtin(position) position: vec4f,
    @location(0) worldPosition: vec3f,
    @location(1) worldNormal: vec3f,
    @location(2) color: vec3f,
}

fn treeTurned(point: vec2f, sinTurn: f32, cosTurn: f32) -> vec2f {
    return vec2f(point.x * cosTurn - point.y * sinTurn, point.x * sinTurn + point.y * cosTurn);
}

// Every vertex uses the root height. The shadow follows the terrain at its corners.
fn treeGround(point: vec2f) -> f32 {
    if (treeTile.raised == 0.0) { return 0.0; }
    return groundReliefLift(point);
}

// Reuse each tree's stable turn at both levels of detail.
fn crownShape(bits: u32) -> vec2f {
    let seed = f32(bits & 0xFFFFu) / 65535.0;
    let spire = smoothstep(0.66, 0.94, fract(seed * 17.3));
    let span = mix(1.12, 1.52, fract(seed * 7.15));
    return vec2f(mix(span, 0.85, spire), spire);
}

@vertex
fn treeVertex(in: TreeVertexIn) -> TreeVertexOut {
    let turn = f32(in.instancePacked & 0xFFFFu) / 65535.0 * 6.283185307;
    let tint = f32((in.instancePacked >> 16u) & 0xFFu) / 255.0;
    let sinTurn = sin(turn);
    let cosTurn = cos(turn);
    let scale = in.instanceHeight * treeTile.heightScale;
    let shape = crownShape(in.instancePacked);
    let top = smoothstep(0.0, 0.78, in.shading.x);
    let trunkPart = in.shading.y > 0.5;
    let taper = mix(1.0, 1.24 - 0.76 * top, shape.y);
    let span = select(shape.x * taper, 1.0, trunkPart);
    let stretch = vec3f(span, span * (0.91 + tint * 0.16), 1.0 + 0.19 * shape.y);
    // Offset the crown within its footprint. The trunk stays planted at the instance origin.
    let drift = select(0.072 * top * (tint - 0.5), 0.0, trunkPart);
    let local = (in.position * stretch + vec3f(drift, -0.42 * drift, 0.0)) * scale;
    let placed = vec3f(treeTurned(local.xy, sinTurn, cosTurn) + in.instancePosition, local.z);
    var worldPosition = treeTile.modelMatrix * vec4f(placed, 1.0);
    worldPosition.z += treeGround(in.instancePosition);
    let n = in.normal.xyz / stretch;
    let turnedNormal = vec3f(treeTurned(n.xy, sinTurn, cosTurn), n.z);
    let m = treeTile.modelMatrix;
    let normalMatrix = mat3x3f(m[0].xyz, m[1].xyz, m[2].xyz);

    var out: TreeVertexOut;
    out.position = camera.matrix * worldPosition;
    out.worldPosition = worldPosition.xyz;
    out.worldNormal = normalize(normalMatrix * turnedNormal);
    // The palette's colours by the point's part and depth in the crown, the
    // tint a shade darker to a shade lighter, so a wood is not one green.
    let light = saturate(0.06 + top * 0.9 + (tint - 0.5) * 0.47 - shape.y * 0.17);
    let crown = mix(treeFrame.crownShadeColor.rgb, treeFrame.crownColor.rgb, light);
    let trunk = treeFrame.trunkColor.rgb * (0.85 + 0.2 * in.shading.x);
    let sunlit = saturate(dot(out.worldNormal, treeFrame.lightDirection.xyz));
    let blades = crown * mix(vec3f(0.94, 0.98, 1.01), vec3f(1.05, 1.02, 0.94), sunlit * top);
    let color = select(blades, trunk, trunkPart);
    out.color = color * (0.89 + 0.21 * tint);
    return out;
}

// A soft directional light over the palette's colours: the sun side a
// little brighter, so the crown reads as a volume and its underside keeps
// its green. No shadow map: the trees are not in it.
@fragment
fn treeFragment(in: TreeVertexOut) -> @location(0) vec4f {
    let normal = normalize(in.worldNormal);
    let diffuse = max(dot(normal, treeFrame.lightDirection.xyz), 0.0);
    let shade = 0.69 + 0.34 * diffuse + 0.07 * saturate(normal.z);
    return vec4f(applyGroundFog(in.color * shade, in.worldPosition, buildingFog), 1.0);
}

struct TreeShadowVertexOut {
    @builtin(position) position: vec4f,
    @location(0) worldPosition: vec3f,
    // The disc's own coordinates, the rim at length one.
    @location(1) disc: vec2f,
}

// The shadow disc: one quad per instance, two triangles from the vertex
// index, in the tile's space on the ground. Across the sun's azimuth it is
// the crown's radius, along it the radius over the sun's height, its centre
// where the crown's centre falls.
@vertex
fn treeShadowVertex(@builtin(vertex_index) vertexIndex: u32,
                    @location(3) instancePosition: vec2f,
                    @location(4) instanceHeight: f32,
                    @location(5) instancePacked: u32) -> TreeShadowVertexOut {
    let corners = array<vec2f, 6>(vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, 1.0));
    let unitsPerMetre = instanceHeight * treeTile.heightScale;
    let shape = crownShape(instancePacked);
    let radius = treeFrame.crown.x * unitsPerMetre * shape.x;
    let centreHeight = treeFrame.crown.y * unitsPerMetre * (1.0 + 0.19 * shape.y);
    let light = treeFrame.lightDirection.xyz;
    // The sun never below a fifth of the sky, so the ellipse stays in bounds.
    let lightZ = max(light.z, 0.2);
    let horizontalLength = length(light.xy);
    let along = select(vec2f(1.0, 0.0), light.xy / horizontalLength, horizontalLength > 1.0e-4);
    let across = vec2f(-along.y, along.x);
    let disc = corners[vertexIndex % 6u];
    let centre = instancePosition - along * (horizontalLength / lightZ) * centreHeight;
    let point = centre + along * (disc.x * radius / lightZ) + across * (disc.y * radius);
    var worldPosition = treeTile.modelMatrix * vec4f(point, 0.0, 1.0);
    worldPosition.z += treeGround(point);
    var out: TreeShadowVertexOut;
    out.position = camera.matrix * worldPosition;
    out.worldPosition = worldPosition.xyz;
    out.disc = disc;
    return out;
}

// The ground's darkening under the disc: full inside, feathered to nothing
// at the rim, faded with the distance as the shadow map's shadows are, and
// gone into the fog as the ground is. The colour is the multiplier the
// ground takes (the pipeline multiplies it in), the shadow map's own for a
// cast shadow of that coverage.
@fragment
fn treeShadowFragment(in: TreeShadowVertexOut) -> @location(0) vec4f {
    var coverage = 1.0 - smoothstep(0.26, 1.0, length(in.disc));
    coverage *= shadowCascadeBlend(shadow, in.worldPosition.xy).y;
    coverage *= 1.0 - groundFogAmount(in.worldPosition, groundFog);
    let multiplier = shadowColorMultiplier(shadow, 1.0 - coverage * shadow.eyeAndStrength.w);
    return vec4f(multiplier, 1.0);
}
