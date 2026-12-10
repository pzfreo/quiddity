//! Edges as polylines: the parameter interval an edge covers on its curve, adaptive sampling
//! to a chord tolerance, and the exact extremes of curved edges.

use std::f64::consts::{PI, TAU};

use super::geom::{self, Curve, V3, dot};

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
    let (a, b) = edge_interval(curve, start, end, same_sense, closed);
    let n = match curve {
        Curve::Line { .. } => return vec![start, end],
        Curve::Nurbs(_) => INITIAL_SEGMENTS,
        _ => ((b - a).abs() / (TAU / 4.0) * INITIAL_SEGMENTS as f64)
            .ceil()
            .max(4.0) as usize,
    };
    let breaks = interior_breaks(curve, (a, b));
    let params: Vec<f64> = (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).collect();
    let mut out = vec![curve.value(a)];
    for w in params.windows(2) {
        refine(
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
    out
}

/// A B-spline's knots strictly inside `interval`, ascending, repeated a period on for a closed
/// curve an edge runs across; empty for other curves.
fn interior_breaks(curve: &Curve, (a, b): (f64, f64)) -> Vec<f64> {
    let Curve::Nurbs(n) = curve else {
        return vec![];
    };
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let (d0, d1) = n.domain();
    let period = d1 - d0;
    let breaks = n.breaks();
    let turns = if n.is_closed() {
        ((lo - d0) / period).floor() as i64..=((hi - d0) / period).ceil() as i64
    } else {
        0..=0
    };
    let mut out: Vec<f64> = turns
        .flat_map(|k| breaks.iter().map(move |t| t + k as f64 * period))
        .filter(|t| *t > lo && *t < hi)
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// Append the samples after *lo* up to and including *hi*, splitting while the chord's midpoint
/// strays from the curve by more than the tolerance. The midpoint alone can alias: a helix seeded
/// at whole turns has every seed and midpoint on one line. So a chord is also split while the
/// curve at a B-spline knot inside it (`breaks`, ascending) strays from the chord; between knots
/// the curve is a single low-degree piece, which cannot wind round unseen.
fn refine(
    curve: &Curve,
    breaks: &[f64],
    lo: (f64, V3),
    hi: (f64, V3),
    depth: usize,
    out: &mut Vec<V3>,
) {
    let tm = 0.5 * (lo.0 + hi.0);
    let pm = curve.value(tm);
    let chord_mid = geom::scale(geom::add(lo.1, hi.1), 0.5);
    if depth < MAX_REFINE_DEPTH
        && (geom::dist(pm, chord_mid) > CHORD_TOLERANCE || knot_strays(curve, breaks, lo, hi))
    {
        refine(curve, breaks, lo, (tm, pm), depth + 1, out);
        refine(curve, breaks, (tm, pm), hi, depth + 1, out);
    } else {
        out.push(hi.1);
    }
}

/// Whether the curve at a knot strictly between the chord's ends lies farther than the tolerance
/// from the chord.
fn knot_strays(curve: &Curve, breaks: &[f64], lo: (f64, V3), hi: (f64, V3)) -> bool {
    let (t0, t1) = if lo.0 <= hi.0 {
        (lo.0, hi.0)
    } else {
        (hi.0, lo.0)
    };
    let first = breaks.partition_point(|t| *t <= t0);
    breaks[first..]
        .iter()
        .take_while(|t| **t < t1)
        .any(|&t| crate::mesh::segment_distance(curve.value(t), lo.1, hi.1) > CHORD_TOLERANCE)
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
    use crate::nurbs::NurbsCurve;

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

    #[test]
    fn a_coil_seeded_at_whole_turns_is_still_sampled_round() {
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
        let curve = Curve::Nurbs(NurbsCurve::new(2, points, weights, knots).unwrap());
        let (start, end) = (curve.value(0.0), curve.value(quarters as f64));
        let samples = sample_edge(&curve, start, end, true, false);
        for k in 0..=quarters {
            let p = curve.value(k as f64);
            let off = samples
                .windows(2)
                .map(|w| crate::mesh::segment_distance(p, w[0], w[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(
                off <= CHORD_TOLERANCE,
                "quarter {k} is {off} off the samples"
            );
        }
    }
}
