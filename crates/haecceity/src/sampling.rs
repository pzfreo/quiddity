//! Edges as polylines: the parameter interval an edge covers on its curve, adaptive sampling
//! to a chord tolerance, and the exact extremes of curved edges.

use std::f64::consts::{PI, TAU};

use super::geom::{self, Curve, V3, dot};
use super::nurbs::{Bezier, NurbsCurve};

/// Edge samples stand in for the exact curve wherever a polyline is needed (parameter-space
/// loops, boundary distances); the chord may stray from the curve by at most this much (mm).
pub const CHORD_TOLERANCE: f64 = 2e-4;
/// Initial uniform segments per edge (per quarter turn for conics) before adaptive refinement.
const INITIAL_SEGMENTS: usize = 16;
const MAX_REFINE_DEPTH: usize = 14;

/// The curve parameter interval an edge covers, in its own start → end direction.
pub fn edge_interval(
    curve: &Curve,
    start: V3,
    end: V3,
    same_sense: bool,
    closed: bool,
) -> (f64, f64) {
    let (a, b) = (curve.parameter(start), curve.parameter(end));
    let Some(period) = curve.period() else {
        return (a, b);
    };
    // On a closed curve the edge runs from start to end in its sense, wrapping if it must; a
    // closed edge is the whole curve.
    let mut b = b;
    if same_sense {
        while b <= a + if closed { period * 1e-12 } else { 0.0 } {
            b += period;
        }
    } else {
        while b >= a - if closed { period * 1e-12 } else { 0.0 } {
            b -= period;
        }
    }
    (a, b)
}

pub fn sample_edge(curve: &Curve, start: V3, end: V3, same_sense: bool, closed: bool) -> Vec<V3> {
    sample_proved(curve, start, end, same_sense, closed).0
}

/// [`sample_edge`], and whether every chord follows the curve within the tolerance: splitting
/// stops at [`MAX_REFINE_DEPTH`] all the same.
pub(crate) fn sample_proved(
    curve: &Curve,
    start: V3,
    end: V3,
    same_sense: bool,
    closed: bool,
) -> (Vec<V3>, bool) {
    let (a, b) = edge_interval(curve, start, end, same_sense, closed);
    let n = match curve {
        Curve::Line { .. } => return (vec![start, end], true),
        Curve::Nurbs(_) => INITIAL_SEGMENTS,
        // A whole number of segments (a half or a full turn) is that number however the
        // parameters' round-off falls: a ceiling on round-off would sample a semicircle in 32
        // segments or 33 by where the part lies.
        _ => {
            let segments = (b - a).abs() / (TAU / 4.0) * INITIAL_SEGMENTS as f64;
            let whole = segments.round();
            let segments = if (segments - whole).abs() <= 1e-9 * whole.max(1.0) {
                whole
            } else {
                segments.ceil()
            };
            segments.max(4.0) as usize
        }
    };
    let breaks = match curve {
        Curve::Nurbs(n) => n.breaks(),
        _ => vec![],
    };
    let params: Vec<f64> = (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).collect();
    let mut out = vec![curve.value(a)];
    let mut proved = true;
    for w in params.windows(2) {
        proved &= refine(
            curve,
            &breaks,
            (w[0], out[out.len() - 1]),
            (w[1], curve.value(w[1])),
            0,
            &mut out,
        );
    }
    // Pin the ends to the vertices so loops close exactly.
    out[0] = start;
    if let Some(last) = out.last_mut() {
        *last = end;
    }
    (out, proved)
}

/// Append the samples after *lo* up to and including *hi*, splitting while the chord strays from
/// the curve by more than the tolerance. A conic's chord strays most at its parameter midpoint,
/// so that one point decides. A B-spline's need not: a helix seeded at whole turns has every
/// seed and midpoint on one line, and a cubic S-curve crosses its chord at its midpoint. So a
/// B-spline chord is also split unless `spline_within` proves the whole curve between its ends
/// lies within the tolerance of it.
fn refine(
    curve: &Curve,
    breaks: &[f64],
    lo: (f64, V3),
    hi: (f64, V3),
    depth: usize,
    out: &mut Vec<V3>,
) -> bool {
    let tm = 0.5 * (lo.0 + hi.0);
    let pm = curve.value(tm);
    let chord_mid = geom::scale(geom::add(lo.1, hi.1), 0.5);
    let strays = || match curve {
        Curve::Nurbs(n) => !spline_within(n, breaks, lo, hi),
        _ => false,
    };
    let far = geom::dist(pm, chord_mid) > CHORD_TOLERANCE || strays();
    if depth < MAX_REFINE_DEPTH && far {
        let first = refine(curve, breaks, lo, (tm, pm), depth + 1, out);
        refine(curve, breaks, (tm, pm), hi, depth + 1, out) && first
    } else {
        out.push(hi.1);
        !far
    }
}

/// How many halvings of a Bézier piece `hull_within` tries before it gives up and lets the chord
/// split.
const MAX_HULL_DEPTH: usize = 20;

/// Whether the B-spline between the chord's ends lies within the tolerance of the chord, proved
/// piece by piece: between knots (`breaks`) the curve is a rational Bézier piece inside the hull
/// of its control points.
fn spline_within(n: &NurbsCurve, breaks: &[f64], lo: (f64, V3), hi: (f64, V3)) -> bool {
    let interval = (lo.0.min(hi.0), lo.0.max(hi.0));
    bezier_pieces(n, breaks, interval).all(|piece| hull_within(&piece, lo.1, hi.1, 0))
}

/// The B-spline over the ascending interval as Bézier pieces, cut at its knots (`breaks`,
/// ascending). On a closed curve the interval may run past the domain: the part on each turn is
/// moved into the domain and cut there, at the knots themselves. A knot taken a turn on and back
/// can round to just below itself, and the piece from there would carry the polynomial of the
/// span before on over the next (#875).
fn bezier_pieces<'a>(
    n: &'a NurbsCurve,
    breaks: &'a [f64],
    (lo, hi): (f64, f64),
) -> impl Iterator<Item = Bezier> + 'a {
    let (d0, d1) = n.domain();
    let period = d1 - d0;
    // One turn more at each end, in case the division rounds; a turn the interval misses is empty.
    let turn = |t: f64| ((t - d0) / period).floor() as i64;
    let turns = match n.is_closed() {
        true if lo < hi => turn(lo) - 1..=turn(hi) + 1,
        true => turn(lo)..=turn(lo),
        false => 0..=0,
    };
    turns.flat_map(move |k| {
        let on_turn = |t: f64| (t - k as f64 * period).clamp(d0, d1);
        let (a, b) = (on_turn(lo), on_turn(hi));
        let inner = breaks.partition_point(|&t| t <= a)..breaks.partition_point(|&t| t < b);
        let cuts = std::iter::once(a)
            .chain(breaks.get(inner).unwrap_or(&[]).iter().copied())
            .chain([b]);
        let ends = cuts.clone().skip(1);
        cuts.zip(ends)
            .filter(move |&(a, b)| a < b || lo == hi)
            .map(|(a, b)| n.bezier_on(a, b))
    })
}

/// The curve over `interval` as rational Bézier pieces, at least one, of positive weights unless
/// they underflow.
pub(crate) fn rational_pieces(curve: &Curve, (a, b): (f64, f64)) -> Vec<Bezier> {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let centre = match curve {
        Curve::Line { .. } => {
            let (p, q) = (curve.value(lo), curve.value(hi));
            let middle = geom::scale(geom::add(p, q), 0.5);
            return vec![Bezier::quadratic(
                [p, middle, q].map(|[x, y, z]| [x, y, z, 1.0]),
            )];
        }
        Curve::Circle { frame, .. } | Curve::Ellipse { frame, .. } => frame.origin,
        Curve::Nurbs(n) => {
            let breaks = n.breaks();
            let pieces: Vec<Bezier> = bezier_pieces(n, &breaks, (lo, hi)).collect();
            if pieces.is_empty() {
                // Shorter than the parameter resolves: a point.
                return bezier_pieces(n, &breaks, (lo, lo)).collect();
            }
            return pieces;
        }
    };
    // Arcs of a quarter turn at most. The middle pole is where the end tangents meet, weighted by
    // the cosine of half the turn; an ellipse is a circle under an affine map, which keeps both.
    let n = ((hi - lo) / (0.25 * TAU)).ceil().max(1.0) as usize;
    let at = |i: usize| lo + (hi - lo) * i as f64 / n as f64;
    (0..n)
        .map(|i| {
            let w = (0.5 * (hi - lo) / n as f64).cos();
            let (p, q) = (curve.value(at(i)), curve.value(at(i + 1)));
            let middle: V3 = std::array::from_fn(|k| {
                let c = centre[k];
                c * w + (0.5 * (p[k] - c) + 0.5 * (q[k] - c)) / w
            });
            Bezier::quadratic([
                [p[0], p[1], p[2], 1.0],
                [middle[0], middle[1], middle[2], w],
                [q[0], q[1], q[2], 1.0],
            ])
        })
        .collect()
}

/// Whether a rational Bézier piece (homogeneous control points) lies within the tolerance of the
/// chord `a`–`b`. With positive weights the piece lies in its control points' hull, and the
/// distance from a segment is convex, so control points within the tolerance prove it. A piece
/// end beyond the tolerance disproves it; otherwise the piece is halved, which tightens the hull.
fn hull_within(ctrl: &Bezier, a: V3, b: V3, depth: usize) -> bool {
    let off =
        |h: &[f64; 4]| crate::mesh::segment_distance([h[0] / h[3], h[1] / h[3], h[2] / h[3]], a, b);
    let ends = [&ctrl[0], &ctrl[ctrl.len() - 1]];
    if ends.iter().any(|h| h[3] <= 0.0 || off(h) > CHORD_TOLERANCE) {
        return false;
    }
    if ctrl.iter().all(|h| h[3] > 0.0 && off(h) <= CHORD_TOLERANCE) {
        return true;
    }
    if depth >= MAX_HULL_DEPTH {
        return false;
    }
    let (left, right) = ctrl.halves();
    hull_within(&left, a, b, depth + 1) && hull_within(&right, a, b, depth + 1)
}

/// Exact extremes of a circle arc along each of *dirs* — the samples alone would undercut a
/// bulge.
pub fn arc_extremes(
    curve: &Curve,
    start: V3,
    end: V3,
    same_sense: bool,
    closed: bool,
    dirs: &[V3],
) -> Vec<V3> {
    if !matches!(curve, Curve::Circle { .. }) {
        return vec![];
    }
    extremes_along(
        curve,
        edge_interval(curve, start, end, same_sense, closed),
        dirs,
    )
}

/// The interior points of the curve over `interval` where the coordinate along each of `dirs`
/// is extreme: in closed form for circles and ellipses, by refining the best of a dense scan for
/// B-splines; a line has none (its ends are its extremes).
pub fn extremes_along(curve: &Curve, interval: (f64, f64), dirs: &[V3]) -> Vec<V3> {
    extreme_parameters(curve, interval, dirs)
        .into_iter()
        .map(|t| curve.value(t))
        .collect()
}

/// The curve parameters of `extremes_along`'s points.
pub fn extreme_parameters(curve: &Curve, (a, b): (f64, f64), dirs: &[V3]) -> Vec<f64> {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let mut out = Vec::new();
    for &d in dirs {
        // Along d, a conic is A·cos t + B·sin t + C: stationary at atan2(B, A) and half a turn on.
        let base = match curve {
            Curve::Line { .. } => continue,
            Curve::Circle { frame, .. } => Some(dot(frame.y, d).atan2(dot(frame.x, d))),
            Curve::Ellipse {
                frame,
                major,
                minor,
            } => Some((minor * dot(frame.y, d)).atan2(major * dot(frame.x, d))),
            Curve::Nurbs(_) => None,
        };
        if let Some(base) = base {
            for k in -2..=3 {
                for t in [base + k as f64 * TAU, base + PI + k as f64 * TAU] {
                    if t > lo && t < hi {
                        out.push(t);
                    }
                }
            }
            continue;
        }
        for sign in [1.0, -1.0] {
            let g = |t: f64| sign * dot(curve.value(t), d);
            let n = 256;
            let at = |i: usize| lo + (hi - lo) * i as f64 / n as f64;
            let best = (0..=n)
                .max_by(|&i, &j| g(at(i)).total_cmp(&g(at(j))))
                .unwrap_or(0);
            if best == 0 || best == n {
                continue;
            }
            // Golden-section search for the maximum between the neighbouring scan points.
            let (mut x0, mut x1) = (at(best - 1), at(best + 1));
            let r = 0.5 * (5f64.sqrt() - 1.0);
            for _ in 0..80 {
                let (c, e) = (x1 - r * (x1 - x0), x0 + r * (x1 - x0));
                if g(c) > g(e) {
                    x1 = e;
                } else {
                    x0 = c;
                }
            }
            out.push(0.5 * (x0 + x1));
        }
    }
    out
}

/// A B-spline edge's interior extremes along each of *dirs*, refined from its *samples* (which
/// can undercut a bulge between two of them by up to the chord tolerance): the curve between the
/// neighbours of the extreme sample, searched by golden section. Cheaper than
/// [`extremes_along`]'s dense scan, and as exact where the samples bracket the extreme, which
/// adaptive sampling to the chord tolerance ensures. Other curves have none here (a conic's are
/// [`extremes_along`]'s, in closed form).
pub fn sampled_extremes(curve: &Curve, (a, b): (f64, f64), samples: &[V3], dirs: &[V3]) -> Vec<V3> {
    let Curve::Nurbs(_) = curve else {
        return Vec::new();
    };
    let n = samples.len();
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let mut out = Vec::new();
    for &d in dirs {
        for sign in [1.0, -1.0] {
            let g = |p: V3| sign * dot(p, d);
            let best = (0..n)
                .max_by(|&i, &j| g(samples[i]).total_cmp(&g(samples[j])))
                // No samples: no interior extreme.
                .unwrap_or(0);
            if best == 0 || best + 1 == n {
                continue;
            }
            let (t0, t1) = (
                curve.parameter(samples[best - 1]).clamp(lo, hi),
                curve.parameter(samples[best + 1]).clamp(lo, hi),
            );
            let (mut x0, mut x1) = (t0.min(t1), t0.max(t1));
            let r = 0.5 * (5f64.sqrt() - 1.0);
            for _ in 0..60 {
                let (c, e) = (x1 - r * (x1 - x0), x0 + r * (x1 - x0));
                if g(curve.value(c)) > g(curve.value(e)) {
                    x1 = e;
                } else {
                    x0 = c;
                }
            }
            out.push(curve.value(0.5 * (x0 + x1)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Frame;

    fn unit_circle() -> Curve {
        Curve::Circle {
            frame: Frame {
                origin: [0.0; 3],
                x: [1.0, 0.0, 0.0],
                y: [0.0, 1.0, 0.0],
                z: [0.0, 0.0, 1.0],
            },
            radius: 1.0,
        }
    }

    /// A semicircle's ends carry round-off (where the part lies moves it); either side of
    /// exactly half a turn it is sampled alike, not in 32 segments one way and 33 the other.
    #[test]
    fn a_half_turn_is_sampled_alike_either_side_of_round_off() {
        let start = [1.0, 0.0, 0.0];
        let count =
            |dy: f64| sample_edge(&unit_circle(), start, [-1.0, dy, 0.0], true, false).len();
        assert_eq!(count(1e-14), count(-1e-14));
        assert_eq!(count(-1e-14), count(0.0));
    }

    #[test]
    fn closed_edges_cover_the_whole_curve_in_their_sense() {
        let p = [1.0, 0.0, 0.0];
        let (a, b) = edge_interval(&unit_circle(), p, p, true, true);
        assert!((b - a - TAU).abs() < 1e-12);
        let (a, b) = edge_interval(&unit_circle(), p, p, false, true);
        assert!((a - b - TAU).abs() < 1e-12);
    }

    #[test]
    fn open_arcs_wrap_across_the_parameter_origin() {
        let (start, end) = ([0.0, -1.0, 0.0], [0.0, 1.0, 0.0]);
        let (a, b) = edge_interval(&unit_circle(), start, end, true, false);
        assert!(
            (b - a - std::f64::consts::PI).abs() < 1e-12,
            "through +x, not the long way"
        );
        let samples = sample_edge(&unit_circle(), start, end, true, false);
        assert!(samples.iter().any(|p| p[0] > 0.999));
        // Every chord stays within tolerance of the circle.
        for w in samples.windows(2) {
            let mid = geom::scale(geom::add(w[0], w[1]), 0.5);
            assert!(1.0 - geom::norm(mid) <= CHORD_TOLERANCE * 1.0001);
        }
    }

    /// The largest distance from the curve's points at `params` to the polyline.
    fn off_samples(curve: &Curve, samples: &[V3], params: impl Iterator<Item = f64>) -> f64 {
        params
            .map(|t| {
                let p = curve.value(t);
                samples
                    .windows(2)
                    .map(|w| crate::mesh::segment_distance(p, w[0], w[1]))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn b_spline_edges_cannot_hide_from_their_seeds() {
        // 32 turns of radius 3 rising 1.2 per turn, as rational quadratic quarter arcs: the 16
        // uniform seeds and their midpoints all fall at whole turns, on one line (#594).
        let (r, rise) = (3.0, 1.2 / 4.0);
        let quarters = 128;
        let corner = std::f64::consts::FRAC_1_SQRT_2;
        let mut points = vec![];
        let mut weights = vec![];
        let mut knots = vec![0.0; 3];
        for k in 0..quarters {
            let (a, b) = (k as f64 * PI / 2.0, (k + 1) as f64 * PI / 2.0);
            let z = k as f64 * rise;
            points.push([r * a.cos(), r * a.sin(), z]);
            points.push([
                r * (a.cos() + b.cos()),
                r * (a.sin() + b.sin()),
                z + 0.5 * rise,
            ]);
            weights.extend([1.0, corner]);
            if k > 0 {
                knots.extend([k as f64; 2]);
            }
        }
        points.push([r, 0.0, quarters as f64 * rise]);
        weights.push(1.0);
        knots.extend([quarters as f64; 3]);
        // 16 cubic S-curves joined at the seeds, each crossing its chord at its midpoint, 2.89
        // off it between.
        let mut s_points = vec![[0.0; 3]];
        let mut s_knots = vec![0.0; 4];
        for k in 0..16 {
            let x = 3.0 * k as f64;
            s_points.extend([
                [x + 1.0, 10.0, 0.0],
                [x + 2.0, -10.0, 0.0],
                [x + 3.0, 0.0, 0.0],
            ]);
            s_knots.extend([k as f64 + 1.0; 3]);
        }
        s_knots.push(16.0);
        let s_weights = vec![1.0; s_points.len()];
        for (curve, end) in [
            (NurbsCurve::new(2, points, weights, knots), quarters as f64),
            (NurbsCurve::new(3, s_points, s_weights, s_knots), 16.0),
        ] {
            let curve = Curve::Nurbs(curve.unwrap());
            let samples = sample_edge(&curve, curve.value(0.0), curve.value(end), true, false);
            let off = off_samples(
                &curve,
                &samples,
                (0..=4096).map(|i| end * i as f64 / 4096.0),
            );
            assert!(off <= CHORD_TOLERANCE, "{off} off the samples");
        }
    }
}
