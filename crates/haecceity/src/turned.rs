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
//! 2. Where the profile comes near its axis ([`TOUCH`], [`TOUCH_SHARE`]) the surface can fall apart into
//!    parts. It does if the ring left there is no wider than the file's own noise ([`NOISE`]), measured by
//!    how far the edges' samples lie off the surface. A wider one can be a real neck, or rounding that the
//!    samples don't show. Then the face tells, for a face ends at such a place only where an edge of it gets
//!    there:
//!    - its edges, seam or not, run on at both sides of the ring: the surface goes on through it;
//!    - on one side none does, and the seam turns back at the ring, to within the noise or [`TOUCH`], or a
//!      rim lies on it: the face ends there;
//!    - on one side none does, and none gets there: nothing tells, and the outline is read. So it is in a
//!      face with a point of its axis inside, which needs no seam. An edge it uses twice can be a mere
//!      bridge from a window to a rim, and a bridge never turns back on itself.
//!
//!    That a seam runs on counts from [`CLEAR`] on, from every such ring: nearer to one the two sides can
//!    lie on each other, and a place be found on either. An edge used once has to be off every ring.
//!    If a file cuts the seam short at such a neck though the face goes on, only the part with the seam is
//!    held. But for the neck's width that is the file of that part alone. A slit that ends there, in a face
//!    with a rim and no seam, is read the same way, though the outline would be right.
//! 3. Places just beside a seam ([`BESIDE`]) are on the face. All else starts from them.
//! 4. From there the edges used once are counted: past an odd number of them a point is off the face.
//! 5. A part with neither seam nor edge isn't of the face.
//! 6. A part with edges and no seam tells nothing: the outline is read.
//! 7. So it is where two places beside a seam contradict each other.
//! 8. A sample found at the wrong end of the turn, or at the axis where it lies beside it, is looked for
//!    again. If that fails, one of a seam is left out; for one of an edge used once the outline is read.
//!    Where a piece of a seam was left out, a part that seems to have neither seam nor edge, or a neck that
//!    none seems to pass, tells nothing, and the outline is read: an absence counts only if everything was
//!    looked at. That is so only where the piece can have been: between its neighbours on the edge.
//! 9. Places of a seam within [`CLEAR`] of an edge used once or of the axis are left out.
//! 10. Within the noise of the axis the angle tells nothing: an edge runs straight in and straight out.
//!     Close beside the axis an edge is followed on its own curve. Further off than the noise, a rim round the axis bounds the face however small it is. If an edge lies in the
//!     noise as a whole, the outline is read: it can be a tiny rim or none.
//!
//! Only for what a face holds and how far it goes ([`Part::held_domain`]). [`Part::domain`], its area,
//! outline and mesh keep the outline's reading.

use std::collections::{HashMap, HashSet};

use super::brep::Part;
use super::geom::{self, Surface, V3};

/// How near its axis a profile comes to meet it, mm, and as a share of the surface's size: a file's
/// few decimals leave a ring there instead of a point.
const TOUCH: f64 = 2e-3;
const TOUCH_SHARE: f64 = 1e-3;
/// Steps along the profile, in each of its spans, in looking for where it meets the axis.
const STEPS: usize = 16;
/// How many times as wide a profile has to get beside a place where it comes to its axis.
const RISE: f64 = 10.0;
/// How far the middles of a turned surface's rings may lie off its axis, as a share of the widest ring.
const BEND: f64 = 0.01;
/// How far from every edge used once a point of a seam must lie to be gone by, as a share of the
/// turn and of the profile.
const CLEAR: f64 = 0.01;
/// How far from the place found for it on the surface a sample may lie, as a share of what counts as touching.
const OFF: f64 = 0.1;
/// A sample that lies this many times further off the surface than the middle one is looked for again.
const STRAYS: f64 = 3.0;
/// Nearer to the axis than this many times the distance that nine in ten samples keep from the surface, an
/// angle is noise, and a ring no wider is a point on the axis. Measured on 1,600 made-up files: where a
/// file's decimals show in its samples, true points reach 8 times it. Real rims and necks begin at 17
/// times with 4 decimals and at 180 with 5 or more, but for a few small caps whose samples are found
/// badly. With 3 and with 30 the answers are the same but for one place in 250,000. Where no rounding
/// shows, as on a face whose only edge is its own profile, a seam that ends at the axis tells. A rim
/// within the noise isn't closed: the outline is read.
const NOISE: f64 = 10.0;
/// A step that turns further than this round the axis, as a share of the turn, is followed on its
/// edge's curve, in at most so many steps.
const SWING: f64 = 1.0 / 16.0;
const MOST_STEPS: usize = 64;
/// How far beside a seam, as a share of the turn, the face is asked for.
const BESIDE: f64 = 0.0037;
/// How many edges in a row are passed by together.
const BUNCH: usize = 16;

type P = (f64, f64);
/// An edge, whether it is a seam, and a step along it: both ends' places on the surface and in space.
type Step = (usize, bool, [(P, V3); 2]);

#[derive(Debug)]
pub(crate) struct TurnedFace {
    /// Whether the turn is the surface's second parameter.
    swap: bool,
    /// Where the turn begins, and how long it is.
    from: f64,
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

    /// What bounds the region, in the surface's own parameters: the edges used once, on every turn that can
    /// reach into it, and the lines where the surface falls apart.
    pub(crate) fn bounds(&self) -> Vec<[P; 2]> {
        let own = |p: P| if self.swap { (p.1, p.0) } else { p };
        let turns = [-self.turn, 0.0, self.turn];
        let rounds = if self.round.is_finite() {
            vec![-self.round, 0.0, self.round]
        } else {
            vec![0.0]
        };
        let copies = self.edges.iter().flat_map(|&(a, b)| {
            turns
                .iter()
                .flat_map(move |t| [(a, b, *t)])
                .collect::<Vec<_>>()
        });
        let mut out: Vec<[P; 2]> = copies
            .flat_map(|(a, b, t)| {
                let at = move |p: P, r: f64| (p.0 + t, p.1 + r);
                rounds
                    .iter()
                    .map(move |&r| [own(at(a, r)), own(at(b, r))])
                    .collect::<Vec<_>>()
            })
            .collect();
        let line = |&pole: &f64| [own((self.from, pole)), own((self.from + self.turn, pole))];
        out.extend(self.poles.iter().map(line));
        out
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
            let closes = if swap { spans.0 } else { spans.1 }.is_finite();
            let necks = || least(&breaks, &ring, touch, (p0, p1), closes);
            (turn.is_finite() && one_axis(&breaks, &|part, p| at(t0 + (t1 - t0) * part, p)))
                .then(necks)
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
        // Every step of the outline between two samples of one edge.
        let mut steps: Vec<Step> = Vec::new();
        // Which samples of the edge they lie between.
        let mut which: Vec<[usize; 2]> = Vec::new();
        let mut seen: HashMap<(usize, usize), usize> = HashMap::new();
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
                let ends = [(read(points[0]), samples[i]), (read(points[1]), samples[j])];
                *seen.entry((e, i.min(j))).or_insert(0) += 1;
                steps.push((e, uses(e) > 1, ends));
                which.push([i, j]);
            }
        }
        let middle = |pole: f64| {
            let across = [from, from + 0.5 * turn].map(|t| point((t, pole)));
            geom::scale(geom::add(across[0], across[1]), 0.5)
        };
        let axis_points: Vec<V3> = poles.iter().map(|&pole| middle(pole)).collect();
        let beside_axis = |x: V3| axis_points.iter().any(|&axis| geom::dist(axis, x) <= touch);
        // What isn't there tells something only if everything was looked at: the pieces of seams that
        // were left out, but for right beside the axis. Of an edge used once none may be.
        let mut left_out: Vec<(usize, usize)> = Vec::new();
        for e in self.face_edges(face) {
            for (i, ends) in self.edges[e].samples.windows(2).enumerate() {
                let here = seen.get(&(e, i)).copied().unwrap_or(0);
                if here < uses(e) && !(beside_axis(ends[0]) && beside_axis(ends[1])) {
                    if uses(e) == 1 {
                        return None;
                    }
                    left_out.push((e, i));
                }
            }
        }
        // How far from the surface the samples lie: what the file's coordinates are good for.
        let off = |p: P, x: V3| geom::dist(point(p), x);
        let mut strays: Vec<f64> = steps
            .iter()
            .flat_map(|s| s.2)
            .map(|(p, x)| off(p, x))
            .collect();
        if strays.is_empty() {
            return None;
        }
        let half = strays.len() / 2;
        let usual = *strays.select_nth_unstable_by(half, f64::total_cmp).1;
        let usual = (STRAYS * usual.max(geom::COORD_FLOOR)).min(touch);
        // A file of few decimals has all its samples further off than that share of what counts as touching.
        let far = usual.max(OFF * touch);
        // A sample can be found at the wrong end of the turn, or, close to where the profile meets the
        // axis, on the part across it or at the axis itself. It lies off the surface there.
        let length = ends.1 - ends.0;
        let near_axis = poles.clone();
        let settled = |p: P, x: V3, near: Option<P>| {
            if off(p, x) <= usual {
                return p;
            }
            let beside = near_axis.iter().flat_map(|&pole| {
                (0..2 * 24 * 8).map(move |k| {
                    let along = length * 0.5_f64.powi(k / 16 + 1);
                    let side = if k % 16 < 8 { along } else { -along };
                    (from + turn * (f64::from(k % 8) + 0.5) / 8.0, pole + side)
                })
            });
            let beside = beside
                .filter(|p| round.is_finite() || (ends.0..=ends.1).contains(&p.1))
                .min_by(|&a, &b| off(a, x).total_cmp(&off(b, x)));
            let other = (from + turn - (p.0 - from), p.1);
            let seeds = [near, Some(other), beside].into_iter().flatten();
            let seeds = seeds.map(|p| Some(read(p))).chain([None]);
            let found = seeds.filter_map(|seed| f.surface.parameters(x, seed));
            let found = found.map(read).chain([p]);
            found
                .min_by(|&a, &b| off(a, x).total_cmp(&off(b, x)))
                .unwrap_or(p)
        };
        let mut offs: Vec<f64> = Vec::new();
        let mut read_steps: Vec<Step> = Vec::new();
        // The place of the sample before, if it was found: the next one lies near it.
        let mut before: Option<(usize, P)> = None;
        // Where along the profile each sample of a seam was found.
        let mut placed: HashMap<(usize, usize), f64> = HashMap::new();
        for ((e, seam, [(a, x), (b, y)]), [i, j]) in steps.into_iter().zip(which) {
            let found = |p: P, x: V3| (off(p, x) <= usual).then_some(p);
            let a = settled(a, x, before.filter(|b| b.0 == e).map(|b| b.1));
            let b = settled(b, y, found(a, x));
            before = found(b, y).map(|b| (e, b));
            let stray = off(a, x).max(off(b, y));
            if seam {
                let ends = [(i, a, x), (j, b, y)];
                let ends = ends.into_iter().filter(|&(_, p, x)| off(p, x) <= far);
                placed.extend(ends.map(|(k, p, _)| ((e, k), p.1)));
            }
            if stray > far {
                if seam {
                    if !(beside_axis(x) && beside_axis(y)) {
                        left_out.push((e, i.min(j)));
                    }
                    continue;
                }
                return None;
            }
            offs.push(stray);
            read_steps.push((e, seam, [(a, x), (b, y)]));
        }
        // Nearer the axis than this the angle is noise. Not by the worst sample: one that is found in a
        // poor place would close a real rim.
        if offs.is_empty() {
            return None;
        }
        let most = offs.len() * 9 / 10;
        let most = *offs.select_nth_unstable_by(most, f64::total_cmp).1;
        let noise = (NOISE * most.max(geom::COORD_FLOOR)).min(touch);
        // How far apart two places of the profile are, round it where it closes.
        let apart = |p: f64, q: f64| {
            if round.is_finite() {
                let d = (p - q).rem_euclid(round);
                d.min(round - d)
            } else {
                (p - q).abs()
            }
        };
        // Whether an edge lies on the very ring of such a place.
        let on_ring = |p: P, x: V3, neck: f64| geom::dist(point((p.0, neck)), x) <= noise;
        // Which stretch between two such places one of the profile lies in.
        let between = |p: f64, necks: &[f64]| {
            let past = necks.iter().filter(|&&neck| neck < p).count();
            if round.is_finite() {
                past % necks.len()
            } else {
                past
            }
        };
        // Where a piece left out may have been: in the stretches of the samples placed before and after it,
        // and between those (or anywhere on a closed profile if they differ). With none on one side it may
        // have been anywhere.
        let gaps: Vec<Option<[f64; 2]>> = (left_out.iter())
            .map(|&(e, i)| {
                let at = |k: usize| placed.get(&(e, k)).copied();
                let before = (0..=i).rev().find_map(at)?;
                let after = (i + 1..self.edges[e].samples.len()).find_map(at)?;
                Some([before, after])
            })
            .collect();
        let hidden = |stretch: usize, necks: &[f64]| {
            gaps.iter().any(|gap| {
                gap.is_none_or(|ends| {
                    let [a, b] = ends.map(|p| between(p, necks));
                    (a != b && round.is_finite()) || (a.min(b)..=a.max(b)).contains(&stretch)
                })
            })
        };
        // Where the loop turns back on the edge it came by: the face closes to a point there.
        let turns_back: Vec<V3> = (f.loops.iter())
            .flat_map(|lp| {
                let next = lp.edges.iter().cycle().skip(1);
                let pairs = lp.edges.iter().zip(next);
                pairs
                    .filter(|(a, b)| a.0 == b.0 && a.1 != b.1)
                    .map(|(&(e, way), _)| {
                        let edge = &self.edges[e];
                        if way { edge.end } else { edge.start }
                    })
            })
            .collect();
        // Real seams end there but for the file's rounding, which its samples don't always show. An edge
        // that turns back further off is a slit, and tells nothing of the neck.
        let rounding = noise.max(TOUCH);
        let gets_there = |neck: f64| {
            turns_back.iter().any(|&end| {
                let ring = (0..8).map(|k| point((from + turn * f64::from(k) / 8.0, neck)));
                let mut near = ring.chain([middle(neck)]);
                near.any(|x| geom::dist(x, end) <= rounding)
            }) || {
                // A rim goes all the way round. A window can have a piece of the ring for an edge.
                let once = || read_steps.iter().filter(|s| !s.1);
                let strays = once().filter(|s| s.2.iter().any(|&(p, x)| !on_ring(p, x, neck)));
                let off: HashSet<usize> = strays.map(|s| s.0).collect();
                let rims = once().filter(|s| !off.contains(&s.0));
                let gone = rims.map(|&(_, _, [(a, _), (b, _)])| {
                    let part = (b.0 - a.0) / turn;
                    (part - part.round()).abs()
                });
                gone.sum::<f64>() > 1.0 - CLEAR
            }
        };
        // A ring wider than the noise can be a real neck or rounding still. The surface goes on
        // through it if the face's edges, seam or not, run on at both sides of it. If on one side none
        // does, the face ends there, provided an edge of it gets there. If none does, nothing tells.
        let necks = poles.clone();
        let mut untold = false;
        poles.retain(|&neck| {
            let axis = middle(neck);
            let ring = (0..8)
                .map(|k| geom::dist(axis, point((from + turn * f64::from(k) / 8.0, neck))))
                .fold(0.0, f64::max);
            let place = necks.iter().position(|&n| n == neck).unwrap_or(0);
            let sides = [
                place,
                (place + 1) % (necks.len() + usize::from(round.is_infinite())),
            ];
            let goes_on = |side: usize| {
                let mut steps = read_steps.iter();
                steps.any(|&(_, seam, ends)| {
                    ends.into_iter().any(|(p, x)| {
                        between(p.1, &necks) == side
                            && if seam {
                                necks.iter().all(|&n| apart(p.1, n) > CLEAR * length)
                            } else {
                                !necks.iter().any(|&n| on_ring(p, x, n))
                            }
                    })
                })
            };
            let on = sides.map(goes_on);
            let through = on == [true, true];
            // At an end of the profile, which the lowest place is found beside, there is nothing beyond.
            let end = [ends.0, ends.1]
                .into_iter()
                .any(|end| (neck - end).abs() <= CLEAR * length);
            let inside = round.is_finite() || !end;
            // With nothing on either side it is a neck the face is nowhere near.
            let asked = inside && on != [false, false];
            let hides = |side: usize| !goes_on(side) && hidden(side, &necks);
            untold |= !through && (sides.into_iter().any(hides) || asked && !gets_there(neck));
            2.0 * ring <= noise || !through
        });
        if untold {
            return None;
        }
        if poles.is_empty() {
            return None;
        }
        let at_pole = |p: P, x: V3| {
            poles.iter().any(|&pole| {
                geom::dist(middle(pole), x) <= noise && apart(p.1, pole) < 0.1 * length
            })
        };
        let count = if round.is_finite() {
            poles.len()
        } else {
            poles.len() + 1
        };
        let mut out = TurnedFace {
            swap,
            from,
            turn,
            round,
            poles: poles.clone(),
            edges: Vec::new(),
            boxes: Vec::new(),
            known: vec![None; count],
        };
        // A step that swings round the axis passes close beside it, and a straight line between its ends
        // can pass on the other side: it is followed on the edge's own curve.
        let followed = |(e, seam, [a, b]): Step| -> Vec<Step> {
            let way = |a: f64, b: f64, round: f64| b - a - round * ((b - a) / round).round();
            let swings = |a: (P, V3), b: (P, V3)| {
                let swing = way(a.0.0, b.0.0, turn).abs() > SWING * turn;
                swing && !at_pole(a.0, a.1) && !at_pole(b.0, b.1)
            };
            if seam || !swings(a, b) {
                return vec![(e, seam, [a, b])];
            }
            let curve = &self.edges[e].curve;
            let (from, to) = (curve.parameter(a.1), curve.parameter(b.1));
            let to = from + curve.period().map_or(to - from, |p| way(from, to, p));
            let (mut behind, mut ahead) = ((from, a), vec![(to, b)]);
            let mut out = Vec::new();
            while let Some(&next) = ahead.last() {
                let ((t, a), (s, b)) = (behind, next);
                if swings(a, b) && out.len() + ahead.len() < MOST_STEPS {
                    let (middle, x) = (0.5 * (t + s), curve.value(0.5 * (t + s)));
                    let swing = way(a.0.0, b.0.0, turn);
                    let guess = (a.0.0 + 0.5 * swing, 0.5 * (a.0.1 + b.0.1));
                    let p = settled(guess, x, Some(a.0));
                    if off(p, x) <= far {
                        ahead.push((middle, (p, x)));
                        continue;
                    }
                }
                out.push((e, seam, [a, b]));
                behind = next;
                ahead.pop();
            }
            out
        };
        let mut seams: Vec<P> = Vec::new();
        let (mut there, mut elsewhere) = (Vec::new(), Vec::new());
        for (e, seam, [(mut a, x), (mut b, y)]) in read_steps.into_iter().flat_map(followed) {
            let ends = (at_pole(a, x), at_pole(b, y));
            if seam {
                // Beside the seam, not on it: a rim begins and ends there, to within rounding.
                if !ends.0 {
                    seams.push((a.0 + BESIDE * turn, a.1));
                }
                continue;
            }
            if ends == (true, true) {
                there.push(e);
                continue;
            }
            elsewhere.push(e);
            // At a pole the angle is noise: the edge runs straight in, and straight out.
            match ends {
                (true, _) => a.0 = b.0,
                (_, true) => b.0 = a.0,
                _ => {}
            }
            b.0 -= ((b.0 - a.0) / turn).round() * turn;
            if round.is_finite() {
                b.1 -= ((b.1 - a.1) / round).round() * round;
            }
            out.edges.push((a, b));
        }
        // An edge wholly in the noise: a tiny rim, or none.
        if there.iter().any(|e| !elsewhere.contains(e)) {
            return None;
        }
        out.boxes = out.edges.chunks(BUNCH).map(around).collect();
        // Points of the seams, clear of the edges used once, for each part they run through.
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
            }) && poles.iter().all(|&pole| apart(p.1, pole) > CLEAR * length)
        };
        let crowded: Vec<usize> = (seams.iter())
            .filter(|p| poles.iter().all(|&pole| apart(p.1, pole) > CLEAR * length))
            .map(|p| out.part(p.1))
            .collect();
        let seams: Vec<P> = seams.into_iter().filter(|&p| clear(p)).collect();
        for part in 0..count {
            let here = seams.iter().filter(|p| out.part(p.1) == part);
            let step = here.clone().count().div_ceil(24).max(1);
            let here: Vec<P> = here.step_by(step).copied().collect();
            let Some(&first) = here.first() else {
                // Edges and no seam: nothing here tells which side they bound. On the ring of a neck they
                // are the rim that the face ends at.
                let on_neck = |p: P| poles.iter().any(|&pole| on_ring(p, point(p), pole));
                let mut here = out.edges.iter();
                let bounded = here.any(|&(a, b)| {
                    out.part(0.5 * (a.1 + b.1)) == part && !(on_neck(a) && on_neck(b))
                });
                // Nor if a seam runs here, but too near the edges, or if a piece of one was left out.
                if bounded || hidden(part, &poles) || crowded.contains(&part) {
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

/// Whether a surface closed in one parameter is turned round one straight axis, a stretched one
/// included: the middles of its rings lie on a line square to the widest of them, to within [`BEND`] of
/// that one's width. *at* gives the surface at a share of the turn and a place on the profile.
/// A wire or pipe swept along a curve is closed as well, and has no such axis, or a narrow place in it
/// would be taken for a neck of a turned face.
fn one_axis(breaks: &[f64], at: &dyn Fn(f64, f64) -> V3) -> bool {
    let middle = |p: f64| geom::scale(geom::add(at(0.0, p), at(0.5, p)), 0.5);
    let wide = |p: f64| geom::dist(at(0.0, p), at(0.5, p));
    let places = || {
        let spans = breaks.windows(2);
        spans.flat_map(|w| [0.0, 0.25, 0.5, 0.75, 1.0].map(|part| w[0] + (w[1] - w[0]) * part))
    };
    let Some(widest) = places().max_by(|&p, &q| wide(p).total_cmp(&wide(q))) else {
        return false;
    };
    let across = |a: f64, b: f64| geom::sub(at(a, widest), at(b, widest));
    let Some(axis) = geom::unit(geom::cross(across(0.0, 0.5), across(0.25, 0.75))) else {
        return false;
    };
    let (from, width) = (middle(widest), wide(widest));
    places().all(|p| {
        let way = geom::sub(middle(p), from);
        let beside = geom::sub(way, geom::scale(axis, geom::dot(way, axis)));
        geom::norm(beside) <= BEND * width
    })
}

/// Where a profile over *breaks* comes to its axis, *ring* being the width of the ring each of its points
/// turns: within *touch* of it, and narrow beside what the profile does on either side, [`RISE`] times
/// as wide before it gets any narrower. A part that is slim all along comes near its axis nowhere.
fn least(
    breaks: &[f64],
    ring: &dyn Fn(f64) -> f64,
    touch: f64,
    (p0, p1): (f64, f64),
    closes: bool,
) -> Vec<f64> {
    let mut at: Vec<f64> = vec![p0];
    for w in breaks.windows(2) {
        at.extend((1..=STEPS).map(|k| w[0] + (w[1] - w[0]) * k as f64 / STEPS as f64));
    }
    if let Some(last) = at.last_mut() {
        *last = p1;
    }
    let wide: Vec<f64> = at.iter().map(|&p| ring(p)).collect();
    // From place *k* on, one way: whether the profile widens before it gets as narrow again, lest a
    // waist in a slim part be taken for a place of the axis. At an end there is nothing to widen.
    let last = at.len() - 1;
    let widens = |k: usize, low: f64, up: bool| {
        let mut j = k;
        for _ in 0..last {
            j = match (up, j) {
                (true, j) if j == last => {
                    if !closes {
                        return j == k;
                    }
                    1
                }
                (false, 0) => {
                    if !closes {
                        return j == k;
                    }
                    last - 1
                }
                (true, j) => j + 1,
                (false, j) => j - 1,
            };
            if wide[j] >= RISE * low.max(geom::COORD_FLOOR) {
                return true;
            }
            // Of several as narrow the first is taken.
            if wide[j] < low || (wide[j] == low && j < k) {
                return false;
            }
        }
        false
    };
    let mut out: Vec<f64> = Vec::new();
    for k in 0..at.len() {
        let (before, after) = (k.checked_sub(1), (k + 1 < at.len()).then_some(k + 1));
        if before.is_some_and(|j| wide[j] < wide[k]) || after.is_some_and(|j| wide[j] <= wide[k]) {
            continue;
        }
        // As wide beside it on either side, or up to an end: slim, but no place of the axis.
        let level = |j: Option<usize>| j.is_none_or(|j| wide[j] <= 1.1 * wide[k]);
        if level(before) && level(after) {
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
        let width = ring(low);
        if width <= touch && widens(k, width, true) && widens(k, width, false) {
            out.push(low);
        }
    }
    out
}
