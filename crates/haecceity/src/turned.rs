//! Which points a turned spline face holds, where a seam of its own tells (#983).
//!
//! A surface turned round an axis closes in one parameter, and where its profile meets the axis a
//! whole line of it is one point. An outline in its parameters is left open there, or led along the
//! line on a guess, and the face can come out as its other half. A seam needs no guess: an edge used
//! both ways has the face on both its sides, so the points along it are on the face. From them the
//! edges used once decide the rest, by how many of them lie between.
//!
//! The rules:
//! 1. Only a turned spline face with an edge used both ways. Any other keeps its outline's reading.
//! 2. Where the profile comes near its axis ([`TOUCH`], [`TOUCH_SHARE`]) the surface falls apart into
//!    parts: a file's few decimals leave a small ring there instead of a point.
//! 3. Places just beside a seam ([`BESIDE`]) are on the face. All else starts from them.
//! 4. From there the edges used once are counted: past an odd number of them a point is off the face.
//! 5. A part with neither seam nor edge isn't of the face.
//! 6. A part with edges and no seam tells nothing: the outline is read.
//! 7. So it is where two places beside a seam contradict each other.
//! 8. A sample found at the wrong end of the turn is looked for from the other side. If that fails, one
//!    of a seam is left out; for one of an edge used once the outline is read.
//! 9. Places of a seam within [`CLEAR`] of an edge used once or of the axis are left out.
//! 10. At the axis the angle is noise: an edge runs straight in and straight out.
//!
//! Only for what a face holds and how far it goes ([`Part::held_domain`]). [`Part::domain`], its area,
//! outline and mesh keep the outline's reading.

use super::brep::Part;
use super::geom::{self, Surface, V3};

/// How near its axis a profile comes to meet it, mm, and as a share of the surface's size: a file's
/// few decimals leave a ring there instead of a point.
const TOUCH: f64 = 2e-3;
const TOUCH_SHARE: f64 = 1e-3;
/// Steps along the profile, in each of its spans, in looking for where it meets the axis.
const STEPS: usize = 16;
/// How far from every edge used once a point of a seam must lie to be gone by, as a share of the
/// turn and of the profile.
const CLEAR: f64 = 0.01;
/// How far from the place found for it on the surface a sample may lie, as a share of what counts as touching.
const OFF: f64 = 0.1;
/// How far beside a seam, as a share of the turn, the face is asked for.
const BESIDE: f64 = 0.0037;
/// How many edges in a row are passed by together.
const BUNCH: usize = 16;

type P = (f64, f64);

#[derive(Debug)]
pub(crate) struct TurnedFace {
    /// Whether the turn is the surface's second parameter.
    swap: bool,
    turn: f64,
    /// The length of a profile that closes on itself, else infinite.
    round: f64,
    /// Where the profile meets the axis, ascending. Between them the surface falls apart.
    poles: Vec<f64>,
    /// The edges used once, as (turn, profile).
    edges: Vec<(P, P)>,
    /// The least and the greatest corner round each [`BUNCH`] of them, to pass them by together.
    boxes: Vec<(P, P)>,
    /// Per part between two poles, a point on the face. A part without one isn't of the face.
    known: Vec<Option<P>>,
}

impl TurnedFace {
    pub(crate) fn holds(&self, u: f64, v: f64) -> bool {
        let p = if self.swap { (v, u) } else { (u, v) };
        self.known[self.part(p.1)].is_some_and(|known| !self.parted(p, known))
    }

    /// The ranges of the surface's parameters, *whole* before, that the face spans: the whole turn,
    /// and along the profile as far as its edges go, beyond them where the face does.
    pub(crate) fn ranges(&self, whole: (P, P)) -> (P, P) {
        let (turn, (lo, hi)) = if self.swap { (whole.1, whole.0) } else { whole };
        let within = |x: f64| {
            if self.round.is_finite() {
                lo + (x - lo).rem_euclid(self.round)
            } else {
                x
            }
        };
        let mut ends = vec![lo];
        ends.extend(self.poles.iter().copied().filter(|&p| p > lo && p < hi));
        ends.push(hi);
        let mut span = (hi, lo);
        for w in ends.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (mut first, mut last) = (b, a);
            for &(p, q) in &self.edges {
                let (p, q) = (within(p.1), within(q.1));
                // A step over the end of a closed profile reaches both ends.
                if self.round.is_finite() && (p - q).abs() > 0.5 * self.round {
                    (first, last) = (a, b);
                } else if p.max(q) >= a && p.min(q) <= b {
                    first = first.min(p.min(q).max(a));
                    last = last.max(p.max(q).min(b));
                }
            }
            let mut add = |c: f64, d: f64| span = (span.0.min(c), span.1.max(d));
            // No edge lies between: one place tells.
            let held = |c: f64, d: f64| {
                let p = (0.5 * (turn.0 + turn.1), 0.5 * (c + d));
                let (u, v) = if self.swap { (p.1, p.0) } else { p };
                d > c && self.holds(u, v)
            };
            if first <= last {
                add(first, last);
                if held(a, first) {
                    add(a, first);
                }
                if held(last, b) {
                    add(last, b);
                }
            } else if held(a, b) {
                add(a, b);
            }
        }
        if span.0 > span.1 {
            span = (lo, hi);
        }
        if self.swap {
            (span, turn)
        } else {
            (turn, span)
        }
    }

    /// The part of the surface that the profile's parameter lies in.
    fn part(&self, along: f64) -> usize {
        let past = self.poles.iter().filter(|&&pole| pole < along).count();
        if self.round.is_finite() {
            past % self.poles.len()
        } else {
            past
        }
    }

    /// Whether an odd number of edges lies between two points of one part: along the turn at the
    /// first's place on the profile, then along the profile.
    fn parted(&self, p: P, q: P) -> bool {
        // Round a closed profile the way that crosses no pole.
        let mut q = q;
        if self.round.is_finite() && self.poles.iter().any(|&c| (c < p.1) != (c < q.1)) {
            q.1 += if q.1 < p.1 { self.round } else { -self.round };
        }
        let over = |x: f64, y: f64, at: f64| (x > at) != (y > at);
        let mut crossed = 0_usize;
        let rounds: &[f64] = if self.round.is_finite() {
            &[-self.round, 0.0, self.round]
        } else {
            &[0.0]
        };
        let turns = [-self.turn, 0.0, self.turn];
        let near = |lo: f64, hi: f64, at: f64| (lo..=hi).contains(&at);
        let bunches = self.boxes.iter().zip(self.edges.chunks(BUNCH));
        let bunches = bunches.filter(|((lo, hi), _)| {
            rounds.iter().any(|r| near(lo.1 + r, hi.1 + r, p.1))
                || turns.iter().any(|t| near(lo.0 + t, hi.0 + t, q.0))
        });
        for &(a, b) in bunches.flat_map(|(_, edges)| edges) {
            for along in rounds {
                let (a1, b1) = (a.1 + along, b.1 + along);
                if over(a1, b1, p.1) {
                    let part = (p.1 - a1) / (b1 - a1);
                    for turn in turns {
                        let (a0, b0) = (a.0 + turn, b.0 + turn);
                        crossed += usize::from(over(p.0, q.0, a0 + part * (b0 - a0)));
                    }
                }
            }
            for turn in turns {
                let (a0, b0) = (a.0 + turn, b.0 + turn);
                if over(a0, b0, q.0) {
                    let part = (q.0 - a0) / (b0 - a0);
                    for along in rounds {
                        let (a1, b1) = (a.1 + along, b.1 + along);
                        crossed += usize::from(over(p.1, q.1, a1 + part * (b1 - a1)));
                    }
                }
            }
        }
        crossed % 2 == 1
    }
}

impl Part {
    /// *face* read from its seam. `None` where it isn't turned, never meets its axis, has no seam,
    /// or its seams and edges contradict each other: the outline is read then.
    pub(crate) fn turned_face(&self, face: usize) -> Option<TurnedFace> {
        let f = &self.faces[face];
        let Surface::Freeform { surface, .. } = &f.surface else {
            return None;
        };
        let uses = |e: usize| {
            let all = f.loops.iter().flat_map(|lp| &lp.edges);
            all.filter(|&&(other, _)| other == e).count()
        };
        if !self.face_edges(face).iter().any(|&e| uses(e) > 1) {
            return None;
        }
        let (u0, u1, v0, v1) = surface.domain();
        let (lo, hi) = surface.control_bounds();
        let touch = TOUCH + TOUCH_SHARE * geom::dist(lo, hi);
        let spans = self.face_closed_spans(face);
        let meets = |swap: bool| {
            let (turn, (t0, t1), (p0, p1)) = if swap {
                (spans.1, (v0, v1), (u0, u1))
            } else {
                (spans.0, (u0, u1), (v0, v1))
            };
            let at = |t: f64, p: f64| {
                if swap {
                    surface.value(p, t)
                } else {
                    surface.value(t, p)
                }
            };
            // The ring that a point of the profile turns: how wide it is.
            let ring = |p: f64| {
                let first = at(t0, p);
                (1..8)
                    .map(|k| geom::dist(first, at(t0 + (t1 - t0) * f64::from(k) / 8.0, p)))
                    .fold(0.0, f64::max)
            };
            let breaks = if swap {
                super::nurbs::breaks(&surface.knots_u, surface.degree_u)
            } else {
                super::nurbs::breaks(&surface.knots_v, surface.degree_v)
            };
            (turn.is_finite()).then(|| least(&breaks, &ring, touch, (p0, p1)))
        };
        let (swap, poles) = match (meets(false), meets(true)) {
            (Some(poles), _) if !poles.is_empty() => (false, poles),
            (_, Some(poles)) if !poles.is_empty() => (true, poles),
            _ => return None,
        };
        let (turn, mut round, ends, from) = if swap {
            (spans.1, spans.0, (u0, u1), v0)
        } else {
            (spans.0, spans.1, (v0, v1), u0)
        };
        let mut poles = poles;
        if round.is_finite() && poles.len() > 1 {
            // A closed profile's two ends are one place.
            let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * round;
            if near(poles[0], ends.0) && near(poles[poles.len() - 1], ends.1) {
                poles.pop();
            }
        } else if poles.is_empty() {
            round = f64::INFINITY;
        }
        let read = |(u, v): P| if swap { (v, u) } else { (u, v) };
        let point = |p: P| {
            if swap {
                surface.value(p.1, p.0)
            } else {
                surface.value(p.0, p.1)
            }
        };
        let at_pole = |p: P, x: V3| {
            poles.iter().any(|&pole| {
                geom::dist(point((from, pole)), x) <= touch
                    && (p.1 - pole).abs() < 0.1 * (ends.1 - ends.0)
            })
        };
        let count = if round.is_finite() {
            poles.len()
        } else {
            poles.len() + 1
        };
        let mut out = TurnedFace {
            swap,
            turn,
            round,
            poles: poles.clone(),
            edges: Vec::new(),
            boxes: Vec::new(),
            known: vec![None; count],
        };
        let mut seams: Vec<P> = Vec::new();
        for (lp, uv) in f.loops.iter().zip(self.uv_loops(face)?) {
            for (points, sources) in uv.points.windows(2).zip(uv.sources.windows(2)) {
                let (Some((place, i)), Some((other, j))) = (sources[0], sources[1]) else {
                    continue;
                };
                if place != other || i.abs_diff(j) != 1 {
                    continue;
                }
                let e = lp.edges[place].0;
                let samples = &self.edges[e].samples;
                let (mut a, mut b) = (read(points[0]), read(points[1]));
                let ends = (at_pole(a, samples[i]), at_pole(b, samples[j]));
                // A sample can be found at the wrong end of the turn, or, close to where the
                // profile meets the axis, on the part across it. It lies off the surface there.
                let off = |p: P, x: V3| geom::dist(point(p), x) > OFF * touch;
                let settled = |p: P, x: V3, at_pole: bool| {
                    if at_pole || !off(p, x) {
                        return Some(p);
                    }
                    let other = (from + turn - (p.0 - from), p.1);
                    let seeds = [Some(read(other)), None];
                    let found = seeds
                        .into_iter()
                        .filter_map(|seed| f.surface.parameters(x, seed));
                    found.map(read).find(|&p| !off(p, x))
                };
                let (Some(x), Some(y)) = (
                    settled(a, samples[i], ends.0),
                    settled(b, samples[j], ends.1),
                ) else {
                    if uses(e) > 1 {
                        continue;
                    }
                    return None;
                };
                (a, b) = (x, y);
                if uses(e) > 1 {
                    // Beside the seam, not on it: a rim begins and ends there, to within rounding.
                    if !ends.0 {
                        seams.push((a.0 + BESIDE * turn, a.1));
                    }
                    continue;
                }
                // At a pole the angle is noise: the edge runs straight in, and straight out.
                match ends {
                    (true, true) => continue,
                    (true, false) => a.0 = b.0,
                    (false, true) => b.0 = a.0,
                    _ => {}
                }
                b.0 -= ((b.0 - a.0) / turn).round() * turn;
                if round.is_finite() {
                    b.1 -= ((b.1 - a.1) / round).round() * round;
                }
                out.edges.push((a, b));
            }
        }
        out.boxes = out.edges.chunks(BUNCH).map(around).collect();
        // Points of the seams, clear of the edges used once, for each part they run through.
        let length = ends.1 - ends.0;
        let clear = |p: P| {
            out.edges.iter().all(|&(a, b)| {
                let shift = ((p.0 - a.0) / turn).round() * turn;
                let d = |x: P| ((x.0 + shift - p.0) / turn, (x.1 - p.1) / length);
                let (a, b) = (d(a), d(b));
                let way = (b.0 - a.0, b.1 - a.1);
                let long = way.0 * way.0 + way.1 * way.1;
                let t = if long > 0.0 {
                    (-(a.0 * way.0 + a.1 * way.1) / long).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (a.0 + t * way.0).hypot(a.1 + t * way.1) > CLEAR
            }) && poles
                .iter()
                .all(|&pole| (p.1 - pole).abs() > CLEAR * length)
        };
        let seams: Vec<P> = seams.into_iter().filter(|&p| clear(p)).collect();
        for part in 0..count {
            let here = seams.iter().filter(|p| out.part(p.1) == part);
            let step = here.clone().count().div_ceil(24).max(1);
            let here: Vec<P> = here.step_by(step).copied().collect();
            let Some(&first) = here.first() else {
                // Edges and no seam: nothing here tells which side they bound.
                let bounded = out
                    .edges
                    .iter()
                    .any(|&(a, b)| out.part(0.5 * (a.1 + b.1)) == part);
                if bounded {
                    return None;
                }
                continue;
            };
            if here
                .iter()
                .any(|&p| out.parted(p, first) || out.parted(first, p))
            {
                return None;
            }
            out.known[part] = Some(first);
        }
        out.known.iter().any(Option::is_some).then_some(out)
    }
}

/// The least and the greatest corner round some edges.
fn around(edges: &[(P, P)]) -> (P, P) {
    let nowhere = (
        (f64::INFINITY, f64::INFINITY),
        (f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    edges.iter().fold(nowhere, |(lo, hi), (a, b)| {
        (
            (lo.0.min(a.0).min(b.0), lo.1.min(a.1).min(b.1)),
            (hi.0.max(a.0).max(b.0), hi.1.max(a.1).max(b.1)),
        )
    })
}

/// Where a profile over *breaks* comes within *touch* of its axis, *ring* being the width of the
/// ring each of its points turns: the lowest place of each such stretch.
fn least(breaks: &[f64], ring: &dyn Fn(f64) -> f64, touch: f64, (p0, p1): (f64, f64)) -> Vec<f64> {
    let mut at: Vec<f64> = vec![p0];
    for w in breaks.windows(2) {
        at.extend((1..=STEPS).map(|k| w[0] + (w[1] - w[0]) * k as f64 / STEPS as f64));
    }
    if let Some(last) = at.last_mut() {
        *last = p1;
    }
    let wide: Vec<f64> = at.iter().map(|&p| ring(p)).collect();
    let mut out: Vec<f64> = Vec::new();
    for k in 0..at.len() {
        let (before, after) = (k.checked_sub(1), (k + 1 < at.len()).then_some(k + 1));
        if before.is_some_and(|j| wide[j] < wide[k]) || after.is_some_and(|j| wide[j] <= wide[k]) {
            continue;
        }
        // Narrow down to the lowest place between the neighbours.
        let (mut a, mut b) = (at[before.unwrap_or(k)], at[after.unwrap_or(k)]);
        for _ in 0..80 {
            let (x, y) = (a + 0.382 * (b - a), a + 0.618 * (b - a));
            if ring(x) < ring(y) {
                b = y;
            } else {
                a = x;
            }
        }
        let low = [0.5 * (a + b), at[k]]
            .into_iter()
            .min_by(|x, y| ring(*x).total_cmp(&ring(*y)))
            .unwrap_or(at[k]);
        if ring(low) <= touch {
            out.push(low);
        }
    }
    out
}
