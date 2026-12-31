//! Integrate the region bounded by STEP's explicitly selected master pcurves.
//! A separately approximated 3D curve can enclose a different region.

use super::*;

/// Refine the largest remaining error first, retaining the same depth limit.
/// The sum of all remaining estimates must fit the caller's absolute budget.
/// An interval at MAX_DEPTH keeps contributing its error; exhaustion refuses.
pub(super) fn integrate_inner<const N: usize>(
    cuts: &[f64],
    budget: f64,
    f: impl Fn(f64) -> Option<[f64; N]>,
    rule: IntegralRule,
) -> Option<([f64; N], f64)> {
    integrate_inner_on(cuts, budget, f, rule, None)
}

/// On a cylinder the area density is constant, and a projected area density is
/// constant along the axis or a first harmonic on angular panels of at most one
/// radian. Even the degree-20 Taylor remainder there is below 1e−25 of amplitude.
/// Keep the embedded check for all components, but no second rule is needed for area.
pub(super) fn integrate_inner_on<const N: usize>(
    cuts: &[f64],
    budget: f64,
    f: impl Fn(f64) -> Option<[f64; N]>,
    rule: IntegralRule,
    surface: Option<&Surface>,
) -> Option<([f64; N], f64)> {
    let constant_area = match surface {
        Some(Surface::Cylinder { frame, .. }) => {
            let first = geom::cross(frame.x, frame.z);
            let second = geom::cross(frame.y, frame.z);
            (geom::dot(first, first) - 1.).abs() <= 1e-14
                && (geom::dot(second, second) - 1.).abs() <= 1e-14
                && geom::dot(first, second).abs() <= 1e-14
        }
        _ => false,
    };
    if !(budget.is_finite() && budget >= 0.) || cuts.is_empty() || cuts.len() > MAX_PANELS {
        return None;
    }
    if cuts.len() == 1 && cuts[0].is_finite() {
        return Some(([0.; N], 0.));
    }
    let index = match rule.components {
        Components::Prefix(_) => 0,
        Components::Mass(indices) => indices[0],
    };
    let eval = |a, b, depth| {
        let mut moments = PanelMoments::default();
        let (p, _) = kronrod_rule(
            (),
            a,
            b,
            |(), at, node, weight| {
                let value = f(at)?;
                if !constant_area {
                    moments.add(node, weight * value[index]);
                }
                Some(value)
            },
            rule,
        )?;
        if !p.1.is_finite() || p.0.iter().any(|x| !x.is_finite()) {
            return None;
        }
        let error = if !constant_area && p.1 <= budget {
            p.1.max(split_error(a, b, moments, index, &f)?)
        } else {
            p.1
        };
        Some((a, b, depth, p.0, error))
    };
    let mut panels = Vec::new();
    let mut heap = std::collections::BinaryHeap::new();
    let mut error = 0.;
    for w in cuts.windows(2) {
        let p = eval(w[0], w[1], 0)?;
        error += p.4;
        heap.push((p.4.to_bits(), panels.len()));
        panels.push(Some(p));
    }
    loop {
        if error <= budget {
            let mut sum = [0.; N];
            let mut verified = 0.;
            for p in panels.iter().flatten() {
                for (sum, value) in sum.iter_mut().zip(p.3) {
                    *sum += value;
                }
                verified += p.4;
            }
            if verified <= budget {
                return Some((sum, verified));
            }
            error = verified;
        }
        let (_, i) = heap.pop()?;
        let (a, b, depth, sum, e) = panels[i].take()?;
        if depth >= MAX_DEPTH {
            panels[i] = Some((a, b, depth, sum, e));
            continue;
        }
        if panels.len() >= MAX_PANELS {
            return None;
        }
        let m = 0.5 * (a + b);
        if m == a || m == b {
            return None;
        }
        error = (error - e).max(0.);
        for (a, b) in [(a, m), (m, b)] {
            let p = eval(a, b, depth + 1)?;
            error += p.4;
            heap.push((p.4.to_bits(), panels.len()));
            panels.push(Some(p));
        }
    }
}
pub(super) fn raw_param_curve(pc: &crate::brep::RawCurve2d) -> Option<Curve> {
    match pc {
        crate::brep::RawCurve2d::Conic { .. } => None,
        crate::brep::RawCurve2d::Line {
            point,
            direction,
            magnitude,
        } => Some(Curve::Line {
            origin: [point[0], point[1], 0.],
            dir: geom::scale(geom::unit([direction[0], direction[1], 0.])?, *magnitude),
        }),
        crate::brep::RawCurve2d::BSpline {
            degree,
            points,
            multiplicities,
            knots,
            weights,
        } => {
            let degree = usize::try_from(*degree).ok()?;
            let multiplicities = multiplicities
                .iter()
                .map(|&n| usize::try_from(n).ok())
                .collect::<Option<Vec<_>>>()?;
            let count = multiplicities
                .iter()
                .try_fold(0usize, |a, &b| a.checked_add(b))?;
            if degree > crate::nurbs::MAX_DEGREE
                || points.len() > MAX_PANELS
                || knots.len() != multiplicities.len()
                || knots.iter().any(|k| !k.is_finite())
                || count != points.len().checked_add(degree + 1)?
                || weights
                    .as_ref()
                    .is_some_and(|w| w.iter().any(|x| !x.is_finite()))
            {
                return None;
            }
            crate::nurbs::NurbsCurve::new(
                degree,
                points.iter().map(|p| [p[0], p[1], 0.]).collect(),
                weights.clone().unwrap_or_else(|| vec![1.; points.len()]),
                knots
                    .iter()
                    .zip(multiplicities)
                    .flat_map(|(&k, n)| std::iter::repeat_n(k, n))
                    .collect(),
            )?
            .whole()
            .map(Curve::Nurbs)
        }
    }
}
/// An upper bound on total variation of one rational coordinate. Partition of
/// unity gives sum |N'_i| <= 2p/min_span; positive weights bound division by W.
/// The squared weight ratio is conservative. Lines have an exact bound.
fn variation(curve: &Curve, a: f64, b: f64, k: usize) -> f64 {
    match curve {
        Curve::Line { dir, .. } => dir[k].abs() * (b - a).abs(),
        Curve::Nurbs(c) => {
            let lo = c
                .control_points()
                .iter()
                .map(|p| p[k])
                .fold(f64::INFINITY, f64::min);
            let hi = c
                .control_points()
                .iter()
                .map(|p| p[k])
                .fold(f64::NEG_INFINITY, f64::max);
            let span = c
                .knots()
                .windows(2)
                .filter_map(|w| (w[1] > w[0]).then_some(w[1] - w[0]))
                .fold(f64::INFINITY, f64::min);
            let low = c.weights().iter().copied().fold(f64::INFINITY, f64::min);
            let high = c.weights().iter().copied().fold(0., f64::max);
            2. * c.degree() as f64 * (hi - lo) / span * (high / low).powi(2) * (b - a).abs()
        }
        _ => f64::INFINITY,
    }
}

/// Deterministic samples on the union of both curves' knot spans. This bounds
/// sampled representation disagreement, separately from quadrature certification.
fn master_deviation(surface: &Surface, pc: &Curve, edge: &Curve, a: f64, b: f64) -> Option<f64> {
    let mut knots = Vec::new();
    for c in [pc, edge] {
        if let Curve::Nurbs(c) = c {
            knots.extend(c.breaks());
        }
    }
    let spans = cuts(a, b, 1, &knots)?;
    let mut maximum: f64 = 0.;
    for span in spans.windows(2) {
        // 33 samples per span (including endpoints), independent of quadrature nodes.
        for j in 0..=32 {
            let t = span[0] + (span[1] - span[0]) * (j as f64 / 32.);
            let p = pc.value(t);
            let distance = geom::dist(surface.value(p[0], p[1]), edge.value(t));
            if !distance.is_finite() {
                return None;
            }
            maximum = maximum.max(distance);
        }
    }
    Some(maximum)
}

struct MasterTrim {
    curves: Vec<(usize, Curve)>,
    maximum_deviation: f64,
}

#[derive(Debug)]
pub(crate) struct PreferredPaths {
    edges: Vec<(Curve, f64, f64)>,
    cuts: Vec<Vec<f64>>,
    maximum_deviation: f64,
    variation: f64,
}

/// Physical length of the same master boundary used by the area integral,
/// including its short UV closing segments. Use bounded adaptive quadrature;
/// retain the summed length error on the conservative side of the strip guard.
fn master_boundary_length(
    surface: &Surface,
    local: &crate::nurbs::NurbsSurface,
    paths: &[(Curve, f64, f64)],
) -> Option<f64> {
    let evaluator = std::cell::RefCell::new(crate::nurbs::SurfaceEvaluation::new(local));
    let speed = |curve: &Curve, t| {
        let p = curve.value(t);
        let d = curve.derivative(t);
        super::spend_work()?;
        let (_, su, sv) = evaluator.borrow_mut().value_and_partials(p[0], p[1]);
        Some([geom::norm(geom::add(
            geom::scale(su, d[0]),
            geom::scale(sv, d[1]),
        ))])
    };
    let cuts = paths
        .iter()
        .map(|(c, a, b)| curve_cuts(surface, c, a.min(*b), a.max(*b)))
        .collect::<Option<Vec<_>>>()?;
    let coarse = paths
        .iter()
        .zip(&cuts)
        .map(|((c, _, _), cut)| integrate(cut, |t| speed(c, t)).map(|y| y[0]))
        .sum::<Option<f64>>()?;
    let budget = 1e-11 * coarse / paths.len() as f64;
    if !budget.is_finite() || budget <= 0. {
        return None;
    }
    let mut length = 0.;
    for ((c, _, _), cut) in paths.iter().zip(cuts) {
        let (sum, error) = integrate_inner(
            &cut,
            budget,
            |t| speed(c, t),
            IntegralRule {
                components: Components::Prefix(1),
                observe_mass: None,
            },
        )?;
        length += sum[0] + error;
    }
    (length.is_finite() && length > 0.).then_some(length)
}

impl Part {
    /// The certified patch's paths, one per edge of its loop in order (then its closing
    /// segments), once its mass has prepared them.
    pub(super) fn certified_paths(&self, face: usize) -> Option<&[(Curve, f64, f64)]> {
        let paths = self.cache[face].preferred_paths.get()?.as_deref()?;
        Some(
            &paths.edges[..self.faces[face]
                .loops
                .first()?
                .edges
                .len()
                .min(paths.edges.len())],
        )
    }

    /// Use only complete, explicitly selected trims on supported open spline patches.
    fn integration_pcurves(&self, face: usize) -> Option<MasterTrim> {
        self.primary_pcurves(face).next()?;
        let fc = &self.faces[face];
        let Surface::Freeform { surface, kind } = &fc.surface else {
            return None;
        };
        // Swept surfaces converted to NURBS can have different parameter units.
        // Only these native parameterizations are retained exactly by the reader.
        if !matches!(*kind, "BSPLINE" | "BEZIER") {
            return None;
        }
        if fc.loops.len() != 1
            || fc.loops[0].vertex.is_some()
            || closed_spans(&fc.surface) != (f64::INFINITY, f64::INFINITY)
            || collapsed_sides(&fc.surface) != (None, None)
        {
            return None;
        }
        let (u0, u1, v0, v1) = surface.domain();
        let inside = |p: V3| {
            p.iter().all(|x| x.is_finite()) && p[0] >= u0 && p[0] <= u1 && p[1] >= v0 && p[1] <= v1
        };
        // Bound the scale using the spatial edge samples, independently of the
        // trimmed bounds that this choice will supply. There is no unit-size floor.
        let length = self.trim_reference_length(face);
        if !length.is_finite() || length <= 0. {
            return None;
        }
        let mut out = Vec::new();
        let mut intervals = Vec::new();
        for &(e, _) in &fc.loops[0].edges {
            if out.iter().any(|(pe, _)| *pe == e) {
                return None;
            }
            let mut choices = self.primary_pcurves(face).filter(|(pe, _)| *pe == e);
            let (_, raw) = choices.next()?;
            if choices.next().is_some() {
                return None;
            }
            let pc = raw_param_curve(raw)?;
            let ed = &self.edges[e];
            let (a, b) = edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
            match &pc {
                Curve::Nurbs(c) => {
                    let (lo, hi) = c.domain();
                    let near = 64. * f64::EPSILON * lo.abs().max(hi.abs()).max(hi - lo);
                    if (a.min(b) - lo).abs() > near
                        || (a.max(b) - hi).abs() > near
                        || !c.control_points().iter().copied().all(inside)
                    {
                        return None;
                    }
                }
                Curve::Line { .. } => {
                    if !inside(pc.value(a)) || !inside(pc.value(b)) {
                        return None;
                    }
                }
                _ => return None,
            }
            // End matching establishes the range and direction, not equivalence of
            // the two interiors. The STEP master choice supplies the trim's authority.
            let noise = self
                .file_uncertainty()
                .filter(|x| x.is_finite() && *x >= 0.)
                .unwrap_or(0.)
                + geom::COORD_FLOOR;
            let at = |t| {
                let q = pc.value(t);
                fc.surface.value(q[0], q[1])
            };
            if geom::dist(at(a), ed.start) > noise || geom::dist(at(b), ed.end) > noise {
                return None;
            }
            out.push((e, pc));
            intervals.push((a, b));
        }
        // A missing or incompatible operand on any edge rules out the certified
        // patch. Check every operand before sampling any of their interiors.
        let mut maximum_deviation: f64 = 0.;
        for ((e, pc), (a, b)) in out.iter().zip(intervals) {
            let ed = &self.edges[*e];
            let deviation = master_deviation(&fc.surface, pc, &ed.curve, a, b)?;
            maximum_deviation = maximum_deviation.max(deviation);
            if deviation / length > 0.001 {
                return None;
            }
        }
        (!out.is_empty()).then_some(MasterTrim {
            curves: out,
            maximum_deviation,
        })
    }

    /// A small physical gap may cover a large parameter interval. Split
    /// its straight UV connector at knot lines before testing its length.
    /// A loose file uncertainty can exceed a whole turn of a small closed
    /// face, and a gap of a whole turn beside a rim takes that rim back. So
    /// it must run along a pole, or join two edges that don't go `round`: then
    /// it closes a tip. Returns the area that such a gap may leave out, for
    /// the caller to weigh against the face: a hole of circumference `length`
    /// and what the carrier has beyond it.
    pub(super) fn check_trim_gap(
        &self,
        surface: &crate::nurbs::NurbsSurface,
        spans: (f64, f64),
        from: V3,
        delta: V3,
        round: bool,
    ) -> Option<f64> {
        let noise = self
            .file_uncertainty()
            .filter(|x| x.is_finite() && *x >= 0.)
            .unwrap_or(0.)
            + geom::COORD_FLOOR;
        let mut breaks = Vec::new();
        for (axis, knots) in [&surface.knots_u, &surface.knots_v].into_iter().enumerate() {
            if delta[axis] != 0. {
                breaks.extend(knots.iter().map(|k| (k - from[axis]) / delta[axis]));
            }
        }
        let length = integrate(&cuts(0., 1., 1, &breaks)?, |t| {
            let q = geom::add(from, geom::scale(delta, t));
            super::spend_work()?;
            let (_, su, sv) = surface.value_and_partials(q[0], q[1]);
            Some([geom::norm(geom::add(
                geom::scale(su, delta[0]),
                geom::scale(sv, delta[1]),
            ))])
        })?[0];
        let turns = [
            delta[0].abs() > 0.5 * spans.0,
            delta[1].abs() > 0.5 * spans.1,
        ];
        let (lo, hi) = surface.control_bounds();
        let size = geom::dist(lo, hi);
        let limit = if round && turns != [false; 2] {
            noise.min(1e-9 * size)
        } else {
            noise
        };
        if !length.is_finite() || length > limit {
            return None;
        }
        if turns == [false; 2] {
            return Some(0.);
        }
        let hole = length * length / (4. * std::f64::consts::PI);
        if turns == [true; 2] {
            return Some(length * size);
        }
        // The carrier's area on one side of the gap. The face lies on the
        // other, and is no smaller if it is to be accepted.
        let axis = usize::from(turns[1]);
        let (u0, u1, v0, v1) = surface.domain();
        let ((lo, hi), across, along) = if axis == 0 {
            ((v0, v1), &surface.knots_v, &surface.knots_u)
        } else {
            ((u0, u1), &surface.knots_u, &surface.knots_v)
        };
        let side = |a: f64, b: f64| -> Option<f64> {
            let (x, y) = (from[axis], from[axis] + delta[axis]);
            let turn = cuts(x.min(y), x.max(y), 1, along)?;
            let rows = integrate(&cuts(a, b, 1, across)?, |s| {
                integrate(&turn, |t| {
                    super::spend_work()?;
                    let (u, v) = if axis == 0 { (t, s) } else { (s, t) };
                    let (_, su, sv) = surface.value_and_partials(u, v);
                    Some([geom::norm(geom::cross(su, sv))])
                })
            })?;
            Some(rows[0])
        };
        let c = from[1 - axis];
        let beyond = if (c - lo).min(hi - c) <= 1e-9 * (hi - lo) {
            0.
        } else {
            side(lo, c)?.min(side(c, hi)?)
        };
        Some(hole + beyond.min(length * size))
    }

    fn prepare_preferred_paths(&self, face: usize) -> Option<Box<PreferredPaths>> {
        let trim = self.integration_pcurves(face)?;
        let curves = &trim.curves;
        let fc = &self.faces[face];
        let Surface::Freeform { surface, .. } = &fc.surface else {
            return None;
        };
        let mut paths = Vec::new();
        for &(e, forward) in &fc.loops[0].edges {
            let curve = &curves.iter().find(|(pe, _)| *pe == e)?.1;
            let ed = &self.edges[e];
            let (mut a, mut b) =
                edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
            if !forward {
                std::mem::swap(&mut a, &mut b);
            }
            paths.push((curve.clone(), a, b));
        }
        let count = paths.len();
        // Complete the same small endpoint gaps as the ordinary boundary walk.
        // A gap with appreciable physical length is an incomplete trim, not a
        // licence to close an arbitrary region in UV.
        for i in 0..count {
            let from = paths[i].0.value(paths[i].2);
            let to = paths[(i + 1) % count].0.value(paths[(i + 1) % count].1);
            let delta = geom::sub(to, from);
            if delta == [0.; 3] {
                continue;
            }
            self.check_trim_gap(surface, self.face_closed_spans(face), from, delta, true)?;
            paths.push((
                Curve::Line {
                    origin: from,
                    dir: delta,
                },
                0.,
                1.,
            ));
        }
        let variation = paths
            .iter()
            .map(|(c, a, b)| variation(c, *a, *b, 1))
            .sum::<f64>();
        if !(variation.is_finite() && variation > 0.) {
            return None;
        }
        let cuts = paths
            .iter()
            .map(|(curve, a, b)| curve_cuts(&fc.surface, curve, *a, *b))
            .collect::<Option<_>>()?;
        Some(Box::new(PreferredPaths {
            edges: paths,
            cuts,
            maximum_deviation: trim.maximum_deviation,
            variation,
        }))
    }

    /// Integrate the explicit STEP trim. Half the outer error floor budgets all
    /// inner primitives. Their measured errors enter the outer error estimate.
    /// Canonical mass checks the strip on physical area. Later signed
    /// projections and moment groups reuse the certified path geometry.
    pub(super) fn integrate_preferred_face<const N: usize>(
        &self,
        face: usize,
        density: impl Fn(V3, V3, V3) -> [f64; N],
        components: Components,
        check_strip: bool,
        local_surface: Option<&Surface>,
    ) -> Option<[f64; N]> {
        super::net::restart_directions(face);
        if super::work_exhausted() {
            return None;
        }
        let trim = self.cache[face]
            .preferred_paths
            .get_or_init(|| self.prepare_preferred_paths(face))
            .as_deref()?;
        let paths = &trim.edges;
        let fc = &self.faces[face];
        let Surface::Freeform { surface, .. } = &fc.surface else {
            return None;
        };
        let reference = paths.first()?.0.value(paths[0].1)[0];
        // Rational derivatives in world coordinates can subtract large nearly
        // equal homogeneous terms. Translate controls before evaluating them;
        // add the origin only to the point passed to the physical density.
        let shifted;
        let (local, origin) = if let Some(Surface::Freeform { surface, .. }) = local_surface {
            (surface.as_ref(), [0.0; 3])
        } else {
            let origin = self.edges[fc.loops[0].edges[0].0].start;
            shifted = surface.relative_to(origin)?;
            (&shifted, origin)
        };
        let whole = self.patch_direction(face, 0, None, Some(paths));
        let cells = if let Some(dir) = whole {
            net::record_direction(face, 0, dir);
            Some(patch::integrate(
                local_surface.unwrap_or(&fc.surface),
                &density,
            )?)
        } else if let Some(grid) = self.trim_grid(face, None, true) {
            Some(grid.integrate(self, face, None, Some(paths), local_surface, &density)?)
        } else {
            None
        };
        if let Some(total) = cells {
            if check_strip && trim.maximum_deviation > 0. {
                let length = master_boundary_length(&fc.surface, local, paths)?;
                if !(total[0] > 0. && trim.maximum_deviation * length / total[0] <= 0.001) {
                    return None;
                }
            }
            return Some(total);
        }
        let evaluator = std::cell::RefCell::new(crate::nurbs::SurfaceEvaluation::new(local));
        let f = |u, v| {
            super::spend_work()?;
            let (p, su, sv) = evaluator.borrow_mut().value_and_partials(u, v);
            Some(density(geom::add(origin, p), su, sv))
        };
        let rule = IntegralRule {
            components,
            observe_mass: None,
        };
        let budget = std::cell::Cell::new(None);
        let term = |u, v, dv: f64| {
            if dv == 0. {
                return Some(([0.; N], 0.));
            }
            let cuts = surface_cuts(&fc.surface, f64::INFINITY, false, reference, u)?;
            let (sum, error) = match budget.get() {
                None => (integrate(&cuts, |s| f(s, v))?, 0.),
                Some(budget) => integrate_inner(&cuts, budget, |s| f(s, v), rule)?,
            };
            Some((sum.map(|y| y * dv), error * dv.abs()))
        };
        let knots = (
            breaks(&surface.knots_u, surface.degree_u),
            breaks(&surface.knots_v, surface.degree_v),
        );
        let piece = |p: V3| {
            (
                knots.0.partition_point(|&k| k <= p[0]),
                knots.1.partition_point(|&k| k <= p[1]),
            )
        };
        let walk = |floor| {
            let (mut total, mut magnitude, mut swept) = ([0.; N], 0., 0.);
            for ((curve, _, _), cut) in paths.iter().zip(&trim.cuts) {
                let mut eval = |state: f64, a: f64, b: f64, locate| {
                    let mut met = Vec::new();
                    let (half, centre) = (0.5 * (b - a), 0.5 * (b + a));
                    let (mut sum, mut gauss, mut size) = ([0.; N], [0.; N], [0.; N]);
                    let mut swept = state;
                    let mut inner_error = 0.;
                    // Pair each node with its weights explicitly. Error transport
                    // must not depend on another evaluator's callback order.
                    for &(x, wk, wg) in kronrod_nodes() {
                        let t = centre + half * x;
                        let weight = wk * half;
                        let p = curve.value(t);
                        let d = curve.derivative(t);
                        swept += weight * (p[0] - reference) * d[1];
                        if locate {
                            met.push((t, p));
                        }
                        let (y, error) = term(p[0], p[1], d[1])?;
                        if y.iter().any(|x| !x.is_finite()) {
                            return None;
                        }
                        inner_error += weight.abs() * error;
                        for k in 0..N {
                            sum[k] += wk * half * y[k];
                            gauss[k] += wg * half * y[k];
                            size[k] += (wk * half * y[k]).abs();
                        }
                    }
                    let (error, magnitude) = estimate(&sum, &gauss, &size, components);
                    let mut panel = (sum, error, magnitude, swept);
                    panel.1 += inner_error;
                    let corner = |(ta, pa): (f64, V3), tb| {
                        let (mut lo, mut hi) = (ta, tb);
                        for _ in 0..60 {
                            let mid = 0.5 * (lo + hi);
                            if piece(curve.value(mid)) == piece(pa) {
                                lo = mid;
                            } else {
                                hi = mid;
                            }
                        }
                        0.5 * (lo + hi)
                    };
                    let mut kink = met
                        .windows(2)
                        .find(|w| piece(w[0].1) != piece(w[1].1))
                        .map(|w| (corner(w[0], w[1].0), false));
                    if kink.is_none() && locate {
                        for (node, end) in [(*met.first()?, a), (*met.last()?, b)] {
                            if piece(node.1) != piece(curve.value(end)) {
                                let t = corner(node, end);
                                if (t - end).abs() > 1e-9 * (b - a).abs() {
                                    kink = Some((t, true));
                                    break;
                                }
                            }
                        }
                    }
                    Some((panel, kink))
                };
                let (sum, error, size, area) = adaptive(cut, 0., floor, true, &mut eval)?;
                if floor.is_some_and(|floor| error > floor) {
                    return None;
                }
                for k in 0..N {
                    total[k] += sum[k];
                }
                magnitude += size;
                swept += area;
            }
            Some((total, magnitude, swept))
        };
        let (_, magnitude, _) = walk(None)?;
        let floor = 1e-11 * magnitude;
        if !(floor.is_finite() && floor > 0.) {
            return None;
        }
        budget.set(Some(0.5 * floor / trim.variation));
        let (total, _, swept) = walk(Some(floor))?;
        if !swept.is_finite() || swept == 0. {
            return None;
        }
        let total = total.map(|y| y * swept.signum());
        // The patch is the region on the left of its one loop's parameter path when that path
        // runs anticlockwise.
        super::net::record_direction(face, 0, swept.signum());
        if check_strip && trim.maximum_deviation > 0. {
            let length = master_boundary_length(&fc.surface, local, paths)?;
            let strip_ratio = trim.maximum_deviation * length / total[0];
            if total[0] <= 0. || !strip_ratio.is_finite() || strip_ratio > 0.001 {
                return None;
            }
        }
        Some(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Constructed here from a polynomial surface, never extracted from a model.
    // S(u,v)=(u+v,epsilon*v,v²). The 3D curves are normal offsets of the
    // rectangular trim: Gauss-Newton oscillates where the tangents are nearly
    // parallel, while the explicitly preferred pcurves specify the same foot.
    use crate::{
        brep::{Edge, Face, Loop, RawCurve2d},
        nurbs::{NurbsCurve, NurbsSurface},
    };
    fn narrow_parabola() -> Part {
        // A broad patch with a localized ill-conditioned projection near v=0.
        // Its normal offset satisfies both representation-disagreement guards.
        // The Gauss–Newton local error multiplier is 2h/(eps²+4va²)=5.
        parameter_parabola(2., 0.00002, 2e-9, 0.00001, 1.)
    }

    fn narrow_parabola_with_width(width: f64) -> Part {
        parameter_parabola(width, 0.001, 0.0001, 0.001, 0.005)
    }

    fn parameter_parabola(width: f64, eps: f64, h: f64, va: f64, vb: f64) -> Part {
        let points = (0..2)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        [
                            width * i as f64 + j as f64 / 2.,
                            eps * j as f64 / 2.,
                            if j == 2 { 1. } else { 0. },
                        ]
                    })
                    .collect()
            })
            .collect();
        let surface = Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(
                NurbsSurface::new(
                    1,
                    2,
                    points,
                    vec![vec![1.; 3]; 2],
                    vec![0., 0., 1., 1.],
                    vec![0., 0., 0., 1., 1., 1.],
                )
                .unwrap(),
            ),
        };
        let point = |u: f64, v: f64| [width * u + v, (eps + 2. * h / eps) * v, v * v - h];
        let (ua, ub) = (0.2, 0.8);
        let line = |v: f64| Curve::Line {
            origin: point(ua, v),
            dir: [1., 0., 0.],
        };
        let curve = |u: f64| {
            let a = point(u, va);
            let b = point(u, vb);
            let d = vb - va;
            let c = [
                a[0] + d / 2.,
                a[1] + (eps + 2. * h / eps) * d / 2.,
                a[2] + va * d,
            ];
            Curve::Nurbs(
                NurbsCurve::new(2, vec![a, c, b], vec![1.; 3], vec![0., 0., 0., 1., 1., 1.])
                    .unwrap(),
            )
        };
        let specs = [
            (line(va), point(ua, va), point(ub, va)),
            (curve(ub), point(ub, va), point(ub, vb)),
            (line(vb), point(ua, vb), point(ub, vb)),
            (curve(ua), point(ua, va), point(ua, vb)),
        ];
        let edges = specs
            .into_iter()
            .enumerate()
            .map(|(i, (curve, start, end))| Edge {
                samples: (0..=16)
                    .map(|k| {
                        let t = k as f64 / 16.;
                        if i % 2 == 0 {
                            [start[0] + (end[0] - start[0]) * t, start[1], start[2]]
                        } else {
                            curve.value(t)
                        }
                    })
                    .collect(),
                curve,
                start,
                end,
                vertices: (2 * i, 2 * i + 1),
                same_sense: true,
            })
            .collect();
        Part::new(
            vec![Face {
                surface,
                reversed: false,
                loops: vec![Loop {
                    edges: vec![(0, true), (1, true), (2, false), (3, false)],
                    vertex: None,
                }],
                solid: None,
                pcurves: vec![],
                rest_of_ball: [false; 2],
            }],
            edges,
            vec![],
        )
        .with_test_pcurves(
            std::collections::BTreeMap::from([(
                0,
                vec![
                    (
                        0,
                        RawCurve2d::Line {
                            point: [ua, va],
                            direction: [1., 0.],
                            magnitude: 1. / width,
                        },
                    ),
                    (
                        1,
                        RawCurve2d::BSpline {
                            degree: 1,
                            points: vec![[ub, va], [ub, vb]],
                            multiplicities: vec![2, 2],
                            knots: vec![0., 1.],
                            weights: None,
                        },
                    ),
                    (
                        2,
                        RawCurve2d::Line {
                            point: [ua, vb],
                            direction: [1., 0.],
                            magnitude: 1. / width,
                        },
                    ),
                    (
                        3,
                        RawCurve2d::BSpline {
                            degree: 1,
                            points: vec![[ua, va], [ua, vb]],
                            multiplicities: vec![2, 2],
                            knots: vec![0., 1.],
                            weights: None,
                        },
                    ),
                ],
            )]),
            std::collections::BTreeMap::from([(0, vec![0, 1, 2, 3])]),
            (1., 1.),
            Some(0.002),
        )
    }

    impl Part {
        // Build the same per-edge selections as the STEP reader for synthetic topology.
        fn with_test_pcurves(
            self,
            pcurves: std::collections::BTreeMap<usize, Vec<(usize, RawCurve2d)>>,
            primary: std::collections::BTreeMap<usize, Vec<usize>>,
            units: (f64, f64),
            uncertainty: Option<f64>,
        ) -> Self {
            let mut trims = std::collections::BTreeMap::new();
            for (&face, slots) in &primary {
                for &slot in slots {
                    let (edge, raw) = &pcurves[&face][slot];
                    let selected = (crate::brep::TrimCarrier::Faces(vec![face]), raw.clone());
                    if trims.insert(*edge, Some(selected)).is_some() {
                        trims.insert(*edge, None);
                    }
                }
            }
            let mut p = self.with_file_pcurves(pcurves, primary, units, uncertainty);
            p.measure_trims = trims;
            p
        }
    }

    #[test]
    fn master_trim_and_projected_boundary_both_integrate() {
        let source = include_str!("../../tests/fixtures/master-trim-square.step");
        let unmarked = source.replace(".PCURVE_S1.", ".CURVE_3D.");
        let wide = source.replace("0.0004", "0.04");
        let narrow = source.replace("0.0004", "0.0012");
        let crossed = source.replace("0.0004", "2.4");
        // The lower edge is y=2h*x*(1-x), so the retained area is 1-h/3.
        // Its first y-moment is 1/2-h²/15. Projection encloses the unit square.
        for (text, h, preferred) in [
            (source, 0.0004, true),
            (unmarked.as_str(), 0., false),
            (narrow.as_str(), 0.0012, true),
            // A bow of 0.04 strays 0.02 from the straight edge, beyond the file's 1e-3, and
            // the edge lies on the plane, so the face is measured on it (#730).
            (wide.as_str(), 0., false),
            // The larger bow crosses the opposite coedge twice.
            (crossed.as_str(), 0., false),
        ] {
            let area = 1. - h / 3.;
            let y = (0.5 - h * h / 15.) / area;
            for moments_first in [true, false] {
                let part = crate::step::read_step(text.as_bytes()).unwrap();
                if !moments_first {
                    assert!((part.face_mass(0).unwrap()[0] - area).abs() < 1e-12);
                }
                let moments = part.face_moments(0).unwrap();
                assert_eq!(moments.area, part.face_mass(0).unwrap()[0]);
                assert!((moments.area - area).abs() < 1e-12);
                assert!(geom::dist(moments.centroid, [0.5, y, 0.]) < 1e-12);
                assert_eq!(
                    part.cache[0].mass.get().unwrap().method != BoundaryMethod::Projected,
                    preferred
                );
            }
        }
    }

    #[test]
    fn preferred_trim_rescues_a_nearly_singular_projection() {
        let eps: f64 = 0.00002;
        let (a, b) = (0.00001, 1.);
        let primitive = |v: f64| {
            0.5 * v * (eps * eps + 4. * v * v).sqrt() + eps * eps / 4. * (2. * v / eps).asinh()
        };
        let area = 1.2 * (primitive(b) - primitive(a));
        let flux = -1.2 * eps * (b * b * b - a * a * a) / 3.;
        // Resolve the reference integrand near v=0, independently of GK.
        let n = 131072;
        let h = (b - a) / n as f64;
        let integrate = |power: i32| {
            let mut s = 0.;
            for j in 0..=n {
                let v = a + h * j as f64;
                let w = if j == 0 || j == n {
                    1.
                } else if j % 2 == 0 {
                    2.
                } else {
                    4.
                };
                s += w * v.powi(power) * (eps * eps + 4. * v * v).sqrt();
            }
            s * h / 3.
        };
        let means: [f64; 4] = std::array::from_fn(|j| integrate(j as i32 + 1) / integrate(0));
        let [v, v2, v3, v4] = means;
        let var = v2 - v * v;
        let cross = v3 - v * v2;
        let centre = [1. + v, eps * v, v2];
        let q = [
            [area * (0.12 + var), area * eps * var, area * cross],
            [area * eps * var, area * eps * eps * var, area * eps * cross],
            [area * cross, area * eps * cross, area * (v4 - v2 * v2)],
        ];
        let p = narrow_parabola();
        assert!(p.integration_pcurves(0).is_some(), "eligible primary trim");
        let mass = p.face_mass(0).expect("preferred trim has area");
        assert!(
            p.cache[0].mass.get().unwrap().method != BoundaryMethod::Projected,
            "the eligible master supplies the area"
        );
        assert!((mass[0] - area).abs() < 1e-9 * area, "{mass:?} {area}");
        assert!(
            (mass[1] - flux).abs() < 1e-9 * flux.abs(),
            "{mass:?} {flux}"
        );
        let p = narrow_parabola();
        let m = p
            .face_moments(0)
            .expect("cold moments recover canonical mass first");
        assert_eq!(p.face_mass(0), Some(mass));
        assert!((m.area - area).abs() < 1e-9 * area);
        assert!(geom::dist(m.centroid, centre) < 1e-10, "{m:?} {centre:?}");
        for i in 0..3 {
            for j in 0..3 {
                assert!(
                    (m.second_moments[i][j] - q[i][j]).abs() < 1e-9 * area * 0.03,
                    "{m:?} {q:?}"
                );
            }
        }
        // Absence or ambiguity of an explicit master is not permission to use any pcurve.
        let p = narrow_parabola();
        let raw = std::collections::BTreeMap::from([(0, p.file_pcurves(0).to_vec())]);
        let p = p.with_test_pcurves(raw, Default::default(), (1., 1.), Some(0.002));
        assert!(p.face_mass(0).is_none());
        let p = narrow_parabola();
        let raw = std::collections::BTreeMap::from([(0, p.file_pcurves(0).to_vec())]);
        let p = p.with_test_pcurves(
            raw,
            std::collections::BTreeMap::from([(0, vec![0, 1, 2])]),
            (1., 1.),
            Some(0.002),
        );
        // The fourth edge uses its spatial curve. Its normal offset projects to
        // the same polynomial boundary, so the mixed loop has the analytic area.
        let mixed = p.face_mass(0).unwrap()[0];
        assert!((mixed - area).abs() < 1e-8 * area, "{mixed} {area}");
        let p = narrow_parabola();
        let raw = std::collections::BTreeMap::from([(0, p.file_pcurves(0).to_vec())]);
        let p = p.with_test_pcurves(
            raw,
            std::collections::BTreeMap::from([(0, vec![0, 1, 2, 3, 0])]),
            (1., 1.),
            Some(0.002),
        );
        assert!(p.face_mass(0).is_none());
    }

    // S(u,v) = (width*u + v, eps*v, v²), with u in [0.2,0.8].
    fn narrow_parabola_area(width: f64) -> f64 {
        let eps: f64 = 0.001;
        let primitive = |v: f64| {
            0.5 * v * (eps * eps + 4. * v * v).sqrt() + eps * eps / 4. * (2. * v / eps).asinh()
        };
        0.6 * width * (primitive(0.005) - primitive(0.001))
    }

    #[test]
    fn the_selected_parabolic_patch_outlives_the_spatial_diagonal_guard() {
        // The specialised same-parameter formulation refuses this discrepancy,
        // but the file still selects a valid rectangular trim on the parabola.
        let original = narrow_parabola_with_width(1.);
        assert!(original.integration_pcurves(0).is_none());
        assert!((original.face_mass(0).unwrap()[0] - narrow_parabola_area(1.)).abs() < 1e-13);

        let p = narrow_parabola_with_width(2.);
        assert!(p.integration_pcurves(0).is_some());
        let mut raw = p.file_pcurves(0).to_vec();
        // Same endpoints and knot domain as the lower horizontal edge, but a
        // quadratic interior bulge into the surface. Endpoint checks alone pass.
        raw[0].1 = RawCurve2d::BSpline {
            degree: 2,
            points: vec![[0.2, 0.001], [0.5, 0.5], [0.8, 0.001]],
            multiplicities: vec![3, 3],
            knots: vec![0., 1.2],
            weights: None,
        };
        let mut edges = p.edges.clone();
        // Make the tested edge agree exactly at both ends, not merely within
        // STEP's connectivity precision. The other offset edges still require recovery.
        let start = p.faces[0].surface.value(0.2, 0.001);
        let end = p.faces[0].surface.value(0.8, 0.001);
        edges[0].start = start;
        edges[0].end = end;
        edges[0].curve = Curve::Line {
            origin: start,
            dir: [1., 0., 0.],
        };
        edges[0].samples = vec![start, end];
        let p = Part::new(p.faces.clone(), edges, vec![]).with_test_pcurves(
            std::collections::BTreeMap::from([(0, raw)]),
            std::collections::BTreeMap::from([(0, vec![0, 1, 2, 3])]),
            (1., 1.),
            Some(0.002),
        );
        let pc = raw_param_curve(&p.file_pcurves(0)[0].1).unwrap();
        for (t, end) in [(0., p.edges[0].start), (1.2, p.edges[0].end)] {
            let uv = pc.value(t);
            assert!(geom::dist(p.faces[0].surface.value(uv[0], uv[1]), end) < 1e-14);
        }
        assert!(
            master_deviation(&p.faces[0].surface, &pc, &p.edges[0].curve, 0., 1.2).unwrap()
                / p.face_bounds(0).diagonal()
                > 0.001
        );
        assert!(p.integration_pcurves(0).is_none());
        assert!(p.face_mass(0).is_none());
        assert!(p.face_moments(0).is_none());
    }

    #[test]
    fn a_thin_declared_region_has_its_own_area_despite_the_spatial_strip_guard() {
        // Retain the previous recovery regression's exact width-two geometry.
        // Its box is long, but the ~2.4e-5 mm strip is narrower than its offset.
        let p = narrow_parabola_with_width(2.);
        let trim = p
            .integration_pcurves(0)
            .expect("diagonal and endpoint checks pass");
        assert!(trim.maximum_deviation / p.face_bounds(0).diagonal() < 0.001);
        let paths: Vec<_> = trim
            .curves
            .iter()
            .map(|(e, c)| {
                let ed = &p.edges[*e];
                let (a, b) =
                    edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
                (c.clone(), a, b)
            })
            .collect();
        let Surface::Freeform { surface, .. } = &p.faces[0].surface else {
            unreachable!()
        };
        let perimeter = master_boundary_length(&p.faces[0].surface, surface, &paths).unwrap();
        let area = narrow_parabola_area(2.);
        assert!(trim.maximum_deviation * perimeter / area > 0.001);
        assert!((p.face_mass(0).unwrap()[0] - area).abs() < 1e-13);
        assert!((p.face_moments(0).unwrap().area - area).abs() < 1e-13);
    }

    #[test]
    fn concurrent_first_queries_share_the_boundary_choice() {
        let expected = narrow_parabola().face_moments(0).unwrap();
        for _ in 0..8 {
            let p = narrow_parabola();
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                let mass = scope.spawn(|| {
                    barrier.wait();
                    p.face_mass(0).unwrap()
                });
                let moments = scope.spawn(|| {
                    barrier.wait();
                    p.face_moments(0).unwrap()
                });
                let mass = mass.join().unwrap();
                let moments = moments.join().unwrap();
                assert_eq!(mass[0], moments.area);
                assert_eq!(moments.area, expected.area);
                assert_eq!(moments.centroid, expected.centroid);
                assert_eq!(moments.second_moments, expected.second_moments);
                assert!(p.cache[0].mass.get().unwrap().method != BoundaryMethod::Projected);
            });
        }
    }

    #[test]
    fn declared_quadratic_area_survives_a_cancelled_kronrod_difference() {
        let density = |u: f64| {
            let slope = 1.5095219760903635 + 20. * (2. * u - 1.);
            Some([slope.hypot(1.)])
        };
        let rule = IntegralRule {
            components: Components::Prefix(1),
            observe_mass: None,
        };
        let ([area], _) = integrate_inner(&[0., 1.], 1e-11, density, rule).unwrap();
        assert!((area - 10.161624931776833).abs() < 1e-11, "{area}");
    }

    #[test]
    fn inner_quadrature_refuses_an_unresolved_singularity() {
        let rule = IntegralRule {
            components: Components::Prefix(1),
            observe_mass: None,
        };
        assert!(
            integrate_inner(&[0., 1.], 1e-12, |t| Some([1. / (t - 0.3).powi(2)]), rule).is_none()
        );
        assert_eq!(
            integrate_inner(&[0.2], 0., |t| Some([t.exp()]), rule),
            Some(([0.], 0.))
        );
        let (got, error) = integrate_inner(&[0., 1.], 1e-12, |t| Some([t.exp()]), rule).unwrap();
        assert!((got[0] - (1f64.exp() - 1.)).abs() < 1e-12 && error <= 1e-12);
    }
    #[test]
    fn writing_preserves_source_master_slots_without_any_mass_query() {
        let p = narrow_parabola();
        // Two distinct raw slots on each edge let both S1 and S2 be exercised.
        let raw = p
            .file_pcurves(0)
            .iter()
            .flat_map(|pc| [pc.clone(), pc.clone()])
            .collect();
        let p = p.with_test_pcurves(
            std::collections::BTreeMap::from([(0, raw)]),
            Default::default(),
            (1., 1.),
            Some(0.002),
        );
        let options = crate::brep_write::WriteOptions::new("source master slots");
        let (bytes, report) = crate::brep_write::write_step(&p, &options).unwrap();
        assert!(report.pcurves_not_written.is_empty());
        assert!(p.cache[0].mass.get().is_none());
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(text.matches(".CURVE_3D.").count(), 4);
        for master in [".CURVE_3D.", ".PCURVE_S1.", ".PCURVE_S2."] {
            let source = text.replace(".CURVE_3D.", master);
            let part = crate::step::read_step(source.as_bytes()).unwrap();
            assert!(part.cache[0].mass.get().is_none(), "no prior recovery");
            for kind in ["BSPLINE", "BEZIER"] {
                // This single-span polynomial is also an exact Bézier patch.
                // Build the same retained source metadata for either native kind.
                let mut faces = part.faces.clone();
                let Surface::Freeform { kind: native, .. } = &mut faces[0].surface else {
                    unreachable!()
                };
                *native = kind;
                let expected_slots = match master {
                    ".PCURVE_S1." => vec![0, 2, 4, 6],
                    ".PCURVE_S2." => vec![1, 3, 5, 7],
                    _ => vec![],
                };
                let slots: Vec<_> = (0..part.file_pcurves(0).len())
                    .filter(|&slot| part.master_pcurve(0, slot))
                    .collect();
                assert_eq!(slots, expected_slots, "reader retains the source choice");
                let raw = std::collections::BTreeMap::from([(0, part.file_pcurves(0).to_vec())]);
                let part = Part::new(faces, part.edges.clone(), vec![]).with_test_pcurves(
                    raw,
                    std::collections::BTreeMap::from([(0, slots)]),
                    (1., 1.),
                    Some(0.002),
                );
                assert!(part.cache[0].mass.get().is_none());
                let (written, report) = crate::brep_write::write_step(&part, &options).unwrap();
                assert!(report.pcurves_not_written.is_empty());
                assert!(
                    part.cache[0].mass.get().is_none(),
                    "writing must not query mass"
                );
                let written = String::from_utf8(written).unwrap();
                for flag in [".CURVE_3D.", ".PCURVE_S1.", ".PCURVE_S2."] {
                    assert_eq!(
                        written.matches(flag).count(),
                        if flag == master { 4 } else { 0 },
                        "source {master}, written {flag}"
                    );
                }
            }
        }
    }

    #[test]
    fn step_master_selection_and_rigid_motion_survive_the_retry() {
        let p = narrow_parabola();
        let raw = std::collections::BTreeMap::from([(0, p.file_pcurves(0).to_vec())]);
        let p = p.with_test_pcurves(raw, Default::default(), (1., 1.), Some(0.002));
        let (bytes, report) = crate::brep_write::write_step(
            &p,
            &crate::brep_write::WriteOptions::new("synthetic near-parallel tangents"),
        )
        .unwrap();
        assert!(report.pcurves_not_written.is_empty());
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains(".CURVE_3D."));
        // Author both STEP variants from our own polynomial geometry. The master
        // designation, not the mere presence of a pcurve, enables recovery.
        let unselected = crate::step::read_step(text.as_bytes()).unwrap();
        assert!(unselected.face_mass(0).is_none());
        let text = text.replace(".CURVE_3D.", ".PCURVE_S1.");
        let selected = crate::step::read_step(text.as_bytes()).unwrap();
        let m = selected
            .face_moments(0)
            .expect("reader retains explicit master");
        let (bytes, _) = crate::brep_write::write_step(
            &selected,
            &crate::brep_write::WriteOptions::new("recovered trim"),
        )
        .unwrap();
        let back = crate::step::read_step(&bytes).unwrap();
        let again = back
            .face_moments(0)
            .expect("writing preserves recovered master");
        assert!((again.area - m.area).abs() < 1e-9 * m.area);
        let fresh = crate::step::read_step(text.as_bytes()).unwrap();
        let (fresh_bytes, _) = crate::brep_write::write_step(
            &fresh,
            &crate::brep_write::WriteOptions::new("recovered trim"),
        )
        .unwrap();
        assert!(
            fresh.cache[0].mass.get().is_none(),
            "writing must not integrate"
        );
        assert_eq!(
            bytes, fresh_bytes,
            "written output must not depend on prior mass queries"
        );
        let at = [
            [0., -1., 0., 123.456],
            [1., 0., 0., -78.9],
            [0., 0., 1., 41.3],
        ];
        let moved = selected.transformed(&at).unwrap();
        let got = moved
            .face_moments(0)
            .expect("master metadata follows rigid motion");
        assert!((got.area - m.area).abs() < 1e-9 * m.area);
        let point = [
            -m.centroid[1] + at[0][3],
            m.centroid[0] + at[1][3],
            m.centroid[2] + at[2][3],
        ];
        assert!(geom::dist(got.centroid, point) < 1e-9);
        let q = std::array::from_fn::<_, 3, _>(|i| {
            std::array::from_fn::<_, 3, _>(|j| {
                (0..3)
                    .flat_map(|k| (0..3).map(move |l| at[i][k] * m.second_moments[k][l] * at[j][l]))
                    .sum::<f64>()
            })
        });
        for (row, want) in got.second_moments.iter().zip(q) {
            for (value, want) in row.iter().zip(want) {
                assert!((value - want).abs() < 1e-9 * m.area * 0.03);
            }
        }
    }
}
