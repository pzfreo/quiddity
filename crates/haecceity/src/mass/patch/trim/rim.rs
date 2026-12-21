//! On a strip with independently fitted spatial edges, the file's
//! local pcurves can supply the inverse that a corner projection cannot.
//! Check the rim lifts against the 3D masters on every span.
use super::*;
use crate::nurbs::NurbsCurve;

#[derive(Default)]
pub(super) struct Rim {
    pub(super) paths: Vec<(Curve, f64, f64)>,
    discrepancy: f64,
}

// As in boundary_projection, require disjoint cones of forward differences.
// With rational weights first fix v and collapse each row to one point.
// Clearing the two denominators of an adjacent difference gives products
// N_j(v) N_k(v). Combine the (j,k) and (k,j) terms. Only overlapping bases
// contribute. Repeat with u fixed. Each rational curve is then monotone
// in its cone (positive weights preserve the order of scalar controls).
pub(super) fn single_sheet(s: &NurbsSurface) -> Option<()> {
    let rows = &s.control_points;
    let (n, m) = (rows.len(), rows[0].len());
    let o = rows[0][0];
    let x = geom::unit(geom::sub(rows[n - 1][0], o))?;
    let y = geom::unit(geom::sub(rows[0][m - 1], o))?;
    for (along, across, p, axis, other, swap) in [
        (n, m, s.degree_v, x, y, false),
        (m, n, s.degree_u, y, x, true),
    ] {
        let at = |i: usize, j: usize| {
            let (r, c) = if swap { (j, i) } else { (i, j) };
            (rows[r][c], s.weights[r][c])
        };
        for i in 1..along {
            let delta = |j, k| {
                let (a, w) = at(i - 1, j);
                let (b, z) = at(i, k);
                geom::scale(geom::sub(b, a), w * z)
            };
            for j in 0..across {
                for k in j..(j + p + 1).min(across) {
                    let d = geom::add(delta(j, k), delta(k, j));
                    (geom::dot(d, axis) > geom::dot(d, other).abs()).then_some(())?;
                }
            }
        }
    }
    Some(())
}

// A clamped polynomial edge may end a few ulps short of its natural
// domain. Do not extend a sub-arc across a knot or a long excursion.
fn complete(c: &NurbsCurve, (a, b): (f64, f64), tol: f64) -> bool {
    let (lo, hi) = c.domain();
    let k = c.knots();
    let short = |x, y| x == y || (y - x <= 1e-12 * (hi - lo) && polygon_length(c, x, y) <= tol);
    lo <= a
        && a < b
        && b <= hi
        && a <= k[c.degree() + 1]
        && b >= k[c.control_points().len() - 1]
        && short(lo, a)
        && short(b, hi)
}

fn polygon_length(c: &NurbsCurve, x: f64, y: f64) -> f64 {
    c.bezier_on(x, y)
        .windows(2)
        .map(|w| geom::dist(point(w[0]), point(w[1])))
        .sum()
}

fn polynomial(c: &NurbsCurve) -> bool {
    c.degree() <= 3
        && !c.is_closed()
        && clamped(c.knots(), c.degree())
        && c.weights().iter().all(|&w| w == c.weights()[0])
}

fn check_lift(s: &NurbsSurface, pc: &Curve, c: &NurbsCurve, tolerance: f64) -> Option<f64> {
    let (a, b) = c.domain();
    let (u0, u1, v0, v1) = s.domain();
    let mut knots = c.breaks();
    let degree = match pc {
        // Identity along u: every surface break is a parameter cut.
        Curve::Line { origin, dir }
            if *dir == [1., 0., 0.]
                && origin[0] == 0.
                && (origin[1] == v0 || origin[1] == v1)
                && a == u0
                && b <= u1
                && u1 - b <= 1e-12 * (u1 - u0) =>
        {
            knots.extend(breaks(&s.knots_u, s.degree_u));
            s.degree_u
        }
        // One transverse span on the surface. The convex hull of the
        // pcurve must stay at one end, clear of every interior u knot.
        Curve::Nurbs(n) if polynomial(n) && n.domain() == (a, b) => {
            let pts = n.control_points();
            let u = pts[0][0];
            let end_span = if u == u0 {
                s.knots_u[s.degree_u + 1] - u0
            } else {
                u1 - s.knots_u[s.control_points.len() - 1]
            };
            let tol = (1e-12 * (u1 - u0)).min(1e-6 * end_span);
            if (u != u0 && !(u <= u1 && u1 - u <= tol))
                || pts[0][1] != v0
                || pts.last()?[1] != v1
                || pts.last()?[0] != u
                || !pts.windows(2).all(|w| w[0][1] < w[1][1])
                || !pts.iter().all(|p| (p[0] - u).abs() <= tol)
            {
                return None;
            }
            knots.extend(n.breaks());
            n.degree() * (s.degree_u + s.degree_v)
        }
        _ => return None,
    };
    lift_error(s, pc, c, tolerance, knots, degree)
}

fn lift_error(
    s: &NurbsSurface,
    pc: &Curve,
    c: &NurbsCurve,
    tolerance: f64,
    mut knots: Vec<f64>,
    degree: usize,
) -> Option<f64> {
    let (a, b) = c.domain();
    knots.retain(|&x| x >= a && x <= b);
    knots.sort_by(f64::total_cmp);
    knots.dedup();
    // On each cell, clearing the surface denominator gives a polynomial
    // of degree at most degree + c.degree(). Oversample Chebyshev extrema
    // and charge disagreement locally, before summing over spans.
    let count = 2 * (degree + c.degree());
    let mut discrepancy = 0.;
    for pair in knots.windows(2) {
        let (x, y) = (pair[0], pair[1]);
        let mut previous = f64::NEG_INFINITY;
        let mut deviation = 0_f64;
        for i in 0..=count {
            let r = 0.5 * (1. - (std::f64::consts::PI * i as f64 / count as f64).cos());
            let t = if i == count { y } else { (y - x).mul_add(r, x) };
            spend_work()?;
            let q = pc.value(t);
            let d = geom::dist(s.value(q[0], q[1]), c.value(t));
            if !(t > previous && d <= tolerance) {
                return None;
            }
            previous = t;
            deviation = deviation.max(d);
        }
        discrepancy += polygon_length(c, x, y) * deviation;
    }
    Some(discrepancy)
}

impl Rim {
    // Leave room for interpolation between the doubled Chebyshev nodes
    // and the factor of two allowed in the surface weights. Compare this
    // strip estimate with the area actually measured, even on thin faces.
    pub(super) fn agrees(&self, area: f64) -> bool {
        4. * self.discrepancy <= 1e-10 * area.abs()
    }

    // Two closed rims may each be split at unrelated vertices. The seam
    // occurs twice with opposite senses, so its spatial path cancels.
    // Require identical end columns and one uninterrupted traversal of
    // each rim, checking every segment against its own spatial master.
    fn segmented(part: &Part, face: usize, s: &NurbsSurface, tolerance: f64) -> Option<Self> {
        let edges = &part.faces[face].loops[0].edges;
        let rows = &s.control_points;
        if rows.first() != rows.last() || s.weights.first() != s.weights.last() {
            return None;
        }
        let (u0, u1, v0, v1) = s.domain();
        let mut uses = std::collections::BTreeSet::new();
        let &(seam, _) = edges.iter().find(|&&(e, _)| !uses.insert(e))?;
        if !edges.contains(&(seam, true)) || !edges.contains(&(seam, false)) {
            return None;
        }
        let mut rim = Self::default();
        let mut direction = None;
        let mut joins = 0;
        for &(e, forward) in edges {
            let edge = &part.edges[e];
            if part.measure_trims.contains_key(&e) || edge.is_closed() {
                return None;
            }
            if e == seam {
                joins += 1;
                // Fill in the cut in parameter space after reading the rim direction.
                continue;
            }
            let Curve::Nurbs(c) = &edge.curve else {
                return None;
            };
            let mut choices = part.file_pcurves(face).iter().filter(|(id, _)| *id == e);
            let pc = preferred::raw_param_curve(&choices.next()?.1)?;
            let Curve::Line { origin, dir } = pc else {
                return None;
            };
            let (a, b) = c.domain();
            let order = |sense| if sense { (a, b) } else { (b, a) };
            let (x, y) = order(edge.same_sense);
            if choices.next().is_some()
                || !polynomial(c)
                || part.edge_interval(e) != (x, y)
                || dir != [1., 0., 0.]
                || origin[0] != 0.
                || (origin[1] != v0 && origin[1] != v1)
                || a < u0
                || b > u1
                || geom::dist(c.value(x), edge.start) > tolerance
                || geom::dist(c.value(y), edge.end) > tolerance
            {
                return None;
            }
            let (a, b) = order(forward == edge.same_sense);
            let positive = (a < b) == (origin[1] == v0);
            if *direction.get_or_insert(positive) != positive {
                return None;
            }
            let mut knots = c.breaks();
            knots.extend(breaks(&s.knots_u, s.degree_u));
            rim.discrepancy += lift_error(s, &pc, c, tolerance, knots, s.degree_u)?;
            rim.paths.push((pc, a, b));
        }
        if joins != 2 {
            return None;
        }
        for (i, &(e, forward)) in edges.iter().enumerate() {
            if e == seam {
                let edge = &part.edges[e];
                let (p, q) = if forward {
                    (edge.start, edge.end)
                } else {
                    (edge.end, edge.start)
                };
                let ends = (rows[0][0], rows[0][s.degree_v]);
                let up = (p, q) == ends;
                if !up && (q, p) != ends {
                    return None;
                }
                let u = if up == direction? { u1 } else { u0 };
                let (a, b) = if up { (v0, v1) } else { (v1, v0) };
                rim.paths.insert(
                    i,
                    (
                        Curve::Line {
                            origin: [u, 0., 0.],
                            dir: [0., 1., 0.],
                        },
                        a,
                        b,
                    ),
                );
            }
        }
        rim.joined()
    }

    fn joined(self) -> Option<Self> {
        for i in 0..self.paths.len() {
            let (c, _, b) = &self.paths[i];
            let (d, a, _) = &self.paths[(i + 1) % self.paths.len()];
            if c.value(*b) != d.value(*a) {
                return None;
            }
        }
        Some(self)
    }

    pub(super) fn checked(part: &Part, face: usize, s: &NurbsSurface) -> Option<Self> {
        let fc = &part.faces[face];
        if fc.loops.len() != 1
            || s.control_points[0].len() != s.degree_v + 1
            || s.degree_u > 3
            || s.degree_v > 3
        {
            return None;
        }
        let min = s.weights.iter().flatten().copied().reduce(f64::min)?;
        if !(min > 0. && s.weights.iter().flatten().all(|&w| w <= 2. * min)) {
            return None;
        }
        let (lo, hi) = s.control_bounds();
        let tolerance = part.file_uncertainty()?.min(1e-10 * geom::dist(lo, hi));
        let (u, v) = closed_spans(&fc.surface);
        if v.is_finite() {
            return None;
        }
        if u.is_finite() {
            return Self::segmented(part, face, s, tolerance);
        }
        if fc.loops[0].edges.len() != 4 || part.file_pcurves(face).len() != 4 {
            return None;
        }
        single_sheet(s)?;
        let mut rim = Self::default();
        let edges = &fc.loops[0].edges;
        for (i, &(e, forward)) in edges.iter().enumerate() {
            if part.measure_trims.contains_key(&e) || edges[..i].iter().any(|&(prev, _)| prev == e)
            {
                return None;
            }
            let mut choices = part.file_pcurves(face).iter().filter(|(id, _)| *id == e);
            let pc = preferred::raw_param_curve(&choices.next()?.1)?;
            let edge = &part.edges[e];
            let Curve::Nurbs(c) = &edge.curve else {
                return None;
            };
            if choices.next().is_some() || edge.is_closed() || !polynomial(c) {
                return None;
            }
            let (a, b) = c.domain();
            let (x, y) = part.edge_interval(e);
            let (start, end, interval) = if edge.same_sense {
                (edge.start, edge.end, (x, y))
            } else {
                (edge.end, edge.start, (y, x))
            };
            if !(geom::dist(c.value(a), start) <= tolerance
                && geom::dist(c.value(b), end) <= tolerance
                && complete(c, interval, tolerance))
            {
                return None;
            }
            rim.discrepancy += check_lift(s, &pc, c, tolerance)?;
            let (a, b) = if forward == edge.same_sense {
                (a, b)
            } else {
                (b, a)
            };
            rim.paths.push((pc, a, b));
        }
        rim.joined()
    }
}
