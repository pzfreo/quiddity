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
    // Uneven spans, or a varying speed across a multi-span profile. Leave
    // uniform single-span extrusions to the checked along-v rule.
    let multi_u = s.control_points.len() > s.degree_u + 1;
    let multi_v = s.control_points[0].len() > s.degree_v + 1;
    (uneven(&s.knots_u)
        || uneven(&s.knots_v)
        || (multi_u && multi_v)
        || (multi_u && s.degree_v == 2)
        || (multi_v && s.degree_u == 2))
        && clamped(&s.knots_u, s.degree_u)
        && clamped(&s.knots_v, s.degree_v)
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
    let (p, k, count) = if side % 2 == 0 {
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
        if edges.len() != 4 || paths.is_some_and(|p| p.len() < 4) || !eligible(s) {
            return None;
        }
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
    let (n, m) = (weights.len(), weights[0].len());
    let (lines, count) = if along_u { (m, n) } else { (n, m) };
    for i in 0..lines {
        let mut lo = f64::INFINITY;
        let mut hi = 0_f64;
        for j in 0..count {
            let w = if along_u {
                weights[j][i]
            } else {
                weights[i][j]
            };
            lo = lo.min(w);
            hi = hi.max(w);
        }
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
    static RULES: [OnceLock<Vec<(f64, f64)>>; 52] = [const { OnceLock::new() }; 52];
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
    let mut rule = |a, b, h, g, n| {
        let mut sum = [0.; N];
        let mut area = 0.;
        for &(x, wx) in nodes(n) {
            for &(y, wy) in nodes(n) {
                let (z, size) = sample(a + h * (1. + x), b + g * (1. + y))?;
                area += wx * wy * h * g * size;
                for k in 0..N {
                    sum[k] += wx * wy * h * g * z[k];
                }
            }
        }
        Some((sum, area))
    };
    let h = width * 0.5;
    let g = height * 0.5;
    let coarse = rule(u, v, h, g, order)?;
    let quarters = [
        [u, v, h, g],
        [u + h, v, h, g],
        [u, v + g, h, g],
        [u + h, v + g, h, g],
    ];
    let mut fine = [0.; N];
    let mut area = 0.;
    for [a, b, _, _] in quarters {
        let part = rule(a, b, h * 0.5, g * 0.5, order + 1)?;
        for k in 0..N {
            fine[k] += part.0[k];
        }
        area += part.1;
    }
    let mut error = (area - coarse.1).abs();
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
    for sub in quarters {
        let part = refine(sample, sub, order, depth + 1, remaining, scale)?;
        for k in 0..N {
            sum[k] += part.0[k];
        }
        residual += part.1;
        size += part.2;
    }
    Some((sum, residual, size))
}
