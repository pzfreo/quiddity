//! Certify regularity over whole knot spans, including their ends. A fold
//! can be arbitrarily narrow, so testing only quadrature nodes is unsafe.
use super::{Bezier, MAX_DEGREE, NurbsCurve, NurbsSurface, breaks};
use crate::geom::{V3, cross, dist, dot, norm, scale, unit};

type Pole = [f64; 4];
type Net = Vec<Vec<Pole>>;

fn xyz(p: Pole) -> V3 {
    [p[0], p[1], p[2]]
}

fn transpose(net: &Net) -> Net {
    (0..net[0].len())
        .map(|j| net.iter().map(|row| row[j]).collect())
        .collect()
}

impl NurbsSurface {
    pub(crate) fn regular_offset(&self, d: f64, revolved: bool) -> Option<()> {
        // Require C1 joins, except the exact circle quadrants of a revolution.
        let smooth = |k: &[f64], p: usize| {
            p > 0
                && k[p..k.len() - p]
                    .windows(p)
                    .all(|w| w[0] == k[p] || w[0] == k[k.len() - 1 - p] || w[0] != w[p - 1])
        };
        if (!revolved && !smooth(&self.knots_u, self.degree_u))
            || !smooth(&self.knots_v, self.degree_v)
        {
            return None;
        }
        let us = breaks(&self.knots_u, self.degree_u);
        let vs = breaks(&self.knots_v, self.degree_v);
        let mut budget = 100_000;
        let rows = self
            .control_points
            .iter()
            .zip(&self.weights)
            .map(|(p, w)| {
                NurbsCurve::new(self.degree_v, p.clone(), w.clone(), self.knots_v.clone())
            })
            .collect::<Option<Vec<_>>>()?;
        for v in vs.windows(2) {
            let strip: Net = rows
                .iter()
                .map(|r| r.bezier_on(v[0], v[1]).to_vec())
                .collect();
            let columns = transpose(&strip)
                .iter()
                .map(|column| {
                    let p = column.iter().map(|&h| scale(xyz(h), 1. / h[3])).collect();
                    let w = column.iter().map(|h| h[3]).collect();
                    NurbsCurve::new(self.degree_u, p, w, self.knots_u.clone())
                })
                .collect::<Option<Vec<_>>>()?;
            for u in us.windows(2) {
                let patch = columns
                    .iter()
                    .map(|r| r.bezier_on(u[0], u[1]).to_vec())
                    .collect();
                certify(patch, d.abs(), 0, &mut budget)?;
            }
        }
        Some(())
    }
}

// Differentiate each Bézier row on its local unit interval.
fn derivative(net: &Net) -> Net {
    net.iter()
        .map(|row| {
            let p = (row.len() - 1) as f64;
            row.windows(2)
                .map(|w| std::array::from_fn(|i| p * (w[1][i] - w[0][i])))
                .collect()
        })
        .collect()
}

fn certify(mut patch: Net, d: f64, depth: usize, budget: &mut usize) -> Option<()> {
    *budget = budget.checked_sub(1)?;
    // Translate to a corner so weight derivatives multiply small positions.
    let h = patch[0][0];
    let origin = scale(xyz(h), 1. / h[3]);
    let (mut radius, mut weight) = (0_f64, 0_f64);
    for p in patch.iter_mut().flatten() {
        if !p.iter().all(|a| a.is_finite()) || p[3] <= 0. {
            return None;
        }
        for k in 0..3 {
            p[k] -= p[3] * origin[k];
        }
        radius = radius.max(norm(xyz(*p)) / p[3]);
        weight = weight.max(p[3]);
    }
    // For H=(wS,w), bound H_i.xyz - S w_i in a ball by the convex
    // hull property. For first derivatives this is w S_i, and for second
    // derivatives its normal component is w n·S_ij.
    let ball = |net: &Net| {
        let centre = net[0].first().copied().map(xyz).unwrap_or_default();
        let error = net
            .iter()
            .flatten()
            .map(|&p| dist(xyz(p), centre) + radius * p[3].abs())
            .fold(0., f64::max);
        (centre, error)
    };
    let u = derivative(&patch);
    let v = derivative(&transpose(&patch));
    let (x, a) = ball(&u);
    let (y, b) = ball(&v);
    let error = norm(x) * b + norm(y) * a + a * b;
    let normal = cross(x, y);
    if norm(normal) > error {
        let n = unit(normal)?;
        let normal_error = 2. * error / norm(normal);
        let bend = |net: Net| {
            let (z, c) = ball(&net);
            d * weight * (dot(n, z).abs() + normal_error * norm(z) + c)
        };
        // Positive definiteness of I - d II (scaled by w²) excludes
        // crossing either focal distance, even if both stretches reverse.
        let e = (norm(x) - a).powi(2) - bend(derivative(&u));
        let g = (norm(y) - b).powi(2) - bend(derivative(&v));
        let f = dot(x, y).abs() + error + bend(derivative(&transpose(&u)));
        if e > 0. && e * g > f * f + 1e-12 * dot(normal, normal) {
            return Some(());
        }
    }
    if depth >= 20 {
        return None;
    }
    // Bisect, alternating parameter directions.
    let (left, right): (Net, Net) = patch
        .iter()
        .map(|row| {
            let mut curve = Bezier {
                points: [[0.; 4]; MAX_DEGREE + 1],
                len: row.len(),
            };
            curve.points[..row.len()].copy_from_slice(row);
            let (a, b) = curve.halves();
            (a.to_vec(), b.to_vec())
        })
        .unzip();
    certify(transpose(&left), d, depth + 1, budget)?;
    certify(transpose(&right), d, depth + 1, budget)
}
