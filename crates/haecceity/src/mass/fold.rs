//! Does the normal of a knot cell turn back on itself?
//!
//! The area density |Su x Sv| is the square root of a polynomial. It has a
//! kink along a fold, where the normal N = Su x Sv passes through zero, and
//! almost a kink where N swings round close to zero. When either lies
//! between the side of a panel and the first quadrature node, two rules can
//! agree on the same wrong area.
use super::*;
use crate::nurbs::{MAX_DEGREE, NurbsCurve, NurbsSurface};
use std::borrow::Cow;

type Net<T> = Vec<Vec<T>>;

/// Row n of Pascal's triangle, up to the degree of a rational cell's normal.
fn binomials(n: usize) -> &'static [f64] {
    static ROWS: OnceLock<Vec<Vec<f64>>> = OnceLock::new();
    let rows = ROWS.get_or_init(|| {
        let row = |n: usize| {
            let mut row = vec![1.];
            for k in 0..n {
                row.push(row[k] * (n - k) as f64 / (k + 1) as f64);
            }
            row
        };
        (0..=3 * MAX_DEGREE).map(row).collect()
    });
    &rows[n]
}

/// The Bernstein coefficients of a product of two tensor polynomials.
fn product<A: Copy, B: Copy>(a: &Net<A>, b: &Net<B>, mul: impl Fn(A, B) -> V3) -> Net<V3> {
    let (p, q, r, s) = (a.len() - 1, a[0].len() - 1, b.len() - 1, b[0].len() - 1);
    let [bp, bq, br, bs] = [p, q, r, s].map(binomials);
    let (bu, bv) = (binomials(p + r), binomials(q + s));
    let mut out = vec![vec![[0.; 3]; q + s + 1]; p + r + 1];
    for (i, x) in a.iter().enumerate() {
        for (k, y) in b.iter().enumerate() {
            let cu = bp[i] * br[k] / bu[i + k];
            for (j, &x) in x.iter().enumerate() {
                for (l, &y) in y.iter().enumerate() {
                    let c = cu * bq[j] * bs[l] / bv[j + l];
                    out[i + k][j + l] = geom::add(out[i + k][j + l], geom::scale(mul(x, y), c));
                }
            }
        }
    }
    out
}

fn along_u<T: Copy>(a: &Net<T>, f: impl Fn(T, T, f64) -> T) -> Net<T> {
    let p = (a.len() - 1) as f64;
    a.windows(2)
        .map(|w| w[1].iter().zip(&w[0]).map(|(&x, &y)| f(x, y, p)).collect())
        .collect()
}

fn along_v<T: Copy>(a: &Net<T>, f: impl Fn(T, T, f64) -> T) -> Net<T> {
    let q = (a[0].len() - 1) as f64;
    a.iter()
        .map(|r| r.windows(2).map(|w| f(w[1], w[0], q)).collect())
        .collect()
}

/// Split `[0, 1]` in u at `t`, by de Casteljau.
fn split(a: &Net<V3>, t: f64) -> (Net<V3>, Net<V3>) {
    let mut level = a.clone();
    let (mut left, mut right) = (vec![], vec![]);
    while !level.is_empty() {
        left.push(level[0].clone());
        right.push(level[level.len() - 1].clone());
        level = level
            .windows(2)
            .map(|w| {
                w[0].iter()
                    .zip(&w[1])
                    .map(|(&x, &y)| geom::add(geom::scale(x, 1. - t), geom::scale(y, t)))
                    .collect()
            })
            .collect();
    }
    right.reverse();
    (left, right)
}

/// The coefficients along v on the line at `t`, in one pass.
fn row_at(a: &Net<V3>, t: f64) -> Vec<V3> {
    let n = a.len() - 1;
    let c = binomials(n);
    let mut row = vec![[0.; 3]; a[0].len()];
    for (i, r) in a.iter().enumerate() {
        let b = c[i] * t.powi(i as i32) * (1. - t).powi((n - i) as i32);
        for (x, &y) in row.iter_mut().zip(r) {
            *x = geom::add(*x, geom::scale(y, b));
        }
    }
    row
}

fn transposed<T: Copy>(a: &Net<T>) -> Net<T> {
    (0..a[0].len())
        .map(|j| a.iter().map(|r| r[j]).collect())
        .collect()
}

/// What the coefficients of N say about a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fold {
    /// No fold, and no dip near a side too narrow for the nodes. With unequal
    /// weights the caller must still grade its panels to their ratio.
    Proven,
    /// Subdivide, cut or refuse. There need not be a fold.
    Unproven,
    /// Weights that are not positive and finite, N lost in round-off, as
    /// along a line on a collapsed side, or a panel not inside the cell.
    Unknown,
}

/// The Bernstein coefficients of N on one knot cell, or of its numerator
/// w^3 N on a rational one. Positive weights make that the same direction.
///
/// `Proven` needs two conditions on the coefficients c of the panel.
///
/// 1. Cone. Each c is within 60 degrees of one axis d. N is a positive
///    combination of them, so N . d >= |N| / 2 on the whole panel and N
///    cannot turn back. This excludes every fold inside the panel. A
///    half-space (c . d >= 0) also does that, but lets N swing through 180
///    degrees past a point near zero.
/// 2. Sides. At each side the first row that isn't zero dominates those
///    behind it: sum of C(n,i) R^i |c_i| <= 0.4 c_0 . d, for R = 0.02 up to
///    degree n = 10 and 0.2 / n above. Write N = (1-u)^n P(z) with
///    z = u / (1-u). The sum bounds |P - c_0| for every complex |z| <= R, so
///    |P . P| >= (1 - 0.8 - 0.16) |c_0|^2 > 0. Unequal weights have to pass
///    the same condition, with the same R: then w isn't zero there either.
///    The density |w^3 N| / w^3 is therefore analytic that far around the
///    side, and has no dip there narrower than R. With equal weights a flat
///    cell needs no such condition: with N along d, the density is the
///    polynomial N . d.
///
/// The first condition is a proof about folds, the second about the ends
/// only. Neither proves that some quadrature rule resolves the panel, nor
/// that nodes see a dip in the middle, of N or of w; there the cone only
/// gives |c'| <= 2n |c| / min(u, 1-u) for c = w^3 N. That the rules here do
/// is a stated limit, not a proof: a proven panel is charged nothing. Orders
/// n + 1 and n + 2 (at least 10; the second on halves), with the moments, ran
/// on random coefficients of degree up to 49 in one parameter and 21 by 21 in
/// two. Where they agreed to 2e-12, the error was up to 4e-11 with the cone
/// alone, and up to 1.4e-14 with both (about 45,000 cells). With unequal
/// weights, on surfaces of degree up to 8 and 3 by 3, it was up to 5e-15
/// (about 9,000). The worst found by climbing towards it was 9e-14, and on
/// about 60,000 cells of our test files and brep-bench 5.3e-13.
///
/// Zero is a row on a side whose control points are all the same, as at a
/// pole. With equal weights it is also a coefficient within round-off, if
/// that is at most 1e-11 of the largest: ignoring it hides a dip of that
/// height at most. With unequal ones a small coefficient of w^3 N can be a
/// large N. Any other coefficient within round-off makes the panel `Unknown`,
/// and both conditions allow for the round-off of the rest. A nearly
/// collapsed side is far above round-off and stays unproven unless flat.
/// A fold exactly along a side of the panel passes; it does no harm as long
/// as no panel crosses that side.
///
/// N is per unit of the cell's own [0, 1] x [0, 1]. In the parameters of a
/// surface whose knot spans there are a and b wide, Su x Sv is N / (a b).
pub(super) struct Normals {
    whole: Panel,
    round_off: f64,
    /// The round-off of the weights.
    weight_error: f64,
    /// Twice a bound on the area of the whole cell, from [`thin`].
    thin: f64,
    /// The panel of the cell that `whole` covers.
    frame: [f64; 4],
    /// The smallest weight cubed: |Su x Sv| <= |w^3 N| / light.
    light: f64,
}

/// The distance R from a side, in panel widths, in which a dip is excluded.
/// It exceeds that of the first node: 0.013 for the least order 10, and about
/// 1.4 / n^2 for order n + 1. A constant normal needs (1 + R)^n <= 1.4.
fn reach(n: usize) -> f64 {
    0.02_f64.min(0.2 / n.max(1) as f64)
}

/// The smallest part of a panel to look at when charging for a fold. The parts
/// that it runs through add up to about this share of what lies beyond it.
const LEAST: f64 = 1. / 32.;

impl Normals {
    /// `cell` is a single knot cell on the domain [0, 1] x [0, 1], as
    /// `patch::local_cell` makes it, whatever its spans were in the surface.
    pub(super) fn new(cell: &NurbsSurface) -> Self {
        Self::coefficients(cell, [0.; 2]).unwrap_or(Self {
            whole: Panel {
                net: vec![vec![[f64::NAN; 3]]],
                weights: None,
                poles: [false; 4],
            },
            round_off: f64::INFINITY,
            weight_error: 0.,
            thin: f64::INFINITY,
            frame: [0., 0., 1., 1.],
            light: 0.,
        })
    }

    /// `inherited` is the error that the points times weights, and the
    /// weights, already have.
    fn coefficients(cell: &NurbsSurface, inherited: [f64; 2]) -> Option<Self> {
        let weights = || cell.weights.iter().flatten();
        if !weights().all(|&w| w > 0. && w.is_finite()) {
            return None;
        }
        let rational = weights().any(|&w| w != cell.weights[0][0]);
        let bezier = |degree, points: Vec<V3>, weights: Vec<f64>, knots: &[f64]| {
            let c = NurbsCurve::new(degree, points, weights, knots.to_vec())?;
            let b = c.bezier_on(0., 1.);
            Some(
                b.iter()
                    .map(|&[x, y, z, w]| ([x / w, y / w, z / w], w))
                    .collect::<Vec<_>>(),
            )
        };
        let is_bezier = |k: &[f64], p: usize| {
            k[..=p].iter().all(|&x| x == 0.) && k[p + 1..].iter().all(|&x| x == 1.)
        };
        let ready = !rational
            && is_bezier(&cell.knots_u, cell.degree_u)
            && is_bezier(&cell.knots_v, cell.degree_v);
        let (a, w) = if ready {
            let ones = vec![vec![1.; cell.degree_v + 1]; cell.degree_u + 1];
            (cell.control_points.clone(), ones)
        } else {
            let rows = cell
                .control_points
                .iter()
                .zip(&cell.weights)
                .map(|(r, w)| {
                    let w = if rational {
                        w.clone()
                    } else {
                        vec![1.; w.len()]
                    };
                    bezier(cell.degree_v, r.clone(), w, &cell.knots_v)
                })
                .collect::<Option<Vec<_>>>()?;
            let mut a: Net<V3> = vec![vec![[0.; 3]; rows[0].len()]; rows.len()];
            let mut w = vec![vec![1.; rows[0].len()]; rows.len()];
            for j in 0..rows[0].len() {
                let (points, weights) = rows.iter().map(|r| r[j]).unzip();
                let column = bezier(cell.degree_u, points, weights, &cell.knots_u)?;
                for (i, (p, z)) in column.into_iter().enumerate() {
                    (a[i][j], w[i][j]) = (geom::scale(p, z), z);
                }
            }
            (a, w)
        };
        let largest = |n: &Net<V3>| {
            n.iter()
                .flatten()
                .map(|&x| geom::norm(x))
                .fold(0., f64::max)
        };
        let heavy = |n: &Net<f64>| n.iter().flatten().fold(0_f64, |m, x| m.max(x.abs()));
        let dv = |x, y, n| geom::scale(geom::sub(x, y), n);
        let (au, av) = (along_u(&a, dv), along_v(&a, dv));
        let mut net = product(&au, &av, geom::cross);
        // The size of each factor and its error. Every step of the extraction
        // is a blend with a few roundings, and a difference doubles the error.
        let (p, q) = (cell.degree_u as f64, cell.degree_v as f64);
        // The operands of the blends are the cell's own points and weights.
        // The Bezier points can be much smaller where those cancel.
        let step = 4. * (p + q + 2.) * f64::EPSILON;
        let size_w = if rational { heavy(&cell.weights) } else { 1. };
        let size_a = size_w * largest(&cell.control_points);
        // Equal weights are taken as 1.
        let unit = if rational { 1. } else { cell.weights[0][0] };
        let error_a = step * size_a + inherited[0] / unit;
        let error_w = step * size_w + inherited[1];
        let da = (largest(&au), 2. * p * error_a);
        let db = (largest(&av), 2. * q * error_a);
        let term = |x: (f64, f64), y: (f64, f64), z: (f64, f64)| {
            x.1 * y.0 * z.0 + x.0 * y.1 * z.0 + x.0 * y.0 * z.1 + 2. * step * x.0 * y.0 * z.0
        };
        let mut round_off = term(da, db, (1., 0.));
        if rational {
            // S = A/w: w^3 N = w Au x Av - wv Au x A - wu A x Av.
            let dw = |x: f64, y: f64, n: f64| (x - y) * n;
            let (wu, wv) = (along_u(&w, dw), along_v(&w, dw));
            let times = |n, z| geom::scale(n, z);
            net = product(&net, &w, times);
            let x = product(&product(&au, &a, geom::cross), &wv, times);
            let y = product(&product(&a, &av, geom::cross), &wu, times);
            let last = x.iter().flatten().zip(y.iter().flatten());
            for (n, (x, y)) in net.iter_mut().flatten().zip(last) {
                *n = geom::sub(geom::sub(*n, *x), *y);
            }
            let (pt, wt) = ((size_a, error_a), (size_w, error_w));
            round_off = term(da, db, wt)
                + term(da, pt, (heavy(&wv), 2. * q * error_w))
                + term(pt, db, (heavy(&wu), 2. * p * error_w));
        }
        // A side of the cell is the row of control points there if the knots
        // are clamped. If that is one point, N is zero on it.
        let clamped = |k: &[f64], p: usize| {
            let n = k.len() - p - 1;
            [
                k[1..=p].iter().all(|&x| x == 0.),
                k[n..n + p].iter().all(|&x| x == 1.),
            ]
        };
        let point = |r: &[V3]| r.iter().all(|&x| x == r[0]);
        let ends = |net: &Net<V3>| [point(&net[0]), point(&net[net.len() - 1])];
        let at = |c: [bool; 2], e: [bool; 2]| [c[0] && e[0], c[1] && e[1]];
        let [u0, u1] = at(
            clamped(&cell.knots_u, cell.degree_u),
            ends(&cell.control_points),
        );
        let [v0, v1] = at(
            clamped(&cell.knots_v, cell.degree_v),
            ends(&transposed(&cell.control_points)),
        );
        let light = w.iter().flatten().copied().fold(f64::INFINITY, f64::min);
        let vectors = |r: &Vec<f64>| r.iter().map(|&w| [w, 0., 0.]).collect();
        Some(Self {
            whole: Panel {
                net,
                weights: rational.then(|| w.iter().map(vectors).collect()),
                poles: [u0, u1, v0, v1],
            },
            round_off,
            weight_error: error_w,
            light: light.powi(3),
            thin: thin(cell),
            frame: [0., 0., 1., 1.],
        })
    }

    /// The same for one panel of the cell alone, still addressed in units of
    /// the cell. None if the weights or coefficients aren't finite.
    pub(super) fn on_panel(cell: &NurbsSurface, panel: [f64; 4]) -> Option<Self> {
        let [u, v, width, height] = panel;
        let normals = if panel == [0., 0., 1., 1.] {
            Self::new(cell)
        } else {
            let along = |net: Net<(V3, f64)>, p, knots: &[f64], start, size| {
                net.into_iter()
                    .map(|r| {
                        let (points, weights) = r.into_iter().unzip();
                        let c = NurbsCurve::new(p, points, weights, knots.to_vec())?;
                        let b = c.bezier_on(start, start + size);
                        Some(
                            b.iter()
                                .map(|&[x, y, z, w]| ([x / w, y / w, z / w], w))
                                .collect(),
                        )
                    })
                    .collect::<Option<Net<_>>>()
            };
            let net = cell
                .control_points
                .iter()
                .zip(&cell.weights)
                .map(|(r, w)| r.iter().copied().zip(w.iter().copied()).collect())
                .collect();
            let net = along(net, cell.degree_v, &cell.knots_v, v, height)?;
            let net = along(transposed(&net), cell.degree_u, &cell.knots_u, u, width)?;
            let origin = net[0][0].0;
            let (points, weights) = transposed(&net)
                .into_iter()
                .map(|r| {
                    r.into_iter()
                        .map(|(p, w)| (geom::sub(p, origin), w))
                        .unzip()
                })
                .unzip();
            let knots = |p| [vec![0.; p + 1], vec![1.; p + 1]].concat();
            let (p, q) = (cell.degree_u, cell.degree_v);
            // Cutting the panel blends points times weights with factors that
            // are positive and add up to 1, so each step rounds by a few ulps
            // of the same blend of their sizes. That is at most the farthest
            // point times the panel's own weight there, however heavy the
            // rest of the cell is. Shifting the origin costs as much again.
            let step = 8. * (p + q + 2) as f64 * f64::EPSILON;
            let size = |x: &mut dyn Iterator<Item = f64>| x.fold(0., f64::max);
            let far = size(&mut cell.control_points.iter().flatten().map(|&x| geom::norm(x)));
            let sub = NurbsSurface::new(p, q, points, weights, knots(p), knots(q))?;
            let heavy = size(&mut sub.weights.iter().flatten().copied());
            Self::coefficients(&sub, [step * heavy * far, step * heavy])?
        };
        normals.round_off.is_finite().then_some(Self {
            frame: panel,
            thin: thin(cell),
            ..normals
        })
    }

    /// Check the panel `[u, v, width, height]`, in units of the cell. With
    /// one size zero this is the line along the other: the cone is that of
    /// its own coefficients, and only its two ends count as sides.
    /// With unequal weights, `Proven` holds only for quadrature on panels
    /// graded to their ratio, as by `patch::graded`.
    // Like `bound`, for the boundary route.
    #[allow(dead_code)]
    pub(super) fn check(&self, panel: [f64; 4]) -> Fold {
        self.on(panel).map_or(Fold::Unknown, |p| self.judge(&p))
    }

    // For the boundary route (#815), which doesn't call it yet.
    #[allow(dead_code)]
    /// An upper bound on |Su x Sv| over a panel or line, per unit of the
    /// cell's own [0, 1] x [0, 1]; divide by both knot spans' widths for the
    /// surface's parameters. Infinite where `check` says `Unknown`. Unequal
    /// weights make it loose, by up to the cube of their ratio.
    pub(super) fn bound(&self, panel: [f64; 4]) -> f64 {
        let Some(p) = self.on(panel).filter(|p| self.judge(p) != Fold::Unknown) else {
            return f64::INFINITY;
        };
        let size = p.net.iter().flatten().map(|&n| geom::norm(n));
        let bound = (size.fold(0., f64::max) + self.round_off) / self.light;
        if bound.is_finite() {
            bound
        } else {
            f64::INFINITY
        }
    }

    fn on(&self, panel: [f64; 4]) -> Option<Cow<'_, Panel>> {
        if panel == self.frame {
            return Some(Cow::Borrowed(&self.whole));
        }
        let [u, v, width, height] = panel;
        let [u0, v0, w, h] = self.frame;
        let [u, v, width, height] = [(u - u0) / w, (v - v0) / h, width / w, height / h];
        // The ends may be a rounding past 1.
        let inside = |start: f64, size: f64| {
            start >= 0. && size >= 0. && start + size <= 1. + 4. * f64::EPSILON
        };
        if !(inside(u, width) && inside(v, height) && width.max(height) > 0.) {
            return None;
        }
        let part = |net: Net<V3>, start: f64, size: f64| {
            if size == 0. {
                return vec![row_at(&net, start)];
            }
            let end = start + size;
            let net = if end < 1. { split(&net, end).0 } else { net };
            if start > 0. {
                split(&net, start / end).1
            } else {
                net
            }
        };
        let cut = |net: Net<V3>| {
            let net = part(net, u, width);
            if v == 0. && height == 1. {
                return net;
            }
            transposed(&part(transposed(&net), v, height))
        };
        let [u0, u1, v0, v1] = self.whole.poles;
        Some(Cow::Owned(Panel {
            net: cut(self.whole.net.clone()),
            weights: self.whole.weights.clone().map(cut),
            poles: [
                u0 && u == 0.,
                u1 && u + width >= 1.,
                v0 && v == 0.,
                v1 && v + height >= 1.,
            ],
        }))
    }

    /// Whether each part of the panel is free, down to eighths of it.
    pub(super) fn clear(&self, panel: [f64; 4]) -> bool {
        self.on(panel).is_some_and(|p| {
            self.unfree(&p, [0., 0., 1.], direction(&p.net), 0.125, &mut |_, _| {
                false
            })
        })
    }

    /// Call `found` with the parts of the panel that aren't free, no smaller
    /// than `least` unless the panel is, until it returns false. A part is
    /// free only if its coefficients prove that it has no fold, and all of
    /// them face the one direction taken for the panel.
    fn unfree(
        &self,
        p: &Panel,
        [u, v, size]: [f64; 3],
        axis: V3,
        least: f64,
        found: &mut dyn FnMut(&Panel, [f64; 3]) -> bool,
    ) -> bool {
        let along = |&n: &V3| geom::dot(n, axis);
        // Without a direction no part faces it, and each is charged.
        let faces = |back: f64| {
            let round_off = self.round_off;
            axis != [0.; 3]
                && p.net
                    .iter()
                    .flatten()
                    .all(|n| back * along(n) >= -round_off)
        };
        if faces(1.) && self.judge(p) == Fold::Proven {
            return true;
        }
        // Splitting cannot free a part that faces the other way as a whole.
        if size <= least || least < 0.125 && faces(-1.) {
            return found(p, [u, v, size]);
        }
        let h = 0.5 * size;
        let corners = [[u, v], [u, v + h], [u + h, v], [u + h, v + h]];
        let quarters = p.quarters();
        let mut parts = quarters.iter().zip(corners);
        parts.all(|(q, [u, v])| self.unfree(q, [u, v, h], axis, least, found))
    }

    /// A bound on the error that the rule with these nodes on each quarter
    /// can make in the parts of a panel that aren't free, and what round-off
    /// in the coefficients adds. Neither rests on what the rules differ by,
    /// or on where the nodes are.
    ///
    /// Let d be the panel's direction and |N| = N . d + g. The rule is exact
    /// for the polynomial N . d, so all of its error is that for g >= 0. With
    /// N = sum of c_i B_i, B_i >= 0 of mean 1 / count, the integral of g is
    /// at most the mean of |c_i| - c_i . d. That is twice the area of a flat
    /// part facing away, zero for a flat part facing d, and at most
    /// (1 / cos t - 1) of a part that turns by t. The rule's own value of g
    /// is added from the nodes in these parts. Unequal weights divide both by
    /// w^3, and there N . d / w^3 is smooth, not a polynomial.
    ///
    /// The free parts of a curved panel have some g too, which isn't charged.
    /// By estimate that can be about as much again as the charge, so
    /// `FOLD_BUDGET` keeps twice the charge within 1e-9 of the area.
    ///
    /// Signed integrals, as for a volume, have no g and no such error.
    ///
    /// Splitting the panel cannot reduce the sum of the round-off. In a cell
    /// far thinner than it is long it can exceed all that there is to miss,
    /// twice the area; then that is charged instead.
    pub(super) fn blind(&self, panel: [f64; 4], nodes: &[(f64, f64)]) -> [f64; 2] {
        let Some(p) = self.on(panel) else {
            return [f64::INFINITY; 2];
        };
        let d = direction(&p.net);
        let over = |n: V3| geom::norm(n) - geom::dot(n, d);
        let line: Vec<_> = nodes
            .iter()
            .flat_map(|&(x, w)| [(0.25 * (x + 1.), 0.25 * w), (0.25 * (x + 3.), 0.25 * w)])
            .collect();
        let (mut part, mut rule, mut rough) = (0., 0., 0.);
        self.unfree(&p, [0., 0., 1.], d, LEAST, &mut |q, [u, v, size]| {
            let all = || q.net.iter().flatten().copied();
            let count = all().count() as f64;
            let weights = q.weights.iter().flatten().flatten().map(|w| w[0]);
            let light = weights.fold(f64::INFINITY, f64::min);
            let light = if light.is_finite() { light.powi(3) } else { 1. };
            let share = size * size / light;
            part += share * all().map(over).sum::<f64>() / count;
            rough += share * 2. * self.round_off;
            let inside = |x: f64, from: f64| (from..=from + size).contains(&x);
            for &(x, a) in line.iter().filter(|n| inside(n.0, u)) {
                let cross = |net: &Net<V3>| transposed(&vec![row_at(net, (x - u) / size)]);
                let (row, w) = (cross(&q.net), q.weights.as_ref().map(cross));
                for &(y, b) in line.iter().filter(|n| inside(n.0, v)) {
                    let t = (y - v) / size;
                    let w = w.as_ref().map_or(1., |w| row_at(w, t)[0][0]);
                    rule += a * b * over(row_at(&row, t)[0]) / w.powi(3);
                }
            }
            true
        });
        let area = panel[2] * panel[3] / (self.frame[2] * self.frame[3]);
        let thin = self.thin * panel[2] * panel[3];
        let (fold, rough) = (area * (part + rule), area * rough);
        if rough > 0. && thin < fold + rough {
            [0., thin]
        } else {
            [fold, rough]
        }
    }

    fn judge(&self, p: &Panel) -> Fold {
        let all = || p.net.iter().flatten();
        let largest = all().map(|&n| geom::norm(n)).fold(0., f64::max);
        let mean = all().fold([0.; 3], |s, &n| geom::add(s, n));
        if !(mean.iter().all(|x| x.is_finite()) && self.round_off.is_finite()) {
            return Fold::Unknown;
        }
        let axis = geom::unit(mean).unwrap_or([0.; 3]);
        let negligible = p.weights.is_none() && self.round_off <= 1e-11 * largest;
        let (last_u, last_v) = (p.net.len() - 1, p.net[0].len() - 1);
        let [u0, u1, v0, v1] = p.poles;
        // The most that round-off allows for the length of a coefficient,
        // and the least for its part along the axis.
        let columns = last_v + 1;
        let mut size = vec![0.; (last_u + 1) * columns];
        let mut along = size.clone();
        let mut flat = p.weights.is_none();
        for (i, row) in p.net.iter().enumerate() {
            for (j, &n) in row.iter().enumerate() {
                let pole = u0 && i == 0 || u1 && i == last_u || v0 && j == 0 || v1 && j == last_v;
                let lost = geom::norm(n) <= self.round_off;
                if pole || lost && negligible {
                    continue;
                }
                if lost {
                    return Fold::Unknown;
                }
                let at = i * columns + j;
                size[at] = geom::norm(n) + self.round_off;
                along[at] = geom::dot(n, axis) - self.round_off;
                // Across the axis by less than 1e-6: the density is N . d to
                // 1e-12.
                let across = geom::norm(geom::sub(n, geom::scale(axis, geom::dot(n, axis))));
                flat &= across + self.round_off <= 1e-6 * along[at];
            }
        }
        let pairs = || along.iter().zip(&size);
        if pairs().all(|(_, &s)| s == 0.) {
            return Fold::Unknown;
        }
        if !pairs().all(|(&a, &s)| a >= 0.5 * s) {
            return Fold::Unproven;
        }
        let radius = [reach(last_u), reach(last_v)];
        let shape = [last_u, last_v];
        let at = |i, j| i * columns + j;
        let sides = flat || dominated(shape, |i, j| (size[at(i, j)], along[at(i, j)]), radius);
        let weights = p.weights.as_ref().is_none_or(|w| {
            let error = self.weight_error;
            let shape = [w.len() - 1, w[0].len() - 1];
            dominated(
                shape,
                |i, j| (w[i][j][0] + error, w[i][j][0] - error),
                radius,
            )
        });
        if sides && weights {
            Fold::Proven
        } else {
            Fold::Unproven
        }
    }
}

/// The mean direction of the coefficients, or zero.
fn direction(net: &Net<V3>) -> V3 {
    let sum = net.iter().flatten().fold([0.; 3], |s, &n| geom::add(s, n));
    geom::unit(sum).unwrap_or([0.; 3])
}

/// Twice a bound on the area of a cell, without the products whose round-off
/// swamps a thin one. Infinite unless the weights are a product of one factor
/// in u and one in v. Then S is the sum of R_i(u) R_j(v) P_ij, with rational
/// basis functions R that add up to 1. Hence S_v is the sum of
/// R_i R_j' (P_ij - P_i0), at most the largest such difference times the sum
/// of |R_j'|. With W the sum of w_j B_j, r the ratio of the weights and q the
/// degree, that sum is at most the sum of w_j |B_j'| / W plus |W'| / W, or
/// 2qr + qr, as the span is 1 wide. The same holds in u. The differences are
/// of points already rounded once.
fn thin(cell: &NurbsSurface) -> f64 {
    let (net, w) = (&cell.control_points, &cell.weights);
    let separable = w.iter().all(|r| {
        r.iter().zip(&w[0]).all(|(&a, &b)| {
            let product = a * w[0][0];
            product.is_normal() && product == b * r[0]
        })
    });
    if !separable {
        return f64::INFINITY;
    }
    let ratio = |w: &mut dyn Iterator<Item = f64>| {
        let (lo, hi) = w.fold((f64::INFINITY, 0_f64), |(a, b), w| (a.min(w), b.max(w)));
        hi / lo
    };
    let step = |p: V3, q: V3| {
        geom::dist(p, q) * (1. + 4. * f64::EPSILON)
            + 2. * f64::EPSILON * (geom::norm(p) + geom::norm(q))
    };
    let (mut du, mut dv) = (0_f64, 0_f64);
    for row in net {
        for (j, &p) in row.iter().enumerate() {
            du = du.max(step(p, net[0][j]));
            dv = dv.max(step(p, row[0]));
        }
    }
    let su = 3. * cell.degree_u as f64 * ratio(&mut w.iter().map(|r| r[0])) * du;
    let sv = 3. * cell.degree_v as f64 * ratio(&mut w[0].iter().copied()) * dv;
    2. * su * sv
}

/// The part of a cell on one panel.
#[derive(Clone)]
struct Panel {
    net: Net<V3>,
    /// In the first coordinate.
    weights: Option<Net<V3>>,
    poles: [bool; 4],
}

impl Panel {
    fn quarters(&self) -> [Panel; 4] {
        let halves = |net: &Net<V3>, across: bool| {
            if across {
                let (low, high) = split(&transposed(net), 0.5);
                (transposed(&low), transposed(&high))
            } else {
                split(net, 0.5)
            }
        };
        let cut = |p: &Panel, across: bool| {
            let (a, b) = halves(&p.net, across);
            let (c, d) = p.weights.as_ref().map(|w| halves(w, across)).unzip();
            let side = 2 * usize::from(across);
            let (mut low, mut high) = (p.poles, p.poles);
            low[side + 1] = false;
            high[side] = false;
            let panel = |net, weights, poles| Panel {
                net,
                weights,
                poles,
            };
            (panel(a, c, low), panel(b, d, high))
        };
        let (left, right) = cut(self, false);
        let ((a, b), (c, d)) = (cut(&left, true), cut(&right, true));
        [a, b, c, d]
    }
}

/// Whether the first row that isn't zero at each of the four sides dominates
/// those behind it as far as the radius, which is that in u and in v. `at`
/// gives a coefficient's size and its part along the axis.
fn dominated(
    [last_u, last_v]: [usize; 2],
    at: impl Fn(usize, usize) -> (f64, f64),
    radius: [f64; 2],
) -> bool {
    let side =
        |last: usize, across: usize, radius: f64, at: &dyn Fn(usize, usize) -> (f64, f64)| {
            let c = binomials(last);
            let first = (0..=last).find(|&i| (0..=across).any(|j| at(i, j).0 > 0.));
            first.is_some_and(|f| {
                (0..=across).all(|j| {
                    let behind: f64 = (f + 1..=last)
                        .map(|i| c[i] / c[f] * radius.powi((i - f) as i32) * at(i, j).0)
                        .sum();
                    behind <= 0.4 * at(f, j).1
                })
            })
        };
    side(last_u, last_v, radius[0], &|i, j| at(i, j))
        && side(last_u, last_v, radius[0], &|i, j| at(last_u - i, j))
        && side(last_v, last_u, radius[1], &|i, j| at(j, i))
        && side(last_v, last_u, radius[1], &|i, j| at(j, last_v - i))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: [f64; 4] = [0., 0., 1., 1.];

    /// A Bezier cell from its rows of (point, weight).
    fn cell(rows: &[Vec<(V3, f64)>]) -> NurbsSurface {
        let (p, q) = (rows.len() - 1, rows[0].len() - 1);
        let knots = |n: usize| [vec![0.; n + 1], vec![1.; n + 1]].concat();
        let part = |r: &Vec<(V3, f64)>| r.iter().copied().unzip::<V3, f64, Vec<_>, Vec<_>>();
        let (net, weights) = rows.iter().map(part).unzip();
        NurbsSurface::new(p, q, net, weights, knots(p), knots(q)).unwrap()
    }

    fn plain(rows: Vec<Vec<V3>>) -> NurbsSurface {
        let rows: Vec<_> = rows
            .into_iter()
            .map(|r| r.into_iter().map(|p| (p, 1.)).collect())
            .collect();
        cell(&rows)
    }

    /// Both directions, each traversed both ways.
    fn turned(rows: &[Vec<V3>]) -> Vec<NurbsSurface> {
        let back = |r: &[Vec<V3>]| r.iter().rev().cloned().collect::<Vec<_>>();
        let across: Vec<Vec<V3>> = transposed(&rows.to_vec());
        [rows.to_vec(), back(rows), back(&across), across]
            .into_iter()
            .map(plain)
            .collect()
    }

    /// x' is the polynomial with these Bernstein coefficients at y = 0 and 1.
    fn strip(slopes: [&[f64]; 2]) -> Vec<Vec<V3>> {
        let n = slopes[0].len();
        let at = |i: usize, y: usize| slopes[y][..i].iter().sum::<f64>() / n as f64;
        (0..=n)
            .map(|i| (0..2).map(|y| [at(i, y), y as f64, 0.]).collect())
            .collect()
    }

    /// A cell at the start of the bull-nose of brep-bench 53325bee
    /// (next.BREP, bull-nose-carried-along-a-spline). Its normal swings round about 2e-6 of
    /// the domain from the side without passing through zero.
    const BULL_NOSE: [[V3; 6]; 6] = [
        [
            [5.849065286754453, -0.3472712005401, -0.585307017368816],
            [6.584801561401881, 0.076699793227903, -0.582872759751941],
            [7.325336700091039, 0.544511509315114, -0.580676851373552],
            [8.085727883989291, 1.065103921449778, -0.578679002820586],
            [8.88037453438696, 1.649852862034158, -0.576849317689676],
            [9.723168741695627, 2.312094182661406, -0.575166565032292],
        ],
        [
            [5.849065311047114, -0.347271407873208, -0.585306631959923],
            [6.584801598665201, 0.076699584433531, -0.58287236287784],
            [7.325336749423386, 0.544511299746233, -0.580676443715138],
            [8.085727944627468, 1.065103711659373, -0.578678584968539],
            [8.88037460564761, 1.649852652472837, -0.576848890165864],
            [9.723168822915179, 2.312093973686567, -0.575166128315119],
        ],
        [
            [5.851712158723421, -0.345780850802651, -0.589133897184575],
            [6.587374866143034, 0.078293237341954, -0.586717892498622],
            [7.327839883292225, 0.546195193046467, -0.584538811179591],
            [8.088164008208436, 1.066867629516551, -0.582556578882642],
            [8.882746532635577, 1.651687990808071, -0.580741461140069],
            [9.725479787584108, 2.31399294125033, -0.579072338042945],
        ],
        [
            [5.85943247005184, -0.341437149172181, -0.600289306078826],
            [6.594880802767378, 0.082937610516914, -0.597926350076364],
            [7.335141481160305, 0.551102755239172, -0.595796169860268],
            [8.095270187956713, 1.072008594584953, -0.593859316883301],
            [8.889665838304328, 1.657037271682919, -0.592086527857976],
            [9.732221465295922, 2.319527819921034, -0.590457006025783],
        ],
        [
            [5.875080578510151, -0.332142510905108, -0.623208600778366],
            [6.610070655941318, 0.092843777132487, -0.620955591372133],
            [7.349895432149433, 0.561543385325342, -0.618926778405711],
            [8.109607973981598, 1.082922463590784, -0.617084006956939],
            [8.903606227935743, 1.66837285484811, -0.615398987790386],
            [9.7457845842885, 2.331238545390561, -0.613851591884928],
        ],
        [
            [5.902067547315853, -0.313702989323052, -0.664068719403546],
            [6.636151955748985, 0.112348336773203, -0.662010242677918],
            [7.375119432422662, 0.581974820541739, -0.660160725748596],
            [8.13401678843359, 1.10417109117051, -0.658484315075908],
            [8.927239292728489, 1.690346565014008, -0.65695445393932],
            [9.768683353719632, 2.353854498163566, -0.655552201935616],
        ],
    ];

    fn bull_nose() -> NurbsSurface {
        let knots_v = vec![
            0.09,
            0.111111111111111,
            0.133333333333333,
            0.155555555555556,
            0.177777777777778,
            0.2,
            0.222222222222222,
            0.246666666666667,
            0.273333333333333,
            0.302222222222222,
            0.333333333333333,
            0.366666666666667,
        ];
        let knots_u = vec![
            0., 0., 0., 0., 0., 0., 0.046875, 0.0625, 0.078125, 0.09375, 0.1125, 0.13125,
        ];
        let net = BULL_NOSE.iter().map(|r| r.to_vec()).collect();
        let weights = vec![vec![1.; 6]; 6];
        let s = NurbsSurface::new(5, 5, net, weights, knots_u, knots_v).unwrap();
        patch::local_cell(&s, 0, 0).unwrap().1
    }

    #[test]
    fn a_turning_normal_is_never_proven() {
        for a in [0.25]
            .into_iter()
            .chain([10, 11, 12, 19].map(|k| 0.5_f64.powi(k)))
        {
            // x = u^2/2 - a (1 + v) u, and x = u + v, y = u^2 from u = -a.
            let first = strip([&[-a, 1. - a], &[-2. * a, 1. - 2. * a]]);
            let blossom = |s: f64, t: f64, v: f64| [(s + t) / 2. + v, s * t, 0.];
            let second: Vec<Vec<V3>> = [(-a, -a), (-a, 1.), (1., 1.)]
                .map(|(s, t)| vec![blossom(s, t, 0.), blossom(s, t, 1.)])
                .to_vec();
            for (k, sheet) in [first, second].iter().enumerate() {
                for s in turned(sheet) {
                    assert_eq!(
                        Normals::new(&s).check(WHOLE),
                        Fold::Unproven,
                        "sheet {k}, a={a}"
                    );
                }
            }
            // Lines across the fold at u = a on v = 0; past it; and along it.
            let n = Normals::new(&plain(strip([&[-a, 1. - a], &[-2. * a, 1. - 2. * a]])));
            assert_eq!(n.check([0., 0., 1., 0.]), Fold::Unproven);
            assert_eq!(n.check([2. * a, 0., 1. - 2. * a, 0.]), Fold::Proven);
            assert_eq!(n.check([0.75, 0., 0., 1.]), Fold::Proven);
        }
        // Two folds: (u - r)(u - s) has coefficients rs, rs - (r+s)/2, (1-r)(1-s).
        for (r, s) in [(0.3, 0.6), (0.5, 0.5001), (1. / 512., 1. / 256.)] {
            let x: [f64; 3] = [r * s, r * s - (r + s) / 2., (1. - r) * (1. - s)];
            for c in turned(&strip([&x, &x])) {
                assert_eq!(Normals::new(&c).check(WHOLE), Fold::Unproven, "{r} {s}");
            }
        }
        let n = Normals::new(&bull_nose());
        assert_eq!(n.check(WHOLE), Fold::Unproven);
        assert_eq!(n.check([0., 0.5, 1., 0.]), Fold::Unproven);
        assert_eq!(n.check([0.125, 0., 0.875, 1.]), Fold::Proven);
        // Inside the cone, with a turn of 110 degrees within 1e-6 of the side.
        let t = 55_f64.to_radians().tan();
        let near = |e: f64| {
            let n = [
                [0.; 3],
                [e, 0., t * e],
                [1. + 2. * e, 0., t * (2. * e - 1.)],
            ];
            plain(n.map(|p| vec![p, geom::add(p, [0., 1., 0.])]).to_vec())
        };
        assert_eq!(Normals::new(&near(1e-6)).check(WHOLE), Fold::Unproven);
    }

    /// An octant of the unit sphere; `top` is the radius left at its pole.
    fn octant(top: f64) -> NurbsSurface {
        let h = 0.5_f64.sqrt();
        let arc = [([1., 0.], 1.), ([1., 1.], h), ([0., 1.], 1.)];
        let rows = arc.map(|([c, z], w)| {
            let r = if c == 0. { top } else { c };
            arc.map(|([x, y], v)| ([r * x, r * y, z], w * v)).to_vec()
        });
        cell(&rows)
    }

    #[test]
    fn ordinary_cells_and_poles_are_proven() {
        let sheet = |f: fn(f64, f64) -> f64| {
            let at = |i: usize| i as f64 / 2.;
            plain(
                (0..3)
                    .map(|i| (0..3).map(|j| [at(i), at(j), f(at(i), at(j))]).collect())
                    .collect(),
            )
        };
        // Quarter turns, saddles, a twisted bilinear, and a pole whose row of
        // normals is zero, so that the next row has to dominate.
        for (k, s) in [
            sheet(|u, v| u * v),
            sheet(|u, v| (u - 0.5).powi(2) + (v - 0.5).powi(2)),
            sheet(|u, v| (u - 0.5).powi(2) - (v - 0.5).powi(2)),
            plain(vec![
                vec![[0., 0., 0.], [0., 1., 0.]],
                vec![[1., 0., 0.], [1., 1., 1.]],
            ]),
            octant(0.),
            // Flat, and 1e-7 wide at one end.
            plain(vec![
                vec![[0., 0., 0.], [0., 1e-7, 0.]],
                vec![[1., 0., 0.], [1., 1., 0.]],
            ]),
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(Normals::new(s).check(WHOLE), Fold::Proven, "{k}");
        }
        // A curved strip of the highest degree, with normals of degree 49.
        let bent = |i: usize| {
            let t = i as f64 / 25.;
            vec![[t, 0., 0.3 * t * t], [t, 1., 0.3 * t * t]]
        };
        assert_eq!(
            Normals::new(&plain((0..26).map(bent).collect())).check(WHOLE),
            Fold::Proven
        );
        assert_eq!(Normals::new(&octant(1e-7)).check(WHOLE), Fold::Unproven);
        assert_eq!(
            Normals::new(&octant(0.)).check([1., 0., 0., 1.]),
            Fold::Unknown
        );
        assert_eq!(
            Normals::new(&octant(0.)).check([0.5, 0.5, 0., 0.]),
            Fold::Unknown
        );
        for outside in [
            [1.5, 0., 0., 1.],
            [0.8, 0., 0., f64::NAN],
            [-0.1, 0., 0.5, 1.],
            [0.5, 0., 0.6, 1.],
        ] {
            assert_eq!(Normals::new(&octant(0.)).check(outside), Fold::Unknown);
            assert_eq!(Normals::new(&octant(0.)).bound(outside), f64::INFINITY);
        }
        let mut bad = octant(0.);
        bad.weights[1][1] = -0.5;
        let bad = Normals::new(&bad);
        assert_eq!(bad.check(WHOLE), Fold::Unknown);
        assert_eq!(bad.bound(WHOLE), f64::INFINITY);
    }

    /// A strip y = v over the points (x, w) of a rational curve in x.
    fn weighted(x: &[(f64, f64)]) -> NurbsSurface {
        let row = |&(x, w): &(f64, f64)| [0., 1.].map(|y| ([x, y, 0.], w)).to_vec();
        cell(&x.iter().map(row).collect::<Vec<_>>())
    }

    #[test]
    fn weights_can_hide_a_fold_or_a_dip() {
        // It runs to x = 1 and back to 0.5, all in the first bit of u.
        for e in [1e-6, 1e-13, 3e-15] {
            let n = Normals::new(&weighted(&[(0., e), (1., 1.), (0.5, 1.)]));
            assert_ne!(n.check(WHOLE), Fold::Proven, "{e}");
        }
        // The unit square, crossed almost at once. Graded panels are proven.
        let n = Normals::new(&weighted(&[(0., 0.001), (1., 1.)]));
        assert_eq!(n.check(WHOLE), Fold::Unproven);
        assert_eq!(n.check([0., 0., 1. / 1024., 1.]), Fold::Proven);
        for k in 1..=10 {
            let d = 0.5_f64.powi(k);
            assert_eq!(n.check([d, 0., d, 1.]), Fold::Proven, "{d}");
        }
        // So are those at the light end of a ratio of 2^40, where round-off at
        // the scale of the whole cell would swamp them, each with coefficients
        // of its own. Towards the heavy end the strip hardly moves.
        let steep = weighted(&[(0., 0.5_f64.powi(40)), (1., 1.)]);
        for k in 20..=41 {
            let d = 0.5_f64.powi(k);
            let start = if k == 41 { 0. } else { d };
            let size = if k == 41 { 2. * d } else { d };
            let panel = [start, 0., size, 1.];
            let n = Normals::on_panel(&steep, panel).unwrap();
            assert_eq!(n.check(panel), Fold::Proven, "{k}");
        }
        let h = 0.5_f64.sqrt();
        let arc = [([1., 0.], 1.), ([1., 1.], h), ([0., 1.], 1.)];
        let quarter = arc.map(|([x, z], w)| [0., 1.].map(|y| ([x, y, z], w)).to_vec());
        assert_eq!(Normals::new(&cell(&quarter)).check(WHOLE), Fold::Proven);
    }

    /// Control points of 1e8 cancel to a curve of length 2 on the span between
    /// them, so its coefficients are only good to about 1e-8.
    #[test]
    fn round_off_is_that_of_the_control_points() {
        let k = [-1e8, -1e8, 0., 1., 1e8, 1e8];
        // The blossom of x = u^2 + u.
        let x = |i: usize| k[i + 1] * k[i + 2] + (k[i + 1] + k[i + 2]) / 2.;
        let net = (0..3).map(|i| [0., 1.].map(|y| [x(i), y, 0.]).to_vec());
        let s = NurbsSurface::new(
            2,
            1,
            net.collect(),
            vec![vec![1.; 2]; 3],
            k.to_vec(),
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let n = Normals::new(&s);
        // |Su x Sv| = 2 u + 1.
        assert!(n.bound(WHOLE) >= 3. && n.bound(WHOLE) < 3. + 1e-4);
        assert!(n.round_off >= f64::EPSILON * 1.5e8, "{}", n.round_off);
    }

    /// Spans of 4 by 8, so that a missing factor is wrong by 32. With unequal
    /// weights the smallest one cubed makes the bound loose.
    #[test]
    fn the_bound_is_per_unit_of_the_cell() {
        let bowl = |i: usize, j: usize| {
            let (u, v) = (i as f64 / 2., j as f64 / 2.);
            [u, v, 0.5 * (i == 2) as u8 as f64 + 0.25 * u * v]
        };
        let bowl = plain(
            (0..3)
                .map(|i| (0..3).map(|j| bowl(i, j)).collect())
                .collect(),
        );
        for (mut s, slack) in [(bowl, 1.5), (octant(0.25), 9.)] {
            for (k, span) in [(&mut s.knots_u, 4.), (&mut s.knots_v, 8.)] {
                k.iter_mut().for_each(|x| *x *= span);
            }
            let n = Normals::new(&patch::local_cell(&s, 0, 0).unwrap().1);
            for panel in [
                WHOLE,
                [0.25, 0.5, 0.125, 0.25],
                [0.3, 0., 0., 1.],
                [0.25, 0.7, 0.5, 0.],
            ] {
                let [u, v, w, h] = panel;
                let mut most = 0_f64;
                for i in 0..=16 {
                    for j in 0..=16 {
                        let (x, y) = (u + w * i as f64 / 16., v + h * j as f64 / 16.);
                        let (_, su, sv) = s.value_and_partials(4. * x, 8. * y);
                        most = most.max(geom::norm(geom::cross(su, sv)));
                    }
                }
                let bound = n.bound(panel) / 32.;
                assert!(
                    most <= bound && bound <= slack * most,
                    "{most} {bound} {panel:?}"
                );
            }
        }
    }
}
