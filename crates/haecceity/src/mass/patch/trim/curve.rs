//! Rational Bézier extraction and knot-line crossing isolation.
use super::*;

pub(super) type Pole = [f64; 4];

pub(super) fn point(p: Pole) -> V3 {
    [p[0] / p[3], p[1] / p[3], p[2] / p[3]]
}

fn mix(a: Pole, b: Pole, t: f64) -> Pole {
    std::array::from_fn(|k| (b[k] - a[k]).mul_add(t, a[k]))
}

pub(super) struct Piece(pub(super) Vec<Pole>);

impl Piece {
    /// Ray parity from each piece's start against the other. Once the
    /// control hulls separate, each curve can deform to its chord without
    /// crossing the other start. Unresolved contact refuses the face.
    pub(super) fn parity(&self, b: &Self, tol: f64, depth: usize) -> Option<(bool, bool)> {
        spend_work()?;
        let normal = |p: &Self| {
            let [x, y, _] = geom::sub(p.last(), p.first());
            [-y, x]
        };
        // Nonparallel straight segments sharing an endpoint meet only
        // there. Subdivision points on curved pieces are never vertices.
        let [u, v] = normal(self);
        let [s, t] = normal(b);
        let corner = depth == 0
            && self.0.len() == 2
            && b.0.len() == 2
            && (u * t - v * s).abs() > tol * (u.abs() + v.abs() + s.abs() + t.abs())
            && [self.first(), self.last()]
                .iter()
                .any(|&p| p == b.first() || p == b.last());
        for [x, y] in [[1., 0.], [0., 1.], [u, v], [s, t]] {
            let range = |piece: &Self| {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for &h in &piece.0 {
                    let [u, v, _] = point(h);
                    let d = x * u + y * v;
                    let pad = tol * (x.abs() + y.abs());
                    if h[3] <= 0. || !d.is_finite() || !pad.is_finite() {
                        return None;
                    }
                    lo = lo.min(d - pad);
                    hi = hi.max(d + pad);
                }
                Some((lo, hi))
            };
            let (lo, hi) = range(self)?;
            let (l, r) = range(b)?;
            if corner || hi < l || r < lo {
                let crosses = |[u, v, _]: V3, p: &Self| {
                    let [x, y, _] = p.first();
                    let [s, t, _] = p.last();
                    (y > v) != (t > v) && u < x + (s - x) * ((v - y) / (t - y))
                };
                return Some((crosses(self.first(), b), crosses(b.first(), self)));
            }
        }
        if depth >= 96 || self.0.len() == 2 && b.0.len() == 2 {
            return None;
        }
        if self.0.len() == 2 {
            return b.parity(self, tol, depth + 1).map(|(x, y)| (y, x));
        }
        let (left, right) = self.split(0.5);
        // Only the left half retains our start. The ray from b crosses both halves.
        let (x, y) = b.parity(&left, tol, depth + 1)?;
        let (z, _) = b.parity(&right, tol, depth + 1)?;
        Some((y, x ^ z))
    }

    pub(super) fn line(a: V3, b: V3) -> Self {
        Self([a, b].map(|[x, y, z]| [x, y, z, 1.]).to_vec())
    }
    pub(super) fn first(&self) -> V3 {
        point(self.0[0])
    }
    pub(super) fn last(&self) -> V3 {
        point(self.0[self.0.len() - 1])
    }

    // de Casteljau's penultimate level gives the tangent as well.
    pub(super) fn sample(&self, t: f64) -> (V3, f64) {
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

    // A large ratio of weights can concentrate almost all the motion
    // before the first node of both rules. Bisect the curve itself.
    pub(super) fn condition(self, height: Line, depth: usize, out: &mut Vec<Self>) -> Option<()> {
        if depth > 64
            || out.len() >= MAX_PANELS
            || !self
                .0
                .iter()
                .all(|p| p[3] > 0. && p.iter().all(|x| x.is_finite()))
        {
            return None;
        }
        let (mut lo, mut hi) = (f64::INFINITY, 0_f64);
        for p in &self.0 {
            let w = height.at(p[0], p[3]);
            lo = lo.min(w);
            hi = hi.max(w);
        }
        if lo > 0. && hi <= 16. * lo {
            out.push(self);
            return Some(());
        }
        if hi <= 0. {
            return None;
        }
        let (a, b) = self.split(0.5);
        a.condition(height, depth + 1, out)?;
        b.condition(height, depth + 1, out)
    }

    /// Subdivide at every crossing, even a pair on the same side of the
    /// two end points. One sign variation isolates a unique simple root.
    fn cut(self, axis: usize, line: Line, depth: usize, out: &mut Vec<Self>) -> Option<()> {
        if depth > 64 || out.len() >= MAX_PANELS {
            return None;
        }
        let mut prev = 0.;
        let mut changes = 0;
        for h in &self.0 {
            let d = line.distance(axis, *h);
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
            l.cut(axis, line, depth + 1, out)?;
            return r.cut(axis, line, depth + 1, out);
        }
        // Evaluate the signed distance polynomial directly. Subtracting
        // the knot after division loses roots close to a tangency.
        let mut distances = [0.; crate::nurbs::MAX_DEGREE + 1];
        for (v, h) in distances.iter_mut().zip(&self.0) {
            *v = line.distance(axis, *h);
        }
        let (mut a, mut b) = (0., 1.);
        for _ in 0..100 {
            let t = 0.5 * (a + b);
            if t == a || t == b {
                break;
            }
            let mut tmp = distances;
            for m in (1..self.0.len()).rev() {
                for i in 0..m {
                    tmp[i] = (tmp[i + 1] - tmp[i]).mul_add(t, tmp[i]);
                }
            }
            let y = tmp[0];
            if y == 0. {
                a = t;
                b = t;
                break;
            }
            if !y.is_finite() {
                return None;
            }
            if (y > 0.) == (prev > 0.) {
                b = t;
            } else {
                a = t;
            }
        }
        let (mut l, mut r) = self.split(0.5 * (a + b));
        let joint = l.0.last_mut()?;
        joint[axis] = line.at(joint[0], joint[3]);
        r.0[0] = *joint;
        out.extend([l, r]);
        Some(())
    }
}

/// In a bilinear graph a projected v knot can slope across a u span.
#[derive(Clone, Copy)]
pub(super) struct Line {
    pub(super) intercept: f64,
    pub(super) slope: f64,
}
impl Line {
    pub(super) fn constant(k: f64) -> Self {
        Self {
            intercept: k,
            slope: 0.,
        }
    }
    pub(super) fn at(self, x: f64, w: f64) -> f64 {
        self.slope.mul_add(x, self.intercept * w)
    }
    pub(super) fn distance(self, axis: usize, h: Pole) -> f64 {
        h[axis] - self.at(h[0], h[3])
    }
}

// Split near the middle of the remaining range, then consider only
// lines on the retained side. Long edges need not scan a growing list
// of fragments for every knot.
fn partition(
    curve: Piece,
    axis: usize,
    lines: &[Line],
    base: usize,
    out: &mut Vec<(usize, Piece)>,
) -> Option<()> {
    if out.len() >= MAX_PANELS {
        return None;
    }
    if lines.len() == 2 {
        if !curve.0.iter().all(|&h| {
            let tol = 2e-12 * h[3];
            lines[0].distance(axis, h) >= -tol && lines[1].distance(axis, h) <= tol
        }) {
            return None;
        }
        out.push((base, curve));
        return Some(());
    }
    let mid = lines.len() / 2;
    let mut parts = Vec::new();
    curve.cut(axis, lines[mid], 0, &mut parts)?;
    for piece in parts {
        // A midpoint very close to a tangency can round onto the line.
        // After isolation the control polygon is on one side. Use the
        // coefficient farthest from zero to decide which side.
        let side = piece
            .0
            .iter()
            .map(|&h| lines[mid].distance(axis, h))
            .max_by(|a, b| a.abs().total_cmp(&b.abs()))?;
        if side <= 0. {
            partition(piece, axis, &lines[..=mid], base, out)?;
        } else {
            partition(piece, axis, &lines[mid..], base + mid, out)?;
        }
    }
    Some(())
}

pub(super) fn split_at_lines(
    curve: Piece,
    axis: usize,
    lines: &[Line],
) -> Option<Vec<(usize, Piece)>> {
    let mut out = Vec::new();
    // Include the outer limits: a curve can leave the patch and return.
    let mut first = Vec::new();
    curve.cut(axis, *lines.first()?, 0, &mut first)?;
    for piece in first {
        let mut last = Vec::new();
        piece.cut(axis, *lines.last()?, 0, &mut last)?;
        for p in last {
            partition(p, axis, lines, 0, &mut out)?;
        }
    }
    Some(out)
}

pub(super) fn pieces(curve: &Curve, a: f64, b: f64, map: impl Fn(V3) -> V3) -> Option<Vec<Piece>> {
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
