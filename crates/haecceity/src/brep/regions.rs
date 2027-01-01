//! A flat face whose loops bound several separate regions, cut into one face per region.
//!
//! ISO 10303-42 asks that a face be connected, but some systems write two rims that share a plane
//! as one `ADVANCED_FACE`. The part as read keeps that face, and so do its numbers, its writing
//! and its PMI: only a caller that asks for it gets a copy with the regions apart.

use std::f64::consts::TAU;
use std::sync::Arc;

use super::{Face, FaceCache, Part, TrimCarrier};
use crate::geom::{Curve, Frame, Surface, V3, dot, sub};
use crate::overlap::LOOP_GAP;
use crate::sampling::{CHORD_TOLERANCE, edge_interval};

type P = [f64; 2];

/// Loops of one face nearer than this (mm) are not told apart.
const CLEAR_GAP: f64 = 1e-6;

/// What the loops of a part's flat faces say ([`Part::face_regions`]).
#[doc(hidden)]
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct FaceRegions {
    /// A copy of the part with every clear face cut, where there is one. A cut face keeps its
    /// number for its first region; the other regions follow the last face.
    pub part: Option<Part>,
    /// For each face of `part`, the face of the original part it is (a region of).
    pub owners: Vec<usize>,
    /// The faces cut, with their number of regions.
    pub cut: Vec<(usize, usize)>,
    /// The faces whose loops cannot be told apart, which were left whole.
    pub unclear: Vec<(usize, UnclearLoops)>,
}

/// Why a face was left whole.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UnclearLoops {
    /// Two loops, or one with itself, cross, touch or come within a millionth of a millimetre.
    Meet,
    /// A loop does not close.
    Open,
    /// A loop runs as a hole outside every region, or as a region inside another's material.
    Misplaced,
}

/// One region: the outer loop and the holes directly inside it, in the face's order.
struct Region {
    loops: Vec<usize>,
    outer: usize,
}

/// A piece of a loop in the face's plane, run in the loop's direction.
#[derive(Clone, Copy)]
enum Piece {
    /// `stray`: how far the true curve may lie from the segment.
    Segment { a: P, b: P, stray: f64 },
    /// From angle `from` through the signed angle `sweep`.
    Arc {
        c: P,
        r: f64,
        from: f64,
        sweep: f64,
        a: P,
        b: P,
    },
}

fn minus(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn distance(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn on_circle(c: P, r: f64, angle: f64) -> P {
    [c[0] + r * angle.cos(), c[1] + r * angle.sin()]
}

impl Piece {
    fn ends(&self) -> (P, P) {
        match *self {
            Piece::Segment { a, b, .. } | Piece::Arc { a, b, .. } => (a, b),
        }
    }

    fn stray(&self) -> f64 {
        match *self {
            Piece::Segment { stray, .. } => stray,
            Piece::Arc { .. } => 0.0,
        }
    }

    /// Whether an arc covers the direction *angle* from its centre.
    fn covers(from: f64, sweep: f64, angle: f64) -> bool {
        ((angle - from) * sweep.signum()).rem_euclid(TAU) <= sweep.abs()
    }

    /// `[u lo, u hi, v lo, v hi]`.
    fn bounds(&self) -> [f64; 4] {
        let (a, b) = self.ends();
        let mut bounds = [
            a[0].min(b[0]),
            a[0].max(b[0]),
            a[1].min(b[1]),
            a[1].max(b[1]),
        ];
        if let Piece::Arc {
            c, r, from, sweep, ..
        } = *self
        {
            for k in 0..4 {
                let angle = TAU * f64::from(k) / 4.0;
                if Self::covers(from, sweep, angle) {
                    let p = on_circle(c, r, angle);
                    bounds = [
                        bounds[0].min(p[0]),
                        bounds[1].max(p[0]),
                        bounds[2].min(p[1]),
                        bounds[3].max(p[1]),
                    ];
                }
            }
        }
        bounds
    }

    fn distance_to_point(&self, p: P) -> f64 {
        match *self {
            Piece::Segment { a, b, .. } => {
                let (d, w) = (minus(b, a), minus(p, a));
                let long = d[0] * d[0] + d[1] * d[1];
                let t = if long > 0.0 {
                    ((w[0] * d[0] + w[1] * d[1]) / long).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                distance(p, [a[0] + t * d[0], a[1] + t * d[1]])
            }
            Piece::Arc {
                c,
                r,
                from,
                sweep,
                a,
                b,
            } => {
                let w = minus(p, c);
                if Self::covers(from, sweep, w[1].atan2(w[0])) {
                    (w[0].hypot(w[1]) - r).abs()
                } else {
                    distance(p, a).min(distance(p, b))
                }
            }
        }
    }

    /// The least distance between two pieces, 0 where they cross. Besides an end of either, only
    /// a point of common normal can be nearest: on the line through a centre.
    fn distance_to(&self, other: &Piece) -> f64 {
        let ((a, b), (c, d)) = (self.ends(), other.ends());
        let mut least = other
            .distance_to_point(a)
            .min(other.distance_to_point(b))
            .min(self.distance_to_point(c))
            .min(self.distance_to_point(d));
        match (*self, *other) {
            (Piece::Segment { .. }, Piece::Segment { .. }) => {
                let side = |p: P, q: P, r: P| cross(minus(q, p), minus(r, p));
                let apart = |x: f64, y: f64| (x > 0.0 && y < 0.0) || (x < 0.0 && y > 0.0);
                if apart(side(a, b, c), side(a, b, d)) && apart(side(c, d, a), side(c, d, b)) {
                    least = 0.0;
                }
            }
            (Piece::Segment { .. }, arc @ Piece::Arc { .. }) => {
                least = least.min(arc.inner_distance_to_segment(a, b));
            }
            (arc @ Piece::Arc { .. }, Piece::Segment { .. }) => {
                least = least.min(arc.inner_distance_to_segment(c, d));
            }
            (
                Piece::Arc {
                    c: c1,
                    r: r1,
                    from: f1,
                    sweep: s1,
                    ..
                },
                Piece::Arc {
                    c: c2,
                    r: r2,
                    from: f2,
                    sweep: s2,
                    ..
                },
            ) => {
                let between = minus(c2, c1);
                let far = between[0].hypot(between[1]);
                if far > 0.0 {
                    let on = between[1].atan2(between[0]);
                    let half = TAU / 2.0;
                    for (u, v) in [
                        (on, on),
                        (on, on + half),
                        (on + half, on),
                        (on + half, on + half),
                    ] {
                        if Self::covers(f1, s1, u) && Self::covers(f2, s2, v) {
                            least = least.min(distance(on_circle(c1, r1, u), on_circle(c2, r2, v)));
                        }
                    }
                    // Where the two circles cross, seen from each centre.
                    let along = (far * far + r1 * r1 - r2 * r2) / (2.0 * far);
                    if along.abs() <= r1 {
                        let turn = (along / r1).acos();
                        for angle in [on - turn, on + turn] {
                            let p = on_circle(c1, r1, angle);
                            let w = minus(p, c2);
                            if Self::covers(f1, s1, angle) && Self::covers(f2, s2, w[1].atan2(w[0]))
                            {
                                least = 0.0;
                            }
                        }
                    }
                }
            }
        }
        least
    }

    /// An arc's distance to a segment where neither's end is nearest (infinite if nowhere).
    fn inner_distance_to_segment(&self, a: P, b: P) -> f64 {
        let Piece::Arc {
            c, r, from, sweep, ..
        } = *self
        else {
            return f64::INFINITY;
        };
        let d = minus(b, a);
        let long = d[0].hypot(d[1]);
        if long <= 0.0 {
            return f64::INFINITY;
        }
        let d = [d[0] / long, d[1] / long];
        let w = minus(c, a);
        let foot = w[0] * d[0] + w[1] * d[1];
        let at = |t: f64| [a[0] + t * d[0], a[1] + t * d[1]];
        let seen = |t: f64| {
            let w = minus(at(t), c);
            (0.0..=long).contains(&t) && Self::covers(from, sweep, w[1].atan2(w[0]))
        };
        let height = distance(at(foot), c);
        if height <= r {
            let half = (r * r - height * height).sqrt();
            if seen(foot - half) || seen(foot + half) {
                return 0.0;
            }
        }
        if seen(foot) {
            (height - r).abs()
        } else {
            f64::INFINITY
        }
    }

    /// The piece without a thousandth of it at either end, and the length of that.
    fn within(&self) -> (Piece, f64) {
        const CUT: f64 = 1e-3;
        match *self {
            Piece::Segment { a, b, stray } => {
                let at = |t: f64| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                let (a, b) = (at(CUT), at(1.0 - CUT));
                (Piece::Segment { a, b, stray }, CUT * distance(a, b))
            }
            Piece::Arc {
                c, r, from, sweep, ..
            } => {
                let (from, sweep) = (from + CUT * sweep, (1.0 - 2.0 * CUT) * sweep);
                let (a, b) = (on_circle(c, r, from), on_circle(c, r, from + sweep));
                let piece = Piece::Arc {
                    c,
                    r,
                    from,
                    sweep,
                    a,
                    b,
                };
                (piece, CUT * r * sweep.abs())
            }
        }
    }

    /// The angle the piece turns through seen from *p*, which is not on it.
    fn turn_about(&self, p: P) -> f64 {
        let (a, b) = self.ends();
        let (u, v) = (minus(a, p), minus(b, p));
        let side = cross(u, v) + 0.0;
        let chord = side.atan2(u[0] * v[0] + u[1] * v[1]);
        match *self {
            Piece::Segment { .. } => chord,
            // Between the chord and its arc the way round is the other one.
            Piece::Arc { c, r, sweep, .. } => {
                let right = if sweep > 0.0 { side < 0.0 } else { side >= 0.0 };
                let whole = sweep.abs() >= TAU - 1e-9;
                if distance(p, c) < r && whole {
                    TAU.copysign(sweep)
                } else if distance(p, c) < r && right {
                    chord + TAU.copysign(sweep)
                } else {
                    chord
                }
            }
        }
    }

    /// Its share of the loop's signed area, counted from *o*.
    fn area_from(&self, o: P) -> f64 {
        let (a, b) = self.ends();
        let chord = 0.5 * cross(minus(a, o), minus(b, o));
        match *self {
            Piece::Segment { .. } => chord,
            Piece::Arc { r, sweep, .. } => chord + 0.5 * r * r * (sweep - sweep.sin()),
        }
    }
}

/// Every pair of *boxes* of different owners that come within *slack* of each other, until *visit*
/// returns `false`.
fn near_pairs(
    boxes: &[([f64; 4], usize)],
    slack: f64,
    mut visit: impl FnMut(usize, usize) -> bool,
) {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_unstable_by(|&i, &j| boxes[i].0[0].total_cmp(&boxes[j].0[0]));
    for (k, &i) in order.iter().enumerate() {
        let (a, owner) = &boxes[i];
        for &j in order[k + 1..]
            .iter()
            .take_while(|&&j| boxes[j].0[0] <= a[1] + slack)
        {
            let (b, other) = &boxes[j];
            if owner != other && a[2] <= b[3] + slack && b[2] <= a[3] + slack && !visit(i, j) {
                return;
            }
        }
    }
}

/// Whether a closed loop crosses or touches itself anywhere but where one piece runs into the next.
fn meets_itself(pieces: &[Piece]) -> bool {
    let boxes: Vec<_> = pieces.iter().map(Piece::bounds).zip(0..).collect();
    let mut meets = false;
    near_pairs(&boxes, CLEAR_GAP, |i, j| {
        let apart = i.abs_diff(j);
        meets = if apart == 1 || apart + 1 == pieces.len() {
            // They share an end: only what lies away from it counts.
            let ((a, at_a), (b, at_b)) = (pieces[i].within(), pieces[j].within());
            a.distance_to(&b) < CLEAR_GAP.min(1e-3 * at_a.min(at_b))
        } else {
            pieces[i].distance_to(&pieces[j]) < CLEAR_GAP
        };
        !meets
    });
    meets
}

impl Part {
    /// Every flat face read for the regions its loops bound: a copy with the clear ones cut, and
    /// the faces that are not clear. The part itself is unchanged.
    #[doc(hidden)]
    pub fn face_regions(&self) -> FaceRegions {
        let mut out = FaceRegions::default();
        let mut cuts = Vec::new();
        for face in 0..self.faces.len() {
            match self.regions_of(face) {
                Ok(regions) if regions.len() > 1 => cuts.push((face, regions)),
                Ok(_) => {}
                Err(why) => out.unclear.push((face, why)),
            }
        }
        if !cuts.is_empty() {
            out.owners = (0..self.faces.len()).collect();
            for (face, regions) in &cuts {
                out.cut.push((*face, regions.len()));
                out.owners
                    .extend(std::iter::repeat_n(*face, regions.len() - 1));
            }
            out.part = Some(self.with_faces_cut(&cuts));
        }
        out
    }

    /// The regions of a flat face, in the order of their outer loops; none for a face that is not
    /// read (one loop, not flat, or an edge that did not resolve, which is told already).
    fn regions_of(&self, face: usize) -> Result<Vec<Region>, UnclearLoops> {
        let f = &self.faces[face];
        let Surface::Plane { frame } = f.surface else {
            return Ok(Vec::new());
        };
        let unread = |e: &usize| self.unresolved_edges.contains(e);
        if f.loops.len() < 2
            || (!self.unresolved_edges.is_empty()
                && f.loops
                    .iter()
                    .flat_map(|l| &l.edges)
                    .any(|(e, _)| unread(e)))
        {
            return Ok(Vec::new());
        }
        let Some(first) = f.loops.iter().flat_map(|l| &l.edges).next() else {
            return Ok(Vec::new());
        };
        let frame = Frame {
            origin: self.edges[first.0].start,
            ..frame
        };
        let loops: Vec<Vec<Piece>> = f
            .loops
            .iter()
            .map(|l| self.pieces(&l.edges, &frame))
            .collect();
        let closed = loops.iter().all(|pieces| {
            !pieces.is_empty()
                && (0..pieces.len()).all(|i| {
                    let next = pieces[(i + 1) % pieces.len()].ends().0;
                    distance(pieces[i].ends().1, next) <= LOOP_GAP
                })
        });
        if !closed {
            return Err(UnclearLoops::Open);
        }
        let pieces: Vec<(Piece, usize)> = loops
            .iter()
            .enumerate()
            .flat_map(|(i, l)| l.iter().map(move |p| (*p, i)))
            .collect();
        let boxes: Vec<_> = pieces.iter().map(|(p, i)| (p.bounds(), *i)).collect();
        // Sampled curves can stray from their chords: a gap no wider than that is not proved.
        let stray = pieces.iter().map(|(p, _)| p.stray()).fold(0.0, f64::max);
        let (mut meet, mut unproved) = (false, false);
        near_pairs(&boxes, CLEAR_GAP + 2.0 * stray, |i, j| {
            let (a, b) = (&pieces[i].0, &pieces[j].0);
            let gap = a.distance_to(b);
            meet = gap < CLEAR_GAP;
            unproved |= gap - a.stray() - b.stray() < CLEAR_GAP;
            !meet
        });
        if meet {
            return Err(UnclearLoops::Meet);
        }
        // No two loops meet, so one is inside another with all of its points or with none.
        let spans: Vec<_> = loops
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let around = l.iter().map(Piece::bounds).reduce(|a, b| {
                    [
                        a[0].min(b[0]),
                        a[1].max(b[1]),
                        a[2].min(b[2]),
                        a[3].max(b[3]),
                    ]
                });
                (around.unwrap_or_default(), i)
            })
            .collect();
        let mut around: Vec<Vec<usize>> = vec![Vec::new(); loops.len()];
        near_pairs(&spans, 0.0, |i, j| {
            for (inner, outer) in [(i, j), (j, i)] {
                let p = loops[inner][0].ends().0;
                let turns: f64 = loops[outer].iter().map(|q| q.turn_about(p)).sum();
                if turns.abs() > 0.5 * TAU {
                    around[inner].push(outer);
                }
            }
            true
        });
        let is_outer = |i: usize| around[i].len().is_multiple_of(2);
        let mut regions: Vec<Region> = (0..loops.len())
            .filter(|&i| is_outer(i))
            .map(|outer| Region {
                loops: (0..loops.len())
                    .filter(|&i| {
                        i == outer
                            || (around[i].len() == around[outer].len() + 1
                                && around[i].contains(&outer))
                    })
                    .collect(),
                outer,
            })
            .collect();
        if regions.len() < 2 {
            return Ok(regions);
        }
        // A loop that crosses itself winds both ways, so it says nothing of where material lies.
        if unproved || loops.iter().any(|l| meets_itself(l)) {
            return Err(UnclearLoops::Meet);
        }
        // Material lies on the left of each loop, seen against the outward normal.
        let sense = if f.reversed { -1.0 } else { 1.0 };
        let winding = |i: usize| {
            let o = loops[i][0].ends().0;
            sense * loops[i].iter().map(|p| p.area_from(o)).sum::<f64>()
        };
        if (0..loops.len()).any(|i| (winding(i) > 0.0) != is_outer(i)) {
            return Err(UnclearLoops::Misplaced);
        }
        regions.sort_by_key(|r| r.outer);
        Ok(regions)
    }

    /// A loop's edges in the plane of *frame*: lines and circles exactly, other curves by their
    /// samples.
    fn pieces(&self, edges: &[(usize, bool)], frame: &Frame) -> Vec<Piece> {
        let flat = |p: V3| {
            let w = sub(p, frame.origin);
            [dot(w, frame.x), dot(w, frame.y)]
        };
        let mut out = Vec::new();
        for &(e, forward) in edges {
            let edge = &self.edges[e];
            let (a, b) = if forward {
                (edge.start, edge.end)
            } else {
                (edge.end, edge.start)
            };
            let (a, b) = (flat(a), flat(b));
            match &edge.curve {
                Curve::Line { .. } => out.push(Piece::Segment { a, b, stray: 0.0 }),
                Curve::Circle { frame: own, radius }
                    if 1.0 - dot(own.z, frame.z).abs() <= 1e-12 =>
                {
                    let (t0, t1) = edge_interval(
                        &edge.curve,
                        edge.start,
                        edge.end,
                        edge.same_sense,
                        edge.is_closed(),
                    );
                    let c = flat(own.origin);
                    let angle = |t: f64| {
                        let w = minus(flat(edge.curve.value(t)), c);
                        w[1].atan2(w[0])
                    };
                    let along = if dot(own.z, frame.z) > 0.0 { 1.0 } else { -1.0 };
                    let (from, sweep) = if forward {
                        (angle(t0), along * (t1 - t0))
                    } else {
                        (angle(t1), along * (t0 - t1))
                    };
                    out.push(Piece::Arc {
                        c,
                        r: *radius,
                        from,
                        sweep,
                        a,
                        b,
                    });
                }
                _ => {
                    let mut points: Vec<P> = edge.samples.iter().map(|&p| flat(p)).collect();
                    if !forward {
                        points.reverse();
                    }
                    out.extend(points.windows(2).map(|w| Piece::Segment {
                        a: w[0],
                        b: w[1],
                        stray: CHORD_TOLERANCE,
                    }));
                }
            }
        }
        out
    }

    /// This part with each face in *cuts* cut into its regions, everything known of the face kept
    /// for each of them. The first region keeps the number, the rest follow the last face.
    fn with_faces_cut(&self, cuts: &[(usize, Vec<Region>)]) -> Self {
        let mut part = self.fresh_copy();
        for (face, regions) in cuts {
            let face = *face;
            let whole = part.faces[face].clone();
            let native = part.native_faces.get(face).cloned();
            let splines = part.pcurve_splines.get(face).cloned();
            let raw = part.file_pcurves.remove(&face);
            let primary = part.primary_pcurves.remove(&face);
            let declared_outer = part.outer_bounds.remove(&face).is_some();
            let mut added = Vec::new();
            for (k, region) in regions.iter().enumerate() {
                let edges: std::collections::BTreeSet<usize> = region
                    .loops
                    .iter()
                    .flat_map(|&l| whole.loops[l].edges.iter().map(|e| e.0))
                    .collect();
                let cut = |f: &Face| {
                    let mut f = f.clone();
                    f.loops = region.loops.iter().map(|&l| f.loops[l].clone()).collect();
                    f.pcurves.retain(|(e, _)| edges.contains(e));
                    f
                };
                let index = if k == 0 {
                    part.faces[face] = cut(&whole);
                    part.cache[face] = FaceCache::default();
                    face
                } else {
                    part.faces.push(cut(&whole));
                    part.cache.push(FaceCache::default());
                    let index = part.faces.len() - 1;
                    if let Some(&source) = part.face_sources.get(face) {
                        part.face_sources.push(source);
                    }
                    if let Some(&sense) = part.file_senses.get(face) {
                        part.file_senses.push(sense);
                    }
                    if let Some(&frame) = part.face_frames.get(&face) {
                        part.face_frames.insert(index, frame);
                    }
                    if let Some(&uncertainty) = part.measure_uncertainty.get(&face) {
                        part.measure_uncertainty.insert(index, uncertainty);
                    }
                    if part.unresolved_faces.contains(&face) {
                        part.unresolved_faces.push(index);
                    }
                    if let Some(budget) = &mut part.integration_budget {
                        let budget = Arc::make_mut(budget);
                        if let Some(&work) = budget.work.get(face) {
                            budget.work.push(work);
                        }
                        if budget.refused.contains(&face) {
                            budget.refused.push(index);
                        }
                    }
                    added.push(index);
                    index
                };
                if let Some((own, at)) = &native {
                    let own = (own.as_deref().map(|f| Arc::new(cut(f))), at.clone());
                    if k == 0 {
                        part.native_faces[face] = own;
                    } else {
                        part.native_faces.push(own);
                    }
                }
                if let Some(splines) = &splines {
                    let own = whole
                        .pcurves
                        .iter()
                        .zip(splines)
                        .filter(|((e, _), _)| edges.contains(e))
                        .map(|(_, s)| s.clone())
                        .collect();
                    if k == 0 {
                        part.pcurve_splines[face] = own;
                    } else {
                        part.pcurve_splines.push(own);
                    }
                }
                if let Some(raw) = &raw {
                    let slots: Vec<usize> = (0..raw.len())
                        .filter(|&s| edges.contains(&raw[s].0))
                        .collect();
                    let own = slots.iter().map(|&s| raw[s].clone()).collect();
                    part.file_pcurves.insert(index, own);
                    if let Some(primary) = &primary {
                        let own = (0..slots.len())
                            .filter(|&s| primary.contains(&slots[s]))
                            .collect();
                        part.primary_pcurves.insert(index, own);
                    }
                }
                if declared_outer
                    && let Some(at) = region.loops.iter().position(|&l| l == region.outer)
                {
                    part.outer_bounds.insert(index, at);
                }
                for e in &edges {
                    if let Some(Some((TrimCarrier::Faces(owners), _))) =
                        part.measure_trims.get_mut(e)
                    {
                        for owner in owners.iter_mut().filter(|o| **o == face) {
                            *owner = index;
                        }
                    }
                }
            }
            for (s, solid) in part.solids.iter_mut().enumerate() {
                let Some(at) = solid.faces.iter().position(|&f| f == face) else {
                    continue;
                };
                // The void shells' faces end the list, in the order of their counts.
                if let Some(voids) = part.declared_voids.get_mut(s) {
                    let mut end = solid.faces.len();
                    for count in voids.iter_mut().rev() {
                        let start = end.saturating_sub(*count);
                        if (start..end).contains(&at) {
                            *count += added.len();
                            break;
                        }
                        end = start;
                    }
                }
                solid.faces.splice(at + 1..at + 1, added.iter().copied());
            }
        }
        part.integral_origin = part
            .integral_origin
            .map(|origin| origin.with_source(|source| source.with_faces_cut(cuts)));
        // That holes overlap was found of the whole face, whose other outer loops were taken for
        // holes. A region has one outer loop and only holes directly inside it, which meet neither
        // it nor each other, so the finding says nothing of it: each region is asked by itself.
        let whole = |f: &usize| cuts.iter().any(|(face, _)| face == f);
        if part.overlap_refusals.iter().any(whole) {
            part.overlap_refusals.retain(|f| !whole(f));
            let added = self.faces.len()..part.faces.len();
            let regions = cuts.iter().map(|(face, _)| *face).chain(added);
            let overlap: Vec<usize> = regions
                .filter(|&f| {
                    part.faces[f].loops.len() > 1
                        && part.candidate_overlap(f, part.declared_boundary(f)) == Some(true)
                })
                .collect();
            part.overlap_refusals.extend(overlap);
            part.overlap_refusals.sort_unstable();
        }
        part
    }
}
