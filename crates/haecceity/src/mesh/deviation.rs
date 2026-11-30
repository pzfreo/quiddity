//! How far a face's mesh strays from the exact face: from its surface inside, and from its
//! trimming curves along its boundary (specify-core's `max_deviation_mm` check, moved here so
//! the geometry is measured where it is modelled).

use std::collections::BTreeMap;

use super::{FaceMesh, MeshRefusal};
use crate::brep::Part;
use crate::geom::{self, Curve, V3};
use crate::sampling;

/// The measured deviation of a face's mesh, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct MeshDeviation {
    /// The largest distance from the surface of points sampled on each triangle (its corners,
    /// side midpoints, centroid, three inner points and its circumcentre clamped into it).
    pub surface: f64,
    /// The largest distance of the mesh's boundary sides (ends and midpoint) from the face's
    /// trimming curves, and of each trimming curve's samples from the boundary where no side
    /// was matched to that curve. Sides along an interior periodic cut, covered in the opposite
    /// direction on its other side, are not boundary. Zero for a face with no trimming curve.
    pub boundary: f64,
}

impl MeshDeviation {
    /// The larger of the two: the mesh's deviation from the face.
    pub fn max(&self) -> f64 {
        self.surface.max(self.boundary)
    }
}

struct Trim {
    edge: usize,
    interval: (f64, f64),
}

struct Segment {
    points: [V3; 2],
    uv: [(f64, f64); 2],
    deviation: f64,
    owner: usize,
    physical: bool,
    cut: bool,
}

impl Part {
    /// How far `mesh`, a mesh of `face` (from [`Part::triangulate`],
    /// [`Part::triangulate_for_deviation`] or [`Part::mesh`], its points possibly moved, e.g.
    /// rounded for output), strays from the exact face: interior samples of each triangle to
    /// the surface (projected with the triangle's parameters as the hint), and boundary sides
    /// to the face's trimming curves, matched by [`FaceMesh::boundary`] where it labels them.
    /// Refused when the face or one of its trimming curves did not resolve, when the mesh has
    /// no triangles, when a projection fails, or when a trimming curve has no boundary near it.
    /// An unlabelled side is judged physical or a periodic cut from the points given, so pass
    /// labels (as [`Part::triangulate_for_deviation`] gives them) when the points were moved.
    pub fn mesh_deviation(
        &self,
        face: usize,
        mesh: &FaceMesh,
    ) -> Result<MeshDeviation, MeshRefusal> {
        let refuse = |reason: String| MeshRefusal { reason };
        let f = self
            .faces
            .get(face)
            .ok_or_else(|| refuse(format!("no face {face} in the part")))?;
        if self.unresolved_faces().contains(&face) {
            return Err(refuse("its surface did not resolve".into()));
        }
        if mesh.triangles.is_empty() {
            return Err(refuse("no triangles".into()));
        }
        let surface = surface_deviation(&f.surface, mesh).map_err(refuse)?;
        let boundary = self.boundary_deviation(face, mesh).map_err(refuse)?;
        Ok(MeshDeviation { surface, boundary })
    }

    fn boundary_deviation(&self, face: usize, mesh: &FaceMesh) -> Result<f64, String> {
        let mut uses = BTreeMap::new();
        for &(edge, _) in self.faces[face].loops.iter().flat_map(|lp| &lp.edges) {
            *uses.entry(edge).or_insert(0_usize) += 1;
        }
        let mut curves = Vec::new();
        for (edge, count) in uses {
            // A seam (used twice) is no boundary.
            if count > 1 {
                continue;
            }
            if self.unresolved_edges().contains(&edge) {
                return Err(format!("boundary edge {edge}: its curve did not resolve"));
            }
            let e = &self.edges[edge];
            let length: f64 = e.samples.windows(2).map(|w| geom::dist(w[0], w[1])).sum();
            if length <= 1e-8 {
                continue;
            }
            let (a, b) = sampling::edge_interval(
                &e.curve,
                e.start,
                e.end,
                e.same_sense,
                e.vertices.0 == e.vertices.1,
            );
            curves.push(Trim {
                edge,
                interval: (a.min(b), a.max(b)),
            });
        }
        if curves.is_empty() {
            return Ok(0.0);
        }
        let tolerance = 1e-7 * self.bounds().diagonal() + 1e-8;
        let labels = (mesh.boundary.len() == mesh.points.len()).then_some(&mesh.boundary);
        let mut incidence = BTreeMap::new();
        for &[a, b, c] in &mesh.triangles {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                incidence
                    .entry((i.min(j), i.max(j)))
                    .or_insert((0_usize, (i, j)))
                    .0 += 1;
            }
        }
        let fits = |vertex: usize, trim: &Trim| match labels.and_then(|l| l[vertex]) {
            Some(super::BoundaryPoint::Edge { edge, .. }) => edge == trim.edge,
            Some(super::BoundaryPoint::Vertex(v)) => {
                let e = &self.edges[trim.edge];
                e.vertices.0 == v
                    || e.vertices.1 == v
                    || geom::dist(mesh.points[vertex], e.start)
                        .min(geom::dist(mesh.points[vertex], e.end))
                        <= tolerance
            }
            None => false,
        };
        let mut segments = Vec::new();
        for (_, (count, (a, b))) in incidence {
            if count != 1 {
                continue;
            }
            let (pa, pb) = (mesh.points[a], mesh.points[b]);
            if pa == pb {
                continue;
            }
            let samples = [pa, geom::scale(geom::add(pa, pb), 0.5), pb];
            let owners: Vec<_> = curves
                .iter()
                .enumerate()
                .filter_map(|(i, t)| (fits(a, t) && fits(b, t)).then_some(i))
                .collect();
            let (mut best, mut owner, mut physical) = (f64::INFINITY, 0, !owners.is_empty());
            for (i, trim) in curves.iter().enumerate() {
                if !owners.is_empty() && !owners.contains(&i) {
                    continue;
                }
                let curve = &self.edges[trim.edge].curve;
                let distances =
                    samples.map(|p| geom::dist(p, trim_projection(curve, trim.interval, p)));
                if distances.iter().any(|d| !d.is_finite()) {
                    return Err("boundary projection returned a non-finite distance".into());
                }
                physical |= distances[0] <= tolerance && distances[2] <= tolerance;
                let off = distances.into_iter().fold(0.0_f64, f64::max);
                if off < best {
                    best = off;
                    owner = i;
                }
            }
            segments.push(Segment {
                points: [pa, pb],
                uv: [mesh.uv[a], mesh.uv[b]],
                deviation: best,
                owner,
                physical,
                cut: false,
            });
        }
        // An interior periodic cut can be divided differently on its two sides: a side is a cut
        // when sides along the parameter line a period away cover it in the opposite direction.
        // Sides on a trimming curve never are.
        let periods = self
            .face_periods(face)
            .map_or([None, None], |(u, v)| [u, v]);
        for (axis, period) in periods.into_iter().enumerate() {
            let Some(period) = period else { continue };
            let component = |uv: (f64, f64), axis| if axis == 0 { uv.0 } else { uv.1 };
            let eps = 1e-6 * period;
            for i in 0..segments.len() {
                let (physical, uv) = (segments[i].physical, segments[i].uv);
                let fixed = uv.map(|p| component(p, axis));
                if physical || (fixed[1] - fixed[0]).abs() > eps {
                    continue;
                }
                let ends = uv.map(|p| component(p, 1 - axis));
                let (lo, hi) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
                if hi <= lo {
                    continue;
                }
                let mut intervals: Vec<_> = segments
                    .iter()
                    .filter_map(|s| {
                        let side = s.uv.map(|p| component(p, axis));
                        let other = s.uv.map(|p| component(p, 1 - axis));
                        (!s.physical
                            && (side[1] - side[0]).abs() <= eps
                            && ((side[0] - fixed[0]).abs() - period).abs() <= eps
                            && (other[1] - other[0]) * (ends[1] - ends[0]) < 0.0)
                            .then_some((other[0].min(other[1]), other[0].max(other[1])))
                    })
                    .collect();
                intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut covered = lo;
                for (a, b) in intervals {
                    if a <= covered + 1e-8 * (1.0 + hi.abs()) {
                        covered = covered.max(b);
                    }
                }
                if covered >= hi {
                    segments[i].cut = true;
                }
            }
        }
        let mut covered = vec![false; curves.len()];
        let mut worst = 0.0_f64;
        for segment in segments.iter().filter(|s| !s.cut) {
            worst = worst.max(segment.deviation);
            covered[segment.owner] = true;
        }
        // A trimming curve no side was matched to: its own samples to the emitted boundary.
        for (trim, _) in curves.iter().zip(&covered).filter(|(_, c)| !**c) {
            let e = &self.edges[trim.edge];
            for &sample in &e.samples {
                let p = trim_projection(&e.curve, trim.interval, sample);
                let distance = segments
                    .iter()
                    .filter(|s| !s.cut)
                    .map(|s| segment_distance(p, s.points[0], s.points[1]))
                    .fold(f64::INFINITY, f64::min);
                if !distance.is_finite() {
                    return Err(format!(
                        "boundary edge {} has no emitted boundary coverage",
                        trim.edge
                    ));
                }
                worst = worst.max(distance);
            }
        }
        Ok(worst)
    }
}

/// The largest distance from the surface of samples across each triangle.
fn surface_deviation(surface: &geom::Surface, mesh: &FaceMesh) -> Result<f64, String> {
    let mut worst = 0.0_f64;
    for triangle in &mesh.triangles {
        let corners = triangle.map(|i| mesh.points[i]);
        let uv = triangle.map(|i| mesh.uv[i]);
        for weights in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.5, 0.5, 0.0],
            [0.0, 0.5, 0.5],
            [0.5, 0.0, 0.5],
            [1.0 / 3.0; 3],
            [2.0 / 3.0, 1.0 / 6.0, 1.0 / 6.0],
            [1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0],
            [1.0 / 6.0, 1.0 / 6.0, 2.0 / 3.0],
        ]
        .into_iter()
        .chain(projected_circumcentre(corners))
        {
            let (mut sample, mut hint) = ([0.0; 3], (0.0, 0.0));
            for i in 0..3 {
                sample = geom::add(sample, geom::scale(corners[i], weights[i]));
                hint.0 += uv[i].0 * weights[i];
                hint.1 += uv[i].1 * weights[i];
            }
            let (u, v) = surface
                .parameters(sample, Some(hint))
                .ok_or("surface projection unavailable")?;
            // Both are surface points, so the nearer still bounds the distance from above; a
            // freeform projection can stop on a parameter edge far from the hint.
            let distance = geom::dist(sample, surface.value(u, v))
                .min(geom::dist(sample, surface.value(hint.0, hint.1)));
            if !distance.is_finite() {
                return Err("surface projection returned a non-finite distance".into());
            }
            worst = worst.max(distance);
        }
    }
    Ok(worst)
}

/// The point of `curve` within `interval` nearest `p`, the parameter moved by whole periods
/// towards the interval on a closed curve.
fn trim_projection(curve: &Curve, interval: (f64, f64), p: V3) -> V3 {
    let mut t = curve.parameter(p);
    if let Some(period) = curve.period() {
        t += period * (((interval.0 + interval.1) * 0.5 - t) / period).round();
    }
    curve.value(t.clamp(interval.0, interval.1))
}

fn segment_distance(p: V3, a: V3, b: V3) -> f64 {
    let ab = geom::sub(b, a);
    let n = geom::dot(ab, ab);
    let t = if n > 0.0 {
        (geom::dot(geom::sub(p, a), ab) / n).clamp(0.0, 1.0)
    } else {
        0.0
    };
    geom::dist(p, geom::add(a, geom::scale(ab, t)))
}

/// The barycentric weights of the triangle's circumcentre, or of the nearest point of the
/// triangle to it when it lies outside (an obtuse triangle); `None` for a degenerate triangle.
fn projected_circumcentre(p: [V3; 3]) -> Option<[f64; 3]> {
    let (ab, ac) = (geom::sub(p[1], p[0]), geom::sub(p[2], p[0]));
    let (aa, cc, bc) = (geom::dot(ab, ab), geom::dot(ac, ac), geom::dot(ab, ac));
    let denominator = 2.0 * (aa * cc - bc * bc);
    if denominator <= 1e-24 * aa * cc || !denominator.is_finite() {
        return None;
    }
    let (v, w) = (cc * (aa - bc) / denominator, aa * (cc - bc) / denominator);
    let weights = [1.0 - v - w, v, w];
    if weights.iter().all(|&x| x >= 0.0) {
        return Some(weights);
    }
    let centre = geom::add(p[0], geom::add(geom::scale(ab, v), geom::scale(ac, w)));
    let (mut best, mut result) = (f64::INFINITY, [1.0, 0.0, 0.0]);
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        let e = geom::sub(p[j], p[i]);
        let n = geom::dot(e, e);
        let t = if n > 0.0 {
            (geom::dot(geom::sub(centre, p[i]), e) / n).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = geom::dist(centre, geom::add(p[i], geom::scale(e, t)));
        if d < best {
            best = d;
            result = [0.0; 3];
            result[i] = 1.0 - t;
            result[j] = t;
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use crate::geom;

    #[test]
    fn a_mesh_moved_off_the_face_measures_the_move() {
        let input = include_bytes!("../../tests/fixtures/master-trim-square.step");
        let part = crate::read_step(input).unwrap();
        let mut mesh = part.triangulate(0, 1e-4, 0.3).unwrap();
        // The fixture's first edge is a line whose pcurve bows up to 0.2 µm off it; the mesh's
        // boundary follows the pcurve's image, so it stands off the line by about that.
        let exact = part.mesh_deviation(0, &mesh).unwrap();
        assert!(exact.surface < 1e-9 && exact.boundary < 3e-4, "{exact:?}");
        let (u, v) = mesh.uv[0];
        let normal = part.faces[0].surface.normal(u, v).unwrap();
        let offset = 0.01;
        for p in &mut mesh.points {
            *p = geom::add(*p, geom::scale(normal, offset));
        }
        let moved = part.mesh_deviation(0, &mesh).unwrap();
        assert!((moved.surface - offset).abs() < 1e-9, "{moved:?}");
        assert!(moved.boundary >= offset - 1e-9, "{moved:?}");
    }
}
