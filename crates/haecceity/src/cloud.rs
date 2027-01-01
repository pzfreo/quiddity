//! Faces as point clouds, and how far apart two clouds are — for comparing surface groups
//! whose STEP face decomposition differs.
//!
//! The points lie on the exact geometry, as densely as a mesh to a linear deflection and 0.1 rad
//! angular deflection (build123d's `tessellate`) needs: each edge's samples thinned to that sag
//! and turn, and on curved faces a parameter grid refined until it meets them too. Sampling
//! depends only on a face's own geometry and parameters, so congruent copies sample congruently.

use super::brep::Part;
use super::geom::{self, Bounds, Curve, Surface, V3};
use super::mass::across_seam;
use super::nurbs::{self, Bezier};
use super::sampling::rational_pieces;
use super::uv::FaceDomain;

/// The angle between neighbouring samples' directions, as `tessellate`'s angular tolerance.
const ANGULAR_DEFLECTION: f64 = 0.1;
const MAX_GRID: usize = 256;
/// Offsets from a chord this close are one: far above the round-off a placement brings (1e-13 at
/// hundreds of millimetres), far below any deflection.
const OFFSET_TIE: f64 = 1e-9;

impl Part {
    /// Points on the face: its edges, and a grid over its interior unless it is a plane (which
    /// its boundary fixes, and which OpenCascade meshes from its boundary alone).
    pub fn face_cloud(&self, face: usize, deflection: f64) -> Vec<V3> {
        let mut out = Vec::new();
        for e in self.face_edges(face) {
            thin(&self.edges[e].samples, deflection, &mut out);
        }
        let surface = &self.faces[face].surface;
        if matches!(surface, Surface::Plane { .. }) {
            return out;
        }
        let (Some((u0, u1, v0, v1)), Some(domain)) =
            (self.held_bounds(face), self.held_domain(face))
        else {
            return out;
        };
        let at = |i: usize, nu: usize, j: usize, nv: usize| {
            (
                u0 + (u1 - u0) * i as f64 / nu as f64,
                v0 + (v1 - v0) * j as f64 / nv as f64,
            )
        };
        // Doubled until each grid step, along three lines each way, meets the deflections.
        let fine = |nu: usize, nv: usize, along_u: bool| {
            let (n, lines) = if along_u { (nu, nv) } else { (nv, nu) };
            [0, lines / 2, lines].into_iter().all(|line| {
                let point = |k: usize| {
                    let (u, v) = if along_u {
                        at(k, 2 * nu, 2 * line, 2 * nv)
                    } else {
                        at(2 * line, 2 * nu, k, 2 * nv)
                    };
                    surface.value(u, v)
                };
                (0..n).all(|k| within(point(2 * k), point(2 * k + 1), point(2 * k + 2), deflection))
            })
        };
        let (mut nu, mut nv) = (1, 1);
        while nu < MAX_GRID && !fine(nu, nv, true) {
            nu *= 2;
        }
        while nv < MAX_GRID && !fine(nu, nv, false) {
            nv *= 2;
        }
        // The grid's points at its cells' centres: the boundary is the edges' samples above, and
        // a grid line along it (the bounds' own lines, on a face trimmed by iso-curves) would
        // put its points in or out of the face by round-off, and so differ with placement.
        for i in 0..nu {
            for j in 0..nv {
                let (u, v) = at(2 * i + 1, 2 * nu, 2 * j + 1, 2 * nv);
                if domain.contains(u, v) {
                    out.push(surface.value(u, v));
                }
            }
        }
        out
    }
}

/// Distances to one face: to its surface by Newton steps from the nearest of its grid samples
/// (each with its surface parameters), and to its edges, from the nearest of their samples.
pub struct FaceProbe<'a> {
    part: &'a Part,
    face: usize,
    edge_tree: KdTree,
    /// Each edge's curve in pieces, each with a box that holds it.
    edges: Vec<(usize, Vec<(Bounds, Bezier)>)>,
    /// The grid samples, with their surface parameters. A turned face read from its seam has two
    /// grids: where a search ends hangs on its start, so the outline's reading gives starts too.
    grids: Vec<(KdTree, Vec<(f64, f64)>)>,
}

impl<'a> FaceProbe<'a> {
    pub fn new(part: &'a Part, face: usize) -> Self {
        const PER_EDGE: usize = 64;
        let mut points = Vec::new();
        let mut edges = Vec::new();
        for e in part.face_edges(face) {
            let curve = &part.edges[e].curve;
            let (t0, t1) = part.edge_interval(e);
            for k in 0..=PER_EDGE {
                points.push(curve.value(t0 + (t1 - t0) * k as f64 / PER_EDGE as f64));
            }
            let pieces = rational_pieces(curve, (t0, t1));
            edges.push((e, pieces.into_iter().map(|b| (hull(&b), b)).collect()));
        }
        let edge_tree = KdTree::new(&points);
        let f = &part.faces[face];
        let grid = |bounds: Option<(f64, f64, f64, f64)>, domain: Option<&FaceDomain>| {
            let (mut points, mut grid_at) = (Vec::new(), Vec::new());
            if let (Some((u0, u1, v0, v1)), Some(domain)) = (bounds, domain) {
                let n = 48;
                for i in 0..=n {
                    for j in 0..=n {
                        let u = u0 + (u1 - u0) * i as f64 / n as f64;
                        let v = v0 + (v1 - v0) * j as f64 / n as f64;
                        if domain.contains(u, v) {
                            points.push(f.surface.value(u, v));
                            grid_at.push((u, v));
                        }
                    }
                }
            }
            (KdTree::new(&points), grid_at)
        };
        let mut grids = vec![grid(part.held_bounds(face), part.held_domain(face))];
        if part.read_from_seam(face) {
            grids.push(grid(part.uv_bounds(face), part.domain(face)));
        }
        FaceProbe {
            part,
            face,
            edge_tree,
            edges,
            grids,
        }
    }

    /// The distance from *q* to the face: to the foot of *q* on its surface when that lies on the
    /// face, or to the nearest point of its edges, whichever is nearer. The edges are measured
    /// exactly ([`Part::edge_distance`], NaN where that can't settle one). On a B-spline or offset
    /// surface only one foot is sought, from the nearest of a grid of samples: where the surface
    /// has several feet, the distance can be to another than the nearest, and so too large.
    pub fn distance(&self, q: V3) -> f64 {
        let surface = &self.part.faces[self.face].surface;
        let mut hints: Vec<Option<(f64, f64)>> = self
            .grids
            .iter()
            .map(|(tree, at)| (!at.is_empty()).then(|| at[tree.nearest(q).0]))
            .collect();
        hints.dedup();
        // A search that ends where a closed surface's parameters do goes on from their other end,
        // once for each parameter that closes (#994).
        let feet = |hint| {
            std::iter::successors(surface.parameters(q, hint), |&foot| {
                let spans = self.part.face_closed_spans(self.face);
                let other = across_seam(surface.chart()?.domain(), spans, foot)?;
                surface.parameters(q, Some(other))
            })
            .take(3)
        };
        let domain = self.part.held_domain(self.face);
        let on_surface = hints
            .into_iter()
            .flat_map(feet)
            .filter(|&(u, v)| domain.is_some_and(|domain| domain.contains(u, v)))
            .map(|(u, v)| geom::dist(q, surface.value(u, v)))
            .min_by(f64::total_cmp);
        if self.edges.is_empty() {
            return on_surface.unwrap_or(f64::INFINITY);
        }
        // The nearest sample can lie on another edge than the nearest point: two edges share
        // their corner's sample, and a long edge's samples are far apart. So its distance is only
        // a start, and every piece whose box is nearer than the best so far is measured.
        let mut best = self.edge_tree.nearest(q).1;
        if best == f64::INFINITY {
            return f64::NAN; // the point or the edges aren't finite
        }
        if let Some(d) = on_surface
            && d < best
        {
            best = d;
        }
        for (e, pieces) in &self.edges {
            let mut near = pieces
                .iter()
                .filter(|(b, _)| gap(q, b) < best)
                .map(|(_, b)| b);
            if matches!(
                self.part.edges[*e].curve,
                Curve::Line { .. } | Curve::Circle { .. }
            ) {
                if near.next().is_some() {
                    best = best.min(self.part.edge_distance(*e, q, 0.0));
                }
            } else {
                best = nurbs::nearest_of(near, q, best);
            }
        }
        best
    }
}

impl Part {
    /// The exact distance from *q* to the edge: its curve between the parameters of its ends. In
    /// closed form for a line or a circle; for any other curve no more than 1e-12 of the distance
    /// to its farthest control point too large, or NaN if the search can't settle that.
    ///
    /// *t* is any parameter of the curve, best one near the answer: the search on an ellipse or
    /// B-spline starts from the point there. It saves work and does not decide which of several
    /// minima is found.
    pub fn edge_distance(&self, edge: usize, q: V3, t: f64) -> f64 {
        let curve = &self.edges[edge].curve;
        let (a, b) = self.edge_interval(edge);
        let (lo, hi) = (a.min(b), a.max(b));
        let to = |t: f64| geom::dist(q, curve.value(t));
        match curve {
            Curve::Line { .. } | Curve::Circle { .. } => {
                let foot = curve.parameter(q);
                let foot = curve
                    .period()
                    .map_or(foot, |period| lo + (foot - lo).rem_euclid(period));
                if (lo..=hi).contains(&foot) {
                    to(foot)
                } else {
                    to(lo).min(to(hi))
                }
            }
            _ => {
                let pieces = rational_pieces(curve, (lo, hi));
                nurbs::nearest_of(pieces.iter(), q, to(t.clamp(lo, hi)))
            }
        }
    }
}

/// The distance from *q* to the box, 0 inside it.
fn gap(q: V3, b: &Bounds) -> f64 {
    let nearest = std::array::from_fn(|k| q[k].max(b.min[k]).min(b.max[k]));
    geom::dist(q, nearest)
}

/// A box that holds the piece: its control points', as it lies in their hull if every weight is
/// positive. All of space otherwise, so that the piece is never passed over.
fn hull(piece: &Bezier) -> Bounds {
    let mut bounds = Bounds::empty();
    for h in piece.iter() {
        if h[3] > 0.0 {
            bounds.add([h[0] / h[3], h[1] / h[3], h[2] / h[3]]);
        } else {
            bounds.add([f64::NEG_INFINITY; 3]);
            bounds.add([f64::INFINITY; 3]);
        }
    }
    bounds
}

/// The angle between the directions a→m and m→b (zero if either is degenerate: shorter than
/// [`geom::COORD_FLOOR`], as along an iso-line that collapses to a pole, whose direction is only
/// round-off and so would change with placement).
fn turn(a: V3, m: V3, b: V3) -> f64 {
    let direction = |from: V3, to: V3| {
        let d = geom::sub(to, from);
        geom::unit(d).filter(|_| geom::norm(d) > geom::COORD_FLOOR)
    };
    match (direction(a, m), direction(m, b)) {
        (Some(x), Some(y)) => geom::dot(x, y).clamp(-1.0, 1.0).acos(),
        _ => 0.0,
    }
}

/// Whether the chord a→b stands in for the arc through m: its midpoint within the deflection,
/// and the arc turning no more than the angular deflection.
fn within(a: V3, m: V3, b: V3, deflection: f64) -> bool {
    let sag = geom::dist(m, geom::scale(geom::add(a, b), 0.5));
    sag <= deflection && turn(a, m, b) <= ANGULAR_DEFLECTION
}

/// The edge's samples thinned (Douglas–Peucker) to those the deflections need, appended.
///
/// The runs still to split are kept on a stack of their own rather than the thread's: a run can
/// split one sample at a time, as deep as an edge has samples (#52).
pub fn thin(samples: &[V3], deflection: f64, out: &mut Vec<V3>) {
    thin_to(samples, deflection, Some(ANGULAR_DEFLECTION), out);
}

/// The polyline thinned (Douglas–Peucker) to the chordal `deflection` alone, appended: every
/// skipped sample within `deflection` of its chord, however far the chord turns (an edge
/// overlay drawn over a mesh, where [`thin`]'s angular deflection keeps several times the
/// points on small arcs). The first and last samples are always kept.
pub fn thin_chordal(samples: &[V3], deflection: f64, out: &mut Vec<V3>) {
    thin_to(samples, deflection, None, out);
}

/// [`thin`] to the chordal `deflection` and, if given, the `angular` deflection (radians).
fn thin_to(samples: &[V3], deflection: f64, angular: Option<f64>, out: &mut Vec<V3>) {
    /// Where a run `s` splits, if it must: its farthest sample.
    fn split_at(s: &[V3], deflection: f64, angular: Option<f64>) -> Option<usize> {
        if s.len() <= 2 {
            return None;
        }
        let (a, b) = (s[0], s[s.len() - 1]);
        let chord = geom::sub(b, a);
        let off = |p: V3| {
            let t = geom::dot(geom::sub(p, a), chord) / geom::dot(chord, chord).max(1e-300);
            geom::dist(p, geom::add(a, geom::scale(chord, t.clamp(0.0, 1.0))))
        };
        // The farthest sample, the first of those within OFFSET_TIE of it (symmetric samples
        // tie, and round-off would otherwise pick between them by placement).
        let offsets: Vec<f64> = (1..s.len() - 1).map(|k| off(s[k])).collect();
        let far = offsets.iter().copied().fold(-1.0, f64::max);
        let k = 1 + offsets
            .iter()
            .position(|&o| o >= far - OFFSET_TIE)
            .unwrap_or(0);
        let Some(angular) = angular else {
            return (far > deflection).then_some(k);
        };
        // The turn from the run's first direction to its last.
        let turned = match (
            geom::unit(geom::sub(s[1], a)),
            geom::unit(geom::sub(b, s[s.len() - 2])),
        ) {
            (Some(x), Some(y)) => geom::dot(x, y).clamp(-1.0, 1.0).acos(),
            _ => 0.0,
        };
        (far > deflection || turned > angular).then_some(k)
    }
    /// A run to split (its first and last sample), or a kept sample to append.
    enum Step {
        Split(usize, usize),
        Keep(usize),
    }
    let Some(&first) = samples.first() else {
        return;
    };
    out.push(first);
    // In order: the run before the split, the split sample, the run after it.
    let mut stack = vec![Step::Split(0, samples.len() - 1)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Keep(k) => out.push(samples[k]),
            Step::Split(lo, hi) => {
                if let Some(k) = split_at(&samples[lo..=hi], deflection, angular) {
                    stack.push(Step::Split(lo + k, hi));
                    stack.push(Step::Keep(lo + k));
                    stack.push(Step::Split(lo, lo + k));
                }
            }
        }
    }
    if samples.len() > 1 {
        out.push(samples[samples.len() - 1]);
    }
}

/// A k-d tree over points, for nearest-neighbour distances: each subrange is split at its
/// median along its widest axis, the median stored in the middle with that axis.
pub struct KdTree {
    points: Vec<(V3, usize)>,
    axes: Vec<u8>,
}

impl KdTree {
    pub fn new(points: &[V3]) -> Self {
        fn build(p: &mut [(V3, usize)], axes: &mut [u8]) {
            if p.len() <= 1 {
                return;
            }
            let axis = widest(p);
            let mid = p.len() / 2;
            p.select_nth_unstable_by(mid, |a, b| a.0[axis].total_cmp(&b.0[axis]));
            axes[mid] = axis as u8;
            let (left, right) = p.split_at_mut(mid);
            let (left_axes, right_axes) = axes.split_at_mut(mid);
            build(left, left_axes);
            build(&mut right[1..], &mut right_axes[1..]);
        }
        let mut points: Vec<(V3, usize)> = points.iter().copied().zip(0..).collect();
        let mut axes = vec![0; points.len()];
        build(&mut points, &mut axes);
        KdTree { points, axes }
    }

    /// The index of the point nearest *q*, and its distance (infinite when there are none).
    pub fn nearest(&self, q: V3) -> (usize, f64) {
        fn search(p: &[(V3, usize)], axes: &[u8], q: V3, best: &mut (usize, f64)) {
            if p.is_empty() {
                return;
            }
            let mid = p.len() / 2;
            let d = geom::dist(p[mid].0, q);
            if d < best.1 {
                *best = (p[mid].1, d);
            }
            if p.len() == 1 {
                return;
            }
            let axis = axes[mid] as usize;
            let off = q[axis] - p[mid].0[axis];
            let (left, right) = ((&p[..mid], &axes[..mid]), (&p[mid + 1..], &axes[mid + 1..]));
            let (near, far) = if off < 0.0 {
                (left, right)
            } else {
                (right, left)
            };
            search(near.0, near.1, q, best);
            if off.abs() < best.1 {
                search(far.0, far.1, q, best);
            }
        }
        let mut best = (0, f64::INFINITY);
        search(&self.points, &self.axes, q, &mut best);
        best
    }
}

/// The axis along which the points spread furthest.
fn widest(p: &[(V3, usize)]) -> usize {
    let mut b = geom::Bounds::empty();
    for &(x, _) in p {
        b.add(x);
    }
    (0..3)
        .max_by(|&i, &j| (b.max[i] - b.min[i]).total_cmp(&(b.max[j] - b.min[j])))
        .unwrap_or(0)
}

/// `_distance`: the larger of the two directed 99th-percentile nearest-neighbour distances
/// (numpy's linear quantile); `None` if either cloud is empty.
pub fn fit_distance(a: &[V3], b: &[V3]) -> Option<f64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let directed = |from: &[V3], to: &[V3]| {
        let tree = KdTree::new(to);
        quantile99(from.iter().map(|&q| tree.nearest(q).1).collect())
    };
    Some(directed(a, b).max(directed(b, a)))
}

/// numpy's linear 99th percentile of a non-empty sample.
pub fn quantile99(mut d: Vec<f64>) -> f64 {
    d.sort_by(f64::total_cmp);
    let h = (d.len() - 1) as f64 * 0.99;
    let (k, f) = (h.floor() as usize, h - h.floor());
    match d.get(k + 1) {
        Some(next) => d[k] + f * (next - d[k]),
        None => d[k],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_matches_brute_force() {
        // A deterministic scatter.
        let mut x = 0.5f64;
        let mut next = || {
            x = (x * 3.9).fract() * 0.999 + 0.0005;
            x
        };
        let points: Vec<V3> = (0..500).map(|_| [next(), next(), next()]).collect();
        let tree = KdTree::new(&points);
        for _ in 0..200 {
            let q = [next(), next(), next()];
            let brute = (0..points.len())
                .map(|i| (i, geom::dist(points[i], q)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            assert_eq!(tree.nearest(q), brute);
        }
        assert_eq!(fit_distance(&points, &points), Some(0.0));
    }

    /// A quarter circle of radius 5 about the origin, seen from 3 and 9 mm out: with weights
    /// whose products vanish, and with one that isn't positive, which bounds nothing.
    #[test]
    fn a_piece_with_tiny_or_bad_weights_is_not_passed_over() {
        let w = 0.5f64.sqrt();
        let arc = |s: f64, w: f64| {
            let ctrl = [
                [5.0, 0.0, 0.0, 1.0],
                [5.0, 5.0, 0.0, 1.0],
                [0.0, 5.0, 0.0, 1.0],
            ];
            let weigh = |h: [f64; 4], w: f64| h.map(|x| x * w);
            Bezier::quadratic([weigh(ctrl[0], s), weigh(ctrl[1], s * w), weigh(ctrl[2], s)])
        };
        for k in [3.0, 9.0] {
            let q = [k * w, k * w, 0.0];
            let end = geom::dist(q, [5.0, 0.0, 0.0]);
            for s in [1.0, 1e-170] {
                let d = nurbs::nearest_of([arc(s, w)].iter(), q, end);
                assert!(
                    (d - (k - 5.0).abs()).abs() < 1e-10,
                    "{d} from {k}, weights {s}"
                );
            }
            let bad = arc(1.0, -w);
            assert_eq!(gap([k, 1e3, -1e3], &hull(&bad)), 0.0);
            assert!(nurbs::nearest_of([bad].iter(), q, end).is_nan());
        }
    }

    /// An arc's samples, symmetric so that its two middle samples are equally far from the
    /// chord, thin to the same samples wherever the arc is placed.
    #[test]
    fn thinning_does_not_depend_on_placement() {
        let kept = |offset: V3| {
            let samples: Vec<V3> = (0..18)
                .map(|k| {
                    // Turning less than the angular deflection, so the sag decides.
                    let t = 0.08 * k as f64 / 17.0;
                    geom::add(offset, [1000.0 * t.cos(), 1000.0 * t.sin(), 0.0])
                })
                .collect();
            let mut out = Vec::new();
            thin(&samples, 0.1, &mut out);
            out.iter()
                .map(|p| samples.iter().position(|s| s == p).unwrap())
                .collect::<Vec<_>>()
        };
        let unmoved = kept([0.0; 3]);
        // A deterministic scatter of placements within a metre.
        let mut x = 0.5f64;
        let mut next = || {
            x = (x * 3.9).fract() * 0.999 + 0.0005;
            1000.0 * x - 500.0
        };
        for _ in 0..50 {
            let offset = [next(), next(), next()];
            assert_eq!(kept(offset), unmoved, "{offset:?}");
        }
    }

    /// A small arc thinned to the chord alone keeps fewer samples than with the angular
    /// deflection, every skipped sample still within the deflection of its chord.
    #[test]
    fn chordal_thinning_ignores_the_turn() {
        let samples: Vec<V3> = (0..=200)
            .map(|k| {
                let t = std::f64::consts::PI * k as f64 / 200.0;
                [2.0 * t.cos(), 2.0 * t.sin(), 0.0]
            })
            .collect();
        let (mut chordal, mut angular) = (Vec::new(), Vec::new());
        thin_chordal(&samples, 0.01, &mut chordal);
        thin(&samples, 0.01, &mut angular);
        assert!(
            chordal.len() < angular.len(),
            "{} {}",
            chordal.len(),
            angular.len()
        );
        assert_eq!(chordal.first(), samples.first());
        assert_eq!(chordal.last(), samples.last());
        for s in &samples {
            let near = chordal
                .windows(2)
                .map(|w| crate::mesh::segment_distance(*s, w[0], w[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(near <= 0.01, "{near}");
        }
    }
}
