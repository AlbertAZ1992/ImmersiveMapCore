// SPDX-License-Identifier: MIT

//! A conservative architectural suggestion for intact small footprints.
//! The ridge stays at the original roof height, even in the shadow pass.

use super::{MeshBuilder, ParsedExtrudedMesh, build, cut_square, ring_area};
use crate::buildings::candidate::BuildingExtrusionCandidate;
use crate::coordinate_space::TILE_EXTENT;
use crate::geom::{V2, V3};
use crate::parse_polygon::ClipSquare;
use crate::tile::Tile;
use map_style::style::default::ProtomapsBasemapDefaultMapStyle as Style;

enum Roof {
    Automatic,
    Gabled,
    Hipped,
    Gambrel,
    Mansard,
    Pyramidal,
}

impl Roof {
    fn from_key(key: u8) -> Option<Self> {
        match Style::roof_key(key) {
            Style::HOUSE => Some(Self::Automatic),
            Style::GABLED => Some(Self::Gabled),
            Style::HIPPED => Some(Self::Hipped),
            Style::GAMBREL => Some(Self::Gambrel),
            Style::MANSARD => Some(Self::Mansard),
            Style::PYRAMIDAL => Some(Self::Pyramidal),
            _ => None,
        }
    }

    fn fits(&self, length: f32, width: f32, height: f32) -> bool {
        // Only a recorded shape justifies a roof above a small house.
        let (max_width, max_length, max_height): (f32, f32, f32) = match self {
            Self::Automatic => (14.0, 25.0, 12.0),
            Self::Gabled | Self::Hipped | Self::Mansard | Self::Gambrel | Self::Pyramidal => {
                (22.0, 48.0, 24.0)
            }
        };
        (4.0..=max_width).contains(&width)
            && (3.5..=max_height).contains(&height)
            && length <= max_length.min(3.8 * width)
    }

    fn ridge(&self, a: V2, b: V2, ratio: f32) -> [V2; 2] {
        let setback = match self {
            Self::Pyramidal => return [(a + b) * 0.5; 2],
            Self::Gabled | Self::Gambrel => 0.0,
            Self::Hipped | Self::Mansard => 0.32,
            Self::Automatic if ratio >= 1.85 => 0.0,
            Self::Automatic => 0.32,
        };
        let inset = (b - a) * (setback / ratio);
        [a + inset, b - inset]
    }

    fn bent(&self) -> bool {
        match self {
            Self::Gambrel | Self::Mansard => true,
            Self::Automatic | Self::Gabled | Self::Hipped | Self::Pyramidal => false,
        }
    }
}

pub(in crate::buildings) struct HouseScale {
    metres_per_unit: f32,
    vertical: f32,
}

impl HouseScale {
    pub(in crate::buildings) fn new(tile: Tile) -> Self {
        let width = 2.0_f64.powi(tile.z);
        let y = (f64::from(tile.y) + 0.5) / width;
        let mercator = std::f64::consts::PI * (1.0 - 2.0 * y);
        let metres = 40_075_016.686 / (width * mercator.cosh());
        Self {
            metres_per_unit: metres as f32 / TILE_EXTENT,
            vertical: 8.0 * 2.0_f32.powi(tile.z - 16),
        }
    }

    pub(in crate::buildings) fn mesh(
        &self,
        c: &BuildingExtrusionCandidate,
    ) -> Option<ParsedExtrudedMesh> {
        if let Some(roof) = Roof::from_key(c.style_key)
            && !c.is_part
            && c.base_height == 0.0
            && c.clipped_interiors.is_empty()
            && let Some(mesh) = self.house(
                &c.clipped_exterior,
                c.top_height,
                cut_square(TILE_EXTENT, c.quarter),
                roof,
            )
        {
            return Some(mesh);
        }
        build(
            &c.clipped_exterior,
            &c.clipped_interiors,
            &c.roof,
            c.base_height,
            c.top_height,
            c.edge_radius,
            TILE_EXTENT,
            c.quarter,
        )
    }

    fn house(
        &self,
        ring: &[V2],
        top: f32,
        cut: ClipSquare,
        roof: Roof,
    ) -> Option<ParsedExtrudedMesh> {
        if !(3.5..=24.0).contains(&(top / self.vertical)) {
            return None;
        }
        let mut p = rectangle(ring, cut)?;
        if (p[1] - p[0]).length_squared() < (p[2] - p[1]).length_squared() {
            p.rotate_left(1);
        }
        let length = (p[1] - p[0]).length() * self.metres_per_unit;
        let width = (p[2] - p[1]).length() * self.metres_per_unit;
        if !roof.fits(length, width, top / self.vertical) {
            return None;
        }
        let a = (p[0] + p[3]) * 0.5;
        let b = (p[1] + p[2]) * 0.5;
        let ridge = roof.ridge(a, b, length / width);
        let rise = if roof.bent() {
            (0.29 * width * self.vertical).min(0.32 * top)
        } else {
            (0.19 * width * self.vertical).min(0.23 * top)
        };
        Some(pitched(p, ridge, top - rise, top, roof.bent()))
    }
}

fn rectangle(ring: &[V2], cut: ClipSquare) -> Option<[V2; 4]> {
    let open = match ring {
        [a, b, c, d] => [*a, *b, *c, *d],
        [a, b, c, d, e] if a == e => [*a, *b, *c, *d],
        _ => return None,
    };
    let mut p = open;
    if ring_area(&p) > 0.0 {
        p.reverse();
    }
    // A cut through the building must not produce two different roof pitches.
    for i in 0..4 {
        let point = p[i];
        if point.x <= cut.minimum.x
            || point.x >= cut.maximum.x
            || point.y <= cut.minimum.y
            || point.y >= cut.maximum.y
        {
            return None;
        }
        let u = p[(i + 1) % 4] - point;
        let v = p[(i + 3) % 4] - point;
        if u.cross(v) >= 0.0 || u.dot(v).abs() > 0.18 * u.length() * v.length() {
            return None;
        }
    }
    Some(p)
}

fn connect(mesh: &mut MeshBuilder, lower: [V3; 4], upper: [V3; 4]) {
    for i in 0..4 {
        let j = (i + 1) % 4;
        let (a, b, c) = (lower[i], lower[j], upper[j]);
        let slope = (c - a).cross(b - a).normalized();
        if upper[i] == upper[j] {
            mesh.triangle_at([a, b, c], [slope; 3], slope);
        } else {
            mesh.quad([a, b, c, upper[i]], [slope; 4], slope);
        }
    }
}

fn pitched(p: [V2; 4], ridge: [V2; 2], eave: f32, top: f32, bent: bool) -> ParsedExtrudedMesh {
    let mut mesh = MeshBuilder::default();
    let at = |p: V2, z| V3::new(p.x, p.y, z);
    let ends = [ridge[0], ridge[1], ridge[1], ridge[0]];
    let mut edge = p.map(|point| at(point, eave));
    connect(&mut mesh, p.map(|point| at(point, 0.0)), edge);
    if bent {
        // Both slopes share a crease. The end walls stay plumb on a gambrel.
        let crease =
            std::array::from_fn(|i| at(p[i] + (ends[i] - p[i]) * 0.28, eave + (top - eave) * 0.64));
        connect(&mut mesh, edge, crease);
        edge = crease;
    }
    connect(&mut mesh, edge, ends.map(|point| at(point, top)));
    ParsedExtrudedMesh {
        vertices: mesh.vertices,
        indices: mesh.indices,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{HouseScale, Roof, V2, cut_square};

    const SCALE: HouseScale = HouseScale {
        metres_per_unit: 0.5,
        vertical: 2.0,
    };

    fn footprint(dx: f32, dy: f32) -> [V2; 4] {
        [
            V2::new(200.0, 200.0),
            V2::new(200.0 + dx, 200.0),
            V2::new(200.0 + dx, 200.0 + dy),
            V2::new(200.0, 200.0 + dy),
        ]
    }

    #[test]
    fn ridge_preserves_envelope_and_winding() {
        let mut ring = footprint(16.0, 24.0).to_vec();
        for _ in 0..2 {
            let mesh = SCALE
                .house(&ring, 10.0, cut_square(400.0, None), Roof::Automatic)
                .unwrap();
            assert_eq!(mesh.indices.len(), 42);
            let mut peak = 0.0_f32;
            for v in &mesh.vertices {
                assert!((200.0..=216.0).contains(&v.position.x));
                assert!((200.0..=224.0).contains(&v.position.y));
                assert!(v.position.z >= 0.0 && v.normal.z >= 0.0);
                peak = peak.max(v.position.z);
            }
            assert_eq!(peak, 10.0);
            for t in mesh.indices.chunks_exact(3) {
                let a = mesh.vertices[t[0] as usize];
                let b = mesh.vertices[t[1] as usize];
                let c = mesh.vertices[t[2] as usize];
                let normal = (c.position - a.position).cross(b.position - a.position);
                assert!(normal.dot(a.normal) > 0.0);
            }
            ring.reverse();
            ring.push(ring[0]);
        }
    }

    #[test]
    fn recorded_shapes_take_precedence_over_aspect_ratio() {
        let planes = |length, roof| {
            let p = footprint(16.0, length);
            let mesh = SCALE
                .house(&p, 10.0, cut_square(400.0, None), roof)
                .unwrap();
            mesh.vertices.iter().filter(|v| v.normal.z > 0.01).count()
        };
        assert_eq!(planes(24.0, Roof::Automatic), 14);
        assert_eq!(planes(24.0, Roof::Gabled), 8);
        assert_eq!(planes(38.0, Roof::Automatic), 8);
        assert_eq!(planes(38.0, Roof::Hipped), 14);
    }

    #[test]
    fn mapped_roofs_keep_closed_slopes_and_the_original_silhouette_limits() {
        for (roof, triangles, levels) in [
            (Roof::Pyramidal, 12, 3),
            (Roof::Gambrel, 22, 4),
            (Roof::Mansard, 22, 4),
        ] {
            let ring = footprint(26.0, 60.0);
            let mesh = SCALE
                .house(&ring, 32.0, cut_square(400.0, None), roof)
                .unwrap();
            assert_eq!(mesh.indices.len(), triangles * 3);
            let mut heights = Vec::new();
            let mut edges = std::collections::HashMap::new();
            for tri in mesh.indices.as_chunks::<3>().0 {
                let vertices = tri.map(|idx| mesh.vertices[idx as usize]);
                let points = vertices.map(|v| v.position);
                let [a, b, c] = points;
                assert!((c - a).cross(b - a).dot(vertices[0].normal) > 0.0);
                for (i, p) in points.into_iter().enumerate() {
                    assert!((200.0..=226.0).contains(&p.x));
                    assert!((200.0..=260.0).contains(&p.y));
                    assert!((0.0..=32.0).contains(&p.z));
                    heights.push(p.z.to_bits());
                    let mut edge = [p, points[(i + 1) % 3]]
                        .map(|v| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]);
                    edge.sort();
                    *edges.entry(edge).or_insert(0) += 1;
                }
            }
            heights.sort();
            heights.dedup();
            assert_eq!(heights.len(), levels);
            assert_eq!(heights.last(), Some(&32.0f32.to_bits()));
            for ([a, b], uses) in edges {
                // Only the four ground edges may be open.
                let ground = a[2] == 0 && b[2] == 0;
                assert_eq!(uses, if ground { 1 } else { 2 });
            }
        }
    }

    #[test]
    fn only_explicit_roofs_extend_to_larger_homes() {
        let cut = cut_square(400.0, None);
        let ring = footprint(30.0, 70.0);
        assert!(SCALE.house(&ring, 30.0, cut, Roof::Automatic).is_none());
        assert!(SCALE.house(&ring, 30.0, cut, Roof::Hipped).is_some());
        assert!(SCALE.house(&ring, 50.0, cut, Roof::Mansard).is_none());
        assert!(
            SCALE
                .house(&ring, 30.0, cut_square(270.0, None), Roof::Gambrel)
                .is_none()
        );
    }

    #[test]
    fn skips_tall_narrow_skewed_large_or_clipped_volumes() {
        let cut = cut_square(400.0, None);
        let mut p = footprint(16.0, 24.0);
        assert!(SCALE.house(&p, 26.0, cut, Roof::Automatic).is_none());
        assert!(
            SCALE
                .house(&p, 10.0, cut_square(400.0, Some(3)), Roof::Automatic)
                .is_none()
        );
        assert!(
            SCALE
                .house(&footprint(6.0, 24.0), 10.0, cut, Roof::Automatic)
                .is_none()
        );
        assert!(
            SCALE
                .house(&footprint(20.0, 54.0), 10.0, cut, Roof::Automatic)
                .is_none()
        );
        p[1].x += 12.0;
        assert!(SCALE.house(&p, 10.0, cut, Roof::Automatic).is_none());
    }
}
