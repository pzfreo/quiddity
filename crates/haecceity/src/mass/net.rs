//! The side net (#591): a face whose integrated region is not the region its file describes
//! is refused, never answered.
//!
//! Each loop's integral is signed by a direction the integrator chooses from the loop's own
//! parameter-space image (`direction_on`). On a closed surface the complement of a face has
//! the same boundary, so a wrong image yields the complement with no other symptom. The net
//! compares, per loop, the direction the published integration actually used with the side
//! the file gives: the face's sense, times the loop's reading in the shell (an edge shared by
//! two loops runs opposite ways in them). See [`Part::net_refusal`] for the decision.
use super::{Part, Surface, V3, edge_interval, geom};
use crate::sampling::CHORD_TOLERANCE;
use std::cell::RefCell;
use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;

/// What one publication of a face's mass integrated, loop by loop.
#[derive(Clone, Debug, Default)]
pub(crate) struct Recorded {
    /// (loop, direction) for every direction the published integration applied.
    directions: Vec<(usize, f64)>,
    /// The integration chose its side from the face's geometry, not from a loop sign (a
    /// spindle-torus cap, a closed spline without a boundary).
    geometric: bool,
    // The outer loop and only the loops actually subtracted by this integral.
    pub(super) holes: Option<Box<(usize, Vec<usize>)>>,
    /// Each edge walked, by its (loop, place in it), for the strip that closes it.
    walks: Vec<((usize, usize), EdgeWalk)>,
}

impl Recorded {
    /// The way the integration took the loop, where that was only one.
    pub(super) fn direction(&self, i: usize) -> Option<f64> {
        let mut ways = self.directions.iter().filter(|way| way.0 == i);
        let first = ways.next()?.1;
        ways.all(|way| way.1 == first).then_some(first)
    }

    /// The walk of the edge at `place` (loop, place in it).
    pub(super) fn walk(&self, place: (usize, usize)) -> Option<&EdgeWalk> {
        let mut walks = self.walks.iter();
        Some(&walks.find(|walk| walk.0 == place)?.1)
    }
}

/// How a face's integration walked an edge.
#[derive(Debug, Clone)]
pub(crate) struct EdgeWalk {
    /// Whether the inner integral ran along v, and from where.
    pub(super) inner: (bool, f64),
    pub(super) panels: Vec<WalkPanel>,
}

/// A panel of an edge's walk.
#[derive(Debug, Clone)]
pub(crate) struct WalkPanel {
    /// Its ends, in walking order.
    pub(super) ends: (f64, f64),
    /// Its embedded Gauss nodes, in walking order.
    pub(super) nodes: Vec<super::Met>,
}

/// The panels an edge's integration accepted, in place of an earlier pass over it. A face's
/// strips read the walk its published mass was measured on: a later pass, for moments, is not
/// kept.
pub(super) fn record_walk(face: usize, place: (usize, usize), walk: EdgeWalk) {
    if !super::walk_counts_for_mass() {
        return;
    }
    with_top(face, |r| {
        r.walks.retain(|walk| walk.0 != place);
        r.walks.push((place, walk));
    });
}

thread_local! {
    /// Faces whose mass is being published on this thread, innermost last. A face's
    /// integration can publish another face's (a spherical patch reads a neighbour's).
    static RECORDING: RefCell<Vec<(usize, Recorded)>> = const { RefCell::new(Vec::new()) };
}

fn with_top(face: usize, f: impl FnOnce(&mut Recorded)) {
    RECORDING.with(|stack| {
        if let Some((top, recorded)) = stack.borrow_mut().last_mut()
            && *top == face
        {
            f(recorded);
        }
    });
}

/// A loop direction the integration of `face` applied.
pub(super) fn record_direction(face: usize, i: usize, direction: f64) {
    with_top(face, |r| r.directions.push((i, direction)));
}

pub(super) fn record_holes(face: usize, outer: usize, holes: Vec<usize>) {
    with_top(face, |r| r.holes = Some(Box::new((outer, holes))));
}

/// A new attempt at integrating `face` starts: an abandoned attempt's directions are not
/// the published one's.
pub(super) fn restart_directions(face: usize) {
    with_top(face, |r| *r = Recorded::default());
}

/// Put `recorded` in place of what the publication of `face` in progress has recorded, and
/// return that.
pub(super) fn replace_recorded(face: usize, recorded: Recorded) -> Recorded {
    let mut before = recorded;
    with_top(face, |r| std::mem::swap(r, &mut before));
    before
}

/// The attempt in progress takes its side from the face's geometry.
pub(super) fn record_geometric(face: usize) {
    with_top(face, |r| {
        *r = Recorded {
            geometric: true,
            ..Recorded::default()
        }
    });
}

/// Run a publication of `face`'s mass, returning what its integration recorded.
pub(super) fn recording<T>(face: usize, f: impl FnOnce() -> T) -> (T, Recorded) {
    RECORDING.with(|stack| stack.borrow_mut().push((face, Recorded::default())));
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            RECORDING.with(|stack| stack.borrow_mut().pop());
        }
    }
    let pop = Pop;
    let out = f();
    let recorded = RECORDING
        .with(|stack| stack.borrow_mut().last_mut().map(std::mem::take))
        .map_or_else(Recorded::default, |(_, r)| r);
    drop(pop);
    (out, recorded)
}

/// A run of a torus face's bounding edges that is a whole parallel: its coedges, its profile
/// angle v, whether the face's integration took the side of increasing v, and the angle about
/// the axis it starts at.
type Parallel<'a> = (&'a [(usize, bool)], f64, bool, f64);

/// How a face's loops took their sides, against the file's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FaceSide {
    /// Every decided loop took the side the file gives.
    Agree,
    /// Every decided loop took the other side.
    Oppose,
    /// Some loops agree and some oppose.
    Mixed,
    /// A loop was integrated with both directions.
    BothWays,
    /// No loop decided because there is no non-seam loop, readings are ambiguous or no
    /// direction was recorded. `published_side` also returns this for a negligible sliver.
    #[default]
    Undecided,
}

/// How the shell reads a loop's direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LoopReading {
    AsWritten,
    Reversed,
    Ambiguous,
}

/// How a solid's file writes its face senses, read from its open faces' sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Polarity {
    Normal,
    Inverted,
    /// Open faces sharing edges take opposite sides: some sense contradicts the shell. The
    /// side most of them take, if any.
    Mixed(Option<FaceSide>),
    Unknown,
}

/// Part-level caches of the net, reset with the face caches by an orientation repair.
#[derive(Debug, Default)]
pub(crate) struct NetCache {
    readings: OnceLock<Vec<Vec<LoopReading>>>,
    polarity: OnceLock<Vec<OnceLock<Polarity>>>,
    /// Each face's [`Part::published_side`], for the counts [`Part::outvoted`] repeats.
    sides: OnceLock<Vec<OnceLock<Option<FaceSide>>>>,
    /// Possible votes only, never counted as published sides.
    polygon_sides: OnceLock<Vec<OnceLock<Option<FaceSide>>>>,
    sliver_budgets: OnceLock<Vec<OnceLock<Option<SliverBudget>>>>,
    /// What leaves each solid open, in words ([`Part::solid_opening`]).
    pub(super) openings: OnceLock<Vec<OnceLock<Option<String>>>>,
}

#[derive(Debug)]
struct SliverBudget {
    centre: V3,
    volume: f64,
    area: f64,
}

impl Part {
    /// The loops' readings in the shell. An edge used by exactly two different loops must run
    /// opposite ways in them; one whose two uses run the same way puts exactly one of the two
    /// in reverse. Each connected set of loops is solved by propagation, and one of its two
    /// solutions (one reverses the whole set against the other) is taken:
    /// - the one the set's anchored loops give: a seamed face on a closed surface has its
    ///   region fixed by the seam, so the direction its integration applies is the file's, and
    ///   with its sense it gives the loop's reading. Anchors giving both solutions contradict
    ///   each other: the set is ambiguous. OpenCascade writes the loops of seamed torus bands
    ///   backwards (each uses its rim edges as its neighbours do): read through the shell, and
    ///   by their own seams, they are reversed;
    /// - without an anchor, the one reversing fewer loops, on a tie the one reversing fewer
    ///   loops on open surfaces (whose loops fix their regions alone, so they are written as
    ///   the face is); a set still tied is ambiguous.
    ///
    /// A set whose constraints contradict (an odd cycle) is ambiguous.
    pub(super) fn loop_readings(&self) -> &[Vec<LoopReading>] {
        self.net.readings.get_or_init(|| {
            let mut index = Vec::new();
            let mut node_of = Vec::with_capacity(self.faces.len());
            for (f, fc) in self.faces.iter().enumerate() {
                node_of.push((index.len()..index.len() + fc.loops.len()).collect::<Vec<_>>());
                index.extend((0..fc.loops.len()).map(|_| f));
            }
            let mut uses: Vec<Vec<(usize, bool)>> = vec![Vec::new(); self.edges.len()];
            for (f, fc) in self.faces.iter().enumerate() {
                for (i, lp) in fc.loops.iter().enumerate() {
                    for &(e, forward) in &lp.edges {
                        uses[e].push((node_of[f][i], forward));
                    }
                }
            }
            let mut adjacent: Vec<Vec<(usize, bool)>> = vec![Vec::new(); index.len()];
            for u in &uses {
                if let &[(a, fa), (b, fb)] = u.as_slice()
                    && a != b
                {
                    adjacent[a].push((b, fa == fb));
                    adjacent[b].push((a, fa == fb));
                }
            }
            let mut anchor_readings = std::collections::HashMap::<usize, Vec<LoopReading>>::new();
            for f in (0..self.faces.len()).filter(|&f| self.anchored(f)) {
                for (i, rho) in self.anchor_readings(f) {
                    anchor_readings.entry(node_of[f][i]).or_default().push(rho);
                }
            }
            let mut flip: Vec<Option<bool>> = vec![None; index.len()];
            let mut state = vec![LoopReading::AsWritten; index.len()];
            for start in 0..index.len() {
                if flip[start].is_some() {
                    continue;
                }
                flip[start] = Some(false);
                let (mut set, mut stack, mut contradiction) = (vec![start], vec![start], false);
                while let Some(n) = stack.pop() {
                    let x = flip[n] == Some(true);
                    for &(m, conflict) in &adjacent[n] {
                        match flip[m] {
                            None => {
                                flip[m] = Some(x ^ conflict);
                                set.push(m);
                                stack.push(m);
                            }
                            Some(y) => contradiction |= y != x ^ conflict,
                        }
                    }
                }
                let count = |open_only: bool| {
                    let flipped = set
                        .iter()
                        .filter(|&&n| !open_only || !self.surface_closed(index[n]))
                        .map(|&n| flip[n] == Some(true));
                    let (mut yes, mut no) = (0usize, 0usize);
                    for f in flipped {
                        if f { yes += 1 } else { no += 1 }
                    }
                    (yes, no)
                };
                // The solutions the anchored loops give: reading `rho` for a loop solved as
                // `flipped` gives the solution reversing the flipped loops iff they agree.
                let (mut votes_flipped, mut votes_rest) = (false, false);
                for &n in &set {
                    for rho in anchor_readings.get(&n).into_iter().flatten() {
                        if (flip[n] == Some(true)) == (*rho == LoopReading::Reversed) {
                            votes_flipped = true;
                        } else {
                            votes_rest = true;
                        }
                    }
                }
                // Which solution: reverse the loops solved as flipped (`Some(true)`), or the rest.
                let choice = match count(false) {
                    _ if contradiction || votes_flipped && votes_rest => None,
                    _ if votes_flipped || votes_rest => Some(votes_flipped),
                    (yes, no) if yes != no => Some(yes < no),
                    _ => match count(true) {
                        (yes, no) if yes != no => Some(yes < no),
                        _ => None,
                    },
                };
                for &n in &set {
                    state[n] = match choice {
                        None => LoopReading::Ambiguous,
                        Some(flipped_reversed) if (flip[n] == Some(true)) == flipped_reversed => {
                            LoopReading::Reversed
                        }
                        Some(_) => LoopReading::AsWritten,
                    };
                }
            }
            node_of
                .iter()
                .map(|row| row.iter().map(|&n| state[n]).collect())
                .collect()
        })
    }

    /// Whether the face's surface is closed: every side of its parameter rectangle is glued to
    /// the opposite side (a period, a closed spline) or collapses to a point (a pole). Only
    /// there does a face's complement have the same boundary.
    pub(super) fn surface_closed(&self, face: usize) -> bool {
        match &self.faces[face].surface {
            Surface::Sphere { .. } | Surface::Torus { .. } => true,
            s if let Some(surface) = s.chart() => {
                let spans = self.face_closed_spans(face);
                let (u0, u1, v0, v1) = surface.domain();
                let (lo, hi) = surface.control_bounds();
                let tiny = 1e-9 * geom::dist(lo, hi).max(f64::MIN_POSITIVE);
                let point = |f: &dyn Fn(f64) -> V3| {
                    let first = f(0.0);
                    (1..=8).all(|k| geom::dist(f(f64::from(k) / 8.0), first) <= tiny)
                };
                let side_u = |u: f64| point(&|s| surface.value(u, v0 + (v1 - v0) * s));
                let side_v = |v: f64| point(&|s| surface.value(u0 + (u1 - u0) * s, v));
                (spans.0.is_finite() || side_u(u0) && side_u(u1))
                    && (spans.1.is_finite() || side_v(v0) && side_v(v1))
            }
            _ => false,
        }
    }

    /// Edges the face uses once (seams, used twice, bound nothing: the face is on both sides).
    fn boundary_uses(&self, face: usize) -> impl Fn(usize) -> bool + '_ {
        move |e| {
            self.faces[face]
                .loops
                .iter()
                .flat_map(|lp| &lp.edges)
                .filter(|x| x.0 == e)
                .count()
                == 1
        }
    }

    /// Whether the face is anchored: on a closed surface, bounded, with a seam (an edge it uses
    /// twice), so its seam fixes its region whatever direction its loops are read in.
    fn anchored(&self, face: usize) -> bool {
        let fc = &self.faces[face];
        let mut uses = std::collections::HashMap::<usize, usize>::new();
        for &(e, _) in fc.loops.iter().flat_map(|lp| &lp.edges) {
            *uses.entry(e).or_default() += 1;
        }
        uses.values().any(|&n| n == 2)
            && uses.values().any(|&n| n == 1)
            && self.surface_closed(face)
    }

    /// The readings an anchored face's integration gives its bounding loops: a direction `d`
    /// applied under sense `s` reads the loop as written when `d == s`.
    fn anchor_readings(&self, face: usize) -> Vec<(usize, LoopReading)> {
        let Some(recorded) = self.recorded(face) else {
            return Vec::new();
        };
        let sense = if self.faces[face].reversed { -1.0 } else { 1.0 };
        let once = self.boundary_uses(face);
        self.applied_directions(face, recorded)
            .iter()
            .filter(|&&(i, _)| {
                self.faces[face].loops[i]
                    .edges
                    .iter()
                    .any(|&(e, _)| once(e))
            })
            .map(|&(i, d)| {
                let rho = if d == sense {
                    LoopReading::AsWritten
                } else {
                    LoopReading::Reversed
                };
                (i, rho)
            })
            .collect()
    }

    /// The directions the integration publishing the face's mass applied, publishing it first;
    /// `None` when the face has no mass.
    fn recorded(&self, face: usize) -> Option<&Recorded> {
        static NONE: Recorded = Recorded {
            directions: Vec::new(),
            geometric: false,
            holes: None,
            walks: Vec::new(),
        };
        self.raw_face_terms(face)?;
        Some(self.cache[face].sides.get().unwrap_or(&NONE))
    }

    /// A positive outer-minus-holes integral with consistent sides must
    /// keep its answer, even if a different reading looks plausible.
    pub(super) fn needs_parity(
        &self,
        face: usize,
        outer: usize,
        sweeps: impl Iterator<Item = (usize, f64)>,
    ) -> bool {
        let mut area = 0.;
        let mut old = Recorded::default();
        for (i, sweep) in sweeps {
            if sweep == 0. || !sweep.is_finite() {
                return false;
            }
            let dir = sweep.signum() * if i == outer { 1. } else { -1. };
            area += dir * sweep;
            old.directions.push((i, dir));
        }
        area <= 0.
            || old.directions.windows(2).any(|w| w[0].1 != w[1].1)
                && self.face_side(face, &old) == FaceSide::Mixed
    }

    /// The face's side as the integration that published its mass took it.
    fn face_side(&self, face: usize, recorded: &Recorded) -> FaceSide {
        let fc = &self.faces[face];
        let directions = self.applied_directions(face, recorded);
        if recorded.geometric && directions.is_empty() {
            return FaceSide::Agree;
        }
        let sense = if fc.reversed { -1.0 } else { 1.0 };
        // A sphere's spatial patch takes the side as the file writes it.
        let sphere = directions.is_empty() && matches!(fc.surface, Surface::Sphere { .. });
        let readings = &self.loop_readings()[face];
        let once = self.boundary_uses(face);
        let (mut agree, mut oppose, mut both) = (0, 0, 0);
        for (i, lp) in fc.loops.iter().enumerate() {
            if !lp.edges.iter().any(|&(e, _)| once(e)) {
                continue;
            }
            let rho = match readings[i] {
                LoopReading::AsWritten => 1.0,
                LoopReading::Reversed => -1.0,
                LoopReading::Ambiguous => continue,
            };
            let want = sense * rho;
            let (mut same, mut other) = (sphere && sense == want, sphere && sense != want);
            for &(_, d) in directions.iter().filter(|x| x.0 == i) {
                same |= d == want;
                other |= d != want;
            }
            match (same, other) {
                (true, false) => agree += 1,
                (false, true) => oppose += 1,
                (true, true) => both += 1,
                (false, false) => {}
            }
        }
        match (agree, oppose) {
            _ if both > 0 => FaceSide::BothWays,
            (0, 0) => FaceSide::Undecided,
            (_, 0) => FaceSide::Agree,
            (0, _) => FaceSide::Oppose,
            _ => FaceSide::Mixed,
        }
    }

    /// The loop directions the face's integration applied. An anchored face integrated from its
    /// geometry (a spindle-torus cap) covers the region its seam fixes whatever its sense says
    /// (#610), so its bounding loops' directions are read off that region: the anchor then
    /// checks its sense against the shell like any other. (A sphere's spatial patch takes its
    /// side from its sense, so its region is the file's as written.)
    fn applied_directions<'a>(
        &self,
        face: usize,
        recorded: &'a Recorded,
    ) -> std::borrow::Cow<'a, [(usize, f64)]> {
        let fc = &self.faces[face];
        if !recorded.directions.is_empty() || !recorded.geometric || !self.anchored(face) {
            return std::borrow::Cow::Borrowed(&recorded.directions);
        }
        let once = self.boundary_uses(face);
        std::borrow::Cow::Owned(
            (0..fc.loops.len())
                .filter(|&i| fc.loops[i].edges.iter().any(|&(e, _)| once(e)))
                .filter_map(|i| Some((i, self.loop_direction(face, i, None)?)))
                .collect(),
        )
    }

    fn published_side(&self, face: usize) -> Option<FaceSide> {
        let cache = self
            .net
            .sides
            .get_or_init(|| self.faces.iter().map(|_| OnceLock::new()).collect());
        *cache[face].get_or_init(|| {
            let side = self.face_side(face, self.recorded(face)?);
            // Abstain in both the early count and the full polarity. An
            // undecided open face keeps its integral, still subject to contract.
            Some(match side {
                FaceSide::Agree | FaceSide::Oppose if self.negligible_sliver(face) => {
                    FaceSide::Undecided
                }
                _ => side,
            })
        })
    }

    /// A single loop on an open surface can be too thin to tell which way it
    /// runs (#791). Require a resolved chord, with the whole sampled boundary
    /// within one chord tolerance of it. Keep both copies close to the chord:
    /// a small integral alone says nothing about where the trim landed.
    fn negligible_sliver(&self, face: usize) -> bool {
        let fc = &self.faces[face];
        let [lp] = fc.loops.as_slice() else {
            return false;
        };
        let Some(solid) = fc.solid.filter(|&s| s < self.solids.len()) else {
            return false;
        };
        let Some([area, flux, nx, ny, nz]) = self.raw_face_terms(face) else {
            return false;
        };
        let Some((length, a, b)) = lp
            .edges
            .iter()
            .map(|&(e, _)| {
                let edge = &self.edges[e];
                (geom::dist(edge.start, edge.end), edge.start, edge.end)
            })
            .max_by(|x, y| x.0.total_cmp(&y.0))
        else {
            return false;
        };
        if !(length > 4.0 * CHORD_TOLERANCE && area <= length * CHORD_TOLERANCE)
            || self.surface_closed(face)
            || self.domain_reaches_free_side(face)
        {
            return false;
        }
        let boundary = self.measured_boundary(face);
        let near = |p| segment_distance(p, a, b) <= CHORD_TOLERANCE;
        for &(e, _) in &lp.edges {
            let edge = &self.edges[e];
            if edge.samples.len() < 2
                || !matches!(self.edge_faces()[e].as_slice(), [i, j]
                if self.faces[*i].solid == Some(solid) && self.faces[*j].solid == Some(solid))
                || !edge.samples.iter().copied().all(near)
            {
                return false;
            }
            if let Some(trim) = boundary.and_then(|b| b.edges.get(&e)) {
                if !trim
                    .samples(&fc.surface, edge)
                    .is_some_and(|s| s.points.iter().copied().all(near))
                {
                    return false;
                }
            } else if !edge.samples.iter().all(|&p| {
                fc.surface
                    .parameters(p, None)
                    .is_some_and(|(u, v)| near(fc.surface.value(u, v)))
            }) {
                return false;
            }
        }

        // The volume term is the flux about the vertex-use mean divided by
        // three. Allow for reversing it, and charge at least area times the
        // reach of the chord even if the measured flux cancels. Split 1e-10
        // (a tenth of #616's relative limit) across ALL faces so even many
        // slivers share one budget. Only a candidate needs the raw shell sum.
        let budgets = self
            .net
            .sliver_budgets
            .get_or_init(|| self.solids.iter().map(|_| OnceLock::new()).collect());
        let Some(budget) = budgets[solid].get_or_init(|| {
            let faces = &self.solids[solid].faces;
            let (v, a) = self.raw_solid_mass(solid)?;
            let share = 1e-10 / faces.len() as f64;
            (v.is_finite() && a.is_finite() && v > 0.0 && a > 0.0).then(|| SliverBudget {
                centre: self.vertex_use_mean(faces),
                volume: share * v,
                area: share * a,
            })
        }) else {
            return false;
        };
        let reach =
            geom::dist(a, budget.centre).max(geom::dist(b, budget.centre)) + CHORD_TOLERANCE;
        let centred = flux - geom::dot(budget.centre, [nx, ny, nz]);
        area <= budget.area
            && centred.is_finite()
            && 2.0 * centred.abs().max(area * reach) / 3.0 <= budget.volume
    }

    /// How the solid's file writes its senses, from its faces on open surfaces: their loops
    /// fix their regions alone, so only a sense can turn them. A closed face's side is what is
    /// in question, so it never decides.
    fn solid_polarity(&self, solid: usize) -> Polarity {
        let cache = self
            .net
            .polarity
            .get_or_init(|| self.solids.iter().map(|_| OnceLock::new()).collect());
        *cache[solid].get_or_init(|| {
            let (mut agree, mut oppose) = (0usize, 0usize);
            for &f in &self.solids[solid].faces {
                if self.surface_closed(f) {
                    continue;
                }
                match self.published_side(f) {
                    Some(FaceSide::Agree) => agree += 1,
                    Some(FaceSide::Oppose) => oppose += 1,
                    _ => {}
                }
            }
            match (agree, oppose) {
                (0, 0) => Polarity::Unknown,
                (_, 0) => Polarity::Normal,
                (0, _) => Polarity::Inverted,
                _ => Polarity::Mixed(match agree.cmp(&oppose) {
                    std::cmp::Ordering::Greater => Some(FaceSide::Agree),
                    std::cmp::Ordering::Less => Some(FaceSide::Oppose),
                    std::cmp::Ordering::Equal => None,
                }),
            }
        })
    }

    /// Why the side net refuses the face's integrals, or `None` when it accepts them (and
    /// when the face has no integral to refuse). The verdict depends only on the file: the
    /// senses, the loops' readings in the shell ([`Part::loop_readings`]) and the side they give
    /// each face, against the side its integration took. In order:
    /// - `contract`: a boundary edge on a periodic surface winds a different number of turns
    ///   than the polyline the integration unwrapped (`turns_differ`);
    /// - `both-ways`: a loop was integrated with both directions;
    /// - `closed-undecided`: a face on a closed surface with a boundary edge, none of whose
    ///   loops decides its side (there the complement is a valid region too);
    /// - `closed-mixed`, `open-mixed`: some loops take the file's side and some the other;
    /// - `complement`: a face on a closed surface, not anchored by a seam, is accepted only
    ///   when it takes the file's side in a solid whose open faces do too (or decide nothing).
    ///   Where the open faces oppose, the senses contradict a closed face's: turning its sense
    ///   alone turns its region to the complement, so no reading of the file makes it whole;
    /// - a negligible sliver on an open surface keeps its integral without voting
    ///   on any sense ([`Part::negligible_sliver`]);
    /// - `sense`: open faces sharing edges take opposite sides, so some senses contradict the
    ///   shell; those on the side fewer of them take (all of them on a tie) are refused;
    /// - `anchor`: a face anchored by a seam gives its loops their readings, so it takes their
    ///   side; it is accepted when its solid's open faces do too (or decide nothing, or most
    ///   of them do), as they must in a sound shell whatever its senses;
    /// - any other face on an open surface fixes its own region, and is accepted unless its
    ///   region reaches a free side of the surface while its side differs from its solid's
    ///   polarity (`open-free-side`).
    #[doc(hidden)]
    pub fn net_refusal(&self, face: usize) -> Option<&'static str> {
        *self.cache[face]
            .net
            .get_or_init(|| self.compute_net_refusal(face))
    }

    fn compute_net_refusal(&self, face: usize) -> Option<&'static str> {
        let side = self.published_side(face)?;
        if self.boundary_breaks_contract(face) {
            return Some("contract");
        }
        let closed = self.surface_closed(face);
        let polarity = || {
            self.faces[face]
                .solid
                .filter(|&s| s < self.solids.len())
                .map_or(Polarity::Unknown, |s| self.solid_polarity(s))
        };
        match side {
            FaceSide::BothWays => Some("both-ways"),
            FaceSide::Undecided => {
                let once = self.boundary_uses(face);
                let bounded = self.faces[face]
                    .loops
                    .iter()
                    .flat_map(|lp| &lp.edges)
                    .any(|&(e, _)| once(e));
                (closed && bounded).then_some("closed-undecided")
            }
            FaceSide::Mixed => Some(if closed { "closed-mixed" } else { "open-mixed" }),
            FaceSide::Agree | FaceSide::Oppose if closed && !self.anchored(face) => {
                let whole = self.takes_its_written_side(face)
                    && matches!(
                        (side, polarity()),
                        (FaceSide::Agree, Polarity::Normal | Polarity::Unknown)
                            | (FaceSide::Oppose, Polarity::Inverted)
                    );
                (!whole).then_some("complement")
            }
            // An anchor gave its loops their readings, so it agrees with them; a sound shell's
            // open faces then agree too (turning every sense turns both), and open faces
            // opposing it show its integration or its sense against the shell.
            FaceSide::Agree | FaceSide::Oppose if closed => {
                let whole = side == FaceSide::Agree
                    && matches!(
                        polarity(),
                        Polarity::Normal
                            | Polarity::Unknown
                            | Polarity::Mixed(Some(FaceSide::Agree))
                    );
                (!whole).then_some("anchor")
            }
            // An open face not reaching a free side asks only whether it is outvoted (#668, #697).
            FaceSide::Agree | FaceSide::Oppose if !self.domain_reaches_free_side(face) => {
                self.outvoted(face, side).then_some("sense")
            }
            FaceSide::Agree | FaceSide::Oppose => match polarity() {
                Polarity::Mixed(majority) if majority != Some(side) => Some("sense"),
                polarity => {
                    let matches = matches!(
                        (side, polarity),
                        (FaceSide::Agree, Polarity::Normal | Polarity::Unknown)
                            | (FaceSide::Oppose, Polarity::Inverted)
                    );
                    (!matches).then_some("open-free-side")
                }
            },
        }
    }

    /// Whether the open face, taking `side`, is outvoted in its solid: its polarity is
    /// [`Polarity::Mixed`] with a majority other than `side` ([`Part::solid_polarity`]). That
    /// depends only on how many open faces take each side, so the count stops once the rest
    /// cannot change the answer. Faces already integrated are counted first, then planes, so
    /// a face's verdict rarely integrates the whole solid (#668). Before any of that, a solid
    /// none of whose open faces can oppose `side` is not outvoted: a single-loop straight-edged
    /// plane not yet integrated is read from its projected polygon ([`Part::polygon_side`]),
    /// which can only rule a vote out (#697). The order changes only the work, never the answer.
    fn outvoted(&self, face: usize, side: FaceSide) -> bool {
        let Some(solid) = self.faces[face].solid.filter(|&s| s < self.solids.len()) else {
            return false;
        };
        if let Some(polarity) = self.net.polarity.get().and_then(|p| p[solid].get()) {
            return matches!(*polarity, Polarity::Mixed(majority) if majority != Some(side));
        }
        let mut open: Vec<usize> = self.solids[solid]
            .faces
            .iter()
            .copied()
            .filter(|&f| !self.surface_closed(f))
            .collect();
        // A mixed polarity needs an opposing vote. A projected polygon can rule one out
        // without promising a vote: if its integration fails it simply abstains.
        let unopposed = |&f: &usize| {
            if self.cache[f].mass.get().is_some() {
                // As in the count below: only the other decided side opposes.
                return !matches!(
                    self.published_side(f),
                    Some(s @ (FaceSide::Agree | FaceSide::Oppose)) if s != side
                );
            }
            let possible = self
                .net
                .polygon_sides
                .get_or_init(|| self.faces.iter().map(|_| OnceLock::new()).collect());
            *possible[f].get_or_init(|| self.polygon_side(f)) == Some(side)
        };
        // A face not yet integrated that no polygon can read vetoes the pre-check: look for one
        // first, before reading any plane's projected loop.
        let unreadable = |&f: &usize| {
            self.cache[f].mass.get().is_none()
                && !matches!(
                    (&self.faces[f].surface, self.faces[f].loops.len()),
                    (Surface::Plane { .. }, 1)
                )
        };
        if self.integral_origin.is_none()
            && !open.iter().any(unreadable)
            && open.iter().all(unopposed)
        {
            return false;
        }
        open.sort_by_key(|&f| {
            (
                self.cache[f].mass.get().is_none(),
                !matches!(self.faces[f].surface, Surface::Plane { .. }),
            )
        });
        let (mut same, mut other, mut left) = (0usize, 0usize, open.len());
        for f in open {
            left -= 1;
            match self.published_side(f) {
                Some(s) if s == side => same += 1,
                Some(FaceSide::Agree | FaceSide::Oppose) => other += 1,
                _ => {}
            }
            // Mixed needs both sides, with the other at least as many as `side`.
            if same > other + left {
                return false;
            }
            if same > 0 && other >= same + left {
                return true;
            }
        }
        same > 0 && other > 0 && other >= same
    }

    /// The only vote a single projected planar polygon can cast. Use the integrator's
    /// signed sweep ∮ (u − u_ref) dv. On a straight edge u is affine and dv constant,
    /// so the midpoint gives the sweep exactly in real arithmetic. Leave uncertain
    /// signs, other trims and winding loops to the published integration.
    fn polygon_side(&self, face: usize) -> Option<FaceSide> {
        let fc = &self.faces[face];
        let (Surface::Plane { frame }, [lp]) = (&fc.surface, fc.loops.as_slice()) else {
            return None;
        };
        if lp.vertex.is_some()
            || self.declared_boundary(face).is_some()
            || (geom::dot(frame.x, frame.x) - 1.).abs() > 1e-9
            || (geom::dot(frame.y, frame.y) - 1.).abs() > 1e-9
            || geom::dot(frame.x, frame.y).abs() > 1e-9
        {
            return None;
        }
        let uv = &self.uv_loops(face)?[0];
        let &(u_ref, _) = uv.points.first()?;
        if uv.points.last() != uv.points.first() || uv.winds_v {
            return None;
        }
        let mut swept = 0.;
        let mut scale =
            geom::norm(frame.origin) + geom::norm(self.face_mass_origin(face)?) + u_ref.abs();
        for &(e, forward) in &lp.edges {
            let curve = &self.edges[e].curve;
            let (a, b) = self.edge_interval(e);
            let extent = match curve {
                geom::Curve::Line { origin, dir } => {
                    geom::norm(*origin) + a.abs().max(b.abs()) * geom::norm(*dir)
                }
                geom::Curve::Nurbs(c) if c.degree() == 1 && c.weights() == [1., 1.] => {
                    let (lo, hi) = c.domain();
                    if curve.period().is_some()
                        || a.min(b) < lo
                        || a.max(b) > hi
                        || lo.abs().max(hi.abs()) > 2. * (hi - lo)
                    {
                        return None;
                    }
                    geom::norm(c.control_points()[0]) + geom::norm(c.control_points()[1])
                }
                _ => return None,
            };
            scale = scale.max(extent);
            let t = 0.5 * (a + b);
            let p = curve.value(t);
            let [u, v, _] = frame.to_local(p);
            let spans = (f64::INFINITY, f64::INFINITY);
            let (_, dv) = super::uv_velocity(&fc.surface, spans, u, v, p, curve.derivative(t));
            swept += (u - u_ref) * dv * if forward { b - a } else { a - b };
        }
        // Allow for rounding of world coordinates (also on a recentred retry), up to
        // four panels of 21 nodes per edge at maximum refinement, and the loop sum.
        let n = lp.edges.len() as f64;
        let nodes = (4 * 21 * (1 << super::MAX_DEPTH)) as f64;
        let roundoff = 32. * f64::EPSILON * (nodes + n) * n * scale.max(1.).powi(2);
        if !(swept.is_finite() && swept.abs() > roundoff) {
            return None;
        }
        let recorded = Recorded {
            directions: vec![(0, swept.signum())],
            geometric: false,
            holes: None,
            walks: Vec::new(),
        };
        Some(self.face_side(face, &recorded))
    }

    /// Whether every bounding loop of the face was integrated over the side its own sense
    /// gives it as written: the region the face's own record describes.
    fn takes_its_written_side(&self, face: usize) -> bool {
        let Some(recorded) = self.recorded(face) else {
            return false;
        };
        let sense = if self.faces[face].reversed { -1.0 } else { 1.0 };
        let once = self.boundary_uses(face);
        recorded.geometric
            || recorded.directions.iter().all(|&(i, d)| {
                d == sense
                    || !self.faces[face].loops[i]
                        .edges
                        .iter()
                        .any(|&(e, _)| once(e))
            })
    }

    /// Whether any boundary edge of the face, on a surface periodic in u or v, winds a
    /// different number of turns than the polyline the integration unwrapped into parameter
    /// space (`turns_differ`).
    fn boundary_breaks_contract(&self, face: usize) -> bool {
        let fc = &self.faces[face];
        let periods = self.periods(face);
        if periods.iter().all(Option::is_none) {
            return false;
        }
        let boundary = self.measured_boundary(face);
        let once = self.boundary_uses(face);
        fc.loops.iter().flat_map(|lp| &lp.edges).any(|&(e, _)| {
            if !once(e) {
                return false;
            }
            let ed = &self.edges[e];
            let line = boundary
                .and_then(|b| b.edges.get(&e))
                .and_then(|trim| trim.samples(&fc.surface, ed))
                .map_or(ed.samples.as_slice(), |s| s.points.as_slice());
            self.turns_differ(face, periods, e, line)
        })
    }

    fn periods(&self, face: usize) -> [Option<f64>; 2] {
        use std::f64::consts::TAU;
        match &self.faces[face].surface {
            Surface::Cylinder { .. } | Surface::Cone { .. } => [Some(TAU), None],
            Surface::Torus { .. } => [Some(TAU), Some(TAU)],
            Surface::Freeform { .. } | Surface::Offset(_) => {
                let (u, v) = self.face_closed_spans(face);
                [u.is_finite().then_some(u), v.is_finite().then_some(v)]
            }
            _ => [None, None],
        }
    }

    /// A circle swept about an axis in its plane, with its centre off that axis.
    /// Away from the poles a point determines its meridian uniquely: the two
    /// candidate radii r and -r cannot both lie on the circle at the same height.
    pub(super) fn circular_meridian(&self, face: usize) -> bool {
        use crate::brep::{RawProfile, SweptSource};
        let Some(SweptSource::Revolution {
            profile:
                RawProfile::Circle {
                    origin,
                    frame,
                    radius,
                },
            location,
            axis: Some(axis),
            ..
        }) = self.face_swept(face)
        else {
            return false;
        };
        let (Some(n), Some(z)) = (frame.axis.and_then(geom::unit), geom::unit(*axis)) else {
            return false;
        };
        let centre = geom::sub(*origin, *location);
        geom::dot(n, z).abs() <= 1e-12
            && geom::dot(n, centre).abs() <= 1e-12 * radius
            && geom::norm(geom::cross(centre, z)) > 1e-7 * radius
    }

    /// Whether `line`, the polyline standing for edge `e` on the face's surface, and the
    /// exact edge curve turn a different number of times round a periodic parameter. The
    /// integration unwraps the polyline by the nearest turn between consecutive points, which
    /// is right only while the curve moves less than half a period between them (a helix
    /// sampled at whole turns loses them all, #594). The exact curve is walked densely enough
    /// that no step can: 8(p + 1) steps per polynomial span of a degree-p spline (its angle
    /// about an axis turns at most p/2 times in a span), 64 per turn of a conic, 16 along a
    /// line. Increments at a singular point (an apex, a pole), where the parameter is
    /// arbitrary, are read in neither walk.
    fn turns_differ(&self, face: usize, periods: [Option<f64>; 2], e: usize, line: &[V3]) -> bool {
        use geom::Curve;
        let surface = &self.faces[face].surface;
        let ed = &self.edges[e];
        if line.len() < 2 {
            return false;
        }
        let (a, b) = edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
        let steps: Vec<f64> = match &ed.curve {
            Curve::Nurbs(c) => {
                let per = 8 * (c.degree() + 1);
                let (lo, hi) = (a.min(b), a.max(b));
                let mut knots: Vec<f64> = std::iter::once(lo)
                    .chain(c.breaks().into_iter().filter(|&k| k > lo && k < hi))
                    .chain(std::iter::once(hi))
                    .collect();
                if b < a {
                    knots.reverse();
                }
                let mut out = vec![knots[0]];
                for w in knots.windows(2) {
                    out.extend((1..=per).map(|k| w[0] + (w[1] - w[0]) * k as f64 / per as f64));
                }
                out
            }
            Curve::Line { .. } => (0..=16)
                .map(|k| a + (b - a) * f64::from(k) / 16.0)
                .collect(),
            _ => {
                let n = ((b - a).abs() / std::f64::consts::TAU * 64.0)
                    .ceil()
                    .max(16.0) as usize;
                (0..=n).map(|k| a + (b - a) * k as f64 / n as f64).collect()
            }
        };
        let exact: Vec<V3> = steps.iter().map(|&t| ed.curve.value(t)).collect();
        // Invert each sample once for both periodic coordinates. Only seed from the
        // last sample where the meridian is unique, and check the fit even there.
        let meridian = self.circular_meridian(face);
        // A diameter revolution covers the sphere twice. Start both walks
        // on the meridian proved for this edge, or two equally good inverse
        // fits can give the exact arc and its samples different turn counts.
        let sector_seed = match self.cache[face].mass.get().map(|m| m.method) {
            Some(super::BoundaryMethod::Rectangle(super::Rectangle::MeridianSector(bounds))) => {
                let fc = &self.faces[face];
                fc.loops[0]
                    .edges
                    .iter()
                    .find(|&&(id, _)| id == e)
                    .map(|&(_, forward)| {
                        let right = forward != fc.reversed;
                        (f64::from(bounds[usize::from(right)]), 1.)
                    })
            }
            _ => None,
        };
        let walk = |points: &[V3]| -> Option<[f64; 2]> {
            let (mut previous, mut total) = (None::<[f64; 2]>, [0.; 2]);
            for &p in points {
                let scale = 1.0 + geom::norm(p);
                let (uv, su, sv) = match surface {
                    Surface::Freeform {
                        kind: "REVOLUTION",
                        surface: s,
                    } if periods[0].is_some() => {
                        let hint = previous
                            .filter(|_| meridian || sector_seed.is_some())
                            .map(|[u, v]| (u, v))
                            .or(sector_seed);
                        revolution_sample(s, p, hint)
                    }
                    _ => {
                        let (u, v) = surface.parameters(p, None)?;
                        let (su, sv) = surface.partials(u, v);
                        ([u, v], su, sv)
                    }
                };
                if geom::norm(su) <= 1e-7 * scale || geom::norm(sv) <= 1e-7 * scale {
                    previous = None;
                    continue;
                }
                if let Some(q) = previous {
                    for (k, period) in periods.iter().enumerate() {
                        if let Some(period) = period {
                            let d = uv[k] - q[k];
                            total[k] += d - period * (d / period).round();
                        }
                    }
                }
                previous = Some(uv);
            }
            Some(total)
        };
        let (Some(e), Some(p)) = (walk(&exact), walk(line)) else {
            return false;
        };
        periods
            .iter()
            .enumerate()
            .any(|(k, period)| period.is_some_and(|period| (e[k] - p[k]).abs() > 0.5 * period))
    }

    /// Whether the face's measured region reaches a free side of its surface (a side of the
    /// parameter rectangle neither glued nor collapsed, or infinity along a cylinder or cone)
    /// away from its edges. A face's region is bounded by its edges, so such a region is not
    /// the face. A plane's parity regions are bounded by the loops; a surface it cannot probe
    /// is taken to reach one.
    fn domain_reaches_free_side(&self, face: usize) -> bool {
        const PROBES: usize = 32;
        let fc = &self.faces[face];
        let surface = &fc.surface;
        if matches!(surface, Surface::Plane { .. }) {
            return false;
        }
        let Some(domain) = self.domain_on(face, self.measured_boundary(face)) else {
            return true;
        };
        let probe = |k: usize| (k as f64 + 0.5) / PROBES as f64;
        match *surface {
            Surface::Cylinder { .. } | Surface::Cone { .. } => {
                let (v0, v1) = domain.v_range();
                let span = (v1 - v0).max(1.0);
                // Never across a cone's apex, onto its other nappe.
                let apex = match *surface {
                    Surface::Cone {
                        radius, semi_angle, ..
                    } => Some(-radius / semi_angle.sin()),
                    _ => None,
                };
                (0..PROBES).any(|k| {
                    let u = std::f64::consts::TAU * probe(k);
                    [v1 + 4.0 * span, v0 - 4.0 * span].into_iter().any(|v| {
                        !apex.is_some_and(|a| (v - a) * (v0 - a) < 0.0) && domain.contains(u, v)
                    })
                })
            }
            _ if let Some(s) = surface.chart() => {
                let spans = self.face_closed_spans(face);
                let (u0, u1, v0, v1) = s.domain();
                let (lo, hi) = s.control_bounds();
                let tiny = 1e-9 * geom::dist(lo, hi).max(f64::MIN_POSITIVE);
                let collapsed = |f: &dyn Fn(f64) -> V3| {
                    let first = f(0.0);
                    (1..=8).all(|k| geom::dist(f(f64::from(k) / 8.0), first) <= tiny)
                };
                let near_edge = |p: V3| {
                    fc.loops.iter().flat_map(|lp| &lp.edges).any(|&(e, _)| {
                        self.edges[e]
                            .samples
                            .windows(2)
                            .any(|w| segment_distance(p, w[0], w[1]) <= 4.0 * CHORD_TOLERANCE)
                    })
                };
                let (du, dv) = (1e-7 * (u1 - u0), 1e-7 * (v1 - v0));
                let side = |fixed_u: bool, at: f64| {
                    (0..PROBES).any(|k| {
                        let (u, v) = if fixed_u {
                            (at, v0 + (v1 - v0) * probe(k))
                        } else {
                            (u0 + (u1 - u0) * probe(k), at)
                        };
                        domain.contains(u, v) && !near_edge(s.value(u, v))
                    })
                };
                (spans.0.is_infinite()
                    && (!collapsed(&|t| s.value(u0, v0 + (v1 - v0) * t)) && side(true, u0 + du)
                        || !collapsed(&|t| s.value(u1, v0 + (v1 - v0) * t)) && side(true, u1 - du)))
                    || (spans.1.is_infinite()
                        && (!collapsed(&|t| s.value(u0 + (u1 - u0) * t, v0))
                            && side(false, v0 + dv)
                            || !collapsed(&|t| s.value(u0 + (u1 - u0) * t, v1))
                                && side(false, v1 - dv)))
            }
            _ => true,
        }
    }

    /// Whether the face's sense contradicts its own edges (#619): its integrated region, taken
    /// loop by loop, cannot hold its other edges. On a sphere see `sphere_loops_contradict`. A
    /// spindle torus (minor ≥ major) is measured on its outer sheet, which, like a sphere, a
    /// parallel circle splits in two: a run of a loop's bounding edges that is a whole parallel
    /// gives the face the side (v above or below it) its integration took, and every other edge
    /// of the face must lie on that side. A two-circle band whose sense alone is flipped is
    /// measured as the two caps outside it, which are not one face. A ring torus's parallel
    /// splits nothing; a face bounded only by whole parallels there is tested against the
    /// winding number of its shell instead (`ring_band_against_its_shell`, #626).
    pub(super) fn sense_contradicts_edges(&self, face: usize) -> bool {
        if self.sphere_loops_contradict(face) {
            return true;
        }
        let Surface::Torus {
            frame,
            major,
            minor,
        } = self.faces[face].surface
        else {
            return false;
        };
        if !(major > 0.0 && minor > 0.0 && minor.is_finite()) {
            return false;
        }
        let Some(recorded) = self.recorded(face) else {
            return false;
        };
        // The outer sheet's (u, v): the angle about the axis, and the profile angle from the
        // equator, which stays within (−π, π) on a spindle's outer sheet.
        let uv = |p: V3| {
            let q = geom::sub(p, frame.origin);
            let (x, y, z) = (
                geom::dot(q, frame.x),
                geom::dot(q, frame.y),
                geom::dot(q, frame.z),
            );
            (y.atan2(x), z.atan2(x.hypot(y) - major))
        };
        let tolerance =
            (1e-6 * minor + self.file_uncertainty().unwrap_or(geom::COORD_FLOOR)) / minor;
        let fc = &self.faces[face];
        let runs = self.bounding_runs(face);
        // Each run that is a whole parallel: its edges, its profile angle, the side its
        // integration took (above: towards increasing v), and the angle about the axis it
        // starts at.
        let parallels: Vec<Parallel<'_>> = runs
            .iter()
            .filter_map(|(i, run)| {
                let mut ds = recorded
                    .directions
                    .iter()
                    .filter(|x| x.0 == *i)
                    .map(|x| x.1);
                let d = ds.next()?;
                if ds.any(|other| other != d) {
                    return None;
                }
                // The run's turn about the axis and its profile angle, from its samples in
                // order.
                let (mut turn, mut previous, mut start) = (0.0, None::<f64>, None::<f64>);
                let mut v_range = (f64::INFINITY, f64::NEG_INFINITY);
                for &(e, forward) in run {
                    let samples = &self.edges[e].samples;
                    let ordered: Box<dyn Iterator<Item = &V3>> = if forward {
                        Box::new(samples.iter())
                    } else {
                        Box::new(samples.iter().rev())
                    };
                    for &p in ordered {
                        let (u, v) = uv(p);
                        if let Some(q) = previous {
                            let du = u - q;
                            turn += du - TAU * (du / TAU).round();
                        }
                        previous = Some(u);
                        start.get_or_insert(u);
                        v_range = (v_range.0.min(v), v_range.1.max(v));
                    }
                }
                // Only a whole parallel: one full turn at one profile angle.
                ((turn.abs() - TAU).abs() <= 1e-6 && v_range.1 - v_range.0 <= tolerance).then(
                    || {
                        let level = 0.5 * (v_range.0 + v_range.1);
                        // The region lies to the left of a run turning in +u, in (u, v):
                        // above it.
                        (
                            run.as_slice(),
                            level,
                            turn.signum() * d > 0.0,
                            start.unwrap_or(0.0),
                        )
                    },
                )
            })
            .collect();
        if minor < major {
            return parallels.len() == runs.len()
                && self.ring_band_against_its_shell(face, &parallels, tolerance);
        }
        parallels.iter().any(|&(run, level, above, _)| {
            fc.loops
                .iter()
                .flat_map(|other| &other.edges)
                .filter(|&&(e, _)| !run.iter().any(|x| x.0 == e))
                .flat_map(|&(e, _)| &self.edges[e].samples)
                .any(|&p| {
                    let v = uv(p).1;
                    if above {
                        v < level - tolerance
                    } else {
                        v > level + tolerance
                    }
                })
        })
    }

    /// Whether a ring-torus face bounded only by whole parallels lies against its shell
    /// (#626). A ring torus's parallel splits nothing, so a band whose sense alone is flipped is
    /// the rest of the torus, one face again, and nothing in the face itself shows it. Two
    /// checks:
    /// - the region its parallels' sides give is one interval of v, and the face's measured
    ///   area is that interval's (else the integration measured some other region);
    /// - the shell around it bounds a solid: a point just outside the face, along its normal,
    ///   has winding number 0. The winding number is counted by signed ray crossings against
    ///   the faces as measured: the torus face's within that interval, the others' within their
    ///   trims (only where the others are on open surfaces, whose trims are their regions).
    ///   Points are taken across the interval, at its parallels, and at its extremes along
    ///   and radially from the axis (where a tube poking only slightly through a neighbouring
    ///   cylinder, cone or plane first shows; the offset is kept inside such a poke); a decided
    ///   winding number other than 0 refuses.
    ///
    /// A flipped band whose complement still bounds a solid (the solid as written less the
    /// whole tube, where the tube lies inside it) is that solid, and keeps its literal value.
    fn ring_band_against_its_shell(
        &self,
        face: usize,
        parallels: &[Parallel<'_>],
        tolerance: f64,
    ) -> bool {
        const DIRECTIONS: [V3; 5] = [
            [0.5773, 0.6123, 0.5401],
            [-0.4364, 0.8018, 0.4082],
            [0.7061, -0.3015, 0.6396],
            [-0.6247, -0.5217, -0.5812],
            [0.2673, 0.5345, -0.8018],
        ];
        let Surface::Torus {
            frame,
            major,
            minor,
        } = self.faces[face].surface
        else {
            return false;
        };
        let Some(solid) = self.faces[face].solid.filter(|&s| s < self.solids.len()) else {
            return false;
        };
        let others: Vec<usize> = self.solids[solid]
            .faces
            .iter()
            .copied()
            .filter(|&f| f != face)
            .collect();
        if parallels.len() < 2 || others.iter().any(|&f| self.surface_closed(f)) {
            return false;
        }
        // The measured region in v: from each parallel, on its side, to the next parallel.
        let ahead = |from: f64, to: f64, above: bool| {
            let d = if above { to - from } else { from - to };
            d.rem_euclid(TAU)
        };
        let reach = |level: f64, above: bool| {
            parallels
                .iter()
                .map(|&(_, other, _, _)| ahead(level, other, above))
                .filter(|&d| d > tolerance)
                .fold(TAU, f64::min)
        };
        // Some(inside) for a profile angle, None within the tolerance of a parallel.
        let inside = |v: f64| {
            if parallels.iter().any(|&(_, level, _, _)| {
                let d = (v - level).rem_euclid(TAU);
                d.min(TAU - d) <= 4.0 * tolerance
            }) {
                return None;
            }
            Some(
                parallels
                    .iter()
                    .any(|&(_, level, above, _)| ahead(level, v, above) < reach(level, above)),
            )
        };
        let at = |u: f64, v: f64| {
            let (su, cu) = u.sin_cos();
            let radial = geom::add(geom::scale(frame.x, cu), geom::scale(frame.y, su));
            geom::add(
                frame.origin,
                geom::add(
                    geom::scale(radial, major + minor * v.cos()),
                    geom::scale(frame.z, minor * v.sin()),
                ),
            )
        };
        let profile = |q: V3| {
            let q = geom::sub(q, frame.origin);
            let z = geom::dot(q, frame.z);
            let rho = geom::norm(geom::sub(q, geom::scale(frame.z, z)));
            z.atan2(rho - major)
        };
        let normal = |f: usize, q: V3| {
            let (u, v) = self.faces[f].surface.parameters(q, None)?;
            self.face_normal(f, u, v)
        };
        let caster = crate::rays::RayCaster::for_faces(self, others.clone());
        let extent = caster.bounds().diagonal() + 2.0 * (major + minor);
        // The shell's winding number about `p` along `dir`; None where the ray is not clean.
        let winding = |p: V3, dir: V3| -> Option<i64> {
            let t_max = 2.0 * (extent + geom::dist(p, frame.origin));
            let mut w = 0i64;
            let mut count = |n: V3| {
                let c = geom::dot(n, dir);
                (c.abs() > 1e-3).then(|| w += if c > 0.0 { 1 } else { -1 })
            };
            for hit in caster.clean_hits(p, dir, t_max)? {
                let q = geom::add(p, geom::scale(dir, hit.t));
                count(normal(hit.face, q)?)?;
            }
            let (ts, tangent) = self.faces[face].surface.ray_hits(p, dir, t_max)?;
            if tangent {
                return None;
            }
            for t in ts {
                let q = geom::add(p, geom::scale(dir, t));
                if inside(profile(q))? {
                    count(normal(face, q)?)?;
                }
            }
            Some(w)
        };
        let (_, level, above, _) = parallels[0];
        let length = reach(level, above);
        // The measured region is the interval of v the parallels' sides give: one interval,
        // reached from every parallel, whose area (2πr ∫ (R + r cos v) dv) the face's measured
        // area must be. Otherwise the integration measured some other region.
        let (low, high) = if above {
            (level, level + length)
        } else {
            (level - length, level)
        };
        let one_interval = parallels.iter().all(|&(_, other, side, _)| {
            let back = reach(other, side);
            let end = if side { other + back } else { other - back };
            let ends = |a: f64, b: f64| {
                let d = (a - b).rem_euclid(TAU);
                d.min(TAU - d) <= 4.0 * tolerance
            };
            // Each parallel is an end of the interval, and its side runs into it.
            (ends(other, low) && ends(end, high) && side)
                || (ends(other, high) && ends(end, low) && !side)
        });
        let area = TAU * minor * (major * (high - low) + minor * (high.sin() - low.sin()));
        let measured = self.raw_face_terms(face).map(|t| t[0]);
        if !one_interval || !measured.is_some_and(|m| (m - area).abs() <= 1e-6 * area.max(m.abs()))
        {
            return true;
        }
        let h = 1e-3 * minor;
        // Where to look: a grid across the interval; the region's extremes along the axis and
        // radially (v = 0, ±π/2, π: where a coaxial cylinder or cone, or a plane square to the
        // axis, is first poked through), each moved to the interval's nearer end when outside
        // it; and the parallels themselves, on the measured side.
        let step = 64.0 * tolerance;
        let (start, end) = if above {
            (low + step, high - step)
        } else {
            (high - step, low + step)
        };
        let mut vs: Vec<f64> = (1..12)
            .map(|k| level + if above { 1.0 } else { -1.0 } * length * f64::from(k) / 12.0)
            .collect();
        vs.extend([start, end]);
        for target in [0.0, 0.5 * PI, PI, -0.5 * PI] {
            vs.push(match inside(target) {
                Some(true) => target,
                _ => {
                    let gap = |v: f64| {
                        let d = (target - v).rem_euclid(TAU);
                        d.min(TAU - d)
                    };
                    if gap(start) <= gap(end) { start } else { end }
                }
            });
        }
        vs.iter().any(|&v| {
            [0.37, 3.3].iter().any(|&u: &f64| {
                let x = at(u, v);
                let Some(n) = normal(face, x) else {
                    return false;
                };
                // Just outside the face, but not past another face's surface where the torus
                // pokes through it by less than h: halfway into the poke.
                let offset = others
                    .iter()
                    .filter_map(|&f| {
                        let (pu, pv) = self.faces[f].surface.parameters(x, None)?;
                        let q = self.faces[f].surface.value(pu, pv);
                        let depth = geom::dot(geom::sub(x, q), self.face_normal(f, pu, pv)?);
                        (depth > 1e-9 * minor).then_some(0.5 * depth)
                    })
                    .fold(h, f64::min);
                let p = geom::add(x, geom::scale(n, offset));
                // Two clean rays agreeing, and none disagreeing, decide.
                let mut seen: Option<i64> = None;
                let mut agreed = 0;
                for dir in DIRECTIONS {
                    let Some(dir) = geom::unit(dir) else { continue };
                    match (winding(p, dir), seen) {
                        (None, _) => {}
                        (Some(w), None) => {
                            seen = Some(w);
                            agreed = 1;
                        }
                        (Some(w), Some(s)) if w == s => agreed += 1,
                        (Some(_), Some(_)) => return false,
                    }
                }
                agreed >= 2 && seen != Some(0)
            })
        })
    }

    /// Whether the net refuses the face ([`Part::net_refusal`]).
    pub(super) fn net_refused(&self, face: usize) -> bool {
        self.net_refusal(face).is_some()
    }
}

/// Beside a pole Newton can settle on the opposite meridian (#791). A change
/// of branch then looks like half a turn, with rounding deciding which way.
/// Retry a clear miss half a turn away, keeping only a foot that is not itself
/// a miss (a writer's fitted edge lies up to 1e-8 off the surface). A real half
/// turn still counts.
pub(super) fn revolution_sample(
    s: &crate::nurbs::NurbsSurface,
    p: V3,
    hint: Option<(f64, f64)>,
) -> ([f64; 2], V3, V3) {
    let scale = 1.0 + geom::norm(p);
    let sample = |seed| {
        let (u, v) = s.invert(p, seed);
        let (q, su, sv) = s.value_and_partials(u, v);
        (([u, v], su, sv), geom::dist(q, p))
    };
    if hint.is_some() {
        let (near, error) = sample(hint);
        if error <= 1e-12 * scale {
            return near;
        }
    }
    let (first, error) = sample(None);
    if error > 1e-7 * scale {
        let [u, v] = first.0;
        let (lo, hi, _, _) = s.domain();
        let half = 0.5 * (hi - lo);
        let opposite = if u < lo + half { u + half } else { u - half };
        let (other, error) = sample(Some((opposite, v)));
        if error <= 1e-7 * scale {
            return other;
        }
    }
    first
}

fn segment_distance(p: V3, a: V3, b: V3) -> f64 {
    let ab = geom::sub(b, a);
    let length = geom::dot(ab, ab);
    let t = if length > 0.0 {
        (geom::dot(geom::sub(p, a), ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    geom::dist(p, geom::add(a, geom::scale(ab, t)))
}

#[cfg(test)]
mod tests {
    use super::super::INTEGRAND_EVALUATIONS as EVALS;
    use super::*;
    use crate::brep::{Face, Loop};
    use crate::nurbs::NurbsSurface;
    use crate::volume::tests::{extruded_sheet, line_edge, polygon_ring};

    /// A circular profile crossing its axis gives a spindle. On the meridian from
    /// the equator to a pole the azimuth is constant, even beside the pole (#791).
    #[test]
    fn a_meridian_ending_at_a_pole_does_not_turn() {
        let circle = [
            (1., 0.),
            (1., 1.),
            (0., 1.),
            (-1., 1.),
            (-1., 0.),
            (-1., -1.),
            (0., -1.),
            (1., -1.),
            (1., 0.),
        ];
        let knots = vec![0., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 4.];
        let weight = |i: usize| {
            if i.is_multiple_of(2) {
                1.0
            } else {
                std::f64::consts::FRAC_1_SQRT_2
            }
        };
        let (major, minor) = (18.0_f64, 20.0_f64);
        let grid = circle
            .iter()
            .map(|&(c, s)| {
                circle
                    .iter()
                    .map(|&(x, y)| {
                        let r = major + minor * x;
                        [r * c, r * s, minor * y]
                    })
                    .collect()
            })
            .collect();
        let weights = (0..9)
            .map(|i| (0..9).map(|j| weight(i) * weight(j)).collect())
            .collect();
        let surface = Surface::Freeform {
            kind: "REVOLUTION",
            surface: Box::new(
                NurbsSurface::new(2, 2, grid, weights, knots.clone(), knots).unwrap(),
            ),
        };
        let curve = geom::Curve::Circle {
            frame: geom::Frame::new([major, 0., 0.], [1., 0., 0.], [0., 0., 1.], [0., -1., 0.]),
            radius: minor,
        };
        let pole = (-major / minor).acos();
        for sign in [1., -1.] {
            let (a, b) = (curve.value(0.), curve.value(sign * pole));
            let line = crate::sampling::sample_edge(&curve, a, b, sign > 0., false);
            let edge = crate::brep::Edge::new(curve.clone(), a, b, (0, 1), sign > 0., line);
            let face = Face::new(surface.clone(), vec![Loop::new(vec![(0, true)])]);
            let part = Part::new(vec![face], vec![edge], vec![]);
            assert!(!part.boundary_breaks_contract(0), "sign {sign}");
        }

        // On a parallel, a genuine half-turn followed by two quarter-turns
        // unwraps to zero instead of one turn. Dropping the half-turn would
        // leave only half a turn of disagreement and miss the alias.
        let parallel = geom::Curve::Circle {
            frame: geom::Frame::new([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
            radius: major + minor,
        };
        let line = [0., 2., 3., 4.].map(|u| surface.value(u, 0.));
        let edge = crate::brep::Edge::new(parallel, line[0], line[3], (0, 0), true, line.to_vec());
        let face = Face::new(surface, vec![Loop::new(vec![(0, true)])]);
        let part = Part::new(vec![face], vec![edge], vec![]);
        assert!(part.boundary_breaks_contract(0));
    }

    /// Turn contract: the torus rims of a ring elbow, sampled densely, turn as their circles do;
    /// stepped by 4π/3 (more than half a turn between points, as a helix seeded at whole turns
    /// is, #594) the polyline unwraps to a turn the other way, and is refused.
    #[test]
    fn a_polyline_stepping_over_half_a_turn_breaks_the_contract() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/torus_elbow_seamless_reversed_bound.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let face = part
            .faces
            .iter()
            .position(|f| matches!(f.surface, Surface::Torus { .. }))
            .unwrap();
        let periods = part.periods(face);
        let rims: Vec<usize> = part.faces[face]
            .loops
            .iter()
            .map(|lp| lp.edges[0].0)
            .collect();
        assert_eq!(rims.len(), 2);
        for e in rims {
            let edge = &part.edges[e];
            assert!(
                !part.turns_differ(face, periods, e, &edge.samples),
                "edge {e}"
            );
            let geom::Curve::Circle { frame, radius } = edge.curve else {
                panic!("the rims are circles");
            };
            let aliased: Vec<V3> = (0..=3)
                .map(|k| {
                    let (s, c) = (4.0 * std::f64::consts::PI / 3.0 * f64::from(k)).sin_cos();
                    std::array::from_fn(|i| {
                        frame.origin[i] + radius * (c * frame.x[i] + s * frame.y[i])
                    })
                })
                .collect();
            assert!(part.turns_differ(face, periods, e, &aliased), "edge {e}");
        }
        assert!(!part.boundary_breaks_contract(face));
    }

    /// A plane's verdict counts only the open faces that decide it (#668): on a block with a
    /// through hole, seven planes outvote the two cylinders, so asking every plane's mass
    /// integrates neither cylinder.
    #[test]
    fn a_planes_verdict_integrates_only_the_faces_deciding_it() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/golden_simple_through_hole.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let (planes, others): (Vec<usize>, Vec<usize>) = (0..part.faces.len())
            .partition(|&f| matches!(part.faces[f].surface, Surface::Plane { .. }));
        assert_eq!((planes.len(), others.len()), (7, 2));
        for &f in &planes {
            assert!(part.face_mass(f).is_some(), "plane {f}");
        }
        for &f in &others {
            assert!(
                part.cache[f].mass.get().is_none(),
                "face {f} was integrated"
            );
        }
        assert!(part.solid_mass(0).is_some());
    }

    #[test]
    fn recovering_one_block_face_integrates_only_that_face() {
        let axes = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let p = [[0., 0., 0.], [4., 0., 0.], [4., 1., 0.], [0., 1., 0.]];
        let edges = (0..4)
            .map(|i| line_edge(p[i], p[(i + 1) % 4], (i, (i + 1) % 4)))
            .collect();
        let lp = Loop::new((0..4).map(|i| (i, true)).collect());
        let mut block = extruded_sheet(axes, edges, vec![lp], [0., 0., 2.]);
        let poles = vec![vec![p[0], p[3]], vec![p[1], p[2]]];
        let knots = vec![0., 0., 1., 1.];
        let patch = NurbsSurface::new(1, 1, poles, vec![vec![1.; 2]; 2], knots.clone(), knots);
        block.faces[0].surface = Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(patch.unwrap()),
        };
        let part = Part::new(block.faces, block.edges, block.solids);
        assert!(matches!(part.recovered(0), Some(Surface::Plane { .. })));
        let integrated = part.cache.iter().filter(|c| c.mass.get().is_some()).count();
        assert_eq!(integrated, 1);
        // The polygon's vote, where it gives one, is the side the integration publishes.
        let agrees = |part: &Part| {
            let polygons: Vec<_> = (0..part.faces.len())
                .map(|f| part.polygon_side(f))
                .collect();
            assert_eq!(polygons.iter().filter(|p| p.is_some()).count(), 5);
            (0..part.faces.len()).all(|f| {
                part.face_mass(f);
                polygons[f].is_none() || polygons[f] == part.published_side(f)
            })
        };
        assert!(agrees(&part));

        // Reversing the spline and two planes ties the vote. The shortcut must
        // leave this to the same count as a full polarity check.
        let mut faces = part.faces;
        for f in &mut faces[..3] {
            f.reversed = !f.reversed;
        }
        let mixed = Part::new(faces, part.edges, part.solids);
        assert_eq!(mixed.net_refusal(0), Some("sense"));
        assert_eq!(mixed.solid_polarity(0), Polarity::Mixed(None));
        assert!(mixed.recovered(0).is_none());
        assert!(agrees(&mixed));
    }

    #[test]
    fn bspline_face_mass_stops_once_majority_is_decided_and_matches_full_polarity() {
        let (n, ax) = (259, ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]));
        let p = polygon_ring(n, [0.0; 2], 10.0, 0.0);
        let e = (0..n)
            .map(|i| line_edge(p[i], p[(i + 1) % n], (i, (i + 1) % n)))
            .collect();
        let lp = Loop::new((0..n).map(|i| (i, true)).collect());
        let raw = extruded_sheet(ax, e, vec![lp], [0., 0., 10.]);
        let (mut faces, raw_edges, solids) = (raw.faces, raw.edges, raw.solids);
        let (w, kv) = (vec![vec![1.; 2]; 2], vec![0., 0., 1., 1.]);
        let patch = |a: V3, b: V3, z0: f64, z1: f64, nrm: V3| {
            let flip = geom::dot(nrm, [b[1] - a[1], a[0] - b[0], 0.]) < 0.;
            let [u, v] = if flip { [b, a] } else { [a, b] };
            let col = |q: V3| vec![[q[0], q[1], z0], [q[0], q[1], z1]];
            let (g, w1, k1, k2) = (vec![col(u), col(v)], w.clone(), kv.clone(), kv.clone());
            let s = NurbsSurface::new(1, 1, g, w1, k1, k2).unwrap();
            let (kind, surface) = ("BSPLINE", Box::new(s));
            Surface::Freeform { kind, surface }
        };
        let has = |e: &[(usize, bool)], k| e.len() == 4 && e.iter().any(|x| x.0 == k);
        let mut bs = Vec::new();
        for k in 0..20 {
            let f = (0..261)
                .find(|&i| has(&faces[i].loops[0].edges, k))
                .unwrap();
            if let Surface::Plane { frame } = faces[f].surface {
                faces[f].surface = patch(p[k], p[k + 1], 0.0, 10.0, frame.z);
                bs.push((f, p[k], p[k + 1], frame.z));
            }
        }
        let mk = |fs: &[Face]| Part::new(fs.to_vec(), raw_edges.clone(), solids.clone());
        let check = |fs: &[Face], qs: &[usize]| {
            let (pt, rf) = (mk(fs), mk(fs));
            let _ = rf.solid_polarity(0);
            let eq =
                |f| (pt.net_refusal(f), pt.face_mass(f)) == (rf.net_refusal(f), rf.face_mass(f));
            assert!(qs.iter().copied().all(eq));
            pt
        };
        let (_, part) = (EVALS.with(|c| c.set(0)), mk(&faces));
        let (got, ev) = (part.face_mass(bs[0].0), EVALS.with(|c| c.get()));
        let done = part.cache.iter().filter(|c| c.mass.get().is_some()).count();
        assert!(got.is_some() && done == 131 && ev < 300_000);
        assert!(bs[1..].iter().all(|x| part.cache[x.0].mass.get().is_none()));
        assert_eq!(got, check(&faces, &[bs[0].0]).face_mass(bs[0].0));
        let mut mixed = faces.clone();
        mixed[bs[1].0].reversed = !mixed[bs[1].0].reversed;
        check(&mixed, &[bs[0].0, bs[1].0]);
        let mut tie = faces;
        let is_p = |i: usize| matches!(tie[i].surface, Surface::Plane { .. });
        let ps: Vec<_> = (0..261).filter(|&i| is_p(i)).collect();
        (0..130).for_each(|j| tie[ps[j]].reversed ^= true);
        tie[ps[130]].surface = Surface::Other { kind: "X" };
        assert_eq!(check(&tie, &[bs[0].0]).net_refusal(bs[0].0), Some("sense"));
        let ((f0, a, b, nrm), d) = (bs[0], geom::sub(bs[0].2, bs[0].1));
        mixed[f0].surface = patch(geom::sub(a, d), geom::add(b, d), -5.0, 15.0, nrm);
        mixed[f0].reversed ^= true;
        check(&mixed, &[f0]);
    }

    /// Split a thin triangle off the lid of a 10 mm cube. Keep its shared edges
    /// running opposite their neighbours, but turn just the triangle's sense.
    fn block_with_opposing_corner(width: f64) -> (Part, usize) {
        let points = [
            [0., width, 0.],
            [0., 0., 0.],
            [0.002, 0., 0.],
            [10., 0., 0.],
            [10., 10., 0.],
            [0., 10., 0.],
        ];
        let n = points.len();
        let edges = (0..n)
            .map(|i| {
                let j = (i + 1) % n;
                line_edge(points[i], points[j], (i, j))
            })
            .collect();
        let axes = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let lp = Loop::new((0..n).map(|i| (i, true)).collect());
        let block = extruded_sheet(axes, edges, vec![lp], [0., 0., 10.]);
        let (mut faces, mut edges, mut solids) = (block.faces, block.edges, block.solids);
        let lid = &mut faces[1].loops[0].edges;
        let (a, b) = (&edges[lid[0].0], &edges[lid[1].0]);
        let diagonal = edges.len();
        edges.push(line_edge(a.start, b.end, (a.vertices.0, b.vertices.1)));
        let mut rim: Vec<_> = lid.splice(..2, [(diagonal, true)]).collect();
        rim.push((diagonal, false));
        let mut corner = faces[1].clone();
        corner.loops = vec![Loop::new(rim)];
        corner.reversed = !corner.reversed;
        let f = faces.len();
        faces.push(corner);
        solids[0].faces.push(f);
        let part = Part::new(faces, edges, solids);
        assert!(part.solid_is_valid(0));
        assert_eq!(
            part.face_side(f, part.recorded(f).unwrap()),
            FaceSide::Oppose
        );
        (part, f)
    }

    #[test]
    fn a_negligible_opposing_sliver_keeps_its_integral_without_a_vote() {
        let (part, f) = block_with_opposing_corner(1e-6);
        assert_eq!(part.net_refusal(f), None);
        assert!((part.face_mass(f).unwrap()[0] - 1e-9).abs() < 1e-18);
        assert_eq!(part.solid_polarity(0), Polarity::Normal);
        let (volume, area) = part.solid_mass(0).unwrap();
        assert!((volume - 1000.).abs() < 1e-10 * 1000.);
        assert!((area - 600.).abs() < 1e-10 * 600.);
    }

    #[test]
    fn the_polygon_pre_check_agrees_with_full_polarity_beside_a_sliver() {
        // Negligible (no vote once integrated) and over budget (an opposing vote).
        for width in [1e-6, 1e-4] {
            let (full, _) = block_with_opposing_corner(width);
            let polarity = full.solid_polarity(0);
            for integrate_sliver_first in [false, true] {
                let (part, f) = block_with_opposing_corner(width);
                if integrate_sliver_first {
                    part.raw_face_terms(f);
                }
                assert!(part.net.polarity.get().is_none_or(|p| p[0].get().is_none()));
                for side in [FaceSide::Agree, FaceSide::Oppose] {
                    let mixed_against = matches!(polarity, Polarity::Mixed(m) if m != Some(side));
                    assert_eq!(
                        part.outvoted(0, side),
                        mixed_against,
                        "width {width}, sliver first {integrate_sliver_first}, {side:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_opposing_sliver_over_budget_still_refuses_the_block() {
        // Still thinner than the chord tolerance.
        let (part, f) = block_with_opposing_corner(1e-4);
        assert!(!part.negligible_sliver(f));
        assert_eq!(part.net_refusal(f), Some("sense"));
        assert_eq!(
            part.solid_polarity(0),
            Polarity::Mixed(Some(FaceSide::Agree))
        );
        assert_eq!(part.solid_mass(0), None);
    }

    #[test]
    fn an_opposing_sliver_over_volume_budget_still_refuses_the_thin_block() {
        let (block, f) = block_with_opposing_corner(1e-6);
        // Compress only the height from 10 mm to 0.01 mm. The lid's corner
        // keeps its chord and area while the solid loses almost all its volume.
        let compress = |mut p: V3| {
            p[2] *= 1e-3;
            p
        };
        let (mut faces, mut edges) = (block.faces, block.edges);
        for face in &mut faces {
            let Surface::Plane { frame } = &mut face.surface else {
                panic!("the block has only axis-aligned planes");
            };
            frame.origin = compress(frame.origin);
        }
        for edge in &mut edges {
            let geom::Curve::Line { origin, dir } = &mut edge.curve else {
                panic!("the block has only lines");
            };
            *origin = compress(*origin);
            *dir = compress(*dir);
            edge.start = compress(edge.start);
            edge.end = compress(edge.end);
            for p in &mut edge.samples {
                *p = compress(*p);
            }
        }
        let part = Part::new(faces, edges, block.solids);
        assert!(part.solid_is_valid(0));
        let (a, b) = ([0., 1e-6, 0.01], [0.002, 0., 0.01]);
        let length = geom::dist(a, b);
        let [area, flux, nx, ny, nz] = part.raw_face_terms(f).unwrap();
        assert!(length > 4.0 * CHORD_TOLERANCE);
        assert!(area <= length * CHORD_TOLERANCE);
        for &(e, _) in &part.faces[f].loops[0].edges {
            assert!(
                part.edges[e]
                    .samples
                    .iter()
                    .all(|&p| { segment_distance(p, a, b) <= CHORD_TOLERANCE })
            );
        }
        assert!(!part.negligible_sliver(f));
        let budget = part.net.sliver_budgets.get().unwrap()[0]
            .get()
            .unwrap()
            .as_ref()
            .unwrap();
        let reach =
            geom::dist(a, budget.centre).max(geom::dist(b, budget.centre)) + CHORD_TOLERANCE;
        let centred = flux - geom::dot(budget.centre, [nx, ny, nz]);
        assert!(area <= budget.area);
        assert!(centred.is_finite());
        assert!(2.0 * centred.abs().max(area * reach) / 3.0 > budget.volume);
        assert_eq!(part.net_refusal(f), Some("sense"));
        assert_eq!(
            part.solid_polarity(0),
            Polarity::Mixed(Some(FaceSide::Agree))
        );
        assert_eq!(part.solid_mass(0), None);
    }

    #[test]
    fn a_negligible_opposing_sliver_on_a_displaced_plane_still_refuses() {
        let (part, f) = block_with_opposing_corner(1e-6);
        let mut faces = part.faces;
        let Surface::Plane { frame } = &mut faces[f].surface else {
            panic!("the corner is planar");
        };
        frame.origin[2] += 1.;
        let part = Part::new(faces, part.edges, part.solids);
        assert!(!part.negligible_sliver(f));
        assert_eq!(part.net_refusal(f), Some("sense"));
        assert_eq!(part.solid_mass(0), None);
    }
}
