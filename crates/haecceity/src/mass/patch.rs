//! A complete clamped patch needs no inversion or Green primitive (#764).
//! Establish coverage from the curves themselves before using the knot grid.
//! In particular, four corner vertices or samples on four sides aren't enough.
mod trim;

use super::fold::Normals;
use super::*;
use crate::brep::Edge;
use crate::nurbs::{NurbsCurve, NurbsSurface, SurfaceEvaluation};

// Keep trim's grid implementation private. The Green reference only needs
// the chart verdict and the coordinates used to check a bilinear lift.
pub(super) fn has_affine_chart(s: &NurbsSurface) -> bool {
    trim::spatial_grid(s, false).is_some()
}

pub(super) fn greville(k: &[f64], p: usize, i: usize) -> f64 {
    trim::greville(k, p, i)
}

fn clamped(k: &[f64], p: usize) -> bool {
    let n = k.len() - p - 1;
    p > 0 && k[0] == k[p] && k[n] == k[n + p] && (1..n).all(|i| k[i] < k[i + p])
}

/// Whether the normal of a clamped patch reverses, to within 26 degrees,
/// between neighbouring points of a grid over all of it. This detects folds, it
/// does not prove that there are none: true only sends the patch to its knot
/// cells, which measure or refuse it, and false leaves it to the boundary walk.
/// A knot span has 61 steps, or 7 if all its cells are proven to have no fold:
/// one can then only run along a knot line. With these no point is at the
/// middle of a span, where the tip of a narrow bend would turn in two halves.
/// Points without a normal are skipped.
fn folded(s: &NurbsSurface) -> bool {
    let (p, q) = (s.degree_u, s.degree_v);
    if !clamped(&s.knots_u, p) || !clamped(&s.knots_v, q) {
        return false;
    }
    let (m, n) = (s.control_points.len() - p, s.control_points[0].len() - q);
    let (ku, kv) = (&s.knots_u[p..=p + m], &s.knots_v[q..=q + n]);
    let (mut steps_u, mut steps_v) = (vec![7; m], vec![7; n]);
    for i in (0..m).filter(|&i| ku[i] < ku[i + 1]) {
        for j in (0..n).filter(|&j| kv[j] < kv[j + 1]) {
            let whole = [0., 0., 1., 1.];
            let normals = local_cell(s, i, j).and_then(|(_, c)| Normals::on_panel(&c, whole));
            if !normals.is_some_and(|n| n.clear(whole)) {
                (steps_u[i], steps_v[j]) = (61, 61);
            }
        }
    }
    let grid = |k: &[f64], steps: &[i32]| -> Vec<f64> {
        let spans = k.windows(2).zip(steps);
        spans
            .flat_map(|(k, &n)| {
                (0..=n).map(move |i| k[0] + (k[1] - k[0]) * f64::from(i) / f64::from(n))
            })
            .collect()
    };
    let (low, high) = s.control_bounds();
    let tiny = 1e-10 * geom::dist(low, high).powi(2) / ((ku[m] - ku[0]) * (kv[n] - kv[0]));
    let vs = grid(kv, &steps_v);
    let mut row = vec![[0.; 3]; vs.len()];
    grid(ku, &steps_u).into_iter().any(|u| {
        let mut last = [0.; 3];
        vs.iter().zip(&mut row).any(|(&v, before)| {
            let (_, du, dv) = s.value_and_partials(u, v);
            let normal = geom::cross(du, dv);
            if geom::norm(normal) <= tiny {
                return false;
            }
            let normal = geom::scale(normal, 1. / geom::norm(normal));
            let turn = geom::dot(normal, last).min(geom::dot(normal, *before));
            (last, *before) = (normal, normal);
            turn < -0.9
        })
    })
}

fn eligible(s: &NurbsSurface) -> bool {
    let uneven = |k: &[f64]| {
        let mut low = f64::INFINITY;
        let mut high = 0_f64;
        for pair in k.windows(2) {
            let d = pair[1] - pair[0];
            if d > 0. {
                low = low.min(d);
                high = high.max(d);
            }
        }
        low < 0.5 * high
    };
    // A straight profile opposite many spans can also be traversed
    // very unevenly. A single affine span has constant speed.
    let multi_u = s.control_points.len() > s.degree_u + 1;
    let multi_v = s.control_points[0].len() > s.degree_v + 1;
    let straight_profile = || {
        let rows = &s.control_points;
        let (n, m) = (rows.len() - 1, rows[0].len() - 1);
        if multi_u && !multi_v && (s.degree_v > 1 || s.weights.iter().any(|w| w[0] != w[1])) {
            [0, n]
                .into_iter()
                .all(|i| straight(rows[i].iter().copied(), rows[i][0], rows[i][m]))
        } else if multi_v && !multi_u && (s.degree_u > 1 || s.weights[0] != s.weights[1]) {
            [0, m]
                .into_iter()
                .all(|j| straight(rows.iter().map(|r| r[j]), rows[0][j], rows[n][j]))
        } else {
            false
        }
    };
    clamped(&s.knots_u, s.degree_u)
        && clamped(&s.knots_v, s.degree_v)
        && (uneven(&s.knots_u) || uneven(&s.knots_v) || straight_profile())
}

/// A positive-weight spline with ordered collinear controls traces the chord.
/// Compare offsets in physical units, never in fractions of a parameter span.
fn straight(points: impl Iterator<Item = V3>, a: V3, b: V3) -> bool {
    let chord = geom::sub(b, a);
    let length = geom::norm(chord);
    let Some(dir) = geom::unit(chord) else {
        return false;
    };
    let tol = 64. * f64::EPSILON * length;
    let mut last = 0.;
    for p in points {
        let d = geom::sub(p, a);
        let t = geom::dot(d, dir);
        if !(t >= last - tol && t <= length + tol && geom::norm(geom::cross(d, dir)) <= tol) {
            return false;
        }
        last = t;
    }
    true
}

/// Whether two clamped knot vectors are the same but for a shift and a scale, *a* read backwards
/// if asked for. The steps may differ by the round-off of numbers as large as the knots.
fn same_knots(a: &[f64], b: &[f64], backward: bool) -> bool {
    if !backward && a == b {
        return true;
    }
    let n = a.len();
    let (la, lb) = (a[n - 1] - a[0], b[b.len() - 1] - b[0]);
    let round = |k: &[f64], l: f64| k[0].abs().max(k[k.len() - 1].abs()) / l;
    let tol = (4. * f64::EPSILON * (1. + round(a, la) + round(b, lb))).min(1e-12);
    n == b.len()
        && (0..n).all(|i| {
            let x = if backward {
                a[n - 1] - a[n - 1 - i]
            } else {
                a[i] - a[0]
            };
            (x / la - (b[i] - b[0]) / lb).abs() <= tol
        })
}

/// `closed` also accepts a side that returns to where it starts, or nearly. `rewritten` also
/// accepts the same curve stored backwards, or over another range of its parameter (#952), and
/// one that differs in the last digits (#959).
fn spatial_side(
    s: &NurbsSurface,
    side: usize,
    edge: &Edge,
    ascending: bool,
    gap: f64,
    closed: bool,
    rewritten: bool,
) -> bool {
    let points = &s.control_points;
    let (nu, nv) = (points.len(), points[0].len());
    let (p, k, count) = if side.is_multiple_of(2) {
        (s.degree_u, &s.knots_u, nu)
    } else {
        (s.degree_v, &s.knots_v, nv)
    };
    let at = |i| match side {
        0 => (i, 0),
        1 => (nu - 1, i),
        2 => (i, nv - 1),
        _ => (0, i),
    };
    let point = |i| {
        let (u, v) = at(i);
        points[u][v]
    };
    let (a, b) = (point(0), point(count - 1));
    let (start, end) = if ascending {
        (edge.start, edge.end)
    } else {
        (edge.end, edge.start)
    };
    if let Curve::Nurbs(c) = &edge.curve {
        if !clamped(c.knots(), c.degree()) || c.is_closed() != (a == b) && !(closed && a != b) {
            return false;
        }
        let (lo, hi) = c.domain();
        // Round-off of numbers as large as the surface's, so that one near 0 may have as much.
        let round = 16. * f64::EPSILON;
        let size = (points.iter().flatten().flatten()).fold(0_f64, |m, x| m.max(x.abs()));
        let near = |p: V3, q: V3| p == q || rewritten && geom::dist(p, q) <= round * size;
        let is_side = |backward: bool| {
            c.degree() == p
                && c.control_points().len() == count
                && if rewritten {
                    same_knots(c.knots(), k, backward)
                } else {
                    c.knots() == k
                }
                && (0..count).all(|i| {
                    let (u, v) = at(i);
                    let j = if backward { count - 1 - i } else { i };
                    let (w, z) = (c.weights()[j], s.weights[u][v]);
                    near(c.control_points()[j], point(i))
                        && (w == z || rewritten && (w - z).abs() <= round * z)
                })
        };
        // A rim that runs out and back reads the same both ways: forward, then.
        let forward = is_side(false);
        let backward = !forward && rewritten && is_side(true);
        // Coincident ends do not determine the direction of a rim. Only a
        // whole turn in the matching sense can cover a closed spline side.
        if a == b
            && (!(closed || edge.is_closed())
                || (ascending == edge.same_sense) == backward
                || c.control_points().iter().all(|&q| q == a))
        {
            return false;
        }
        let (lo, hi) = if backward { (hi, lo) } else { (lo, hi) };
        // A rational endpoint evaluated as (w P)/w can differ from P by an ulp.
        if (forward || backward)
            && (near(start, a) || start == c.value(lo))
            && (near(end, b) || end == c.value(hi))
        {
            // Outside the narrow-band guard, preserve the established
            // closed-boundary walk and its rounding (e.g. string_post).
            return closed || !c.is_closed() || trim::has_narrow_band(s);
        }
    }
    if start != a || end != b || !straight((0..count).map(point), a, b) {
        return false;
    }
    match &edge.curve {
        Curve::Line { origin, dir } => {
            let Some(d) = geom::unit(*dir) else {
                return false;
            };
            [a, b].iter().all(|&q| {
                geom::norm(geom::cross(geom::sub(q, *origin), d))
                    <= (64. * f64::EPSILON * geom::dist(a, b)).max(
                        (4. * f64::EPSILON * geom::dist(q, *origin)).min(2e-12 * geom::dist(a, b)),
                    )
            })
        }
        Curve::Nurbs(c) => {
            // A short end gap closed along this same straight side leaves
            // precisely the full chord. Never extend an interior trim.
            let cp = c.control_points();
            [(a, b), (b, a)].into_iter().any(|(lo, hi)| {
                geom::dist(cp[0], lo) <= gap
                    && geom::dist(cp[cp.len() - 1], hi) <= gap
                    && straight(cp.iter().copied(), lo, hi)
            })
        }
        _ => false,
    }
}

/// How wide the strip between a side and an edge beside it may be, on average over each piece
/// (#959). The reader takes an edge a hundred times as far from its face for one on it.
const BESIDE: f64 = 1e-8;

/// The share of a face's area that such a strip may have.
pub(super) const STRIP_SHARE: f64 = 1e-8;

/// [`strip_beside`] a side that the file writes as a curve of its own, with other knots, from
/// corner to corner.
fn own_curve_beside(s: &NurbsSurface, side: usize, edge: &Edge, ascending: bool) -> Option<f64> {
    let Curve::Nurbs(c) = &edge.curve else {
        return None;
    };
    let (last_u, last_v) = (s.control_points.len() - 1, s.control_points[0].len() - 1);
    let (p, k, count) = if side.is_multiple_of(2) {
        (s.degree_u, &s.knots_u, last_u + 1)
    } else {
        (s.degree_v, &s.knots_v, last_v + 1)
    };
    if c.control_points().len() == count
        && [false, true]
            .iter()
            .any(|&backward| same_knots(c.knots(), k, backward))
    {
        return None;
    }
    let at = |i| match side {
        0 => (i, 0),
        1 => (last_u, i),
        2 => (i, last_v),
        _ => (0, i),
    };
    let points: Vec<V3> = (0..count)
        .map(at)
        .map(|(u, v)| s.control_points[u][v])
        .collect();
    let weights = (0..count).map(at).map(|(u, v)| s.weights[u][v]).collect();
    let (a, b) = (points[0], points[count - 1]);
    let (start, end) = if ascending {
        (edge.start, edge.end)
    } else {
        (edge.end, edge.start)
    };
    let size = (points.iter().flatten()).fold(0_f64, |m, x| m.max(x.abs()));
    let near = |p: V3, q: V3| geom::dist(p, q) <= 16. * f64::EPSILON * size;
    if a == b || !near(start, a) || !near(end, b) {
        return None;
    }
    strip_beside(&NurbsCurve::new(p, points, weights, k.clone())?, c)
}

/// At most the area of the strip between a side and an edge that runs beside it from end to end:
/// what the face loses or gains where the edge is taken for the side. `None` where the strip isn't
/// shown to be as narrow as [`BESIDE`].
///
/// Both are cut at all knots of the side, and the edge where it is nearest there. Over a piece the
/// two are polynomials S and S + D of one parameter in 0..1, and `S + l D` sweeps the strip as l
/// runs from 0 to 1. Its area is at most the integral of `|S' x D| + |D' x D| / 2`, and the control
/// points of S and D bound each factor. How the places are matched only matters for how close the
/// bound is.
fn strip_beside(side: &NurbsCurve, edge: &NurbsCurve) -> Option<f64> {
    let even = |c: &NurbsCurve| c.weights().iter().all(|w| *w == c.weights()[0]);
    if side.degree() != edge.degree() || !even(side) || !even(edge) || edge.is_closed() {
        return None;
    }
    // A place as good as at a knot is at the knot: no piece may run across one.
    let (knots, own) = (side.breaks(), edge.breaks());
    let snap = |t: f64, knots: &[f64]| {
        let round = 1e-10 * (knots[knots.len() - 1] - knots[0]);
        let near = knots.iter().copied().find(|k| (k - t).abs() <= round);
        near.unwrap_or(t)
    };
    let place = |s: f64| (s, snap(edge.invert(side.value(s)), &own));
    let mut cuts: Vec<(f64, f64)> = knots.iter().copied().map(place).collect();
    let (from, to) = (cuts.first()?.1, cuts.last()?.1);
    // The edge's own knots between them.
    for &t in &own {
        if t > from.min(to) && t < from.max(to) && !cuts.iter().any(|c| c.1 == t) {
            cuts.push((snap(side.invert(edge.value(t)), &knots), t));
        }
    }
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let across =
        |knots: &[f64], a: f64, b: f64| knots.iter().any(|&k| k > a.min(b) && k < a.max(b));
    let mut todo: Vec<_> = cuts.windows(2).map(|w| (w[0], w[1], 0)).collect();
    let mut area = 0.;
    // An edge just at the limit would be halved everywhere: far more pieces than one well inside
    // needs.
    let mut left = 4 * todo.len() + 1_000;
    while let Some((a, b, depth)) = todo.pop() {
        left = left.checked_sub(1)?;
        // The edge must run on all the way, never back.
        if (b.1 - a.1) * (to - from) <= 0. || b.0 <= a.0 || across(&own, a.1, b.1) {
            return None;
        }
        let (length, strip) = strip_piece(side, edge, a, b);
        if strip <= BESIDE * length {
            area += strip;
        } else if depth < 12 {
            let mid = place(0.5 * (a.0 + b.0));
            todo.extend([(a, mid, depth + 1), (mid, b, depth + 1)]);
        } else {
            return None;
        }
    }
    Some(area)
}

/// The least length of a piece of the side, and at most the area between it and the edge's piece.
fn strip_piece(side: &NurbsCurve, edge: &NurbsCurve, a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let points = |c: &NurbsCurve, s: f64, t: f64| -> Vec<V3> {
        let piece = c.bezier_on(s, t);
        piece
            .iter()
            .map(|h| [h[0] / h[3], h[1] / h[3], h[2] / h[3]])
            .collect()
    };
    let (one, two) = (points(side, a.0, b.0), points(edge, a.1, b.1));
    let off: Vec<V3> = one
        .iter()
        .zip(&two)
        .map(|(p, q)| geom::sub(*q, *p))
        .collect();
    let chord = geom::sub(one[one.len() - 1], one[0]);
    let (Some(way), length) = (geom::unit(chord), geom::norm(chord)) else {
        return (0., f64::INFINITY);
    };
    let across = |v: V3| geom::norm(geom::cross(v, way));
    let most = |it: &mut dyn Iterator<Item = f64>| it.fold(0f64, f64::max);
    let n = side.degree() as f64;
    let steps = |v: &[V3]| -> Vec<V3> { v.windows(2).map(|w| geom::sub(w[1], w[0])).collect() };
    let (run, turn) = (steps(&one), steps(&off));
    let travelled: f64 = run.iter().map(|v| geom::norm(*v)).sum();
    let far = most(&mut off.iter().map(|v| geom::norm(*v)));
    let strip = travelled * most(&mut off.iter().map(|v| across(*v)))
        + n * most(&mut run.iter().map(|v| across(*v))) * far
        + 0.5 * n * most(&mut turn.iter().map(|v| geom::norm(*v))) * far;
    (length, strip)
}

fn uv_side(c: &Curve, a: f64, b: f64, from: V3, to: V3) -> bool {
    let fixed = usize::from(from[0] != to[0]);
    let near = |p: V3, q: V3| {
        p[fixed] == q[fixed]
            && (p[1 - fixed] - q[1 - fixed]).abs()
                <= 32. * f64::EPSILON * (from[1 - fixed] - to[1 - fixed]).abs()
    };
    if !near(c.value(a), from) || !near(c.value(b), to) {
        return false;
    }
    match c {
        Curve::Line { dir, .. } => dir[fixed] == 0.,
        Curve::Nurbs(n) => {
            n.control_points().iter().all(|q| q[fixed] == from[fixed])
                && clamped(n.knots(), n.degree())
                && (a.min(b), a.max(b)) == n.domain()
                && n.control_points().windows(2).all(|w| {
                    (w[1][1 - fixed] - w[0][1 - fixed])
                        * (to[1 - fixed] - from[1 - fixed])
                        * (b - a)
                        >= 0.
                })
        }
        _ => false,
    }
}

impl Part {
    /// Match the cyclic sequence, including its direction for the side net.
    pub(super) fn patch_direction(
        &self,
        face: usize,
        i: usize,
        boundary: Option<&DeclaredBoundary>,
        paths: Option<&[(Curve, f64, f64)]>,
    ) -> Option<f64> {
        let fc = &self.faces[face];
        let Surface::Freeform {
            surface: s,
            kind: "BSPLINE" | "BEZIER",
        } = &fc.surface
        else {
            return None;
        };
        let edges = &fc.loops[i].edges;
        // A lens may have only two edges. Both other sides must
        // collapse identically, including every intermediate control.
        // Coincident rows of points can still describe different curves
        // when their weights differ.
        if edges.len() == 2
            && boundary.is_none()
            && paths.is_none()
            && clamped(&s.knots_u, s.degree_u)
            && clamped(&s.knots_v, s.degree_v)
        {
            let rows = &s.control_points;
            let m = rows[0].len() - 1;
            if rows
                .iter()
                .all(|r| r[0] == rows[0][0] && r[m] == rows[0][m])
            {
                for dir in [true, false] {
                    for first in [1, 3] {
                        if edges.iter().enumerate().all(|(i, &(e, fwd))| {
                            let side = if i == 0 { first } else { 4 - first };
                            spatial_side(
                                s,
                                side,
                                &self.edges[e],
                                (dir == (side == 1)) == fwd,
                                0.,
                                false,
                                false,
                            )
                        }) {
                            return Some(if dir { 1. } else { -1. });
                        }
                    }
                }
            }
        }
        if edges.len() != 4 || paths.is_some_and(|p| p.len() < 4) {
            return None;
        }
        let dir = self.match_sides(s, edges, boundary, paths, false, None);
        if dir.is_some() && eligible(s) {
            return dir;
        }
        // The boundary walk takes a layer beyond a fold with the wrong sign.
        // On closed sides it is kept unless there is one.
        let dir = dir.or_else(|| self.match_sides(s, edges, boundary, paths, true, None))?;
        let folded = *self.cache[face].folded.get_or_init(|| folded(s));
        folded.then_some(dir)
    }

    /// Uniform spans can still have singular inverses. Keep clamping as a
    /// geometric requirement even when bypassing the quadrature preference.
    #[cfg(test)]
    pub(super) fn fallback_patch_direction(&self, face: usize) -> Option<f64> {
        self.fallback_patch(face).map(|(dir, _)| dir)
    }

    /// The direction of the last resort, and at most the area by which the whole patch differs
    /// from the face: 0, but where an edge only runs beside its side.
    pub(super) fn fallback_patch(&self, face: usize) -> Option<(f64, f64)> {
        let fc = &self.faces[face];
        let Surface::Freeform {
            surface: s,
            kind: "BSPLINE" | "BEZIER",
        } = &fc.surface
        else {
            return None;
        };
        let [lp] = fc.loops.as_slice() else {
            return None;
        };
        let paths = self.certified_paths(face);
        if lp.edges.len() != 4
            || paths.is_some_and(|p| p.len() < 4)
            || !clamped(&s.knots_u, s.degree_u)
            || !clamped(&s.knots_v, s.degree_v)
        {
            return None;
        }
        let strip = std::cell::Cell::new(None);
        let sides = |rewritten: bool| {
            let boundary = self.declared_boundary(face);
            let strip = rewritten.then_some(&strip);
            self.match_sides(s, &lp.edges, boundary, paths, false, strip)
        };
        // An eligible patch with its sides as they are was tried first.
        match sides(false) {
            Some(dir) => (!eligible(s)).then_some((dir, 0.)),
            // Only here, where the walk has refused: it measures many sheets that the
            // knot cells refuse.
            None => sides(true).map(|dir| (dir, strip.get().unwrap_or(0.))),
        }
    }

    /// `rewritten`: for the last resort, which also takes sides as [`spatial_side`] says, and one
    /// side that an edge only runs beside. It is given the area of the strip between them.
    fn match_sides(
        &self,
        s: &NurbsSurface,
        edges: &[(usize, bool)],
        boundary: Option<&DeclaredBoundary>,
        paths: Option<&[(Curve, f64, f64)]>,
        closed: bool,
        rewritten: Option<&std::cell::Cell<Option<f64>>>,
    ) -> Option<f64> {
        let (u0, u1, v0, v1) = s.domain();
        let corners = [[u0, v0, 0.], [u1, v0, 0.], [u1, v1, 0.], [u0, v1, 0.]];
        for step in [1, 3] {
            for start in 0..4 {
                // An endpoint rounded short of a corner is covered only if
                // the adjoining edge reaches the corner exactly. Then the
                // existing gap chord runs along that very side.
                let mut reached = [false; 4];
                let mut matches_uv = |a: usize, b: usize, c: &Curve, x: f64, y: f64| {
                    reached[a] |= c.value(x) == corners[a];
                    reached[b] |= c.value(y) == corners[b];
                    uv_side(c, x, y, corners[a], corners[b])
                };
                let mut spatial = [false; 4];
                if let Some(strip) = rewritten {
                    strip.set(None);
                }
                let matches = edges.iter().enumerate().all(|(j, &(e, fwd))| {
                    let a = (start + j * step) % 4;
                    let b = (a + step) % 4;
                    if let Some(paths) = paths {
                        let (c, x, y) = &paths[j];
                        return matches_uv(a, b, c, *x, *y);
                    }
                    if let Some(trim) = boundary.and_then(|d| d.edges.get(&e)) {
                        let Some(c) = trim.native_curve() else {
                            return false;
                        };
                        let (x, y) = trim.interval;
                        let (x, y) = if fwd { (x, y) } else { (y, x) };
                        return matches_uv(a, b, c, x, y);
                    }
                    spatial[a] = true;
                    spatial[b] = true;
                    let side = if step == 1 { a } else { b };
                    let edge = &self.edges[e];
                    let forward = (step == 1) == (side < 2);
                    spatial_side(
                        s,
                        side,
                        edge,
                        forward == fwd,
                        self.file_uncertainty().unwrap_or(0.),
                        closed,
                        rewritten.is_some(),
                    ) || rewritten.is_some_and(|strip| {
                        // One such side of a face, no more.
                        strip.get().is_none() && {
                            strip.set(own_curve_beside(s, side, edge, forward == fwd));
                            strip.get().is_some()
                        }
                    })
                });
                if matches && (0..4).all(|j| reached[j] || spatial[j]) {
                    return Some(if step == 1 { 1. } else { -1. });
                }
            }
        }
        None
    }
}

// Retain exactly the active basis functions, with their full knot supports.
// The affine change of variable maps this span to [0,1]. The partials now
// include both Jacobian factors, even when no float lies between the knots.
fn local_knots(k: &[f64], p: usize, start: usize) -> Vec<f64> {
    let a = k[start + p];
    let width = k[start + p + 1] - a;
    k[start..start + 2 * p + 2]
        .iter()
        .map(|x| (x - a) / width)
        .collect()
}

pub(super) fn local_cell(s: &NurbsSurface, i: usize, j: usize) -> Option<(V3, NurbsSurface)> {
    let (p, q) = (s.degree_u, s.degree_v);
    let origin = s.control_points[i][j];
    let points = s.control_points[i..=i + p]
        .iter()
        .map(|row| {
            row[j..=j + q]
                .iter()
                .map(|&pt| geom::sub(pt, origin))
                .collect()
        })
        .collect();
    let weights = s.weights[i..=i + p]
        .iter()
        .map(|row| row[j..=j + q].to_vec())
        .collect();
    let cell = NurbsSurface::new(
        p,
        q,
        points,
        weights,
        local_knots(&s.knots_u, p, i),
        local_knots(&s.knots_v, q, j),
    )?;
    Some((origin, cell))
}

/// The charge for what folds may have hidden may add up to this share of a
/// face's area. What is hidden can be up to about twice the charge on curved
/// sheets, so it stays within 1e-9. It applies to the area and the moments
/// weighted by area only: signed integrals, as for the flux and the volume,
/// don't see a fold. The discrepancies of the rules keep their own limit.
const FOLD_BUDGET: f64 = 5e-10;

/// The work left for a face, and what its folds may have hidden so far.
struct Work {
    panels: usize,
    /// Panels that may still be split only to narrow down a fold's charge.
    folded: usize,
    charge: f64,
}

impl Work {
    const NEW: Self = Self {
        panels: MAX_PANELS,
        folded: 5_000,
        charge: 0.,
    };
}

pub(super) fn integrate<const N: usize>(
    surface: &Surface,
    f: impl Fn(V3, V3, V3) -> [f64; N],
) -> Option<[f64; N]> {
    let Surface::Freeform { surface: s, .. } = surface else {
        return None;
    };
    let (p, q) = (s.degree_u, s.degree_v);
    let mut total = [0.; N];
    let mut correction = [0.; N];
    let mut work = Work::NEW;
    let (min, max) = s.control_bounds();
    let scale = geom::dist(min, max).powi(2);
    let mut error = 0.;
    let mut area = 0.;
    for i in 0..s.control_points.len() - p {
        if s.knots_u[i + p] == s.knots_u[i + p + 1] {
            continue;
        }
        for j in 0..s.control_points[0].len() - q {
            if s.knots_v[j + q] == s.knots_v[j + q + 1] {
                continue;
            }
            let (origin, cell) = local_cell(s, i, j)?;
            let mut eval = SurfaceEvaluation::for_integral(&cell, true);
            let mut sample = |u, v| {
                spend_work()?;
                #[cfg(test)]
                INTEGRAND_EVALUATIONS.with(|n| n.set(n.get() + 1));
                let (pt, du, dv) = eval.value_and_partials(u, v);
                Some((
                    f(geom::add(pt, origin), du, dv),
                    geom::norm(geom::cross(du, dv)),
                ))
            };
            let order = if p == 1
                && q == 1
                && cell
                    .weights
                    .iter()
                    .flatten()
                    .all(|&w| w == cell.weights[0][0])
            {
                3
            } else {
                (2 * p.max(q)).max(10)
            };
            let u = graded(&cell.weights, true)?;
            let v = graded(&cell.weights, false)?;
            for us in u.windows(2) {
                for vs in v.windows(2) {
                    let panel = [us[0], vs[0], us[1] - us[0], vs[1] - vs[0]];
                    // On a graded panel the weights are nearly even, so its own
                    // coefficients survive round-off.
                    let normals = Normals::on_panel(&cell, panel)?;
                    let (value, residual, size) = refine(
                        &mut sample,
                        panel,
                        Some(&normals).filter(|n| !n.clear(panel)),
                        order,
                        0,
                        &mut work,
                        scale,
                    )?;
                    error += residual;
                    area += size;
                    for k in 0..N {
                        let term = value[k] - correction[k];
                        let sum = total[k] + term;
                        correction[k] = (sum - total[k]) - term;
                        total[k] = sum;
                    }
                }
            }
        }
    }
    (area.is_finite()
        && error <= 1e-11 * area
        && work.charge <= FOLD_BUDGET * area
        && total.iter().all(|v| v.is_finite()))
    .then_some(total)
}

// A rational concentration at an endpoint can be invisible to both rules.
// Resolve the scale of the weight change before testing convergence.
fn graded(weights: &[Vec<f64>], along_u: bool) -> Option<Vec<f64>> {
    let mut ratio = 1_f64;
    let lines = if along_u {
        weights[0].len()
    } else {
        weights.len()
    };
    let mut ranges = vec![(f64::INFINITY, 0_f64); lines];
    for (i, row) in weights.iter().enumerate() {
        for (j, &w) in row.iter().enumerate() {
            let (lo, hi) = &mut ranges[if along_u { j } else { i }];
            *lo = lo.min(w);
            *hi = hi.max(w);
        }
    }
    for (lo, hi) in ranges {
        ratio = ratio.max(hi / lo);
    }
    if ratio <= 16. {
        return Some(vec![0., 1.]);
    }
    let mut cuts = vec![0., 0.5, 1.];
    let mut d = 0.25;
    while d * ratio > 0.5 {
        if 1. - d == 1. {
            return None;
        }
        cuts.extend([d, 1. - d]);
        d *= 0.5;
    }
    cuts.sort_by(f64::total_cmp);
    Some(cuts)
}

fn nodes(order: usize) -> &'static [(f64, f64)] {
    const COUNT: usize = 2 * crate::nurbs::MAX_DEGREE + 2;
    static RULES: [OnceLock<Vec<(f64, f64)>>; COUNT] = [const { OnceLock::new() }; COUNT];
    RULES[order].get_or_init(|| gauss_legendre(order))
}

fn refine<const N: usize>(
    sample: &mut impl FnMut(f64, f64) -> Option<([f64; N], f64)>,
    [u, v, width, height]: [f64; 4],
    turning: Option<&Normals>,
    order: usize,
    depth: usize,
    work: &mut Work,
    scale: f64,
) -> Option<([f64; N], f64, f64)> {
    work.panels = work.panels.checked_sub(1)?;
    // Two different orders on the cell and its four children. Also
    // compare the first two area moments in each local parameter:
    // errors at opposite ends can cancel in the integral alone (#769).
    let h = width * 0.5;
    let g = height * 0.5;
    let mut rule = |a, b, offset: (f64, f64), factor: f64, n| {
        let mut sum = [0.; N];
        let mut moments = [0.; 5];
        for &(x, wx) in nodes(n) {
            for &(y, wy) in nodes(n) {
                let (z, size) = sample(a + factor * h * (1. + x), b + factor * g * (1. + y))?;
                let weight = wx * wy * (h * factor) * (g * factor);
                let (r, t) = (offset.0 + factor * x, offset.1 + factor * y);
                for (m, w) in moments.iter_mut().zip([1., r, r * r, t, t * t]) {
                    *m += weight * size * w;
                }
                for k in 0..N {
                    sum[k] += weight * z[k];
                }
            }
        }
        Some((sum, moments))
    };
    let coarse = rule(u, v, (0., 0.), 1., order)?;
    let quarters = [
        [u, v, h, g],
        [u + h, v, h, g],
        [u, v + g, h, g],
        [u + h, v + g, h, g],
    ];
    let mut fine = [0.; N];
    let mut moments = [0.; 5];
    for ([a, b, _, _], offset) in
        quarters
            .into_iter()
            .zip([(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)])
    {
        let part = rule(a, b, offset, 0.5, order + 1)?;
        for (x, y) in fine.iter_mut().zip(part.0) {
            *x += y;
        }
        for (x, y) in moments.iter_mut().zip(part.1) {
            *x += y;
        }
    }
    let area = moments[0];
    let mut error = moments
        .into_iter()
        .zip(coarse.1)
        .map(|(x, y)| (x - y).abs())
        .fold(0_f64, f64::max);
    for (&x, y) in fine.iter().zip(coarse.0) {
        if !(x - y).is_finite() {
            return None;
        }
        let relative = if x.abs() > area { area / x.abs() } else { 1. };
        error = error.max((x - y).abs() * relative);
    }
    // Two rules can agree on the same wrong side of a fold, so that has a
    // charge and a budget of its own.
    let [fold, rough] = turning.map_or([0.; 2], |n| {
        n.blind([u, v, width, height], nodes(order + 1))
    });
    // Below roundoff at the control net scale, stop subdividing, but
    // still charge every absolute discrepancy against the face.
    let enough = (2e-12 * area).max(f64::EPSILON * scale);
    if error <= enough && (fold <= FOLD_BUDGET / 1e-11 * enough || depth >= MAX_DEPTH) {
        work.charge += fold + rough;
        return Some((fine, error, area));
    }
    if turning.is_some() {
        work.folded = work.folded.checked_sub(1)?;
    }
    if depth >= MAX_DEPTH {
        return None;
    }
    let mut sum = [0.; N];
    let (mut residual, mut size) = (0., 0.);
    // Order three suffices on a flat bilinear element. A nearly
    // reversing normal needs a higher order even on the children,
    // otherwise splitting in both directions exhausts the panel limit.
    // Set a fold along one side apart in a strip. Quarters would need a row
    // of panels as small as its distance from the side.
    let strip = turning.and_then(|n| {
        let (a, b) = (0.125 * width, 0.125 * height);
        [
            [[u + a, v, width - a, height], [u, v, a, height]],
            [[u, v, width - a, height], [u + width - a, v, a, height]],
            [[u, v + b, width, height - b], [u, v, width, b]],
            [[u, v, width, height - b], [u, v + height - b, width, b]],
        ]
        .into_iter()
        .find(|&[rest, _]| n.clear(rest))
    });
    let (parts, depth) = match &strip {
        Some(parts) => (&parts[..], depth),
        None => (&quarters[..], depth + 1),
    };
    for &sub in parts {
        let turning = turning.filter(|n| !n.clear(sub));
        let part = refine(sample, sub, turning, order.max(10), depth, work, scale)?;
        for (x, y) in sum.iter_mut().zip(part.0) {
            *x += y;
        }
        residual += part.1;
        size += part.2;
    }
    Some((sum, residual, size))
}

impl Part {
    /// A clamped linear direction can close up in space. A sub-strip between
    /// two of its rows is itself a clamped patch, including across the join.
    /// Use row indices throughout: lifting a knot by a floating period and
    /// reducing it again need not recover even the same span.
    pub(super) fn seam_patch(
        &self,
        face: usize,
        local: Option<&Surface>,
    ) -> Option<(Surface, f64)> {
        let fc = &self.faces[face];
        let Surface::Freeform {
            kind: "BSPLINE",
            surface: s,
        } = &fc.surface
        else {
            return None;
        };
        let edges = &fc.loops[0].edges;
        let rows = &s.control_points;
        let n = rows.len() - 1;
        if s.degree_u != 1
            || edges.len() != 4
            || rows[0] != rows[n]
            || s.weights[0] != s.weights[n]
            || !eligible(s)
            || !edges
                .iter()
                .all(|&(e, _)| matches!(self.edges[e].curve, Curve::Line { .. }))
        {
            return None;
        }
        let vertex = |pt| {
            edges
                .iter()
                .any(|&(e, _)| self.edges[e].start == pt || self.edges[e].end == pt)
        };
        let mut ends = (0..n).filter(|&i| vertex(rows[i][0]) && vertex(rows[i][rows[i].len() - 1]));
        let (a, b) = (ends.next()?, ends.next()?);
        if ends.next().is_some() {
            return None;
        }
        let strip = |s: &NurbsSurface, from: usize, to: usize| {
            let count = (to + n - from) % n + 1;
            let indices = (0..count).map(|i| (from + i) % n);
            let knots = std::iter::once(0.)
                .chain((0..count).map(|i| i as f64))
                .chain(std::iter::once((count - 1) as f64))
                .collect();
            NurbsSurface::new(
                1,
                s.degree_v,
                indices
                    .clone()
                    .map(|i| s.control_points[i].clone())
                    .collect(),
                indices.map(|i| s.weights[i].clone()).collect(),
                knots,
                s.knots_v.clone(),
            )
        };
        let mut found = None;
        for (from, to) in [(a, b), (b, a)] {
            let patch = strip(s, from, to)?;
            if let Some(dir) = self.match_sides(&patch, edges, None, None, false, None) {
                if found.is_some() {
                    return None;
                }
                let surface = if let Some(Surface::Freeform { surface, .. }) = local {
                    strip(surface, from, to)?
                } else {
                    patch
                };
                found = Some((
                    Surface::Freeform {
                        surface: Box::new(surface),
                        kind: "BSPLINE",
                    },
                    dir,
                ));
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brep::{Face, Loop};
    use crate::nurbs::NurbsCurve;
    use crate::volume::tests::line_edge;

    fn trimmed_square(top: [f64; 2], bow: f64) -> Part {
        let knots = vec![0., 0., 1., 1.];
        let surface = NurbsSurface::new(
            1,
            1,
            [0., 1.].map(|x| vec![[x, 0., 1.], [x, 1., 1.]]).to_vec(),
            vec![vec![1.; 2]; 2],
            knots.clone(),
            knots,
        )
        .unwrap();
        assert!(!eligible(&surface));
        let corners = [
            [0., 0., 1.],
            [1., 0., 1.],
            [1., top[0], 1.],
            [0., top[1], 1.],
        ];
        let mut edges: Vec<_> = (0..4)
            .map(|i| {
                let next = (i + 1) % 4;
                line_edge(corners[i], corners[next], (i, next))
            })
            .collect();
        if bow != 0. {
            let curve = Curve::Nurbs(
                NurbsCurve::new(
                    2,
                    vec![corners[0], [0.5, bow, 1.], corners[1]],
                    vec![1.; 3],
                    vec![0., 0., 0., 1., 1., 1.],
                )
                .unwrap(),
            );
            let samples = crate::sampling::sample_edge(&curve, corners[0], corners[1], true, false);
            edges[0] = Edge::new(curve, corners[0], corners[1], (0, 1), true, samples);
        }
        let face = Face::new(
            Surface::Freeform {
                surface: Box::new(surface),
                kind: "BSPLINE",
            },
            vec![Loop::new((0..4).map(|i| (i, true)).collect())],
        );
        Part::new(vec![face], edges, vec![])
    }

    /// A cubic profile swept 30 mm along y, its two spline edges written as asked: the knots'
    /// range, and whether backwards.
    fn swept_sheet(inner: &[f64], range: (f64, f64), backward: [bool; 2]) -> Part {
        let mut profile = vec![[0., 20.], [10., 24.], [39., 25.], [40., 25.]];
        if !inner.is_empty() {
            profile.insert(2, [25., 27.]);
        }
        let knots: Vec<f64> = [&[0.; 4], inner, &[1.; 4]].concat();
        let n = profile.len();
        let row = |y: f64| profile.iter().map(|&[x, z]| [x, y, z]).collect::<Vec<V3>>();
        let surface = NurbsSurface::new(
            3,
            1,
            profile
                .iter()
                .map(|&[x, z]| vec![[x, 0., z], [x, 30., z]])
                .collect(),
            vec![vec![1.; 2]; n],
            knots.clone(),
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let spline = |y: f64, ids: (usize, usize), backward: bool| {
            let points = row(y);
            let (a, b) = (points[0], points[n - 1]);
            let (mut points, mut knots) = (points, knots.clone());
            if backward {
                points.reverse();
                knots.reverse();
                knots.iter_mut().for_each(|k| *k = 1. - *k);
            }
            let knots = knots
                .iter()
                .map(|k| range.0 + k * (range.1 - range.0))
                .collect();
            let curve = Curve::Nurbs(NurbsCurve::new(3, points, vec![1.; n], knots).unwrap());
            let samples = crate::sampling::sample_edge(&curve, a, b, !backward, false);
            Edge::new(curve, a, b, ids, !backward, samples)
        };
        let [a, b] = [row(0.)[0], row(0.)[n - 1]];
        let [d, c] = [row(30.)[0], row(30.)[n - 1]];
        let edges = vec![
            spline(0., (0, 1), backward[0]),
            line_edge(b, c, (1, 2)),
            spline(30., (3, 2), backward[1]),
            line_edge(d, a, (3, 0)),
        ];
        let face = Face::new(
            Surface::Freeform {
                surface: Box::new(surface),
                kind: "BSPLINE",
            },
            vec![Loop::new(vec![(0, true), (1, true), (2, false), (3, true)])],
        );
        Part::new(vec![face], edges, vec![])
    }

    /// The first match, then the last resort: rewritten sides are only known there.
    fn matched(part: &Part) -> Option<f64> {
        part.patch_direction(0, 0, None, None)
            .or_else(|| part.fallback_patch_direction(0))
    }

    #[test]
    fn a_rewritten_side_is_only_a_last_resort() {
        for (backward, first) in [(false, Some(1.)), (true, None)] {
            let part = swept_sheet(&[0.3], (0., 1.), [backward, false]);
            assert_eq!(part.patch_direction(0, 0, None, None), first);
            assert_eq!(part.fallback_patch_direction(0).is_some(), backward);
        }
    }

    /// A sheet with a very narrow knot span, *wide* along y, whose first edge the file writes as a
    /// curve of its own: cut into four pieces, each point *off* moves along y.
    fn sheet_with_an_edge_of_its_own(wide: f64, off: &dyn Fn(usize) -> f64) -> Part {
        let profile = [
            [0., 20.],
            [10., 24.],
            [25., 27.],
            [32., 26.],
            [39., 25.],
            [40., 25.],
        ];
        let knots = [&[0.; 4][..], &[0.3, 0.3 + 1e-8], &[1.; 4]].concat();
        let row = |y: f64| profile.map(|[x, z]| [x, y, z]).to_vec();
        let surface = NurbsSurface::new(
            3,
            1,
            profile
                .map(|[x, z]| vec![[x, 0., z], [x, wide, z]])
                .to_vec(),
            vec![vec![1.; 2]; 6],
            knots.clone(),
            vec![0., 0., 1., 1.],
        );
        let side = |y| NurbsCurve::new(3, row(y), vec![1.; 6], knots.clone()).unwrap();
        // Four pieces of the same curve, on knots of their own.
        let cuts = [0., 0.2, 0.3, 0.3 + 1e-8, 0.7, 1.];
        let mut points: Vec<V3> = vec![row(0.)[0]];
        for w in cuts.windows(2) {
            let piece = side(0.).bezier_on(w[0], w[1]);
            points.extend(piece[1..].iter().map(|h| [h[0], h[1], h[2]]));
        }
        let last = points.len() - 1;
        for (i, p) in points.iter_mut().enumerate().take(last).skip(1) {
            p[1] += off(i);
        }
        let own: Vec<f64> = (cuts.iter())
            .flat_map(|&k| vec![2. + 5. * k; if k == 0. || k == 1. { 4 } else { 3 }])
            .collect();
        let own = NurbsCurve::new(3, points, vec![1.; last + 1], own).unwrap();
        let spline = |c: NurbsCurve, y: f64, ids| {
            let (a, b) = (row(y)[0], row(y)[5]);
            let curve = Curve::Nurbs(c);
            let samples = crate::sampling::sample_edge(&curve, a, b, true, false);
            Edge::new(curve, a, b, ids, true, samples)
        };
        let ends = |i: usize| (row(0.)[i], row(wide)[i]);
        let edges = vec![
            spline(own, 0., (0, 1)),
            line_edge(ends(5).0, ends(5).1, (1, 2)),
            spline(side(wide), wide, (3, 2)),
            line_edge(ends(0).1, ends(0).0, (3, 0)),
        ];
        let face = Face::new(
            Surface::Freeform {
                surface: Box::new(surface.unwrap()),
                kind: "BSPLINE",
            },
            vec![Loop::new(vec![(0, true), (1, true), (2, false), (3, true)])],
        );
        Part::new(vec![face], edges, vec![])
    }

    #[test]
    fn an_edge_of_its_own_beside_a_side_counts_as_that_side() {
        // The curve is about 41 mm long.
        let length = 42.;
        let whole = |part: &Part| {
            let Surface::Freeform { surface, .. } = &part.faces[0].surface else {
                unreachable!()
            };
            surface.control_points[0][1][1]
        };
        for (wide, by) in [
            (30., 0.),
            (30., 2e-9),
            (30., -9e-9),
            (2., 9e-9),
            (0.5, 3e-9),
        ] {
            let part = sheet_with_an_edge_of_its_own(wide, &|_| by);
            assert_eq!(part.patch_direction(0, 0, None, None), None);
            let (dir, strip) = part.fallback_patch(0).unwrap();
            assert_eq!(dir, 1.);
            assert!(
                strip >= 0.9 * by.abs() * 40. && strip <= 1e-8 * length,
                "{wide} {by:e}: {strip:e}"
            );
            let area = part.face_mass(0).unwrap()[0];
            let want = sheet_with_an_edge_of_its_own(30., &|_| 0.)
                .face_mass(0)
                .unwrap()[0];
            let want = want * whole(&part) / 30.;
            assert!((area - want).abs() <= strip + 1e-12 * want, "{area} {want}");
        }
        // A strip that is too large a share of a narrow face.
        let part = sheet_with_an_edge_of_its_own(0.5, &|_| 9e-9);
        assert!(part.fallback_patch(0).is_some());
        assert_eq!(part.face_mass(0), None);
    }

    #[test]
    fn one_edge_of_its_own_a_face_and_with_equal_weights() {
        let spline = |part: &Part, e: usize| {
            let Curve::Nurbs(c) = &part.edges[e].curve else {
                unreachable!()
            };
            (
                c.control_points().to_vec(),
                c.weights().to_vec(),
                c.knots().to_vec(),
            )
        };
        let part = sheet_with_an_edge_of_its_own(30., &|_| 0.);
        assert!(part.fallback_patch(0).is_some());
        // The same for the side opposite.
        let mut both = part.fresh_copy();
        let (mut points, weights, knots) = spline(&part, 0);
        points.iter_mut().for_each(|p| p[1] = 30.);
        let curve = NurbsCurve::new(3, points, weights, knots).unwrap();
        both.edges[2].curve = Curve::Nurbs(curve);
        assert_eq!(both.fallback_patch(0), None);
        let mut other = both.fresh_copy();
        let (points, weights, knots) = spline(&sheet_with_an_edge_of_its_own(30., &|_| 0.), 2);
        let plain = NurbsCurve::new(3, points, weights, knots).unwrap();
        other.edges[0].curve = {
            let mut row = plain.control_points().to_vec();
            row.iter_mut().for_each(|p| p[1] = 0.);
            let c = NurbsCurve::new(3, row, plain.weights().to_vec(), plain.knots().to_vec());
            Curve::Nurbs(c.unwrap())
        };
        assert!(other.fallback_patch(0).is_some());
        // The bound holds for polynomials only.
        let mut heavy = part.fresh_copy();
        let (points, mut weights, knots) = spline(&part, 0);
        weights[5] += 1e-9;
        let curve = NurbsCurve::new(3, points, weights, knots).unwrap();
        heavy.edges[0].curve = Curve::Nurbs(curve);
        assert_eq!(heavy.fallback_patch(0), None);
    }

    /// The strip where the edge only slides along a bent side, and where it turns round a point.
    #[test]
    fn a_strip_counts_what_slides_and_what_turns() {
        let curve = |points: [V3; 4]| {
            let knots = [[0.; 4], [1.; 4]].concat();
            NurbsCurve::new(3, points.to_vec(), vec![1.; 4], knots).unwrap()
        };
        let strip =
            |s: [V3; 4], e: [V3; 4]| strip_piece(&curve(s), &curve(e), (0., 0.), (1., 1.)).1;
        // It rises 0.75 of 0.4 and comes down again, and the edge lies 1e-3 further along: every
        // bit of the way up and down sweeps 1e-3 wide.
        let bent = [[0.; 3], [1., 0.4, 0.], [2., 0.4, 0.], [3., 0., 0.]];
        let along = bent.map(|p| [p[0] + 1e-3, p[1], p[2]]);
        assert!(strip(bent, along) >= 2. * 0.75 * 0.4 * 1e-3);
        // Hardly any side, and an edge 1e-3 off that turns a quarter round it.
        let short = [0., 1., 2., 3.].map(|x| [x * 1e-9, 0., 0.]);
        let off = [[1., 0.], [2. / 3., 1. / 3.], [1. / 3., 2. / 3.], [0., 1.]];
        let round = [0, 1, 2, 3].map(|i| [short[i][0], 1e-3 * off[i][0], 1e-3 * off[i][1]]);
        assert!(strip(short, round) >= 0.5e-6);
    }

    /// It takes far too many pieces to show it: no answer, and soon.
    #[test]
    fn an_edge_just_at_the_limit_is_given_up() {
        let part = sheet_with_an_edge_of_its_own(30., &|_| 0.999_999e-8);
        assert_eq!(part.fallback_patch(0), None);
    }

    #[test]
    fn an_edge_that_leaves_its_side_is_not_that_side() {
        // Just past the limit all along, and beside it but for one place in the middle.
        let far = |i: usize| if i == 7 { 1e-6 } else { 0. };
        let all: [&dyn Fn(usize) -> f64; 3] = [&|_| 1.1e-8, &|_| -1.1e-8, &far];
        for off in all {
            let part = sheet_with_an_edge_of_its_own(30., off);
            assert_eq!(part.fallback_patch(0), None);
        }
        // One that runs back a little on the very same line.
        let mut part = sheet_with_an_edge_of_its_own(30., &|_| 0.);
        let Curve::Nurbs(c) = &part.edges[0].curve else {
            unreachable!()
        };
        let (lo, hi) = c.domain();
        let at = |t: f64| lo + t * (hi - lo);
        let mut points: Vec<V3> = vec![c.control_points()[0]];
        let cuts: [f64; 8] = [0., 0.2, 0.3, 0.3 + 1e-8, 0.6, 0.5, 0.7, 1.];
        for w in cuts.windows(2) {
            let (a, b) = (at(w[0].min(w[1])), at(w[0].max(w[1])));
            let mut piece: Vec<V3> = (c.bezier_on(a, b).iter())
                .map(|h| [h[0], h[1], h[2]])
                .collect();
            if w[1] < w[0] {
                piece.reverse();
            }
            points.extend(&piece[1..]);
        }
        let n = cuts.len() - 1;
        let knots = (0..=n)
            .flat_map(|i| vec![i as f64; if i == 0 || i == n { 4 } else { 3 }])
            .collect();
        let count = points.len();
        let back = NurbsCurve::new(3, points, vec![1.; count], knots).unwrap();
        part.edges[0].curve = Curve::Nurbs(back);
        assert_eq!(part.fallback_patch(0), None);
    }

    #[test]
    fn a_side_stored_backwards_or_over_another_range_is_the_same_side() {
        for inner in [&[][..], &[0.3]] {
            let want = swept_sheet(inner, (0., 1.), [false; 2])
                .face_mass(0)
                .unwrap();
            if inner.is_empty() {
                // The block under the sheet holds 28,017 mm3 exactly. Three times that is the
                // flux through all its faces: 30,000 through the end, 28,017 through a side.
                assert!((want[1] - 26_034.).abs() < 1e-8, "{want:?}");
            }
            for range in [(0., 1.), (2., 5.), (-0.7, -0.1), (1e3, 1e3 + 0.3)] {
                for backward in [[false; 2], [true, false], [false, true], [true; 2]] {
                    let part = swept_sheet(inner, range, backward);
                    assert_eq!(matched(&part), Some(1.));
                    let got = part.face_mass(0);
                    let near = |got: [f64; 2]| {
                        (0..2).all(|k| (got[k] - want[k]).abs() <= 1e-12 * want[k].abs())
                    };
                    assert!(got.is_some_and(near), "{range:?} {backward:?} {got:?}");
                }
            }
        }
    }

    #[test]
    fn a_closed_rim_stored_backwards_still_tells_its_direction() {
        let rim: Vec<V3> = vec![
            [10., 0., 0.],
            [12., 9., 0.],
            [-9., 11., 0.],
            [-11., -8., 0.],
            [10., 0., 0.],
        ];
        let knots = vec![0., 0., 0., 0.3, 0.6, 1., 1., 1.];
        let surface = NurbsSurface::new(
            2,
            1,
            rim.iter()
                .map(|&[x, y, _]| vec![[x, y, 0.], [x, y, 5.]])
                .collect(),
            vec![vec![1.; 2]; 5],
            knots.clone(),
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        for backward in [false, true] {
            let (mut points, mut knots) = (rim.clone(), knots.clone());
            if backward {
                points.reverse();
                knots.reverse();
                knots.iter_mut().for_each(|k| *k = 1. - *k);
            }
            let curve = Curve::Nurbs(NurbsCurve::new(2, points, vec![1.; 5], knots).unwrap());
            for sense in [true, false] {
                let samples = crate::sampling::sample_edge(&curve, rim[0], rim[0], sense, true);
                let edge = Edge::new(curve.clone(), rim[0], rim[0], (0, 0), sense, samples);
                // The edge runs along the side if its sense undoes the way it is stored.
                for ascending in [true, false] {
                    let along = (sense != backward) == ascending;
                    assert_eq!(
                        spatial_side(&surface, 0, &edge, ascending, 0., true, true),
                        along
                    );
                }
            }
        }
    }

    #[test]
    fn a_side_that_differs_in_the_last_digits_is_the_same_side() {
        let moved = |by: f64, weight: f64| {
            let mut part = swept_sheet(&[0.3], (0., 1.), [false; 2]);
            let Curve::Nurbs(c) = &part.edges[0].curve else {
                unreachable!()
            };
            // The largest coordinate is 40. The first pole has x = y = 0.
            let mut points = c.control_points().to_vec();
            let n = points.len();
            points.iter_mut().for_each(|p| p[1] += by);
            let mut weights = vec![1.; n];
            weights[1] += weight;
            let curve = NurbsCurve::new(3, points, weights, c.knots().to_vec()).unwrap();
            part.edges[0].curve = Curve::Nurbs(curve);
            part
        };
        let want = moved(0., 0.).face_mass(0).unwrap();
        for (by, weight) in [(8e-15, 0.), (-1e-13, 0.), (0., 4e-16), (1e-13, -4e-16)] {
            let part = moved(by, weight);
            // The first match is as strict as ever.
            assert_eq!(part.patch_direction(0, 0, None, None), None);
            assert_eq!(
                part.fallback_patch_direction(0),
                Some(1.),
                "{by:e} {weight:e}"
            );
            let got = part.face_mass(0).unwrap();
            assert!(
                (0..2).all(|k| (got[k] / want[k] - 1.).abs() < 1e-12),
                "{got:?}"
            );
        }
        for (by, weight) in [(3e-13, 0.), (1e-9, 0.), (0., 1e-13)] {
            assert_eq!(
                moved(by, weight).fallback_patch_direction(0),
                None,
                "{by:e} {weight:e}"
            );
        }
    }

    #[test]
    fn a_side_with_other_knots_or_poles_is_not_the_same_side() {
        // Backwards with the knot where it stood: another curve on the same poles.
        assert!(!same_knots(
            &[0., 0., 0.3, 1., 1.],
            &[0., 0., 0.3, 1., 1.],
            true
        ));
        assert!(!same_knots(
            &[2., 2., 2.9 + 1e-9, 5., 5.],
            &[0., 0., 0.3, 1., 1.],
            false
        ));
        assert!(!same_knots(
            &[0., 0., 1., 1.],
            &[0., 0., 0.3, 1., 1.],
            false
        ));
        for backward in [false, true] {
            let mut part = swept_sheet(&[], (0., 1.), [backward, false]);
            let Curve::Nurbs(c) = &part.edges[0].curve else {
                unreachable!()
            };
            let mut points = c.control_points().to_vec();
            points[1][2] += 1e-9;
            let curve = NurbsCurve::new(3, points, vec![1.; 4], c.knots().to_vec()).unwrap();
            part.edges[0].curve = Curve::Nurbs(curve);
            assert_eq!(matched(&part), None);
        }
    }

    // Exercise the proof directly even if the general integration succeeds.
    fn check_trim(top: [f64; 2], bow: f64, area: f64) {
        let part = trimmed_square(top, bow);
        assert_eq!(part.fallback_patch_direction(0), None);
        let [a, flux] = part.face_mass(0).unwrap();
        assert!((a - area).abs() < 1e-12 && (flux - area).abs() < 1e-12);
    }

    #[test]
    fn a_line_on_its_side_stops_short_of_the_corner() {
        let mut part = trimmed_square([1., 1.], 0.);
        assert_eq!(part.fallback_patch_direction(0), Some(1.));
        // Leave the other three sides untouched, including the next start.
        part.edges[0] = line_edge([0., 0., 1.], [0.75, 0., 1.], (0, 1));
        assert_eq!(part.fallback_patch_direction(0), None);
    }

    #[test]
    fn a_trim_uses_only_part_of_the_exact_side_spline() {
        let mut part = trimmed_square([1., 1.], 0.375);
        let edge = &part.edges[0];
        let Curve::Nurbs(c) = &edge.curve else {
            unreachable!()
        };
        // Give the patch the edge's own curved control row. Only the
        // exact-spline branch can match this side, even before shortening.
        let rows = c
            .control_points()
            .iter()
            .map(|&p| vec![p, [p[0], 1., 1.]])
            .collect();
        part.faces[0].surface = Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(
                NurbsSurface::new(
                    2,
                    1,
                    rows,
                    vec![vec![1.; 2]; 3],
                    c.knots().to_vec(),
                    vec![0., 0., 1., 1.],
                )
                .unwrap(),
            ),
        };
        assert_eq!(part.fallback_patch_direction(0), Some(1.));
        let edge = &mut part.edges[0];
        edge.end = edge.curve.value(0.75);
        edge.samples = crate::sampling::sample_edge(&edge.curve, edge.start, edge.end, true, false);
        assert_eq!(part.fallback_patch_direction(0), None);
    }

    #[test]
    fn a_short_rectangle_is_not_a_whole_patch() {
        check_trim([0.75, 0.75], 0., 0.75);
    }

    #[test]
    fn a_diagonal_cuts_off_a_corner() {
        check_trim([0.5, 1.], 0., 0.75);
    }

    #[test]
    fn a_bowed_edge_visits_both_corners_but_leaves_the_side() {
        check_trim([1., 1.], 0.375, 0.875);
    }
}
