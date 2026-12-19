//! Integrate a trimmed knot grid by vertical strips. In each cell Green's
//! primitive is the integral from the bottom to the boundary, clamped at
//! the top. Thus a boundary above a cell contributes its full height and
//! a boundary below it contributes zero. There is no first-edge reference.
//!
//! Split the actual curves, not a polyline through sampled feet. A positive
//! weight Bézier piece stays on one side of a knot line when all its
//! homogeneous controls do. This includes tangencies and coincident runs.
use super::*;

type Pole = [f64; 4];

fn point(p: Pole) -> V3 {
    [p[0] / p[3], p[1] / p[3], p[2] / p[3]]
}

fn mix(a: Pole, b: Pole, t: f64) -> Pole {
    std::array::from_fn(|k| (b[k] - a[k]).mul_add(t, a[k]))
}

#[derive(Clone)]
struct Piece(Vec<Pole>);

impl Piece {
    fn line(a: V3, b: V3) -> Self {
        Self([a, b].map(|[x, y, z]| [x, y, z, 1.]).to_vec())
    }
    fn first(&self) -> V3 {
        point(self.0[0])
    }
    fn last(&self) -> V3 {
        point(self.0[self.0.len() - 1])
    }

    // de Casteljau's penultimate level gives the tangent as well.
    fn sample(&self, t: f64) -> (V3, f64) {
        let n = self.0.len() - 1;
        let mut tmp = [[0.; 4]; crate::nurbs::MAX_DEGREE + 1];
        tmp[..=n].copy_from_slice(&self.0);
        for m in (2..=n).rev() {
            for i in 0..m {
                tmp[i] = mix(tmp[i], tmp[i + 1], t);
            }
        }
        let (a, b) = (tmp[0], tmp[1]);
        let h = mix(a, b, t);
        let p = point(h);
        (p, n as f64 * ((b[0] - a[0]) - p[0] * (b[3] - a[3])) / h[3])
    }

    fn split(&self, t: f64) -> (Self, Self) {
        let mut left = self.0.clone();
        let mut right = self.0.clone();
        for k in 1..left.len() {
            for i in (k..left.len()).rev() {
                left[i] = mix(left[i - 1], left[i], t);
            }
            right[left.len() - 1 - k] = left[left.len() - 1];
        }
        (Self(left), Self(right))
    }

    /// Subdivide at every crossing, even a pair on the same side of the
    /// two end points. One sign variation isolates a unique simple root.
    fn cut(self, axis: usize, k: f64, depth: usize, out: &mut Vec<Self>) -> Option<()> {
        if depth > 64 || out.len() >= MAX_PANELS {
            return None;
        }
        let mut prev = 0.;
        let mut changes = 0;
        for h in &self.0 {
            let d = h[axis] - k * h[3];
            if d != 0. {
                if prev != 0. && (d > 0.) != (prev > 0.) {
                    changes += 1;
                }
                prev = d;
            }
        }
        if changes == 0 {
            out.push(self);
            return Some(());
        }
        if changes > 1 {
            let (l, r) = self.split(0.5);
            l.cut(axis, k, depth + 1, out)?;
            return r.cut(axis, k, depth + 1, out);
        }
        let (mut a, mut b) = (0., 1.);
        for _ in 0..100 {
            let t = 0.5 * (a + b);
            if t == a || t == b {
                break;
            }
            let y = self.sample(t).0[axis] - k;
            if y == 0. {
                a = t;
                b = t;
                break;
            }
            if (y > 0.) == (prev > 0.) {
                b = t;
            } else {
                a = t;
            }
        }
        let (mut l, mut r) = self.split(0.5 * (a + b));
        let joint = l.0.last_mut()?;
        joint[axis] = k * joint[3];
        r.0[0] = *joint;
        out.extend([l, r]);
        Some(())
    }
}

fn pieces(curve: &Curve, a: f64, b: f64, map: impl Fn(V3) -> V3) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    match curve {
        Curve::Line { .. } => out.push(Piece::line(map(curve.value(a)), map(curve.value(b)))),
        Curve::Circle { .. } | Curve::Ellipse { .. } => {
            // Quadratic rational arcs of at most a quarter turn.
            let count = ((b - a).abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.) as usize;
            if count > MAX_PANELS {
                return None;
            }
            for i in 0..count {
                let t = |j| a + (b - a) * (j as f64 / count as f64);
                let (lo, hi) = (t(i), t(i + 1));
                let w = (0.5 * (hi - lo)).cos();
                let start = map(curve.value(lo));
                let end = map(curve.value(hi));
                let mid = map(curve.value(0.5 * (lo + hi)));
                let mut h = [0.; 4];
                for k in 0..3 {
                    h[k] = (1. + w) * mid[k] - 0.5 * (start[k] + end[k]);
                }
                h[3] = w;
                let mut arc = Piece::line(start, end);
                arc.0.insert(1, h);
                out.push(arc);
            }
        }
        Curve::Nurbs(c) => {
            let (lo, hi) = c.domain();
            let period = c.is_closed().then_some(hi - lo);
            // Like NurbsCurve::value, a nonperiodic curve is constant
            // outside its domain. Keep the actual two endpoints: computing
            // b again as a + (b - a) can drop the last narrow span.
            let clip = |x: f64| if period.is_some() { x } else { x.clamp(lo, hi) };
            let (a, b) = (clip(a), clip(b));
            let mut knots = knots_on_interval(c.breaks(), period, a, b)?;
            knots.retain(|&x| x > a.min(b) && x < a.max(b));
            knots.extend([a, b]);
            knots.sort_by(f64::total_cmp);
            knots.dedup();
            if a > b {
                knots.reverse();
            }
            for pair in knots.windows(2) {
                let (mut x, mut y) = (pair[0].min(pair[1]), pair[0].max(pair[1]));
                if let Some(period) = period {
                    let shift = ((x - lo) / period).floor() * period;
                    x -= shift;
                    y -= shift;
                }
                if x < lo || y > hi || x >= y || c.degree() == 0 {
                    return None;
                }
                let bez = c.bezier_on(x, y);
                let mut poles = Vec::with_capacity(bez.len());
                for &h in bez.iter() {
                    let [u, v, z] = map(point(h));
                    let w = h[3];
                    poles.push([w * u, w * v, w * z, w]);
                }
                if a > b {
                    poles.reverse();
                }
                out.push(Piece(poles));
            }
        }
    }
    Some(out)
}

#[derive(Clone, Copy)]
struct Projection {
    origin: V3,
    x: V3,
    y: V3,
    normal: V3,
}

impl Projection {
    fn new(o: V3, x: V3, y: V3, n: V3) -> Option<Self> {
        let normal = geom::unit(n)?;
        let a = geom::cross(y, normal);
        let b = geom::cross(normal, x);
        let det = geom::dot(x, a);
        if det.abs() < 1e-8 * geom::norm(x) * geom::norm(y) || det == 0. {
            return None;
        }
        Some(Self {
            origin: o,
            x: geom::scale(a, det.recip()),
            y: geom::scale(b, det.recip()),
            normal,
        })
    }
    fn project(self, p: V3) -> V3 {
        let p = geom::sub(p, self.origin);
        [
            geom::dot(self.x, p),
            geom::dot(self.y, p),
            geom::dot(self.normal, p),
        ]
    }
}

pub(in crate::mass) struct Grid {
    // A native trim is already in parameter space. Spatial curves require
    // a verified inverse chart on the carrier.
    projection: Option<Projection>,
    // An injective planar patch can use physical coordinates directly.
    plane: Option<[f64; 2]>,
}

fn greville(k: &[f64], p: usize, i: usize) -> f64 {
    let extent = k[k.len() - p - 1] - k[p];
    k[i + 1..=i + p]
        .iter()
        .map(|x| (x - k[p]) / extent)
        .sum::<f64>()
        / p as f64
}

fn spatial_grid(s: &NurbsSurface, allow_plane: bool) -> Option<Grid> {
    let rows = &s.control_points;
    let (n, m) = (rows.len() - 1, rows[0].len() - 1);
    let o = rows[0][0];
    let x = geom::sub(rows[n][0], o);
    let y = geom::sub(rows[0][m], o);
    let base = Projection::new(o, x, y, geom::cross(x, y))?;
    let scale = geom::norm(x).max(geom::norm(y));
    let mut axis = [0.; 3];
    let mut flat = true;
    let mut monotone = true;
    let (mut floor, mut ceiling) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut last_x = f64::NEG_INFINITY;
    for (i, row) in rows.iter().enumerate() {
        let u = greville(&s.knots_u, s.degree_u, i);
        let a = base.project(row[0]);
        floor = floor.max(a[1]);
        ceiling = ceiling.min(base.project(row[m])[1]);
        let mut last_y = f64::NEG_INFINITY;
        for (j, &q) in row.iter().enumerate() {
            let v = greville(&s.knots_v, s.degree_v, j);
            let [r, t, h] = base.project(q);
            flat &= h.abs() <= 128. * f64::EPSILON * scale;
            monotone &= a[0] > last_x && (r - a[0]).abs() <= 128. * f64::EPSILON && t > last_y;
            last_y = t;
            let d = geom::sub(
                geom::sub(geom::sub(q, o), geom::scale(x, u)),
                geom::scale(y, v),
            );
            if geom::dot(d, d) > geom::dot(axis, axis) {
                axis = d;
            }
        }
        last_x = a[0];
    }
    // Separable weights keep the first coordinate independent of v.
    // Each vertical fibre then covers at least [floor,ceiling].
    if flat
        && monotone
        && allow_plane
        && floor < ceiling
        && s.weights.iter().all(|r| {
            r.iter()
                .zip(&s.weights[0])
                .all(|(&a, &b)| a * s.weights[0][0] == b * r[0])
        })
    {
        return Some(Grid {
            projection: Some(base),
            plane: Some([floor, ceiling]),
        });
    }
    if !s.weights.iter().flatten().all(|&w| w == s.weights[0][0]) {
        return None;
    }
    // The Greville abscissae reproduce the identity functions. Every
    // departure from the affine corner net must be along one direction.
    let chart = if flat {
        base
    } else {
        Projection::new(o, x, y, axis)?
    };
    for (i, row) in rows.iter().enumerate() {
        for (j, &q) in row.iter().enumerate() {
            let [u, v, _] = chart.project(q);
            if !((u - greville(&s.knots_u, s.degree_u, i)).abs() <= 2e-13
                && (v - greville(&s.knots_v, s.degree_v, j)).abs() <= 2e-13)
            {
                return None;
            }
        }
    }
    Some(Grid {
        projection: Some(chart),
        plane: None,
    })
}

impl Part {
    pub(in crate::mass) fn trim_grid(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        preferred: bool,
    ) -> Option<Grid> {
        let fc = &self.faces[face];
        let Surface::Freeform {
            surface: s,
            kind: "BSPLINE",
        } = &fc.surface
        else {
            return None;
        };
        if !eligible(s) || fc.loops.is_empty() || fc.loops.iter().any(|lp| lp.edges.is_empty()) {
            return None;
        }
        let mut any = false;
        let mut all = true;
        for &(e, _) in fc.loops.iter().flat_map(|lp| &lp.edges) {
            if let Some(t) = boundary.and_then(|b| b.edges.get(&e)) {
                t.native_curve()?;
                any = true;
            } else {
                all = false;
            }
        }
        if preferred || all {
            return Some(Grid {
                projection: None,
                plane: None,
            });
        }
        spatial_grid(s, !any)
    }
}

struct Span {
    index: usize,
    start: f64,
    end: f64,
}

fn spans(knots: &[f64], degree: usize) -> Vec<Span> {
    let k = &knots[degree..knots.len() - degree];
    let norm = |x: f64| (x - k[0]) / (k[k.len() - 1] - k[0]);
    k.windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < w[1])
        .map(|(index, w)| Span {
            index,
            start: norm(w[0]),
            end: norm(w[1]),
        })
        .collect()
}

impl Grid {
    fn boundary(
        &self,
        part: &Part,
        spec: (usize, usize),
        boundary: Option<&DeclaredBoundary>,
        paths: Option<&[(Curve, f64, f64)]>,
    ) -> Option<Vec<(Piece, bool)>> {
        let (face, i) = spec;
        let fc = &part.faces[face];
        let Surface::Freeform { surface: s, .. } = &fc.surface else {
            return None;
        };
        let (u0, u1, v0, v1) = s.domain();
        let uv = |q: V3| [(q[0] - u0) / (u1 - u0), (q[1] - v0) / (v1 - v0), 0.];
        let mut result = Vec::new();
        let mut previous = None;
        let mut first = None;
        let connect = |start: V3, end: V3| {
            let d = (end[0] - start[0]).hypot(end[1] - start[1]);
            (d <= 1e-6).then(|| Piece::line(start, end))
        };
        for (j, &(e, fwd)) in fc.loops[i].edges.iter().enumerate() {
            let order = |(a, b)| if fwd { (a, b) } else { (b, a) };
            let (segments, spatial) = if let Some(paths) = paths {
                let (c, a, b) = paths.get(j)?;
                (pieces(c, *a, *b, uv)?, false)
            } else if let Some(trim) = boundary.and_then(|d| d.edges.get(&e)) {
                let (a, b) = order(trim.interval);
                (pieces(trim.native_curve()?, a, b, uv)?, false)
            } else {
                let chart = self.projection?;
                let edge = &part.edges[e];
                let (a, b) = order(edge_interval(
                    &edge.curve,
                    edge.start,
                    edge.end,
                    edge.same_sense,
                    edge.is_closed(),
                ));
                (pieces(&edge.curve, a, b, |q| chart.project(q))?, true)
            };
            for seg in segments {
                let start = seg.first();
                first.get_or_insert(start);
                if let Some(p) = previous
                    && p != start
                {
                    result.push((connect(p, start)?, false));
                }
                previous = Some(seg.last());
                result.push((seg, spatial));
            }
        }
        if previous != first {
            result.push((connect(previous?, first?)?, false));
        }
        Some(result)
    }

    pub(in crate::mass) fn integrate<const N: usize>(
        &self,
        part: &Part,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        paths: Option<&[(Curve, f64, f64)]>,
        local: Option<&Surface>,
        f: &dyn Fn(V3, V3, V3) -> [f64; N],
    ) -> Option<[f64; N]> {
        net::restart_directions(face);
        let fc = &part.faces[face];
        let Surface::Freeform { surface: s, .. } = local.unwrap_or(&fc.surface) else {
            return None;
        };
        let plane;
        let surface = if self.plane.is_some() {
            let rows = &s.control_points;
            let p = rows[0][0];
            let x = rows[rows.len() - 1][0];
            let y = *rows[0].last()?;
            let k = vec![0., 0., 1., 1.];
            plane = NurbsSurface::new(
                1,
                1,
                vec![vec![p, y], vec![x, geom::add(x, geom::sub(y, p))]],
                vec![vec![1.; 2]; 2],
                k.clone(),
                k,
            )?;
            &plane
        } else {
            s.as_ref()
        };
        let (lo, hi) = s.control_bounds();
        let scale = geom::dist(lo, hi);
        let (us, vs) = (
            spans(&surface.knots_u, surface.degree_u),
            spans(&surface.knots_v, surface.degree_v),
        );
        let mut remaining = MAX_PANELS;
        let mut loops = Vec::new();
        let mut error = 0.;
        for i in 0..fc.loops.len() {
            let segments = self.boundary(part, (face, i), boundary, paths)?;
            let mut total = [0.; N];
            let mut correction = [0.; N];
            let mut sweep = 0.;
            for (curve, spatial) in segments {
                if !curve
                    .0
                    .iter()
                    .all(|p| p[3] > 0. && p.iter().all(|x| x.is_finite()))
                {
                    return None;
                }
                let mut fragments = vec![curve];
                let [bottom, top] = self.plane.unwrap_or([0., 1.]);
                for (axis, lines, min, max) in [(0, &us, 0., 1.), (1, &vs, bottom, top)] {
                    for knot in lines.iter().skip(1).map(|s| s.start).chain([min, max]) {
                        let mut next = Vec::new();
                        for piece in fragments {
                            piece.cut(axis, knot, 0, &mut next)?;
                        }
                        fragments = next;
                    }
                }
                for frag in fragments {
                    let ([x, y, _], _) = frag.sample(0.5);
                    let inside = |x: f64, a: f64, b: f64| x >= a - 2e-12 && x <= b + 2e-12;
                    if !inside(x, 0., 1.) || !inside(y, bottom, top) {
                        return None;
                    }
                    let u = us.iter().find(|s| x <= s.end).or_else(|| us.last())?;
                    let last = vs.iter().position(|s| y <= s.end).unwrap_or(vs.len() - 1);
                    let mut piece = frag;
                    for p in &mut piece.0 {
                        p[0] = (p[0] - u.start * p[3]) / (u.end - u.start);
                        p[1] = (p[1] - vs[last].start * p[3]) / (vs[last].end - vs[last].start);
                    }
                    let order = (2 * (piece.0.len() - 1)).max(10);
                    for (j, v) in vs[..=last].iter().enumerate() {
                        let (origin, cell) = local_cell(surface, u.index, v.index)?;
                        let mut eval = SurfaceEvaluation::for_integral(&cell, true);
                        let full = j < last;
                        if !full && spatial {
                            let chart = self.projection?;
                            let base = s.control_points[0][0];
                            // The lifted curve and spatial edge must agree on
                            // every piece, including both sides of a turn.
                            let degree = (piece.0.len() - 1) * (s.degree_u + s.degree_v + 1);
                            for k in 0..=degree {
                                spend_work()?;
                                let ([a, b, h], _) = piece.sample(k as f64 / degree as f64);
                                let pt = geom::add(
                                    geom::sub(origin, base),
                                    eval.value_and_partials(a, b).0,
                                );
                                if (geom::dot(pt, chart.normal) - h).abs() > 2e-11 * scale {
                                    return None;
                                }
                            }
                        }
                        let (a, b) = (piece.first()[0], piece.last()[0]);
                        let width = if full {
                            (b - a).abs()
                        } else {
                            piece
                                .0
                                .windows(2)
                                .map(|w| (point(w[1])[0] - point(w[0])[0]).abs())
                                .sum::<f64>()
                        };
                        if width == 0. {
                            continue;
                        }
                        let path = |t: f64| {
                            if full {
                                (a + t * (b - a), 1., b - a)
                            } else {
                                let ([u, v, _], du) = piece.sample(t);
                                (u, v, du)
                            }
                        };
                        let mut sample = |t, r| {
                            spend_work()?;
                            let (x, h, dx) = path(t);
                            let (pt, du, dv) = eval.value_and_partials(x, r * h);
                            let value = f(geom::add(pt, origin), du, dv);
                            Some((
                                value.map(|z| -dx * h * z),
                                width * h * geom::norm(geom::cross(du, dv)),
                            ))
                        };
                        let n = order.max(2 * cell.degree_u.max(cell.degree_v));
                        let (value, residual, _) = refine(
                            &mut sample,
                            [0., 0., 1., 1.],
                            n,
                            0,
                            &mut remaining,
                            scale * scale,
                        )?;
                        error += residual;
                        for k in 0..N {
                            let term = value[k] - correction[k];
                            let sum = total[k] + term;
                            correction[k] = (sum - total[k]) - term;
                            total[k] = sum;
                        }
                        for &(t, w) in nodes(n) {
                            let (_, h, dx) = path(0.5 * (t + 1.));
                            sweep -= 0.5 * w * dx * h * (u.end - u.start) * (v.end - v.start);
                        }
                    }
                }
            }
            if sweep == 0. || !sweep.is_finite() {
                return None;
            }
            loops.push((sweep, total));
        }
        let outer = loops
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.0.abs().total_cmp(&b.0.abs()))?
            .0;
        let mut total = [0.; N];
        for (i, (sweep, terms)) in loops.into_iter().enumerate() {
            let dir = if i == outer {
                sweep.signum()
            } else {
                -sweep.signum()
            };
            net::record_direction(face, i, dir);
            for k in 0..N {
                total[k] += dir * terms[k];
            }
        }
        (total.iter().all(|v| v.is_finite()) && error <= 1e-10 * total[0].abs()).then_some(total)
    }
}
