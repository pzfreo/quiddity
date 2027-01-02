//! Rational B-spline curves and surfaces: evaluation, point inversion and ray intersection.
//!
//! Every surface the analytic set does not cover (B-splines, extrusions, revolutions) reaches the
//! recognisers in this form, via `step-io`'s exact NURBS conversion.

use super::geom::{self, COORD_FLOOR, V3};

mod offset;
pub use offset::OffsetSurface;

fn find_span(knots: &[f64], degree: usize, n: usize, t: f64) -> usize {
    // n = number of control points; valid spans are degree..n-1: the last whose knot is <= t.
    // The domain ends at knots[n]. Where knots before it have the same value, the spans between
    // them are empty, and its end belongs to the last span with a length.
    let end = knots[n];
    degree + knots[degree + 1..n.max(degree + 1)].partition_point(|&k| k <= t && k < end)
}

/// OpenCascade's largest B-spline degree; basis values live on the stack up to it.
pub const MAX_DEGREE: usize = 25;

/// Up to `MAX_DEGREE + 1` basis values, read as a slice.
#[derive(Clone, Copy)]
struct Basis {
    values: [f64; MAX_DEGREE + 1],
    len: usize,
}

impl std::ops::Deref for Basis {
    type Target = [f64];
    fn deref(&self) -> &[f64] {
        &self.values[..self.len]
    }
}

/// The `degree + 1` non-zero basis functions at *t* in *span* (Piegl & Tiller A2.2).
fn basis(knots: &[f64], degree: usize, span: usize, t: f64) -> Basis {
    if t.is_finite() {
        match degree {
            0 => return basis_in::<1>(knots, 0, span, t),
            1 => return basis_in::<2>(knots, 1, span, t),
            2 => return basis_in::<3>(knots, 2, span, t),
            3 => return basis_in::<4>(knots, 3, span, t),
            _ => {}
        }
    }
    if degree < SMALL_DEGREE {
        return basis_in::<SMALL_DEGREE>(knots, degree, span, t);
    }
    basis_in::<{ MAX_DEGREE + 1 }>(knots, degree, span, t)
}

/// Degrees below this (nearly all) work in arrays this long rather than `MAX_DEGREE + 1`, so
/// a basis does not clear hundreds of bytes it never reads. The same numbers either way.
const SMALL_DEGREE: usize = 8;

/// [`basis`], working in arrays of `N > degree`.
#[inline]
fn basis_in<const N: usize>(knots: &[f64], degree: usize, span: usize, t: f64) -> Basis {
    let mut n = [0.0; N];
    let mut left = [0.0; N];
    let mut right = [0.0; N];
    n[0] = 1.0;
    for j in 1..=degree {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom.abs() < 1e-300 {
                0.0
            } else {
                n[r] / denom
            };
            n[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        n[j] = saved;
    }
    let mut values = [0.0; MAX_DEGREE + 1];
    values[..N].copy_from_slice(&n);
    Basis {
        values,
        len: degree + 1,
    }
}

/// [`basis`] of *degree*, and of the degree below it: A2.2 builds each degree from the one
/// below, so the lower one is its last step but one, the same numbers `basis` gives it, for
/// one pass instead of two.
fn basis_and_lower(knots: &[f64], degree: usize, span: usize, t: f64) -> (Basis, Basis) {
    if t.is_finite() {
        match degree {
            0 => return basis_and_lower_in::<1>(knots, 0, span, t),
            1 => return basis_and_lower_in::<2>(knots, 1, span, t),
            2 => return basis_and_lower_in::<3>(knots, 2, span, t),
            3 => return basis_and_lower_in::<4>(knots, 3, span, t),
            _ => {}
        }
    }
    if degree < SMALL_DEGREE {
        return basis_and_lower_in::<SMALL_DEGREE>(knots, degree, span, t);
    }
    basis_and_lower_in::<{ MAX_DEGREE + 1 }>(knots, degree, span, t)
}

/// [`basis_and_lower`], working in arrays of `N > degree`.
#[inline]
fn basis_and_lower_in<const N: usize>(
    knots: &[f64],
    degree: usize,
    span: usize,
    t: f64,
) -> (Basis, Basis) {
    let mut n = [0.0; N];
    let mut left = [0.0; N];
    let mut right = [0.0; N];
    n[0] = 1.0;
    let mut below = n;
    for j in 1..=degree {
        below = n;
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom.abs() < 1e-300 {
                0.0
            } else {
                n[r] / denom
            };
            n[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        n[j] = saved;
    }
    let read = |n: [f64; N], len: usize| {
        let mut values = [0.0; MAX_DEGREE + 1];
        values[..N].copy_from_slice(&n);
        Basis { values, len }
    };
    (read(n, degree + 1), read(below, degree))
}

/// The basis functions and their first derivatives at *t* in *span*.
fn basis_and_derivative(knots: &[f64], degree: usize, span: usize, t: f64) -> (Basis, Basis) {
    let (n, lower) = basis_and_lower(knots, degree, span, t);
    (n, differentiate(knots, degree, span, &lower))
}

fn differentiate(knots: &[f64], degree: usize, span: usize, lower: &Basis) -> Basis {
    let mut d = Basis {
        values: [0.0; MAX_DEGREE + 1],
        len: degree + 1,
    };
    if degree == 0 {
        return d;
    }
    // dN(i,p) = p (N(i,p-1) / (k[i+p]-k[i]) - N(i+1,p-1) / (k[i+p+1]-k[i+1])), N(·,p-1) from
    // the same pass.
    let p = degree as f64;
    let ratio = |num: f64, den: f64| if den.abs() < 1e-300 { 0.0 } else { num / den };
    for j in 0..=degree {
        let i = span - degree + j;
        let left = if j >= 1 { lower[j - 1] } else { 0.0 };
        let right = if j < degree { lower[j] } else { 0.0 };
        d.values[j] = p
            * (ratio(left, knots[i + degree] - knots[i])
                - ratio(right, knots[i + degree + 1] - knots[i + 1]));
    }
    d
}

/// Up to `MAX_DEGREE + 1` homogeneous Bézier control points, read as a slice.
#[derive(Clone, Copy)]
pub(crate) struct Bezier {
    points: [[f64; 4]; MAX_DEGREE + 1],
    len: usize,
}

impl std::ops::Deref for Bezier {
    type Target = [[f64; 4]];
    fn deref(&self) -> &[[f64; 4]] {
        &self.points[..self.len]
    }
}

impl Bezier {
    /// A quadratic piece from its homogeneous control points.
    pub(crate) fn quadratic(ctrl: [[f64; 4]; 3]) -> Bezier {
        let mut points = [[0.0; 4]; MAX_DEGREE + 1];
        points[..3].copy_from_slice(&ctrl);
        Bezier { points, len: 3 }
    }

    /// The piece seen from *q*, which becomes the origin, its largest weight 1: products of two
    /// tiny weights would vanish.
    fn seen_from(&self, q: V3) -> Bezier {
        let heaviest = self.iter().map(|h| h[3]).fold(0.0, f64::max);
        let mut out = *self;
        for h in &mut out.points[..self.len] {
            let w = h[3] / heaviest;
            *h = std::array::from_fn(|k| h[k] / heaviest - q.get(k).map_or(0.0, |x| x * w));
        }
        out
    }

    /// Whether the piece is proven to stay at least *bound* from the origin: with P/w its points,
    /// |P|² - bound² w² is a polynomial, at least 0 where its Bernstein coefficients are.
    fn stays_off(&self, bound: f64) -> bool {
        let p = self.len - 1;
        let mut binomial = [1.0; MAX_DEGREE + 1];
        for i in 1..=p {
            binomial[i] = binomial[i - 1] * (p + 1 - i) as f64 / i as f64;
        }
        (0..=2 * p).all(|k| {
            // The coefficient times the binomial of 2p over k, which is positive.
            let coefficient: f64 = (k.saturating_sub(p)..=k.min(p))
                .map(|i| {
                    let (a, b) = (self[i], self[k - i]);
                    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                    binomial[i] * binomial[k - i] * (dot - bound * bound * a[3] * b[3])
                })
                .sum();
            coefficient >= 0.0
        })
    }

    /// The two halves of the piece, by de Casteljau at its parameter midpoint.
    pub(crate) fn halves(&self) -> (Bezier, Bezier) {
        let n = self.len;
        let mut level = self.points;
        let (mut left, mut right) = (*self, *self);
        left.points[0] = level[0];
        right.points[n - 1] = level[n - 1];
        for r in 1..n {
            for k in 0..n - r {
                level[k] = std::array::from_fn(|c| 0.5 * (level[k][c] + level[k + 1][c]));
            }
            left.points[r] = level[0];
            right.points[n - 1 - r] = level[n - 1 - r];
        }
        (left, right)
    }
}

/// The least distance from *q* to rational Bézier pieces of positive weights, or *best* if none
/// is nearer. Every piece is halved until it holds a
/// nearer point, or is proven to hold none nearer by more than 1e-12 of the distance from *q* to
/// the farthest control point, so no minimum can be missed. NaN if a piece can't be settled, or has
/// a weight that isn't positive, whose control points bound nothing.
pub(crate) fn nearest_of<'a>(
    pieces: impl Iterator<Item = &'a Bezier>,
    q: V3,
    mut best: f64,
) -> f64 {
    // A halving also halves the control polygon, once the weights are even: about 45 reach the
    // tolerance, and the rest are for strongly weighted pieces.
    const MAX_HALVINGS: usize = 200;
    let off = |h: &[f64; 4]| geom::norm([h[0], h[1], h[2]]) / h[3];
    let mut open: Vec<(Bezier, usize)> = Vec::new();
    for piece in pieces {
        if !piece.iter().all(|h| h[3] > 0.0) {
            return f64::NAN;
        }
        open.push((piece.seen_from(q), 0));
    }
    let far = open
        .iter()
        .flat_map(|(b, _)| b.iter().map(off))
        .fold(0.0, f64::max);
    let tolerance = 1e-12 * far;
    while let Some((piece, halvings)) = open.pop() {
        best = best.min(off(&piece[0])).min(off(&piece[piece.len() - 1]));
        if best <= tolerance || piece.stays_off(best - tolerance) {
            continue;
        }
        if halvings == MAX_HALVINGS {
            return f64::NAN;
        }
        let (left, right) = piece.halves();
        open.extend([(left, halvings + 1), (right, halvings + 1)]);
    }
    best
}

/// A rational B-spline curve in world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsCurve {
    degree: usize,
    control_points: Vec<V3>,
    weights: Vec<f64>,
    knots: Vec<f64>,
    closed: bool,
    /// Samples over the domain seeding inversion, built on first use.
    table: std::sync::OnceLock<Vec<(f64, V3)>>,
}

/// The shortest knot step and the longest knot range taken. No real spline comes near either, and
/// beyond them the derivatives can't be computed.
const KNOT_STEP: f64 = 1e-30;
const KNOT_RANGE: f64 = 1e30;

/// Whether poles and weights can be calculated with ([`geom::usable`]). Weights can be too small
/// as well: a point is a quotient by their sum, and products of tiny ones vanish to 0 / 0.
fn usable<'a>(
    poles: impl IntoIterator<Item = &'a V3>,
    weights: impl IntoIterator<Item = &'a f64>,
) -> bool {
    poles.into_iter().all(geom::usable_point)
        && weights
            .into_iter()
            .all(|&w| w >= 1.0 / geom::LARGEST && geom::usable(w))
}

/// Two poles this close, in mm, are one point.
const SAME_POLE: f64 = 1e-6;

/// Whether the arrays describe a well-formed B-spline: `knots = n + degree + 1`, positive
/// weights, non-decreasing knots, a non-empty domain, and no knot repeated more than
/// `degree + 1` times. Degree 0 is a row of steps, where a knot may be repeated at will.
pub(crate) fn well_formed(degree: usize, n: usize, weights: usize, knots: &[f64]) -> bool {
    degree <= MAX_DEGREE
        && n > degree
        && weights == n
        && knots.len() == n + degree + 1
        && knots
            .windows(2)
            .all(|w| w[0] == w[1] || w[1] - w[0] >= KNOT_STEP)
        && knots[n + degree] - knots[0] <= KNOT_RANGE
        && knots[degree] < knots[n]
        && (degree == 0 || knots.windows(degree + 2).all(|w| w[0] < w[degree + 1]))
}

/// The poles *i* that a knot repeated `degree + 1` times before the last pole separates from pole
/// `i - 1`: the curve ends at the one and begins again at the other, so it is only whole if they
/// are one point. ISO 10303-42 allows no such knot, but where the poles meet it does no harm.
pub(crate) fn gaps(degree: usize, n: usize, knots: &[f64]) -> impl Iterator<Item = usize> {
    (1..n).filter(move |&i| knots[i] == knots[i + degree])
}

impl NurbsCurve {
    pub(crate) fn transform_points(&mut self, point: impl Fn(V3) -> V3) {
        for p in self.control_points.iter_mut() {
            *p = point(*p);
        }
        self.table = std::sync::OnceLock::new();
        self.closed = self.compute_closed();
    }

    /// The curve if it is whole: `None` if it breaks off at one of its [`gaps`] and goes on
    /// elsewhere, or if its poles or weights aren't [`usable`]. A curve from a file must pass this.
    pub(crate) fn whole(self) -> Option<Self> {
        let p = &self.control_points;
        let whole = gaps(self.degree, p.len(), &self.knots)
            .all(|i| geom::dist(p[i - 1], p[i]) <= SAME_POLE);
        (whole && usable(p, &self.weights)).then_some(self)
    }

    /// `None` for malformed arrays, so a bad file degrades to an unresolved curve rather than
    /// panicking in evaluation.
    pub fn new(
        degree: usize,
        control_points: Vec<V3>,
        weights: Vec<f64>,
        knots: Vec<f64>,
    ) -> Option<Self> {
        if !well_formed(degree, control_points.len(), weights.len(), &knots)
            || weights.iter().any(|w| *w <= 0.0)
        {
            return None;
        }
        let mut curve = NurbsCurve {
            degree,
            control_points,
            weights,
            knots,
            closed: false,
            table: std::sync::OnceLock::new(),
        };
        curve.closed = curve.compute_closed();
        Some(curve)
    }

    pub fn domain(&self) -> (f64, f64) {
        (
            self.knots[self.degree],
            self.knots[self.knots.len() - self.degree - 1],
        )
    }

    pub fn degree(&self) -> usize {
        self.degree
    }

    pub fn control_points(&self) -> &[V3] {
        &self.control_points
    }

    pub fn weights(&self) -> &[f64] {
        &self.weights
    }

    pub fn knots(&self) -> &[f64] {
        &self.knots
    }

    pub fn value(&self, t: f64) -> V3 {
        let (lo, hi) = self.domain();
        let t = t.clamp(lo, hi);
        let n = self.control_points.len();
        let span = find_span(&self.knots, self.degree, n, t);
        let b = basis(&self.knots, self.degree, span, t);
        let mut acc = [0.0; 4];
        for (j, bj) in b.iter().enumerate() {
            let i = span - self.degree + j;
            let w = self.weights[i] * bj;
            let c = self.control_points[i];
            acc = [
                acc[0] + c[0] * w,
                acc[1] + c[1] * w,
                acc[2] + c[2] * w,
                acc[3] + w,
            ];
        }
        [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]]
    }

    /// The exact first derivative (quotient rule on the homogeneous form).
    pub fn derivative(&self, t: f64) -> V3 {
        let (lo, hi) = self.domain();
        let t = t.clamp(lo, hi);
        let span = find_span(&self.knots, self.degree, self.control_points.len(), t);
        let (b, db) = basis_and_derivative(&self.knots, self.degree, span, t);
        let (mut a, mut a_t) = ([0.0; 4], [0.0; 4]);
        for j in 0..b.len() {
            let i = span - self.degree + j;
            let w = self.weights[i];
            let c = self.control_points[i];
            let h = [c[0] * w, c[1] * w, c[2] * w, w];
            for k in 0..4 {
                a[k] += b[j] * h[k];
                a_t[k] += db[j] * h[k];
            }
        }
        [0, 1, 2].map(|k| (a_t[k] - a_t[3] * a[k] / a[3]) / a[3])
    }
}

/// The distinct knots across a B-spline's domain, where its polynomial pieces meet.
pub fn breaks(knots: &[f64], degree: usize) -> Vec<f64> {
    let (lo, hi) = (knots[degree], knots[knots.len() - degree - 1]);
    let mut out: Vec<f64> = knots
        .iter()
        .copied()
        .filter(|k| (lo..=hi).contains(k))
        .collect();
    out.dedup();
    out
}

impl NurbsCurve {
    /// The homogeneous (`[w·x, w·y, w·z, w]`) Bézier control points of the curve over `[a, b]`,
    /// which must lie within one knot span of the domain: the blossom at `a` repeated `degree - j`
    /// times and `b` repeated `j` times, for each `j`.
    pub(crate) fn bezier_on(&self, a: f64, b: f64) -> Bezier {
        let p = self.degree;
        // The midpoint can round up to the next span at adjacent knots.
        // find_span takes the right-hand limit at an interior knot.
        let span = find_span(&self.knots, p, self.control_points.len(), a.min(b));
        let mut out = Bezier {
            points: [[0.0; 4]; MAX_DEGREE + 1],
            len: p + 1,
        };
        for j in 0..=p {
            let mut d = [[0.0; 4]; MAX_DEGREE + 1];
            for (k, dk) in d.iter_mut().enumerate().take(p + 1) {
                let (c, w) = (
                    self.control_points[span - p + k],
                    self.weights[span - p + k],
                );
                *dk = [c[0] * w, c[1] * w, c[2] * w, w];
            }
            for r in 1..=p {
                let u = if r <= p - j { a } else { b };
                for k in (r..=p).rev() {
                    let i = span - p + k;
                    let alpha = (u - self.knots[i]) / (self.knots[i + p + 1 - r] - self.knots[i]);
                    d[k] = std::array::from_fn(|c| (1.0 - alpha) * d[k - 1][c] + alpha * d[k][c]);
                }
            }
            out.points[j] = d[p];
        }
        out
    }

    pub fn breaks(&self) -> Vec<f64> {
        breaks(&self.knots, self.degree)
    }

    /// Whether the curve ends where it starts, so that it can be run round as a periodic curve.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    // Control points are private and transformed only by transform_points,
    // which refreshes this scale-dependent endpoint test after every change.
    fn compute_closed(&self) -> bool {
        let (lo, hi) = self.domain();
        let size = self
            .control_points
            .iter()
            .flatten()
            .fold(1.0f64, |m, c| m.max(c.abs()));
        geom::dist(self.value(lo), self.value(hi)) <= 1e-9 * size
    }

    fn inverse_table(&self) -> &[(f64, V3)] {
        self.table.get_or_init(|| self.inversion_samples())
    }

    /// Closest sampled seed and its refined foot within a single native parameter interval.
    pub(crate) fn trimmed_distance(&self, p: V3, lo: f64, hi: f64, ends: [V3; 2]) -> f64 {
        let squared = |q| {
            let delta = geom::sub(p, q);
            geom::dot(delta, delta)
        };
        let (mut minimum, mut t) = (squared(ends[0]), lo);
        let upper = squared(ends[1]);
        if upper < minimum {
            (minimum, t) = (upper, hi);
        }
        let table = self.inverse_table();
        let first = table.partition_point(|&(t, _)| t <= lo);
        let last = table.partition_point(|&(t, _)| t < hi);
        for &(candidate, q) in &table[first.min(last)..last] {
            let distance = squared(q);
            if distance < minimum {
                (minimum, t) = (distance, candidate);
            }
        }
        // Gauss–Newton linearizes C(t) along its tangent. Keep the best actual
        // point along the way, including the endpoints and the discrete seed.
        for _ in 0..30 {
            let q = self.value(t);
            minimum = minimum.min(squared(q));
            let d = self.derivative(t);
            let dd = geom::dot(d, d);
            if dd < 1e-300 {
                break;
            }
            let next = (t + geom::dot(geom::sub(p, q), d) / dd).clamp(lo, hi);
            if (next - t).abs() < 1e-15 * (1.0 + t.abs()) {
                break;
            }
            t = next;
        }
        minimum.sqrt()
    }

    /// Four independent evaluations in one knot span. Every lane retains
    /// basis_in's recurrence and value's homogeneous accumulation order.
    fn values_four<const N: usize>(&self, span: usize, ts: [f64; 4]) -> [V3; 4] {
        let mut basis = [[0.; 4]; N];
        let mut left = [[0.; 4]; N];
        let mut right = [[0.; 4]; N];
        basis[0] = [1.; 4];
        for j in 1..N {
            for (lane, &t) in ts.iter().enumerate() {
                left[j][lane] = t - self.knots[span + 1 - j];
                right[j][lane] = self.knots[span + j] - t;
            }
            let mut saved = [0.; 4];
            for k in 0..j {
                for (lane, saved) in saved.iter_mut().enumerate() {
                    let denominator = right[k + 1][lane] + left[j - k][lane];
                    let temp = if denominator.abs() < 1e-300 {
                        0.
                    } else {
                        basis[k][lane] / denominator
                    };
                    basis[k][lane] = *saved + right[k + 1][lane] * temp;
                    *saved = left[j - k][lane] * temp;
                }
            }
            basis[j] = saved;
        }
        let mut acc = [[0.; 4]; 4];
        for (j, values) in basis.iter().enumerate() {
            let i = span + 1 - N + j;
            let point = self.control_points[i];
            for (lane, &value) in values.iter().enumerate() {
                let w = self.weights[i] * value;
                acc[0][lane] += point[0] * w;
                acc[1][lane] += point[1] * w;
                acc[2][lane] += point[2] * w;
                acc[3][lane] += w;
            }
        }
        std::array::from_fn(|lane| {
            [
                acc[0][lane] / acc[3][lane],
                acc[1][lane] / acc[3][lane],
                acc[2][lane] / acc[3][lane],
            ]
        })
    }

    fn inversion_samples(&self) -> Vec<(f64, V3)> {
        let (lo, hi) = self.domain();
        let t = |i| lo + (hi - lo) * i as f64 / 512_f64;
        if self.degree > 3 || !lo.is_finite() || !hi.is_finite() || !(hi - lo).is_finite() {
            return (0..=512).map(|i| (t(i), self.value(t(i)))).collect();
        }
        let mut table = Vec::with_capacity(513);
        for start in (0..512).step_by(4) {
            let ts: [f64; 4] = std::array::from_fn(|lane| t(start + lane));
            let clipped = ts.map(|t| t.clamp(lo, hi));
            let spans =
                clipped.map(|t| find_span(&self.knots, self.degree, self.control_points.len(), t));
            let values = if spans.iter().all(|&s| s == spans[0]) {
                match self.degree {
                    0 => self.values_four::<1>(spans[0], clipped),
                    1 => self.values_four::<2>(spans[0], clipped),
                    2 => self.values_four::<3>(spans[0], clipped),
                    _ => self.values_four::<4>(spans[0], clipped),
                }
            } else {
                ts.map(|t| self.value(t))
            };
            table.extend(ts.into_iter().zip(values));
        }
        let last = t(512);
        table.push((last, self.value(last)));
        table
    }

    /// The parameter of the curve point nearest *p*: the closest of a dense sampling, refined
    /// by Newton steps on the squared distance. On a closed curve the steps run on across the
    /// seam (the seed for a point beside it may be the seam's other end), the nearest point
    /// they reach is kept (a seam with a corner can make them alternate), and its parameter is
    /// taken back into `[lo, hi)`.
    pub fn invert(&self, p: V3) -> f64 {
        let (lo, hi) = self.domain();
        let table = self.inverse_table();
        let mut t = table
            .iter()
            .map(|&(t, q)| (geom::dist(q, p), t))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            // The table always holds 513 samples.
            .map_or(lo, |(_, t)| t);
        let closed = self.is_closed() && hi > lo;
        let wrap = |t: f64| {
            if closed && !(lo..hi).contains(&t) {
                lo + (t - lo).rem_euclid(hi - lo)
            } else {
                t
            }
        };
        let at = |t: f64| self.value(wrap(t));
        let h = (hi - lo) * 1e-7;
        let mut best = (geom::dist(p, at(t)), t);
        for _ in 0..30 {
            let (ta, tb) = if closed {
                (t - h, t + h)
            } else {
                ((t - h).max(lo), (t + h).min(hi))
            };
            // Where the step is lost in the parameter's last digit the two points are one and give
            // no slope (#969).
            let d = if tb > ta {
                geom::scale(geom::sub(at(tb), at(ta)), 1.0 / (tb - ta))
            } else {
                self.derivative(wrap(t))
            };
            let dd = geom::dot(d, d);
            if dd < 1e-300 {
                break;
            }
            let step = geom::dot(geom::sub(p, at(t)), d) / dd;
            let next = if closed {
                t + step
            } else {
                (t + step).clamp(lo, hi)
            };
            if (next - t).abs() < 1e-15 * (1.0 + t.abs()) {
                t = next;
                break;
            }
            t = next;
            if closed {
                let off = geom::dist(p, at(t));
                if off < best.0 {
                    best = (off, t);
                }
            }
        }
        if closed && geom::dist(p, at(t)) > best.0 {
            t = best.1;
        }
        wrap(t)
    }
}

/// A rational B-spline surface, control points indexed `[u][v]`.
#[derive(Clone)]
pub struct NurbsSurface {
    pub degree_u: usize,
    pub degree_v: usize,
    pub control_points: Vec<Vec<V3>>,
    pub weights: Vec<Vec<f64>>,
    pub knots_u: Vec<f64>,
    pub knots_v: Vec<f64>,
    /// A sampled grid over the domain: seeds for inversion and ray intersection, built on
    /// first use so that reading a file pays nothing for surfaces no query touches.
    grid: std::sync::OnceLock<Grid>,
}

/// The surface's own data, without the grid: a cache built on first use, which would make the
/// output depend on which queries have been asked.
impl std::fmt::Debug for NurbsSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NurbsSurface")
            .field("degree_u", &self.degree_u)
            .field("degree_v", &self.degree_v)
            .field("control_points", &self.control_points)
            .field("weights", &self.weights)
            .field("knots_u", &self.knots_u)
            .field("knots_v", &self.knots_v)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default)]
struct Grid {
    us: Vec<f64>,
    vs: Vec<f64>,
    points: Vec<Vec<V3>>,
    /// Per cell: how far the surface strays from the cell's triangles (sampled).
    deviation: Vec<Vec<f64>>,
    /// Blocks of cells (`i0..i1`, `j0..j1`) with a box holding every seed their cells can
    /// give, so a ray tests only the cells of blocks it passes.
    blocks: Vec<(usize, usize, usize, usize, [V3; 2])>,
}

impl Grid {
    fn new(us: Vec<f64>, vs: Vec<f64>, points: Vec<Vec<V3>>, deviation: Vec<Vec<f64>>) -> Self {
        let mut blocks = Vec::new();
        for i0 in (0..us.len() - 1).step_by(BLOCK) {
            for j0 in (0..vs.len() - 1).step_by(BLOCK) {
                let (i1, j1) = (
                    (i0 + BLOCK).min(us.len() - 1),
                    (j0 + BLOCK).min(vs.len() - 1),
                );
                let (mut lo, mut hi, mut pad) =
                    ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3], 0.0f64);
                for i in i0..i1 {
                    for j in j0..j1 {
                        pad = pad.max(seed_pad(deviation[i][j]));
                        for p in [
                            points[i][j],
                            points[i + 1][j],
                            points[i + 1][j + 1],
                            points[i][j + 1],
                        ] {
                            for k in 0..3 {
                                lo[k] = lo[k].min(p[k]);
                                hi[k] = hi[k].max(p[k]);
                            }
                        }
                    }
                }
                let box_ = [lo.map(|c| c - pad), hi.map(|c| c + pad)];
                blocks.push((i0, i1, j0, j1, box_));
            }
        }
        Grid {
            us,
            vs,
            points,
            deviation,
            blocks,
        }
    }
}

/// Cells per block side.
const BLOCK: usize = 8;

/// Whether a ray reaches a box within `t_max`.
fn ray_meets(origin: V3, dir: V3, t_max: f64, [lo, hi]: [V3; 2]) -> bool {
    let (mut t0, mut t1) = (0.0f64, t_max);
    for i in 0..3 {
        if dir[i].abs() < 1e-300 {
            if origin[i] < lo[i] || origin[i] > hi[i] {
                return false;
            }
            continue;
        }
        let (a, b) = ((lo[i] - origin[i]) / dir[i], (hi[i] - origin[i]) / dir[i]);
        (t0, t1) = (t0.max(a.min(b)), t1.min(a.max(b)));
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// How far (mm) a hinted inversion may land from its point before a global search is tried.
const HINT_RETRY_DISTANCE: f64 = 0.05;

/// How many times a ray may halve a cell that strays from its triangles by more than a quarter
/// of its diagonal (where the grid's refinement stopped at `GRID_POINTS`).
const REFINE_DEPTH: usize = 6;

/// A crossing this near tangent (the cosine between ray and normal) is a graze: Newton's method
/// settles a touching ray within 1e-10 of its surface, where the cosine is still about
/// `sqrt(2e-10 / radius)`, and a ray this close to tangent may cross twice within a cell.
const GRAZING_COS: f64 = 1e-3;

/// Grid subdivisions per knot span in each direction, before any refinement.
const GRID_PER_SPAN: usize = 6;

/// The grid is refined until its cells' triangles stray from the surface by no more than this
/// fraction of the surface's size...
const GRID_DEVIATION: f64 = 1e-3;

/// ...or until it would have more points than this.
const GRID_POINTS: usize = 1 << 18;

fn grid_params(knots: &[f64], degree: usize, per_span: usize) -> Vec<f64> {
    let (lo, hi) = (knots[degree], knots[knots.len() - degree - 1]);
    let mut out = Vec::new();
    for w in breaks(knots, degree).windows(2) {
        for i in 0..per_span {
            out.push(w[0] + (w[1] - w[0]) * i as f64 / per_span as f64);
        }
    }
    out.push(hi);
    // Very coarse surfaces (one span) still need enough samples to seed Newton.
    let least = 16 * per_span / GRID_PER_SPAN;
    if out.len() <= least {
        out = (0..=least)
            .map(|i| lo + (hi - lo) * i as f64 / least as f64)
            .collect();
    }
    out
}

impl NurbsSurface {
    /// Express the same spline relative to a nearby origin before evaluating
    /// positions and derivatives. The parameter net and weights are unchanged.
    pub(crate) fn relative_to(&self, origin: V3) -> Option<Self> {
        Self::new(
            self.degree_u,
            self.degree_v,
            self.control_points
                .iter()
                .map(|row| row.iter().map(|p| geom::sub(*p, origin)).collect())
                .collect(),
            self.weights.clone(),
            self.knots_u.clone(),
            self.knots_v.clone(),
        )
    }

    pub(crate) fn transform_points(&mut self, point: impl Fn(V3) -> V3) {
        for p in self.control_points.iter_mut().flatten() {
            *p = point(*p);
        }
        self.grid = std::sync::OnceLock::new();
    }

    /// `None` for malformed arrays (see [`NurbsCurve::new`]).
    pub fn new(
        degree_u: usize,
        degree_v: usize,
        control_points: Vec<Vec<V3>>,
        weights: Vec<Vec<f64>>,
        knots_u: Vec<f64>,
        knots_v: Vec<f64>,
    ) -> Option<Self> {
        let nv = control_points.first().map_or(0, Vec::len);
        let rows_ok = control_points.len() == weights.len()
            && control_points
                .iter()
                .zip(&weights)
                .all(|(c, w)| c.len() == nv && w.len() == nv)
            && weights.iter().flatten().all(|w| *w > 0.0);
        if !rows_ok
            || !well_formed(degree_u, control_points.len(), weights.len(), &knots_u)
            || !well_formed(degree_v, nv, nv, &knots_v)
        {
            return None;
        }
        Some(NurbsSurface {
            degree_u,
            degree_v,
            control_points,
            weights,
            knots_u,
            knots_v,
            grid: std::sync::OnceLock::new(),
        })
    }

    /// [`NurbsCurve::whole`] for a surface: at a gap two rows of poles are one curve if the poles
    /// meet and their weights are in proportion.
    pub(crate) fn whole(self) -> Option<Self> {
        let (p, w) = (&self.control_points, &self.weights);
        let (nu, nv) = (p.len(), p[0].len());
        let proportional = |x: f64, y: f64| (x - y).abs() <= 1e-9 * x;
        let rows = gaps(self.degree_u, nu, &self.knots_u).all(|i| {
            (0..nv).all(|j| {
                geom::dist(p[i - 1][j], p[i][j]) <= SAME_POLE
                    && proportional(w[i - 1][j] * w[i][0], w[i][j] * w[i - 1][0])
            })
        });
        let columns = gaps(self.degree_v, nv, &self.knots_v).all(|j| {
            (0..nu).all(|i| {
                geom::dist(p[i][j - 1], p[i][j]) <= SAME_POLE
                    && proportional(w[i][j - 1] * w[0][j], w[i][j] * w[0][j - 1])
            })
        });
        (rows && columns && usable(p.iter().flatten(), w.iter().flatten())).then_some(self)
    }

    /// A box that certainly contains the surface: its control points' (the convex-hull property).
    pub fn control_bounds(&self) -> (V3, V3) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in self.control_points.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (lo, hi)
    }

    /// [`Self::control_bounds`] of the control points that weigh anywhere on `u` × `v`: by the
    /// convex hull property the box contains the surface over that region. A range not within
    /// the knots' domain (a lifted parameter round a closed surface) takes every control point
    /// along it.
    pub fn control_bounds_over(&self, u: (f64, f64), v: (f64, f64)) -> (V3, V3) {
        let rows = |knots: &[f64], degree: usize, n: usize, (a, b): (f64, f64)| {
            if n <= degree || knots.len() < n + degree + 1 {
                return 0..n;
            }
            let (lo, hi) = (knots[degree], knots[n]);
            if !(lo <= a && a <= b && b <= hi) {
                return 0..n;
            }
            find_span(knots, degree, n, a) - degree..find_span(knots, degree, n, b) + 1
        };
        let nu = self.control_points.len();
        let nv = self.control_points.first().map_or(0, Vec::len);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for row in &self.control_points[rows(&self.knots_u, self.degree_u, nu, u)] {
            for p in &row[rows(&self.knots_v, self.degree_v, nv, v)] {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        (lo, hi)
    }

    pub(crate) fn same_net(&self, other: &Self) -> bool {
        self.degree_u == other.degree_u
            && self.degree_v == other.degree_v
            && self.control_points == other.control_points
            && self.weights == other.weights
            && self.knots_u == other.knots_u
            && self.knots_v == other.knots_v
    }

    fn chart(&self) -> Chart<'_> {
        Chart::new(self, None)
    }

    pub fn invert(&self, p: V3, hint: Option<(f64, f64)>) -> (f64, f64) {
        self.chart().invert(p, hint)
    }

    pub fn ray_hits(&self, origin: V3, dir: V3, t_max: f64) -> (Vec<(f64, f64, f64)>, bool) {
        self.chart().ray_hits(origin, dir, t_max)
    }

    pub fn extreme_near(&self, uv: (f64, f64), step: (f64, f64), d: V3) -> (f64, f64) {
        self.chart().extreme_near(uv, step, d, (false, false))
    }
}

/// Common parameter space and evaluation, without access to the control net.
/// Only a plain Freeform may be subdivided or integrated as a rational spline.
#[derive(Clone, Copy)]
pub(crate) struct Chart<'a> {
    net: &'a NurbsSurface,
    offset: Option<&'a OffsetSurface>,
    pub degree_u: usize,
    pub degree_v: usize,
    pub knots_u: &'a [f64],
    pub knots_v: &'a [f64],
}

impl geom::Surface {
    pub(crate) fn chart(&self) -> Option<Chart<'_>> {
        match self {
            Self::Freeform { surface, .. } => Some(surface.chart()),
            Self::Offset(s) => Some(s.chart()),
            _ => None,
        }
    }
}

impl<'a> Chart<'a> {
    fn new(net: &'a NurbsSurface, offset: Option<&'a OffsetSurface>) -> Self {
        Self {
            net,
            offset,
            degree_u: net.degree_u,
            degree_v: net.degree_v,
            knots_u: &net.knots_u,
            knots_v: &net.knots_v,
        }
    }

    pub fn domain(&self) -> (f64, f64, f64, f64) {
        self.net.domain()
    }

    pub fn value(&self, u: f64, v: f64) -> V3 {
        match self.offset {
            Some(s) => s.value_and_partials(u, v).0,
            None => self.net.value(u, v),
        }
    }

    pub fn value_and_partials(&self, u: f64, v: f64) -> (V3, V3, V3) {
        match self.offset {
            Some(s) => s.value_and_partials(u, v),
            None => self.net.value_and_partials(u, v),
        }
    }

    pub(crate) fn has_positive_weights(&self) -> bool {
        self.net.weights.iter().flatten().all(|&w| w > 0.0)
    }

    pub fn control_bounds(&self) -> (V3, V3) {
        let (lo, hi) = self.net.control_bounds();
        let Some(s) = self.offset else {
            return (lo, hi);
        };
        let pad = [s.distance().abs(); 3];
        (geom::sub(lo, pad), geom::add(hi, pad))
    }

    fn grid(&self) -> &'a Grid {
        let grid = self.offset.map_or(&self.net.grid, |s| &s.grid);
        grid.get_or_init(|| {
            // Halve the cells in each direction whose triangles stray further than
            // GRID_DEVIATION of the surface's size, so that a seed's pad stays small.
            let mut per_span = [GRID_PER_SPAN; 2];
            loop {
                let us = grid_params(self.knots_u, self.degree_u, per_span[0]);
                let vs = grid_params(self.knots_v, self.degree_v, per_span[1]);
                let points: Vec<Vec<V3>> = us
                    .iter()
                    .map(|&u| vs.iter().map(|&v| self.value(u, v)).collect())
                    .collect();
                let mut worst = [0.0f64; 3];
                let deviation: Vec<Vec<f64>> = (0..us.len() - 1)
                    .map(|i| {
                        (0..vs.len() - 1)
                            .map(|j| {
                                let quad = [
                                    points[i][j],
                                    points[i + 1][j],
                                    points[i + 1][j + 1],
                                    points[i][j + 1],
                                ];
                                let d = self.deviation([us[i], us[i + 1], vs[j], vs[j + 1]], &quad);
                                (0..3).for_each(|k| worst[k] = worst[k].max(d[k]));
                                d[0].max(d[1]).max(d[2])
                            })
                            .collect()
                    })
                    .collect();
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                for p in points.iter().flatten() {
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                let target = GRID_DEVIATION * geom::dist(lo, hi);
                // Along u, along v, or (a twist, seen only at the centre) both.
                let mut finer = [worst[0] > target, worst[1] > target];
                if worst[2] > target && !finer[0] && !finer[1] {
                    finer = [true, true];
                }
                let room = us.len() * vs.len() * 4 <= GRID_POINTS;
                if !room || finer == [false, false] {
                    return Grid::new(us, vs, points, deviation);
                }
                for k in 0..2 {
                    if finer[k] {
                        per_span[k] *= 2;
                    }
                }
            }
        })
    }

    /// How far the surface strays over `[u0, u1] × [v0, v1]` from the two triangles of its
    /// corners *quad* (in the grid's corner order, split along `quad[0]`–`quad[2]`): sampled at
    /// the midpoints of the edges along u, of those along v, and at the centre.
    fn deviation(&self, [u0, u1, v0, v1]: [f64; 4], quad: &[V3; 4]) -> [f64; 3] {
        let (um, vm) = (0.5 * (u0 + u1), 0.5 * (v0 + v1));
        let mid = |a: V3, b: V3| geom::scale(geom::add(a, b), 0.5);
        let off = |u: f64, v: f64, chord: V3| geom::dist(self.value(u, v), chord);
        [
            off(um, v0, mid(quad[0], quad[1])).max(off(um, v1, mid(quad[2], quad[3]))),
            off(u1, vm, mid(quad[1], quad[2])).max(off(u0, vm, mid(quad[3], quad[0]))),
            off(um, vm, mid(quad[0], quad[2])),
        ]
    }
}

impl NurbsSurface {
    pub fn domain(&self) -> (f64, f64, f64, f64) {
        let (pu, pv) = (self.degree_u, self.degree_v);
        (
            self.knots_u[pu],
            self.knots_u[self.knots_u.len() - pu - 1],
            self.knots_v[pv],
            self.knots_v[self.knots_v.len() - pv - 1],
        )
    }

    pub fn value(&self, u: f64, v: f64) -> V3 {
        let (u0, u1, v0, v1) = self.domain();
        let (u, v) = (u.clamp(u0, u1), v.clamp(v0, v1));
        let nu = self.control_points.len();
        let nv = self.control_points[0].len();
        let su = find_span(&self.knots_u, self.degree_u, nu, u);
        let sv = find_span(&self.knots_v, self.degree_v, nv, v);
        let bu = basis(&self.knots_u, self.degree_u, su, u);
        let bv = basis(&self.knots_v, self.degree_v, sv, v);
        let mut acc = [0.0; 4];
        for (a, bua) in bu.iter().enumerate() {
            let i = su - self.degree_u + a;
            for (b, bvb) in bv.iter().enumerate() {
                let j = sv - self.degree_v + b;
                let w = self.weights[i][j] * bua * bvb;
                let c = self.control_points[i][j];
                acc = [
                    acc[0] + c[0] * w,
                    acc[1] + c[1] * w,
                    acc[2] + c[2] * w,
                    acc[3] + w,
                ];
            }
        }
        [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]]
    }
}

impl Chart<'_> {
    /// Where the surface is furthest along *d* within *reach* = (du, dv) of (u, v), inside its
    /// domain: alternate golden-section searches along u and v from the start, which should be
    /// the best of a grid of that spacing. Never worse than the start. Where the surface goes
    /// *round* in u or in v, across its seam as well: the end of the domain is no edge there (#951).
    pub fn extreme_near(
        &self,
        (u, v): (f64, f64),
        (du, dv): (f64, f64),
        d: V3,
        round: (bool, bool),
    ) -> (f64, f64) {
        let (u0, u1, v0, v1) = self.domain();
        let turned = |x: f64, lo: f64, hi: f64, round: bool| {
            if round && !(lo..=hi).contains(&x) {
                lo + (x - lo).rem_euclid(hi - lo)
            } else {
                x
            }
        };
        let within = |u: f64, v: f64| (turned(u, u0, u1, round.0), turned(v, v0, v1, round.1));
        let ends = |x: f64, by: f64, lo: f64, hi: f64, round: bool| {
            if round {
                (x - by, x + by)
            } else {
                ((x - by).max(lo), (x + by).min(hi))
            }
        };
        let g = |u: f64, v: f64| {
            let (u, v) = within(u, v);
            geom::dot(self.value(u, v), d)
        };
        let r = 0.5 * (5f64.sqrt() - 1.0);
        let search = |lo: f64, hi: f64, f: &dyn Fn(f64) -> f64| {
            let (mut x0, mut x1) = (lo, hi);
            for _ in 0..50 {
                let (c, e) = (x1 - r * (x1 - x0), x0 + r * (x1 - x0));
                if f(c) > f(e) {
                    x1 = e;
                } else {
                    x0 = c;
                }
            }
            0.5 * (x0 + x1)
        };
        let (mut bu, mut bv) = (u, v);
        for _ in 0..4 {
            let (lo, hi) = ends(u, du, u0, u1, round.0);
            let nu = search(lo, hi, &|s| g(s, bv));
            if g(nu, bv) > g(bu, bv) {
                bu = nu;
            }
            let (lo, hi) = ends(v, dv, v0, v1, round.1);
            let nv = search(lo, hi, &|s| g(bu, s));
            if g(bu, nv) > g(bu, bv) {
                bv = nv;
            }
        }
        within(bu, bv)
    }
}

impl NurbsSurface {
    /// The point and its exact first partial derivatives (quotient rule on the homogeneous form).
    pub fn value_and_partials(&self, u: f64, v: f64) -> (V3, V3, V3) {
        self.partials::<false>(u, v).0
    }

    // For the second fundamental form only the normal components matter.
    // The omitted second-order quotient-rule terms are tangent.
    fn partials<const SECOND: bool>(&self, u: f64, v: f64) -> ((V3, V3, V3), [V3; 3]) {
        let (u0, u1, v0, v1) = self.domain();
        let (u, v) = (u.clamp(u0, u1), v.clamp(v0, v1));
        let nu = self.control_points.len();
        let nv = self.control_points[0].len();
        let su = find_span(&self.knots_u, self.degree_u, nu, u);
        let sv = find_span(&self.knots_v, self.degree_v, nv, v);
        let (bu, du) = basis_and_derivative(&self.knots_u, self.degree_u, su, u);
        let (bv, dv) = basis_and_derivative(&self.knots_v, self.degree_v, sv, v);
        let second = |knots: &[f64], degree, span, t| {
            let lower = basis_and_derivative(knots, degree - 1, span, t).1;
            differentiate(knots, degree, span, &lower)
        };
        let dd = SECOND.then(|| {
            (
                second(&self.knots_u, self.degree_u, su, u),
                second(&self.knots_v, self.degree_v, sv, v),
            )
        });
        let (mut uu, mut uv, mut vv) = ([0.; 4], [0.; 4], [0.; 4]);
        let (mut a, mut a_u, mut a_v) = ([0.0; 4], [0.0; 4], [0.0; 4]);
        for i in 0..bu.len() {
            let ci = su - self.degree_u + i;
            for j in 0..bv.len() {
                let cj = sv - self.degree_v + j;
                let w = self.weights[ci][cj];
                let c = self.control_points[ci][cj];
                let h = [c[0] * w, c[1] * w, c[2] * w, w];
                for k in 0..4 {
                    a[k] += bu[i] * bv[j] * h[k];
                    a_u[k] += du[i] * bv[j] * h[k];
                    a_v[k] += bu[i] * dv[j] * h[k];
                    if let Some((duu, dvv)) = &dd {
                        uu[k] += duu[i] * bv[j] * h[k];
                        uv[k] += du[i] * dv[j] * h[k];
                        vv[k] += bu[i] * dvv[j] * h[k];
                    }
                }
            }
        }
        let point = [a[0] / a[3], a[1] / a[3], a[2] / a[3]];
        let derive = |d: [f64; 4]| [0, 1, 2].map(|k| (d[k] - d[3] * point[k]) / a[3]);
        ((point, derive(a_u), derive(a_v)), [uu, uv, vv].map(derive))
    }
}

/// A knot span of a surface: its sides in u and in v, and the box of its control points.
pub(crate) type KnotSpan = ([f64; 2], [f64; 2], [V3; 2]);

impl NurbsSurface {
    /// The surface's knot spans of any size, for [`Self::distance_by_span`].
    pub(crate) fn knot_spans(&self) -> Vec<KnotSpan> {
        let along = |knots: &[f64], degree: usize| -> Vec<(usize, [f64; 2])> {
            (degree..knots.len() - degree - 1)
                .filter(|&k| knots[k] < knots[k + 1])
                .map(|k| (k, [knots[k], knots[k + 1]]))
                .collect()
        };
        let across = along(&self.knots_v, self.degree_v);
        let mut spans = Vec::new();
        for (i, u) in along(&self.knots_u, self.degree_u) {
            for &(j, v) in &across {
                let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
                for row in &self.control_points[i - self.degree_u..=i] {
                    for c in &row[j - self.degree_v..=j] {
                        for k in 0..3 {
                            (lo[k], hi[k]) = (lo[k].min(c[k]), hi[k].max(c[k]));
                        }
                    }
                }
                spans.push((u, v, [lo, hi]));
            }
        }
        spans
    }

    /// The distance from *p* to the surface, if it is less than `best`, sought in each of its
    /// `spans` by itself: across a sharp fold a search that starts on one leg does not come over to
    /// the other. A span is passed over where its control points' box is no nearer than what is
    /// found, and the rest once that is no more than `enough`.
    pub(crate) fn distance_by_span(
        &self,
        spans: &[KnotSpan],
        p: V3,
        mut best: f64,
        enough: f64,
    ) -> f64 {
        let boxed = |[lo, hi]: &[V3; 2]| {
            geom::norm([0, 1, 2].map(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0)))
        };
        let mut near: Vec<_> = spans.iter().map(|span| (boxed(&span.2), span)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (least, &(u, v, _)) in near {
            if best <= enough || least >= best {
                break;
            }
            best = best.min(self.distance_in(p, u, v));
        }
        best
    }

    /// The distance from *p* to the surface within one knot span, by Newton's method held within the
    /// span's sides. One start is not enough: a search can stop at a side far from the nearest place.
    /// So from the six nearest of a few places.
    fn distance_in(&self, p: V3, u: [f64; 2], v: [f64; 2]) -> f64 {
        // (At its upper end a span's partials are those of the next.)
        let [u, v] = [u, v].map(|[a, b]| [a, b - 1e-12 * (b - a)]);
        let along = |[a, b]: [f64; 2]| [0.02, 0.25, 0.5, 0.75, 0.98].map(|x| a + (b - a) * x);
        let mut starts: Vec<_> = (along(u).into_iter())
            .flat_map(|x| along(v).map(|y| (geom::dist(self.value(x, y), p), x, y)))
            .collect();
        starts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ends = starts
            .iter()
            .take(6)
            .map(|&start| self.descend(p, start, u, v));
        ends.fold(f64::INFINITY, f64::min)
    }

    /// The least distance from *p* that the way down from one start ends at, within the sides.
    fn descend(
        &self,
        p: V3,
        (mut best, mut u, mut v): (f64, f64, f64),
        [u0, u1]: [f64; 2],
        [v0, v1]: [f64; 2],
    ) -> f64 {
        let off = |u: f64, v: f64| geom::dist(self.value(u, v), p);
        for _ in 0..50 {
            let ((s, su, sv), [suu, suv, svv]) = self.partials::<true>(u, v);
            let r = geom::sub(p, s);
            let (gu, gv) = (geom::dot(su, r), geom::dot(sv, r));
            // How the distance curves, or the metric alone where it curves away from a least one.
            let metric = [geom::dot(su, su), geom::dot(su, sv), geom::dot(sv, sv)];
            let [a, b, c] =
                [(0, suu), (1, suv), (2, svv)].map(|(k, d)| metric[k] - geom::dot(r, d));
            let whole = a > 0.0 && c > 0.0 && a * c - b * b > 1e-14 * a * c;
            let [a, b, c] = if whole { [a, b, c] } else { metric };
            let step = |g: f64, d: f64| if d > 0.0 { g / d } else { 0.0 };
            // A side that the point pulls beyond holds its parameter; the other moves on along it.
            let held =
                |x: f64, g: f64, lo: f64, hi: f64| x <= lo && g <= 0.0 || x >= hi && g >= 0.0;
            let det = a * c - b * b;
            let (du, dv) = match (held(u, gu, u0, u1), held(v, gv, v0, v1)) {
                (true, true) => break,
                (true, false) => (0.0, step(gv, c)),
                (false, true) => (step(gu, a), 0.0),
                _ if det > 1e-14 * a * c => ((c * gu - b * gv) / det, (a * gv - b * gu) / det),
                _ if a >= c => (step(gu, a), 0.0),
                _ => (0.0, step(gv, c)),
            };
            // Half the step while it leads no nearer: at a tight bend it can be far too long.
            let mut part = 1.0;
            let moved = loop {
                let (x, y) = ((u + part * du).clamp(u0, u1), (v + part * dv).clamp(v0, v1));
                let there = off(x, y);
                if there < best {
                    let moved = (x - u).abs() / (u1 - u0) + (y - v).abs() / (v1 - v0);
                    (best, u, v) = (there, x, y);
                    break moved;
                }
                part *= 0.5;
                if part * (du.abs() / (u1 - u0) + dv.abs() / (v1 - v0)) < 1e-12 {
                    break 0.0;
                }
            };
            if moved < 1e-12 {
                break;
            }
        }
        best
    }
}

impl Chart<'_> {
    pub fn invert(&self, p: V3, hint: Option<(f64, f64)>) -> (f64, f64) {
        self.invert_with(p, hint, &mut |u, v| self.value_and_partials(u, v))
    }

    fn invert_with(
        &self,
        p: V3,
        hint: Option<(f64, f64)>,
        evaluate: &mut impl FnMut(f64, f64) -> (V3, V3, V3),
    ) -> (f64, f64) {
        let (u0, u1, v0, v1) = self.domain();
        let settle = 1e-12 * (u1 - u0).abs().max((v1 - v0).abs()).max(1e-300);
        // Newton's method from a seed: the parameters, the residual where it stopped, and
        // whether it met a point where a partial vanishes beside the other (a collapsed line).
        let newton = |evaluate: &mut dyn FnMut(f64, f64) -> (V3, V3, V3),
                      (mut u, mut v): (f64, f64)| {
            let mut residual = f64::INFINITY;
            let mut collapsed = false;
            for _ in 0..50 {
                let (s, su, sv) = evaluate(u, v);
                let r = geom::sub(p, s);
                residual = geom::norm(r);
                let (a, b, c) = (geom::dot(su, su), geom::dot(su, sv), geom::dot(sv, sv));
                collapsed |= a <= 1e-20 * c || c <= 1e-20 * a;
                let (g0, g1) = (geom::dot(su, r), geom::dot(sv, r));
                let det = a * c - b * b;
                if det.abs() < 1e-300 {
                    break;
                }
                let du = (c * g0 - b * g1) / det;
                let dv = (a * g1 - b * g0) / det;
                let (nu, nv) = ((u + du).clamp(u0, u1), (v + dv).clamp(v0, v1));
                let moved = (nu - u).abs() + (nv - v).abs();
                u = nu;
                v = nv;
                if moved < settle {
                    break;
                }
            }
            (u, v, residual, collapsed)
        };
        let (u, v, residual, collapsed) =
            newton(evaluate, hint.unwrap_or_else(|| self.nearest_grid(p)));
        // On a line that collapses to a point (a pole) one partial vanishes, so Newton cannot
        // move along that line: a point beside the pole, seeded on it, inverts to the pole with
        // whatever other parameter the seed had (#599: a paraboloid's rim 0.03 mm from its apex).
        // Such an unhinted search, ending clearly off its point, is tried again from the nearest
        // grid point off every collapsed line, and that is kept only where it lands nearer.
        if hint.is_none() && collapsed && residual.is_finite() {
            let (lo, hi) = self.control_bounds();
            if residual > 1e-9 * geom::dist(lo, hi)
                && let Some(seed) = self.nearest_uncollapsed_grid(p)
            {
                let (ru, rv, _, _) = newton(evaluate, seed);
                if geom::dist(evaluate(ru, rv).0, p) < residual {
                    return (ru, rv);
                }
            }
        }
        // Boundary samples sit off their surface by up to the edge tolerance; only a hinted
        // start that lands clearly further away has found a wrong local minimum.
        if hint.is_some() && residual > HINT_RETRY_DISTANCE {
            let fresh = self.invert_with(p, None, evaluate);
            if geom::dist(self.value(fresh.0, fresh.1), p) < residual {
                return fresh;
            }
        }
        (u, v)
    }

    /// The parameters of the first grid point (row-major) nearest *p*, as a full scan finds it.
    fn nearest_grid(&self, p: V3) -> (f64, f64) {
        self.nearest_grid_counted(p).0
    }

    /// [`Self::nearest_grid`], and how many grid points it measured. Blocks are visited nearest
    /// box first, stopping at a box farther than the best point so far: the blocks cover every
    /// grid point and a box's distance never exceeds its points' (the clamp lies between *p* and
    /// each point coordinate-wise, and rounding is monotone), so no nearer point is skipped.
    /// Points the scan cannot rank (NaN distance) are skipped by both, and ties go to the smaller
    /// `(i, j)`, the scan's first strict minimum.
    fn nearest_grid_counted(&self, p: V3) -> ((f64, f64), usize) {
        let g = self.grid();
        let gap = |[lo, hi]: [V3; 2]| {
            // A box of no finite points (lo > hi, or NaN) bounds nothing: read it as touching.
            let c = [0, 1, 2].map(|k| {
                if lo[k] <= hi[k] {
                    p[k].clamp(lo[k], hi[k])
                } else {
                    p[k]
                }
            });
            geom::dist(c, p)
        };
        let mut order: Vec<(f64, usize)> = g
            .blocks
            .iter()
            .enumerate()
            .map(|(n, b)| (gap(b.4), n))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut best, mut measured) = ((f64::INFINITY, 0, 0), 0);
        for (lower, n) in order {
            // The bound is exact; the margin only keeps the stop clear of any doubt.
            if lower > best.0 * (1.0 + 1e-9) {
                break;
            }
            let (i0, i1, j0, j1, _) = g.blocks[n];
            measured += (i1 - i0 + 1) * (j1 - j0 + 1);
            for i in i0..=i1 {
                for j in j0..=j1 {
                    let d = geom::dist(g.points[i][j], p);
                    if d < best.0 || (d == best.0 && (i, j) < (best.1, best.2)) {
                        best = (d, i, j);
                    }
                }
            }
        }
        ((g.us[best.1], g.vs[best.2]), measured)
    }

    /// Where to seek a point of the surface within `tolerance` of *p*: the corners of every grid
    /// cell that can hold one, nearest first. A sheet bent back on itself has such cells on
    /// either leg. A cell can hold only what lies within its pad of its two triangles, as for
    /// the rays ([`seed_pad`]).
    pub(crate) fn starts(&self, p: V3, tolerance: f64) -> Vec<(f64, f64)> {
        let g = self.grid();
        // (Written so that a box, or a cell, of no finite points is not passed over.)
        let boxed = |[lo, hi]: [V3; 2]| {
            let off = [0, 1, 2].map(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0));
            let off = geom::norm(off);
            off.is_nan() || off <= tolerance
        };
        let mut starts = Vec::new();
        for &(i0, i1, j0, j1, _) in g.blocks.iter().filter(|block| boxed(block.4)) {
            for (i, j) in (i0..i1).flat_map(|i| (j0..j1).map(move |j| (i, j))) {
                let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                let quad = corners.map(|(i, j)| g.points[i][j]);
                // Most cells of a block are nowhere near, and the triangles take ten times as long.
                // (Twice the reach, so that round-off passes none over; nor is one of no numbers.)
                let reach = 2.0 * (seed_pad(g.deviation[i][j]) + tolerance);
                let beyond = |k: usize| {
                    quad.iter().all(|q| q[k] - p[k] > reach)
                        || quad.iter().all(|q| p[k] - q[k] > reach)
                };
                if (0..3).any(beyond) {
                    continue;
                }
                let [a, b, c, d] = quad;
                let off = crate::mesh::triangle_distance(p, a, b, c)
                    .min(crate::mesh::triangle_distance(p, a, c, d));
                if off.is_nan() || off <= seed_pad(g.deviation[i][j]) + tolerance {
                    starts.extend(corners.map(|(i, j)| (geom::dist(g.points[i][j], p), i, j)));
                }
            }
        }
        starts.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        starts.dedup();
        starts.iter().map(|&(_, i, j)| (g.us[i], g.vs[j])).collect()
    }

    /// Whether *p*, off the surface at its foot *q*, seems to lie on it nowhere: every grid cell
    /// that can hold it ([`Self::starts`]) is beside *q*'s, its normals within 60 degrees of
    /// *q*'s. That piece is a graph over the plane across *q*'s normal, on which *p* lies, and
    /// meets that line at *q* only. No proof: a cell's pad is an estimate, and on wavy sheets
    /// with legs a few thousandths of a millimetre apart the cell that holds *p* can be missed.
    pub(crate) fn sole_foot(&self, p: V3, (u, v): (f64, f64), tolerance: f64) -> bool {
        let (at, su, sv) = self.value_and_partials(u, v);
        let (n, off, g) = (geom::cross(su, sv), geom::sub(p, at), self.grid());
        let cos = |a: V3| geom::dot(a, n) / (geom::norm(a) * geom::norm(n));
        let beside = |xs: &[f64], a: f64, b: f64| {
            let cell = |x: f64| xs.partition_point(|&y| y < x);
            cell(a).abs_diff(cell(b)) <= 2
        };
        // (A foot is within 0.01 degrees of the normal, a point held at a side or a corner not.)
        geom::norm(off) > tolerance
            && cos(off).abs() > 0.9998
            && self.starts(p, tolerance).iter().all(|&(a, b)| {
                let (_, su, sv) = self.value_and_partials(a, b);
                beside(&g.us, u, a) && beside(&g.vs, v, b) && cos(geom::cross(su, sv)) > 0.5
            })
    }

    /// The parameters of the grid point nearest *p* that lies on no collapsed line: one whose
    /// neighbours along u, and along v, are not all the very same point (a pole's row).
    fn nearest_uncollapsed_grid(&self, p: V3) -> Option<(f64, f64)> {
        let g = self.grid();
        let (lo, hi) = self.control_bounds();
        let tiny = 1e-12 * geom::dist(lo, hi);
        let (nu, nv) = (g.us.len(), g.vs.len());
        let flat = |i: usize, j: usize, along_u: bool| {
            let q = g.points[i][j];
            if along_u {
                [i.checked_sub(1), (i + 1 < nu).then_some(i + 1)]
                    .into_iter()
                    .flatten()
                    .all(|k| geom::dist(g.points[k][j], q) <= tiny)
            } else {
                [j.checked_sub(1), (j + 1 < nv).then_some(j + 1)]
                    .into_iter()
                    .flatten()
                    .all(|k| geom::dist(g.points[i][k], q) <= tiny)
            }
        };
        let mut best: Option<(f64, usize, usize)> = None;
        for i in 0..nu {
            for j in 0..nv {
                if flat(i, j, true) || flat(i, j, false) {
                    continue;
                }
                let d = geom::dist(g.points[i][j], p);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, i, j));
                }
            }
        }
        best.map(|(_, i, j)| (g.us[i], g.vs[j]))
    }

    /// The full scan [`Self::nearest_grid`] must agree with.
    #[cfg(test)]
    fn nearest_grid_scan(&self, p: V3) -> (f64, f64) {
        let g = self.grid();
        let mut best = (f64::INFINITY, 0, 0);
        for (i, row) in g.points.iter().enumerate() {
            for (j, q) in row.iter().enumerate() {
                let d = geom::dist(*q, p);
                if d < best.0 {
                    best = (d, i, j);
                }
            }
        }
        (g.us[best.1], g.vs[best.2])
    }

    /// The full scan [`Self::starts`] must agree with: every cell's triangles measured.
    #[cfg(test)]
    fn starts_scan(&self, p: V3, tolerance: f64) -> Vec<(f64, f64)> {
        let g = self.grid();
        let mut starts = Vec::new();
        for (i, j) in (0..g.us.len() - 1).flat_map(|i| (0..g.vs.len() - 1).map(move |j| (i, j))) {
            let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let [a, b, c, d] = corners.map(|(i, j)| g.points[i][j]);
            let off = crate::mesh::triangle_distance(p, a, b, c)
                .min(crate::mesh::triangle_distance(p, a, c, d));
            if off.is_nan() || off <= seed_pad(g.deviation[i][j]) + tolerance {
                starts.extend(corners.map(|(i, j)| (geom::dist(g.points[i][j], p), i, j)));
            }
        }
        starts.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        starts.dedup();
        starts.iter().map(|&(_, i, j)| (g.us[i], g.vs[j])).collect()
    }

    /// Ray hits `(t, u, v)`, plus a grazing flag when any hit is near-tangent or when the ray
    /// comes within [`COORD_FLOOR`] of the surface somewhere no crossing could be resolved (so
    /// the hits cannot be trusted for parity).
    pub fn ray_hits(&self, origin: V3, dir: V3, t_max: f64) -> (Vec<(f64, f64, f64)>, bool) {
        let g = self.grid();
        let mut seeds = Vec::new();
        let cells = g
            .blocks
            .iter()
            .filter(|b| ray_meets(origin, dir, t_max, b.4))
            .flat_map(|&(i0, i1, j0, j1, _)| {
                (i0..i1).flat_map(move |i| (j0..j1).map(move |j| (i, j)))
            });
        for (i, j) in cells {
            let quad = [
                g.points[i][j],
                g.points[i + 1][j],
                g.points[i + 1][j + 1],
                g.points[i][j + 1],
            ];
            let deviation = g.deviation[i][j];
            // A cell seeds only from its two triangles, where the line passes within the pad of
            // them, unless it is split (`seed_cell`): the line then passes the corners' padded
            // box, a far cheaper test than the triangles' when it misses.
            if deviation <= 0.25 * diagonal(&quad)
                && !line_near(origin, dir, &quad, seed_pad(deviation))
            {
                continue;
            }
            let cell = [g.us[i], g.us[i + 1], g.vs[j], g.vs[j + 1]];
            let ray = (origin, dir, t_max);
            self.seed_cell(ray, cell, quad, deviation, 0, &mut seeds);
        }
        let mut hits: Vec<(f64, f64, f64)> = Vec::new();
        let mut grazing = false;
        // Nearest first. Every seed is refined, even one beside a hit already found: a ray can
        // cross a curved cell twice.
        seeds.sort_by(|a, b| {
            (a.0.total_cmp(&b.0))
                .then(a.1.total_cmp(&b.1))
                .then(a.2.total_cmp(&b.2))
        });
        for (_, u, v) in seeds {
            // Where the ray comes nearest the surface from this seed: clear of it, a miss;
            // otherwise a crossing for Newton's method to resolve, or the ray is ambiguous (but
            // for a touch where the ray starts, on the surface itself).
            let (gap, near) = self.closest_approach(origin, dir, (u, v));
            if gap > COORD_FLOOR || near.0 < -COORD_FLOOR || near.0 > t_max + COORD_FLOOR {
                continue;
            }
            let Some((t, u, v)) = self.ray_newton(origin, dir, near) else {
                grazing |= near.0 > COORD_FLOOR;
                continue;
            };
            if t <= 1e-12 || t > t_max {
                continue;
            }
            if hits
                .iter()
                .any(|h| (h.0 - t).abs() < 1e-7 * (1.0 + t.abs()))
            {
                continue;
            }
            let (_, su, sv) = self.value_and_partials(u, v);
            let normal = geom::cross(su, sv);
            let cos = geom::dot(normal, dir).abs() / (geom::norm(normal).max(1e-300));
            if cos < GRAZING_COS {
                grazing = true;
            }
            hits.push((t, u, v));
        }
        (hits, grazing)
    }

    /// Seeds `(t, u, v)` from each triangle of the cell `[u0, u1, v0, v1]` (corners *quad*)
    /// that the ray passes near, padded for the cell's chordal *deviation*. A cell that strays
    /// from its triangles by more than a quarter of its diagonal (a grid refinement cut short)
    /// is split instead, so that a seed stays near enough its crossing for Newton's method.
    fn seed_cell(
        &self,
        ray: (V3, V3, f64),
        cell: [f64; 4],
        quad: [V3; 4],
        deviation: f64,
        depth: usize,
        seeds: &mut Vec<(f64, f64, f64)>,
    ) {
        let (origin, dir, t_max) = ray;
        let [u0, u1, v0, v1] = cell;
        if deviation > 0.25 * diagonal(&quad) && depth < REFINE_DEPTH {
            let (us, vs) = ([u0, 0.5 * (u0 + u1), u1], [v0, 0.5 * (v0 + v1), v1]);
            let corner = |i: usize, j: usize| match (i, j) {
                (0, 0) => quad[0],
                (2, 0) => quad[1],
                (2, 2) => quad[2],
                (0, 2) => quad[3],
                _ => self.value(us[i], vs[j]),
            };
            let p = [0, 1, 2].map(|i| [0, 1, 2].map(|j| corner(i, j)));
            for (a, b) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let q = [p[a][b], p[a + 1][b], p[a + 1][b + 1], p[a][b + 1]];
                let sub = [us[a], us[a + 1], vs[b], vs[b + 1]];
                let dev = self.deviation(sub, &q).into_iter().fold(0.0, f64::max);
                let reach = seed_pad(dev);
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                for c in q {
                    for k in 0..3 {
                        lo[k] = lo[k].min(c[k] - reach);
                        hi[k] = hi[k].max(c[k] + reach);
                    }
                }
                if ray_meets(origin, dir, t_max, [lo, hi]) {
                    self.seed_cell(ray, sub, q, dev, depth + 1, seeds);
                }
            }
            return;
        }
        let pad = seed_pad(deviation);
        for tri in [[0, 1, 2], [0, 2, 3]] {
            if let Some((t, a, b)) =
                ray_triangle(origin, dir, quad[tri[0]], quad[tri[1]], quad[tri[2]], pad)
            {
                let (pu, pv) = match tri {
                    [0, 1, 2] => (u0 + (u1 - u0) * (a + b), v0 + (v1 - v0) * b),
                    _ => (u0 + (u1 - u0) * a, v0 + (v1 - v0) * (a + b)),
                };
                seeds.push((t, pu.clamp(u0, u1), pv.clamp(v0, v1)));
            }
        }
    }

    /// Newton's method for the ray's crossing from the seed `(t, u, v)`; `None` when it does
    /// not converge.
    fn ray_newton(&self, origin: V3, dir: V3, seed: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
        let (u0, u1, v0, v1) = self.domain();
        let (mut t, mut u, mut v) = seed;
        for _ in 0..40 {
            let (s, su, sv) = self.value_and_partials(u, v);
            let f = geom::sub(s, geom::add(origin, geom::scale(dir, t)));
            if geom::norm(f) < 1e-10 {
                return Some((t, u, v));
            }
            // Solve [su sv -dir] (du dv dt) = -f by Cramer's rule.
            let m = [su, sv, geom::scale(dir, -1.0)];
            let det = geom::dot(m[0], geom::cross(m[1], m[2]));
            if det.abs() < 1e-300 {
                return None;
            }
            let rhs = geom::scale(f, -1.0);
            let du = geom::dot(rhs, geom::cross(m[1], m[2])) / det;
            let dv = geom::dot(m[0], geom::cross(rhs, m[2])) / det;
            let dt = geom::dot(m[0], geom::cross(m[1], rhs)) / det;
            u = (u + du).clamp(u0, u1);
            v = (v + dv).clamp(v0, v1);
            t += dt;
        }
        None
    }

    /// The nearest the line through *origin* along the unit *dir* comes to the surface, found
    /// from `(u, v)` by damped Gauss–Newton within the domain: the distance there and its
    /// `(t, u, v)`. A local minimum, which is what a seed's own cell needs; the search stops
    /// once the line is well within [`COORD_FLOOR`] (Newton's method finishes a crossing), or
    /// once a step gains under a hundredth while the line is still clear of it (a miss creeping
    /// towards its minimum).
    fn closest_approach(&self, origin: V3, dir: V3, (u, v): (f64, f64)) -> (f64, (f64, f64, f64)) {
        let (u0, u1, v0, v1) = self.domain();
        // A vector's part across the line, and a surface point's offset from the line.
        let across = |x: V3| geom::sub(x, geom::scale(dir, geom::dot(x, dir)));
        let gap = |u: f64, v: f64| geom::norm(across(geom::sub(self.value(u, v), origin)));
        let (mut u, mut v) = (u, v);
        for _ in 0..50 {
            let (s, su, sv) = self.value_and_partials(u, v);
            let r = across(geom::sub(s, origin));
            let here = geom::norm(r);
            if here <= 0.1 * COORD_FLOOR {
                break;
            }
            let (ju, jv) = (across(su), across(sv));
            let (a, b, c) = (geom::dot(ju, ju), geom::dot(ju, jv), geom::dot(jv, jv));
            let damping = 1e-9 * (a + c);
            let (a, c) = (a + damping, c + damping);
            let (g0, g1) = (geom::dot(ju, r), geom::dot(jv, r));
            let det = a * c - b * b;
            if det <= 0.0 {
                break;
            }
            let (mut du, mut dv) = (-(c * g0 - b * g1) / det, -(a * g1 - b * g0) / det);
            // Along a bound the step pushes past, search the other parameter alone.
            if (u <= u0 && du < 0.0) || (u >= u1 && du > 0.0) {
                (du, dv) = (0.0, -g1 / c);
            } else if (v <= v0 && dv < 0.0) || (v >= v1 && dv > 0.0) {
                (du, dv) = (-g0 / a, 0.0);
            }
            let mut step = 1.0;
            let mut next = None;
            for _ in 0..30 {
                let (nu, nv) = ((u + step * du).clamp(u0, u1), (v + step * dv).clamp(v0, v1));
                let there = gap(nu, nv);
                if there < here {
                    next = Some((nu, nv, there));
                    break;
                }
                step *= 0.5;
            }
            let Some((nu, nv, there)) = next else { break };
            (u, v) = (nu, nv);
            if there > COORD_FLOOR && there > 0.99 * here {
                break;
            }
        }
        let w = geom::sub(self.value(u, v), origin);
        (geom::norm(across(w)), (geom::dot(w, dir), u, v))
    }
}

/// A cell's longer diagonal.
fn diagonal(quad: &[V3; 4]) -> f64 {
    geom::dist(quad[0], quad[2]).max(geom::dist(quad[1], quad[3]))
}

/// How near a cell's triangles a ray must pass to seed a crossing: twice the cell's sampled
/// chordal deviation (its samples can miss the worst of it), and never less than
/// [`COORD_FLOOR`], within which a miss is unresolved rather than clean.
fn seed_pad(deviation: f64) -> f64 {
    2.0 * deviation + COORD_FLOOR
}

/// Where the line through *o* along the unit *d* meets the triangle, or else passes within
/// *pad* of it: `(t, a, b)`, the barycentrics of the meeting or of the nearest point of the
/// triangle (on an edge, where a line that misses a triangle comes nearest it).
fn ray_triangle(o: V3, d: V3, p0: V3, p1: V3, p2: V3, pad: f64) -> Option<(f64, f64, f64)> {
    let e1 = geom::sub(p1, p0);
    let e2 = geom::sub(p2, p0);
    // Möller–Trumbore.
    let h = geom::cross(d, e2);
    let det = geom::dot(e1, h);
    if det.abs() >= 1e-300 {
        let s = geom::sub(o, p0);
        let a = geom::dot(s, h) / det;
        let q = geom::cross(s, e1);
        let b = geom::dot(d, q) / det;
        if a >= 0.0 && b >= 0.0 && a + b <= 1.0 {
            return Some((geom::dot(e2, q) / det, a, b));
        }
    }
    let mut best: Option<(f64, f64, f64, f64)> = None;
    for (k, start, run) in [(0, p0, e1), (1, p0, e2), (2, p1, geom::sub(p2, p1))] {
        let (gap, t, s) = line_segment(o, d, start, run);
        if gap <= pad && best.is_none_or(|b| gap < b.0) {
            // The barycentrics of the point *s* along the edge.
            let (a, b) = match k {
                0 => (s, 0.0),
                1 => (0.0, s),
                _ => (1.0 - s, s),
            };
            best = Some((gap, t, a, b));
        }
    }
    best.map(|(_, t, a, b)| (t, a, b))
}

/// Whether the line through *o* along *d* (both ways, as [`ray_triangle`] takes it) passes
/// the box of *corners* padded by *pad*, and a hair more for rounding: it does wherever it
/// passes within *pad* of a triangle of them.
fn line_near(o: V3, d: V3, corners: &[V3; 4], pad: f64) -> bool {
    let pad = pad * (1.0 + 1e-9) + 1e-12;
    let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
    for k in 0..3 {
        let lo = corners.iter().map(|c| c[k]).fold(f64::INFINITY, f64::min) - pad;
        let hi = corners
            .iter()
            .map(|c| c[k])
            .fold(f64::NEG_INFINITY, f64::max)
            + pad;
        if d[k].abs() < 1e-300 {
            if o[k] < lo || o[k] > hi {
                return false;
            }
            continue;
        }
        let (a, b) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
        (t0, t1) = (t0.max(a.min(b)), t1.min(a.max(b)));
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// The nearest the line through *o* along the unit *d* comes to the segment from *p* along
/// *e*: the distance, the line's `t` and the segment's fraction there.
fn line_segment(o: V3, d: V3, p: V3, e: V3) -> (f64, f64, f64) {
    let w = geom::sub(p, o);
    let (b, c) = (geom::dot(d, e), geom::dot(e, e));
    let (dw, ew) = (geom::dot(d, w), geom::dot(e, w));
    let across = c - b * b;
    let s = if across > 1e-300 {
        ((b * dw - ew) / across).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let t = dw + s * b;
    let gap = geom::norm(geom::sub(
        geom::add(w, geom::scale(e, s)),
        geom::scale(d, t),
    ));
    (gap, t, s)
}

/// Values for one exact, clamped parameter of an immutable surface.
struct PreparedAxis {
    parameter: u64,
    span: usize,
    basis: Basis,
    derivative: Basis,
}

/// Integral-local reuse of exact operands; nodes, arithmetic order and refusal stay unchanged.
/// Each axis retains its last basis and derivative, or a bounded set for repeated inner
/// quadrature nodes, keyed by the clamped parameter's exact bits. Non-finite parameters
/// use the uncached evaluator. Homogeneous controls are
/// rebuilt when the span pair changes. All slots belong to this one immutable surface and
/// end with the integral; accumulation must keep the u/v/component order below.
pub(crate) struct SurfaceEvaluation<'a> {
    surface: &'a NurbsSurface,
    u: Option<PreparedAxis>,
    v: Option<PreparedAxis>,
    inner: Option<(bool, Vec<Option<PreparedAxis>>)>,
    spans: Option<(usize, usize)>,
    controls: Vec<[f64; 4]>,
}

impl<'a> SurfaceEvaluation<'a> {
    /// Mesh vertices need the point evaluator's arithmetic as well as the
    /// derivative evaluator's partials. Reuse their identical basis values,
    /// but retain the two accumulation orders for bit-identical geometry.
    pub(crate) fn mesh_point_and_partials(&mut self, u: f64, v: f64) -> (V3, V3, V3) {
        let (_, du, dv) = self.value_and_partials(u, v);
        let surface = self.surface;
        let (u0, u1, v0, v1) = surface.domain();
        let (u, v) = (u.clamp(u0, u1), v.clamp(v0, v1));
        if !(u.is_finite() && v.is_finite()) {
            return (surface.value(u, v), du, dv);
        }
        let (Some(pu), Some(pv)) = (self.u.as_ref(), self.v.as_ref()) else {
            return (surface.value(u, v), du, dv);
        };
        let mut acc = [0.; 4];
        for (a, &bua) in pu.basis.iter().enumerate() {
            let i = pu.span - surface.degree_u + a;
            for (b, &bvb) in pv.basis.iter().enumerate() {
                let j = pv.span - surface.degree_v + b;
                let c = surface.control_points[i][j];
                let w = surface.weights[i][j] * bua * bvb;
                acc = [
                    acc[0] + c[0] * w,
                    acc[1] + c[1] * w,
                    acc[2] + c[2] * w,
                    acc[3] + w,
                ];
            }
        }
        ([acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]], du, dv)
    }

    pub(crate) fn invert(&mut self, p: V3, hint: Option<(f64, f64)>) -> (f64, f64) {
        self.surface
            .chart()
            .invert_with(p, hint, &mut |u, v| self.value_and_partials(u, v))
    }
    pub(crate) fn new(surface: &'a NurbsSurface) -> Self {
        Self {
            surface,
            u: None,
            v: None,
            inner: None,
            spans: None,
            controls: Vec::with_capacity((surface.degree_u + 1) * (surface.degree_v + 1)),
        }
    }

    pub(crate) fn for_integral(surface: &'a NurbsSurface, along_v: bool) -> Self {
        let mut evaluation = Self::new(surface);
        evaluation.inner = Some((along_v, (0..256).map(|_| None).collect()));
        evaluation
    }

    pub(crate) fn value_and_partials(&mut self, u: f64, v: f64) -> (V3, V3, V3) {
        self.weighted_partials(u, v).0
    }

    pub(crate) fn weighted_partials(&mut self, u: f64, v: f64) -> ((V3, V3, V3), f64) {
        let surface = self.surface;
        let (u0, u1, v0, v1) = surface.domain();
        let (u, v) = (u.clamp(u0, u1), v.clamp(v0, v1));
        if !(u.is_finite() && v.is_finite()) {
            return (surface.value_and_partials(u, v), f64::NAN);
        }
        let prepare = |slot: &mut Option<PreparedAxis>, t: f64, knots: &[f64], degree, count| {
            if slot
                .as_ref()
                .is_none_or(|entry| entry.parameter != t.to_bits())
            {
                let span = find_span(knots, degree, count, t);
                let (basis, derivative) = basis_and_derivative(knots, degree, span, t);
                *slot = Some(PreparedAxis {
                    parameter: t.to_bits(),
                    span,
                    basis,
                    derivative,
                });
            }
        };
        let (slot_u, slot_v) = match &mut self.inner {
            Some((along_v, slots)) => {
                let parameter = if *along_v { v } else { u };
                let hash = parameter.to_bits().wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let slot = &mut slots[(hash >> 56) as usize];
                if *along_v {
                    (&mut self.u, slot)
                } else {
                    (slot, &mut self.v)
                }
            }
            None => (&mut self.u, &mut self.v),
        };
        prepare(
            slot_u,
            u,
            &surface.knots_u,
            surface.degree_u,
            surface.control_points.len(),
        );
        prepare(
            slot_v,
            v,
            &surface.knots_v,
            surface.degree_v,
            surface.control_points[0].len(),
        );
        let (Some(pu), Some(pv)) = (slot_u.as_ref(), slot_v.as_ref()) else {
            return (surface.value_and_partials(u, v), f64::NAN);
        };
        if self.spans != Some((pu.span, pv.span)) {
            self.controls.clear();
            for ci in pu.span - surface.degree_u..=pu.span {
                for cj in pv.span - surface.degree_v..=pv.span {
                    let c = surface.control_points[ci][cj];
                    let w = surface.weights[ci][cj];
                    self.controls.push([c[0] * w, c[1] * w, c[2] * w, w]);
                }
            }
            self.spans = Some((pu.span, pv.span));
        }
        let (bu, du, bv, dv) = (&pu.basis, &pu.derivative, &pv.basis, &pv.derivative);
        let (mut a, mut a_u, mut a_v) = ([0.0; 4], [0.0; 4], [0.0; 4]);
        // Keep the original u/v/component order, proving slice bounds once per row.
        for ((&bu, &du), row) in bu
            .iter()
            .zip(du.iter())
            .zip(self.controls.chunks_exact(bv.len()))
        {
            for ((&bv, &dv), h) in bv.iter().zip(dv.iter()).zip(row) {
                let (b, d_u, d_v) = (bu * bv, du * bv, bu * dv);
                for k in 0..4 {
                    a[k] += b * h[k];
                    a_u[k] += d_u * h[k];
                    a_v[k] += d_v * h[k];
                }
            }
        }
        let point = [a[0] / a[3], a[1] / a[3], a[2] / a[3]];
        let derive = |d: [f64; 4]| [0, 1, 2].map(|k| (d[k] - d[3] * point[k]) / a[3]);
        ((point, derive(a_u), derive(a_v)), a[3])
    }
}

struct PreparedPointAxis {
    parameter: u64,
    span: usize,
    basis: Basis,
}

/// Reuses exact operands while retaining `NurbsSurface::value`'s arithmetic.
/// Point evaluation multiplies each weight by the two basis values before
/// multiplying its control point, unlike the homogeneous derivative evaluator.
pub(crate) struct SurfacePointEvaluation<'a> {
    surface: &'a NurbsSurface,
    u: Option<PreparedPointAxis>,
    v: Option<PreparedPointAxis>,
    spans: Option<(usize, usize)>,
    controls: Vec<(V3, f64)>,
}

impl<'a> SurfacePointEvaluation<'a> {
    pub(crate) fn new(surface: &'a NurbsSurface) -> Self {
        Self {
            surface,
            u: None,
            v: None,
            spans: None,
            controls: Vec::with_capacity((surface.degree_u + 1) * (surface.degree_v + 1)),
        }
    }

    pub(crate) fn value(&mut self, u: f64, v: f64) -> V3 {
        let surface = self.surface;
        let (u0, u1, v0, v1) = surface.domain();
        let (u, v) = (u.clamp(u0, u1), v.clamp(v0, v1));
        if !(u.is_finite() && v.is_finite()) {
            return surface.value(u, v);
        }
        let prepare =
            |slot: &mut Option<PreparedPointAxis>, t: f64, knots: &[f64], degree, count| {
                if slot
                    .as_ref()
                    .is_none_or(|entry| entry.parameter != t.to_bits())
                {
                    let span = find_span(knots, degree, count, t);
                    *slot = Some(PreparedPointAxis {
                        parameter: t.to_bits(),
                        span,
                        basis: basis(knots, degree, span, t),
                    });
                }
            };
        prepare(
            &mut self.u,
            u,
            &surface.knots_u,
            surface.degree_u,
            surface.control_points.len(),
        );
        prepare(
            &mut self.v,
            v,
            &surface.knots_v,
            surface.degree_v,
            surface.control_points[0].len(),
        );
        let (Some(pu), Some(pv)) = (self.u.as_ref(), self.v.as_ref()) else {
            return surface.value(u, v);
        };
        if self.spans != Some((pu.span, pv.span)) {
            self.controls.clear();
            for i in pu.span - surface.degree_u..=pu.span {
                for j in pv.span - surface.degree_v..=pv.span {
                    self.controls
                        .push((surface.control_points[i][j], surface.weights[i][j]));
                }
            }
            self.spans = Some((pu.span, pv.span));
        }
        let (bu, bv) = (&pu.basis, &pv.basis);
        let mut acc = [0.; 4];
        for (&bua, row) in bu.iter().zip(self.controls.chunks_exact(bv.len())) {
            for (&bvb, &(c, weight)) in bv.iter().zip(row) {
                let w = weight * bua * bvb;
                acc = [
                    acc[0] + c[0] * w,
                    acc[1] + c[1] * w,
                    acc[2] + c[2] * w,
                    acc[3] + w,
                ];
            }
        }
        [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_closure_cache_tracks_transformed_controls() {
        let endpoint_test = |curve: &NurbsCurve| {
            let (lo, hi) = curve.domain();
            let size = curve
                .control_points()
                .iter()
                .flatten()
                .fold(1.0f64, |m, c| m.max(c.abs()));
            geom::dist(curve.value(lo), curve.value(hi)) <= 1e-9 * size
        };
        for gap in [
            0.,
            1e-12,
            1e-9_f64.next_down(),
            1e-9,
            1e-9_f64.next_up(),
            2e-8,
        ] {
            let mut curve = NurbsCurve::new(
                1,
                vec![[0., 0., 0.], [1., 0., 0.], [gap, 0., 0.]],
                vec![1.; 3],
                vec![0., 0., 0.5, 1., 1.],
            )
            .expect("valid near-closed curve");
            assert_eq!(curve.is_closed(), endpoint_test(&curve));
            let initial = curve.clone();
            curve.invert([0.25, 0., 0.]);
            assert!(curve.table.get().is_some());

            // The existing endpoint tolerance depends on absolute placement.
            curve.transform_points(|p| [p[0] + 1e5, p[1], p[2]]);
            assert!(curve.table.get().is_none());
            assert!(curve.is_closed());
            assert_eq!(curve.is_closed(), endpoint_test(&curve));
            assert_eq!(initial.is_closed(), endpoint_test(&initial));

            curve.transform_points(|p| [p[0] - 1e5, p[1], p[2]]);
            assert_eq!(curve.is_closed(), endpoint_test(&curve));
            if gap == 2e-8 {
                assert!(!curve.is_closed());
                curve.transform_points(|p| p.map(|x| x * 0.01));
                assert!(curve.is_closed());
                curve.transform_points(|p| p.map(|x| x * 100.));
                assert!(!curve.is_closed());
            }
            curve.transform_points(|p| [p[0] * p[0], p[1], p[2]]);
            assert_eq!(curve.is_closed(), endpoint_test(&curve));
            assert!(curve.is_closed());
            curve.transform_points(|_| [f64::NAN, 0., 0.]);
            assert!(!curve.is_closed());
            assert_eq!(curve.is_closed(), endpoint_test(&curve));
        }
    }

    #[test]
    fn curve_seed_table_preserves_scalar_samples() {
        let mut count = 0;
        for degree in [0, 1, 2, 3, 4, 7, 8, 25] {
            for scale in [1e-301, 1e-300, 1e-299, 1e-100, 1., 1e100, 1e300] {
                for offset in [0., -0.3 * scale] {
                    let knots: Vec<_> = std::iter::repeat_n(0., degree + 1)
                        .chain([0.2, 0.4, 0.4, 0.7])
                        .chain(std::iter::repeat_n(1., degree + 1))
                        .map(|x| offset + x * scale)
                        .collect();
                    let n = knots.len() - degree - 1;
                    for magnitude in [1e-100, 1., 1e100] {
                        let points: Vec<_> = (0..n)
                            .map(|i| {
                                [
                                    i as f64 * magnitude,
                                    (i % 3) as f64 * magnitude,
                                    -(i as f64) * magnitude,
                                ]
                            })
                            .collect();
                        for special in [1., f64::INFINITY, f64::NAN] {
                            let mut weights: Vec<_> =
                                (0..n).map(|i| 0.5 + (i % 5) as f64 * 0.3).collect();
                            weights[0] = special;
                            let Some(curve) =
                                NurbsCurve::new(degree, points.clone(), weights, knots.clone())
                            else {
                                continue;
                            };
                            let (lo, hi) = curve.domain();
                            let actual = curve.inversion_samples();
                            assert_eq!(actual.len(), 513);
                            for (i, &(t, p)) in actual.iter().enumerate() {
                                let expected_t = lo + (hi - lo) * i as f64 / 512_f64;
                                assert_eq!(t.to_bits(), expected_t.to_bits());
                                assert_eq!(
                                    p.map(f64::to_bits),
                                    curve.value(expected_t).map(f64::to_bits),
                                    "degree {degree}, scale {scale}, weight {special}, index {i}"
                                );
                            }
                            count += 1;
                        }
                    }
                }
            }
        }
        println!(
            "{count} synthetic curves, {} table points bit-identical",
            count * 513
        );
    }

    #[test]
    fn specialized_basis_preserves_bits_at_knots_and_degenerate_scales() {
        let bits = |basis: Basis| basis.iter().copied().map(f64::to_bits).collect::<Vec<_>>();
        for degree in 0..=MAX_DEGREE {
            for scale in [1e-301, 1e-300, 1e-299, 1., 1e300] {
                let knots: Vec<_> = std::iter::repeat_n(0., degree + 1)
                    .chain([0.2, 0.4, 0.4, 0.7])
                    .chain(std::iter::repeat_n(1., degree + 1))
                    .map(|x| x * scale)
                    .collect();
                for x in [
                    -0.,
                    0.,
                    0.19999999999999998,
                    0.2,
                    0.20000000000000004,
                    0.39999999999999997,
                    0.4,
                    0.4000000000000001,
                    0.7,
                    1.,
                    f64::NAN,
                ] {
                    let t = x * scale;
                    let n = knots.len() - degree - 1;
                    let span = find_span(&knots, degree, n, t);
                    let dynamic_degree = std::hint::black_box(degree);
                    let (expected, lower) = if degree < SMALL_DEGREE {
                        (
                            basis_in::<SMALL_DEGREE>(&knots, dynamic_degree, span, t),
                            basis_and_lower_in::<SMALL_DEGREE>(&knots, dynamic_degree, span, t),
                        )
                    } else {
                        (
                            basis_in::<{ MAX_DEGREE + 1 }>(&knots, dynamic_degree, span, t),
                            basis_and_lower_in::<{ MAX_DEGREE + 1 }>(
                                &knots,
                                dynamic_degree,
                                span,
                                t,
                            ),
                        )
                    };
                    assert_eq!(
                        bits(basis(&knots, degree, span, t)),
                        bits(expected),
                        "degree {degree}, scale {scale}, t {t}"
                    );
                    let actual = basis_and_lower(&knots, degree, span, t);
                    assert_eq!(
                        (bits(actual.0), bits(actual.1)),
                        (bits(lower.0), bits(lower.1)),
                        "lower degree {degree}, scale {scale}, t {t}"
                    );
                }
            }
        }
    }

    #[test]
    fn integral_evaluator_preserves_bits_across_spans_and_clamps() {
        let bits = |(p, u, v): (V3, V3, V3)| [p, u, v].map(|v| v.map(f64::to_bits));
        for (degree_u, degree_v) in [(0, 1), (1, 3), (3, 2), (3, 3), (7, 8), (25, 25)] {
            for inner in [[0.2, 0.4, 0.7], [0.2, 0.4, 0.4]] {
                let knots = |degree| {
                    std::iter::repeat_n(0.0, degree + 1)
                        .chain(inner)
                        .chain(std::iter::repeat_n(1.0, degree + 1))
                        .collect()
                };
                let points = (0..degree_u + 4)
                    .map(|i| {
                        (0..degree_v + 4)
                            .map(|j| [i as f64 - 2.0, j as f64 - 3.0, (i * j) as f64 * 0.003])
                            .collect()
                    })
                    .collect();
                let weights = (0..degree_u + 4)
                    .map(|i| {
                        (0..degree_v + 4)
                            .map(|j| 0.5 + ((i + 2 * j) % 7) as f64 * 0.125)
                            .collect()
                    })
                    .collect();
                let surface = NurbsSurface::new(
                    degree_u,
                    degree_v,
                    points,
                    weights,
                    knots(degree_u),
                    knots(degree_v),
                )
                .expect("valid rational test surface");
                let mut evaluator = SurfaceEvaluation::new(&surface);
                let mut points = SurfacePointEvaluation::new(&surface);
                let coordinates: Vec<f64> = [
                    -1.0,
                    -0.0,
                    0.0,
                    0.2,
                    0.399999999,
                    0.4,
                    0.400000001,
                    0.7,
                    1.0,
                    2.0,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NAN,
                ]
                .into_iter()
                .chain((0..80).map(|k| k as f64 / 79.0))
                .collect();
                for reverse in [false, true] {
                    for &u in &coordinates {
                        for &v in &coordinates {
                            let (u, v) = if reverse { (v, u) } else { (u, v) };
                            assert_eq!(
                                points.value(u, v).map(f64::to_bits),
                                surface.value(u, v).map(f64::to_bits),
                                "point degrees {degree_u}/{degree_v}, ({u}, {v})"
                            );
                            assert_eq!(
                                bits(evaluator.value_and_partials(u, v)),
                                bits(surface.value_and_partials(u, v)),
                                "degrees {degree_u}/{degree_v}, ({u}, {v})"
                            );
                            let (_, du, dv) = surface.value_and_partials(u, v);
                            assert_eq!(
                                bits(evaluator.mesh_point_and_partials(u, v)),
                                bits((surface.value(u, v), du, dv)),
                                "mesh degrees {degree_u}/{degree_v}, ({u}, {v})"
                            );
                        }
                    }
                }
                assert_eq!(evaluator.controls.len(), (degree_u + 1) * (degree_v + 1));
                assert_eq!(
                    evaluator.controls.capacity(),
                    (degree_u + 1) * (degree_v + 1)
                );
            }
        }
    }

    /// A rational biquadratic quarter-cylinder patch: exact circle in u, line in v.
    fn quarter_cylinder() -> NurbsSurface {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let rows = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let control_points = rows
            .iter()
            .map(|&[x, y]| vec![[x, y, 0.0], [x, y, 2.0]])
            .collect();
        let weights = vec![vec![1.0, 1.0], vec![w, w], vec![1.0, 1.0]];
        NurbsSurface::new(
            2,
            1,
            control_points,
            weights,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn batched_inversion_preserves_bits_across_points_and_seeds() {
        let surface = quarter_cylinder();
        let mut evaluator = SurfaceEvaluation::new(&surface);
        for u in [0., 0.01, 0.3, 0.5, 0.9, 1.] {
            for v in [0., 0.2, 0.8, 1.] {
                for offset in [[0.; 3], [0.001, -0.002, 0.003], [1., -2., 3.]] {
                    let point = geom::add(surface.value(u, v), offset);
                    for hint in [None, Some((u, v)), Some((0., 0.)), Some((1., 1.))] {
                        let cached = evaluator.invert(point, hint);
                        let direct = surface.invert(point, hint);
                        assert_eq!(
                            (cached.0.to_bits(), cached.1.to_bits()),
                            (direct.0.to_bits(), direct.1.to_bits()),
                            "{point:?}, {hint:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn analytic_partials_match_finite_differences() {
        let s = quarter_cylinder();
        for (u, v) in [(0.2, 0.3), (0.5, 0.5), (0.9, 0.1)] {
            let (p, su, sv) = s.value_and_partials(u, v);
            assert!(
                (p[0].hypot(p[1]) - 1.0).abs() < 1e-12,
                "on the unit cylinder"
            );
            let h = 1e-6;
            let fu = geom::scale(geom::sub(s.value(u + h, v), s.value(u - h, v)), 0.5 / h);
            let fv = geom::scale(geom::sub(s.value(u, v + h), s.value(u, v - h)), 0.5 / h);
            assert!(geom::dist(su, fu) < 1e-6 && geom::dist(sv, fv) < 1e-6);
        }
    }

    #[test]
    fn nearest_grid_matches_the_full_scan_and_measures_few_points() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rotated_seam_band.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let (mut surfaces, mut ties, mut near_measured, mut near_grid) = (0, 0, 0, 0);
        for face in &part.faces {
            let geom::Surface::Freeform { surface: s, .. } = &face.surface else {
                continue;
            };
            surfaces += 1;
            let s = s.chart();
            let g = s.grid();
            let size = g.us.len() * g.vs.len();
            let (lo, hi) = s.control_bounds();
            let centre = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]));
            let span = geom::dist(lo, hi);
            // Grid points themselves (a repeated point is a tie), points just off the surface
            // between grid points, the midpoints of grid neighbours, and far points.
            let mut near = Vec::new();
            for i in (0..g.us.len()).step_by(3) {
                for j in (0..g.vs.len()).step_by(3) {
                    near.push(g.points[i][j]);
                    let (u, v) = (
                        0.3 * g.us[i] + 0.7 * g.us[(i + 1).min(g.us.len() - 1)],
                        0.6 * g.vs[j] + 0.4 * g.vs[(j + 1).min(g.vs.len() - 1)],
                    );
                    near.push(geom::add(s.value(u, v), [1e-3 * span, 0.0, -2e-3 * span]));
                    if i + 1 < g.us.len() {
                        let q = g.points[i + 1][j];
                        near.push([0, 1, 2].map(|k| 0.5 * (g.points[i][j][k] + q[k])));
                    }
                }
            }
            let mut far = vec![
                centre,
                [f64::NAN, 0.0, 0.0],
                [f64::INFINITY, 0.0, 0.0],
                [1e300, -1e300, 1e300],
            ];
            for k in [0.5, 3.0, 1e3, 1e9] {
                for dir in [
                    [1.0, 0.0, 0.0],
                    [0.0, -1.0, 0.0],
                    [0.6, 0.0, 0.8],
                    [-0.5, 0.5, 0.7],
                ] {
                    far.push(geom::add(centre, geom::scale(dir, k * span)));
                }
            }
            for (n, p) in near.iter().chain(&far).enumerate() {
                let (seed, measured) = s.nearest_grid_counted(*p);
                let want = s.nearest_grid_scan(*p);
                assert_eq!(
                    (seed.0.to_bits(), seed.1.to_bits()),
                    (want.0.to_bits(), want.1.to_bits()),
                    "query {p:?}"
                );
                let d = g.points.iter().flatten().map(|q| geom::dist(*q, *p));
                let least = d.clone().fold(f64::INFINITY, f64::min);
                ties += usize::from(d.filter(|&x| x == least).count() > 1);
                if n < near.len() {
                    near_measured += measured;
                    near_grid += size;
                }
            }
        }
        assert!(surfaces > 0 && ties > 0, "{surfaces} surfaces, {ties} ties");
        // A full scan measures every grid point; near the surface a handful of blocks do.
        assert!(
            5 * near_measured < near_grid,
            "{near_measured} of {near_grid} grid points measured"
        );
    }

    /// Points on, beside and far from the surfaces, the reach from nothing to a tenth of them.
    #[test]
    fn starts_are_those_of_a_full_scan() {
        let mut surfaces = vec![quarter_cylinder(), thin_arc_strip()];
        for name in ["rotated_seam_band.step", "bspline_fold_rational.step.gz"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures")
                .join(name);
            let part = crate::step::read_step_file(&path).unwrap();
            surfaces.extend(
                part.faces
                    .into_iter()
                    .filter_map(|face| match face.surface {
                        geom::Surface::Freeform { surface, .. } => Some(*surface),
                        _ => None,
                    }),
            );
        }
        let (mut found, mut none) = (0, 0);
        for s in &surfaces {
            let s = s.chart();
            let (u0, u1, v0, v1) = s.domain();
            let (lo, hi) = s.control_bounds();
            let size = geom::dist(lo, hi);
            for n in 0..60_u32 {
                let at = |n: u32| f64::from(n % 11) / 10.;
                let (u, v) = (u0 + at(n) * (u1 - u0), v0 + at(3 * n + 1) * (v1 - v0));
                let far = [0., 1e-9, 1e-4, 0.03, 5.][n as usize % 5] * size;
                let dir = [at(n + 2) - 0.5, at(5 * n) - 0.5, at(7 * n + 3) - 0.5];
                let p = geom::add(s.value(u, v), geom::scale(dir, far));
                for tolerance in [0., 1e-9, 1e-3 * size, 0.1 * size] {
                    let starts = s.starts(p, tolerance);
                    assert_eq!(starts, s.starts_scan(p, tolerance), "{p:?} {tolerance}");
                    *if starts.is_empty() {
                        &mut none
                    } else {
                        &mut found
                    } += 1;
                }
            }
            assert_eq!(
                s.starts([f64::NAN; 3], 1.),
                s.starts_scan([f64::NAN; 3], 1.)
            );
        }
        assert!(found > 100 && none > 100, "{found} {none}");
    }

    #[test]
    fn inversion_recovers_parameters() {
        let s = quarter_cylinder();
        for (u, v) in [(0.1, 0.9), (0.6, 0.4)] {
            let (iu, iv) = s.invert(s.value(u, v), None);
            assert!((iu - u).abs() < 1e-9 && (iv - v).abs() < 1e-9);
        }
    }

    #[test]
    fn ray_hits_find_the_patch() {
        let s = quarter_cylinder();
        let (hits, grazing) =
            s.ray_hits([0.0, 0.0, 1.0], geom::unit([1.0, 1.0, 0.0]).unwrap(), 10.0);
        assert_eq!(hits.len(), 1);
        assert!(!grazing);
        assert!((hits[0].0 - 1.0).abs() < 1e-9);
    }

    /// A thin flat strip bent round a quarter circle (radii 54.36 to 55, the shape of a thread
    /// flank): its seed grid's chords cut inside the arc by more than the strip is wide.
    fn thin_arc_strip() -> NurbsSurface {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let rows = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let control_points = rows
            .iter()
            .map(|&[x, y]| [54.36, 55.0].map(|r| [r * x, r * y, 0.0]).to_vec())
            .collect();
        let weights = vec![vec![1.0, 1.0], vec![w, w], vec![1.0, 1.0]];
        NurbsSurface::new(
            2,
            1,
            control_points,
            weights,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn ray_hits_find_crossings_outside_the_seed_grids_chords() {
        let s = thin_arc_strip();
        // Near the outer rim, midway between two grid columns, where the arc bulges furthest
        // beyond the chords (about 0.06 mm, against a strip 0.64 mm wide in 16 rows).
        for degrees in [47.8125f64, 20.0, 84.375] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let target = [54.99 * cos, 54.99 * sin, 0.0];
            let dir = geom::unit([0.3, -0.2, -1.0]).unwrap();
            let origin = geom::sub(target, geom::scale(dir, 10.0));
            let (hits, grazing) = s.ray_hits(origin, dir, 100.0);
            assert!(!grazing);
            assert_eq!(hits.len(), 1, "at {degrees}°");
            assert!((hits[0].0 - 10.0).abs() < 1e-9);
        }
    }

    #[test]
    fn ray_hits_flag_a_ray_that_touches_or_nearly_misses() {
        let s = quarter_cylinder();
        let (sin, cos) = 0.7f64.sin_cos();
        let tangent = [-sin, cos, 0.0];
        // Touching the cylinder along a tangent: not a clean crossing.
        let touch = [cos, sin, 1.0];
        let (_, grazing) = s.ray_hits(geom::sub(touch, geom::scale(tangent, 5.0)), tangent, 10.0);
        assert!(grazing);
        // Passing clearly outside it: a clean miss, not an ambiguous one.
        let clear = [1.001 * cos, 1.001 * sin, 1.0];
        let (hits, grazing) =
            s.ray_hits(geom::sub(clear, geom::scale(tangent, 5.0)), tangent, 10.0);
        assert!(hits.is_empty() && !grazing);
    }

    #[test]
    fn malformed_arrays_are_refused() {
        assert!(NurbsCurve::new(2, vec![[0.0; 3]; 3], vec![1.0; 3], vec![0.0, 1.0]).is_none());
        assert!(
            NurbsCurve::new(
                1,
                vec![[0.0; 3], [1.0; 3]],
                vec![1.0, -1.0],
                vec![0.0, 0.0, 1.0, 1.0]
            )
            .is_none()
        );
        assert!(
            NurbsSurface::new(
                1,
                1,
                vec![vec![[0.0; 3]; 2]; 2],
                vec![vec![1.0; 2]; 1],
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0]
            )
            .is_none()
        );
    }

    /// An end knot repeated more than `degree + 1` times is malformed (#947); the same knots within
    /// the count are not.
    #[test]
    fn an_end_knot_repeated_too_often_is_refused() {
        let ends = [vec![0.0, 0.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 0.0, 1.0, 1.0]];
        let sound = vec![0.0, 0.0, 0.5, 1.0, 1.0];
        let curve = |k: &Vec<f64>| NurbsCurve::new(1, vec![[0.0; 3]; 3], vec![1.0; 3], k.clone());
        let net = |u: &Vec<f64>, v: &Vec<f64>| {
            let (points, weights) = (vec![vec![[0.0; 3]; 3]; 3], vec![vec![1.0; 3]; 3]);
            NurbsSurface::new(1, 1, points, weights, u.clone(), v.clone())
        };
        assert!(curve(&sound).is_some() && net(&sound, &sound).is_some());
        for bad in &ends {
            assert!(curve(bad).is_none());
            assert!(net(bad, &sound).is_none() && net(&sound, bad).is_none());
        }
    }

    /// Valid knots that go on past the domain may repeat its last value: the empty span before it
    /// has no basis there (#947).
    #[test]
    fn a_repeated_knot_at_the_end_of_an_unclamped_domain_is_evaluated() {
        let knots = vec![0.0, 0.0, 0.0, 2.0, 2.0, 3.0, 4.0];
        let poles = [[0.0; 3], [1.0, 2.0, 0.0], [3.0, 0.0, 0.0], [9.0; 3]];
        let curve = NurbsCurve::new(2, poles.to_vec(), vec![1.0; 4], knots.clone()).unwrap();
        // The one quadratic piece ends at the third pole, along the second leg.
        assert_eq!(curve.domain(), (0.0, 2.0));
        assert_eq!(curve.value(2.0), poles[2]);
        assert_eq!(curve.value(1.0), [1.25, 1.0, 0.0]);
        assert_eq!(curve.derivative(2.0), [2.0, -2.0, 0.0]);
        let rows = poles.map(|p| vec![p, [p[0], p[1], 1.0]]).to_vec();
        let ruled = vec![0.0, 0.0, 1.0, 1.0];
        let sheet = NurbsSurface::new(2, 1, rows, vec![vec![1.0; 2]; 4], knots, ruled).unwrap();
        assert_eq!(sheet.value(2.0, 0.0), poles[2]);
    }

    #[test]
    fn closed_curves_are_detected() {
        let square = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let closed =
            NurbsCurve::new(1, square, vec![1.0; 4], vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0]).unwrap();
        assert!(closed.is_closed());
        let open = NurbsCurve::new(
            1,
            vec![[0.0; 3], [1.0, 0.0, 0.0]],
            vec![1.0; 2],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert!(!open.is_closed());
        assert!((open.invert([0.25, 0.1, 0.0]) - 0.25).abs() < 1e-12);
    }

    #[test]
    fn curve_derivative_matches_finite_differences() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let arc = NurbsCurve::new(
            2,
            vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            vec![1.0, h, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        for t in [0.1, 0.5, 0.9] {
            let d = arc.derivative(t);
            let e = 1e-6;
            let (p, q) = (arc.value(t + e), arc.value(t - e));
            for k in 0..3 {
                assert!((d[k] - (p[k] - q[k]) / (2.0 * e)).abs() < 1e-7);
            }
            // Tangent to the unit circle.
            assert!(crate::geom::dot(d, arc.value(t)).abs() < 1e-12);
        }
    }

    /// #969: a thread's edges 0.000004 mm long run over 2.9e-8 of a parameter near 60. The step
    /// the inversion took its slope from was smaller than the parameter's last digit: no slope,
    /// and every sample of the edge between its ends was NaN.
    #[test]
    fn a_very_short_parameter_range_inverts_like_a_long_one() {
        let (a, b) = (
            [281.78593597709994, 200.3338464556044, -77.45132466302844],
            [281.7859384056103, 200.33384298518232, -77.45132552758406],
        );
        let at = |k: f64| geom::add(a, geom::scale(geom::sub(b, a), k));
        for (lo, hi) in [
            (59.85971557236517, 59.85971560116214),
            (59.85971557236517, 59.85971557236517_f64.next_up()),
            (-1e9, -1e9 + 1e-5),
            (0.0, 1.0),
        ] {
            let knots = [[lo; 8], [hi; 8]].concat();
            let points = (0..8).map(|k| at(f64::from(k) / 7.0)).collect();
            let curve = NurbsCurve::new(7, points, vec![1.0; 8], knots).unwrap();
            for k in 0..=16 {
                let p = at(f64::from(k) / 16.0);
                let t = curve.invert(p);
                assert!((lo..=hi).contains(&t), "{lo} to {hi}: {t}");
                // As near as the range's own numbers allow.
                let digit = (lo.abs().max(hi.abs()) * f64::EPSILON / (hi - lo)).min(1.0);
                let off = geom::dist(curve.value(t), p) / geom::dist(a, b);
                assert!(off <= 1e-6 + 2.0 * digit, "{lo} to {hi}: {off}");
            }
            let edge = crate::geom::Curve::Nurbs(curve);
            let samples = crate::sampling::sample_edge(&edge, a, b, true, false);
            assert!(
                samples.iter().flatten().all(|x| x.is_finite()),
                "{lo} to {hi}"
            );
        }
        // A corner has no exact derivative to go by: a step that isn't lost must be used.
        let corner = NurbsCurve::new(
            1,
            vec![[0.0; 3], [50.0, 0.0, 0.0], [50.0, 50.0, 0.0]],
            vec![1.0; 3],
            vec![1e9, 1e9, 1e9 + 4.0, 1e9 + 8.0, 1e9 + 8.0],
        )
        .unwrap();
        let p = [49.96, 0.0, 0.0];
        let off = geom::dist(corner.value(corner.invert(p)), p);
        assert!(off < 1e-5, "{off}");
    }
}
