//! A transferred STEP trim can cut into an otherwise complete strip.
//! Integrate the full knot cells and subtract the part between u0 and
//! the actual selected trim. The local pcurve can miss this sliver.
use super::*;

// A linear pcurve along an end of the neighbouring patch may use a
// different parameter scale. Compare the entire rational Bézier side.
fn shared_end(s: &NurbsSurface, trim: &EdgeTrim, high: bool) -> Option<()> {
    let (Surface::Freeform { surface: other, .. }, c) = trim.transferred_spline()? else {
        return None;
    };
    let (a, b, x, y) = other.domain();
    let j = if high {
        s.control_points[0].len() - 1
    } else {
        0
    };
    let v = c.control_points()[0][1];
    let k = if v == x {
        0
    } else if v == y {
        other.control_points[0].len() - 1
    } else {
        return None;
    };
    if !clamped(c.knots(), c.degree())
        || c.degree() != 1
        || c.control_points() != [[a, v, 0.], [b, v, 0.]]
        || trim.interval != c.domain()
        || other.degree_u != s.degree_u
        || other.control_points.len() != s.degree_u + 1
        || !clamped(&other.knots_u, other.degree_u)
        || !clamped(&other.knots_v, other.degree_v)
        || !(0..=s.degree_u).all(|i| {
            s.control_points[i][j] == other.control_points[i][k]
                && s.weights[i][j] == other.weights[i][k]
        })
    {
        return None;
    }
    Some(())
}

pub(super) fn integrate<const N: usize>(
    part: &Part,
    face: usize,
    boundary: &DeclaredBoundary,
    local: &Surface,
    f: &dyn Fn(V3, V3, V3) -> [f64; N],
) -> Option<[f64; N]> {
    let fc = &part.faces[face];
    let Surface::Freeform { surface: s, .. } = &fc.surface else {
        return None;
    };
    let [lp] = fc.loops.as_slice() else {
        return None;
    };
    let edges = &lp.edges;
    let (u0, u1, v0, v1) = s.domain();
    let min = s.weights.iter().flatten().copied().reduce(f64::min)?;
    if edges.len() != 4
        || boundary.edges.len() != 4
        || s.control_points.len() != s.degree_u + 1
        || s.degree_u > 3
        || !s.weights.iter().flatten().all(|&w| w <= 2. * min)
        || closed_spans(&fc.surface) != (f64::INFINITY, f64::INFINITY)
    {
        return None;
    }
    rim::single_sheet(s)?;
    let start = edges.iter().position(|(e, _)| {
        matches!(
            boundary.edges.get(e).and_then(EdgeTrim::transferred_spline),
            Some((Surface::Sphere { .. }, _))
        )
    })?;
    let (e, forward) = edges[start];
    let trim = boundary.edges.get(&e)?;
    let (_, c) = trim.transferred_spline()?;
    if trim.interval != (v0, v1)
        || c.domain() != trim.interval
        || c.is_closed()
        || !clamped(c.knots(), c.degree())
        || !c.weights().iter().all(|&w| w == c.weights()[0])
    {
        return None;
    }
    // Walk the remaining three sides in positive UV order, starting
    // at the lower left, regardless of the loop's recorded direction.
    let corners = [[u0, v0, 0.], [u1, v0, 0.], [u1, v1, 0.], [u0, v1, 0.]];
    for i in 0..3 {
        let (e, sense) = edges[(start + if forward { 3 - i } else { i + 1 }) % 4];
        let t = boundary.edges.get(&e)?;
        let (a, b) = t.interval;
        let ascending = (sense != forward) == (i != 2);
        if let Some(pc) = t.native_curve() {
            let (a, b) = if ascending { (a, b) } else { (b, a) };
            let (p, q) = if i == 2 {
                (corners[3], corners[2])
            } else {
                (corners[i], corners[i + 1])
            };
            if !uv_side(pc, a, b, p, q) || pc.value(a) != p || pc.value(b) != q {
                return None;
            }
        } else {
            if i == 1 || !ascending {
                return None;
            }
            shared_end(s, t, i == 2)?;
        }
    }
    // End gaps on u0 give zero primitive. The two transverse sides
    // contribute zero dv, and the opposite rim gives the full patch.
    for t in [v0, v1] {
        let q = trim.curve.value(t);
        if q[0] != u0 || (q[1] - t).abs() > 1e-10 * (v1 - v0) {
            return None;
        }
    }
    let mut total = patch::integrate(local, f)?;
    let mut cuts = trim.nodes()?.to_vec();
    let at = |t| {
        spend_work()?;
        let q = trim.curve.value(t);
        (q[0] >= u0 && q[0] - u0 <= 1e-4 * (u1 - u0) && (q[1] - t).abs() <= 1e-4 * (v1 - v0))
            .then_some(q)
    };
    // The nearest point can alternate between the boundary and the
    // interior. Bracket these contacts on each source span before
    // applying the embedded and split quadrature checks.
    let count = 2 * (c.degree() + s.degree_v);
    for pair in c.breaks().windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let mut last = a;
        let mut previous = at(a)?;
        for i in 1..=count {
            let r = 0.5 * (1. - (std::f64::consts::PI * i as f64 / count as f64).cos());
            let t = if i == count { b } else { (b - a).mul_add(r, a) };
            let q = at(t)?;
            if t <= last || q[1] <= previous[1] {
                return None;
            }
            let held = previous[0] == u0;
            if (q[0] == u0) != held {
                spend_work_units(60)?;
                cuts.push(bisect_cut(last, t, |x| {
                    (trim.curve.value(x)[0] == u0) == held
                }));
                if cuts.len() >= MAX_PANELS {
                    return None;
                }
            }
            last = t;
            previous = q;
        }
    }
    // Keep both sets of breaks. Inversion can move the receiving
    // crossing off the source knot even on a nearly isoparametric rim.
    for v in breaks(&s.knots_v, s.degree_v) {
        if v == v0 || v == v1 {
            continue;
        }
        spend_work_units(60)?;
        let t = bisect_cut(v0, v1, |x| trim.curve.value(x)[1] < v);
        if cuts.len() >= MAX_PANELS || (at(t)?[1] - v).abs() > 1e-11 * (v1 - v0) {
            return None;
        }
        cuts.push(t);
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let rule = IntegralRule {
        components: Components::Prefix(N),
        observe_mass: None,
    };
    let budget = 2e-12 * total[0].abs();
    let strip = |t| {
        spend_work()?;
        let ([u, v, _], d) = trim.checked_uv_and_derivative(&fc.surface, t)?;
        if !(u >= u0
            && u - u0 <= 1e-4 * (u1 - u0)
            && (v - t).abs() <= 1e-4 * (v1 - v0)
            && (0.5..=2.).contains(&d[1]))
        {
            return None;
        }
        if u == u0 {
            return Some([0.; N]);
        }
        let line = |x| {
            spend_work()?;
            let (p, du, dv) = point_and_partials(local, x, v);
            Some(f(p, du, dv).map(|z| z * d[1]))
        };
        Some(preferred::integrate_inner(&[u0, u], budget / (v1 - v0), line, rule)?.0)
    };
    let correction = preferred::integrate_inner(&cuts, budget, strip, rule)?.0;
    for (value, delta) in total.iter_mut().zip(correction) {
        *value -= delta;
    }
    net::record_direction(face, 0, if forward { -1. } else { 1. });
    total.iter().all(|x| x.is_finite()).then_some(total)
}
