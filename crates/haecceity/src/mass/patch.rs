//! A complete clamped patch needs no inversion or Green primitive (#764).
//! Establish coverage from the curves themselves before using the knot grid.
//! In particular, four corner vertices or samples on four sides aren't enough.
use super::*;
use crate::brep::Edge;
use crate::nurbs::{NurbsSurface, SurfaceEvaluation};

fn clamped(k: &[f64], p: usize) -> bool {
    let n = k.len() - p - 1;
    p > 0 && k[0] == k[p] && k[n] == k[n + p] && (1..n).all(|i| k[i] < k[i + p])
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

fn spatial_side(s: &NurbsSurface, side: usize, edge: &Edge, ascending: bool, gap: f64) -> bool {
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
    if a == b {
        return false;
    }
    if let Curve::Nurbs(c) = &edge.curve {
        if !clamped(c.knots(), c.degree()) || c.is_closed() {
            return false;
        }
        // A rational endpoint evaluated as (w P)/w can differ from P by an ulp.
        let (lo, hi) = c.domain();
        if (start == a || start == c.value(lo))
            && (end == b || end == c.value(hi))
            && c.degree() == p
            && c.knots() == k
            && (0..count).all(|i| {
                let (u, v) = at(i);
                c.control_points()[i] == point(i) && c.weights()[i] == s.weights[u][v]
            })
        {
            return true;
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
                            spatial_side(s, side, &self.edges[e], (dir == (side == 1)) == fwd, 0.)
                        }) {
                            return Some(if dir { 1. } else { -1. });
                        }
                    }
                }
            }
        }
        if edges.len() != 4 || paths.is_some_and(|p| p.len() < 4) || !eligible(s) {
            return None;
        }
        self.match_sides(s, edges, boundary, paths)
    }

    fn match_sides(
        &self,
        s: &NurbsSurface,
        edges: &[(usize, bool)],
        boundary: Option<&DeclaredBoundary>,
        paths: Option<&[(Curve, f64, f64)]>,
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
                    )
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

pub(super) fn integrate<const N: usize>(
    surface: &Surface,
    f: impl Fn(V3, V3, V3) -> [f64; N],
) -> Option<[f64; N]> {
    integrate_cells(surface, None, f)
}

pub(super) fn integrate_cells<const N: usize>(
    surface: &Surface,
    cap: Option<&Cap>,
    f: impl Fn(V3, V3, V3) -> [f64; N],
) -> Option<[f64; N]> {
    let Surface::Freeform { surface: s, .. } = surface else {
        return None;
    };
    let (p, q) = (s.degree_u, s.degree_v);
    let mut total = [0.; N];
    let mut correction = [0.; N];
    let mut remaining = MAX_PANELS;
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
            let mut eval = SurfaceEvaluation::for_integral(&cell, true);
            let (u0, u1) = (s.knots_u[i + p], s.knots_u[i + p + 1]);
            let (v0, v1) = (s.knots_v[j + q], s.knots_v[j + q + 1]);
            let mut sample = |u, v| {
                // For a trimmed cell map [0,1] onto its occupied height.
                // The shear contributes a multiple of dv to du and drops
                // out of every cross product. Only the height scales it.
                let height = cap.map_or(1., |c| c.height(u0 + u * (u1 - u0), v0, v1));
                spend_work()?;
                #[cfg(test)]
                INTEGRAND_EVALUATIONS.with(|n| n.set(n.get() + 1));
                let (pt, du, dv) = eval.value_and_partials(u, v * height);
                let dv = geom::scale(dv, height);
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
            let mut u = graded(&cell.weights, true)?;
            if let Some(c) = cap {
                u.extend(
                    c.cuts
                        .iter()
                        .filter(|&&x| x > u0 && x < u1)
                        .map(|x| (x - u0) / (u1 - u0)),
                );
                u.sort_by(f64::total_cmp);
                u.dedup();
            }
            let v = graded(&cell.weights, false)?;
            for us in u.windows(2) {
                for vs in v.windows(2) {
                    let (value, residual, size) = refine(
                        &mut sample,
                        [us[0], vs[0], us[1] - us[0], vs[1] - vs[0]],
                        order,
                        0,
                        &mut remaining,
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
    (area.is_finite() && error <= 1e-11 * area && total.iter().all(|v| v.is_finite()))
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
    order: usize,
    depth: usize,
    remaining: &mut usize,
    scale: f64,
) -> Option<([f64; N], f64, f64)> {
    *remaining = remaining.checked_sub(1)?;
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
    // Below roundoff at the control net scale, stop subdividing, but
    // still charge every absolute discrepancy against the face.
    if error <= (2e-12 * area).max(f64::EPSILON * scale) {
        return Some((fine, error, area));
    }
    if depth >= MAX_DEPTH {
        return None;
    }
    let mut sum = [0.; N];
    let (mut residual, mut size) = (0., 0.);
    // Order three suffices on a flat bilinear element. A nearly
    // reversing normal needs a higher order even on the children,
    // otherwise splitting in both directions exhausts the panel limit.
    for sub in quarters {
        let part = refine(sample, sub, order.max(10), depth + 1, remaining, scale)?;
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
            if let Some(dir) = self.match_sides(&patch, edges, None, None) {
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

/// A trim running from left to right with a quadratic upper boundary.
/// Store v relative to its lower limit to retain the clearance at knots.
pub(super) struct Cap {
    cuts: Vec<f64>,
    u0: f64,
    width: f64,
    v0: f64,
    polynomial: [f64; 3],
}
impl Cap {
    fn height(&self, u: f64, lo: f64, hi: f64) -> f64 {
        let t = (u - self.u0) / self.width;
        let [a, b, c] = self.polynomial;
        let delta = c.mul_add(t, b).mul_add(t, a - (lo - self.v0));
        (delta / (hi - lo)).clamp(0., 1.)
    }
}

impl Part {
    /// A quadratic edge on a polynomial height field can enter and leave
    /// a band between two samples. Prove the projection from the control
    /// net, then split at both roots, including a turn within a single cell.
    pub(super) fn graph_cap(&self, face: usize) -> Option<(Cap, f64)> {
        let fc = &self.faces[face];
        let Surface::Freeform {
            surface: s,
            kind: "BSPLINE",
        } = &fc.surface
        else {
            return None;
        };
        let edges = &fc.loops[0].edges;
        if edges.len() != 4 {
            return None;
        }
        let index = edges
            .iter()
            .position(|&(e, _)| matches!(self.edges[e].curve, Curve::Nurbs(_)))?;
        let (e, fwd) = edges[index];
        let edge = &self.edges[e];
        let Curve::Nurbs(c) = &edge.curve else {
            return None;
        };
        if c.degree() != 2
            || c.control_points().len() != 3
            || !clamped(c.knots(), 2)
            || !eligible(s)
            || !c.weights().iter().all(|&w| w == c.weights()[0])
            || !s.weights.iter().flatten().all(|&w| w == s.weights[0][0])
        {
            return None;
        }
        let (u0, u1, v0, v1) = s.domain();
        let p = s.control_points[0][0];
        let axis = |q, k: &[f64], d: usize| {
            let a = geom::sub(q, p);
            geom::scale(a, (k[d + 1] - k[d]) / (d as f64 * geom::dot(a, a)))
        };
        let u = axis(s.control_points[1][0], &s.knots_u, s.degree_u);
        let v = axis(s.control_points[0][1], &s.knots_v, s.degree_v);
        let project = |q| [geom::dot(geom::sub(q, p), u), geom::dot(geom::sub(q, p), v)];
        let greville = |k: &[f64], d: usize, i: usize| {
            k[i + 1..=i + d].iter().map(|x| x - k[d]).sum::<f64>() / d as f64
        };
        for (i, row) in s.control_points.iter().enumerate() {
            for (j, &q) in row.iter().enumerate() {
                let [a, b] = project(q);
                if !((a - greville(&s.knots_u, s.degree_u, i)).abs() <= 1e-12 * (u1 - u0)
                    && (b - greville(&s.knots_v, s.degree_v, j)).abs() <= 1e-12 * (v1 - v0))
                {
                    return None;
                }
            }
        }
        // The projected u must be affine along the whole edge. The other
        // three edges run along the bottom and up the two sides.
        let width = u1 - u0;
        let controls = c.control_points();
        let forward = project(controls[0])[0] < project(controls[2])[0];
        let at = |i: usize| controls[if forward { i } else { 2 - i }];
        let dir = if (edge.start, edge.end) == (at(0), at(2)) {
            !fwd
        } else if (edge.start, edge.end) == (at(2), at(0)) {
            fwd
        } else {
            return None;
        };
        let step = if dir { 1 } else { 3 };
        let mut heights = [0.; 3];
        for (i, y) in heights.iter_mut().enumerate() {
            let [x, h] = project(at(i));
            if (x - width * i as f64 * 0.5).abs() > 1e-13 * width {
                return None;
            }
            *y = h;
        }
        let [a, b, d] = heights;
        let (linear, square) = (2. * (b - a), a - 2. * b + d);
        let turn = -linear / (2. * square);
        if !(turn > 0. && turn < 1.) {
            return None;
        }
        let mut cuts = breaks(&s.knots_u, s.degree_u);
        cuts.push(u0 + turn * width);
        let spans = breaks(&s.knots_v, s.degree_v);
        let mut returns = false;
        for &knot in &spans[1..spans.len() - 1] {
            let roots = crate::poly::roots(&[a - (knot - v0), linear, square], 0., 1.);
            returns |= roots.len() == 2;
            cuts.extend(roots.iter().map(|r| u0 + r.x * width));
        }
        if !returns || cuts.len() > MAX_PANELS {
            return None;
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        let (e, f) = edges[(index + 2) % 4];
        if !spatial_side(s, 0, &self.edges[e], dir == f, 0.) {
            return None;
        }
        let (min, max) = s.control_bounds();
        let tol = 1e-12 * geom::dist(min, max);
        for (side, x, h, top, row) in [
            (1, u0, a, at(0), 0),
            (3, u1, d, at(2), s.control_points.len() - 1),
        ] {
            let (e, f) = edges[(index + step * side) % 4];
            let edge = &self.edges[e];
            let bottom = s.control_points[row][0];
            let (from, to) = if (dir == (side == 1)) == f {
                (top, bottom)
            } else {
                (bottom, top)
            };
            let Curve::Line { origin, dir } = edge.curve else {
                return None;
            };
            if !(h > 0.
                && h <= v1 - v0
                && edge.start == from
                && edge.end == to
                && [from, to]
                    .iter()
                    .all(|&q| geom::norm(geom::cross(geom::sub(q, origin), dir)) <= tol))
            {
                return None;
            }
            // Each piece is polynomial of degree q. Verify the lift of
            // the straight segment on every piece it actually occupies.
            for pair in spans.windows(2).take_while(|w| w[0] < v0 + h) {
                for i in 0..=s.degree_v {
                    spend_work()?;
                    let y =
                        pair[0] + (pair[1].min(v0 + h) - pair[0]) * (i as f64 / s.degree_v as f64);
                    let point =
                        geom::add(bottom, geom::scale(geom::sub(top, bottom), (y - v0) / h));
                    if geom::dist(s.value(x, y), point) > tol {
                        return None;
                    }
                }
            }
        }
        // On each piece S(u(t),v(t))-C(t) has degree at most p+2q.
        let degree = s.degree_u + 2 * s.degree_v;
        let (lo, hi) = c.domain();
        for w in cuts.windows(2) {
            for i in 0..=degree {
                spend_work()?;
                let x = w[0] + (w[1] - w[0]) * (i as f64 / degree as f64);
                let t = (x - u0) / width;
                let y = square.mul_add(t, linear).mul_add(t, a);
                let point = c.value(if forward {
                    lo + (hi - lo) * t
                } else {
                    hi - (hi - lo) * t
                });
                if !(y >= 0.
                    && y <= (1. + 1e-13) * (v1 - v0)
                    && geom::dist(point, s.value(x, v0 + y)) <= tol)
                {
                    return None;
                }
            }
        }
        Some((
            Cap {
                cuts,
                u0,
                width,
                v0,
                polynomial: [a, linear, square],
            },
            if dir { 1. } else { -1. },
        ))
    }
}
