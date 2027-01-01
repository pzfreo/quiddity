//! A face in its surface's parameter space: boundary loops unwrapped across periodic
//! parameters (with singular points routed along their parameter line), OpenCascade-compatible
//! parameter ranges, and point containment.

use std::f64::consts::{PI, TAU};

use super::brep::{Face, Loop, Part, Pcurve};
use super::geom::{self, Frame, Surface, V3};
use super::sampling::{edge_interval, extremes_along};
use crate::mass::{DeclaredBoundary, TrimCrossings};

/// The face's boundary as (u, v) polylines.
///
/// Containment is decided by crossing parity, which needs no loop orientation. That matters:
/// OpenCascade re-derives wire orientation from geometry when it reads a file, and the files it
/// writes carry `FACE_BOUND` flags its own reader then corrects, so the flags are not evidence.
/// Parity does need every loop closed in parameter space; [`crate::brep::Part::uv_loops`]
/// closes a loop that runs round a sphere through its pole.
#[derive(Debug)]
pub struct FaceDomain {
    periodic: (bool, bool),
    u_range: (f64, f64),
    v_range: (f64, f64),
    /// The segments binned by the ray's fixed coordinate, so a query tests only those that can
    /// cross its ray.
    index: SegmentIndex,
    /// Per parameter, how it is read: x ↦ (x − start)·factor. A B-spline surface that closes in
    /// a parameter is read as turning once round its span, so the periodic rules serve it.
    scale: [(f64, f64); 2],
    /// The whole surface (a whole sphere's band between its poles): every parameter pair on it
    /// is contained, without a ray.
    whole: bool,
    /// Whether every loop ends where it began, not a turn away.
    closed: bool,
    /// A turned face read from its seam, in place of its loops.
    turned: Option<crate::turned::TurnedFace>,
}

fn range<'a>(
    points: impl Iterator<Item = &'a (f64, f64)>,
    pick: impl Fn(&(f64, f64)) -> f64,
) -> (f64, f64) {
    points
        .map(pick)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        })
}

/// How near half a ball a face may be before its area can't tell it from the rest, as a share of the
/// ball: [`share_of_ball`] is that exact.
const SHARE: f64 = 5e-4;

/// The share of a ball that lies inside the outlines *loops*, by the parity [`FaceDomain`] reads them
/// with: on meridians all round, the heights between crossings.
fn share_of_ball(loops: &[UvLoop]) -> f64 {
    const MERIDIANS: usize = 720;
    let mut crossed: Vec<Vec<f64>> = vec![Vec::new(); MERIDIANS];
    let step = TAU / MERIDIANS as f64;
    for w in loops.iter().flat_map(|lp| lp.points.windows(2)) {
        let (a, b) = if w[0].0 <= w[1].0 {
            (w[0], w[1])
        } else {
            (w[1], w[0])
        };
        // The meridians at (k + 0.5) steps from a, included, to b, not included.
        let first = (a.0 / step - 0.5).ceil() as i64;
        // Never more than two turns of them, whatever the points are.
        for k in (0..=2 * MERIDIANS as i64).map(|k| first.saturating_add(k)) {
            let u = (k as f64 + 0.5) * step;
            if u >= b.0 {
                break;
            }
            let v = a.1 + (u - a.0) / (b.0 - a.0) * (b.1 - a.1);
            crossed[k.rem_euclid(MERIDIANS as i64) as usize].push(v.sin());
        }
    }
    let held: f64 = crossed
        .iter_mut()
        .map(|heights| {
            // From the top down: a place is inside below an odd number of crossings.
            heights.sort_by(|x, y| y.total_cmp(x));
            let ends = heights.chunks(2);
            ends.map(|c| c[0] - c.get(1).copied().unwrap_or(-1.0))
                .sum::<f64>()
        })
        .sum();
    held / (2 * MERIDIANS) as f64
}

/// Whether a face lies inside its outlines *loops*, by the parity [`FaceDomain`] reads them with,
/// or outside: it is to the left of them, to the right where its sense is *reversed*. Places close
/// beside the outline are asked, all round it. `None` where they don't agree.
fn beside_the_outline(loops: &[UvLoop], reversed: bool) -> Option<bool> {
    const ASIDE: f64 = 1e-3;
    let domain = FaceDomain::new(loops, (true, false));
    let (mut inside, mut outside) = (0_usize, 0_usize);
    for lp in loops {
        for w in lp.points.windows(2).step_by(1 + lp.points.len() / 64) {
            let (along, up) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let (middle, length) = (0.5 * (w[0].1 + w[1].1), along.hypot(up));
            // Not along a pole, where the outline is led and no edge is.
            if length < 1e-9 || middle.abs() > PI / 2.0 - 0.05 {
                continue;
            }
            let aside = if reversed { -ASIDE } else { ASIDE } / length;
            let at = (0.5 * (w[0].0 + w[1].0) - aside * up, middle + aside * along);
            if domain.contains(at.0, at.1) {
                inside += 1;
            } else {
                outside += 1;
            }
        }
    }
    let most = inside.max(outside);
    (10 * most > 9 * (inside + outside)).then_some(inside > outside)
}

impl FaceDomain {
    pub fn new(loops: &[UvLoop], periodic: (bool, bool)) -> Self {
        Self::scaled(loops, periodic, [(0.0, 1.0); 2])
    }

    /// The domain of `loops` given in parameters already read through `scale`.
    fn scaled(loops: &[UvLoop], periodic: (bool, bool), scale: [(f64, f64); 2]) -> Self {
        let all = || loops.iter().flat_map(|l| l.points.iter());
        let (u_range, v_range) = (range(all(), |p| p.0), range(all(), |p| p.1));
        let closed = loops.iter().all(|l| {
            let ends = l.points.first().zip(l.points.last());
            !l.winds_u
                && !l.winds_v
                && ends.is_some_and(|(a, b)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9)
        });
        let loops: Vec<Vec<(f64, f64)>> = loops.iter().map(|l| l.points.clone()).collect();
        // The ray runs in +u (swapped) on a face closed in v but open in u, else in +v.
        let swap = periodic.1 && v_range.1 - v_range.0 >= TAU - 1e-9;
        let periodic_a = if swap { true } else { periodic.0 };
        let index = SegmentIndex::new(&loops, swap, periodic_a);
        FaceDomain {
            periodic,
            u_range,
            v_range,
            index,
            scale,
            whole: false,
            closed,
            turned: None,
        }
    }

    pub fn u_range(&self) -> (f64, f64) {
        let (start, factor) = self.scale[0];
        (
            start + self.u_range.0 / factor,
            start + self.u_range.1 / factor,
        )
    }

    pub fn v_range(&self) -> (f64, f64) {
        let (start, factor) = self.scale[1];
        (
            start + self.v_range.0 / factor,
            start + self.v_range.1 / factor,
        )
    }

    /// Whether [`Self::contains`] takes every pair without looking at the loops: on a domain
    /// that goes all the way round v, and in u either all the way round or not at all.
    fn unread(&self) -> bool {
        let full = |(lo, hi): (f64, f64)| hi - lo >= TAU - 1e-9;
        !self.whole
            && self.periodic.1
            && full(self.v_range)
            && (!self.periodic.0 || full(self.u_range))
    }

    /// Whether (u, v) lies on the face, by the parity of a parameter-space ray.
    ///
    /// The ray runs in +v. A periodic v needs a finite end outside the face's v range; a
    /// periodic u wraps every segment next to the point. A face closed in v but open in u
    /// casts in +u instead, as does one that spans both turns ([`Self::closed_both_ways`]).
    pub fn contains(&self, u: f64, v: f64) -> bool {
        if self.whole {
            return true;
        }
        if let Some(turned) = &self.turned {
            return turned.holds(u, v);
        }
        let read = |x: f64, (start, factor): (f64, f64)| (x - start) * factor;
        let (u, v) = (read(u, self.scale[0]), read(v, self.scale[1]));
        let (pu, pv) = self.periodic;
        let (vmin, vmax) = self.v_range;
        let (umin, umax) = self.u_range;
        if pv && vmax - vmin >= TAU - 1e-9 {
            if !pu {
                return true;
            }
            if umax - umin >= TAU - 1e-9 {
                return !self.closed || self.closed_both_ways(v, u);
            }
            let u = umin + (u - umin).rem_euclid(TAU);
            if u > umax {
                return false;
            }
            return self.crossing_parity(v, u, umax + 0.5 * (TAU - (umax - umin)));
        }
        let mut v = v;
        let mut v_end = f64::INFINITY;
        if pv {
            v = vmin + (v - vmin).rem_euclid(TAU);
            if v > vmax {
                return false;
            }
            v_end = vmax + 0.5 * (TAU - (vmax - vmin));
        }
        let u = if pu { u.rem_euclid(TAU) } else { u };
        self.crossing_parity(u, v, v_end)
    }

    /// Parity of the crossings of the parameter-space ray `(a, b) → (a, b_end)` with the loops,
    /// where `a` is each loop point's first coordinate (its second when the index is swapped).
    /// A periodic `a` wraps each segment next to `a`.
    fn crossing_parity(&self, a: f64, b: f64, b_end: f64) -> bool {
        let periodic = self.index.periodic;
        let mut count = 0usize;
        for &s in self.index.candidates(a) {
            // The bin runs from the highest segment down: one wholly below the ray's start
            // cannot cross it above, nor can any after it (the margin far exceeds the rounding
            // of the crossing's `bc`, which lies between the segment's ends).
            let top = self.index.top[s as usize];
            if top + 1e-9 * (1.0 + top.abs()) < b {
                break;
            }
            let [mut a0, b0, mut a1, b1] = self.index.segments[s as usize];
            if periodic && ((a1 - a0).abs() <= PI || s as usize >= self.index.closing) {
                // Each end is placed on the turn nearest `a` by its own value, so an end shared
                // with the next segment (or a loop's last point closing on its first, a turn
                // away) lands on exactly the same parameter in both: a ray through it is counted
                // once whatever the rounding of the turn. Ends placed half a turn apart straddle
                // the point opposite `a`, a segment that cannot cross its ray.
                (a0, a1) = (geom::nearest_turn(a0, a), geom::nearest_turn(a1, a));
                if (a1 - a0).abs() > PI {
                    continue;
                }
            } else if periodic {
                let shift = geom::nearest_turn(a0, a) - a0;
                a0 += shift;
                a1 += shift;
            }
            if (a0 > a) == (a1 > a) {
                continue;
            }
            let bc = b0 + (a - a0) / (a1 - a0) * (b1 - b0);
            if bc > b && bc < b_end {
                count += 1;
            }
        }
        count % 2 == 1
    }

    /// Containment on a face that spans the whole turn both ways (a torus cut along its two
    /// seams), on the line `(a, ·)` at `b`. There is no outside to cast to, but every loop
    /// closes, so each holds the point an odd or an even number of times over all the turns the
    /// point can be read on. A crossing at `bc` lies above ⌊(bc − b)/2π⌋ more of them than one
    /// just above `b`, and a closed loop crosses the line an even number of times, so the parity
    /// of the sum over every crossing is that of the loops that hold the point.
    ///
    /// Everything is measured in turns from the point, and within 1e-12 of a whole turn counts
    /// as on it: the two uses of a seam are one line, a turn apart but for rounding, and a point
    /// a rounding step off it would fall between them, outside both. A hole's two sides move by
    /// that much the same way, so one edge of it is on the face and the other is not, as with
    /// any half-open rule.
    ///
    /// Only the rounding of adding a turn has to be absorbed, a few 1e-16: both uses of a seam
    /// are the same samples, inverted alike, however far from the origin the part lies. 1e-12
    /// leaves room for a few sums, and on a torus 100 m across is still under the coordinate
    /// floor.
    fn closed_both_ways(&self, a: f64, b: f64) -> bool {
        let snapped = |turns: f64| {
            let near = turns.round();
            if (turns - near).abs() < 1e-12 {
                near
            } else {
                turns
            }
        };
        let (mut count, mut turns) = (0usize, 0.0);
        for &s in self.index.candidates(a) {
            let [a0, b0, a1, b1] = self.index.segments[s as usize];
            // The line meets the segment on the whole turns from its lower end up to, not at,
            // its higher: there may be several, and an end shared with the next is met once.
            let (t0, t1) = (snapped((a0 - a) / TAU), snapped((a1 - a) / TAU));
            for k in t0.min(t1).ceil() as i64..t0.max(t1).ceil() as i64 {
                let bc = b0 + (k as f64 - t0) / (t1 - t0) * (b1 - b0);
                turns += snapped((bc - b) / TAU).floor();
                count += 1;
            }
        }
        // An odd count is a loop that does not quite close: not to be read.
        count % 2 == 1 || turns.rem_euclid(2.0) == 1.0
    }
}

/// Loop segments, as their ends' `(a, b)` coordinates, binned (about one bin per segment) by
/// their span in the ray's fixed coordinate `a`: over the period when `a` is periodic (a segment
/// spanning more than half a turn, and a loop's closing segment, goes in every bin, as which turn
/// it is wrapped to depends on the query), else over the loops' range. Bins are padded, so a segment is only ever left out
/// of a bin it cannot cross a ray in. A segment along the ray's direction (one `a` at both
/// ends) crosses no ray and is in no bin; each bin lists its segments from the highest `b` down
/// (a dense boundary along one side of a face, as cgb243's combs have, fills one bin with
/// thousands of segments, most of them below any ray's start).
#[derive(Debug)]
struct SegmentIndex {
    periodic: bool,
    /// Where the loops' closing segments (one per loop running round the periodic parameter)
    /// start in `segments`.
    closing: usize,
    lo: f64,
    width: f64,
    /// Every segment's `[a0, b0, a1, b1]`, loop by loop.
    segments: Vec<[f64; 4]>,
    /// Per bin, the segments (indices into `segments`) that may cross a ray in it, by
    /// decreasing `top`.
    bins: Vec<Vec<u32>>,
    /// Per segment, its higher end's `b`.
    top: Vec<f64>,
}

impl SegmentIndex {
    fn new(loops: &[Vec<(f64, f64)>], swap: bool, periodic: bool) -> Self {
        let a = |p: &(f64, f64)| if swap { p.1 } else { p.0 };
        // Each segment as its loop and its two ends' places in that loop.
        let mut segments: Vec<(u32, u32, u32)> = loops
            .iter()
            .enumerate()
            .flat_map(|(l, lp)| {
                (0..lp.len().saturating_sub(1)).map(move |k| (l as u32, k as u32, k as u32 + 1))
            })
            .collect();
        // A loop that runs round the periodic parameter ends a turn from where it began, and
        // the turn's rounding leaves its last point a few ulps off its first: the closing
        // segment between them keeps a ray through that point from slipping between the ends.
        let closing = segments.len();
        if periodic {
            for (l, lp) in loops.iter().enumerate() {
                if let (Some(first), Some(last)) = (lp.first(), lp.last())
                    && (a(last) - a(first)).abs() > PI
                {
                    segments.push((l as u32, lp.len() as u32 - 1, 0));
                }
            }
        }
        let (lo, hi) = if periodic {
            (0.0, TAU)
        } else {
            range(loops.iter().flatten(), a)
        };
        let n = segments.len().clamp(1, 4096);
        let width = ((hi - lo) / n as f64).max(1e-300);
        let mut bins = vec![Vec::new(); n];
        let pad = 1e-9 * (1.0 + (hi - lo).abs());
        for (s, &(l, k0, k1)) in segments.iter().enumerate() {
            let s = s as u32;
            let lp = &loops[l as usize];
            let (a0, a1) = (a(&lp[k0 as usize]), a(&lp[k1 as usize]));
            if a0 == a1 {
                continue;
            }
            let (mut s0, mut s1) = (a0.min(a1), a0.max(a1));
            if periodic {
                if s1 - s0 > PI || s as usize >= closing {
                    bins.iter_mut().for_each(|b| b.push(s));
                    continue;
                }
                let base = a0.rem_euclid(TAU) - a0;
                (s0, s1) = (s0 + base, s1 + base);
            }
            let first = ((s0 - pad - lo) / width).floor() as i64;
            let last = ((s1 + pad - lo) / width).floor() as i64;
            let n = n as i64;
            let (first, last) = if periodic {
                (first, last.min(first + n - 1))
            } else {
                (first.max(0), last.min(n - 1))
            };
            for b in first..=last {
                bins[b.rem_euclid(n) as usize].push(s);
            }
        }
        for b in &mut bins {
            b.dedup();
        }
        let pick = |p: &(f64, f64)| if swap { (p.1, p.0) } else { (p.0, p.1) };
        let segments: Vec<[f64; 4]> = segments
            .into_iter()
            .map(|(l, k0, k1)| {
                let lp = &loops[l as usize];
                let ((a0, b0), (a1, b1)) = (pick(&lp[k0 as usize]), pick(&lp[k1 as usize]));
                [a0, b0, a1, b1]
            })
            .collect();
        let top: Vec<f64> = segments.iter().map(|s| s[1].max(s[3])).collect();
        for b in &mut bins {
            b.sort_by(|&x, &y| top[y as usize].total_cmp(&top[x as usize]));
        }
        SegmentIndex {
            periodic,
            closing,
            lo,
            width,
            segments,
            bins,
            top,
        }
    }

    /// The segments that may cross a ray at `a`.
    fn candidates(&self, a: f64) -> &[u32] {
        let n = self.bins.len() as i64;
        let x = if self.periodic { a.rem_euclid(TAU) } else { a };
        let b = ((x - self.lo) / self.width).floor() as i64;
        let b = if self.periodic {
            b.rem_euclid(n)
        } else {
            b.clamp(0, n - 1)
        };
        &self.bins[b as usize]
    }
}

/// One loop of a face in its surface's (u, v) space, unwrapped across periodic parameters.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct UvLoop {
    pub points: Vec<(f64, f64)>,
    /// Per edge of the loop, where each run of its regular samples (not at a pole or apex)
    /// starts in `points`: the turn the edge is on there, which continuity alone cannot carry
    /// across a singular point.
    pub anchors: Vec<Vec<(f64, f64)>>,
    /// Whether the boundary itself runs round u (before any closing along a pole).
    pub winds_u: bool,
    /// Whether it runs round v (a torus elbow with no seam edge).
    pub winds_v: bool,
    /// Per point, the edge sample it was inverted from: (the edge's place in the face loop, the
    /// sample's index in the edge's own `samples`). `None` for a point routed along a singular
    /// line or closing the loop; empty for a loop not made from edges.
    pub sources: Vec<Option<(usize, usize)>>,
}

impl Part {
    /// The face's outer loop (`BRepTools::OuterWire`): the first loop, replaced by any later loop
    /// whose parameter-space box contains the current one's (a later tie wins).
    pub fn outer_loop(&self, face: usize) -> Option<usize> {
        self.loop_placement(face).map(|(outer, _)| outer)
    }

    /// The distinct edges of the face's outer loop (`outer_wire().edges()`).
    pub fn outer_edges(&self, face: usize) -> Vec<usize> {
        let Some(outer) = self.outer_loop(face) else {
            return Vec::new();
        };
        let mut edges: Vec<usize> = self.faces[face].loops[outer]
            .edges
            .iter()
            .map(|e| e.0)
            .collect();
        edges.sort_unstable();
        edges.dedup();
        edges
    }

    /// The outer loop and, per loop, the shift (a whole number of periods) that places it in one
    /// parameter period with the others. Loops are first centred in `[0, 2π)` — where
    /// OpenCascade's pcurves sit — to choose the outer loop; every other loop is then moved to
    /// the period nearest the outer loop's centre, so a hole far round a partial face from the
    /// face's first sample still lands inside it.
    pub(super) fn loop_placement(&self, face: usize) -> Option<(usize, Vec<(f64, f64)>)> {
        self.place_loops(face, None)
    }

    pub(super) fn place_loops(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
    ) -> Option<(usize, Vec<(f64, f64)>)> {
        let loops = self.loops_on(face, boundary)?;
        if loops.is_empty() {
            return None;
        }
        let (pu, pv) = self.faces[face].surface.periodic();
        let boxes: Vec<[f64; 4]> = loops
            .iter()
            .map(|lp| {
                lp.points.iter().fold(
                    [
                        f64::INFINITY,
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                        f64::NEG_INFINITY,
                    ],
                    |b, &(u, v)| [b[0].min(u), b[1].max(u), b[2].min(v), b[3].max(v)],
                )
            })
            .collect();
        let centre = |b: &[f64; 4]| (0.5 * (b[0] + b[1]), 0.5 * (b[2] + b[3]));
        let first: Vec<(f64, f64)> = boxes
            .iter()
            .map(|b| {
                let c = centre(b);
                (into_period(c.0, pu), into_period(c.1, pv))
            })
            .collect();
        let placed = |i: usize| {
            let b = boxes[i];
            [
                b[0] + first[i].0,
                b[1] + first[i].0,
                b[2] + first[i].1,
                b[3] + first[i].1,
            ]
        };
        // An outer loop cannot enclose a wider contractible loop in the same
        // chart. Some STEP writers label a small circular hole FACE_OUTER_BOUND.
        // A winding loop instead delimits one side of a periodic strip.
        let declared = boundary.and_then(|_| self.outer_bounds.get(&face).copied());
        let outer = (0..loops.len()).fold(declared.unwrap_or(0), |outer, i| {
            let (o, c) = (placed(outer), placed(i));
            let encloses = c[0] <= o[0] && c[1] >= o[1] && c[2] <= o[2] && c[3] >= o[3];
            if outer == i || !encloses {
                return outer;
            }
            if declared == Some(outer)
                && (loops[outer].winds_u
                    || loops[outer].winds_v
                    || loops[i].winds_u
                    || loops[i].winds_v
                    || c == o)
            {
                return outer;
            }
            i
        });
        let mut anchor = centre(&placed(outer));
        // A seamless torus band can wind round either parameter. Its other coordinate
        // lies on the face's side of the outer loop, which need not be the nearest turn
        // (a band can cover more than half a period).
        let band = |along_v: bool| -> Vec<Option<f64>> {
            let winds = |lp: &UvLoop| if along_v { lp.winds_v } else { lp.winds_u };
            let coord = |p: (f64, f64)| if along_v { p.0 } else { p.1 };
            (0..loops.len())
                .map(|i| {
                    if i == outer || !(pu && pv && winds(&loops[outer]) && winds(&loops[i])) {
                        return None;
                    }
                    let lp = &loops[outer].points;
                    let rising = if along_v {
                        lp.last()?.1 > lp.first()?.1
                    } else {
                        lp.last()?.0 > lp.first()?.0
                    };
                    let left = rising != self.faces[face].reversed;
                    let side = if left == along_v { -1.0 } else { 1.0 };
                    let (from, x) = (coord(anchor), coord(centre(&boxes[i])));
                    Some(from + side * ((x - from) * side).rem_euclid(TAU) - x)
                })
                .collect()
        };
        let (band_u, band_v) = (band(true), band(false));
        if let Some(i) = band_u.iter().position(Option::is_some) {
            anchor.0 = 0.5 * (anchor.0 + centre(&boxes[i]).0 + band_u[i].unwrap_or(0.0));
        }
        if let Some(i) = band_v.iter().position(Option::is_some) {
            anchor.1 = 0.5 * (anchor.1 + centre(&boxes[i]).1 + band_v[i].unwrap_or(0.0));
        }
        let shifts = (0..loops.len())
            .map(|i| {
                if i == outer {
                    return first[i];
                }
                let c = centre(&boxes[i]);
                let su = if let Some(su) = band_u[i] {
                    su
                } else if pu {
                    geom::nearest_turn(c.0, anchor.0) - c.0
                } else {
                    0.0
                };
                let sv = if let Some(sv) = band_v[i] {
                    sv
                } else if pv {
                    geom::nearest_turn(c.1, anchor.1) - c.1
                } else {
                    0.0
                };
                (su, sv)
            })
            .collect();
        Some((outer, shifts))
    }

    /// build123d's `Face.center()`: the area centroid of a planar face, `None` where
    /// [`Part::face_moments`] is; otherwise the surface point at the middle of the face's
    /// parameter range.
    pub fn face_centre(&self, face: usize) -> Option<V3> {
        let surface = &self.faces[face].surface;
        if matches!(surface, Surface::Plane { .. }) {
            return self.face_moments(face).map(|m| m.centroid);
        }
        let (u0, u1, v0, v1) = self.uv_bounds(face)?;
        Some(surface.value(0.5 * (u0 + u1), 0.5 * (v0 + v1)))
    }

    /// A point to look for the face at: its centre, or where holes that overlap leave a flat face
    /// without one, the centre recognition reads. That one is not a measurement: only for
    /// callers that check the point is on the face.
    pub(crate) fn centre_to_try(&self, face: usize) -> Option<V3> {
        self.face_centre(face)
            .or_else(|| self.recognition_part().face_centre(face))
    }

    /// The face's trimmed region in parameter space.
    pub fn domain(&self, face: usize) -> Option<&FaceDomain> {
        self.domain_on(face, None)
    }

    /// Opposite uses of a seam can project to the same line. For crossings
    /// and placement use the whole rectangle proved by mass (#786), without
    /// changing the loop ranges used to size a mesh.
    pub(crate) fn classification_domain(&self, face: usize) -> Option<&FaceDomain> {
        self.cache[face]
            .closed_domain
            .get_or_init(|| {
                let (u0, u1, v0, v1) = self.closed_spline(face)?.domain();
                Some(Box::new(FaceDomain {
                    u_range: (u0, u1),
                    v_range: (v0, v1),
                    whole: true,
                    ..FaceDomain::new(&[], (false, false))
                }))
            })
            .as_deref()
            .or_else(|| self.held_domain(face))
    }

    /// [`Self::domain`], but beside a pole or apex with each edge followed round it: for what the
    /// face holds and how far it goes, not for its area or mesh.
    pub(crate) fn held_domain(&self, face: usize) -> Option<&FaceDomain> {
        self.cache[face]
            .followed_domain
            .get_or_init(|| {
                let followed = self.followed_domain(face);
                followed.or_else(|| self.turned_domain(face)).map(Box::new)
            })
            .as_deref()
            .or_else(|| self.domain(face))
    }

    /// The ranges to look for the region of [`Self::held_domain`] in: a turned face's own where its
    /// seam tells the region. [`Self::uv_bounds`] come from the outline, and can miss such a face.
    pub(crate) fn held_bounds(&self, face: usize) -> Option<(f64, f64, f64, f64)> {
        if !self.read_from_seam(face) {
            return self.uv_bounds(face);
        }
        let domain = self.held_domain(face)?;
        let ((u0, u1), (v0, v1)) = (domain.u_range(), domain.v_range());
        Some((u0, u1, v0, v1))
    }

    /// What bounds the region of [`Self::classification_domain`], from the same reading: each step of the
    /// outline, closed, or what its own seam leaves a turned face.
    pub(crate) fn held_outline(&self, face: usize) -> Option<Vec<[(f64, f64); 2]>> {
        if let Some(turned) = self.held_domain(face).and_then(|d| d.turned.as_ref()) {
            return Some(turned.bounds());
        }
        let mut out = Vec::new();
        for lp in self.uv_loops(face)? {
            out.extend(lp.points.windows(2).map(|w| [w[0], w[1]]));
            if let (Some(&a), Some(&b)) = (lp.points.last(), lp.points.first())
                && a != b
            {
                out.push([a, b]);
            }
        }
        Some(out)
    }

    /// Whether [`Self::held_domain`] is a turned face's own region, told by its seam.
    pub(crate) fn read_from_seam(&self, face: usize) -> bool {
        self.held_domain(face).is_some_and(|d| d.turned.is_some())
    }

    /// The region of a ball's, cone's or torus's face whose boundary passes beside a pole or apex,
    /// with each edge followed round it on its own curve (#981). Only to tell which points the
    /// face holds: area, bounds and mesh read [`Self::uv_loops`], which has its samples alone.
    fn followed_loops(&self, face: usize) -> Option<Vec<UvLoop>> {
        let surface = &self.faces[face].surface;
        if !matches!(
            surface,
            Surface::Sphere { .. } | Surface::Cone { .. } | Surface::Torus { .. }
        ) || self.whole_sphere(face)
            || self.seam_sphere(face)
            || self.sphere_zone(face).is_some()
            || self.seam_between_poles(face).is_some()
        {
            return None;
        }
        let loops = self.uv_loops(face)?;
        // Beside a pole the outline has points of its own, or long steps between its samples.
        let swings = |lp: &UvLoop| {
            lp.sources.iter().any(Option::is_none)
                || lp.points.windows(2).any(|w| turn(w[0], w[1]) > STEP)
        };
        if loops.iter().any(|lp| lp.winds_v) || !loops.iter().any(swings) {
            return None;
        }
        let ends = self.face_edges(face).into_iter().flat_map(|e| {
            let edge = &self.edges[e];
            [edge.start, edge.end]
        });
        let on = |p: V3| {
            let at = surface
                .parameters(p, None)
                .map(|(u, v)| surface.value(u, v));
            at.is_some_and(|q| geom::dist(p, q) <= FOLLOWED_STRAY)
        };
        let strays = self.edge_deviation(face).iter();
        if strays.into_iter().any(|&(_, stray)| stray > FOLLOWED_STRAY) || !ends.into_iter().all(on)
        {
            return None;
        }
        self.compute_uv_loops(face, None, None, true)
    }

    /// The region inside [`Self::followed_loops`], or outside on a ball that is the rest of them.
    fn followed_domain(&self, face: usize) -> Option<FaceDomain> {
        let followed = self.followed_loops(face)?;
        let f = &self.faces[face];
        Some(if self.is_rest_of_ball(face, 1) {
            self.rest_of_ball(face, &followed)
        } else {
            FaceDomain::new(&followed, f.surface.periodic())
        })
    }

    /// Whether the ball's face was settled as what its outline leaves, and is a ball still: a part can
    /// be changed after it was read.
    fn is_rest_of_ball(&self, face: usize, outline: usize) -> bool {
        let f = &self.faces[face];
        f.rest_of_ball[outline] && matches!(f.surface, Surface::Sphere { .. })
    }

    /// What the outlines *loops* leave of a ball.
    fn rest_of_ball(&self, face: usize, loops: &[UvLoop]) -> FaceDomain {
        // By parity the ball's two pole lines turn every place over.
        let line = |v: f64| UvLoop {
            points: periodic_line(0.0, TAU, v),
            anchors: Vec::new(),
            winds_u: false,
            winds_v: false,
            sources: Vec::new(),
        };
        let mut all = loops.to_vec();
        all.extend([line(-PI / 2.0), line(PI / 2.0)]);
        FaceDomain::new(&all, self.faces[face].surface.periodic())
    }

    /// The part with every ball's face settled that is what its outline leaves of the ball (#933).
    /// Once, when a file is read: the area it takes can lead through the faces around, which may ask
    /// for the ball's region themselves. Until then every ball is read from its outline alone.
    pub(crate) fn settle_balls(mut self) -> Self {
        let ball = |&face: &usize| matches!(self.faces[face].surface, Surface::Sphere { .. });
        if !(0..self.faces.len()).any(|face| ball(&face)) {
            return self;
        }
        // Asked of a copy: nothing measured here may outlast a change to the part.
        let asked = self.fresh_copy();
        let rest: Vec<(usize, [bool; 2])> = (0..self.faces.len())
            .filter(ball)
            .map(|face| {
                let is_rest = |loops: Option<&[UvLoop]>| {
                    loops.is_some_and(|loops| asked.ball_is_the_rest(face, loops))
                };
                let followed = asked.followed_loops(face);
                (
                    face,
                    [is_rest(asked.uv_loops(face)), is_rest(followed.as_deref())],
                )
            })
            .filter(|&(_, rest)| rest != [false; 2])
            .collect();
        if rest.is_empty() {
            return self;
        }
        for (face, rest) in rest {
            self.faces[face].rest_of_ball = rest;
        }
        // What was measured before was measured on the other piece.
        self.fresh_copy()
    }

    /// Whether a ball's face without a seam is what its outline leaves of the ball, not what lies
    /// inside it: the outline alone encloses the piece cut away where it doesn't part the ball's
    /// poles. The face's area tells, which its edges and sense give and never its own region. Where
    /// the two pieces are alike within [`SHARE`], the outline's direction does.
    fn ball_is_the_rest(&self, face: usize, loops: &[UvLoop]) -> bool {
        let f = &self.faces[face];
        let Surface::Sphere { radius, .. } = f.surface else {
            return false;
        };
        let edges = || f.loops.iter().flat_map(|lp| &lp.edges);
        if loops.len() != f.loops.len()
            || edges().next().is_none()
            || edges().any(|&(e, _)| edges().filter(|&&(other, _)| other == e).count() > 1)
        {
            return false;
        }
        // An outline is followed in steps of far less than a turn. What isn't a number, or leaps, is no
        // outline to add up.
        let mut steps = loops.iter().flat_map(|lp| lp.points.windows(2));
        if !steps.all(|w| {
            let numbers = [w[0].0, w[0].1, w[1].0, w[1].1];
            numbers.iter().all(|x| x.is_finite()) && (w[1].0 - w[0].0).abs() <= 2.0 * TAU
        }) {
            return false;
        }
        let inside = share_of_ball(loops);
        let other = |right: f64| (inside - right).abs() > (1.0 - inside - right).abs();
        // First without the area, which costs far more: the outline's own, with its direction. A
        // point at a pole, a loop without an edge, has none.
        let round: f64 = loops
            .iter()
            .zip(&f.loops)
            .filter(|(_, own)| !own.edges.is_empty())
            .flat_map(|(lp, _)| lp.points.windows(2))
            .map(|w| (w[1].0 - w[0].0) * 0.5 * (w[0].1.sin() + w[1].1.sin()))
            .sum();
        let left = -round / (2.0 * TAU);
        let alike = |right: f64| (2.0 * right - 1.0).abs() <= 2.0 * SHARE;
        let left = if f.reversed { -left } else { left }.rem_euclid(1.0);
        if !alike(left) && !other(left) {
            return false;
        }
        let Some([area, ..]) = self.raw_face_terms(face) else {
            return false;
        };
        let right = area.abs() / (4.0 * PI * radius * radius);
        let rest = if alike(right) {
            beside_the_outline(loops, f.reversed) == Some(false)
        } else {
            other(right)
        };
        // Last, for it costs the most: whether the faces around bear the area out.
        rest && self.face_mass(face).is_some()
    }

    /// The region of a turned spline face that its own seam tells ([`crate::turned`]).
    fn turned_domain(&self, face: usize) -> Option<FaceDomain> {
        let turned = self.turned_face(face)?;
        let Surface::Freeform { surface, .. } = &self.faces[face].surface else {
            return None;
        };
        // The range its edges give can miss a part of the face, or be a rim alone.
        let (u0, u1, v0, v1) = surface.domain();
        let (u_range, v_range) = turned.ranges(((u0, u1), (v0, v1)));
        Some(FaceDomain {
            u_range,
            v_range,
            turned: Some(turned),
            ..FaceDomain::new(self.uv_loops(face)?, (false, false))
        })
    }

    pub(super) fn domain_on<'a>(
        &'a self,
        face: usize,
        boundary: Option<&'a DeclaredBoundary>,
    ) -> Option<&'a FaceDomain> {
        let cache = boundary.map_or(&self.cache[face].domain, |b| &b.domain);
        cache
            .get_or_init(|| {
                let f = &self.faces[face];
                // A seam to an interior pole closes along a full turn when
                // the carrier continues past the tip. Use the same strip as
                // the integral so containment probes stay on the cap.
                if boundary.is_none()
                    && let Surface::Freeform { surface, .. } = &f.surface
                    && let Some((range, _)) = self.spline_cap(face)
                    && range[0] > surface.domain().2
                    && range[1] < surface.domain().3
                {
                    let (u0, u1, _, _) = surface.domain();
                    let rims = range.map(|v| UvLoop {
                        points: periodic_line(0., TAU, v),
                        anchors: Vec::new(),
                        winds_u: false,
                        winds_v: false,
                        sources: Vec::new(),
                    });
                    return Some(FaceDomain::scaled(
                        &rims,
                        (true, false),
                        [(u0, TAU / (u1 - u0)), (0., 1.)],
                    ));
                }
                if self.whole_sphere(face) || self.seam_sphere(face) {
                    // The band between the two pole lines, as a sphere zone between circles is.
                    let pole = |v: f64| UvLoop {
                        points: periodic_line(0.0, TAU, v),
                        anchors: Vec::new(),
                        winds_u: false,
                        winds_v: false,
                        sources: Vec::new(),
                    };
                    let mut band =
                        FaceDomain::new(&[pole(-PI / 2.0), pole(PI / 2.0)], f.surface.periodic());
                    band.whole = true;
                    return Some(band);
                }
                if matches!(f.surface, Surface::Torus { .. })
                    && let Some(pole) = self.seam_between_poles(face)
                {
                    // The band between the two pole lines.
                    let line = |v: f64| UvLoop {
                        points: periodic_line(0.0, TAU, v),
                        anchors: Vec::new(),
                        winds_u: false,
                        winds_v: false,
                        sources: Vec::new(),
                    };
                    let band = [line(-pole), line(pole)];
                    return Some(FaceDomain::new(&band, f.surface.periodic()));
                }
                if let Some((a, b)) = self.sphere_zone(face) {
                    // Two latitude circles bound the zone between them: the two caps beyond
                    // them are not one connected face.
                    let line = |v: f64| UvLoop {
                        points: periodic_line(0.0, TAU, v),
                        anchors: Vec::new(),
                        winds_u: false,
                        winds_v: false,
                        sources: Vec::new(),
                    };
                    return Some(FaceDomain::new(&[line(a), line(b)], f.surface.periodic()));
                }
                let loops = self.loops_on(face, boundary)?;
                let spans = self.face_closed_spans(face);
                let Some(surface) = f.surface.chart() else {
                    let (pu, pv) = f.surface.periodic();
                    if pu && pv && loops.iter().any(|lp| lp.winds_u || lp.winds_v) {
                        // Containment and Green's theorem must read the same side of a
                        // seamless band, including one crossing the other parameter's seam.
                        let (_, shifts) = self.place_loops(face, boundary)?;
                        let placed: Vec<UvLoop> = loops
                            .iter()
                            .zip(shifts)
                            .map(|(lp, shift)| {
                                let mut lp = lp.clone();
                                for p in &mut lp.points {
                                    p.0 += shift.0;
                                    p.1 += shift.1;
                                }
                                lp
                            })
                            .collect();
                        return Some(FaceDomain::new(&placed, (pu, pv)));
                    }
                    if boundary.is_none() && self.is_rest_of_ball(face, 0) {
                        return Some(self.rest_of_ball(face, loops));
                    }
                    return Some(FaceDomain::new(loops, (pu, pv)));
                };
                // A closed B-spline surface (which the reader does not mark periodic) whose face
                // boundary crosses the surface's seam (a face's own seam need not lie on it)
                // jumps by the span there: such a direction is read as turning once round the
                // span, its loops unwrapped across the seam.
                let jumps = |pick: fn(&(f64, f64)) -> f64, span: f64| {
                    span.is_finite()
                        && loops.iter().any(|lp| {
                            lp.points
                                .windows(2)
                                .any(|w| (pick(&w[1]) - pick(&w[0])).abs() > 0.5 * span)
                        })
                };
                let closed = (jumps(|p| p.0, spans.0), jumps(|p| p.1, spans.1));
                if !closed.0 && !closed.1 {
                    return Some(FaceDomain::new(loops, f.surface.periodic()));
                }
                let (u0, _, v0, _) = surface.domain();
                let read = |start: f64, span: f64, closed: bool| {
                    if closed {
                        (start, TAU / span)
                    } else {
                        (0.0, 1.0)
                    }
                };
                let scale = [read(u0, spans.0, closed.0), read(v0, spans.1, closed.1)];
                let turned: Vec<UvLoop> = loops
                    .iter()
                    .map(|lp| {
                        let mut points: Vec<(f64, f64)> = Vec::with_capacity(lp.points.len());
                        for &(u, v) in &lp.points {
                            let (mut u, mut v) =
                                ((u - scale[0].0) * scale[0].1, (v - scale[1].0) * scale[1].1);
                            if let Some(&(lu, lv)) = points.last() {
                                if closed.0 {
                                    u = geom::nearest_turn(u, lu);
                                }
                                if closed.1 {
                                    v = geom::nearest_turn(v, lv);
                                }
                            }
                            points.push((u, v));
                        }
                        UvLoop {
                            points,
                            anchors: Vec::new(),
                            winds_u: false,
                            winds_v: false,
                            sources: Vec::new(),
                        }
                    })
                    .collect();
                let mut turned = turned;
                close_through_collapsed_side(&f.surface, closed, f.reversed, &mut turned);
                Some(FaceDomain::scaled(&turned, closed, scale))
            })
            .as_ref()
    }

    /// Whether the face's domain can be relied on to leave out what its boundary cuts away. It
    /// cannot yet in two cases (#858): [`FaceDomain::contains`] looks at no loop
    /// ([`FaceDomain::unread`]) though there is a hole, or an end short of the surface's; and on
    /// a surface closed both ways every loop is written with its face on the outside, where
    /// parity takes the inside.
    pub(crate) fn trims_read(&self, face: usize) -> bool {
        let f = &self.faces[face];
        let (Some(domain), Some(loops)) = (self.classification_domain(face), self.uv_loops(face))
        else {
            return false;
        };
        if domain.whole {
            return true;
        }
        let (su, sv) = match f.surface.chart() {
            Some(_) => self.face_closed_spans(face),
            None => {
                let (u, v) = f.surface.periodic();
                let turn = |closed: bool| if closed { TAU } else { f64::INFINITY };
                (turn(u), turn(v))
            }
        };
        if domain.unread() {
            let ends = f.surface.chart().is_none_or(|surface| {
                let ((u0, u1, ..), (lo, hi)) = (surface.domain(), domain.u_range());
                let slack = 1e-9 * (u1 - u0);
                su.is_finite() || (lo <= u0 + slack && hi >= u1 - slack)
            });
            // A hole goes round neither way.
            let round = |lp: &UvLoop| {
                let wide = |pick: fn(&(f64, f64)) -> f64, turn: f64| {
                    let (lo, hi) = range(lp.points.iter(), pick);
                    hi - lo > 0.5 * turn
                };
                wide(|p| p.0, su) || wide(|p| p.1, sv)
            };
            return ends && loops.iter().all(round);
        }
        if !su.is_finite() || !sv.is_finite() {
            return true;
        }
        !loops.iter().all(|lp| {
            // Twice the area the loop runs round, in turns, each step taken the short way.
            let ((mut u, mut v), mut area) = ((0.0, 0.0), 0.0);
            for w in lp.points.windows(2) {
                let step = |a: f64, b: f64, turn: f64| (b - a) / turn - ((b - a) / turn).round();
                let (du, dv) = (step(w[0].0, w[1].0, su), step(w[0].1, w[1].1, sv));
                area += u * dv - v * du;
                (u, v) = (u + du, v + dv);
            }
            u.abs().max(v.abs()) < 0.5 && (area > 0.0) == f.reversed
        })
    }

    /// The latitudes of a sphere face bounded by two whole circles about its axis and nothing
    /// else, a zone (#609 review: its loops' parameter-space reading put the two caps on the
    /// face instead).
    fn sphere_zone(&self, face: usize) -> Option<(f64, f64)> {
        let f = &self.faces[face];
        let Surface::Sphere { frame, .. } = &f.surface else {
            return None;
        };
        let [first, second] = f.loops.as_slice() else {
            return None;
        };
        let latitude = |lp: &Loop| {
            let &[(e, _)] = lp.edges.as_slice() else {
                return None;
            };
            let edge = &self.edges[e];
            let geom::Curve::Circle { frame: c, .. } = &edge.curve else {
                return None;
            };
            let off = geom::sub(c.origin, frame.origin);
            let on_axis = geom::norm(geom::cross(off, frame.z)) <= 1e-9 * (1.0 + geom::norm(off));
            (lp.vertex.is_none()
                && edge.is_closed()
                && geom::norm(geom::cross(c.z, frame.z)) <= 1e-9
                && on_axis)
                .then(|| f.surface.parameters(edge.start, None).map(|(_, v)| v))
                .flatten()
        };
        let (a, b) = (latitude(first)?, latitude(second)?);
        ((a - b).abs() > 1e-9).then(|| (a.min(b), a.max(b)))
    }

    /// A sphere bounded by one seam edge alone, used once each way (a meridian from pole to
    /// pole, as a ball's face is written), is the whole sphere too: the seam's two uses lie on
    /// the same turn of u, so as a parameter-space loop they bound nothing (#609).
    fn seam_sphere(&self, face: usize) -> bool {
        let f = &self.faces[face];
        matches!(f.surface, Surface::Sphere { .. })
            && f.loops.len() == 1
            && matches!(f.loops[0].edges.as_slice(), &[(a, fa), (b, fb)] if a == b && fa != fb)
    }

    /// A sphere bounded only by vertex loops at its poles is the whole sphere (OpenCascade adds
    /// the missing seam on import and ranges it over every u and v).
    pub(super) fn whole_sphere(&self, face: usize) -> bool {
        let f = &self.faces[face];
        matches!(f.surface, Surface::Sphere { .. })
            && !f.loops.is_empty()
            && f.loops.iter().all(|lp| lp.vertex.is_some())
    }

    /// The v of the upper pole, minus that of the lower, of a face that is all of its surface: a
    /// sphere, or a spindle torus's outer sheet (the lemon where major < 0), bounded only by a
    /// seam that runs from pole to pole and back. An open edge used so ends at the poles, however
    /// few decimals the file has: nothing else closes the face.
    fn seam_between_poles(&self, face: usize) -> Option<f64> {
        let f = &self.faces[face];
        let [lp] = f.loops.as_slice() else {
            return None;
        };
        let &[(a, fa), (b, fb)] = lp.edges.as_slice() else {
            return None;
        };
        let (frame, pole, height) = match f.surface {
            Surface::Sphere { frame, radius } => (frame, PI / 2.0, radius),
            Surface::Torus {
                frame,
                major,
                minor,
            } if minor > major.abs() => (
                frame,
                (-major / minor).acos(),
                ((minor - major) * (minor + major)).sqrt(),
            ),
            _ => return None,
        };
        let edge = &self.edges[a];
        let ends = [edge.start, edge.end].map(|p| frame.to_local(p));
        let close = |p: V3, z: f64| geom::dist(p, [0.0, 0.0, z]) < 1e-3 * height;
        (a == b
            && fa != fb
            && (close(ends[0], height) && close(ends[1], -height)
                || close(ends[0], -height) && close(ends[1], height)))
        .then_some(pole)
    }

    /// Each loop as a closed polyline in (u, v), with periodic parameters unwrapped so each
    /// polyline is continuous. A loop around a periodic direction ends one period away from where
    /// it began.
    pub fn uv_loops(&self, face: usize) -> Option<&[UvLoop]> {
        self.loops_on(face, None)
    }

    pub(super) fn loops_on<'a>(
        &'a self,
        face: usize,
        boundary: Option<&'a DeclaredBoundary>,
    ) -> Option<&'a [UvLoop]> {
        let cache = boundary.map_or(&self.cache[face].uv_loops, |b| &b.loops);
        cache
            .get_or_init(|| self.compute_uv_loops(face, boundary, None, false))
            .as_deref()
    }

    pub(super) fn mesh_uv_loops<'part: 'm, 'm>(
        &'part self,
        face: usize,
        selected: &dyn Fn(usize) -> Option<&'m crate::mesh::MeshEdge<'m>>,
    ) -> Option<std::borrow::Cow<'part, [UvLoop]>> {
        let mut key = Vec::new();
        for edge in self.face_edges(face) {
            if let Some(chosen) = selected(edge) {
                // Fine samples belong to this request. Their indices and UVs may
                // differ even when the set of selected topological edges is identical.
                if matches!(chosen.samples, std::borrow::Cow::Owned(_)) {
                    return self
                        .compute_uv_loops(face, None, Some(selected), false)
                        .map(std::borrow::Cow::Owned);
                }
                key.push(edge);
            }
        }
        let (cached_key, loops) = self.cache[face].mesh_loops.get_or_init(|| {
            (
                key.clone(),
                self.compute_uv_loops(face, None, Some(selected), false),
            )
        });
        if &key == cached_key {
            return loops.as_deref().map(std::borrow::Cow::Borrowed);
        }
        self.compute_uv_loops(face, None, Some(selected), false)
            .map(std::borrow::Cow::Owned)
    }

    fn compute_uv_loops<'a>(
        &'a self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        mesh: Option<&dyn Fn(usize) -> Option<&'a crate::mesh::MeshEdge<'a>>>,
        follow: bool,
    ) -> Option<Vec<UvLoop>> {
        let f = &self.faces[face];
        let (pu, pv) = f.surface.periodic();
        let mut loops = Vec::with_capacity(f.loops.len());
        let mesh_boundary = mesh.and_then(|_| self.mesh_declared_boundary(face));
        let checked_boundary = boundary.or(mesh_boundary);
        let selected = |edge| mesh.and_then(|mesh| mesh(edge));
        let sizes: Vec<usize> = if mesh.is_some() {
            f.loops
                .iter()
                .map(|lp| {
                    lp.edges
                        .iter()
                        .map(|&(edge, _)| {
                            selected(edge)
                                .map_or(self.edges[edge].samples.len(), |s| s.samples.points.len())
                        })
                        .sum()
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut crossings = checked_boundary
            .and_then(|b| TrimCrossings::new(&f.surface, b, mesh.is_some(), sizes.iter().sum()));
        let inverse = crate::mass::SurfaceInversion::new(&f.surface, mesh.is_some());
        let tolerance = self.file_uncertainty().unwrap_or(0.).max(0.) + geom::COORD_FLOOR;
        // A seed beside a closed spline's seam can clamp at the wrong end of
        // the chart. Check the opposite end for shared mesh points and for
        // loops beside a pole: a whole rim can otherwise slide up the seam
        // to the pole, losing the turn that selects the cap's integral (#830).
        let collapsed = self.face_collapsed_sides(face);
        let seam_spans = (mesh.is_some() || collapsed != (None, None))
            .then_some(())
            .filter(|_| f.surface.chart().is_some())
            .map(|_| self.face_closed_spans(face))
            .filter(|(u, v)| u.is_finite() || v.is_finite());
        for (li, lp) in f.loops.iter().enumerate() {
            if let Some(apex) = lp.vertex {
                // A degenerate loop: the whole periodic u line at the apex's v (one entry per
                // face loop either way, so loop indices agree with the face's).
                let (u, v) = f.surface.parameters(apex, None)?;
                let points = if pu {
                    periodic_line(0.0, TAU, v)
                } else {
                    vec![(u, v)]
                };
                loops.push(UvLoop {
                    points,
                    anchors: Vec::new(),
                    winds_u: false,
                    winds_v: false,
                    sources: Vec::new(),
                });
                continue;
            }
            let capacity = sizes.get(li).copied().unwrap_or(0);
            let mut raw: Vec<(f64, f64)> = Vec::with_capacity(capacity);
            // Only freeform charts need spatial samples for seam retries or
            // collapsed-side routing. Analytic inverses ignore their hints.
            let mut points = f
                .surface
                .chart()
                .is_some()
                .then(|| Vec::with_capacity(capacity));
            let mut firsts = Vec::with_capacity(lp.edges.len());
            let mut origin: Vec<Option<(usize, usize)>> = Vec::with_capacity(capacity);
            // A point on a B-spline side collapsed to a point has its parameter along the side
            // wherever its own seed left it: followed on from, it would start the next sample's
            // inversion anywhere along that side, where the surface's derivative along it
            // vanishes and the search can stall on the side, far from the sample (cgb202 face
            // 1034's samples beside its apex stopped there 0.05 mm off). The next sample is
            // inverted from seeds beside the side instead (`beside_collapsed`).
            let on_collapsed = |q: (f64, f64)| {
                let on = |c: Option<f64>, x: f64| c.is_some_and(|c| (x - c).abs() <= 1e-9);
                on(collapsed.0, q.0) || on(collapsed.1, q.1)
            };
            let invert = |p: V3, hint: Option<(f64, f64)>| match hint {
                Some(q) if on_collapsed(q) => inverse.beside(p, collapsed),
                _ if let Some(spans) = seam_spans => match mesh {
                    Some(_) => inverse.foot(spans, p, hint),
                    None => inverse.past_seam(spans, p, hint, tolerance),
                },
                _ => inverse.parameters(p, hint),
            };
            let in_chart = |e, edge: &'a crate::mesh::MeshEdge<'a>| {
                let trim = if edge.face == face {
                    edge.trim
                } else {
                    let receiving = mesh_boundary?.edges.get(&e)?;
                    if receiving.interval != edge.trim.interval {
                        return None;
                    }
                    receiving
                };
                (!trim.is_transferred()).then_some(trim)
            };
            for (place, &(e, forward)) in lp.edges.iter().enumerate() {
                firsts.push(raw.len());
                let shared = selected(e);
                let samples = shared.map_or(self.edges[e].samples.as_slice(), |edge| {
                    edge.samples.points.as_slice()
                });
                let n = samples.len();
                let local =
                    shared.and_then(|edge| Some((in_chart(e, edge)?, edge.samples.as_ref())));
                let trim = match (local, boundary.and_then(|b| b.edges.get(&e))) {
                    (Some(local), _) => Some(local),
                    (_, Some(trim)) => Some((trim, trim.samples(&f.surface, &self.edges[e])?)),
                    _ => None,
                };
                if let Some((trim, own)) = trim {
                    let native_uv = shared
                        .filter(|edge| edge.face == face)
                        .and(own.native_uv.as_deref());
                    let mut j = 0;
                    while j < own.ts.len() {
                        if j == 1
                            && points.is_none()
                            && let Some(uv) = native_uv
                            && append_native_interior(
                                uv,
                                &own.ts,
                                trim.interval,
                                forward,
                                place,
                                &mut raw,
                                &mut origin,
                            )
                        {
                            j = own.ts.len() - 1;
                            continue;
                        }
                        let k = if forward { j } else { own.ts.len() - 1 - j };
                        let t = own.ts[k];
                        let sampled_uv = native_uv.and_then(|uvs| uvs.get(k)).copied();
                        let (u, v) = sampled_uv.unwrap_or_else(|| trim.surface_uv(&f.surface, t));
                        // Coedges meet at one STEP vertex. At a regular endpoint
                        // of a periodic face, independently rounded pcurves may
                        // straddle a winding ray through the seam. Map the shared
                        // vertex once per coedge, keeping its branch of the period.
                        // A singularity still needs the pcurve's own longitude.
                        let is_end = t == trim.interval.0 || t == trim.interval.1;
                        let (uv, point) = if (mesh.is_some() || pu || pv)
                            && is_end
                            && !on_collapsed((u, v))
                            && f.surface.singular_v(v).is_none()
                        {
                            let edge = &self.edges[e];
                            let point = if t == trim.interval.0 {
                                edge.start
                            } else {
                                edge.end
                            };
                            let uv = if mesh.is_some() {
                                invert(point, Some((u, v)))
                            } else {
                                f.surface.parameters(point, Some((u, v)))
                            }?;
                            (
                                (
                                    if pu {
                                        geom::nearest_turn(uv.0, u)
                                    } else {
                                        uv.0
                                    },
                                    if pv {
                                        geom::nearest_turn(uv.1, v)
                                    } else {
                                        uv.1
                                    },
                                ),
                                Some(point),
                            )
                        } else {
                            (
                                (u, v),
                                points.as_ref().map(|_| {
                                    if sampled_uv.is_some() && !is_end {
                                        own.points[k]
                                    } else {
                                        f.surface.value(u, v)
                                    }
                                }),
                            )
                        };
                        raw.push(uv);
                        if let (Some(points), Some(point)) = (&mut points, point) {
                            points.push(point);
                        }
                        let sample = if mesh.is_some() {
                            Some(k)
                        } else if t == trim.interval.0 {
                            Some(0)
                        } else if t == trim.interval.1 {
                            n.checked_sub(1)
                        } else {
                            None
                        };
                        origin.push(sample.map(|k| (place, k)));
                        j += 1;
                    }
                    continue;
                }
                origin.extend((0..n).map(|k| Some((place, if forward { k } else { n - 1 - k }))));
                if mesh.is_some()
                    && append_analytic_parameters(&f.surface, samples, forward, &mut raw)
                {
                    continue;
                }
                let ordered: Box<dyn Iterator<Item = &V3>> = if forward {
                    Box::new(samples.iter())
                } else {
                    Box::new(samples.iter().rev())
                };
                for p in ordered {
                    raw.push(invert(*p, raw.last().copied())?);
                    if let Some(points) = &mut points {
                        points.push(*p);
                    }
                }
            }
            if let Some(check) = &mut crossings {
                let ends = firsts.iter().copied().skip(1).chain([raw.len()]);
                for ((&(edge, forward), &start), end) in lp.edges.iter().zip(&firsts).zip(ends) {
                    check.add_edge(edge, forward, &raw[start..end]);
                }
            }
            // The loop's first samples are inverted with nothing to follow; on a closed B-spline
            // surface (not marked periodic) a seam point has two parameter values. Walk the start
            // again following on from the loop's end, until it agrees with the first pass.
            if boundary.is_none()
                && !pu
                && !pv
                && raw.len() > 2
                && let Some(points) = &points
            {
                let mut hint = raw[raw.len() - 1];
                for k in 0..raw.len() - 1 {
                    if origin[k].is_some_and(|(place, _)| {
                        let edge = lp.edges[place].0;
                        selected(edge).and_then(|s| in_chart(edge, s)).is_some()
                    }) {
                        break;
                    }
                    let again = invert(points[k], Some(hint))?;
                    let same = (again.0 - raw[k].0).abs() + (again.1 - raw[k].1).abs() < 1e-9;
                    raw[k] = again;
                    hint = again;
                    if same {
                        break;
                    }
                }
            }
            if let Some(points) = &points {
                route_collapsed_sides(&f.surface, collapsed, points, &mut raw);
            }
            let (raw, placed) = if matches!(
                f.surface,
                Surface::Sphere { .. } | Surface::Cone { .. } | Surface::Torus { .. }
            ) {
                let resolved =
                    follow && self.resolve_turns(face, lp, &mut raw, &mut origin, &mut firsts);
                let (raw, placed) = route_singular_points(&f.surface, raw, f.reversed, resolved);
                (raw, Some(placed))
            } else {
                // These carriers have no singular-v routing. Their existing
                // sample origins already are the identity placement map.
                (raw, None)
            };
            let mut pts = raw;
            let mut previous = None;
            for point in &mut pts {
                if let Some((lu, lv)) = previous {
                    if pu {
                        point.0 = geom::nearest_turn(point.0, lu);
                    }
                    if pv {
                        point.1 = geom::nearest_turn(point.1, lv);
                    }
                }
                previous = Some(*point);
            }
            let (winds_u, winds_v) = match (pts.first(), pts.last()) {
                (Some(a), Some(b)) => {
                    (pu && (b.0 - a.0).abs() > 1.0, pv && (b.1 - a.1).abs() > 1.0)
                }
                _ => (false, false),
            };
            if boundary.is_some()
                && !pu
                && !pv
                && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
                && first != last
                && let (Some(&(start, start_forward)), Some(&(end, end_forward))) =
                    (lp.edges.first(), lp.edges.last())
            {
                let (a, b) = self.edges[start].vertices;
                let (c, d) = self.edges[end].vertices;
                let first_vertex = if start_forward { a } else { b };
                let last_vertex = if end_forward { d } else { c };
                let (us, vs) = self.face_closed_spans(face);
                // An EDGE_LOOP joins its last coedge to the first at the same vertex.
                // Retain both declared ends; an omitted final chord can invert the
                // entire winding ray through a roundoff-sized gap. A closed spline
                // chart can reach the same vertex on different parameter branches.
                if first_vertex == last_vertex
                    && (last.0 - first.0).abs() < 0.5 * us
                    && (last.1 - first.1).abs() < 0.5 * vs
                    && !on_collapsed(first)
                    && !on_collapsed(last)
                {
                    pts.push(first);
                }
            }
            // A zone's two circles each run once round, the band between them (as its domain
            // reads it): closed through a pole, each would bound a cap instead (#623).
            if self.sphere_zone(face).is_none() {
                close_through_pole(&f.surface, &mut pts, f.reversed);
            }
            let (anchors, sources) = if let Some(placed) = placed {
                let ends: Vec<usize> = firsts
                    .iter()
                    .skip(1)
                    .copied()
                    .chain([placed.len()])
                    .collect();
                let anchors = firsts
                    .iter()
                    .zip(&ends)
                    .map(|(&a, &b)| {
                        (a..b)
                            .filter(|&k| k == a || placed[k - 1].is_none())
                            .filter_map(|k| placed[k])
                            .map(|p| pts[p])
                            .collect()
                    })
                    .collect();
                let mut sources = vec![None; pts.len()];
                for (k, at) in placed.iter().enumerate() {
                    if let Some(i) = *at {
                        sources[i] = origin[k];
                    }
                }
                (anchors, sources)
            } else {
                let anchors = firsts
                    .iter()
                    .enumerate()
                    .map(|(i, &start)| {
                        let end = firsts.get(i + 1).copied().unwrap_or(origin.len());
                        if start < end {
                            vec![pts[start]]
                        } else {
                            Vec::new()
                        }
                    })
                    .collect();
                origin.resize(pts.len(), None);
                (anchors, origin)
            };
            loops.push(UvLoop {
                points: pts,
                anchors,
                winds_u,
                winds_v,
                sources,
            });
        }
        if let (Some(check), Some(boundary)) = (crossings, checked_boundary)
            && check.crosses(boundary, self, &f.surface, tolerance, mesh)
        {
            return None;
        }
        Some(loops)
    }

    /// Take more points from an edge where two of its samples lie far apart in angle round a pole
    /// or apex that it passes beside: the side it passes on is the curve's to tell, not the
    /// chord's, which can lie on the other (#981). Whether every such turn was followed; not so
    /// where an edge runs through the point itself, or as near as it strays from the surface.
    fn resolve_turns(
        &self,
        face: usize,
        lp: &Loop,
        raw: &mut Vec<(f64, f64)>,
        origin: &mut Vec<Option<(usize, usize)>>,
        firsts: &mut Vec<usize>,
    ) -> bool {
        let surface = &self.faces[face].surface;
        // All of the loop or nothing: with one turn left to guess, the rest is no better known.
        let (mut points, mut from, mut starts) = (raw.clone(), origin.clone(), firsts.clone());
        let ends = lp.edges.iter().flat_map(|&(e, _)| {
            let edge = &self.edges[e];
            [(e, edge.start), (e, edge.end)]
        });
        if !ends
            .into_iter()
            .all(|(e, p)| self.clear_of_pole(face, e, p) && !self.ends_at_pole(face, p))
        {
            return false;
        }
        let mut k = 0;
        while k + 1 < points.len() {
            k += 1;
            if turn(points[k - 1], points[k]) <= STEP {
                continue;
            }
            let (Some((place, i)), Some((other, j))) = (from[k - 1], from[k]) else {
                continue;
            };
            if place != other || i.abs_diff(j) != 1 {
                continue;
            }
            let (between, followed) = self.between_samples(face, lp.edges[place].0, i, j);
            if !followed {
                return false;
            }
            let n = between.len();
            let between = between.iter().filter_map(|&p| surface.parameters(p, None));
            points.splice(k..k, between.collect::<Vec<_>>());
            from.splice(k..k, std::iter::repeat_n(None, n));
            starts
                .iter_mut()
                .filter(|first| **first >= k)
                .for_each(|first| *first += n);
            k += n;
        }
        (*raw, *origin, *firsts) = (points, from, starts);
        true
    }

    /// Whether an edge that ends at *p* ends at a pole of *face*'s ball or an apex of its torus,
    /// though a file's few decimals leave it a little beside: there its angle is noise.
    fn ends_at_pole(&self, face: usize, p: V3) -> bool {
        let surface = &self.faces[face].surface;
        let (Surface::Sphere { radius: size, .. } | Surface::Torus { minor: size, .. }) = surface
        else {
            return false;
        };
        let Some((u, v)) = surface.parameters(p, None) else {
            return true;
        };
        surface
            .singular_v(v)
            .is_some_and(|pole| geom::dist(p, surface.value(u, pole)) < 2e-3 + 1e-3 * size)
    }

    /// Whether *p*, on edge *e*, lies further from *face*'s pole or apex than coordinates are
    /// trusted to and than the edge strays from the surface: its angle there means something.
    fn clear_of_pole(&self, face: usize, e: usize, p: V3) -> bool {
        let surface = &self.faces[face].surface;
        let Some((u, v)) = surface.parameters(p, None) else {
            return false;
        };
        surface.singular_v(v).is_none_or(|pole| {
            let deviations = self.edge_deviation(face).iter();
            let stray = deviations
                .filter(|d| d.0 == e)
                .fold(0.0, |s: f64, d| s.max(d.1));
            geom::dist(p, surface.value(u, pole)) > geom::COORD_FLOOR + 2.0 * stray
        })
    }

    /// Points of edge *e* between its samples *i* and *j*, next to each other, in that order: as
    /// many as it takes for each step round *face*'s axis to be small, and whether it was.
    pub(crate) fn between_samples(
        &self,
        face: usize,
        e: usize,
        i: usize,
        j: usize,
    ) -> (Vec<V3>, bool) {
        let surface = &self.faces[face].surface;
        let (edge, curve) = (&self.edges[e], &self.edges[e].curve);
        let at = |t: f64| {
            let p = curve.value(t);
            Some((t, p, surface.parameters(p, None)?))
        };
        let (t0, t1) = (
            curve.parameter(edge.samples[i]),
            curve.parameter(edge.samples[j]),
        );
        let t1 = curve
            .period()
            .map_or(t1, |period| t1 - ((t1 - t0) / period).round() * period);
        let (Some(first), Some(last)) = (at(t0), at(t1)) else {
            return (Vec::new(), false);
        };
        let (mut out, mut followed) = (Vec::new(), true);
        let mut stack = vec![(first, last, 0)];
        while let Some((a, b, depth)) = stack.pop() {
            if out.len() > MOST_POINTS {
                return (Vec::new(), false);
            }
            let small = turn(a.2, b.2) <= STEP;
            let middle = at(0.5 * (a.0 + b.0))
                .filter(|m| !small && depth < 48 && self.clear_of_pole(face, e, m.1));
            if let Some(m) = middle {
                stack.push((m, b, depth + 1));
                stack.push((a, m, depth + 1));
            } else {
                followed &= small;
                out.push(b.1);
            }
        }
        out.pop();
        (out, followed)
    }

    /// `BRepTools::UVBounds` — (u_first, u_last, v_first, v_last) of the face's trimmed range.
    ///
    /// A periodic direction the face closes around (a seam edge, or a loop that winds once
    /// round) spans exactly one period starting at the seam.
    pub fn uv_bounds(&self, face: usize) -> Option<(f64, f64, f64, f64)> {
        *self.cache[face]
            .uv_bounds
            .get_or_init(|| self.compute_uv_bounds(face))
    }

    fn compute_uv_bounds(&self, face: usize) -> Option<(f64, f64, f64, f64)> {
        let f = &self.faces[face];
        if self.whole_sphere(face) {
            return Some((0.0, TAU, -PI / 2.0, PI / 2.0));
        }
        if let Surface::Plane { frame } = f.surface {
            return self.plane_uv_bounds(face, frame);
        }
        if let Some(pole) = self.seam_between_poles(face) {
            // (The seam's own angle, a hair below a turn for rounding, is 0.)
            let start = self.seam_parameters(face).0.unwrap_or(0.0);
            let start = if start > TAU - 1e-6 { 0.0 } else { start };
            return Some((start, start + TAU, -pole, pole));
        }
        let periodic = f.surface.periodic();
        let (pu, pv) = periodic;
        let loops = self.uv_loops(face)?;
        let mut range = NO_RANGE;
        // Loops are placed in one period by `loop_placement`; whether a loop winds round a
        // periodic direction is read from its ends.
        let mut winds = (false, false);
        for lp in loops {
            let (Some(&first), Some(&last)) = (lp.points.first(), lp.points.last()) else {
                continue;
            };
            winds.0 |= pu && (last.0 - first.0).abs() > 1.0;
            winds.1 |= pv && (last.1 - first.1).abs() > 1.0;
        }
        let (_, shifts) = self.loop_placement(face)?;
        // Edge by edge, from the edges themselves: where the file gives an edge's pcurve, it
        // widens the range too (aligned to the edge's own samples to pick the period).
        for ((lp, uv), shift) in f.loops.iter().zip(loops).zip(&shifts) {
            if let Some(vertex) = lp.vertex {
                // A vertex loop at a pole or apex reaches that parameter line; its u is
                // meaningless there.
                let (u, v) = f.surface.parameters(vertex, None)?;
                match f.surface.singular_v(v) {
                    Some(line) => widen_v(&mut range, line),
                    None => widen(&mut range, (u + shift.0, v + shift.1)),
                }
                continue;
            }
            self.widen_by_loop_edges(f, lp, uv, *shift, periodic, &mut range)?;
            // A loop running once round a sphere is closed through a pole, which the face then
            // reaches (`close_through_pole`).
            if matches!(f.surface, Surface::Sphere { .. })
                && uv.winds_u
                && let Some(&(_, pole)) = uv.points.len().checked_sub(2).map(|k| &uv.points[k])
            {
                widen_v(&mut range, pole);
            }
        }
        let seam = self.seam_parameters(face);
        for (periodic, wound, lo, hi, seam_value) in
            [(pu, winds.0, 0, 1, seam.0), (pv, winds.1, 2, 3, seam.1)]
        {
            if !periodic {
                continue;
            }
            // (No edge told a range at all: a cap so thin that its whole seam lies at the pole.)
            let untold = range[lo] > range[hi];
            if wound || seam_value.is_some() || untold || range[hi] - range[lo] > TAU - 1e-9 {
                let start = seam_value.unwrap_or(0.0);
                range[lo] = start;
                range[hi] = start + TAU;
            }
        }
        Some((range[0], range[1], range[2], range[3]))
    }

    /// A plane's range is exactly its edges' extent in plane coordinates.
    fn plane_uv_bounds(&self, face: usize, frame: Frame) -> Option<(f64, f64, f64, f64)> {
        let mut range = NO_RANGE;
        for e in self.face_edges(face) {
            let ed = &self.edges[e];
            let interval =
                edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
            let ends = [ed.curve.value(interval.0), ed.curve.value(interval.1)];
            for p in
                ends.into_iter()
                    .chain(extremes_along(&ed.curve, interval, &[frame.x, frame.y]))
            {
                let l = frame.to_local(p);
                widen(&mut range, (l[0], l[1]));
            }
        }
        range[0]
            .is_finite()
            .then_some((range[0], range[1], range[2], range[3]))
    }

    /// Widens *range* by one loop of face *f*, edge by edge, from the edges' samples or, where
    /// the file gives them, their pcurves. *uv* is the loop unwrapped and *shift* its placement.
    fn widen_by_loop_edges(
        &self,
        f: &Face,
        lp: &Loop,
        uv: &UvLoop,
        shift: (f64, f64),
        periodic: (bool, bool),
        range: &mut [f64; 4],
    ) -> Option<()> {
        // Start this loop where its own unwrapped samples sit, in its placed period.
        let Some(&start) = uv.points.first() else {
            return Some(());
        };
        let mut last = (start.0 + shift.0, start.1 + shift.1);
        let (lu, lv) = (
            self::range(uv.points.iter(), |p| p.0),
            self::range(uv.points.iter(), |p| p.1),
        );
        let loop_centre = (0.5 * (lu.0 + lu.1) + shift.0, 0.5 * (lv.0 + lv.1) + shift.1);
        let collapsed = crate::mass::collapsed_sides(&f.surface);
        for &(e, forward) in &lp.edges {
            // A sphere's pcurves running into a pole turn in u where its 3D edges keep their
            // longitude: they do not size its range.
            let own: Vec<&Pcurve> = f
                .pcurves
                .iter()
                .filter(|(pe, _)| *pe == e && !matches!(f.surface, Surface::Sphere { .. }))
                .map(|(_, c)| c)
                .collect();
            let (mut pts, partial) =
                self.edge_uv_points(f, e, forward, periodic, collapsed, &mut last)?;
            for (u, v) in partial {
                if let Some(u) = u {
                    range[0] = range[0].min(u);
                    range[1] = range[1].max(u);
                }
                if let Some(v) = v {
                    widen_v(range, v);
                }
            }
            // A pcurve constant in v fixes the edge's v exactly; otherwise its samples would
            // undercut its interior extremes.
            if !own.iter().any(|c| fixed_parameters(c).1.is_some()) {
                for v in self.axial_extremes(f, e)? {
                    widen_v(range, v);
                }
            }
            if pts.is_empty() {
                continue;
            }
            // Put the edge in the period its loop occupies: across a skipped pole or apex
            // sample, continuity alone cannot tell which turn the edge is on.
            let n = pts.len() as f64;
            let mean = (
                pts.iter().map(|p| p.0).sum::<f64>() / n,
                pts.iter().map(|p| p.1).sum::<f64>() / n,
            );
            let placed = near(periodic, mean, loop_centre);
            let placed = closed_side(f, periodic, &pts, mean, placed, loop_centre);
            let (du, dv) = (placed.0 - mean.0, placed.1 - mean.1);
            pts.iter_mut().for_each(|p| *p = (p.0 + du, p.1 + dv));
            // Not empty (checked above).
            if let Some(&p) = pts.last() {
                last = p;
            }
            if own.is_empty() {
                pts.iter().for_each(|&p| widen(range, p));
                continue;
            }
            widen_by_pcurves(&f.surface, &own, &pts, placed, periodic, range);
        }
        Some(())
    }

    /// Edge *e*'s points on face *f*, walked *forward* or back, in (u, v) continuing from
    /// *last* (which follows them): its samples, its ends taken on its curve (a vertex may
    /// stand off the curve, and the face, by its tolerance); and, apart, the one parameter a
    /// sample fixes where the other is arbitrary: v at a pole or apex, or on a B-spline side
    /// *collapsed* to a point (`collapsed_sides`) the parameter across that side.
    fn edge_uv_points(
        &self,
        f: &Face,
        e: usize,
        forward: bool,
        periodic: (bool, bool),
        collapsed: (Option<f64>, Option<f64>),
        last: &mut (f64, f64),
    ) -> Option<EdgeUv> {
        let ed = &self.edges[e];
        let samples = &ed.samples;
        let (t0, t1) = edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
        let n = samples.len();
        let at = |k: usize| match k {
            0 => ed.curve.value(t0),
            k if k + 1 == n => ed.curve.value(t1),
            k => samples[k],
        };
        let ordered: Box<dyn Iterator<Item = usize>> = if forward {
            Box::new(0..n)
        } else {
            Box::new((0..n).rev())
        };
        // A closed B-spline surface (not marked periodic) gives a seam point two parameter
        // values: follow on from the last point.
        let follow = f.surface.chart().is_some();
        let mut pts = Vec::with_capacity(n);
        let mut partial = Vec::new();
        for k in ordered {
            let p = at(k);
            let q = f.surface.parameters(p, follow.then_some(*last))?;
            if let Some(line) = f.surface.singular_v(q.1) {
                // A sample at the pole or apex itself (to 1e-9) is on its line, whatever
                // round-off the vertex's coordinates leave in its v.
                let v = if (q.1 - line).abs() <= 1e-9 {
                    line
                } else {
                    q.1
                };
                partial.push((None, Some(v)));
                continue;
            }
            let on = |u: f64, v: f64| geom::dist(p, f.surface.value(u, v)) <= 1e-6;
            if let Some(u) = collapsed.0.filter(|&u| on(u, q.1)) {
                partial.push((Some(u), None));
                continue;
            }
            if let Some(v) = collapsed.1.filter(|&v| on(q.0, v)) {
                partial.push((None, Some(v)));
                continue;
            }
            let q = near(periodic, q, *last);
            pts.push(q);
            *last = q;
        }
        Some((pts, partial))
    }

    /// The v of edge *e*'s interior extremes along the axis of face *f*'s cylinder, cone or
    /// sphere, whose v grows with the axial coordinate (none on other surfaces).
    fn axial_extremes(&self, f: &Face, e: usize) -> Option<Vec<f64>> {
        let (Surface::Cylinder { frame, .. }
        | Surface::Cone { frame, .. }
        | Surface::Sphere { frame, .. }) = f.surface
        else {
            return Some(Vec::new());
        };
        let ed = &self.edges[e];
        let interval = edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
        extremes_along(&ed.curve, interval, &[frame.z])
            .into_iter()
            .map(|p| f.surface.parameters(p, None).map(|q| q.1))
            .collect()
    }

    /// The constant periodic parameter of a seam edge (an edge used twice by this face), if
    /// any, normalised to `[0, 2π)` — the side OpenCascade starts its parameter range from.
    fn seam_parameters(&self, face: usize) -> (Option<f64>, Option<f64>) {
        let f = &self.faces[face];
        let mut seen = std::collections::BTreeMap::new();
        for lp in &f.loops {
            for &(e, _) in &lp.edges {
                *seen.entry(e).or_insert(0) += 1;
            }
        }
        let mut out = (None, None);
        for (&e, &count) in &seen {
            if count < 2 {
                continue;
            }
            let samples = &self.edges[e].samples;
            // At a pole or an apex u means nothing: from its other end, or, from pole to pole,
            // from a quarter of the way.
            let n = samples.len();
            let off_axis = |&i: &usize| match f.surface {
                Surface::Sphere { frame, .. }
                | Surface::Cone { frame, .. }
                | Surface::Torus { frame, .. } => {
                    let l = frame.to_local(samples[i]);
                    l[0].hypot(l[1])
                }
                _ => 1.0,
            };
            let places = [0, n - 1, n / 4];
            let far = places.iter().map(off_axis).fold(0.0, f64::max);
            let clear = |i: &usize| off_axis(i) > 1e-3 * far;
            let at = places.into_iter().find(clear).unwrap_or(0);
            let Some((u0, v0)) = f.surface.parameters(samples[at], None) else {
                continue;
            };
            let mid = samples[samples.len() / 2];
            let Some((u1, v1)) = f.surface.parameters(mid, None) else {
                continue;
            };
            let (du, dv) = (
                (geom::nearest_turn(u1, u0) - u0).abs(),
                (geom::nearest_turn(v1, v0) - v0).abs(),
            );
            // A file of few decimals leaves the seam a little askew. (On a cylinder or a cone it
            // isn't needed: the rims round it tell the turn.)
            let askew = matches!(f.surface, Surface::Sphere { .. } | Surface::Torus { .. });
            let level = |d: f64, along: f64| d < 1e-7 || askew && d < 1e-3 * along.min(1.0);
            if level(du, dv) {
                out.0 = Some(round_seam(u0));
            } else if level(dv, du) {
                out.1 = Some(round_seam(v0));
            }
        }
        out
    }
}

/// An empty (u_min, u_max, v_min, v_max) range.
const NO_RANGE: [f64; 4] = [
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
];

/// Copy native interior samples in walking order. Parameters equal to either
/// endpoint still require the shared-vertex mapping, even in an interior slot.
/// Refusal leaves both output vectors unchanged.
fn append_native_interior(
    uv: &[(f64, f64)],
    ts: &[f64],
    interval: (f64, f64),
    forward: bool,
    place: usize,
    raw: &mut Vec<(f64, f64)>,
    origin: &mut Vec<Option<(usize, usize)>>,
) -> bool {
    let n = ts.len();
    if n < 3
        || uv.len() != n
        || !ts[1..n - 1]
            .iter()
            .all(|&t| t != interval.0 && t != interval.1)
    {
        return false;
    }
    if forward {
        raw.extend_from_slice(&uv[1..n - 1]);
        origin.extend((1..n - 1).map(|k| Some((place, k))));
    } else {
        raw.extend(uv[1..n - 1].iter().rev().copied());
        origin.extend((1..n - 1).rev().map(|k| Some((place, k))));
    }
    true
}

/// Append regular analytic inverses in walking order, without an iterator
/// object or per-sample surface dispatch. These two carriers ignore inverse
/// hints and have no collapsed sides; exceptional arithmetic retains the
/// existing inversion path.
fn append_analytic_parameters(
    surface: &Surface,
    samples: &[V3],
    forward: bool,
    raw: &mut Vec<(f64, f64)>,
) -> bool {
    let frame = match surface {
        Surface::Plane { frame } | Surface::Cylinder { frame, .. } => frame,
        _ => return false,
    };
    // Keep nonfinite and overflow-prone arithmetic on the existing scalar path.
    if !frame
        .origin
        .iter()
        .chain(&frame.x)
        .chain(&frame.y)
        .chain(&frame.z)
        .chain(samples.iter().flatten())
        .all(|x| x.abs() < 1e100)
    {
        return false;
    }
    fn append(
        samples: &[V3],
        forward: bool,
        raw: &mut Vec<(f64, f64)>,
        parameter: impl Fn(&V3) -> (f64, f64),
    ) {
        if forward {
            raw.extend(samples.iter().map(parameter));
        } else {
            raw.extend(samples.iter().rev().map(parameter));
        }
    }
    match surface {
        Surface::Plane { frame } => {
            append(samples, forward, raw, |&p| {
                let local = frame.to_local(p);
                (local[0], local[1])
            });
        }
        Surface::Cylinder { frame, .. } => {
            append(samples, forward, raw, |&p| {
                let local = frame.to_local(p);
                (
                    local[1].atan2(local[0]).rem_euclid(std::f64::consts::TAU),
                    local[2],
                )
            });
        }
        _ => return false,
    }
    true
}

/// Widens a (u_min, u_max, v_min, v_max) range to take in (u, v).
fn widen(range: &mut [f64; 4], (u, v): (f64, f64)) {
    *range = [
        range[0].min(u),
        range[1].max(u),
        range[2].min(v),
        range[3].max(v),
    ];
}

/// One parameter of a boundary point whose other parameter is arbitrary: (u, v), one `None`.
type Partial = (Option<f64>, Option<f64>);

/// An edge's points in (u, v), and the points that fix one parameter alone.
type EdgeUv = (Vec<(f64, f64)>, Vec<Partial>);

/// Widens a (u_min, u_max, v_min, v_max) range's v to take in *v*.
fn widen_v(range: &mut [f64; 4], v: f64) {
    range[2] = range[2].min(v);
    range[3] = range[3].max(v);
}

/// (u, v) moved by whole turns in its periodic parameters to lie nearest (ru, rv).
fn near(periodic: (bool, bool), (u, v): (f64, f64), (ru, rv): (f64, f64)) -> (f64, f64) {
    (
        if periodic.0 {
            geom::nearest_turn(u, ru)
        } else {
            u
        },
        if periodic.1 {
            geom::nearest_turn(v, rv)
        } else {
            v
        },
    )
}

/// An edge's placement *placed* (its samples *pts* average *mean*) on face *f*, moved to the side
/// of a closed B-spline's seam that its loop (centred at *centre*) occupies. Such a surface (one
/// the reader does not mark periodic) gives a point on its seam two parameter values, the two
/// ends of its domain, and across a skipped collapsed side (a revolved face's centre) continuity
/// alone cannot tell which: round-off picks. The edge moves by whole spans only, towards the
/// loop, and only where every sample stays inside the domain, so it never leaves the surface's
/// parameter range nor moves an edge that genuinely lies across the seam.
fn closed_side(
    f: &Face,
    periodic: (bool, bool),
    pts: &[(f64, f64)],
    mean: (f64, f64),
    placed: (f64, f64),
    centre: (f64, f64),
) -> (f64, f64) {
    let Some(surface) = f.surface.chart() else {
        return placed;
    };
    let (su, sv) = crate::mass::closed_spans(&f.surface);
    let (u0, u1, v0, v1) = surface.domain();
    // Seam aliases differ by exactly one span; 1e-9 of it admits only parameter round-off at
    // the domain's ends, the same relative floor `closed_spans` proves the closure to.
    let side = |wraps: bool,
                span: f64,
                at: f64,
                mean: f64,
                centre: f64,
                lo: f64,
                hi: f64,
                of: fn(&(f64, f64)) -> f64| {
        if wraps || !span.is_finite() {
            return at;
        }
        let shift = ((centre - mean) / span).round() * span;
        let tol = 1e-9 * span;
        if shift != 0.0
            && pts
                .iter()
                .all(|p| (lo - tol..=hi + tol).contains(&(of(p) + shift)))
        {
            mean + shift
        } else {
            at
        }
    };
    (
        side(periodic.0, su, placed.0, mean.0, centre.0, u0, u1, |p| p.0),
        side(periodic.1, sv, placed.1, mean.1, centre.1, v0, v1, |p| p.1),
    )
}

/// Widens *range* by an edge's own pcurves, each aligned to the period of *centre*, where the
/// edge's samples *pts* sit. A pole at a pole or apex of *surface* bounds v alone: its u is
/// arbitrary there.
fn widen_by_pcurves(
    surface: &Surface,
    own: &[&Pcurve],
    pts: &[(f64, f64)],
    centre: (f64, f64),
    periodic: (bool, bool),
    range: &mut [f64; 4],
) {
    for curve in own {
        if let Pcurve::Poles(poles) = curve {
            let m = poles.len() as f64;
            let mid = (
                poles.iter().map(|p| p.0).sum::<f64>() / m,
                poles.iter().map(|p| p.1).sum::<f64>() / m,
            );
            let aligned = near(periodic, mid, centre);
            for &(u, v) in poles.iter() {
                let (u, v) = (u + aligned.0 - mid.0, v + aligned.1 - mid.1);
                match surface.singular_v(v) {
                    Some(_) => widen_v(range, v),
                    None => widen(range, (u, v)),
                }
            }
        }
        // A pcurve constant in one parameter fixes that parameter exactly; the other comes from
        // the edge's samples. Otherwise the samples widen the range too: the poles hold their
        // curve, but a file's pcurve may stray from its edge (within tolerance), and the range
        // must still hold the edge.
        let (fixed_u, fixed_v) = fixed_parameters(curve);
        let place = |x: Option<f64>, c: f64, p: bool| {
            x.map(|x| if p { geom::nearest_turn(x, c) } else { x })
        };
        let (fixed_u, fixed_v) = (
            place(fixed_u, centre.0, periodic.0),
            place(fixed_v, centre.1, periodic.1),
        );
        for &(u, v) in pts {
            widen(range, (fixed_u.unwrap_or(u), fixed_v.unwrap_or(v)));
        }
    }
}

/// The parameters a pcurve holds constant, (u, v): a line along v or u, or a control polygon
/// whose poles share their u or v.
fn fixed_parameters(curve: &Pcurve) -> (Option<f64>, Option<f64>) {
    match curve {
        Pcurve::Line { point, dir } => (
            (dir.0.abs() <= 1e-12 * dir.1.abs()).then_some(point.0),
            (dir.1.abs() <= 1e-12 * dir.0.abs()).then_some(point.1),
        ),
        Pcurve::Poles(poles) => {
            let shared = |pick: fn(&(f64, f64)) -> f64| {
                let first = pick(poles.first()?);
                poles
                    .iter()
                    .all(|p| (pick(p) - first).abs() <= 1e-12 * (1.0 + first.abs()))
                    .then_some(first)
            };
            (shared(|p| p.0), shared(|p| p.1))
        }
    }
}

/// Replace each run of singular samples (where u is undefined) by the singular v line from the
/// u the boundary arrives at to the u it leaves at.
///
/// Which way round is a question only orientation answers — a hemisphere bounded by one
/// meridian circle arrives and leaves half a turn apart — so the face's side decides it: STEP
/// keeps the face on a loop's left, which in parameter space is the -u side of a boundary
/// rising to the top line (+u for a reversed face), mirrored at the bottom.
///
/// Also returns where each regular input sample lands in the output (`None` for a singular one).
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "past the early return the loop has both a regular and a singular sample"
)]
fn route_singular_points(
    surface: &Surface,
    raw: Vec<(f64, f64)>,
    reversed: bool,
    resolved: bool,
) -> (Vec<(f64, f64)>, Vec<Option<usize>>) {
    let n = raw.len();
    let singular: Vec<bool> = raw
        .iter()
        .map(|&(_, v)| surface.singular_v(v).is_some())
        .collect();
    if !singular.iter().any(|s| *s) || singular.iter().all(|s| *s) {
        return (raw, (0..n).map(Some).collect());
    }
    let mut placed = vec![None; n];
    // Start on a regular sample so that no singular run straddles the loop's ends.
    let first_regular = singular.iter().position(|s| !s).expect("a regular sample");
    let raw: Vec<(f64, f64)> = raw[first_regular..]
        .iter()
        .chain(&raw[..first_regular])
        .copied()
        .collect();
    let singular: Vec<bool> = singular[first_regular..]
        .iter()
        .chain(&singular[..first_regular])
        .copied()
        .collect();
    // With a single singular run, route the way that leaves the closed loop turning least round
    // u (a face that does run round the axis is described as well by a loop that does not wind
    // but spans the turn); only a tie needs the orientation.
    let runs = (0..n)
        .filter(|&k| singular[k] && !singular[(k + n - 1) % n])
        .count();
    let regular_turn: f64 = (0..n)
        .filter(|&k| !singular[k] && !singular[(k + 1) % n])
        .map(|k| {
            let (a, b) = (raw[k].0, raw[(k + 1) % n].0);
            geom::nearest_turn(b, a) - a
        })
        .sum();
    let mut out = Vec::with_capacity(n + 64);
    let mut i = 0;
    while i < n {
        if !singular[i] {
            placed[(i + first_regular) % n] = Some(out.len());
            out.push(raw[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < n && singular[i] {
            i += 1;
        }
        // Neighbours on either side, wrapping round the closed loop.
        let before = (0..n)
            .map(|k| (start + n - 1 - k) % n)
            .find(|&k| !singular[k])
            .expect("a regular sample");
        let after = (0..n)
            .map(|k| (i + k) % n)
            .find(|&k| !singular[k])
            .expect("a regular sample");
        let v = surface.singular_v(raw[start].1).expect("a singular sample");
        let (ua, ub) = (raw[before].0, raw[after].0);
        let mut ub = geom::nearest_turn(ub, ua);
        if resolved {
            // The samples follow the boundary round the pole: it turns as far as they do.
            let steps = (start + n - 1..i + n).map(|k| (raw[k % n].0, raw[(k + 1) % n].0));
            ub = ua
                + steps
                    .map(|(a, b)| geom::nearest_turn(b, a) - a)
                    .sum::<f64>();
            out.extend(periodic_line(ua, ub, v));
            continue;
        }
        let gap = |ub: f64| (regular_turn + ub - ua).abs();
        let unambiguous = runs == 1
            && (gap(ub + TAU) - gap(ub)).abs() > 1e-6
            && (gap(ub - TAU) - gap(ub)).abs() > 1e-6;
        if unambiguous {
            ub = [ub - TAU, ub, ub + TAU]
                .into_iter()
                .min_by(|a, b| gap(*a).total_cmp(&gap(*b)))
                .unwrap();
        } else {
            // Rising to the top line (v above the boundary's) runs -u for a forward face.
            let rising = v > raw[before].1;
            let toward = if rising != reversed { -1.0 } else { 1.0 };
            let off = |k: usize| {
                let w = raw[k].1;
                if surface.periodic().1 {
                    geom::nearest_turn(w, v) - v
                } else {
                    w - v
                }
            };
            let back = off(before) * off(after) > 0.0;
            let alone = (0..n)
                .filter(|&k| singular[k] && !singular[(k + n - 1) % n])
                .filter(|&k| surface.singular_v(raw[k].1) == Some(v))
                .count()
                == 1;
            if back && alone && (ub - ua).abs() <= 1e-6 {
                // Arriving and leaving on one side along one meridian (a seam's two uses, as a
                // ball's seam-only face has from pole to pole), the loop's only visit to the
                // point: the face covers the pole, so the line runs the whole turn round it
                // (#623). A meridian passing on through the point (a horn torus's) is not
                // routed, nor a seam reaching a pole the loop also runs along elsewhere.
                ub = ua + toward * TAU;
            } else if (ub - ua).abs() > 1e-6 && (ub - ua) * toward < 0.0 {
                ub += toward * TAU;
            }
        }
        out.extend(periodic_line(ua, ub, v));
    }
    // Close explicitly: the loop's first sample is regular, so it is where the walk returns.
    if out.last() != out.first() {
        out.push(out[0]);
    }
    (out, placed)
}

/// Route a closed loop along a B-spline side that collapses to a point (`collapsed_sides`).
/// A sample at that point fixes only the parameter across the side; the other is arbitrary, and
/// inversion leaves it wherever its seed was, so the loop would cut straight across the face to
/// the next sample (cgb242 face 715 lost half its domain so). Each run of such samples (the
/// shared vertex of two edges, at least) instead runs along the side from where the boundary
/// arrives to where it leaves: its first sample takes the arriving sample's other parameter, the
/// rest the leaving one's. *points* are the samples, *raw* their parameters, in loop order.
fn route_collapsed_sides(
    surface: &Surface,
    collapsed: (Option<f64>, Option<f64>),
    points: &[V3],
    raw: &mut Vec<(f64, f64)>,
) {
    let n = raw.len();
    let mut close = false;
    for (side, c) in [(0, collapsed.0), (1, collapsed.1)] {
        let Some(c) = c else { continue };
        let pick = |q: (f64, f64)| if side == 0 { q.0 } else { q.1 };
        let on: Vec<bool> = (0..n)
            .map(|k| {
                let q = raw[k];
                let at = if side == 0 { (c, q.1) } else { (q.0, c) };
                (pick(q) - c).abs() <= 1e-9
                    && geom::dist(points[k], surface.value(at.0, at.1)) <= 1e-6
            })
            .collect();
        let Some(start) = on.iter().position(|o| !o) else {
            continue; // the whole loop on the side: nothing to route from
        };
        close |= on[0] && on[n - 1];
        let mut k = 0;
        while k < n {
            let i = (start + k) % n;
            if !on[i] {
                k += 1;
                continue;
            }
            let run: Vec<usize> = (k..n)
                .map(|j| (start + j) % n)
                .take_while(|&j| on[j])
                .collect();
            k += run.len();
            let before = raw[(run[0] + n - 1) % n];
            let after = raw[(run[run.len() - 1] + 1) % n];
            for (m, &j) in run.iter().enumerate() {
                let other = if m == 0 { before } else { after };
                raw[j] = if side == 0 {
                    (c, other.1)
                } else {
                    (other.0, c)
                };
            }
        }
    }
    // When the run straddles the loop start, the two copies of the same spatial
    // vertex now have distinct parameters. Include the segment along the side
    // explicitly so the containment ray sees it just as it would mid-loop.
    if close && raw[0] != raw[n - 1] {
        raw.push(raw[0]);
    }
}

/// *p*'s parameters on a B-spline surface with a side *collapsed* to a point (`collapsed_sides`),
/// found with no point to follow on from: the best of an unhinted inversion and inversions seeded
/// a hundredth of the range inside each collapsed side, at seventeen places along it. Seeded on
/// the side itself (or at a grid node there, as the unhinted inversion may be) the search cannot
/// leave it, the surface's derivative along the side being zero.
pub(crate) fn beside_collapsed(
    surface: &Surface,
    p: V3,
    collapsed: (Option<f64>, Option<f64>),
) -> Option<(f64, f64)> {
    beside_collapsed_by(surface, p, collapsed, &|p, hint| {
        surface.parameters(p, hint)
    })
}

pub(crate) fn beside_collapsed_by(
    surface: &Surface,
    p: V3,
    collapsed: (Option<f64>, Option<f64>),
    parameters: &impl Fn(V3, Option<(f64, f64)>) -> Option<(f64, f64)>,
) -> Option<(f64, f64)> {
    let mut best = parameters(p, None)?;
    let Some(nurbs) = surface.chart() else {
        return Some(best);
    };
    let (u0, u1, v0, v1) = nurbs.domain();
    let off = |q: (f64, f64)| geom::dist(surface.value(q.0, q.1), p);
    let mut residual = off(best);
    let inside = |c: f64, lo: f64, hi: f64| c + 0.01 * (hi - lo) * if c <= lo { 1.0 } else { -1.0 };
    for k in 0..=16 {
        let t = k as f64 / 16.0;
        let seeds = [
            collapsed.0.map(|c| (inside(c, u0, u1), v0 + t * (v1 - v0))),
            collapsed.1.map(|c| (u0 + t * (u1 - u0), inside(c, v0, v1))),
        ];
        for seed in seeds.into_iter().flatten() {
            let q = parameters(p, Some(seed))?;
            let d = off(q);
            if d < residual {
                (best, residual) = (q, d);
            }
        }
    }
    Some(best)
}

/// Whether the face reaches the singular point (pole or apex) at *v*: the point is a whole
/// parameter line, which lies on the face's boundary rather than strictly inside it, so look
/// just off the line instead.
pub(super) fn touches_singular_point(surface: &Surface, domain: &FaceDomain, v: f64) -> bool {
    let Some(line) = surface.singular_v(v) else {
        return false;
    };
    let off = line - line.signum() * 1e-4;
    (0..64).any(|k| domain.contains(TAU * k as f64 / 64.0, off))
}

/// A loop that runs once round a sphere ends one turn from where it began; close it along a
/// pole's parameter line so that it bounds a region. The pole is the one it reaches along a
/// seam if any; otherwise the one on the face's side of it (the left of a loop running +u on a
/// forward face is +v, the north pole).
fn close_through_pole(surface: &Surface, pts: &mut Vec<(f64, f64)>, reversed: bool) {
    if !matches!(surface, Surface::Sphere { .. }) || pts.len() < 2 {
        return;
    }
    let (first, last) = (pts[0], pts[pts.len() - 1]);
    if (last.0 - first.0).abs() < std::f64::consts::PI {
        return;
    }
    let half = std::f64::consts::FRAC_PI_2;
    let touched = pts
        .iter()
        .map(|p| p.1)
        .find(|v| (v.abs() - half).abs() < 1e-6);
    let pole = match touched {
        Some(v) => v.signum() * half,
        None if (last.0 > first.0) != reversed => half,
        None => -half,
    };
    pts.extend(periodic_line(last.0, first.0, pole));
    pts.push(first);
}

/// A B-spline face closed in u but not in v (a spline sphere), bounded by a single loop running
/// once round u and nothing else, is the region on one side of that loop: close it along the
/// side of constant v on the face's side of it, as [`close_through_pole`] does on a sphere (the
/// left of a loop running +u on a forward face is +v), when that side collapses to a point.
/// Otherwise the ray in +v would read the face as the region below the loop whichever side it
/// lies on (#609: a spline cap above its rim was read as the rest of the sphere). *loops* are in
/// the domain's scaled parameters, u turning once round 2π.
fn close_through_collapsed_side(
    surface: &Surface,
    closed: (bool, bool),
    reversed: bool,
    loops: &mut [UvLoop],
) {
    let Some(nurbs) = surface.chart() else {
        return;
    };
    if !closed.0 || closed.1 {
        return;
    }
    let [lp] = loops else { return };
    let (Some(&first), Some(&last)) = (lp.points.first(), lp.points.last()) else {
        return;
    };
    if (last.0 - first.0).abs() < PI {
        return;
    }
    let (_, _, v0, v1) = nurbs.domain();
    let top = (last.0 > first.0) != reversed;
    let (_, ends) = crate::mass::collapsed_ends(surface);
    let side = if top { ends[1] } else { ends[0] };
    if side.is_none() {
        return;
    }
    let v = if top { v1 } else { v0 };
    lp.points.extend(periodic_line(last.0, first.0, v));
    lp.points.push(first);
}

/// The furthest, in radians, that two neighbouring points of an edge may lie apart round a pole.
const STEP: f64 = 0.5;
/// An edge is followed round a pole only in a face whose edges, ends included, all lie this near its
/// surface, mm: what coordinates are trusted to. In a file with few decimals they lie further off,
/// and the side an edge passes a pole on is noise.
const FOLLOWED_STRAY: f64 = geom::COORD_FLOOR;
/// The most points taken between two samples of an edge to follow it round a pole. Halving gets
/// past the nearest pass that can be told, 1e-7 mm beside the pole of a ball of 100 m, in under a
/// hundred; an edge that needs more doesn't lie on the surface, and would never end.
const MOST_POINTS: usize = 256;

fn turn(a: (f64, f64), b: (f64, f64)) -> f64 {
    (geom::nearest_turn(b.0, a.0) - a.0).abs()
}

/// Points along a constant-v line from u `a` to `b`, short enough that no segment spans half a
/// period — containment wraps each segment to the nearest turn, which a long one would defeat.
fn periodic_line(a: f64, b: f64, v: f64) -> Vec<(f64, f64)> {
    let n = 64;
    (0..=n)
        .map(|i| (a + (b - a) * i as f64 / n as f64, v))
        .collect()
}

/// A seam at 2π is the same seam as one at 0; OpenCascade starts the range at 0.
fn round_seam(value: f64) -> f64 {
    if (value - TAU).abs() < 1e-9 || value.abs() < 1e-9 {
        0.0
    } else {
        value
    }
}

/// The whole-turn shift that puts a loop's box centre `c` in `[0, 2π)` (none if not periodic).
/// A loop centred on the seam (a range symmetric about 0) has a centre a few ulps either side of
/// it, which libm round-off decides; within 1e-9 of a turn it counts as on the seam and is kept
/// at 0, not moved to 2π.
fn into_period(c: f64, periodic: bool) -> f64 {
    if periodic {
        let c = c + 1e-9;
        c.rem_euclid(TAU) - c
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    /// Settling the balls of a part must come to an end whatever its edges hold (#933).
    #[test]
    fn a_ball_with_a_broken_outline_is_left_as_read() {
        let file = std::path::Path::new("tests/fixtures/bead_of_circles.step");
        let part = crate::read_step_file(file).unwrap();
        let ball = (part.faces.iter())
            .position(|f| matches!(f.surface, Surface::Sphere { .. }))
            .unwrap();
        assert!(part.faces[ball].rest_of_ball[0]);
        let edge = part.face_edges(ball)[0];
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, 0.0] {
            for axis in 0..3 {
                let mut broken = part.fresh_copy();
                broken.faces[ball].rest_of_ball = [false; 2];
                let half = broken.edges[edge].samples.len() / 2;
                broken.edges[edge].samples[half][axis] = bad;
                broken.settle_balls();
            }
        }
        // Without its outline the face is the whole ball, inside and out.
        let mut whole = part.fresh_copy();
        for lp in &mut whole.faces[ball].loops {
            lp.edges.clear();
        }
        let all = |part: &Part| {
            let domain = part.domain(ball).unwrap();
            let at = |k: i32| (f64::from(k % 7) - 3.0, f64::from(k / 7 - 5) * 0.29);
            (0..77)
                .filter(|&k| domain.contains(at(k).0, at(k).1))
                .count()
        };
        assert_eq!(all(&whole), 77);
        assert!((1..77).contains(&all(&part)));
        // Reading leaves nothing measured behind, so a change to the part is seen.
        for name in ["ball_with_a_pit", "flat_and_bore", "bead_of_circles"] {
            let file = format!("tests/fixtures/{name}.step");
            let read = crate::read_step_file(std::path::Path::new(&file)).unwrap();
            assert!(read.master_deviations.get().is_none(), "{name}");
            for cache in &read.cache {
                assert!(!matches!(cache.declared.get(), Some(Some(_))), "{name}");
                assert!(cache.domain.get().is_none(), "{name}");
            }
        }
        // The sum itself ends too.
        for u in [f64::NAN, f64::INFINITY, 1e300, -1e300] {
            for pair in [
                [(0.0, 0.0), (u, 0.5)],
                [(u, 0.0), (0.0, 0.5)],
                [(u, 0.0), (u, 0.5)],
            ] {
                super::share_of_ball(&[super::UvLoop {
                    points: pair.to_vec(),
                    anchors: Vec::new(),
                    winds_u: false,
                    winds_v: false,
                    sources: Vec::new(),
                }]);
            }
        }
    }

    #[test]
    fn analytic_mapping_preserves_order_and_all_coordinate_bits() {
        use crate::geom::Frame;
        fn reference(surface: &Surface, samples: &[V3], forward: bool, raw: &mut Vec<(f64, f64)>) {
            let ordered: Box<dyn Iterator<Item = &V3>> = if forward {
                Box::new(samples.iter())
            } else {
                Box::new(samples.iter().rev())
            };
            for p in ordered {
                raw.push(surface.parameters(*p, raw.last().copied()).unwrap());
            }
        }

        let frames = [
            Frame {
                origin: [0.; 3],
                x: [1., 0., 0.],
                y: [0., 1., 0.],
                z: [0., 0., 1.],
            },
            Frame {
                origin: [1e8, -0.001, 3.],
                x: [0.6, 0.8, 0.],
                y: [-0.8, 0.6, 0.],
                z: [0., 0., 1.],
            },
            Frame {
                origin: [-1e100, 1e-100, 0.],
                x: [2., -1., 0.5],
                y: [1., 0., -2.],
                z: [1., 1., 1.],
            },
        ];
        let mut points = Vec::new();
        for x in [
            0.,
            -0.,
            1e-300,
            1e-100,
            1.,
            1e100,
            f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            -f64::NAN,
        ] {
            for y in [0., -0., -1., 1e100, f64::NAN] {
                points.push([x, y, -x]);
            }
        }
        let bits = |p: &[(f64, f64)]| {
            p.iter()
                .map(|&(u, v)| (u.to_bits(), v.to_bits()))
                .collect::<Vec<_>>()
        };
        for frame in frames {
            for surface in [
                Surface::Plane { frame },
                Surface::Cylinder { frame, radius: 3. },
            ] {
                for forward in [false, true] {
                    for n in 0..=points.len() {
                        let mut a = vec![(1., -0.)];
                        let mut b = a.clone();
                        reference(&surface, &points[..n], forward, &mut a);
                        if !append_analytic_parameters(&surface, &points[..n], forward, &mut b) {
                            reference(&surface, &points[..n], forward, &mut b);
                        }
                        assert_eq!(bits(&a), bits(&b));
                    }
                }
            }
        }
    }

    #[test]
    fn native_interior_preserves_bits_order_and_sources() {
        let bits = |uv: &[(f64, f64)]| {
            uv.iter()
                .map(|q| (q.0.to_bits(), q.1.to_bits()))
                .collect::<Vec<_>>()
        };
        for n in 0..=257 {
            let ts: Vec<_> = (0..n).map(|k| k as f64).collect();
            // Copying does not perform arithmetic, including on NaN payloads.
            let uv: Vec<_> = (0..n)
                .map(|k| {
                    (
                        f64::from_bits(0x7ff8_0000_0000_0000 + k as u64),
                        if k % 2 == 0 { -0. } else { f64::NEG_INFINITY },
                    )
                })
                .collect();
            for forward in [false, true] {
                let mut raw = vec![(3., -0.)];
                let mut origin = vec![None];
                let mut expected = raw.clone();
                let mut sources = origin.clone();
                if n >= 3 {
                    let indices: Vec<_> = if forward {
                        (1..n - 1).collect()
                    } else {
                        (1..n - 1).rev().collect()
                    };
                    for k in indices {
                        expected.push(uv[k]);
                        sources.push(Some((17, k)));
                    }
                }
                assert_eq!(
                    append_native_interior(
                        &uv,
                        &ts,
                        (0., n.saturating_sub(1) as f64),
                        forward,
                        17,
                        &mut raw,
                        &mut origin,
                    ),
                    n >= 3
                );
                assert_eq!(bits(&raw), bits(&expected));
                assert_eq!(origin, sources);
            }
        }
    }

    #[test]
    fn native_interior_refuses_repeated_endpoints_without_appending() {
        let uv = [(1., 2.); 5];
        for ts in [
            vec![0., 0., 0.5, 0.75, 1.],
            vec![0., 0.25, 0.5, 1., 1.],
            vec![0., 0.25, -0., 0.75, 1.],
            vec![0., 0.25, 0.5, 1.],
            vec![0., 0.25, 0.5, 0.75, 0.875, 1.],
        ] {
            for forward in [false, true] {
                let mut raw = vec![(3., 4.)];
                let mut origin = vec![None];
                assert!(!append_native_interior(
                    &uv,
                    &ts,
                    (0., 1.),
                    forward,
                    17,
                    &mut raw,
                    &mut origin,
                ));
                assert_eq!(raw, [(3., 4.)]);
                assert_eq!(origin, [None]);
            }
        }
        let mut raw = Vec::new();
        let mut origin = Vec::new();
        assert!(append_native_interior(
            &uv,
            &[0., f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.],
            (0., 1.),
            true,
            17,
            &mut raw,
            &mut origin,
        ));
        assert_eq!(raw, uv[1..4]);
        assert_eq!(origin, [Some((17, 1)), Some((17, 2)), Some((17, 3))]);
    }

    #[test]
    fn empty_face_has_no_loop_placement() {
        let mut part = crate::read_step_file(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/golden_simple_through_hole.step"
        )))
        .unwrap();
        // Programmatic Parts can still be incomplete; queries must fail closed.
        part.faces[0].loops.clear();
        let part = Part::new(part.faces, part.edges, part.solids);
        assert!(part.loop_placement(0).is_none());
        assert!(part.outer_loop(0).is_none());
    }

    use super::*;

    fn domain(loops: Vec<Vec<(f64, f64)>>, periodic: (bool, bool)) -> FaceDomain {
        let loops: Vec<UvLoop> = loops
            .into_iter()
            .map(|points| UvLoop {
                points,
                anchors: Vec::new(),
                winds_u: false,
                winds_v: false,
                sources: Vec::new(),
            })
            .collect();
        FaceDomain::new(&loops, periodic)
    }

    fn square(lo: f64, hi: f64) -> Vec<(f64, f64)> {
        vec![(lo, lo), (hi, lo), (hi, hi), (lo, hi), (lo, lo)]
    }

    #[test]
    fn doubly_periodic_trim_keeps_its_hole() {
        let d = domain(vec![square(0., TAU), square(-2., -1.)], (true, true));
        assert!(!d.contains(TAU - 1.5, TAU - 1.5));
        assert!(d.contains(1.5, -1.5));
        assert!(d.contains(0., 0.));
    }

    /// The seam rectangle of a whole torus as a file's loop gives it, from u and v `at`, its
    /// corners the turn's rounding off, or with sides of one segment (`steps` 1).
    fn torus_seams(at: f64, steps: usize) -> Vec<(f64, f64)> {
        let c = [
            (at, at),
            (at + TAU, at),
            (at + TAU, at + TAU),
            (at, at + TAU),
            (at, at),
        ];
        c.windows(2)
            .flat_map(|w| {
                (0..steps).map(|k| {
                    let t = k as f64 / steps as f64;
                    (
                        w[0].0 + t * (w[1].0 - w[0].0),
                        w[0].1 + t * (w[1].1 - w[0].1),
                    )
                })
            })
            .chain([c[0]])
            .collect()
    }

    #[test]
    fn torus_point_a_rounding_step_off_its_seams() {
        // Each way off each seam, on every turn it may be read on: a whole torus holds it, and so
        // does one with a hole elsewhere. (A step below the range's start wrapped to a whole turn
        // past it, off the face, #885.)
        for at in [0.0, 1.0, -0.7, 2.6] {
            for steps in [1, 5, 64] {
                let hole = [(1.2, 1.3), (1.9, 1.3), (1.9, 2.2), (1.2, 2.2), (1.2, 1.3)];
                let hole = hole.map(|(u, v)| (at + u, at + v)).to_vec();
                let whole = domain(vec![torus_seams(at, steps)], (true, true));
                let cut = domain(vec![torus_seams(at, steps), hole], (true, true));
                for turn in [-TAU, 0.0, TAU] {
                    let seam = at + turn;
                    let near = [
                        seam,
                        seam.next_down(),
                        seam.next_up(),
                        seam - 1e-15,
                        seam + 1e-15,
                    ];
                    let far = [at + 0.4, at + 3.0, at + 6.0];
                    for x in near {
                        for y in near.into_iter().chain(far) {
                            for (u, v) in [(x, y), (y, x)] {
                                assert!(whole.contains(u, v), "({u:e}, {v:e}) at {at}, {steps}");
                                assert!(cut.contains(u, v), "({u:e}, {v:e}) at {at}, {steps}, cut");
                            }
                        }
                    }
                    assert!(
                        !cut.contains(seam + 1.5, at + 1.8) && whole.contains(seam + 1.5, at + 1.8)
                    );
                }
            }
        }
    }

    #[test]
    fn torus_edges_within_and_beyond_the_snap() {
        // Half the snap from a seam or a hole's edge counts as on it, twice the snap as where it
        // is; and a hole whose edge lies half a snap from the seam leaves the seam on the face.
        let (half, twice) = (0.5e-12 * TAU, 2e-12 * TAU);
        for start in [0.0, half, -half] {
            let (lo, hi) = (start, start + 0.7);
            let hole = vec![(lo, 1.0), (hi, 1.0), (hi, 1.9), (lo, 1.9), (lo, 1.0)];
            let turned = hole.iter().map(|&(u, v)| (v, u)).collect();
            let d = domain(vec![torus_seams(0.0, 64), hole], (true, true));
            let t = domain(vec![torus_seams(0.0, 64), turned], (true, true));
            for turn in [-TAU, 0.0, TAU] {
                let on = |u: f64| (d.contains(u + turn, 1.5), t.contains(1.5, u + turn));
                // Two snaps outside either edge, and two inside.
                assert_eq!(on(lo - twice), (true, true), "{start:e}");
                assert_eq!(on(hi + twice), (true, true), "{start:e}");
                assert_eq!(on(lo + twice), (false, false), "{start:e}");
                assert_eq!(on(hi - twice), (false, false), "{start:e}");
                // On an edge or within half a snap: each edge one way, the same all along it.
                for e in [-half, 0.0, half] {
                    assert_eq!(on(lo + 0.5 * e), (true, false), "{start:e}, {e:e}");
                    assert_eq!(on(hi + 0.5 * e), (false, true), "{start:e}, {e:e}");
                }
                for e in [-twice, -half, 0.0, half, twice] {
                    assert!(d.contains(e + turn, 3.0) && t.contains(3.0, e + turn));
                }
            }
        }
    }

    #[test]
    fn torus_line_through_corners_and_along_sides() {
        // The line at a constant v through a diamond's corners, along a square's sides, and along
        // one side of a step: a corner counts once where the loop passes through the line and
        // twice or not at all where it only touches it, and a side along it does not count.
        let diamond = vec![(2.0, 1.0), (3.0, 2.0), (2.0, 3.0), (1.0, 2.0), (2.0, 1.0)];
        let step = [
            (4.0, 1.0),
            (5.5, 1.0),
            (5.5, 2.0),
            (5.0, 2.0),
            (5.0, 3.0),
            (4.0, 3.0),
            (4.0, 1.0),
        ];
        let d = domain(
            vec![torus_seams(0.0, 4), diamond, step.to_vec()],
            (true, true),
        );
        // On the diamond's three heights and the step's three, clear of the loops themselves.
        for v in [1.0, 2.0, 3.0] {
            for u in [0.5, 3.5, 6.0] {
                assert!(
                    d.contains(u, v) && d.contains(u - TAU, v + TAU),
                    "({u}, {v})"
                );
            }
        }
        assert!(!d.contains(2.0, 2.0) && !d.contains(1.5, 2.0) && !d.contains(4.5, 2.0));
        assert!(d.contains(1.5, 1.0) && d.contains(1.5, 3.0));
        // A rounding step off each height reads the same as on it.
        for (u, on) in [(2.0, false), (4.5, false), (3.5, true)] {
            for v in [2.0f64.next_down(), 2.0f64.next_up()] {
                assert_eq!(d.contains(u, v), on, "({u}, {v:e})");
            }
        }
    }

    #[test]
    fn torus_hole_across_both_seams() {
        // The hole's own edges are sharp: in or out within a billionth of them.
        let h = [
            (-0.3, -0.5),
            (0.4, -0.5),
            (0.4, 0.6),
            (-0.3, 0.6),
            (-0.3, -0.5),
        ];
        let d = domain(vec![torus_seams(1.0, 64), h.to_vec()], (true, true));
        for turn in [-TAU, 0.0, TAU] {
            for (u, v) in [
                (0.0, 0.0),
                (0.0f64.next_down(), 0.3),
                (0.2, -1e-16),
                (-0.29, 0.59),
            ] {
                assert!(
                    !d.contains(u + turn, v) && !d.contains(u, v + turn),
                    "({u}, {v})"
                );
            }
            for e in [1e-9, 1e-3] {
                for (u, v, out) in [(-0.3, 0.1, -e), (0.4, 0.1, e)] {
                    assert!(d.contains(u + turn + out, v) && !d.contains(u + turn - out, v));
                }
                for (u, v, out) in [(0.1, -0.5, -e), (0.1, 0.6, e)] {
                    assert!(d.contains(u, v + turn + out) && !d.contains(u, v + turn - out));
                }
            }
        }
    }

    #[test]
    fn annulus_excludes_its_hole() {
        let d = domain(vec![square(0.0, 10.0), square(4.0, 6.0)], (false, false));
        assert!(d.contains(2.0, 2.0));
        assert!(!d.contains(5.0, 5.0));
        assert!(!d.contains(11.0, 5.0));
    }

    #[test]
    fn cylinder_band_between_two_circles() {
        // Two separate loops round a periodic u, as files without seam edges give them.
        let ring = |v: f64| periodic_line(0.0, TAU, v);
        let d = domain(vec![ring(0.0), ring(5.0)], (true, false));
        assert!(d.contains(1.0, 2.0) && d.contains(6.0, 2.0) && d.contains(-1.0, 2.0));
        assert!(!d.contains(1.0, -1.0) && !d.contains(1.0, 6.0));
    }

    #[test]
    fn ray_through_a_ring_start_a_rounded_turn_away() {
        // A ring starting 2 ulps past π ends at the start plus 2π, which rounds to 3π; a turn
        // back that is π itself. A ray at u = π passes between the ring's two ends.
        let start = 3.141_592_653_589_794;
        let ring = |u0: f64, v: f64| -> Vec<(f64, f64)> {
            (0..=64).map(|i| (u0 + TAU * i as f64 / 64.0, v)).collect()
        };
        let d = domain(vec![ring(start, 5.0), ring(0.0, 0.0)], (true, false));
        assert!(d.contains(PI, 2.5));
        assert!(!d.contains(PI, 6.0) && !d.contains(PI, -1.0));
    }

    #[test]
    fn seam_centred_loop_placed_regardless_of_round_off() {
        // cgb202 torus face 1840: v spans ±1.186 about the seam, its centre ~1e-16 either side
        // of 0 by platform; both signs (and a centre just below 2π) place the range at -1.186.
        let half = 1.186;
        for c in [1e-16, -1e-16, 0.0, TAU - 1e-16, -TAU + 1e-16] {
            let lo = c - half + into_period(c, true);
            assert!(
                (lo + half).abs() < 1e-12,
                "centre {c:e}: range starts at {lo}"
            );
        }
        assert_eq!(into_period(-1e-16, false), 0.0);
        assert!((into_period(3.0, true)).abs() < 1e-12);
        assert!((into_period(-3.0, true) - TAU).abs() < 1e-12);
    }

    #[test]
    fn torus_band_partial_in_v() {
        // A seam rectangle [0, 2π] × [0, π/2], as OpenCascade writes a turned fillet.
        let h = std::f64::consts::FRAC_PI_2;
        let mut lp = periodic_line(0.0, TAU, 0.0);
        lp.extend([(TAU, h)]);
        lp.extend(periodic_line(TAU, 0.0, h));
        lp.push((0.0, 0.0));
        let d = domain(vec![lp], (true, true));
        assert!(d.contains(3.0, 0.7));
        assert!(!d.contains(3.0, 2.0) && !d.contains(3.0, -0.5));
    }

    #[test]
    fn hemisphere_closed_through_its_pole() {
        let frame = crate::geom::Frame {
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            z: [0.0, 0.0, 1.0],
        };
        let sphere = Surface::Sphere { frame, radius: 1.0 };
        let h = std::f64::consts::FRAC_PI_2;
        // Seam up to the pole and back, then the equator once round.
        let mut pts = vec![(0.0, 0.0), (0.0, h), (0.0, 0.0)];
        pts.extend(periodic_line(0.0, TAU, 0.0));
        close_through_pole(&sphere, &mut pts, false);
        let d = domain(vec![pts], (true, false));
        assert!(d.contains(2.0, 0.5));
        assert!(!d.contains(2.0, -0.5));
    }

    #[test]
    fn binned_crossings_agree_with_every_segment() {
        // A wavy band round u with a hole, on a torus closed in v, and a plane annulus.
        let band: Vec<(f64, f64)> = (0..=200)
            .map(|k| {
                let u = TAU * k as f64 / 200.0;
                (u, 1.0 + 0.3 * (5.0 * u).sin())
            })
            .chain((0..=200).map(|k| {
                let u = TAU * (200 - k) as f64 / 200.0;
                (u, 3.0 + 0.2 * (3.0 * u).cos())
            }))
            .chain([(0.0, 1.0)])
            .collect();
        let hole: Vec<(f64, f64)> = (0..=40)
            .map(|k| {
                let t = TAU * k as f64 / 40.0;
                (2.0 + 0.4 * t.cos(), 2.0 + 0.4 * t.sin())
            })
            .collect();
        let tube: Vec<(f64, f64)> = band.iter().map(|&(u, v)| (v * 0.5, u)).collect();
        for (loops, periodic) in [
            (vec![band.clone(), hole.clone()], (true, false)),
            (vec![band, hole], (false, false)),
            (vec![tube], (true, true)),
        ] {
            let d = domain(loops.clone(), periodic);
            let wrap = d.index.periodic;
            // As the domain chooses its ray: in +u on a face closed in v.
            let swap = periodic.1 && d.v_range.1 - d.v_range.0 >= TAU - 1e-9;
            let pick = |p: &(f64, f64)| if swap { (p.1, p.0) } else { (p.0, p.1) };
            // Every segment, as the index's candidates are tested.
            let brute = |a: f64, b: f64, b_end: f64| {
                let mut count = 0;
                for lp in &loops {
                    for w in lp.windows(2) {
                        let ((mut a0, b0), (mut a1, b1)) = (pick(&w[0]), pick(&w[1]));
                        if wrap {
                            let shift = geom::nearest_turn(a0, a) - a0;
                            (a0, a1) = (a0 + shift, a1 + shift);
                        }
                        if (a0 > a) != (a1 > a) {
                            let bc = b0 + (a - a0) / (a1 - a0) * (b1 - b0);
                            count += usize::from(bc > b && bc < b_end);
                        }
                    }
                }
                count % 2 == 1
            };
            for i in 0..97 {
                for j in 0..61 {
                    let (a, b) = (-1.0 + 8.5 * i as f64 / 97.0, -0.5 + 4.5 * j as f64 / 61.0);
                    assert_eq!(d.crossing_parity(a, b, 1e9), brute(a, b, 1e9), "{a} {b}");
                }
            }
        }
    }
}
