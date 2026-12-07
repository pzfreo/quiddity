//! Whether support faces cover a patch (`quiddity._support_patches.covered_patch`), and the
//! straight-edged planar shapes the section proofs build to ask it and to probe volumes with:
//! a polygon face (`Face(Wire.make_polygon(...))`) and a closed polyhedron (`Solid(Shell(...))`,
//! a ruled loft or an extrusion of a polygon).
//!
//! The question is answered in the patch's parameter space by
//! [`kernel::cover`](crate::kernel::cover) rather than by cutting the patch by each support in
//! turn, checked against every such question over the corpus (`crates/haecceity/tests/
//! patches.rs`); it reads only the supports on the patch's own surface.

use crate::kernel::brep::{Edge, Face, Loop, Part, Solid};
use crate::kernel::cover::{FaceRef, covered};
use crate::kernel::geom::{self, Curve, Frame, Surface, V3};

internal_entry! {
/// `covered_patch`: whether the supports leave at most 1e-9 of the patch's area uncovered.
pub fn covered_patch(patch: FaceRef<'_>, supports: &[FaceRef<'_>]) -> bool {
    covered(patch, supports)
}
}

/// The unit normal of a planar loop by Newell's method, its walk counter-clockwise about it.
fn loop_normal(points: &[V3], corners: &[usize]) -> Option<V3> {
    let mut n = [0.0; 3];
    for (i, &a) in corners.iter().enumerate() {
        let (p, q) = (points[a], points[corners[(i + 1) % corners.len()]]);
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    geom::unit(n)
}

internal_entry! {
/// A part of planar faces bounded by straight edges: *faces* lists each face's corners as
/// indices into *points*, walked counter-clockwise seen from the side the face's normal points
/// to. With `closed`, the faces are one solid's shell and must point outward; otherwise they
/// are loose faces. `None` for a face with fewer than three corners or no area, or a repeated
/// corner.
pub fn polygon_part(points: &[V3], faces: &[Vec<usize>], closed: bool) -> Option<Part> {
    let mut edges: Vec<Edge> = Vec::new();
    let mut keys: Vec<(usize, usize)> = Vec::new();
    let mut built = Vec::new();
    for corners in faces {
        if corners.len() < 3 {
            return None;
        }
        let z = loop_normal(points, corners)?;
        let origin = points[corners[0]];
        let x = geom::unit(geom::sub(points[corners[1]], origin))?;
        let x = geom::unit(geom::sub(x, geom::scale(z, geom::dot(x, z))))?;
        let mut uses = Vec::new();
        for (i, &a) in corners.iter().enumerate() {
            let b = corners[(i + 1) % corners.len()];
            if a == b {
                return None;
            }
            let key = (a.min(b), a.max(b));
            let index = keys.iter().position(|&k| k == key).unwrap_or_else(|| {
                let (start, end) = (points[key.0], points[key.1]);
                keys.push(key);
                edges.push(Edge::new(Curve::Line {
                        origin: start,
                        dir: geom::sub(end, start),
                    }, start, end, key, true, vec![start, end]));
                edges.len() - 1
            });
            uses.push((index, a < b));
        }
        built.push({ let mut built = Face::new(Surface::Plane {
                frame: Frame::new(origin, x, geom::cross(z, x), z),
            }, vec![Loop::new(uses)]);
built.reversed = false;
built.solid = closed.then_some(0);
built });
    }
    let solids = if closed {
        vec![Solid::new((0..built.len()).collect())]
    } else {
        Vec::new()
    };
    Some(Part::new(built, edges, solids))
}
}

internal_entry! {
/// One polygon face through *corners* in order (`Face(Wire.make_polygon(corners))`), its normal
/// by the walk.
pub fn polygon_face(corners: &[V3]) -> Option<Part> {
    polygon_part(corners, &[(0..corners.len()).collect()], false)
}
}

internal_entry! {
/// The closed solid between two copies of one polygon, *low* and *high* corner for corner, each
/// side a planar quad (a ruled loft of two polygons whose corners are joined by parallel lines,
/// `Solid.make_loft(..., ruled=True)`, or an extrusion). `None` unless the result is a valid
/// solid.
pub fn ruled_prism(low: &[V3], high: &[V3]) -> Option<Part> {
    let n = low.len();
    if n < 3 || high.len() != n {
        return None;
    }
    let mut points = low.to_vec();
    points.extend_from_slice(high);
    // Low corners walked so that the normal points away from the high end.
    let axis = geom::sub(high[0], low[0]);
    let low_ring: Vec<usize> = (0..n).collect();
    let forward = geom::dot(loop_normal(&points, &low_ring)?, axis) < 0.0;
    let ring: Vec<usize> = if forward {
        low_ring
    } else {
        (0..n).rev().collect()
    };
    let mut faces = vec![ring.clone(), ring.iter().rev().map(|&i| i + n).collect()];
    for (k, &a) in ring.iter().enumerate() {
        let b = ring[(k + 1) % n];
        faces.push(vec![b, a, a + n, b + n]);
    }
    let part = polygon_part(&points, &faces, true)?;
    part.solid_is_valid(0).then_some(part)
}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A support short of the patch by far less than the chordal error on one side still covers
    /// it, whichever of the patch's directions that side runs along (#505: the band across the
    /// coverage lines counted, the one along them did not).
    #[test]
    fn a_sliver_short_of_a_side_covers_whichever_way_the_patch_runs() {
        let rect = |x: f64, y: f64| [[0.0, 0.0, 0.0], [x, 0.0, 0.0], [x, y, 0.0], [0.0, y, 0.0]];
        let flip = |c: [V3; 4]| c.map(|p| [p[1], p[0], p[2]]);
        let short = 6.3e-8;
        for turned in [false, true] {
            let (patch, support) = (rect(12.7, 31.75), rect(12.7 - short, 31.75));
            let (patch, support) = if turned {
                (flip(patch), flip(support))
            } else {
                (patch, support)
            };
            // Reverse the turned corners so both patches face +z.
            let order = |c: [V3; 4]| if turned { [c[0], c[3], c[2], c[1]] } else { c };
            let patch = polygon_face(&order(patch)).unwrap();
            let support = polygon_face(&order(support)).unwrap();
            assert!(
                covered_patch((&patch, 0), &[(&support, 0)]),
                "turned {turned}"
            );
        }
    }
}
