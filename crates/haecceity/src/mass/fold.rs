//! Does the normal of a knot cell turn back on itself?
//!
//! The area density |Su x Sv| is the square root of a polynomial. It has a
//! kink along a fold, where the normal N = Su x Sv passes through zero, and
//! almost a kink where N swings round close to zero. When either lies
//! between the side of a panel and the first quadrature node, two rules can
//! agree on the same wrong area.
use super::*;
use crate::nurbs::{NurbsCurve, NurbsSurface};

type Net<T> = Vec<Vec<T>>;

fn binomials(n: usize) -> Vec<f64> {
    let mut row = vec![1.];
    for k in 0..n {
        row.push(row[k] * (n - k) as f64 / (k + 1) as f64);
    }
    row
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

fn transposed(a: &Net<V3>) -> Net<V3> {
    (0..a[0].len())
        .map(|j| a.iter().map(|r| r[j]).collect())
        .collect()
}

/// What the coefficients of N say about a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fold {
    /// No fold, and no dip too narrow for the nodes.
    Proven,
    /// Subdivide, cut or refuse. There need not be a fold.
    Unproven,
    /// Weights that are not positive and finite, or N lost in round-off, as
    /// along a line on a collapsed side. Never proven.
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
///    |P . P| >= (1 - 0.8 - 0.16) |c_0|^2 > 0. Its square root, the density,
///    is therefore analytic that far around the side, and has no dip there
///    narrower than R. Flat cells need no such condition: with N along d,
///    the density is the polynomial N . d.
///
/// The first condition is a proof about folds, the second about the ends
/// only. Neither proves that some quadrature rule resolves the panel, nor
/// that nodes see a dip in the middle; there the cone only gives
/// |N'| <= 2n |N| / min(u, 1-u). That the rules here do is evidence. Orders
/// n + 1 and n + 2 (at least 10; the second on halves), with the moments,
/// ran on random coefficients of degree up to 49 in one parameter and 21 by
/// 21 in two. Where they agreed to 2e-12, the error was up to 4e-11 with the
/// cone alone, and up to 1.4e-14 with both (about 45,000 cells).
///
/// A coefficient within round-off counts as zero, as on a side collapsed
/// to a pole. Ignoring it hides at most a dip of that height, so this needs
/// a round-off of at most 1e-11 of the largest; otherwise it is `Unknown`.
/// Both conditions allow for the round-off of the other coefficients. A nearly
/// collapsed side is far above round-off and stays unproven unless flat.
/// A fold exactly along a side of the panel passes; it does no harm as long
/// as no panel crosses that side.
///
/// N is per unit of the cell's own [0, 1] x [0, 1]. In the parameters of a
/// surface whose knot spans there are a and b wide, Su x Sv is N / (a b).
pub(super) struct Normals {
    net: Net<V3>,
    round_off: f64,
    /// The smallest weight cubed: |Su x Sv| <= |w^3 N| / light.
    light: f64,
}

/// The distance R from a side, in panel widths, in which a dip is excluded.
/// It exceeds that of the first node: 0.013 for the least order 10, and about
/// 1.4 / n^2 for order n + 1. A constant normal needs (1 + R)^n <= 1.4.
fn reach(n: usize) -> f64 {
    0.02_f64.min(0.2 / n.max(1) as f64)
}

impl Normals {
    /// `cell` is a single knot cell on the domain [0, 1] x [0, 1], as
    /// `patch::local_cell` makes it, whatever its spans were in the surface.
    pub(super) fn new(cell: &NurbsSurface) -> Self {
        Self::coefficients(cell).unwrap_or(Self {
            net: vec![vec![[f64::NAN; 3]]],
            round_off: f64::INFINITY,
            light: 0.,
        })
    }

    fn coefficients(cell: &NurbsSurface) -> Option<Self> {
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
        let step = 4. * (p + q + 2.) * f64::EPSILON;
        let (size_a, size_w) = (largest(&a), heavy(&w));
        let da = (largest(&au), 2. * p * step * size_a);
        let db = (largest(&av), 2. * q * step * size_a);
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
            let (pt, wt) = ((size_a, step * size_a), (size_w, step * size_w));
            round_off = term(da, db, wt)
                + term(da, pt, (heavy(&wv), 2. * q * step * size_w))
                + term(pt, db, (heavy(&wu), 2. * p * step * size_w));
        }
        let light = w.iter().flatten().copied().fold(f64::INFINITY, f64::min);
        Some(Self {
            net,
            round_off,
            light: light.powi(3),
        })
    }

    /// Check the panel `[u, v, width, height]`, in units of the cell. With
    /// one size zero this is the line along the other: the cone is that of
    /// its own coefficients, and only its two ends count as sides.
    pub(super) fn check(&self, panel: [f64; 4]) -> Fold {
        if panel[2] == 0. && panel[3] == 0. {
            return Fold::Unknown;
        }
        self.judge(&self.on(panel))
    }

    /// An upper bound on |Su x Sv| over a panel or line, per unit of the
    /// cell's own [0, 1] x [0, 1]; divide by both knot spans' widths for the
    /// surface's parameters. Infinite where N isn't known. Unequal weights
    /// make it loose, by up to the cube of their ratio.
    pub(super) fn bound(&self, panel: [f64; 4]) -> f64 {
        let net = self.on(panel);
        let size = net.iter().flatten().map(|&n| geom::norm(n));
        let bound = (size.fold(0., f64::max) + self.round_off) / self.light;
        // f64::max drops a NaN.
        let known = net.iter().flatten().flatten().all(|x| x.is_finite());
        if known && bound.is_finite() {
            bound
        } else {
            f64::INFINITY
        }
    }

    fn on(&self, [u, v, width, height]: [f64; 4]) -> Net<V3> {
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
        let net = part(self.net.clone(), u, width);
        if v == 0. && height == 1. {
            return net;
        }
        transposed(&part(transposed(&net), v, height))
    }

    fn judge(&self, net: &Net<V3>) -> Fold {
        let all = || net.iter().flatten();
        let count = all().count() as f64;
        let mean = geom::scale(all().fold([0.; 3], |s, &n| geom::add(s, n)), 1. / count);
        let largest = all().map(|&n| geom::norm(n)).fold(0., f64::max);
        if !(mean.iter().all(|x| x.is_finite()) && self.round_off.is_finite()) {
            return Fold::Unknown;
        }
        // Zero may stand for anything up to the round-off.
        let zero = |n: V3| geom::norm(n) <= self.round_off;
        if self.round_off > 1e-11 * largest && all().any(|&n| zero(n)) {
            return Fold::Unknown;
        }
        let Some(axis) = geom::unit(mean) else {
            return Fold::Unproven;
        };
        // The most and the least that round-off allows.
        let size = |n: V3| {
            if zero(n) {
                0.
            } else {
                geom::norm(n) + self.round_off
            }
        };
        let along = |n: V3| {
            if zero(n) {
                0.
            } else {
                geom::dot(n, axis) - self.round_off
            }
        };
        if !all().all(|&n| along(n) >= 0.5 * size(n)) {
            return Fold::Unproven;
        }
        // Across the axis by less than 1e-6: the density is N . d to 1e-12.
        let flat = all().all(|&n| {
            let across = geom::norm(geom::sub(n, geom::scale(axis, geom::dot(n, axis))));
            zero(n) || across + self.round_off <= 1e-6 * along(n)
        });
        let dominates = |net: &mut dyn Iterator<Item = &Vec<V3>>| {
            let rows: Vec<_> = net.collect();
            let c = binomials(rows.len() - 1);
            let first = rows.iter().position(|r| r.iter().any(|&n| size(n) > 0.));
            first.is_some_and(|f| {
                (0..rows[f].len()).all(|j| {
                    let behind: f64 = (f + 1..rows.len())
                        .map(|i| {
                            c[i] / c[f]
                                * reach(rows.len() - 1).powi((i - f) as i32)
                                * size(rows[i][j])
                        })
                        .sum();
                    behind <= 0.4 * along(rows[f][j])
                })
            })
        };
        let sideways = transposed(net);
        if flat
            || dominates(&mut net.iter())
                && dominates(&mut net.iter().rev())
                && dominates(&mut sideways.iter())
                && dominates(&mut sideways.iter().rev())
        {
            Fold::Proven
        } else {
            Fold::Unproven
        }
    }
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
        let mut bad = octant(0.);
        bad.weights[1][1] = -0.5;
        let bad = Normals::new(&bad);
        assert_eq!(bad.check(WHOLE), Fold::Unknown);
        assert_eq!(bad.bound(WHOLE), f64::INFINITY);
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
