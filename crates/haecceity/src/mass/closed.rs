//! A face whose parameter rectangle closes in space can have only seam and pole
//! uses. Those uses do not bound an ordinary Green integral in the lifted UV plane.
use super::{
    Components, Curve, DeclaredBoundary, Part, Surface, V3, estimate, gauss_nodes, geom,
    spend_work, split_panels,
};
use crate::nurbs::{NurbsSurface, SurfaceEvaluation, breaks};
use std::f64::consts::{PI, TAU};

impl Part {
    /// The outer sheet of a spindle torus closes at two axial points. A seam
    /// on that sheet identifies either the whole sweep or a cap ending at
    /// a circular rim. In both cases the missing side in UV is an axial point.
    pub(super) fn spindle_sweep(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
    ) -> Option<(f64, f64)> {
        let fc = &self.faces[face];
        let Surface::Torus {
            frame,
            major,
            minor,
        } = fc.surface
        else {
            return None;
        };
        if !(major > 0.0 && major < minor) {
            return None;
        }
        let rim = self.material_boundary(face)?;
        let pole = (minor * minor - major * major).sqrt();
        let limit = (-major / minor).acos();
        let tolerance = 1e-8 * minor;
        let cylindrical = |p| {
            let q = geom::sub(p, frame.origin);
            let z = geom::dot(q, frame.z);
            (geom::norm(geom::sub(q, geom::scale(frame.z, z))), z)
        };
        let rim_v = match rim.as_slice() {
            [] => None,
            &[(e, _)] => {
                let edge = &self.edges[e];
                let Curve::Circle {
                    frame: circle,
                    radius,
                } = edge.curve
                else {
                    return None;
                };
                let (radial, z) = cylindrical(circle.origin);
                if !edge.is_closed()
                    || radial > tolerance
                    || geom::norm(geom::cross(frame.z, circle.z)) > 1e-8
                    || ((radius - major).hypot(z) - minor).abs() > tolerance
                {
                    return None;
                }
                Some((e, z.atan2(radius - major)))
            }
            _ => return None,
        };
        let mut ends = [false; 2];
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &p in fc
            .loops
            .iter()
            .flat_map(|lp| lp.edges.iter().flat_map(|&(e, _)| &self.edges[e].samples))
        {
            let (radial, z) = cylindrical(p);
            if ((radial - major).hypot(z) - minor).abs() > tolerance {
                return None;
            }
            ends[0] |= radial <= tolerance && (z - pole).abs() <= tolerance;
            ends[1] |= radial <= tolerance && (z + pole).abs() <= tolerance;
            let v = z.atan2(radial - major);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let latitude = |e, spatial| {
            let Some(trim) = boundary.and_then(|b| b.edges.get(&e)) else {
                return Some(spatial);
            };
            // Use the declared rim when it is itself a full latitude. An
            // arbitrary pcurve can change the domain and needs UV integration.
            let v = trim.full_u_latitude(spatial)?;
            (-limit..limit).contains(&v).then_some(v)
        };
        match (ends, rim_v) {
            ([true, true], None) => Some((-limit, limit)),
            ([true, false], Some((e, v))) if lo >= v - 1e-8 => Some((latitude(e, v)?, limit)),
            ([false, true], Some((e, v))) if hi <= v + 1e-8 => Some((-limit, latitude(e, v)?)),
            _ => None,
        }
    }

    /// One closed rim and a seam, walked both ways, ending at a pole.
    /// The missing side of this loop in UV is a whole turn. Inverting the
    /// seam doesn't supply that side, and parity can select the exterior.
    /// Establish the rim and pole from the control net instead.
    pub(crate) fn spline_cap(&self, face: usize) -> Option<([f64; 2], f64)> {
        let fc = &self.faces[face];
        let Surface::Freeform { surface: s, .. } = &fc.surface else {
            return None;
        };
        let [lp] = fc.loops.as_slice() else {
            return None;
        };
        let edges = &lp.edges;
        if edges.len() != 3 {
            return None;
        }
        let i = edges.iter().position(|&(e, _)| self.edges[e].is_closed())?;
        let (e, forward) = edges[(i + 1) % 3];
        let seam = &self.edges[e];
        if edges[(i + 2) % 3] != (e, !forward) || seam.is_closed() {
            return None;
        }
        let rim = &self.edges[edges[i].0];
        let (base, tip) = if forward {
            (seam.start, seam.end)
        } else {
            (seam.end, seam.start)
        };
        let (u0, u1, v0, v1) = s.domain();
        let rows = &s.control_points;
        let last = rows.len() - 1;
        let tol = 1e-11 * geom::dist(base, tip);
        if !(tol > 0. && tol.is_finite() && geom::dist(base, rim.start) <= tol)
            || s.knots_u[0] != u0
            || s.knots_u.last() != Some(&u1)
            || s.knots_v[0] != v0
            || s.knots_v.last() != Some(&v1)
            || !rows[0]
                .iter()
                .zip(&rows[last])
                .all(|(&p, &q)| geom::dist(p, q) <= tol)
            || s.weights[0] != s.weights[last]
            || !(1..last + 1).all(|k| s.knots_u[k] < s.knots_u[k + s.degree_u])
        {
            return None;
        }

        let (bottom, top, positive) = match &rim.curve {
            // A clamped perimeter curve opposite a collapsed row.
            Curve::Nurbs(c)
                if s.degree_v == 2
                    && rows[0].len() == 3
                    && s.degree_u == 2
                    && c.is_closed()
                    && c.degree() == s.degree_u
                    && c.knots() == s.knots_u =>
            {
                let Curve::Nurbs(side) = &seam.curve else {
                    return None;
                };
                if side.degree() != s.degree_v
                    || side.knots() != s.knots_v
                    || side.weights() != s.weights[0]
                    || !side
                        .control_points()
                        .iter()
                        .zip(&rows[0])
                        .all(|(&p, &q)| geom::dist(p, q) <= tol)
                    || geom::dist(c.control_points()[0], base) > tol
                {
                    return None;
                }
                let m = rows[0].len() - 1;
                let j = [0, m].into_iter().find(|&j| {
                    rows.iter().enumerate().all(|(k, row)| {
                        row[j] == c.control_points()[k]
                            && s.weights[k][j] == c.weights()[k]
                            && geom::dist(row[m - j], tip) <= tol
                    })
                })?;
                if j == 0 {
                    (v0, v1, true)
                } else {
                    (v1, v0, true)
                }
            }
            // The generators of a ruled cone can meet *inside* the span.
            // Intersect the seam generator with the rim and the tip, then
            // check all generators and all four rational quarter arcs.
            Curve::Circle { frame, radius }
                if s.degree_v == 1
                    && rows[0].len() == 2
                    && s.degree_u == 2
                    && rows.len() == 9
                    && matches!(seam.curve, Curve::Line { .. }) =>
            {
                if ![base, tip]
                    .into_iter()
                    .all(|p| geom::dist(seam.curve.value(seam.curve.parameter(p)), p) <= tol)
                {
                    return None;
                }
                let d = geom::sub(rows[0][1], rows[0][0]);
                let fraction = |p| geom::dot(geom::sub(p, rows[0][0]), d) / geom::dot(d, d);
                let (a, b) = (fraction(base), fraction(tip));
                if !(0.0..=1.).contains(&a) || !(0.0..=1.).contains(&b) || a == b {
                    return None;
                }
                let x = geom::sub(base, frame.origin);
                let y = geom::cross(frame.z, x);
                if !frame.direct()
                    || *radius <= tol
                    || (geom::norm(x) - radius).abs() > tol
                    || geom::dot(frame.z, x).abs() > tol
                {
                    return None;
                }
                let at = |k: usize, t| {
                    let row = &rows[k];
                    geom::add(row[0], geom::scale(geom::sub(row[1], row[0]), t))
                };
                let positive = geom::dot(geom::sub(at(1, a), base), y) > 0.;
                let y = if positive { y } else { geom::scale(y, -1.) };
                let quarter = [x, y, geom::scale(x, -1.), geom::scale(y, -1.), x];
                for k in 0..rows.len() {
                    let j = k / 2;
                    let mut q = quarter[j];
                    let mut w = s.weights[0][0];
                    if k % 2 == 1 {
                        q = geom::add(q, quarter[j + 1]);
                        w *= std::f64::consts::FRAC_1_SQRT_2;
                    } else if k > 0 && k < 8 && s.knots_u[k + 1] != s.knots_u[k + 2] {
                        return None;
                    }
                    if !(geom::dist(at(k, a), geom::add(frame.origin, q)) <= tol
                        && geom::dist(at(k, b), tip) <= tol
                        && s.weights[k].iter().all(|&v| (v - w).abs() <= 1e-13 * w))
                    {
                        return None;
                    }
                }
                (v0 + a * (v1 - v0), v0 + b * (v1 - v0), positive)
            }
            _ => return None,
        };
        let increasing = (edges[i].1 == rim.same_sense) == positive;
        let dir = if increasing == (top > bottom) {
            1.
        } else {
            -1.
        };
        Some(([bottom.min(top), bottom.max(top)], dir))
    }

    /// A circular profile meeting its axis twice sweeps two sheets. With
    /// just a doubled meridian between the poles, it is the meridian's
    /// arc, not the rest of the generating circle, that closes the face.
    pub(super) fn circular_sheet(&self, face: usize, s: &NurbsSurface) -> Option<[f64; 2]> {
        use crate::brep::{RawProfile, SweptSource};
        let SweptSource::Revolution {
            profile: RawProfile::Circle { .. },
            ..
        } = self.face_swept(face)?
        else {
            return None;
        };
        let [lp] = self.faces[face].loops.as_slice() else {
            return None;
        };
        let &[(e, forward), (other, back)] = lp.edges.as_slice() else {
            return None;
        };
        let edge = &self.edges[e];
        let Curve::Circle { radius, .. } = edge.curve else {
            return None;
        };
        if e != other || forward == back || edge.is_closed() || s.domain() != (0., 4., 0., 4.) {
            return None;
        }
        let (a, b) = self.edge_interval(e);
        let tol = 1e-11 * radius;
        // The first row is the original circle, in rational quadrants.
        // Three non-collinear points fix the circle and its orientation.
        // Require both ends of the arc to be fixed by a quarter rotation.
        let point = |t: f64| edge.curve.value(a + t * (b - a).signum());
        if geom::dist(edge.start, edge.end) <= tol
            || !(0..=2)
                .all(|i| geom::dist(s.value(0., i as f64), point(i as f64 * (PI / 2.))) <= tol)
        {
            return None;
        }
        let profile = crate::nurbs::NurbsCurve::new(
            s.degree_v,
            s.control_points[0].clone(),
            s.weights[0].clone(),
            s.knots_v.clone(),
        )?;
        let end = profile.invert(edge.end);
        if ![(0., edge.start), (end, edge.end)]
            .into_iter()
            .all(|(v, p)| {
                [0., 1.]
                    .into_iter()
                    .all(|u| geom::dist(s.value(u, v), p) <= tol)
            })
        {
            return None;
        }
        Some([0., end])
    }

    pub(crate) fn closed_spline(&self, face: usize) -> Option<&NurbsSurface> {
        let fc = &self.faces[face];
        let Surface::Freeform { surface, .. } = &fc.surface else {
            return None;
        };
        if let Some(&(first, sense)) = fc.loops.iter().find_map(|lp| lp.edges.first())
            && !fc
                .loops
                .iter()
                .any(|lp| lp.edges.contains(&(first, !sense)))
        {
            return None;
        }
        if !self.material_boundary(face)?.is_empty() {
            return None;
        }
        // At multiplicity p a degree-p basis already interpolates its
        // end control: the very first and last knots never enter the
        // active spans. A cyclic writer may put them outside the domain.
        // With fewer repeats the perimeter rows don't establish closure.
        let interpolates = |k: &[f64], p: usize| {
            let n = k.len() - p - 1;
            (k[0] == k[p] && k[n] == k[n + p])
                || (p > 0
                    && k[1] == k[p]
                    && k[n] == k[n + p - 1]
                    && k[p] < k[p + 1]
                    && k[n - 1] < k[n]
                    && fc
                        .loops
                        .iter()
                        .all(|lp| lp.vertex.is_some() && lp.edges.is_empty()))
        };
        if !interpolates(&surface.knots_u, surface.degree_u)
            || !interpolates(&surface.knots_v, surface.degree_v)
            || !surface
                .weights
                .iter()
                .flatten()
                .all(|&w| w.is_finite() && w > 0.0)
        {
            return None;
        }
        let (min, max) = surface.control_bounds();
        let tolerance = 1e-12 * geom::dist(min, max);
        let side = |along_u: bool| {
            let points = &surface.control_points;
            let weights = &surface.weights;
            let (count, last) = if along_u {
                (points.len(), points[0].len() - 1)
            } else {
                (points[0].len(), points.len() - 1)
            };
            let at = |i: usize, k: usize| {
                let (u, v) = if along_u { (i, k) } else { (k, i) };
                (points[u][v], weights[u][v])
            };
            let (start0, w0) = at(0, 0);
            let (start1, w1) = at(0, last);
            let collapsed = (0..count).all(|i| {
                geom::dist(at(i, 0).0, start0) <= tolerance
                    && geom::dist(at(i, last).0, start1) <= tolerance
            });
            let joined = (0..count).all(|i| {
                let (p, a) = at(i, 0);
                let (q, b) = at(i, last);
                geom::dist(p, q) <= tolerance && (a / w0 - b / w1).abs() <= 1e-12 * (a / w0)
            });
            (collapsed || joined, joined)
        };
        let (u_closed, u_joined) = side(false);
        let (v_closed, v_joined) = side(true);
        (u_closed && v_closed && (u_joined || v_joined)).then_some(surface)
    }
}

pub(super) fn integrate_spline<const N: usize>(
    surface: &NurbsSurface,
    range: Option<[f64; 2]>,
    f: impl Fn(V3, V3, V3) -> [f64; N],
    components: Components,
) -> Option<[f64; N]> {
    let u_knots = breaks(&surface.knots_u, surface.degree_u);
    let mut v_knots = breaks(&surface.knots_v, surface.degree_v);
    if let Some([a, b]) = range {
        if a >= b {
            return None;
        }
        v_knots.retain(|&v| v > a && v < b);
        v_knots.insert(0, a);
        v_knots.push(b);
    }
    // Along each generator of an affine cone, p and the area vector
    // are linear, with no sign change before the pole. Even second
    // moments of the flux have degree at most four.
    let affine_cone = range.is_some()
        && surface.degree_v == 1
        && surface.weights.iter().all(|w| w.len() == 2 && w[0] == w[1]);
    let mut eval = if range.is_some() {
        SurfaceEvaluation::for_integral(surface, true)
    } else {
        SurfaceEvaluation::new(surface)
    };
    integrate_rectangle(
        &u_knots,
        &v_knots,
        affine_cone,
        |u, v| eval.value_and_partials(u, v),
        f,
        components,
    )
}

pub(super) fn integrate_spindle<const N: usize>(
    surface: &Surface,
    (lo, hi): (f64, f64),
    f: impl Fn(V3, V3, V3) -> [f64; N],
    components: Components,
) -> Option<[f64; N]> {
    integrate_rectangle(
        &[0.0, PI, TAU],
        &[lo, 0.5 * (lo + hi), hi],
        false,
        |u, v| super::point_and_partials(surface, u, v),
        f,
        components,
    )
}

pub(super) fn integrate_rectangle<const N: usize>(
    u_knots: &[f64],
    v_knots: &[f64],
    affine_cone: bool,
    mut eval: impl FnMut(f64, f64) -> (V3, V3, V3),
    f: impl Fn(V3, V3, V3) -> [f64; N],
    components: Components,
) -> Option<[f64; N]> {
    let short;
    let v_nodes = if affine_cone {
        short = super::gauss_legendre(3);
        &short[..]
    } else {
        gauss_nodes()
    };
    let mut pass = |split| {
        let us = split_panels(u_knots, split);
        let vs = split_panels(v_knots, split);
        let mut sum = [0.0; N];
        let mut size = [0.0; N];
        for u in us.windows(2) {
            for v in vs.windows(2) {
                let uh = (u[1] - u[0]) * 0.5;
                let vh = (v[1] - v[0]) * 0.5;
                for &(x, wx) in gauss_nodes() {
                    for &(y, wy) in v_nodes {
                        spend_work()?;
                        let (p, su, sv) = eval(u[0] + uh * (1. + x), v[0] + vh * (1. + y));
                        let values = f(p, su, sv);
                        for k in 0..N {
                            let term = (wx * wy * uh * vh) * values[k];
                            if !term.is_finite() {
                                return None;
                            }
                            sum[k] += term;
                            size[k] += term.abs();
                        }
                    }
                }
            }
        }
        Some((sum, size))
    };
    let (mut coarse, _) = pass(1)?;
    for split in [2, 4, 8] {
        let (fine, size) = pass(split)?;
        let (error, magnitude) = estimate(&fine, &coarse, &size, components);
        if error <= 1e-11 * magnitude {
            return Some(fine);
        }
        coarse = fine;
    }
    None
}
