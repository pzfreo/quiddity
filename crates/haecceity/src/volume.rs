//! The volume a probe region shares with a solid (`_volume_probe.probe_volume`), measured
//! without a boolean such as OpenCascade's `BRepAlgoAPI_Common`.
//!
//! The shared volume is the integral over height of the shared area of each slice, and that
//! area the integral across the slice of the shared length of lines within it. The length on
//! each line is exact (ray crossings). It bends only where a line passes a corner of the
//! solid ∩ probe arrangement, so both integrals are split at those corners. In height: the two
//! shapes' vertices and edge turning points, and where either shape's edges pierce the other's
//! faces. Across a slice: where either shape's edges cross it, where the line two planar faces
//! (one from each shape) share crosses it, and where a planar face of one shape cuts a curved
//! face of the other within it. Between those breaks, with planar faces only, the length is
//! linear and the area quadratic, so two-point Gauss is exact; curved faces refine adaptively.
//! Two exact shortcuts come first. A full-depth box through a locally rectilinear plate
//! can also use [`plate_panels`].

mod curved;
mod hollow;
mod reach;
mod separate;
mod touching;

use std::cell::Cell;
use std::f64::consts::{PI, TAU};

use super::brep::Edge;
use super::classify::{Classifier, State};
use super::geom::{self, Bounds, COORD_FLOOR, Curve, Frame, Surface, V3};
use super::rays::{RayCaster, ray_meets_box};

/// A probe region: an axis-aligned box, one complete solid, or a planar region
/// swept along a coordinate axis (`Solid.extrude(face, ...)`).
#[non_exhaustive]
pub enum Probe<'a> {
    Box(Bounds),
    Solid(RayCaster<'a>),
    Prism(Prism),
}

/// A planar region normal to coordinate *axis*, swept from `lo` to `hi` along it. The region is
/// given by its boundary loops (outer and holes alike, any orientation: inside is decided by
/// crossing parity); only the two coordinates across *axis* of their points are read.
// Callers build it with a struct literal; a new field is a breaking change.
#[allow(clippy::exhaustive_structs)]
pub struct Prism {
    pub axis: usize,
    pub lo: f64,
    pub hi: f64,
    pub loops: Vec<Vec<PrismEdge>>,
}

/// One boundary edge of a prism's region, as its samples in order, and whether it is a
/// straight segment.
// Callers build it with a struct literal; a new field is a breaking change.
#[allow(clippy::exhaustive_structs)]
pub struct PrismEdge {
    pub points: Vec<V3>,
    pub straight: bool,
}

impl Prism {
    /// The two coordinates across the axis.
    fn across(&self) -> (usize, usize) {
        ((self.axis + 1) % 3, (self.axis + 2) % 3)
    }

    fn segments(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
        let (u, v) = self.across();
        self.loops
            .iter()
            .flatten()
            .flat_map(|e| e.points.windows(2))
            .map(move |w| ([w[0][u], w[0][v]], [w[1][u], w[1][v]]))
    }

    /// The region's area: the largest loop less the others (its holes).
    pub fn area(&self) -> f64 {
        let (u, v) = self.across();
        let mut areas: Vec<f64> = self
            .loops
            .iter()
            .map(|lp| {
                // From one of its own points: absolute coordinates far from the origin leave
                // nothing of a small area.
                let own = lp.iter().find_map(|e| e.points.first()).copied();
                let o = own.unwrap_or([0.0; 3]);
                let twice: f64 = lp
                    .iter()
                    .flat_map(|e| e.points.windows(2))
                    .map(|w| {
                        (w[0][u] - o[u]) * (w[1][v] - o[v]) - (w[1][u] - o[u]) * (w[0][v] - o[v])
                    })
                    .sum();
                0.5 * twice.abs()
            })
            .collect();
        areas.sort_by(|a, b| b.total_cmp(a));
        areas
            .first()
            .map_or(0.0, |outer| outer - areas[1..].iter().sum::<f64>())
    }

    fn bounds(&self) -> Bounds {
        let mut b = Bounds::empty();
        for e in self.loops.iter().flatten() {
            for p in &e.points {
                b.add(*p);
            }
        }
        b.min[self.axis] = self.lo;
        b.max[self.axis] = self.hi;
        b
    }

    /// Where the line `o + t d` crosses the region's boundary, across the axis, sorted, over
    /// the whole line. Half-open at segment ends, so a line through a vertex crosses once.
    fn crossings(&self, o: [f64; 2], d: [f64; 2]) -> Vec<f64> {
        let side = |p: [f64; 2]| d[0] * (p[1] - o[1]) - d[1] * (p[0] - o[0]);
        let dd = d[0] * d[0] + d[1] * d[1];
        let mut ts: Vec<f64> = self
            .segments()
            .filter_map(|(p, q)| {
                let (s0, s1) = (side(p), side(q));
                if (s0 > 0.0) == (s1 > 0.0) {
                    return None;
                }
                let k = s0 / (s0 - s1);
                let x = [p[0] + k * (q[0] - p[0]), p[1] + k * (q[1] - p[1])];
                Some(((x[0] - o[0]) * d[0] + (x[1] - o[1]) * d[1]) / dd)
            })
            .collect();
        ts.sort_by(f64::total_cmp);
        ts
    }

    /// The prism's intervals along a line, within [0, reach].
    fn intervals(&self, origin: V3, dir: V3, reach: f64) -> Vec<(f64, f64)> {
        let a = self.axis;
        let (mut lo, mut hi) = (0.0f64, reach);
        if dir[a].abs() < 1e-300 {
            if origin[a] < self.lo || origin[a] > self.hi {
                return Vec::new();
            }
        } else {
            let (p, q) = (
                (self.lo - origin[a]) / dir[a],
                (self.hi - origin[a]) / dir[a],
            );
            (lo, hi) = (lo.max(p.min(q)), hi.min(p.max(q)));
        }
        if lo >= hi {
            return Vec::new();
        }
        let (u, v) = self.across();
        let (o, d) = ([origin[u], origin[v]], [dir[u], dir[v]]);
        if d[0].hypot(d[1]) < 1e-12 {
            // Along the axis: inside the region or not, by the parity of a ray across it.
            let beyond = self
                .crossings(o, [1.0, 0.0])
                .iter()
                .filter(|&&t| t > 0.0)
                .count();
            return if beyond % 2 == 1 {
                vec![(lo, hi)]
            } else {
                Vec::new()
            };
        }
        self.crossings(o, d)
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|&[enter, leave]| {
                let (a, b) = (enter.max(lo), leave.min(hi));
                (a < b).then_some((a, b))
            })
            .collect()
    }
}

/// Halvings allowed within one interval between breaks, where curved faces bend the length.
const MAX_DEPTH: usize = 10;
/// Bound the cubic plane intersections and the work of nested quadrature
/// when the probe can see overlapping solids. Exhaustion refuses the pass.
const MAX_UNION_PLANES: usize = 32;
const MAX_UNION_LINES: usize = 65_536;
/// A single curved solid can expose many separate bores in each slice.
const MAX_CURVED_LINES: usize = 2_000_000;
/// For one of the passes compared where cylinders cross. Tubes and channels have many outlines:
/// two mitred at a corner can need more than a million lines.
const MAX_CROSSING_LINES: usize = MAX_CURVED_LINES;
/// For a question asked both ways round: the second way gets what the first has left of this. One
/// that used up a whole pass is not asked again, so that a hopeless question doesn't take twice
/// as long.
const MAX_BOTH_WAYS_LINES: usize = MAX_CROSSING_LINES;

thread_local! {
    /// The lines this thread may still use for its question.
    static LINES_LEFT: Cell<usize> = const { Cell::new(usize::MAX) };
    /// Whether a sum didn't settle since this question was asked (L6).
    static UNSETTLED: Cell<bool> = const { Cell::new(false) };
}

/// *ask* with at most *lines* lines, and how many it used.
fn with_lines<T>(lines: usize, ask: impl FnOnce() -> T) -> (T, usize) {
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            LINES_LEFT.set(self.0);
        }
    }
    let _before = Restore(LINES_LEFT.replace(lines));
    let answer = ask();
    (answer, lines - LINES_LEFT.get())
}

const MAX_INTERVAL_CUTS: usize = 512;
const MAX_QUERY_CUTS: usize = 16_384;

#[derive(Default)]
struct CutState {
    total: Cell<usize>,
    fallback: Cell<bool>,
    /// The union needs cuts we cannot provide. Only this refusal can
    /// retry as separate solids, never an unresolved sampling line.
    union_limit: Cell<bool>,
    unres: Cell<bool>,
    doubt: Cell<bool>,
    raw: Cell<bool>,
    altered: Cell<bool>,
    safe: Cell<f64>,
    hw: Cell<f64>,
    /// Widths in mm left out of this pass: of its height, of the slice in hand, and the most of
    /// any slice.
    thin: [Cell<f64>; 3],
}

fn run_with_cuts<T>(
    keep: impl FnOnce(f64) -> Option<T>,
    separate: impl FnOnce() -> T,
    mut f: impl FnMut(CutRef<'_>) -> T,
) -> T {
    let st = CutState::default();
    let out = f(Some(&st));
    if st.union_limit.get() {
        return separate();
    }
    if !st.fallback.get() {
        return out;
    }
    #[cfg(test)]
    tests::FLAT_FALLBACKS.with(|c| c.set(c.get() + 1));
    keep(st.safe.get()).unwrap_or_else(|| f(None))
}

/// The box of points on the probe's own faces. A spline face's ray box is its control net's,
/// which may reach far past the face; every other face's is this one.
fn own_box(probe: &Probe<'_>) -> Bounds {
    let Probe::Solid(p) = probe else {
        return probe.bounds();
    };
    let mut b = Bounds::empty();
    for &f in &p.faces {
        b.merge(&p.part.face_bounds(f));
    }
    b
}

/// The volume shared by a probe whose inset interior meets no air within the solid's box: all of
/// it, unless the probe reaches past that box, where no pass looks. The part inside is measured
/// over the probe's own box.
fn airless_volume_with(s: &Classifier<'_>, p: &Probe<'_>, c: CutRef<'_>) -> Option<f64> {
    let (sb, pb) = (s.rays().bounds(), own_box(p));
    if (0..3).all(|k| pb.min[k] >= sb.min[k] - COORD_FLOOR && pb.max[k] <= sb.max[k] + COORD_FLOOR)
    {
        return probe_volume(p);
    }
    Some(measured_in(s, p, overlap(&sb, &pb)?, 0.0, &|_| false, false, c)?.0[0])
}

type Stop<'a> = &'a dyn Fn(Pair) -> bool;
type CutRef<'a> = Option<&'a CutState>;
type Shared = Option<(Pair, bool)>;

fn inset_in(s: &Classifier<'_>, p: &Probe<'_>, stop: Stop<'_>, w: bool, c: CutRef<'_>) -> Shared {
    let res @ ([m, a], short) = shared_in(s, p, COORD_FLOOR, stop, w, c)?;
    if c.is_some_and(|st| st.altered.get()) && (m == 0.0 || (a == 0.0 && !short)) {
        let want_empty = m == 0.0;
        let u_stop = |[mu, au]: Pair| if want_empty { mu > 0.0 } else { au > 0.0 };
        let agree = match shared_in(s, p, COORD_FLOOR, &u_stop, true, None) {
            Some(([0.0, _], false)) => want_empty,
            Some(([_, 0.0], false)) => !want_empty,
            _ => false,
        };
        if !agree {
            return Some(([m.max(1.0), a.max(1.0)], false));
        }
    }
    Some(res)
}

// Drawing in the two endpoints of every chord removes a sharp cone
// tip much farther back than the coordinate tolerance. Check a complete
// pointed probe on its true intervals before certifying absence.
fn empty_volume_with(s: &Classifier<'_>, p: &Probe<'_>, c: CutRef<'_>) -> Option<f64> {
    if let Probe::Solid(r) = p
        && r.faces.len() == 2
        && let Some(frame) = r.faces.iter().find_map(|&i| match r.part.faces[i].surface {
            Surface::Cone { frame, .. } => Some(frame),
            _ => None,
        })
        && let Some(curved::Section::Cone { ends, .. }) =
            curved::Section::of(&Side::of_solid(r, &r.bounds(), None, &[]), frame)
    {
        if let Some(region) = overlap(&s.rays().bounds(), &r.bounds()) {
            let (_, hi) = span(&[region], frame.z);
            // The apex is computed from radius / tan(angle). Subtraction
            // there loses absolute precision on the scale of the cone,
            // and a relative depth error triples in the cap volume.
            // Retain the inset's empty result only within COORD_FLOOR.
            let uncertainty = 16. * f64::EPSILON * (ends.1 - ends.0).max(ends.0.abs()) / 1e-6;
            if hi - ends.0 <= uncertainty.min(COORD_FLOOR) {
                return Some(0.);
            }
        }
        return Some(shared_in(s, p, 0., &|_| false, false, c)?.0[0]);
    }
    Some(0.)
}

/// The volume *probe* shares with the material classified by *solid*.
/// Where solids overlap, their common material counts once. Ambiguous solid
/// ownership or a solid probe spanning several solids gives `None`.
/// A refused union can still be measured for provably separate solids:
/// flat solids individually, and complete curved solids inside a box by
/// their mass. For the union integral, curved faces must be coaxial cylinders
/// on one side, parallel to a sampling axis. Overlapping solid boxes also
/// require at most 32 local planes. The extra integration work is bounded
/// by 65,536 lines per pass for these unions. A single curved solid
/// allows up to two million lines and requires converged quadrature.
///
/// Where the extrema of a curved face near the probe are not known (a spline
/// face, or a cone or torus tilted against another), empty and full are given
/// only when every such face is proved clear of the drawn-in probe, and any
/// other volume only when two measurements along different axes agree to a
/// millionth of the probe. The same holds where a cylinder of the solid lies across one of a solid
/// probe's, if every round face near both is a cylinder across one common normal. There empty is also given when a plane or a round wall is proved to lie between the
/// two solids, though they may touch: both must have flat and cylindrical faces only.
///
/// An edge between two flat faces must be straight. One written as a spline counts as straight if
/// it traces its own chord or stays within `COORD_FLOOR` of the line its faces share. Any other
/// leaves its solid without an answer, unless both faces lie in one plane: every volume of the
/// solid could be wrong. A classifier of several solids is silenced by one such edge in any of
/// them, so ask solid by solid ([`Classifier::for_solid`]) where only some have one.
///
/// A ball against a ring sector is measured directly in meridian planes when
/// its disks are nested. A pointed cone probe also checks an apparently empty
/// tip on the original chords. On single curved parts the draw-in is
/// limited to one millionth of the smaller bounding diagonal and a
/// quarter of the narrowest planar probe slab. Across crossed barrels
/// it also preserves the middle half of the overlap on the common normal.
/// Otherwise the probe is drawn in by `COORD_FLOOR`. If no
/// material reaches that interior the probe is empty, and if no air does it is full, the part of
/// it outside the solid's box counting as air. Material
/// or air that reaches no deeper than the coordinate tolerance is where the probe's boundary
/// lies on the solid's within the file's own precision, and is what the probes' 1e-6 insets
/// exist to ignore. Anything between is measured on the probe itself.
///
/// Two whole solids of known volume, neither a wafer, are asked the other way round after a
/// refusal, if that wasn't too costly: what they share is the same.
///
/// Without an answer either way, 0 is still given where it is proved that nothing is shared, though
/// the solids touch in many places: a tab in a slot, a tube end on a tube. Wherever both are near,
/// all faces must be flat or cylindrical. Such a 0 means: measured at right angles from their faces, what
/// they share is at most 2e-6 mm thick. On 1 dm² of contact that can be 0.02 mm³. Beside edges it
/// can hide less than 1e-8 of the smaller solid and 1e-3 mm³ more, and as much again beside rounds that run
/// out in a flat face, where it is looked at deeper. Faces that lie on each other
/// must do so to about 1e-7 mm: parts turned out of the axes and written with 6 or 7 decimals may
/// stay without an answer. The work is capped by a count, never by time; still, a question that
/// ends right at the cap can be 0 on one system and `None` on another, for their sines differ in
/// the last digit.
///
/// One answer is quicker and less sure: where the boxes round the two don't meet, they are taken
/// to share nothing. The boxes are made from points along the edges, which follow a curved edge to
/// 2e-4 mm. So where a round face ends in spline edges, an overlap can pass for none if it is up to
/// about 2e-4 mm deep, or 4e-4 mm if both are such solids; with edges that lie off their faces, a
/// deeper one. The 2e-6 mm above is what the proof promises. It doesn't hold for this answer.
///
/// `None` when the question cannot be answered: a solid or a solid probe with a face the reader
/// could not resolve ([`Part::unresolved_faces`](crate::Part::unresolved_faces)), wherever it is,
/// a line the rays cannot resolve (crossings whose parity stays odd), a probe clear of every face
/// whose centre the classifier cannot place, or a solid probe whose own volume is unknown. An
/// unanswered line is never read as air.
///
/// Known to be wrong (#976): beside a ball or torus face that lacks a full seam, also one written as
/// a surface of revolution, and beside a spindle torus's face in a file with rounded coordinates,
/// even with its seam, it can be a wrong volume, mostly 0.
pub fn common_volume(solid: &Classifier<'_>, probe: &Probe<'_>) -> Option<f64> {
    if unread(solid, probe) {
        return None;
    }
    common_volume_despite_unread_faces(solid, probe)
}

/// Whether the solid or a solid probe has a face without a surface. Where such a face is, is
/// known by its edges alone, and it can bulge past them: a line that seems to miss it proves
/// nothing.
fn unread(solid: &Classifier<'_>, probe: &Probe<'_>) -> bool {
    let any = |rays: &RayCaster<'_>| {
        let other = |&f: &usize| matches!(rays.part.faces[f].surface, Surface::Other { .. });
        rays.faces.iter().any(other)
    };
    any(solid.rays()) || matches!(probe, Probe::Solid(p) if any(p))
}

/// [`common_volume`] without its refusal of faces the reader could not resolve: it can be wrong,
/// also 0, near one that bulges past its edges. Never publish it.
///
/// Only for the recogniser, which asks about a part's other features too and warns of such faces.
/// To go once it is settled what recognition does beside them.
#[doc(hidden)]
pub fn common_volume_despite_unread_faces(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
) -> Option<f64> {
    UNSETTLED.set(false);
    let first = || volume_one_way(solid, probe, f64::INFINITY);
    let (answer, used) = with_lines(usize::MAX, first);
    answer
        .or_else(|| volume_the_other_way(solid, probe, used))
        .or_else(|| touching::apart(solid, probe).then_some(0.))
        .or_else(|| volume_but_for_layers(solid, probe))
}

/// The volume where a sum didn't settle beside a height at which a round wall is only touched: with
/// thin layers left out there, and what they can hold counted against the agreement of two passes.
/// The argument is `docs/thin-layers.md`, with the marks used here (L1 to L6).
fn volume_but_for_layers(solid: &Classifier<'_>, probe: &Probe<'_>) -> Option<f64> {
    if !UNSETTLED.replace(false) {
        return None;
    }
    // Both are whole solids then (L6).
    let (other, tool, _) = other_way(solid, probe)?;
    let mass = |c: &Classifier<'_>| {
        let part = c.rays().part;
        part.solid_mass(part.faces[*c.rays().faces.first()?].solid?)
    };
    let ((v, a), (w, b)) = (mass(solid)?, mass(&other)?);
    let (smaller, section) = (v.min(w), 0.5 * a.min(b));
    let ask = |solid: &Classifier<'_>, probe: &Probe<'_>| {
        past_curved_in(solid, probe, (f64::INFINITY, smaller), Some(section))
    };
    let (answer, used) = with_lines(MAX_BOTH_WAYS_LINES, || ask(solid, probe));
    answer.or_else(|| {
        let left = MAX_BOTH_WAYS_LINES.checked_sub(used).filter(|&n| n > 0)?;
        with_lines(left, || ask(&other, &tool)).0
    })
}

fn volume_the_other_way(solid: &Classifier<'_>, probe: &Probe<'_>, used: usize) -> Option<f64> {
    let left = MAX_BOTH_WAYS_LINES.checked_sub(used).filter(|&n| n > 0)?;
    let (solid, probe, first) = other_way(solid, probe)?;
    with_lines(left, || volume_one_way(&solid, &probe, first)).0
}

/// The same question with the solid and the probe changed over, and the volume of the first
/// probe: what they share is the same, but each way refuses for reasons of its own. Only for two
/// whole solids whose volume is known: a probe may be open, and a solid several. Not for a solid
/// so thin that the draw-in, which heeds the probe's thickness alone, could pass over it.
fn other_way<'a>(
    solid: &Classifier<'a>,
    probe: &Probe<'a>,
) -> Option<(Classifier<'a>, Probe<'a>, f64)> {
    let (Probe::Solid(tool), Some([])) = (probe, solid.members.as_deref()) else {
        return None;
    };
    let whole = |rays: &RayCaster<'_>| {
        let part = rays.part;
        let id = part.faces[*rays.faces.first()?].solid?;
        if rays.faces != part.solids.get(id)?.faces || !part.solid_is_valid(id) {
            return None;
        }
        // A plate's thickness is twice its volume over its area.
        let (volume, _) = (part.solid_mass(id))
            .filter(|&(v, area)| v > 0. && 2. * v >= 100. * COORD_FLOOR * area)?;
        Some((id, volume))
    };
    let (body, (id, _)) = (solid.rays(), whole(solid.rays())?);
    let (first, volume) = whole(tool)?;
    Some((
        Classifier::for_solid(tool.part, first),
        Probe::Solid(RayCaster::for_solid(body.part, id)),
        volume,
    ))
}

/// [`common_volume`] in the order asked. Two measurements must agree to a share of the probe, or
/// of *smaller* if that is less.
fn volume_one_way(solid: &Classifier<'_>, probe: &Probe<'_>, smaller: f64) -> Option<f64> {
    if let Some(pair) = curved::BallSector::of(solid, probe) {
        return pair.volume();
    }
    let run = |c: CutRef<'_>| {
        let ([material, air], _) = inset_in(solid, probe, &|_| false, false, c)?;
        if material == 0.0 {
            empty_volume_with(solid, probe, c)
        } else if air == 0.0 {
            airless_volume_with(solid, probe, c)
        } else {
            Some(shared_in(solid, probe, 0.0, &|_| false, false, c)?.0[0])
        }
    };
    run_with_cuts(|_| None, || separated_volume(solid, probe), run)
        .or_else(|| separate::apart(solid, probe).then_some(0.))
        .or_else(|| past_curved(solid, probe, f64::INFINITY, smaller))
}

/// Whether *solid*'s material fills at most *limit* of *probe*'s volume: [`common_volume`]
/// over the probe's own (positive) volume at most *limit*, an unanswered volume never.
///
/// The same answer, measured only as far as it needs: each pass stops once the volume measured
/// so far settles it (material found where fullness would already exceed *limit*, both kinds
/// otherwise, or more exact material than *limit* allows), since a running total only grows.
/// A pass stopped short has not met every line, and a line unresolved further on would have
/// left the volume unanswered:
/// the first pass is finished before an at-most answer stands on it.
///
/// With *limit* 0 several solids are first asked one by one: their union leaves the probe empty
/// exactly if each of them does, and one solid can be measured beside curved faces where a
/// union cannot. Where one gives no answer, is not closed or has a face lines cannot meet, the
/// union is asked.
///
/// Without another answer it is true, at any *limit* from 0 up, where it is proved that two solids
/// share nothing. As in [`common_volume`], that can pass over a layer up to 2e-6 mm thick where
/// faces lie on each other: with *limit* 0 it means "nothing thicker than that", not "nothing at
/// all". And as there, where the boxes round the two don't meet it is true at any *limit* from 0
/// up without a look, which can pass over a deeper overlap.
///
/// Never true where either has a face the reader could not resolve, as [`common_volume`] is
/// `None` there.
///
/// It can be wrongly true where [`common_volume`] is wrongly 0, beside some ball and torus faces
/// (#976).
pub fn fills_at_most(solid: &Classifier<'_>, probe: &Probe<'_>, limit: f64) -> bool {
    !unread(solid, probe) && fills_at_most_despite_unread_faces(solid, probe, limit)
}

/// [`fills_at_most`] as [`common_volume_despite_unread_faces`] is to [`common_volume`].
#[doc(hidden)]
pub fn fills_at_most_despite_unread_faces(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
    limit: f64,
) -> bool {
    with_lines(usize::MAX, || fills(solid, probe, limit)).0
}

fn fills(solid: &Classifier<'_>, probe: &Probe<'_>, limit: f64) -> bool {
    UNSETTLED.set(false);
    if limit == 0.0
        && let Some(members) = solid.members.as_deref().filter(|m| !m.is_empty())
        && (0..solid.rays().part.solids.len()).all(|s| solid.rays().part.solid_is_valid(s))
        && members
            .iter()
            .all(|m| m.rays().intersectable && fills_at_most_despite_unread_faces(m, probe, 0.0))
    {
        return true;
    }
    if let Some(pair) = curved::BallSector::of(solid, probe) {
        return pair
            .volume()
            .is_some_and(|v| v / pair.probe_volume <= limit);
    }
    let Some(whole) = probe_volume(probe).filter(|&v| v > 0.0) else {
        return false;
    };
    let at_most = |volume: Option<f64>| volume.is_some_and(|v| v / whole <= limit);
    // The passes below run over the probe's ray box. Where its own box is smaller and either
    // reaches past the solid's, only the complete answer knows which one to measure over.
    let (sb, pb, own) = (solid.rays().bounds(), probe.bounds(), own_box(probe));
    let past = (0..3).any(|k| pb.min[k] < sb.min[k] || pb.max[k] > sb.max[k]);
    if past && (pb.min != own.min || pb.max != own.max) {
        return at_most(common_volume_despite_unread_faces(solid, probe));
    }
    // Only rejection may use an original slab out of order. A positive inset
    // witness rules out emptiness; a raw witness above the limit rules out the
    // nonnegative full integral. Acceptance still completes every required pass.
    let witness = (0.0..1.0).contains(&limit);
    let rejected = |safe: f64| (safe > 0.0 && safe / whole > limit).then_some(Some(false));
    let run = |c: CutRef<'_>| {
        let stop1 = |[m, a]: Pair| m > 0.0 && (limit < 1.0 || a > 0.0);
        let ([material, air], short) = inset_in(solid, probe, &stop1, witness, c)?;
        if material == 0.0 {
            return Some(at_most(empty_volume_with(solid, probe, c)));
        }
        if air == 0.0 && !short {
            return Some(at_most(airless_volume_with(solid, probe, c)));
        }
        let stop2 = |[m, _]: Pair| m / whole > limit;
        let (m, stopped) = shared_in(solid, probe, 0.0, &stop2, witness, c)?;
        Some(
            !stopped
                && at_most(Some(m[0]))
                && (!short
                    || match inset_in(solid, probe, &|_| false, false, c)? {
                        ([0.0, _], _) => at_most(empty_volume_with(solid, probe, c)),
                        ([_, 0.0], _) => at_most(airless_volume_with(solid, probe, c)),
                        _ => true,
                    }),
        )
    };
    run_with_cuts(
        rejected,
        || Some(at_most(separated_volume(solid, probe))),
        run,
    )
    .unwrap_or_else(|| {
        limit >= 0. && separate::apart(solid, probe) || {
            let answer = past_curved(solid, probe, limit, f64::INFINITY).or_else(|| {
                let used = usize::MAX - LINES_LEFT.get();
                volume_the_other_way(solid, probe, used)
            });
            match answer {
                Some(_) => at_most(answer),
                // (With *limit* 0 the passes give no answer where they find material.)
                None => {
                    limit >= 0. && touching::apart(solid, probe)
                        || limit > 0. && at_most(volume_but_for_layers(solid, probe))
                }
            }
        }
    })
}

/// The probe's own volume; `None` for a solid probe whose mass cannot be integrated.
///
/// A solid's is its flux even where its shell is left open ([`Part::solid_mass_open_ok`]): it can be
/// wrong, so never publish it.
pub fn probe_volume(probe: &Probe<'_>) -> Option<f64> {
    match probe {
        Probe::Box(b) => {
            let s = geom::sub(b.max, b.min);
            Some(s[0] * s[1] * s[2])
        }
        Probe::Solid(rays) => {
            let part = rays.part;
            let id = if part.solids.len() > 1 {
                let id = part.faces[*rays.faces.first()?].solid?;
                if rays.faces.len() != part.solids.get(id)?.faces.len()
                    || rays.faces.iter().any(|&f| part.faces[f].solid != Some(id))
                {
                    return None;
                }
                id
            } else {
                0
            };
            part.solid_mass_open_ok(id).map(|m| m.0)
        }
        Probe::Prism(prism) => Some(prism.area() * (prism.hi - prism.lo)),
    }
}

impl Probe<'_> {
    /// A point well inside the probe: midway along a line through its middle.
    fn inner_point(&self) -> Option<V3> {
        let b = self.bounds();
        if let Probe::Box(_) = self {
            return Some(b.centre());
        }
        let k = slice_axes(geom::sub(b.max, b.min))[2];
        let (mut origin, mut dir) = (b.centre(), [0.; 3]);
        origin[k] = b.min[k] - 1.;
        dir[k] = 1.;
        self.intervals(origin, dir, b.max[k] - origin[k] + 1.)?
            .into_iter()
            .max_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0)))
            .map(|(lo, hi)| geom::add(origin, geom::scale(dir, 0.5 * (lo + hi))))
    }

    fn bounds(&self) -> Bounds {
        match self {
            Probe::Box(b) => *b,
            Probe::Solid(rays) => rays.bounds(),
            Probe::Prism(prism) => prism.bounds(),
        }
    }

    /// The probe's intervals along a line that starts outside it; `None` where a solid probe's
    /// rays cannot resolve the line.
    fn intervals(&self, origin: V3, dir: V3, reach: f64) -> Option<Vec<(f64, f64)>> {
        Some(match self {
            Probe::Box(b) => {
                // Slabs: the parameter range inside every axis's pair of planes.
                let (mut lo, mut hi) = (0.0f64, reach);
                for i in 0..3 {
                    if dir[i].abs() < 1e-300 {
                        if origin[i] < b.min[i] || origin[i] > b.max[i] {
                            return Some(Vec::new());
                        }
                        continue;
                    }
                    let (a, c) = (
                        (b.min[i] - origin[i]) / dir[i],
                        (b.max[i] - origin[i]) / dir[i],
                    );
                    (lo, hi) = (lo.max(a.min(c)), hi.min(a.max(c)));
                }
                if lo < hi { vec![(lo, hi)] } else { Vec::new() }
            }
            Probe::Solid(rays) => intervals_on(rays, origin, dir, reach, None)?,
            Probe::Prism(prism) => prism.intervals(origin, dir, reach),
        })
    }
}

/// One shape's part in the arrangement near the region: its edges, the planes of its planar
/// faces (with a box holding the face, and the face of a solid), the curved faces of a solid,
/// and whether it has curved faces there (a prism's curved sides are not faces).
struct Side<'a> {
    edges: Vec<Polyline<'a>>,
    planes: Vec<(V3, f64, Bounds, Option<usize>)>,
    /// Per plane, the face's extent along its own plane's two axes, where known: tighter
    /// than its box when the face lies off the axes.
    extents: Vec<Option<[(V3, f64, f64); 2]>>,
    curved_faces: Vec<usize>,
    curved: bool,
    /// The solid's rays, whose faces are the ones named.
    rays: Option<&'a RayCaster<'a>>,
}

/// An edge as its samples, with its curve when crossings must be solved on it, and whether
/// it is a straight segment (whose piercing points are exact corners of the arrangement).
struct Polyline<'a> {
    points: std::borrow::Cow<'a, [V3]>,
    curve: Option<&'a Curve>,
    straight: bool,
}

/// Prove the entire infinite cylinder clear of a polygonal probe.
/// Project *every* probe face normal to the cylinder. A solid's
/// projection is covered by its boundary, even for an oblique sweep or a
/// probe with several shells. An edge-on face projects onto its edges.
///
/// If no projected segment touches the disk, membership is constant over
/// the disk. Test its centre by half-open parity, counting uses (a slit
/// walks the same edge twice). A separating axis of the enclosing square
/// or the segment normal proves a segment clear.
fn clear_of_probe(probe: &RayCaster<'_>, frame: Frame, radius: f64) -> bool {
    let project = |p| {
        let [x, y, _] = frame.to_local(p);
        [x, y]
    };
    for &f in &probe.faces {
        let mut inside = false;
        for &(e, _) in probe.part.faces[f].loops.iter().flat_map(|lp| &lp.edges) {
            let edge = &probe.part.edges[e];
            let ([x, y], [u, v]) = (project(edge.start), project(edge.end));
            let cross = x * (v - y) - y * (u - x);
            if (y > 0.) != (v > 0.) && (cross > 0.) == (v > y) {
                inside = !inside;
            }
            if !(x.min(u) > radius
                || x.max(u) < -radius
                || y.min(v) > radius
                || y.max(v) < -radius
                || cross.abs() > radius * (x - u).hypot(y - v))
            {
                return false;
            }
        }
        if inside {
            return false;
        }
    }
    true
}

/// Only omit rim and seam breaks when *all* local curved faces are
/// cylinders clear of the probe. Thus no curved intersection in the
/// integral can depend on the extra subdivision. Keep the ray caster,
/// slicing frame, plane pairs and cylinder silhouettes unchanged.
fn remote_edges(rays: &RayCaster<'_>, faces: &[usize], probe: &RayCaster<'_>) -> Option<Vec<bool>> {
    #[cfg(test)]
    if tests::NO_FLOOR_CULLING.get() {
        return None;
    }
    let part = rays.part;
    if faces.is_empty()
        || part.solids.len() != 1
        || [part, probe.part]
            .iter()
            .any(|p| !p.unresolved_edges().is_empty() || !p.unresolved_faces().is_empty())
    {
        return None;
    }
    FlatSolid::cached(probe)?;
    // Parity requires closed walks. Do not bridge cracks or assume a
    // substitute line is the true trim of a planar face.
    for &f in &probe.faces {
        let face = &probe.part.faces[f];
        let Surface::Plane { frame } = face.surface else {
            return None;
        };
        for lp in &face.loops {
            let ends = |&(e, forward): &(usize, bool)| {
                let edge = &probe.part.edges[e];
                if forward {
                    (edge.start, edge.end)
                } else {
                    (edge.end, edge.start)
                }
            };
            let mut last = ends(lp.edges.last()?).1;
            for (a, b) in lp.edges.iter().map(ends) {
                if a != last || frame.to_local(a)[2].abs() > COORD_FLOOR {
                    return None;
                }
                last = b;
            }
        }
    }
    let mut remote = vec![false; part.edges.len()];
    for &f in faces {
        let Surface::Cylinder { frame, mut radius } = part.faces[f].surface else {
            return None;
        };
        let radial = |p| {
            let [x, y, _] = frame.to_local(p);
            x.hypot(y)
        };
        for e in part.face_edges(f) {
            let edge = &part.edges[e];
            // Include both endpoints and the entire supporting circle,
            // even if the trim is slightly off the cylindrical surface.
            radius = radius.max(radial(edge.start)).max(radial(edge.end));
            match edge.curve {
                Curve::Line { .. } => {}
                Curve::Circle {
                    frame: c,
                    radius: r,
                } => radius = radius.max(radial(c.origin) + r),
                _ => return None,
            }
            remote[e] = true;
        }
        let b = probe.bounds();
        let pad = probe.edge_tol
            + rays.edge_tol
            + 64.
                * f64::EPSILON
                * (geom::norm(frame.origin) + geom::norm(b.min) + geom::norm(b.max));
        if !clear_of_probe(probe, frame, radius + pad) {
            #[cfg(test)]
            tests::BORE_CONTACTS.set(tests::BORE_CONTACTS.get() + 1);
            return None;
        }
    }
    Some(remote)
}

/// A direction with the range of a probe's points along it ([`planar_slabs`]).
type Slab = (V3, f64, f64);

impl<'a> Side<'a> {
    /// The solid's faces whose boxes meet *region* and reach every slab of a planar probe, but
    /// for those *without*.
    fn of_solid(
        rays: &'a RayCaster<'a>,
        region: &Bounds,
        planar: Option<(&RayCaster<'_>, &[Slab])>,
        without: &[usize],
    ) -> Self {
        let mut faces = faces_meeting(rays, region);
        faces.retain(|f| !without.contains(f));
        faces.retain(|&f| !matches!(&rays.part.faces[f].surface, Surface::Freeform{surface,..} if curved::misses(surface,region)));
        if let Some((_, slabs)) = planar {
            faces.retain(|&f| !box_misses_slabs(&rays.face_boxes[f], slabs));
        }
        let part = rays.part;
        let mut ids: Vec<usize> = faces.iter().flat_map(|&f| part.face_edges(f)).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut planes = Vec::new();
        let mut curved_faces = Vec::new();
        for &f in &faces {
            match part.faces[f].surface {
                Surface::Plane { frame } => planes.push((
                    frame.z,
                    geom::dot(frame.z, frame.origin),
                    rays.face_boxes[f],
                    Some(f),
                )),
                _ => curved_faces.push(f),
            }
        }
        if let Some((probe, _)) = planar
            && let Some(remote) = remote_edges(rays, &curved_faces, probe)
        {
            #[cfg(test)]
            tests::REMOTE_SETS.set(tests::REMOTE_SETS.get() + 1);
            ids.retain(|&e| !remote[e]);
        }
        let edges = ids
            .into_iter()
            .map(|e| Polyline::in_part(part, e))
            .collect();
        Side {
            edges,
            extents: vec![None; planes.len()],
            planes,
            curved: !curved_faces.is_empty(),
            curved_faces,
            rays: Some(rays),
        }
    }

    /// The axes of the cylinders near the region.
    fn round_axes(&self) -> impl Iterator<Item = V3> + '_ {
        self.curved_faces
            .iter()
            .filter_map(|&f| match self.rays?.part.faces[f].surface {
                Surface::Cylinder { frame, .. } => Some(frame.z),
                _ => None,
            })
    }

    /// Leaves out the seams of cylinders: a seam bounds nothing, and a break beside an outline
    /// cuts off a panel too narrow to integrate.
    fn without_seams(mut self) -> Self {
        let Some(rays) = self.rays else {
            return self;
        };
        let part = rays.part;
        let seams: Vec<(V3, V3)> = self
            .curved_faces
            .iter()
            .filter(|&&f| matches!(part.faces[f].surface, Surface::Cylinder { .. }))
            .flat_map(|&f| part.face_edges(f))
            .filter(|&e| {
                matches!(part.edges[e].curve, Curve::Line { .. }) && part.edge_faces()[e].len() == 1
            })
            .map(|e| (part.edges[e].start, part.edges[e].end))
            .collect();
        self.edges.retain(|e| {
            !(e.straight && seams.contains(&(e.points[0], e.points[e.points.len() - 1])))
        });
        self
    }

    /// Each planar face's extents in its own plane, for [`plane_breaks_in`]'s filter.
    fn with_extents(mut self) -> Self {
        let Some(rays) = self.rays else {
            return self;
        };
        let part = rays.part;
        for (extent, &(.., face)) in self.extents.iter_mut().zip(&self.planes) {
            let Some(f) = face else { continue };
            let Surface::Plane { frame } = part.faces[f].surface else {
                continue;
            };
            let along = |axis: V3| {
                part.face_projection_bounds(f, axis)
                    .map(|(lo, hi)| (axis, lo, hi))
            };
            *extent = along(frame.x).zip(along(frame.y)).map(|(x, y)| [x, y]);
        }
        self
    }

    fn of_box(b: &Bounds) -> Self {
        let corner =
            |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 0 { b.min[k] } else { b.max[k] });
        let mut edges = Vec::new();
        for i in 0..8 {
            for k in 0..3 {
                if i >> k & 1 == 0 {
                    let points = vec![corner(i), corner(i | 1 << k)];
                    edges.push(Polyline {
                        points: points.into(),
                        curve: None,
                        straight: true,
                    });
                }
            }
        }
        let unit = |k: usize| [0, 1, 2].map(|j| if j == k { 1.0 } else { 0.0 });
        let planes: Vec<_> = (0..3)
            .flat_map(|k| [(unit(k), b.min[k], *b, None), (unit(k), b.max[k], *b, None)])
            .collect();
        Side {
            edges,
            extents: vec![None; planes.len()],
            planes,
            curved_faces: Vec::new(),
            curved: false,
            rays: None,
        }
    }
}

impl Side<'_> {
    // The tangent generators below only cover cylinders. With other curved
    // faces, moving the Gauss points can lose a whole cap between lines.
    fn cylinder_outlines_suffice(&self) -> bool {
        self.rays.map_or(!self.curved, |r| {
            self.curved_faces
                .iter()
                .all(|&f| matches!(r.part.faces[f].surface, Surface::Cylinder { .. }))
        })
    }

    // Two patches of the same barrel may also share an elliptical
    // trim. Slicing normal to the barrel keeps its circular section
    // intact even where the trim is nearly tangent to a thin probe.
    fn elliptic_joint(&self) -> bool {
        let Some(rays) = self.rays else { return false };
        let part = rays.part;
        self.curved_faces.len() >= 2
            && self
                .edges
                .iter()
                .any(|e| matches!(e.curve, Some(Curve::Ellipse { .. })))
            && self.curved_faces.iter().any(|&i| {
                part.face_edges(i).iter().any(|&e| {
                    matches!(part.edges[e].curve, Curve::Ellipse { .. })
                        && part.edge_faces()[e]
                            .iter()
                            .any(|&j| j != i && self.curved_faces.contains(&j))
                })
            })
    }

    // A cylinder's two tangent generators bound the projection seen along a line.
    // Include the other view too: where the barrel first meets the side of a slab
    // need not be a rim point (#771). These are integration breaks only.
    fn outlines(
        &mut self,
        frame: Frame,
        other: &Side<'_>,
        region: &Bounds,
        hs: &mut Vec<f64>,
    ) -> bool {
        let Some(rays) = self.rays else { return false };
        let mut cut = false;
        for &f in &self.curved_faces {
            let Surface::Cylinder { frame: c, radius } = rays.part.faces[f].surface else {
                continue;
            };
            let slope = geom::dot(c.z, frame.z).abs();
            if !(1e-9..1.0 - 1e-9).contains(&slope) {
                continue;
            }
            let Some((lo, hi)) = rays.part.face_projection_bounds(f, c.z) else {
                continue;
            };
            // A bore's outline can bound a gap in a tube, but only an
            // exterior cylinder can leave an isolated tip of material.
            for id in rays.part.face_edges(f) {
                let edge = Polyline::of(&rays.part.edges[id]);
                if edge.straight {
                    continue;
                }
                for &(n, d, b, _) in &other.planes {
                    for p in crossings(&edge, n, d) {
                        if b.contains(p, COORD_FLOOR) && region.contains(p, COORD_FLOOR) {
                            hs.push(geom::dot(p, frame.z));
                            cut |= !rays.part.faces[f].reversed;
                        }
                    }
                }
            }
            // A plane oblique to both slice axes can meet the barrel before
            // either outline. At a height extreme of the section, its tangent
            // lies along the intersection of the cutting and slicing planes.
            for &(n, d, b, _) in &other.planes {
                let den = geom::dot(c.z, n);
                if den.abs() < 1e-9
                    || geom::dot(n, frame.x).abs() < 1e-9
                    || geom::dot(n, frame.y).abs() < 1e-9
                {
                    continue;
                }
                let Some(radial) = geom::unit(geom::cross(c.z, geom::cross(n, frame.z))) else {
                    continue;
                };
                for r in [-radius, radius] {
                    let base = geom::add(c.origin, geom::scale(radial, r));
                    let t = (d - geom::dot(n, base)) / den;
                    let p = geom::add(base, geom::scale(c.z, t));
                    if (lo..=hi).contains(&geom::dot(c.z, p))
                        && b.contains(p, COORD_FLOOR)
                        && region.contains(p, COORD_FLOOR)
                    {
                        hs.push(geom::dot(p, frame.z));
                    }
                }
            }
            for dir in [frame.y, frame.x] {
                let Some(radial) = geom::unit(geom::cross(c.z, dir)) else {
                    continue;
                };
                for r in [-radius, radius] {
                    let base = geom::add(c.origin, geom::scale(radial, r));
                    let points = [lo, hi]
                        .map(|t| geom::add(base, geom::scale(c.z, t - geom::dot(c.origin, c.z))));
                    self.edges.push(Polyline {
                        points: points.to_vec().into(),
                        curve: None,
                        straight: true,
                    });
                }
            }
        }
        cut
    }

    /// A prism's edges at both ends and along the axis from each edge's start, the planes of
    /// its ends and straight sides, and whether it has curved sides.
    fn of_prism(prism: &Prism) -> Self {
        let a = prism.axis;
        let at = |p: V3, x: f64| {
            let mut q = p;
            q[a] = x;
            q
        };
        let unit_axis = [0, 1, 2].map(|k| if k == a { 1.0 } else { 0.0 });
        let mut edges = Vec::new();
        let b = prism.bounds();
        let mut planes = vec![
            (unit_axis, prism.lo, b, None),
            (unit_axis, prism.hi, b, None),
        ];
        let mut curved = false;
        for e in prism.loops.iter().flatten() {
            // Prism::intervals uses every chord. Each corner of a sampled
            // edge therefore generates a real edge of the swept probe.
            curved |= !e.straight;
            let size = if e.straight { e.points.len().max(1) } else { 2 };
            for segment in e.points.windows(size) {
                let (first, last) = (segment[0], segment[size - 1]);
                for x in [prism.lo, prism.hi] {
                    let points: Vec<V3> = segment.iter().map(|&p| at(p, x)).collect();
                    edges.push(Polyline {
                        points: points.into(),
                        curve: None,
                        straight: true,
                    });
                }
                edges.push(Polyline {
                    points: vec![at(first, prism.lo), at(first, prism.hi)].into(),
                    curve: None,
                    straight: true,
                });

                if let Some(n) = geom::unit(geom::cross(geom::sub(last, first), unit_axis)) {
                    planes.push((n, geom::dot(n, at(first, prism.lo)), b, None));
                }
            }
        }
        Side {
            edges,
            extents: vec![None; planes.len()],
            planes,
            curved_faces: Vec::new(),
            curved,
            rays: None,
        }
    }
}

/// Whether a spline runs from its first control point to its last without turning back, every
/// control point and both of the edge's vertices no further than *tol* `off` a line, and the
/// vertices between its ends. The control points bound the curve, so it is that line.
fn runs_along(edge: &Edge, tol: f64, off: &dyn Fn(V3) -> f64) -> bool {
    let Curve::Nurbs(curve) = &edge.curve else {
        return false;
    };
    let points = curve.control_points();
    // Where an inner knot is repeated more often than the degree, one piece ends at a control
    // point and the next starts at the one after it: a gap, unless they are the same.
    let (p, knots) = (curve.degree(), curve.knots());
    let inner = &knots[p + 1..knots.len() - p - 1];
    if inner
        .windows(p + 1)
        .enumerate()
        .any(|(i, w)| w[0] == w[p] && geom::dist(points[i + p], points[i + p + 1]) > tol)
    {
        return false;
    }
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return false;
    };
    let run = geom::sub(last, first);
    let Some(dir) = geom::unit(run) else {
        return false;
    };
    let length = geom::norm(run);
    let along = |p: V3| geom::dot(geom::sub(p, first), dir);
    // An unclamped curve ends short of its outer control points.
    let (a, b) = curve.domain();
    let (from, to) = (along(curve.value(a)), along(curve.value(b)));
    let mut at = 0.;
    points.iter().all(|&p| {
        let t = along(p);
        let onward = t >= at - tol && t <= length + tol;
        at = t.max(at);
        onward && off(p) <= tol
    }) && [edge.start, edge.end].into_iter().all(|p| {
        let t = along(p);
        t >= from - COORD_FLOOR && t <= to + COORD_FLOOR && off(p) <= COORD_FLOOR
    })
}

/// Whether a spline edge traces its own chord to round-off, whatever its degree and weights.
fn on_own_chord(edge: &Edge) -> bool {
    let Curve::Nurbs(curve) = &edge.curve else {
        return false;
    };
    let (Some(&a), Some(&b)) = (
        curve.control_points().first(),
        curve.control_points().last(),
    ) else {
        return false;
    };
    let Some(dir) = geom::unit(geom::sub(b, a)) else {
        return false;
    };
    let size = geom::dist(a, b) + geom::norm(a).max(geom::norm(b));
    runs_along(edge, 64. * f64::EPSILON * size, &|p| {
        geom::norm(geom::cross(geom::sub(p, a), dir))
    })
}

/// How the faces along an edge lie, if all of them are flat.
enum FlatFaces {
    /// Two in one plane: an edge between them bounds no material.
    Coplanar,
    /// Two that meet in a line known this well: how far a point is off it, round-off included.
    Meeting(Box<dyn Fn(V3) -> f64>),
    Other,
}

/// Flat faces whose normals are this near parallel have no line of their own. Before that, the
/// line's round-off, which grows as they come near parallel, passes [`COORD_FLOOR`].
const PARALLEL_FACES: f64 = geom::SMOOTH_ARC_GAP;

fn flat_faces(part: &crate::Part, edge: usize) -> Option<FlatFaces> {
    let faces = &part.edge_faces()[edge];
    let frames: Option<Vec<Frame>> = faces
        .iter()
        .map(|&f| match part.faces[f].surface {
            Surface::Plane { frame } => Some(frame),
            _ => None,
        })
        .collect();
    let frames = frames?;
    let &[a, b] = frames.as_slice() else {
        return Some(FlatFaces::Other);
    };
    let (sine, cosine) = (geom::norm(geom::cross(a.z, b.z)), geom::dot(a.z, b.z));
    let e = &part.edges[edge];
    let heights = move |p: V3| [a, b].map(|q| geom::dot(geom::sub(p, q.origin), q.z));
    if sine <= PARALLEL_FACES {
        let one = [e.start, e.end]
            .into_iter()
            .all(|p| heights(p).iter().all(|h| h.abs() <= COORD_FLOOR));
        return Some(if one {
            FlatFaces::Coplanar
        } else {
            FlatFaces::Other
        });
    }
    let size = [a.origin, b.origin, e.start, e.end]
        .map(geom::norm)
        .into_iter()
        .fold(0., f64::max);
    let roundoff = 16. * f64::EPSILON * size / sine;
    Some(FlatFaces::Meeting(Box::new(move |p| {
        let [x, y] = heights(p);
        (x * x + y * y - 2. * x * y * cosine).max(0.).sqrt() / sine + roundoff
    })))
}

/// Whether an edge between two flat faces lies on the line they share, within [`COORD_FLOOR`].
fn on_common_line(part: &crate::Part, edge: usize) -> bool {
    matches!(part.edges[edge].curve, Curve::Nurbs(_))
        && matches!(flat_faces(part, edge), Some(FlatFaces::Meeting(off))
            if runs_along(&part.edges[edge], COORD_FLOOR, &off))
}

/// Whether every spline edge between flat faces of the solid is proved straight. Rays cross the
/// whole solid and count against the splines, while the breaks among flat faces come from
/// straight edges only: with any other such edge the volume can be wrong (#944).
fn flat_edges_proved(rays: &RayCaster<'_>) -> bool {
    let part = rays.part;
    let Some(edges) = part.ray_edges.get() else {
        return false;
    };
    let bent = edges.bent.get_or_init(|| {
        let proved = |e: usize| {
            on_own_chord(&part.edges[e])
                || match flat_faces(part, e) {
                    None | Some(FlatFaces::Coplanar) => true,
                    Some(FlatFaces::Meeting(off)) => runs_along(&part.edges[e], COORD_FLOOR, &off),
                    Some(FlatFaces::Other) => false,
                }
        };
        (0..part.edges.len())
            .filter(|&e| matches!(part.edges[e].curve, Curve::Nurbs(_)) && !proved(e))
            .collect()
    });
    let mine = |f: &usize| rays.faces.contains(f);
    !bent.iter().any(|&e| part.edge_faces()[e].iter().any(mine))
}

impl<'a> Polyline<'a> {
    fn in_part(part: &'a crate::Part, edge: usize) -> Self {
        let e = &part.edges[edge];
        if on_common_line(part, edge) {
            Polyline::line(e)
        } else {
            Polyline::of(e)
        }
    }

    fn line(edge: &Edge) -> Self {
        Polyline {
            points: vec![edge.start, edge.end].into(),
            curve: None,
            straight: true,
        }
    }

    fn of(edge: &'a Edge) -> Self {
        if on_own_chord(edge) {
            return Polyline::line(edge);
        }
        let straight = matches!(edge.curve, Curve::Line { .. });
        let curve = (!straight).then_some(&edge.curve);
        Polyline {
            points: edge.samples.as_slice().into(),
            curve,
            straight,
        }
    }
}

/// The material and the air shared with the probe drawn in by *inset* on every side, or
/// `None` when a line through it, or the state of a probe clear of every face, is unresolved;
/// with whether it stopped short, at the first slab whose running total satisfies *stop*.
fn shared_in(
    s: &Classifier<'_>,
    p: &Probe<'_>,
    inset: f64,
    stop: Stop<'_>,
    w: bool,
    c: CutRef<'_>,
) -> Option<(Pair, bool)> {
    if let Probe::Box(b) = p
        && (inset > 0. || w)
        && let Some(result) = plate_panels(s, b, inset, w.then_some(stop))
    {
        #[cfg(test)]
        tests::PLATE_ANSWERS.set(tests::PLATE_ANSWERS.get() + 1);
        return Some(result);
    }
    match overlap(&s.rays().bounds(), &p.bounds()) {
        Some(r) => measured_in(s, p, r, inset, stop, w, c),
        None => Some(([0.0, probe_volume(p)?], false)),
    }
}

/// Material and air volumes for a box through the full thickness of a
/// plate, with whether a partial volume proved rejection. Returns `None`
/// to leave the measurement to the ordinary integral. Casting through the
/// thickness keeps distant holes clear of the whole line, avoiding even
/// paired grazes (#721).
///
/// Only the two caps and coordinate walls may reach the footprint. The
/// walls' coordinates partition it into open rectangles, each wholly
/// material or wholly air over the full depth: a boundary inside one
/// would require another face there. One clean line per rectangle is
/// therefore exact. In particular, drawing in the box moves only the
/// outer limits, never a wall. Decline even slightly sloping walls.
fn plate_panels(
    solid: &Classifier<'_>,
    b: &Bounds,
    inset: f64,
    reject: Option<Stop<'_>>,
) -> Shared {
    #[cfg(test)]
    if tests::PLATE_DISABLED.get() {
        return None;
    }
    let rays = solid.rays();
    let sb = rays.bounds();
    let [h, t, w] = slice_axes(geom::sub(b.max, b.min));
    // The ordinary pass draws in the overlap along h and t, but the
    // probe along its ray w. Keep those same limits after changing axes.
    if b.min[t] > sb.min[t]
        || b.max[t] < sb.max[t]
        || [h, w]
            .iter()
            .any(|&k| b.min[k] < sb.min[k] || b.max[k] > sb.max[k])
    {
        return None;
    }
    let part = rays.part;
    let id = part.faces[*rays.faces.first()?].solid?;
    // The face boxes include the exact extrema of lines and circles. Don't
    // infer separation from samples of a spline, or from an open shell.
    if !solid.members.as_deref()?.is_empty()
        || rays.faces != part.solids.get(id)?.faces
        || !solid.edge_ids().iter().all(|&e| {
            matches!(
                part.edges[e].curve,
                Curve::Line { .. } | Curve::Circle { .. }
            )
        })
        || !part.solid_is_valid(id)
    {
        return None;
    }
    let footprint = [h, w].map(|k| (b.min[k] + inset, b.max[k] - inset));
    let depth = (sb.max[t] - inset) - (sb.min[t] + inset);
    if depth <= rays.edge_tol || footprint.iter().any(|&(a, b)| b <= a) {
        return None;
    }
    let mut cuts = footprint.map(|(a, b)| vec![a, b]);
    let clear =
        |k: usize, lo: f64, hi: f64| hi < b.min[k] - rays.edge_tol || lo > b.max[k] + rays.edge_tol;
    for &f in &rays.faces {
        let surface = &part.faces[f].surface;
        if part.faces[f].solid != Some(id)
            || !matches!(surface, Surface::Plane { .. } | Surface::Cylinder { .. })
        {
            return None;
        }
        // Check before culling: stray trims can put a wall's box
        // outside the footprint even when its plane cuts a panel.
        if part.edge_deviation(f).iter().any(|&(_, d)| d > COORD_FLOOR) {
            // At large translations a rounded rim sample can stray by
            // more than the floor. A cylinder with no axial component
            // along k is bounded there by its radius, regardless of trim.
            let Surface::Cylinder { frame, radius } = surface else {
                return None;
            };
            if ![h, w].iter().any(|&k| {
                frame.z[k] == 0. && clear(k, frame.origin[k] - radius, frame.origin[k] + radius)
            }) {
                return None;
            }
        }
        let bounds = &rays.face_boxes[f];
        if [h, w]
            .iter()
            .any(|&k| clear(k, bounds.min[k], bounds.max[k]))
        {
            continue;
        }
        let Surface::Plane { frame } = surface else {
            return None;
        };
        let axis = geom::dominant_axis(frame.z.map(f64::abs));
        if (0..3).any(|k| k != axis && frame.z[k] != 0.) {
            return None;
        }
        let at = frame.origin[axis];
        if axis == t {
            if at != sb.min[t] && at != sb.max[t] {
                return None;
            }
        } else {
            let i = usize::from(axis == w);
            let (lo, hi) = footprint[i];
            if b.min[axis] < at && at < b.max[axis] {
                // A wall swallowed by the draw-in can be within a
                // rounding error of the inset boundary. Keep its breaks.
                if !(lo < at && at < hi) {
                    return None;
                }
                cuts[i].push(at);
            }
        }
    }
    for xs in &mut cuts {
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        if xs.windows(2).any(|p| p[1] - p[0] <= 2. * rays.edge_tol) {
            return None;
        }
    }
    let [hs, ws] = cuts;
    // Extending short walls across the footprint can make a large grid.
    if (hs.len() - 1).checked_mul(ws.len() - 1)? > solid.edge_ids().len() {
        return None;
    }
    let mut origin = sb.min;
    origin[t] -= 1.;
    let mut dir = [0.; 3];
    dir[t] = 1.;
    let reach = sb.max[t] - origin[t] + 1.;
    if origin[t] >= sb.min[t] {
        return None;
    }
    for x in hs.windows(2) {
        for y in ws.windows(2) {
            for (k, p) in [(h, x), (w, y)] {
                origin[k] = p[0] + (p[1] - p[0]) * 0.5;
                if origin[k] <= p[0] || origin[k] >= p[1] {
                    return None;
                }
            }
            #[cfg(test)]
            tests::SHARED_LINES.with(|count| count.set(count.get() + 1));
            let hits = rays.clean_hits(origin, dir, reach)?;
            match hits.as_slice() {
                [] => continue,
                [a, b] if a.t == sb.min[t] - origin[t] && b.t == sb.max[t] - origin[t] => {
                    // A half-panel suffices for a conservative rejection.
                    // Never publish a re-summed nonzero volume or settle
                    // a close threshold with a different addition order.
                    let witness = [0.5 * (x[1] - x[0]) * (y[1] - y[0]) * depth, 0.];
                    return reject?(witness).then_some((witness, true));
                }
                _ => return None,
            }
        }
    }
    let [(x0, x1), (y0, y1)] = footprint;
    Some(([0., (x1 - x0) * (y1 - y0) * depth], false))
}

/// Lets a pass measure beside curved faces whose turning heights are not known. Its number is
/// then only as good as the lines that happen to meet them: [`past_curved`] settles it.
#[derive(Clone, Copy)]
struct Free<'a> {
    /// Faces proved clear of the probe, left out altogether.
    clear: &'a [usize],
    /// Whether a cylinder of the solid lies across one of the probe's.
    crossing: bool,
    /// Whether the pass is one of two to be compared. Otherwise every face left, the probe's own
    /// too, must have its turning heights known.
    compared: bool,
    /// Which of the three ways round to lay the slices and the lines.
    turn: u8,
    /// The Bézier points of each spline piece near the probe. Both passes break at every
    /// piece's ends, so that none lies between their lines: a rib or a spike has its own knots.
    pieces: &'a [Vec<V3>],
    /// Set where thin layers are left out beside turning heights: the largest section what is
    /// shared can have, and what all layers so far can hold (L2).
    layers: Option<(f64, &'a Cell<f64>)>,
}

/// How near a layer a slice must fail to settle for the layers to be tried (L6).
const NARROW: f64 = 1e-4;
/// How thick a layer is on the side of the axis, and on the other (L1).
const LAYER: (f64, f64) = (1e-8, 1e-9);

/// Two passes at right angles agree when they differ by no more than this share of the probe,
/// and a volume this near none or all of it is settled only by proof.
const AGREEMENT: f64 = 1e-6;

/// Whether two axes are far enough from parallel that their round walls cross.
fn askew(a: V3, b: V3) -> bool {
    geom::norm(geom::cross(a, b)) >= 1e-12
}

/// The axes of a caster's cylinders.
fn round_axes<'a>(rays: &'a RayCaster<'_>) -> impl Iterator<Item = V3> + 'a {
    rays.faces
        .iter()
        .filter_map(|&f| match rays.part.faces[f].surface {
            Surface::Cylinder { frame, .. } => Some(frame.z),
            _ => None,
        })
}

/// Whether slices along one common normal of two solids' cylinders miss nothing of what they
/// share. The argument:
///
/// - Every face near the region is flat, or a cylinder whose axis lies across the normal. In a
///   slice a flat face is a line and such a cylinder two parallel lines. So the section of what
///   the solids share is made of polygons, and each of their corners is where two of these lines
///   cross. All those crossings are breaks ([`curved::line_breaks`]), so between two breaks every
///   chord is linear, and no polygon can lie unseen between them.
/// - A polygon can only begin or end, as the slice moves, at the lowest or highest point of a
///   piece of what is shared. That point is where a cylinder's wall turns (its sides, or its
///   lowest line on a flat face), or on an edge of one solid: at a corner, where the edge turns,
///   or where it goes through a face of the other. All these heights are breaks, for edges that
///   are lines, circles or ellipses. Along the curve where two cylinders of different solids
///   cross, the height turns only where one of the walls does. Two parallel cylinders cross in
///   lines, level all along, and such a line ends on an edge.
///
/// So another kind of face near the region, another kind of edge (the curve where two cylinders
/// of one solid meet), or an axis not across the normal makes this false. A cylinder along the
/// normal would be a circle in the slice, and its axis fails the test.
fn sliced_whole(a: &RayCaster<'_>, b: &RayCaster<'_>, region: &Bounds) -> bool {
    let mut axes = Vec::new();
    let region = Bounds {
        min: region.min.map(|x| x - COORD_FLOOR),
        max: region.max.map(|x| x + COORD_FLOOR),
    };
    for rays in [a, b] {
        let part = rays.part;
        for f in faces_meeting(rays, &region) {
            match part.faces[f].surface {
                Surface::Plane { .. } => {}
                Surface::Cylinder { frame, .. } => axes.push(frame.z),
                _ => return false,
            }
            let known = |&e: &usize| {
                let edge = Polyline::in_part(part, e);
                edge.straight
                    || matches!(
                        edge.curve,
                        Some(Curve::Circle { .. } | Curve::Ellipse { .. })
                    )
            };
            if !part.face_edges(f).iter().all(known) {
                return false;
            }
        }
    }
    // The pair furthest from parallel gives the normal best.
    let normal = axes
        .iter()
        .flat_map(|&u| axes.iter().map(move |&v| geom::cross(u, v)))
        .max_by(|p, q| geom::norm(*p).total_cmp(&geom::norm(*q)))
        .and_then(geom::unit);
    normal.is_some_and(|n| {
        axes.iter()
            .all(|&z| geom::dot(z, n).abs() <= geom::SMOOTH_ARC_GAP)
    })
}

/// The shared volume where a curved spline face, or a cone or torus across the slices, or a
/// cylinder across one of the probe's own, comes near the probe: the ordinary passes cannot tell where such a face turns, so they refuse.
/// None and all of the probe are never read off the lines, which can miss a small dome: they
/// need every such face proved clear of the drawn-in probe ([`reach`]). Anything between needs
/// two passes along different axes to agree. A volume past *limit* of the probe is returned as
/// soon as one pass finds it: it can only refuse the caller's question.
fn past_curved(solid: &Classifier<'_>, probe: &Probe<'_>, limit: f64, smaller: f64) -> Option<f64> {
    past_curved_in(solid, probe, (limit, smaller), None)
}

/// [`past_curved`]; with *section* thin layers are left out (L1), and no answer is none or all.
fn past_curved_in(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
    (limit, smaller): (f64, f64),
    section: Option<f64>,
) -> Option<f64> {
    let rays = solid.rays();
    if !solid.members.as_deref()?.is_empty() {
        return None;
    }
    let (sb, pb) = (rays.bounds(), probe.bounds());
    let region = overlap(&sb, &pb)?;
    let faces = faces_meeting(rays, &region);
    let whole_slices = matches!(probe, Probe::Solid(p) if sliced_whole(rays, p, &region));
    let doubtful = |&f: &usize| match &rays.part.faces[f].surface {
        Surface::Freeform { surface, .. } => !curved::planar(surface),
        Surface::Cone { .. } | Surface::Torus { .. } | Surface::Offset(_) => true,
        Surface::Cylinder { frame, .. } => {
            whole_slices
                && matches!(probe, Probe::Solid(p) if round_axes(p).any(|z| askew(z, frame.z)))
        }
        _ => false,
    };
    let (doubtful, plain): (Vec<usize>, Vec<usize>) = faces.iter().partition(|f| doubtful(f));
    let crossing = doubtful
        .iter()
        .any(|&f| matches!(rays.part.faces[f].surface, Surface::Cylinder { .. }));
    // Every line and point below trusts the faces' own trims, wherever on the solid they are.
    let trims = |&f: &usize| {
        let plain = matches!(
            rays.part.faces[f].surface,
            Surface::Plane { .. }
                | Surface::Cylinder { .. }
                | Surface::Cone { .. }
                | Surface::Sphere { .. }
        );
        // On a spline surface closed in u or v rays and lines can miscount at the rim and the
        // seam (#877): refuse until that is cured.
        let (u, v) = rays.part.face_closed_spans(f);
        let closed = matches!(rays.part.faces[f].surface, Surface::Freeform { .. })
            && (u.is_finite() || v.is_finite());
        plain || (!closed && rays.part.trims_read(f))
    };
    if doubtful.is_empty() && section.is_none() || !rays.faces.iter().all(trims) {
        return None;
    }
    let whole = probe_volume(probe).filter(|&v| v > 0.)?;
    let agreement = AGREEMENT * whole.min(smaller);
    let hull = reach::Hull::of(probe);
    let inset = hull.inset(sb.diagonal());
    let proved = |f: &usize| matches!(reach::reach(rays.part, *f, &hull, inset, 0.), Some(None));
    let clear: Vec<usize> = doubtful
        .iter()
        .copied()
        .filter(|f| proved(f) || hollow::hollow(rays.part, *f, &hull, inset))
        .collect();
    let mut pieces: Vec<Vec<V3>> = Vec::new();
    for f in doubtful.iter().filter(|f| !clear.contains(f)) {
        if let Surface::Freeform { surface, .. } = &rays.part.faces[*f].surface {
            pieces.extend(
                reach::pieces(surface, &hull, inset)
                    .iter()
                    .map(|(net, ..)| {
                        net.iter()
                            .flatten()
                            .map(|h| [0, 1, 2].map(|k| h[k] / h[3]))
                            .collect()
                    }),
            );
        }
    }
    // A pass's volumes, and what its layers can hold.
    let pass = |inset: f64, turn: u8| {
        let booked = Cell::new(0.);
        let free = Free {
            clear: &clear,
            crossing,
            compared: clear.len() < doubtful.len(),
            turn,
            pieces: &pieces,
            layers: section.map(|s| (s, &booked)),
        };
        let (pair, _) = measured_in_frame(
            solid,
            probe,
            (region, inset),
            &|_| false,
            false,
            None,
            (None, Some(free)),
        )?;
        Some((pair, booked.get()))
    };
    // Neither none nor all of the probe, by more than may be missed (L5).
    let inner = |v: f64| v > agreement && whole - v > agreement;
    if clear.len() == doubtful.len() {
        // With no face inside, the probe is all material or all air.
        if plain.iter().all(proved) {
            if section.is_some() {
                return None;
            }
            return match solid.classify(probe.inner_point()?) {
                State::In => Some(whole),
                State::Out => Some(0.),
                State::On | State::Unknown => None,
            };
        }
        let within = (0..3)
            .all(|k| pb.min[k] >= sb.min[k] - COORD_FLOOR && pb.max[k] <= sb.max[k] + COORD_FLOOR);
        let volume = |turn| pass(0., turn).map(|(pair, booked)| (pair[0], booked));
        let measured = |turn| {
            if section.is_some() {
                return volume(turn);
            }
            match pass(inset, turn)?.0 {
                [0., _] => Some((0., 0.)),
                [_, 0.] if within => Some((whole, 0.)),
                _ => volume(turn),
            }
        };
        // Every turning height is known here, so a pass would do, but for edges that lie off
        // their faces: lines at the height of such a crack miss a wall. So two passes along
        // different axes must agree. None and all of the probe count only if both find exactly
        // that.
        let end = |v: f64| v == 0. || v == whole;
        let mut seen: Vec<(f64, f64)> = Vec::new();
        for (v, b) in (0..3).filter_map(measured) {
            // (L4.)
            let agrees = |&&(w, c): &&(f64, f64)| {
                v == w && b + c == 0. || !end(v) && !end(w) && (v - w).abs() + b + c <= agreement
            };
            if let Some(&(w, _)) = seen.iter().find(agrees) {
                // Where cylinders cross, none and all are never read off the lines.
                let allowed = section.map_or(!crossing || !end(w), |_| inner(w));
                return allowed.then_some(w);
            }
            seen.push((v, b));
        }
        return None;
    }
    // Both passes could miss the same turn of a face of the probe's own.
    let turns = |r: &RayCaster<'_>| {
        r.faces.iter().any(|&f| match &r.part.faces[f].surface {
            Surface::Freeform { surface, .. } => !curved::planar(surface),
            Surface::Plane { .. } | Surface::Cylinder { .. } | Surface::Sphere { .. } => false,
            _ => true,
        })
    };
    if limit == 0. || matches!(probe, Probe::Solid(p) if turns(p)) {
        return None;
    }
    // Whether the faces only cut a nick from a box: away from it the box is one piece without
    // a boundary in it, so all material or all air.
    let beside_one_spot = |spare: f64| {
        let Probe::Box(b) = probe else { return false };
        let mut spot = Bounds::empty();
        for &f in &doubtful {
            match reach::reach(rays.part, f, &hull, inset, spare) {
                Some(held) => held.iter().for_each(|h| spot.merge(h)),
                None => return false,
            }
        }
        let across = (0..3)
            .filter(|&k| spot.min[k] <= b.min[k] + inset && spot.max[k] >= b.max[k] - inset)
            .count();
        reach::volume(&spot) <= spare && across < 2 && plain.iter().all(proved)
    };
    let mut seen: Vec<(f64, f64)> = Vec::new();
    for turn in if crossing { [1, 2, 0] } else { [0, 2, 1] } {
        let Some(([m, _], b)) = pass(0., turn) else {
            // Only the slices along the common normal miss nothing (`sliced_whole`).
            if crossing && turn == 1 {
                return None;
            }
            continue;
        };
        if m / whole > limit {
            return Some(m);
        }
        let trusted = if crossing {
            &seen[..seen.len().min(1)]
        } else {
            &seen[..]
        };
        // (L4.)
        let agrees = |&&(v, c): &&(f64, f64)| (v - m).abs() + b + c <= agreement;
        if let Some(&(v, _)) = trusted.iter().find(agrees) {
            let beside = || section.is_none() && beside_one_spot(agreement);
            return (0. < v && v < whole && (inner(v) || beside())).then_some(v);
        }
        seen.push((m, b));
    }
    None
}

/// As [`shared_in`], over the part of the probe within *region*.
fn measured_in(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
    region: Bounds,
    inset: f64,
    stop: Stop<'_>,
    witness: bool,
    cut: CutRef<'_>,
) -> Option<(Pair, bool)> {
    measured_in_frame(
        solid,
        probe,
        (region, inset),
        stop,
        witness,
        cut,
        (None, None),
    )
}

fn measured_in_frame(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
    (region, inset): (Bounds, f64),
    stop: Stop<'_>,
    witness: bool,
    cut: CutRef<'_>,
    (remaining, free): (Option<usize>, Option<Free<'_>>),
) -> Option<(Pair, bool)> {
    let retry = remaining.is_some();
    let rays = solid.rays();
    let members = solid.members.as_deref()?;
    if !flat_edges_proved(rays) || matches!(probe, Probe::Solid(p) if !flat_edges_proved(p)) {
        return None;
    }
    let (sb, pb) = (rays.bounds(), probe.bounds());
    let whole = probe_volume(probe)?;
    // A probe whose box meets no face's box is wholly inside or wholly outside. Its centre lies
    // clear of every face, so `On` there is as unresolved as `Unknown`.
    if !rays.any_face_box_meets(&pb) {
        return match solid.classify(pb.centre()) {
            State::In => Some(([whole, 0.0], false)),
            State::Out => Some(([0.0, whole], false)),
            State::On | State::Unknown => None,
        };
    }
    // A planar probe's own slabs drop the solid's faces that only its axis-aligned box meets.
    let planar = match probe {
        Probe::Solid(p) => planar_slabs(p).map(|slabs| (p, slabs)),
        _ => None,
    };
    let planar = planar.as_ref().map(|(p, slabs)| (*p, slabs.as_slice()));
    let mut mine = Side::of_solid(rays, &region, planar, free.map_or(&[], |f| f.clear));
    let mut theirs = match probe {
        Probe::Box(b) => Side::of_box(b),
        Probe::Solid(p) => Side::of_solid(p, &region, None, &[]),
        Probe::Prism(p) => Side::of_prism(p),
    };
    if free.is_some_and(|f| f.crossing) {
        (mine, theirs) = (mine.without_seams(), theirs.without_seams());
    }
    // A fixed draw-in can consume a whole small body or a thin slab.
    // Keep it within both the local scale and the probe's calipers.
    let inset = if inset > 0. && members.is_empty() && (mine.curved || theirs.curved) {
        let narrow = planar
            .into_iter()
            .flat_map(|(_, slabs)| slabs)
            .map(|&(_, a, b)| b - a)
            .fold(f64::INFINITY, f64::min);
        let size = sb.diagonal().min(pb.diagonal());
        inset.min(narrow * 0.25).min(size * 1e-6)
    } else {
        inset
    };
    // Broad phase for scheduling extra cuts only. Where solids overlap,
    // their faces also cut one another. Their common line
    // can end at an edge of either solid, a third solid, or the probe.
    let internal = members.iter().enumerate().any(|(i, a)| {
        overlap(&region, &a.rays().bounds()).is_some_and(|b| {
            members[..i]
                .iter()
                .any(|m| overlap(&b, &m.rays().bounds()).is_some())
        })
    });
    let union_limit = || {
        if let Some(st) = cut {
            st.union_limit.set(true);
        }
        None
    };
    if internal && mine.planes.len() + theirs.planes.len() > MAX_UNION_PLANES {
        return union_limit();
    }
    // Slices across the probe's longest side, lines along its middle one (#505); a prism whose
    // run lies off every axis is sliced across its run, where its vertices sit at two heights
    // only.
    let run = planar.and_then(|(p, slabs)| prism_run(slabs).map(|r| (p, r)));
    let (frame, (h0, h1), across, start, reach) = match run {
        Some((p, (z, side))) => {
            // The side's normal, made square to the run within the tolerance `prism_run` allows.
            let x = geom::unit(geom::sub(side, geom::scale(z, geom::dot(side, z))))?;
            let frame = Frame {
                origin: [0.0; 3],
                x,
                y: geom::cross(z, x),
                z,
            };
            let (lo, hi) = points_span(p, frame.z)?;
            let (xlo, xhi) = points_span(p, frame.x)?;
            let (h, s) = (span(&[region], frame.z), span(&[region], frame.x));
            let y = span(&[sb, pb], frame.y);
            (
                frame,
                (h.0.max(lo) + inset, h.1.min(hi) - inset),
                (s.0.max(xlo) + inset, s.1.min(xhi) - inset),
                y.0 - 1.0,
                y.1 - y.0 + 2.0,
            )
        }
        None => {
            let [z, x, y] = slice_axes(geom::sub(pb.max, pb.min));
            let unit = |i: usize| [0, 1, 2].map(|k| if k == i { 1.0 } else { 0.0 });
            let frame = Frame {
                origin: [0.0; 3],
                x: unit(x),
                y: unit(y),
                z: unit(z),
            };
            let start = sb.min[y].min(pb.min[y]) - 1.0;
            (
                frame,
                (region.min[z] + inset, region.max[z] - inset),
                (region.min[x] + inset, region.max[x] - inset),
                start,
                sb.max[y].max(pb.max[y]) + 1.0 - start,
            )
        }
    };
    // With oblique barrels and a planar counterpart, slice along the
    // common normal. Preserve the middle half of even a very thin slab.
    let strips = match (
        members.is_empty() && free.is_none_or(|f| f.turn == 0),
        mine.curved,
        theirs.curved,
    ) {
        (true, true, false) => curved::strips(retry, &mine, &theirs),
        (true, false, true) => curved::strips(retry, &theirs, &mine),
        _ => None,
    };
    if retry && strips.is_none() {
        return None;
    }
    // Prefer circular sections on a single solid. Project the whole overlap
    // box onto the new axes, including both solids along the ray direction.
    let curved = mine.curved || theirs.curved;
    let (frame, (h0, h1), across, start, reach) = if let Some((f, _)) = &strips {
        let (mut lo, mut hi) = span(&[region], f.z);
        let flat = if mine.curved { &theirs } else { &mine };
        // The projected world box can dwarf a tilted slab. Bound the
        // integral by the actual vertices, but keep the air beyond the
        // solid when checking a curved probe for full containment.
        if (mine.curved || inset == 0.)
            && let Some(r) = flat.rays
            && r.faces
                .iter()
                .all(|&i| matches!(r.part.faces[i].surface, Surface::Plane { .. }))
            && let Some((a, b)) = points_span(r, f.z)
        {
            lo = lo.max(a);
            hi = hi.min(b);
        }
        let pad = inset.min(0.25 * (hi - lo));
        let (a, b) = span(&[region], f.x);
        let (l, r) = span(&[sb, pb], f.y);
        (
            *f,
            (lo + pad, hi - pad),
            (a + inset, b - inset),
            l - 1.,
            r - l + 2.,
        )
    } else if members.is_empty()
        && let Some(f) = curved::axes(&mine, &theirs, probe, inset)
        && !(theirs.curved_faces.is_empty()
            && mine.cylinder_outlines_suffice()
            && theirs.cylinder_outlines_suffice()
            // Crossed barrels need rays normal to both axes. Along
            // either barrel the approximate spline trim can disagree
            // with the circular chord at their junction.
            && curved::Section::cross(&mine, f).is_none()
            && !mine.elliptic_joint()
            && [frame.x, frame.y, frame.z]
                .iter()
                .any(|&n| geom::norm(geom::cross(n, f.z)) < 1e-12))
    {
        let range = |n| {
            let (lo, hi) = span(&[region], n);
            (lo + inset, hi - inset)
        };
        let (lo, hi) = span(&[sb, pb], f.y);
        (f, range(f.z), range(f.x), lo - 1., hi - lo + 2.)
    } else {
        (frame, (h0, h1), across, start, reach)
    };
    // The same measurement with its lines, and its slices, along other axes.
    let turned = free.map_or(0, |f| f.turn);
    // Two cylinders across each other have their own three ways round. Slices along the common
    // normal of the axes, where all show as strips, miss nothing (`sliced_whole`); lines along
    // either axis, where one is a circle and the other a strip, check them.
    let crossing = free.filter(|f| f.crossing).and_then(|_| {
        // The pair furthest from parallel: the normal of a nearly parallel one is round-off.
        let theirs: Vec<V3> = theirs.round_axes().collect();
        let (u, v) = mine
            .round_axes()
            .flat_map(|u| theirs.iter().map(move |&v| (u, v)))
            .max_by(|&(a, b), &(c, d)| {
                let sine = |p, q| geom::norm(geom::cross(p, q));
                sine(a, b).total_cmp(&sine(c, d))
            })
            .filter(|&(u, v)| askew(u, v))?;
        let n = geom::unit(geom::cross(u, v))?;
        Some(match turned {
            1 => {
                let y = geom::add(u, geom::scale(v, geom::dot(u, v).signum()));
                let y = geom::unit(y)?;
                (geom::cross(y, n), y, n)
            }
            2 => (n, u, geom::cross(n, u)),
            _ => (n, v, geom::cross(n, v)),
        })
    });
    let (frame, (h0, h1), across, start, reach) = if turned == 0 && crossing.is_none() {
        (frame, (h0, h1), across, start, reach)
    } else {
        let Frame { x, y, z, .. } = frame;
        let (x, y, z) = crossing.unwrap_or(if turned == 1 { (z, x, y) } else { (y, z, x) });
        let range = |n| {
            let (lo, hi) = span(&[region], n);
            (lo + inset, hi - inset)
        };
        let (lo, hi) = span(&[sb, pb], y);
        (
            Frame { x, y, z, ..frame },
            range(z),
            range(x),
            lo - 1.,
            hi - lo + 2.,
        )
    };
    if h1 <= h0 || across.1 <= across.0 {
        return Some(([0.0, 0.0], false));
    }
    let mut hs = Vec::new();
    let mut widths = Vec::new();
    let curved_union = !members.is_empty() && (mine.curved || !theirs.curved_faces.is_empty());
    if curved_union {
        if mine.curved && theirs.curved {
            return None;
        }
        let side = if mine.curved { &mine } else { &theirs };
        if cylinder_breaks(side, &frame, &mut hs, &mut widths).is_none() {
            return union_limit();
        }
    }
    // The integrators take plain lengths: a line either shape cannot resolve is noted here, and
    // the whole answer refused.
    let local_unres = Cell::new(false);
    let fc = cut.and_then(|st| {
        let s = FlatSolid::cached(rays)?;
        let q = match probe {
            Probe::Box(_) => None,
            Probe::Prism(p) if prism_is_flat_closed(p) => None,
            Probe::Solid(p) => Some((FlatSolid::cached(p)?, &pb)),
            Probe::Prism(_) => return None,
        };
        Some(FlatCuts::new(
            st,
            ((s, &sb), q),
            &frame,
            ((h0, h1), across),
            inset == 0.0,
        ))
    });
    let active = fc.as_ref().map(|c| c.4);
    let unres = active.map_or(&local_unres, |s| &s.unres);
    let bad = || unres.get() || active.is_some_and(|s| s.doubt.get());
    let lines = Cell::new(0);
    let bounded = internal || curved;
    let budget = if crossing.is_some() || free.is_some_and(|f| f.layers.is_some()) {
        MAX_CROSSING_LINES
    } else if internal || curved_union || free.is_some() {
        MAX_UNION_LINES
    } else {
        remaining.unwrap_or(MAX_CURVED_LINES)
    }
    .min(LINES_LEFT.get());
    let linear = strips.is_some() || crossing.is_some() && turned == 1;
    let (section, tool_section) = match strips {
        Some((_, pair)) if mine.curved => (pair, None),
        Some((_, pair)) => (None, pair),
        None => (
            members
                .is_empty()
                .then(|| curved::Section::of(&mine, frame))
                .flatten(),
            curved::Section::of(&theirs, frame),
        ),
    };
    // A closed surface's meridian seam is not a trim. Intersecting it with
    // every chord plane would create a separate slab for each chord.
    if matches!(section, Some(curved::Section::Round { ref planes,.. }) if planes.is_empty()) {
        mine.edges.clear();
    }
    if matches!(tool_section, Some(curved::Section::Round { ref planes,.. }) if planes.is_empty()) {
        theirs.edges.clear();
    }
    // A thin slab can be narrower than two insets along the common
    // normal. Keep its middle half for the presence pass; the volume
    // pass still takes the full interval.
    let ray_inset = if matches!(
        section.as_ref().or(tool_section.as_ref()),
        Some(curved::Section::Cross { .. })
    ) {
        let (lo, hi) = span(&[region], frame.y);
        inset.min((hi - lo) * 0.25)
    } else {
        inset
    };
    // Traced coincident faces can leave a spurious nanometre of
    // material. Analytic chords at an apex or between two round
    // sections can genuinely be that short, even well inside a chip.
    let short_chords = inset == 0.
        && section
            .iter()
            .chain(&tool_section)
            .any(|shape| match shape {
                curved::Section::Cone { slope, .. } => *slope != 0.,
                curved::Section::Round { major, planes, .. } => *major > 0. && planes.is_empty(),
                _ => false,
            });
    let chord_floor = if short_chords { 0. } else { 1e-9 };
    let ranged = if matches!(probe, Probe::Box(_))
        && members.is_empty()
        && section.is_none()
        && active.is_none()
        && mine.curved
    {
        rays.ranged_hits(pb, frame.y, start, reach)
    } else {
        None
    };
    #[cfg(test)]
    let ranged = ranged.filter(|_| !tests::FORCE_FULL.get());
    let length = |h: f64, s: f64, spans: Option<&mut Vec<Span>>| {
        // One unanswered line already refuses this whole pass. Later samples
        // cannot restore an answer, and the accumulated numbers will be discarded:
        // these placeholder zeros must never become a published air/material result.
        if bad() {
            return [0.0, 0.0];
        }
        if bounded {
            if lines.get() >= budget {
                unres.set(true);
                return [0.0, 0.0];
            }
            lines.set(lines.get() + 1);
        }
        #[cfg(test)]
        tests::SHARED_LINES.with(|count| count.set(count.get() + 1));
        let origin = geom::add(
            geom::add(geom::scale(frame.z, h), geom::scale(frame.x, s)),
            geom::scale(frame.y, start),
        );
        let (probed, material) = if let Probe::Solid(p) = probe
            && inset > 0.
            && curved
            && members.is_empty()
            && section.is_none()
            && tool_section.is_none()
        {
            // Along the run of a swept profile a sideways nudge can
            // cross a wall and change the chord by the entire depth.
            traced_intervals(p, Some(rays), origin, frame.y, reach).unzip()
        } else {
            let probed = match (probe, active, &tool_section) {
                (_, _, Some(c)) => Some(c.intervals(h, s, start)),
                (Probe::Solid(p), Some(st), _) => intervals_on(p, origin, frame.y, reach, Some(st)),
                _ => probe.intervals(origin, frame.y, reach),
            };
            // A supporting circle can put a break well outside the trimmed
            // probe. Without an interval in the probe neither material nor
            // air can contribute, whatever the line meets elsewhere.
            if curved && probed.as_ref().is_some_and(|spans| spans.is_empty()) {
                return [0.; 2];
            }
            let material = if let Some(c) = &section {
                Some(c.intervals(h, s, start))
            } else if members.is_empty() {
                probe_intervals_on(rays, origin, frame.y, reach, active, ranged.as_ref())
            } else {
                union_on(members, origin, frame.y, reach, active)
            };
            (probed, material)
        };
        let (Some(material), Some(probed)) = (material, probed) else {
            if let Some(s) = active {
                s.altered.set(true);
            }
            active.map_or(&local_unres, |s| &s.doubt).set(true);
            return [0.0, 0.0];
        };
        let inside: Vec<(f64, f64)> = probed
            .into_iter()
            .map(|(a, b)| (a + ray_inset, b - ray_inset))
            .filter(|(a, b)| a < b)
            .collect();
        let shared = overlap_length(&material, &inside, spans, chord_floor);
        let air = if curved && inset == 0.0 {
            0.0
        } else {
            overlap_length(&gaps(&material, reach), &inside, None, 1e-9)
        };
        [shared, air]
    };
    // FlatCuts requires one closed solid. On a compound, keep projected
    // edges even beyond the region on both sides (#760). If the entire
    // probe is in the region its edges are already present.
    let mut projected = Vec::new();
    if !members.is_empty() {
        let slabs = [(frame.x, across.0, across.1), (frame.z, h0, h1)];
        projected = line_edges(rays, solid.edge_ids().iter().copied(), &slabs);
        if let Probe::Solid(p) = probe
            && region != pb
        {
            let ids = p.faces.iter().flat_map(|&f| p.part.face_edges(f));
            projected.extend(line_edges(p, ids, &slabs));
        }
    }
    // Compounds already have axis-aligned cylinder breaks or were refused
    // above. Keep those heights and the union's integration bounds intact.
    let split = if members.is_empty() {
        let real_edges = mine.edges.len();
        let probe_edges = theirs.edges.len();
        // Only split for a rim on the cylinder supplying the outlines (#771).
        // Gather both sets of breaks even when the first side already qualifies.
        let split = mine.cylinder_outlines_suffice()
            && theirs.cylinder_outlines_suffice()
            && (mine.outlines(frame, &theirs, &region, &mut hs)
                | theirs.outlines(frame, &mine, &region, &mut hs));
        if !split {
            hs.clear();
            mine.edges.truncate(real_edges);
            theirs.edges.truncate(probe_edges);
        }
        split
    } else {
        false
    };
    if crossing.is_some() {
        curved::outline_meets(&mine, &theirs, frame, &mut hs);
    }
    if members.is_empty() && !mine.curved_faces.is_empty() && !theirs.curved_faces.is_empty() {
        let known = curved::contacts(&mine, &theirs, frame, &mut hs, &mut widths);
        if !free.is_some_and(|f| f.compared) {
            known?;
        }
    }
    let mut splines = curved::Splines::default();
    if curved {
        splines.add(&mine, &theirs, frame.z, &mut hs, section.as_ref(), &region)?;
        splines.add(
            &theirs,
            &mine,
            frame.z,
            &mut hs,
            tool_section.as_ref(),
            &region,
        )?;
    }
    let supported = !curved || !members.is_empty() || {
        let known = curved::heights(&mine, &theirs, frame.z, &mut hs)
            & curved::heights(&theirs, &mine, frame.z, &mut hs);
        known || free.is_some_and(|f| f.compared)
    };
    // Each spline piece's range of heights, and across the slices.
    let pieces: Vec<(Span, Span)> = free
        .into_iter()
        .flat_map(|f| f.pieces)
        .map(|points| {
            let range = |n: V3| {
                points
                    .iter()
                    .map(|&p| geom::dot(p, n))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| {
                        (a.min(d), b.max(d))
                    })
            };
            (range(frame.z), range(frame.x))
        })
        .collect();
    hs.extend(pieces.iter().flat_map(|&((a, b), _)| [a, b]));
    // The inset needs only presence or absence on the open panels.
    // A sampled prism keeps every plane pair, but its chords are straight
    // in the ray query. Only a curved surface needs adaptive integration.
    let round = !mine.curved_faces.is_empty() || !theirs.curved_faces.is_empty();
    // Two passes that need only agree to AGREEMENT can't use more than this. Round-off in a
    // narrow panel would fail them otherwise.
    let share = if crossing.is_some() {
        1e-3 * AGREEMENT
    } else {
        2e-12
    };
    let rule = if round && inset == 0. {
        // Scale the absolute error allowance with the volume of the
        // overlap box, so a change of length units rescales it cubically.
        Rule::Adaptive(
            share * geom::sub(region.max, region.min).iter().product::<f64>(),
            unres,
        )
    } else {
        Rule::Exact
    };
    // Breaks in height: both shapes' vertices and turning points, and each shape's straight
    // edges piercing the other's faces.
    let at = |v: V3, axis: V3| geom::dot(v, axis);
    for e in mine.edges.iter().chain(&theirs.edges).chain(&projected) {
        hs.extend(turning_points(&e.points, frame.z));
    }
    if internal {
        union_heights(rays.part, &mine, &theirs, frame.z, &mut hs);
    }
    // In a split pass, also pierce curved faces with sampled chords. Ignore
    // artificial ends or a rim lying on a face would split at every sample.
    // A level chord or one clear of the overlap adds no height.
    let live = |w: &[V3]| {
        let dp = geom::sub(w[1], w[0]);
        at(dp, frame.z).abs() > 1e-9 && ray_meets_box(w[0], dp, 1., &region, COORD_FLOOR)
    };
    for (side, other) in [(&mine, &theirs), (&theirs, &mine)]
        .into_iter()
        .chain((internal && mine.curved).then_some((&mine, &mine)))
    {
        for e in side
            .edges
            .iter()
            .filter(|e| e.straight || (split && other.curved))
        {
            for w in e.points.windows(2).filter(|w| e.straight || live(w)) {
                let p = w[0];
                let Some(dir) = geom::unit(geom::sub(w[1], p)) else {
                    continue;
                };
                let span = geom::dist(p, w[1]);
                let ts: Vec<_> = match other.rays {
                    Some(r) => r.hits(p, dir, span)?.into_iter().map(|hit| hit.t).collect(),
                    None => probe
                        .intervals(p, dir, span)?
                        .into_iter()
                        .flat_map(|(a, b)| [a, b])
                        .collect(),
                };
                for t in ts {
                    if e.straight || (1e-9 < t && t < span - 1e-9) {
                        hs.push(at(geom::add(p, geom::scale(dir, t)), frame.z));
                    }
                }
            }
        }
    }
    // Breaks across a slice: both shapes' edges crossing it, the lines shared by a plane of
    // each crossing it, and the curves where a plane of one meets a curved face of the other:
    // a sliver of material between such a curve and the nearest edge can be narrower than the
    // spacing of the Gauss points and be missed by both rules.
    // A curved probe's sides bend the length across a slice where no break falls, and the
    // adaptive rule there has leaned on every plane pair's break for resolution
    // (tests/tilted_probe.rs: 6.7e-6 of the answer with them, 2.4e-4 without): it keeps them.
    // A curved solid with a planar probe loses no break it needs: a dropped point lies off one
    // of its two plane faces, so it is no corner of the section; the curved faces' own breaks
    // (edges and plane-curve meets) are kept either way.
    let only_where_faces_are = !theirs.curved;
    if only_where_faces_are {
        (mine, theirs) = (mine.with_extents(), theirs.with_extents());
    }
    let pairs = only_where_faces_are.then(|| live_pairs(&mine, &theirs, frame.z, (h0, h1)));
    let internal_pairs = internal.then(|| {
        let mut pairs = live_pairs(&mine, &mine, frame.z, (h0, h1));
        let owner = |i: usize| mine.planes[i].3.and_then(|f| rays.part.faces[f].solid);
        pairs.retain(|&(i, j, ..)| i < j && owner(i) != owner(j));
        pairs
    });
    // The projected world box of a tilted sweep can extend far beyond
    // both caps (#738). Keep the original breaks, inset and Gauss nodes.
    // A slice outside the probe's full support contributes neither
    // material nor air. Use all trims, including those outside region.
    let support = match probe {
        Probe::Solid(p)
            if members.is_empty()
                && !theirs.curved_faces.is_empty()
                && frame.z.iter().all(|c| c.abs() < 1.)
                && p.part.unresolved_edges().is_empty()
                && p.part.unresolved_faces().is_empty()
                && p.faces.iter().all(|&f| {
                    matches!(
                        p.part.faces[f].surface,
                        Surface::Plane { .. } | Surface::Cylinder { .. }
                    )
                }) =>
        {
            probe_support(p, frame.z)
        }
        _ => None,
    };
    #[cfg(test)]
    if support.is_some() {
        tests::SUPPORTS.set(tests::SUPPORTS.get() + 1);
    }
    let asked = Cell::new(f64::NAN);
    let area = |h: f64| {
        if bad() || support.is_some_and(|(lo, hi)| h < lo || h > hi) {
            return [0.0, 0.0];
        }
        asked.set(h);
        let mut ss = widths.clone();
        if linear {
            curved::line_breaks(&mine, &theirs, frame, h, &mut ss);
        }
        splines.widths(frame, h, &mut ss);
        for &((a, b), (l, r)) in &pieces {
            if a <= h && h <= b {
                ss.extend([l, r]);
            }
        }
        for shape in section.iter().chain(&tool_section) {
            shape.junction(h, &mut ss);
        }
        let mut circles = Vec::new();
        let circular = curved && members.is_empty() && {
            let left = curved::widths(&mine, frame, h, start, &mut ss, &mut circles);
            let split = circles.len();
            let right = curved::widths(&theirs, frame, h, start, &mut ss, &mut circles);
            curved::Circle::split_at_contacts(&circles, split, &mut ss);
            left && right
        };
        for e in mine.edges.iter().chain(&theirs.edges) {
            if curved && let Some(c) = e.curve {
                if let Some(ps) = curved::intersections(c, frame.z, h) {
                    ss.extend(ps.map(|p| at(p, frame.x)));
                }
                continue;
            }
            ss.extend(crossings(e, frame.z, h).map(|p| at(p, frame.x)));
        }
        ss.extend(
            plane_breaks_in(&mine, &theirs, frame.z, h, pairs.as_deref())
                .into_iter()
                .map(|v| at(v, frame.x)),
        );
        if let Some(pairs) = &internal_pairs {
            ss.extend(
                plane_breaks_in(&mine, &mine, frame.z, h, Some(pairs))
                    .into_iter()
                    .chain(plane_cuts(&mine, &mine, frame.z, h, &region))
                    .map(|v| at(v, frame.x)),
            );
        }
        for (curved, flat) in [(&mine, &theirs), (&theirs, &mine)] {
            ss.extend(
                plane_cuts(curved, flat, frame.z, h, &region)
                    .into_iter()
                    .map(|v| at(v, frame.x)),
            );
        }
        if !projected.is_empty() {
            let guards: Vec<_> = projected
                .iter()
                .flat_map(|e| crossings(e, frame.z, h).map(|p| at(p, frame.x)))
                .collect();
            // A remote edge cannot bend the integral. For the two-point
            // rule split only when a sample would actually graze one.
            if !matches!(rule, Rule::Exact) || grazes(across, &ss, &guards) {
                ss.extend(guards);
            }
        }
        let live = fc.as_ref().map(|c| c.live_at(h));
        let s_rule = match (fc.as_ref(), live.as_deref()) {
            (Some(c), Some(l)) => Rule::Cut(c, Some((h, l))),
            _ => rule.per(h1 - h0),
        };
        if circular && let Rule::Adaptive(tol, failed) = s_rule {
            return curved::section(
                &|x, spans| length(h, x, spans),
                across,
                ss,
                tol,
                failed,
                &circles,
                short_chords,
            );
        }
        integrate(&|s| length(h, s, None), across, ss, s_rule)
    };

    if linear {
        // Corners of a tilted slab project to its end height with a few
        // ulps of scatter. Sampling between those copies puts rays on
        // the face itself, where the parity is indeterminate.
        let noise = 64. * f64::EPSILON * reach.max(h0.abs()).max(h1.abs());
        hs.retain(|&h| h > h0 + noise && h < h1 - noise);
    }
    let h_rule = fc.as_ref().map_or(rule, |c| Rule::Cut(c, None));
    let panel_count = hs.len() + 1;
    // The parts of the range between the layers (L1, L3), and what the layers can hold (L2).
    let parts = free.and_then(|f| f.layers).filter(|_| inset == 0.);
    let parts = parts.map(|(section, booked)| {
        let mut layers = curved::turns(&mine, &region, frame.z);
        layers.extend(curved::turns(&theirs, &region, frame.z));
        let parts = gaps_between((h0, h1), layers);
        let kept: f64 = parts.iter().map(|&(a, b)| b - a).sum();
        booked.set(booked.get() + section * (h1 - h0 - kept).max(0.));
        parts
    });
    let total = if let Some(parts) = parts {
        let rule = h_rule.per(parts.len().max(1) as f64);
        let mut total = [0.; 2];
        for part in parts {
            total = add(
                total,
                integrate_until(&area, part, hs.clone(), rule, &|_| unres.get()).0,
            );
        }
        Some((total, false))
    } else if witness {
        let slab = |lo, hi| {
            let value = h_rule.interval(&area, lo, hi, panel_count);
            (!bad()).then_some(value)
        };
        integrate_witness_slabs(&slab, (h0, h1), hs, stop)
    } else {
        Some(integrate_until(&area, (h0, h1), hs, h_rule, &|total| {
            unres.get() || stop(total)
        }))
    };
    LINES_LEFT.set(LINES_LEFT.get().saturating_sub(lines.get()));
    // What was left out may be all there is: an answer of nothing at all needs the uncut pass.
    let nothing = active.is_some_and(|s| s.thin.iter().any(|w| w.get() > 0.0))
        && matches!(total, Some(([0.0, air], false)) if inset == 0.0 || air == 0.0);
    if unres.get() && inset == 0. {
        // The last slice asked is the one that didn't settle (L6).
        let mut layers = curved::turns(&mine, &region, frame.z);
        layers.extend(curved::turns(&theirs, &region, frame.z));
        let h = asked.get();
        if layers
            .iter()
            .any(|&(a, b)| a - NARROW < h && h < b + NARROW)
        {
            UNSETTLED.set(true);
        }
    }
    let uncertain = splines.unresolved_contact && matches!(total, Some(([0., _], false)));
    if !supported || bad() || total.is_none() || nothing || uncertain {
        // A trimmed barrel can have an unresolved ray through an end
        // disk or a noisy length near a grazing ray. Discard the pass
        // and try a different transverse direction with the unused
        // line budget. All break and convergence checks still apply.
        if !retry
            && supported
            && bad()
            && lines.get() < MAX_CURVED_LINES
            && members.is_empty()
            && active.is_none()
            && mine.curved != theirs.curved
            && mine.curved_faces.len() + theirs.curved_faces.len() >= 2
            && (!linear || (section.is_none() && tool_section.is_none()))
        {
            return measured_in_frame(
                solid,
                probe,
                (region, inset),
                stop,
                witness,
                cut,
                (Some(MAX_CURVED_LINES - lines.get()), free),
            );
        }
        if let Some(s) = active {
            s.fallback.set(true);
        }
        return None;
    }
    total
}

/// What is left of a range without these stretches.
fn gaps_between((lo, hi): Span, mut out: Vec<Span>) -> Vec<Span> {
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut parts, mut from) = (Vec::new(), lo);
    for (a, b) in out {
        if a > from {
            parts.push((from, a.min(hi)));
        }
        from = from.max(b);
        if from >= hi {
            return parts;
        }
    }
    parts.push((from, hi));
    parts
}

/// A cylinder's silhouette may have no edge, e.g. a seamless band between
/// caps. Split at its extrema perpendicular to the axis. Only coaxial bands
/// are supported: other curved intersections can fall between all samples.
fn cylinder_breaks(
    side: &Side<'_>,
    frame: &Frame,
    heights: &mut Vec<f64>,
    widths: &mut Vec<f64>,
) -> Option<()> {
    let rays = side.rays?;
    let mut axis = None;
    for &f in &side.curved_faces {
        let Surface::Cylinder { frame: c, radius } = rays.part.faces[f].surface else {
            return None;
        };
        if ![frame.x, frame.y, frame.z]
            .iter()
            .any(|&n| geom::norm(geom::cross(n, c.z)) <= 1e-12)
        {
            return None;
        }
        if let Some((o, d)) = axis
            && (geom::norm(geom::cross(d, c.z)) > 1e-12
                || geom::norm(geom::cross(geom::sub(c.origin, o), d)) > 1e-12)
        {
            return None;
        }
        axis.get_or_insert((c.origin, c.z));
        for (n, breaks) in [(frame.x, &mut *widths), (frame.z, &mut *heights)] {
            if geom::dot(n, c.z).abs() <= 1e-12 {
                let t = geom::dot(c.origin, n);
                breaks.extend([t - radius, t + radius]);
            }
        }
    }
    Some(())
}

/// A shared line between solids can end at a face of either solid, the
/// probe or another solid. For planar boundaries these triples also cover
/// every edge piercing, without casting each edge through the whole part.
fn union_heights(part: &crate::Part, mine: &Side<'_>, theirs: &Side<'_>, z: V3, hs: &mut Vec<f64>) {
    let owner = |f: Option<usize>| f.and_then(|f| part.faces[f].solid);
    for (i, &(n, d, a, f)) in mine.planes.iter().enumerate() {
        for &(m, e, b, g) in &mine.planes[..i] {
            if owner(f) == owner(g)
                || geom::norm(geom::cross(n, m)) <= 1e-12
                || (0..3).any(|k| a.min[k] > b.max[k] || b.min[k] > a.max[k])
            {
                continue;
            }
            for &(l, t, c, _) in mine.planes.iter().chain(&theirs.planes) {
                if let Some(p) = three_planes(n, d, m, e, l, t)
                    && [a, b, c].iter().all(|bx| bx.contains(p, COORD_FLOOR))
                {
                    hs.push(geom::dot(p, z));
                }
            }
        }
    }
}

/// An axis-aligned probe's slicing axes from its side lengths, as `[height, across, line]`:
/// sliced across its longest side, lines along the middle one. Chosen by length, not coordinate
/// order, so a rotation that permutes the part's axes measures along the same sides (#505); only
/// a tie falls back to the coordinate order.
fn slice_axes(size: V3) -> [usize; 3] {
    let z = (0..3)
        .max_by(|&i, &j| size[i].total_cmp(&size[j]))
        .unwrap_or(2);
    let (a, b) = ((z + 1) % 3, (z + 2) % 3);
    if size[a] > size[b] {
        [z, b, a]
    } else {
        [z, a, b]
    }
}

/// Where a plane of *flat* meets a curved face of *curved* in the slice `z · p = h`: the line
/// the plane shares with the slice, cut by the face's surface, where both faces claim the point.
fn plane_cuts(curved: &Side<'_>, flat: &Side<'_>, z: V3, h: f64, region: &Bounds) -> Vec<V3> {
    let Some(rays) = curved.rays.filter(|_| !curved.curved_faces.is_empty()) else {
        return Vec::new();
    };
    let reach = region.diagonal();
    let mut out = Vec::new();
    for &(n, d, plane_box, plane_face) in &flat.planes {
        let Some(dir) = geom::unit(geom::cross(n, z)) else {
            continue;
        };
        let Some(mid) = three_planes(n, d, z, h, dir, geom::dot(region.centre(), dir)) else {
            continue;
        };
        let origin = geom::sub(mid, geom::scale(dir, reach));
        if !ray_meets_box(origin, dir, 2.0 * reach, &plane_box, COORD_FLOOR) {
            continue;
        }
        for &f in &curved.curved_faces {
            if !ray_meets_box(origin, dir, 2.0 * reach, &rays.face_boxes[f], COORD_FLOOR) {
                continue;
            }
            // A line that grazes the surface lies along it (a face lying on the plane): there the
            // faces coincide rather than cut.
            let Some((ts, false)) = rays.part.faces[f]
                .surface
                .ray_hits(origin, dir, 2.0 * reach)
            else {
                continue;
            };
            for t in ts {
                let v = geom::add(origin, geom::scale(dir, t));
                let on_plane = match (flat.rays, plane_face) {
                    (Some(owner), Some(g)) => owner.claims(g, v),
                    _ => plane_box.contains(v, COORD_FLOOR),
                };
                if on_plane && rays.claims(f, v) {
                    out.push(v);
                }
            }
        }
    }
    out
}

/// Plane indices `(mine, theirs)` and a padded height span holding every slice where both meet.
type PlanePair = (usize, usize, f64, f64);

/// [`plane_breaks_in`] on one slice.
#[cfg(test)]
fn plane_breaks(
    mine: &Side<'_>,
    theirs: &Side<'_>,
    z: V3,
    h: f64,
    only_where_faces_are: bool,
) -> std::vec::IntoIter<V3> {
    let pairs = only_where_faces_are.then(|| live_pairs(mine, theirs, z, (h, h)));
    plane_breaks_in(mine, theirs, z, h, pairs.as_deref()).into_iter()
}

/// Where the line a plane of *mine* shares with a plane of *theirs* crosses the slice
/// `z · p = h`. With *pairs* (`only_where_faces_are`), kept only where both faces can be (within
/// each one's box and its extents in its own plane): elsewhere it is no corner of the arrangement
/// (a many-sided pocket and its cavity probe made each slice ~4,700 breaks after dedup, so
/// ~28,000 integration lines, #530).
fn plane_breaks_in(
    mine: &Side<'_>,
    theirs: &Side<'_>,
    z: V3,
    h: f64,
    pairs: Option<&[PlanePair]>,
) -> Vec<V3> {
    let Some(pairs) = pairs else {
        return (0..mine.planes.len())
            .flat_map(|i| {
                let (n1, d1, ..) = mine.planes[i];
                (0..theirs.planes.len()).filter_map(move |j| {
                    let (n2, d2, ..) = theirs.planes[j];
                    three_planes(n1, d1, n2, d2, z, h)
                })
            })
            .collect();
    };
    let on_face = |side: &Side<'_>, index: usize, point: V3| {
        side.planes[index].2.contains(point, COORD_FLOOR)
            && side.extents[index].is_none_or(|axes| {
                axes.iter().all(|&(axis, lo, hi)| {
                    let coord = geom::dot(point, axis);
                    lo - COORD_FLOOR <= coord && coord <= hi + COORD_FLOOR
                })
            })
    };
    pairs
        .iter()
        .filter(|&&(.., lo, hi)| lo <= h && h <= hi)
        .filter_map(|&(i, j, ..)| {
            let ((n1, d1, ..), (n2, d2, ..)) = (mine.planes[i], theirs.planes[j]);
            three_planes(n1, d1, n2, d2, z, h)
                .filter(|&point| on_face(mine, i, point) && on_face(theirs, j, point))
        })
        .collect()
}

/// Plane pairs live in *heights*, padded for rounding so no slice point [`plane_breaks_in`] keeps is lost.
fn live_pairs(mine: &Side<'_>, theirs: &Side<'_>, z: V3, heights: (f64, f64)) -> Vec<PlanePair> {
    let mut out = Vec::new();
    for (i, &(n1, d1, mine_box, _)) in mine.planes.iter().enumerate() {
        for (j, &(n2, d2, theirs_box, _)) in theirs.planes.iter().enumerate() {
            let det = geom::dot(n1, geom::cross(n2, z));
            if !(det.is_finite() && det.abs() > 1e-12) {
                continue;
            }
            let (cross1, cross2, cross3) =
                (geom::cross(n2, z), geom::cross(z, n1), geom::cross(n1, n2));
            let base = geom::add(geom::scale(cross1, d1), geom::scale(cross2, d2));
            let (origin, slope) = (geom::scale(base, 1.0 / det), geom::scale(cross3, 1.0 / det));
            let padding = 2.0 * COORD_FLOOR
                + 1e-9
                    * (1.0
                        + geom::norm(origin)
                        + heights.0.abs().max(heights.1.abs()) * geom::norm(slope));
            let (mut lo, mut hi) = (heights.0 - COORD_FLOOR, heights.1 + COORD_FLOOR);
            let box_axes = [0, 1, 2].map(|k| {
                (
                    origin[k],
                    slope[k],
                    mine_box.min[k].max(theirs_box.min[k]),
                    mine_box.max[k].min(theirs_box.max[k]),
                )
            });
            let face_extents = mine.extents[i].iter().chain(&theirs.extents[j]).flatten();
            let plane_axes = face_extents.map(|&(axis, low, high)| {
                (geom::dot(origin, axis), geom::dot(slope, axis), low, high)
            });
            for (offset, rate, min, max) in box_axes.into_iter().chain(plane_axes) {
                let (lower, upper) = (min - padding, max + padding);
                if (offset + rate + lower + upper).is_finite()
                    && rate.abs() > 1e-300
                    && lower <= upper
                {
                    let (start, end) = ((lower - offset) / rate, (upper - offset) / rate);
                    (lo, hi) = (lo.max(start.min(end)), hi.min(start.max(end)));
                } else if (offset + rate + lower + upper).is_finite()
                    && (lower > upper || !(lower..=upper).contains(&offset))
                {
                    (lo, hi) = (1.0, 0.0);
                }
            }
            if lo <= hi {
                out.push((i, j, lo, hi));
            }
        }
    }
    out
}

/// The point three planes `n · p = d` share, if they meet in one.
fn three_planes(n1: V3, d1: f64, n2: V3, d2: f64, n3: V3, d3: f64) -> Option<V3> {
    #[cfg(test)]
    tests::THREE_PLANES.with(|count| count.set(count.get() + 1));
    let det = geom::dot(n1, geom::cross(n2, n3));
    if det.abs() <= 1e-12 {
        return None;
    }
    let p = geom::add(
        geom::add(
            geom::scale(geom::cross(n2, n3), d1),
            geom::scale(geom::cross(n3, n1), d2),
        ),
        geom::scale(geom::cross(n1, n2), d3),
    );
    Some(geom::scale(p, 1.0 / det))
}

/// Enclose a solid's projection on a unit direction. On a plane or along
/// a cylinder or cone generator a linear functional reaches its extremes
/// on the trim (or at the apex). Use entire circles, spheres and tori so
/// neither sampling nor deciding whether an extremum is on a trim can
/// undercut the span. A recess or a hole can only make this test looser.
fn material_span(s: &Classifier<'_>, n: V3) -> Option<Span> {
    boundary_span(s.rays(), s.edge_ids().iter().copied(), n)
}

// Include the caster’s tolerance around the trims. On a cylinder the
// surface can reach farther than its rim circles. Enclose the cylinder
// over the entire axial span of the trims, as well as the trims themselves.
fn probe_support(p: &RayCaster<'_>, n: V3) -> Option<Span> {
    #[cfg(test)]
    if tests::NO_FLOOR_CULLING.get() {
        return None;
    }
    // Check before min/max, which silently discard a NaN operand.
    let include = |span: &mut Span, a: f64, b: f64| {
        if !(a.is_finite() && b.is_finite()) {
            return None;
        }
        span.0 = span.0.min(a);
        span.1 = span.1.max(b);
        Some(())
    };
    let finite_frame = |f: Frame| {
        [f.origin, f.x, f.y, f.z]
            .into_iter()
            .flatten()
            .all(f64::is_finite)
    };
    let edges = p.faces.iter().flat_map(|&f| p.part.face_edges(f));
    let mut support = boundary_span(p, edges, n)?;
    for &f in &p.faces {
        let face = &p.part.faces[f];
        for &(e, _) in face.loops.iter().flat_map(|lp| &lp.edges) {
            if let Curve::Circle { frame, radius } = p.part.edges[e].curve
                && !(finite_frame(frame) && radius.is_finite())
            {
                return None;
            }
        }
        let (frame, mut radius) = match face.surface {
            Surface::Plane { frame } if finite_frame(frame) => continue,
            Surface::Cylinder { frame, radius } if finite_frame(frame) && radius.is_finite() => {
                (frame, radius)
            }
            _ => return None,
        };
        let mut axial = (f64::INFINITY, f64::NEG_INFINITY);
        let mut end = |point, extent: f64| {
            let t = geom::dot(geom::sub(point, frame.origin), frame.z);
            include(&mut axial, t - extent, t + extent)
        };
        for e in p.part.face_edges(f) {
            let edge = &p.part.edges[e];
            end(edge.start, 0.)?;
            end(edge.end, 0.)?;
            if let Curve::Circle {
                frame: c,
                radius: r,
            } = edge.curve
            {
                radius = radius.max(r);
                end(
                    c.origin,
                    r * geom::dot(c.x, frame.z).hypot(geom::dot(c.y, frame.z)),
                )?;
            }
        }
        if axial.0 > axial.1 {
            return None;
        }
        let extent = radius * geom::dot(frame.x, n).hypot(geom::dot(frame.y, n));
        for t in [axial.0, axial.1] {
            let h = geom::dot(frame.origin, n) + t * geom::dot(frame.z, n);
            let pad =
                COORD_FLOOR + 32. * f64::EPSILON * (geom::norm(frame.origin) + t.abs() + radius);
            include(&mut support, h - extent - pad, h + extent + pad)?;
        }
    }
    let (lo, hi) = (support.0 - p.edge_tol, support.1 + p.edge_tol);
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

fn boundary_span(rays: &RayCaster<'_>, edges: impl Iterator<Item = usize>, n: V3) -> Option<Span> {
    let part = rays.part;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut include = |p: V3, r: f64, scale: f64| {
        let t = geom::dot(p, n);
        let pad = COORD_FLOOR + 32. * f64::EPSILON * (geom::norm(p) + scale);
        if !(t.is_finite() && pad.is_finite() && r >= 0.) {
            return None;
        }
        lo = lo.min(t - r - pad);
        hi = hi.max(t + r + pad);
        Some(())
    };
    let radial = |frame: Frame| geom::dot(n, frame.x).hypot(geom::dot(n, frame.y));
    for e in edges {
        let edge = &part.edges[e];
        match edge.curve {
            Curve::Line { .. } => {
                include(edge.start, 0., 0.)?;
                include(edge.end, 0., 0.)?;
            }
            Curve::Circle { frame, radius } => {
                include(frame.origin, radius * radial(frame), radius)?
            }
            _ => return None,
        }
    }
    for &f in &rays.faces {
        let surface = &part.faces[f].surface;
        match *surface {
            Surface::Plane { .. } | Surface::Cylinder { .. } => {}
            Surface::Cone { .. } => include(surface.cone_apex()?, 0., 0.)?,
            Surface::Sphere { frame, radius } => include(frame.origin, radius, radius)?,
            Surface::Torus {
                frame,
                major,
                minor,
            } => include(frame.origin, major * radial(frame) + minor, major + minor)?,
            _ => return None,
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// A shared point, even a single point of tangency, would project into
/// all three closed intervals on *every* axis. One strict gap suffices.
/// The centre line and face normals are only candidate directions, not
/// a complete set: failure to find a separator leaves the union required.
fn apart(a: &Classifier<'_>, b: &Classifier<'_>, region: &Bounds) -> bool {
    let delta = geom::sub(b.rays().bounds().centre(), a.rays().bounds().centre());
    let directions = [a, b].into_iter().flat_map(|s| {
        let r = s.rays();
        r.faces
            .iter()
            .filter_map(|&f| match r.part.faces[f].surface {
                Surface::Plane { frame } => Some(frame.z),
                Surface::Cylinder { frame, .. } => Some(geom::sub(
                    delta,
                    geom::scale(frame.z, geom::dot(delta, frame.z)),
                )),
                _ => None,
            })
    });
    let pad = 32. * f64::EPSILON * (geom::norm(region.min) + geom::norm(region.max));
    std::iter::once(delta)
        // Keep the fallback linear in the face count for a pair.
        .chain(directions.take(MAX_UNION_PLANES))
        .filter_map(geom::unit)
        .any(|n| {
            let (Some((al, ah)), Some((bl, bh))) = (material_span(a, n), material_span(b, n))
            else {
                return false;
            };
            let (l, h) = span(&[*region], n);
            al.max(bl).max(l - pad) > ah.min(bh).min(h + pad)
        })
}

/// Only retry a refused compound. Keep the ordinary union's breaks,
/// tolerances and line budget unchanged whenever it can answer.
fn separated_volume(s: &Classifier<'_>, probe: &Probe<'_>) -> Option<f64> {
    let members = s.members.as_deref()?;
    if members.is_empty() {
        return None;
    }
    match probe {
        Probe::Box(_) => {}
        Probe::Prism(p) if prism_is_flat_closed(p) => {}
        Probe::Solid(p) if FlatSolid::cached(p).is_some() => {}
        _ => return None,
    }
    let region = probe.bounds();
    let part = s.rays().part;
    for (i, m) in members.iter().enumerate() {
        let faces = &m.rays().faces;
        let id = part.faces[*faces.first()?].solid?;
        if *faces != part.solids.get(id)?.faces
            || !part.solid_is_valid(id)
            || faces
                .iter()
                .any(|&f| part.edge_deviation(f).iter().any(|&(_, d)| d > COORD_FLOOR))
            || members[..i].iter().any(|other| !apart(m, other, &region))
        {
            return None;
        }
    }

    let mut sum = 0.;
    for m in members {
        let r = m.rays();
        if FlatSolid::cached(r).is_some() {
            sum += common_volume_despite_unread_faces(m, probe)?;
        } else {
            // The single-solid line integral can miss a curved silhouette.
            // For a complete body inside a box use the flux integral instead.
            // It depends on face senses, unlike ray parity.
            let Probe::Box(b) = probe else { return None };
            let bounds = r.bounds();
            let id = part.faces[r.faces[0]].solid?;
            if !b.contains(bounds.min, -COORD_FLOOR)
                || !b.contains(bounds.max, -COORD_FLOOR)
                || !part.solid_is_geometrically_valid(id)
                || !crate::orientation::faces_outward(m)
            {
                return None;
            }
            sum += part.solid_mass_open_ok(id).filter(|&(v, _)| v > 0.)?.0;
        }
    }
    (sum.is_finite() && sum >= 0. && sum <= probe_volume(probe)?).then_some(sum)
}

fn overlap(a: &Bounds, b: &Bounds) -> Option<Bounds> {
    let min = [0, 1, 2].map(|i| a.min[i].max(b.min[i]));
    let max = [0, 1, 2].map(|i| a.max[i].min(b.max[i]));
    (0..3)
        .all(|i| min[i] < max[i])
        .then_some(Bounds { min, max })
}

/// For a probe whose faces are all planar: per face normal, the range of the probe's points
/// along it. The probe lies inside every one of these slabs.
fn planar_slabs(rays: &RayCaster<'_>) -> Option<Vec<Slab>> {
    let part = rays.part;
    let mut normals = Vec::new();
    for &f in &rays.faces {
        match part.faces[f].surface {
            Surface::Plane { frame } => normals.push(frame.z),
            _ => return None,
        }
    }
    let points: Vec<V3> = rays
        .faces
        .iter()
        .flat_map(|&f| part.face_edges(f))
        .flat_map(|e| part.edges[e].samples.iter().copied())
        .collect();
    if points.is_empty() {
        return None;
    }
    Some(
        normals
            .into_iter()
            .map(|n| {
                let (lo, hi) =
                    points
                        .iter()
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                            let d = geom::dot(n, *p);
                            (lo.min(d), hi.max(d))
                        });
                (n, lo, hi)
            })
            .collect(),
    )
}

/// The run of a probe whose slabs are those of a prism (two parallel ends, every other face
/// along the run) lying off every axis, and the normal of its narrowest side; of several such
/// runs (a box), the longest. An axis-aligned run keeps the axis slicing.
fn prism_run(slabs: &[Slab]) -> Option<(V3, V3)> {
    const TOL: f64 = 1e-9;
    let width = |s: &&Slab| s.2 - s.1;
    let run = slabs
        .iter()
        .filter(|&&(n, ..)| {
            let along = slabs.iter().map(|&(m, ..)| geom::dot(n, m).abs());
            along.clone().filter(|&c| c >= 1.0 - TOL).count() == 2
                && along.clone().filter(|&c| c <= TOL).count() + 2 == slabs.len()
        })
        .max_by(|a, b| width(a).total_cmp(&width(b)))
        .filter(|&&(n, ..)| n.iter().all(|c| c.abs() < 1.0 - TOL))?;
    let side = slabs
        .iter()
        .filter(|&&(m, ..)| geom::dot(run.0, m).abs() <= TOL)
        .min_by(|a, b| width(a).total_cmp(&width(b)))?;
    Some((run.0, side.0))
}

/// The range of a planar solid's edge samples along *dir*.
fn points_span(rays: &RayCaster<'_>, dir: V3) -> Option<(f64, f64)> {
    let part = rays.part;
    let (lo, hi) = rays
        .faces
        .iter()
        .flat_map(|&f| part.face_edges(f))
        .flat_map(|e| part.edges[e].samples.iter())
        .map(|p| geom::dot(*p, dir))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| {
            (lo.min(t), hi.max(t))
        });
    (lo <= hi).then_some((lo, hi))
}

/// The range of the boxes' corners along *dir*.
fn span(boxes: &[Bounds], dir: V3) -> (f64, f64) {
    boxes
        .iter()
        .flat_map(|b| {
            (0..8).map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 0 { b.min[k] } else { b.max[k] }))
        })
        .map(|p| geom::dot(p, dir))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| {
            (lo.min(t), hi.max(t))
        })
}

/// Whether the box, projected on some slab's normal, misses that slab by more than
/// `COORD_FLOOR`: such a face cannot reach the probe.
fn box_misses_slabs(b: &Bounds, slabs: &[Slab]) -> bool {
    slabs.iter().any(|&(n, lo, hi)| {
        let (mut bl, mut bh) = (0.0, 0.0);
        for (k, &nk) in n.iter().enumerate() {
            let (a, c) = (nk * b.min[k], nk * b.max[k]);
            bl += a.min(c);
            bh += a.max(c);
        }
        bh < lo - COORD_FLOOR || bl > hi + COORD_FLOOR
    })
}

/// The faces whose boxes reach the region: only they can bend the length inside it.
fn faces_meeting(rays: &RayCaster<'_>, region: &Bounds) -> Vec<usize> {
    let meets = |b: &Bounds| (0..3).all(|i| b.min[i] <= region.max[i] && region.min[i] <= b.max[i]);
    rays.faces
        .iter()
        .copied()
        .filter(|&f| meets(&rays.face_boxes[f]))
        .collect()
}

fn grazes(range: Span, breaks: &[f64], edges: &[f64]) -> bool {
    integration_breaks(range, breaks.to_vec())
        .windows(2)
        .any(|w| {
            let mid = 0.5 * (w[0] + w[1]);
            let step = 0.5 * (w[1] - w[0]) / 3f64.sqrt();
            edges
                .iter()
                .any(|x| ((x - mid).abs() - step).abs() <= 2. * COORD_FLOOR)
        })
}

fn line_edges<'a>(
    rays: &'a RayCaster<'a>,
    ids: impl Iterator<Item = usize>,
    slabs: &[Slab],
) -> Vec<Polyline<'a>> {
    ids.filter(|&e| !box_misses_slabs(&rays.edge_boxes[e], slabs))
        .map(|e| Polyline::in_part(rays.part, e))
        .collect()
}

/// Pair crossings within each solid (including its voids) before merging. Even
/// coincident hits on different solids can be an exit followed by an entry.
fn union_on(
    members: &[Classifier<'_>],
    origin: V3,
    dir: V3,
    reach: f64,
    state: CutRef<'_>,
) -> Option<Vec<Span>> {
    let mut spans = Vec::new();
    for member in members {
        let rays = member.rays();
        if ray_meets_box(origin, dir, reach, &rays.bounds(), rays.edge_tol) {
            spans.extend(intervals_on(rays, origin, dir, reach, state)?);
        }
    }
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    spans.dedup_by(|next, last| {
        if next.0 > last.1 {
            return false;
        }
        last.1 = last.1.max(next.1);
        true
    });
    Some(spans)
}

/// The retained endpoints give exactly the same intervals inside the
/// probe. Never shorten a planar cut: even distant senses affect altered.
fn probe_intervals_on(
    rays: &RayCaster<'_>,
    origin: V3,
    dir: V3,
    reach: f64,
    state: CutRef<'_>,
    ranged: Option<&impl Fn(V3) -> Option<Vec<super::rays::Hit>>>,
) -> Option<Vec<Span>> {
    if state.is_none()
        && let Some(hits) = ranged.and_then(|cast| cast(origin))
    {
        let (pairs, remainder) = hits.as_chunks::<2>();
        if !remainder.is_empty() {
            return None;
        }
        #[cfg(test)]
        tests::RANGED_LINES.set(tests::RANGED_LINES.get() + 1);
        return Some(pairs.iter().map(|[a, b]| (a.t, b.t)).collect());
    }
    intervals_on(rays, origin, dir, reach, state)
}

/// The material intervals along a ray that starts outside the solid, by the parity of its
/// crossings. Crossings closer than the kernel can tell apart are one (a ray through an edge
/// meets both faces there); a line still left odd (a graze) is nudged off it, first by
/// nanometres, then by up to the coordinate floor: a line that close to a vertex or edge
/// passes where the file itself does not place the boundary (vertices can lie off their curves:
/// 3e-8 on the tilted pocket parts, `tests/tilted_probe.rs`), and the faces there can each put
/// the crossing outside their trims, or each claim it. Between breaks the length varies
/// continuously, so a line that near stands for the one asked (breaks closer than the floor put
/// Gauss points that near a corner: a probe inset 1e-6 from a face's plane has its vertices
/// 1e-6 from the face's). `None` when a face the line meets cannot be intersected, or the parity
/// is still odd after the nudges.
fn intervals_on(
    rays: &RayCaster<'_>,
    origin: V3,
    dir: V3,
    reach: f64,
    state: CutRef<'_>,
) -> Option<Vec<(f64, f64)>> {
    if let Some(st) = state {
        let hits = rays.trimmed_hits(origin, dir, reach)?;
        let mut kept: Vec<(f64, bool)> = Vec::with_capacity(hits.len());
        for h in hits {
            let face = &rays.part.faces[h.face];
            let Surface::Plane { frame } = face.surface else {
                return None;
            };
            let nd = geom::dot(frame.z, dir) * if face.reversed { -1.0 } else { 1.0 };
            if nd.abs() < 1e-12 {
                st.altered.set(true);
                return None;
            }
            let enter = nd < 0.0;
            if let Some(&(lt, le)) = kept.last()
                && h.t - lt <= 1e-9
            {
                if le == enter {
                    continue;
                }
                st.altered.set(true);
            }
            kept.push((h.t, enter));
        }
        let ok = kept.len().is_multiple_of(2)
            && kept
                .iter()
                .enumerate()
                .all(|(i, &(_, e))| e == (i % 2 == 0));
        if !ok {
            st.altered.set(true);
            return None;
        }
        return Some(kept.chunks(2).map(|c| (c[0].0, c[1].0)).collect());
    }
    Some(traced_intervals(rays, None, origin, dir, reach)?.0)
}

/// For the inset of two traced solids, retry both on the same line (#823).
/// If a retry steps out of a resolved probe chord, try the other side
/// instead. Losing that chord cannot establish absence of material.
fn traced_intervals(
    probe: &RayCaster<'_>,
    solid: Option<&RayCaster<'_>>,
    origin: V3,
    dir: V3,
    reach: f64,
) -> Option<(Vec<Span>, Vec<Span>)> {
    // A fixed skew direction with its part along the line removed; the second candidate
    // serves a line running along the first.
    let square = |v: V3| geom::sub(v, geom::scale(dir, geom::dot(v, dir)));
    let side = [[1.0, 2.0, 3.0], [3.0, -1.0, 2.0]]
        .map(square)
        .into_iter()
        .max_by(|a, b| geom::norm(*a).total_cmp(&geom::norm(*b)))
        .and_then(geom::unit)?;
    let crossings = |rays: &RayCaster<'_>, o| {
        let hits = rays.trimmed_hits(o, dir, reach)?;
        let mut ts: Vec<f64> = Vec::with_capacity(hits.len());
        for h in hits {
            if ts.last().is_none_or(|&last| h.t - last > 1e-9) {
                ts.push(h.t);
            }
        }
        Some(ts)
    };
    let pairs = |ts: &[f64]| {
        let (pairs, rest) = ts.as_chunks::<2>();
        rest.is_empty()
            .then(|| pairs.iter().map(|&[a, b]| (a, b)).collect::<Vec<_>>())
    };
    const NUDGES: [f64; 7] = [0.0, 1e-9, 2e-9, 3e-9, 1e-7, 3e-7, COORD_FLOOR];
    let mut original: Option<Vec<Span>> = None;
    for nudge in NUDGES {
        let opposite = (solid.is_some() && nudge != 0.).then_some(-nudge);
        for offset in std::iter::once(nudge).chain(opposite) {
            // Keep the usual probe retry order until it has a chord.
            if offset < 0. && original.is_none() {
                continue;
            }
            let o = geom::add(origin, geom::scale(side, offset));
            let Some(probed) = pairs(&crossings(probe, o)?) else {
                continue;
            };
            let Some(rays) = solid else {
                return Some((probed, Vec::new()));
            };
            if let Some(first) = &original
                && (first.len() != probed.len()
                    || first
                        .iter()
                        .zip(&probed)
                        .any(|(&(a, b), &(c, d))| b <= c || d <= a))
            {
                continue;
            }
            if probed.is_empty() {
                return Some((probed, Vec::new()));
            }
            if let Some(material) = pairs(&crossings(rays, o)?) {
                return Some((probed, material));
            }
            original.get_or_insert(probed);
        }
    }
    None
}

/// Total shared length, treating endpoints within `tol` as coincident.
fn overlap_length(a: &[Span], b: &[Span], mut spans: Option<&mut Vec<Span>>, tol: f64) -> f64 {
    let mut total = 0.0;
    for &(a0, a1) in a {
        for &(b0, b1) in b {
            let shared = a1.min(b1) - a0.max(b0);
            if shared > tol {
                total += shared;
                if let Some(out) = &mut spans {
                    out.push((a0.max(b0), a1.min(b1)));
                }
            }
        }
    }
    total
}

/// The stretches of [0, reach] the intervals leave uncovered.
fn gaps(intervals: &[(f64, f64)], reach: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut from = 0.0;
    for &(a, b) in intervals {
        out.push((from, a));
        from = b;
    }
    out.push((from, reach));
    out
}

/// A polyline's ends and turning points along *axis*: where its crossings of a plane normal to
/// *axis* appear, vanish or swap (an edge's samples include a circle's extremes).
fn turning_points(points: &[V3], axis: V3) -> Vec<f64> {
    let c: Vec<f64> = points.iter().map(|p| geom::dot(*p, axis)).collect();
    let mut out = vec![c[0], c[c.len() - 1]];
    // Where the direction strictly reverses; a run level along the axis is no turn.
    let mut rising: Option<bool> = None;
    for w in c.windows(2) {
        if w[1] == w[0] {
            continue;
        }
        let up = w[1] > w[0];
        if rising.is_some_and(|r| r != up) {
            out.push(w[0]);
        }
        rising = Some(up);
    }
    out
}

/// Plane crossings found between samples and refined on the curve itself.
fn crossings(edge: &Polyline<'_>, axis: V3, x: f64) -> impl Iterator<Item = V3> {
    edge.points.windows(2).filter_map(move |w| {
        let (p, q) = (w[0], w[1]);
        let (dp, dq) = (geom::dot(p, axis) - x, geom::dot(q, axis) - x);
        if dp * dq > 0.0 || dp == dq {
            return None;
        }
        let linear = geom::add(p, geom::scale(geom::sub(q, p), dp / (dp - dq)));
        let at = match edge.curve {
            None | Some(Curve::Nurbs(_)) => linear,
            Some(curve) => on_curve(curve, p, q, axis, x).unwrap_or(linear),
        };
        Some(at)
    })
}

/// The point of *curve* between its points *p* and *q* where `axis · point = x`, by bisection.
fn on_curve(curve: &Curve, p: V3, q: V3, axis: V3, x: f64) -> Option<V3> {
    let (mut t0, mut t1) = (curve.parameter(p), curve.parameter(q));
    // A closed curve's parameter wraps; the samples are close, so take the short way round.
    if matches!(curve, Curve::Circle { .. } | Curve::Ellipse { .. }) && (t1 - t0).abs() > PI {
        t1 += if t1 < t0 { TAU } else { -TAU };
    }
    let f = |t: f64| geom::dot(curve.value(t), axis) - x;
    let mut f0 = f(t0);
    if f0 * f(t1) > 0.0 {
        return None;
    }
    for _ in 0..60 {
        let tm = 0.5 * (t0 + t1);
        let fm = f(tm);
        if fm * f0 <= 0.0 {
            t1 = tm;
        } else {
            (t0, f0) = (tm, fm);
        }
    }
    Some(curve.value(0.5 * (t0 + t1)))
}

/// How an interval between breaks is integrated: exactly by two-point Gauss (planar faces and a
/// straight outline), or adaptively with a separate check on the halves.
#[derive(Clone, Copy)]
enum Rule<'a> {
    Exact,
    Cut(&'a FlatCuts<'a>, SliceRef<'a>),
    Adaptive(f64, &'a Cell<bool>),
}

impl Rule<'_> {
    /// One original interval, retaining its tolerance share and arithmetic.
    fn interval(self, f: &dyn Fn(f64) -> Pair, lo: f64, hi: f64, count: usize) -> Pair {
        match self {
            Rule::Exact => gauss2(f, lo, hi),
            Rule::Cut(ctx, slice) => cut_gauss(f, ctx, slice, (lo, hi)),
            Rule::Adaptive(tol, failed) => {
                if failed.get() {
                    return [0.; 2];
                }
                // Share the absolute allowance by panel count. A narrow
                // panel at a tangent is the most sensitive to roundoff.
                let share = tol / count as f64;
                let coarse = gauss2(f, lo, hi);
                let fine = gauss4(f, lo, hi);
                // A whole tip can fit inside the absolute allowance. Only
                // take the shortcut on relative agreement, leaving the
                // absolute allowance for the endpoint-smoothed integral.
                if agrees(coarse, fine) {
                    let mid = 0.5 * (lo + hi);
                    let check = add(gauss2(f, lo, mid), gauss2(f, mid, hi));
                    if agrees(fine, check) {
                        return fine;
                    }
                }
                // x(t) has zero derivative at both ends. A square-root
                // chord at either tangent becomes smooth in t.
                let mid = 0.5 * (hi + lo);
                let half = 0.5 * (hi - lo);
                let smooth = |t: f64| {
                    scaled(
                        f(mid + half * t * (1.5 - 0.5 * t * t)),
                        1.5 * half * (1. - t * t),
                    )
                };
                let whole = gauss8(&smooth, -1., 1.);
                adapt(
                    &smooth,
                    -1.,
                    1.,
                    whole,
                    share + 5e-8 * whole[0],
                    MAX_DEPTH,
                    failed,
                )
            }
        }
    }

    /// The rule for an inner integral, its tolerance shared over an outer extent.
    fn per(self, extent: f64) -> Self {
        match self {
            Rule::Exact | Rule::Cut(..) => Rule::Exact,
            Rule::Adaptive(tol, failed) => Rule::Adaptive(tol / extent, failed),
        }
    }
}

/// Width in mm of a panel left out when cuts made it, being too thin for a sample to clear its
/// ends. Thin ranges between the shapes' own breaks are sampled as they are without cuts.
const TINY_PANEL: f64 = 2e-9;

/// The most width in mm one pass may leave out: of its height, and of any slice, together. What
/// is left out holds at most that width times half the probe's surface (which covers every
/// section and every side view of the probe at least twice): half the 1e-6 mm by which that
/// surface may be off. Beyond it the query is answered without cuts.
const MAX_THIN: f64 = 1e-6;

const GAUSS3: [(f64, f64); 3] = [
    (-0.774_596_669_241_483_4, 5.0 / 9.0),
    (0.0, 8.0 / 9.0),
    (0.774_596_669_241_483_4, 5.0 / 9.0),
];

const GAUSS4: [(f64, f64); 4] = [
    (-0.861_136_311_594_052_6, 0.347_854_845_137_453_9),
    (-0.339_981_043_584_856_3, 0.652_145_154_862_546_1),
    (0.339_981_043_584_856_3, 0.652_145_154_862_546_1),
    (0.861_136_311_594_052_6, 0.347_854_845_137_453_9),
];

/// ∫ f over [lo, hi], by *rule* on each interval between the *breaks* that fall inside it.
fn integrate(f: &dyn Fn(f64) -> Pair, range: (f64, f64), breaks: Vec<f64>, rule: Rule<'_>) -> Pair {
    integrate_until(f, range, breaks, rule, &|_| false).0
}

/// [`integrate`], stopped after the first interval whose running total satisfies *stop*, with
/// whether it stopped short of *hi*. Every length is at least zero and every weight positive,
/// so the running total only grows, rounding included: the whole integral satisfies any test
/// that only a larger total can pass, and a stopped total is the whole one's exact prefix.
fn integrate_until(
    f: &dyn Fn(f64) -> Pair,
    (lo, hi): (f64, f64),
    breaks: Vec<f64>,
    rule: Rule<'_>,
    stop: &dyn Fn(Pair) -> bool,
) -> (Pair, bool) {
    if hi <= lo {
        return ([0.0, 0.0], false);
    }
    let panel_count = breaks.len() + 1;
    let breaks = integration_breaks((lo, hi), breaks);
    let mut total = [0.0, 0.0];
    for (at, w) in breaks.windows(2).enumerate() {
        let part = rule.interval(f, w[0], w[1], panel_count);
        total = add(total, part);
        if at + 2 < breaks.len() && stop(total) {
            return (total, true);
        }
    }
    (total, false)
}

/// The same geometric intervals used by the complete and prefix integrators.
fn integration_breaks((lo, hi): (f64, f64), breaks: Vec<f64>) -> Vec<f64> {
    sorted_breaks((lo, hi), breaks, 1e-9 * (hi - lo))
}

fn sorted_breaks((lo, hi): Span, breaks: Vec<f64>, tolerance: f64) -> Vec<f64> {
    let mut breaks: Vec<f64> = breaks.into_iter().filter(|&x| lo < x && x < hi).collect();
    breaks.extend([lo, hi]);
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|x, y| *x - *y <= tolerance);
    breaks
}

/// A completed original slab can prove rejection because all material lengths
/// and quadrature weights are nonnegative. Width only orders work; it is not a
/// geometric proof. No new samples, tolerance or parallel reduction is introduced.
///
/// Cache the visited values by their original index. If no witness rejects, add
/// them in the original order, preserving the complete sum's floating-point bits.
/// Every required unanswered slab still refuses the pass. Only a sufficient
/// rejection can skip a later refusal; partial values never establish acceptance.
fn integrate_witness_slabs(
    slab: &impl Fn(f64, f64) -> Option<Pair>,
    range: (f64, f64),
    breaks: Vec<f64>,
    stop: &dyn Fn(Pair) -> bool,
) -> Option<(Pair, bool)> {
    if range.1 <= range.0 {
        return Some(([0.0, 0.0], false));
    }
    let breaks = integration_breaks(range, breaks);
    let count = breaks.len() - 1;
    let work = |index: usize| slab(breaks[index], breaks[index + 1]);
    // One original slab already completes the pass. Keep that fact so an
    // accepting fraction check does not repeat a completed inset integral.
    if count == 1 {
        return work(0).map(|value| (value, false));
    }
    // The widest slabs first, the first of equal widths first. A narrow slab is
    // typically squeezed between a curved face's turning point and its neighbour,
    // where the adaptive rule refines most; a seed's place in the range says nothing
    // about its cost, and made a box and its mirror image differ 20-fold (#529).
    let mut seeds: Vec<usize> = (0..count).collect();
    seeds.sort_by(|&a, &b| {
        (breaks[b + 1] - breaks[b])
            .total_cmp(&(breaks[a + 1] - breaks[a]))
            .then_with(|| a.cmp(&b))
    });
    seeds.truncate(8);
    let mut cache = vec![None; count];
    for index in seeds {
        let value = work(index)?;
        if stop(value) {
            return Some((value, true));
        }
        cache[index] = Some(value);
    }
    let mut total = [0.0, 0.0];
    for (index, cached) in cache.into_iter().enumerate() {
        let value = match cached {
            Some(value) => value,
            None => {
                let value = work(index)?;
                if stop(value) {
                    return Some((value, true));
                }
                value
            }
        };
        total = add(total, value);
        if index + 1 < count && stop(total) {
            return Some((total, true));
        }
    }
    Some((total, false))
}

/// Material and air, integrated together from the same lines.
type Pair = [f64; 2];

#[cfg(test)]
#[path = "volume_witness_tests.rs"]
mod witness_tests;

fn add(a: Pair, b: Pair) -> Pair {
    [a[0] + b[0], a[1] + b[1]]
}

fn scaled(a: Pair, k: f64) -> Pair {
    [a[0] * k, a[1] * k]
}

fn gauss2(f: &dyn Fn(f64) -> Pair, x0: f64, x1: f64) -> Pair {
    let (h, c) = (0.5 * (x1 - x0), 0.5 * (x0 + x1));
    let t = h / 3f64.sqrt();
    scaled(add(f(c - t), f(c + t)), h)
}

fn gauss4(f: &dyn Fn(f64) -> Pair, x0: f64, x1: f64) -> Pair {
    let (h, c) = (0.5 * (x1 - x0), 0.5 * (x0 + x1));
    let sum = GAUSS4
        .iter()
        .fold([0.0, 0.0], |acc, &(t, w)| add(acc, scaled(f(c + h * t), w)));
    scaled(sum, h)
}

// Only material is read from the uninset pass. Scale its error to
// material, not to the volume of a possibly enormous empty probe.
fn agrees(a: Pair, b: Pair) -> bool {
    (a[0] - b[0]).abs() <= 2e-8 * b[0].abs()
}

fn gauss8(f: &dyn Fn(f64) -> Pair, l: f64, r: f64) -> Pair {
    let (h, c) = (0.5 * (r - l), 0.5 * (l + r));
    let mut sum = [0.; 2];
    for (t, w) in [
        (0.1834346424956498, 0.362683783378362),
        (0.525532409916329, 0.3137066458778873),
        (0.7966664774136267, 0.2223810344533745),
        (0.9602898564975363, 0.1012285362903763),
    ] {
        sum = add(sum, scaled(add(f(c - h * t), f(c + h * t)), w));
    }
    scaled(sum, h)
}

fn adapt(
    f: &dyn Fn(f64) -> Pair,
    x0: f64,
    x1: f64,
    whole: Pair,
    tol: f64,
    depth: usize,
    failed: &Cell<bool>,
) -> Pair {
    if failed.get() {
        return [0.; 2];
    }
    // Keep half the allowance for panels with very uneven errors. A
    // tangent at one end can need nearly the entire budget. Charge the
    // absolute discrepancies, so errors on opposite sides cannot cancel.
    let mut reserve = tol * 0.5;
    let result = refine(f, (x0, x1), whole, reserve, depth, &mut reserve);
    if let Some(value) = result {
        return value;
    }
    failed.set(true);
    [0.; 2]
}

fn refine(
    f: &dyn Fn(f64) -> Pair,
    (x0, x1): Span,
    whole: Pair,
    share: f64,
    depth: usize,
    reserve: &mut f64,
) -> Option<Pair> {
    let xm = 0.5 * (x0 + x1);
    let (l, r) = (gauss8(f, x0, xm), gauss8(f, xm, x1));
    let both = add(l, r);
    let error = (whole[0] - both[0]).abs();
    let allowed = share + 2e-8 * both[0].abs();
    if error <= allowed {
        return Some(both);
    }
    if depth == 0 {
        *reserve -= error - allowed;
        return (*reserve >= 0.).then_some(both);
    }
    Some(add(
        refine(f, (x0, xm), l, share / 2., depth - 1, reserve)?,
        refine(f, (xm, x1), r, share / 2., depth - 1, reserve)?,
    ))
}

type FlatEdge = (V3, V3, f64);

enum FlatNode {
    Leaf(Bounds, usize, usize),
    Split(Bounds, Box<[Self; 2]>),
}

impl FlatNode {
    fn build(es: &mut [FlatEdge], base: usize) -> Self {
        let mut b = Bounds::empty();
        for &(p0, p1, t) in es.iter() {
            b.add([0, 1, 2].map(|k| p0[k].min(p1[k]) - t));
            b.add([0, 1, 2].map(|k| p0[k].max(p1[k]) + t));
        }
        if es.len() <= 8 {
            return Self::Leaf(b, base, base + es.len());
        }
        let mid = |e: &FlatEdge, k: usize| 0.5 * (e.0[k] + e.1[k]);
        let sp = |k| {
            let (l, h) = es
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), e| {
                    let m = mid(e, k);
                    (l.min(m), h.max(m))
                });
            h - l
        };
        let a = (0..3).max_by(|&i, &j| sp(i).total_cmp(&sp(j))).unwrap_or(0);
        let half = es.len() / 2;
        es.select_nth_unstable_by(half, |x, y| mid(x, a).total_cmp(&mid(y, a)));
        let (l, r) = es.split_at_mut(half);
        Self::Split(
            b,
            Box::new([Self::build(l, base), Self::build(r, base + half)]),
        )
    }

    fn visit(&self, q: &Bounds, es: &[FlatEdge], f: &mut impl FnMut(FlatEdge)) {
        let meets = |b: &Bounds| (0..3).all(|k| b.min[k] <= q.max[k] && q.min[k] <= b.max[k]);
        match self {
            Self::Leaf(b, lo, hi) if meets(b) => es[*lo..*hi].iter().copied().for_each(f),
            Self::Split(b, ch) if meets(b) => ch.iter().for_each(|c| c.visit(q, es, f)),
            _ => {}
        }
    }
}

/// Whole-solid straight edges for range cutting on one closed, flat-faced solid. Boundary
/// edges with one topological use still qualify when paired in 3D within `COORD_FLOOR`.
pub(super) struct FlatSolid {
    edges: Vec<FlatEdge>,
    root: Option<FlatNode>,
}

impl FlatSolid {
    fn cached<'a>(rays: &'a RayCaster<'a>) -> Option<&'a Self> {
        rays.flat
            .get_or_init(|| Self::from_rays(rays).map(Box::new))
            .as_deref()
    }

    fn from_rays(rays: &RayCaster<'_>) -> Option<Self> {
        let part = rays.part;
        let solid_id = part.faces[*rays.faces.first()?].solid?;
        if rays.faces.len() != part.solids.get(solid_id).map_or(0, |s| s.faces.len()) {
            return None;
        }
        // Asked once per caster: the faces' kinds first, which settle it for a curved solid.
        let flat = |&f: &usize| matches!(part.faces[f].surface, Surface::Plane { .. });
        if !rays.faces.iter().all(flat) {
            return None;
        }
        let mut ids: Vec<_> = rays
            .faces
            .iter()
            .flat_map(|&f| part.face_edges(f))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if !ids
            .iter()
            .all(|&e| matches!(part.edges[e].curve, Curve::Line { .. }))
        {
            return None;
        }
        let (mut uses, mut cracks) = (vec![0u32; part.edges.len()], vec![0.0f64; ids.len()]);
        for &f in &rays.faces {
            let face = &part.faces[f];
            if face.solid != Some(solid_id)
                || face.loops.is_empty()
                || face.loops.iter().any(|lp| lp.edges.is_empty())
            {
                return None;
            }
            for &(e, _) in face.loops.iter().flat_map(|lp| &lp.edges) {
                uses[e] += 1;
            }
            for &(e, dev) in part.edge_deviation(f) {
                if let Ok(i) = ids.binary_search(&e) {
                    cracks[i] = cracks[i].max(dev);
                }
            }
        }
        let es = &part.edges;
        let mut odd: Vec<_> = ids
            .iter()
            .filter(|&&e| uses[e] % 2 == 1)
            .map(|&e| (es[e].start, es[e].end))
            .collect();
        let near = |p, q| geom::dist(p, q) <= COORD_FLOOR;
        while let Some((a0, a1)) = odd.pop() {
            let same = |&(b0, b1): &(V3, V3)| {
                (near(a0, b0) && near(a1, b1)) || (near(a0, b1) && near(a1, b0))
            };
            odd.swap_remove(odd.iter().position(same)?);
        }
        let to_e = |(&e, c): (&usize, f64)| (es[e].start, es[e].end, 2.0 * COORD_FLOOR + c);
        let mut edges: Vec<_> = ids.iter().zip(cracks).map(to_e).collect();
        let root = (!edges.is_empty()).then(|| FlatNode::build(&mut edges, 0));
        Some(Self { edges, root })
    }
}

fn prism_is_flat_closed(p: &Prism) -> bool {
    let (u, v) = p.across();
    let ok_e = |e: &PrismEdge| e.straight && e.points.len() == 2;
    !p.loops.is_empty()
        && p.loops.iter().all(|lp| {
            !lp.is_empty()
                && lp.iter().all(ok_e)
                && (0..lp.len()).all(|i| {
                    let (a, b) = (lp[i].points[1], lp[(i + 1) % lp.len()].points[0]);
                    (a[u] - b[u]).hypot(a[v] - b[v]) <= COORD_FLOOR
                })
        })
}

type Span = (f64, f64);
type LiveEdge = (f64, f64, f64, f64, f64, f64, f64);
type SliceRef<'a> = Option<(f64, &'a [LiveEdge])>;

type FlatBody<'a> = (&'a FlatSolid, &'a Bounds);

struct FlatCuts<'a>(
    Vec<(f64, f64, f64, f64, f64)>,
    Vec<Span>,
    f64,
    f64,
    &'a CutState,
);

impl<'a> FlatCuts<'a> {
    fn new(
        st: &'a CutState,
        (b0, b1): (FlatBody<'_>, Option<FlatBody<'_>>),
        fr: &Frame,
        (hs, xs): (Span, Span),
        raw: bool,
    ) -> Self {
        #[cfg(test)]
        tests::FLAT_CUT_PASSES.with(|c| c.set(c.get() + 1));
        st.unres.set(false);
        st.doubt.set(false);
        st.altered.set(false);
        st.thin.iter().for_each(|c| c.set(0.0));
        st.raw.set(raw);
        if raw {
            st.safe.set(0.0);
        }
        let sb = b0.1;
        let scale = 1.0
            + sb.min
                .into_iter()
                .chain(sb.max)
                .fold(0.0f64, |m, v| m.max(v.abs()));
        let (eps, mut edges, mut h_cuts) = (128.0 * f64::EPSILON * scale, Vec::new(), Vec::new());
        for (fs, bb) in [Some(b0), b1].into_iter().flatten() {
            let (Some(root), ys) = (&fs.root, span(&[*bb], fr.y)) else {
                continue;
            };
            let mut q = Bounds::empty();
            for i in 0..8 {
                let (sx, sy, sz) = (
                    if i & 1 == 0 { xs.0 } else { xs.1 },
                    if i & 2 == 0 { ys.0 } else { ys.1 },
                    if i & 4 == 0 { hs.0 } else { hs.1 },
                );
                let p = geom::add(
                    geom::add(geom::scale(fr.x, sx), geom::scale(fr.y, sy)),
                    geom::scale(fr.z, sz),
                );
                q.add(p);
            }
            q.min = q.min.map(|v| v - eps);
            q.max = q.max.map(|v| v + eps);
            root.visit(&q, &fs.edges, &mut |(p0, p1, tol)| {
                #[cfg(test)]
                tests::FLAT_EDGES_SCANNED.with(|c| c.set(c.get() + 1));
                let (s0, h0) = (geom::dot(p0, fr.x), geom::dot(p0, fr.z));
                let (s1, h1) = (geom::dot(p1, fr.x), geom::dot(p1, fr.z));
                let in_r = |a: f64, b: f64, (l, r)| a.min(b) - tol <= r && a.max(b) + tol >= l;
                if in_r(s0, s1, xs) && in_r(h0, h1, hs) {
                    edges.push((s0, h0, s1, h1, tol));
                    h_cuts.extend([(h0, tol), (h1, tol)]);
                    for bs in [xs.0, xs.1] {
                        if (s0 < bs && bs < s1) || (s1 < bs && bs < s0) {
                            h_cuts.push((h0 + (h1 - h0) * ((bs - s0) / (s1 - s0)), tol));
                        }
                    }
                }
            });
        }
        h_cuts.retain(|&(hc, _)| hc.is_finite());
        h_cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let h_tol = h_cuts.iter().map(|&(_, t)| t).fold(0.0, f64::max);
        Self(edges, h_cuts, h_tol, eps, st)
    }

    fn live_at(&self, h: f64) -> Vec<LiveEdge> {
        let mut live: Vec<_> = self
            .0
            .iter()
            .filter(|&&(_, h0, _, h1, t)| h0.min(h1) - t <= h && h <= h0.max(h1) + t)
            .map(|&(s0, h0, s1, h1, t)| (s0.min(s1) - t, s0.max(s1) + t, s0, h0, s1, h1, t))
            .collect();
        live.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut m = f64::NEG_INFINITY;
        for e in &mut live {
            m = m.max(e.1);
            e.1 = m;
        }
        live
    }

    /// Adds the cuts that clear the sample at *x* of the edges it lies on or beside. False when it
    /// stays on one of them: the edge is an end of the range already, as near as the coordinates
    /// tell, and so is the sample. It can't be trusted then.
    fn cuts(&self, sl: SliceRef<'_>, x: f64, (lo, hi): Span, out: &mut Vec<f64>) -> bool {
        let mut clear = true;
        let mut push = |at: &[f64], gap: f64| {
            let n = out.len();
            let inside = |c: &&f64| c.is_finite() && lo + self.3 < **c && **c < hi - self.3;
            out.extend(at.iter().filter(inside));
            clear &= out.len() > n || gap > self.3;
        };
        let Some((h, live)) = sl else {
            let i = self.1.partition_point(|&(hc, _)| hc < x - self.2);
            for &(hc, tol) in &self.1[i..] {
                if hc > x + self.2 {
                    break;
                }
                if (x - hc).abs() <= tol {
                    push(&[hc], (x - hc).abs());
                }
            }
            return clear;
        };
        for &(_, pm, s0, h0, s1, h1, tol) in live[..live.partition_point(|e| e.0 <= x)].iter().rev()
        {
            if pm < x {
                break;
            }
            if s0.max(s1) + tol >= x {
                let ((ds, dh), e2) = ((s1 - s0, h1 - h0), (s1 - s0).powi(2) + (h1 - h0).powi(2));
                let u = ((x - s0) * ds + (h - h0) * dh) / e2;
                let t = if e2 > 1e-300 { u.clamp(0.0, 1.0) } else { 0.0 };
                let d = (x - (s0 + t * ds)).hypot(h - (h0 + t * dh));
                if dh.abs() > self.3 && (h0.min(h1)..=h0.max(h1)).contains(&h) {
                    let sc = s0 + ds * ((h - h0) / dh);
                    if d <= tol || (x - sc).abs() <= tol {
                        push(&[sc], d.min((x - sc).abs()));
                    }
                } else if d <= tol {
                    push(&[s0, s1], d);
                }
            }
        }
        clear
    }
}

fn cut_gauss(f: &dyn Fn(f64) -> Pair, c: &FlatCuts<'_>, sl: SliceRef<'_>, (l, r): Span) -> Pair {
    let st = c.4;
    if st.unres.get() || st.doubt.get() {
        return [0.0, 0.0];
    }
    let (mut cuts, mut stack, mut local, mut total) = (Vec::new(), vec![(l, r)], 0, [0.0, 0.0]);
    'panel: while let Some((x0, x1)) = stack.pop() {
        if st.unres.get() {
            return [0.0, 0.0];
        }
        if local > 0 && x1 - x0 <= TINY_PANEL {
            st.altered.set(true);
            let [high, slice, most] = &st.thin;
            let of = if sl.is_some() { slice } else { high };
            of.set(of.get() + (x1 - x0));
            most.set(most.get().max(slice.get()));
            if high.get() + most.get() > MAX_THIN {
                st.fallback.set(true);
                st.unres.set(true);
                return [0.0, 0.0];
            }
            continue;
        }
        let (h, mid) = (0.5 * (x1 - x0), 0.5 * (x0 + x1));
        let t = h / 3f64.sqrt();
        let mark = st.safe.get();
        let g2 = [(mid - t, 1.0), (mid + t, 1.0)];
        let g3 = GAUSS3.map(|(u, w)| (mid + h * u, w));
        let g4 = GAUSS4.map(|(u, w)| (mid + h * u, w));
        for pts in [&g2[..], &g3[..], &g4[..]] {
            cuts.clear();
            let mut clear = true;
            for &(x, _) in pts {
                clear &= c.cuts(sl, x, (x0, x1), &mut cuts);
            }
            if !cuts.is_empty() {
                st.altered.set(true);
                if sl.is_none() {
                    st.safe.set(mark);
                }
                cuts.sort_by(f64::total_cmp);
                cuts.dedup_by(|a, b| (*a - *b).abs() <= c.3);
                let (n, all) = (cuts.len(), st.total.get() + cuts.len());
                local += n;
                st.total.set(all);
                if local > MAX_INTERVAL_CUTS || all > MAX_QUERY_CUTS {
                    st.fallback.set(true);
                    st.unres.set(true);
                    return [0.0, 0.0];
                }
                let mut prev = x1;
                for &cut in cuts.iter().rev() {
                    stack.push((cut, std::mem::replace(&mut prev, cut)));
                }
                stack.push((x0, prev));
                continue 'panel;
            }
            st.doubt.set(!clear);
            if !clear {
                st.altered.set(true);
                continue;
            }
            if sl.is_none() {
                st.safe.set(mark);
            }
            let acc = pts.iter().fold([0.0, 0.0], |a, &(x, w)| {
                if sl.is_none() {
                    st.hw.set(h * w);
                    st.thin[1].set(0.0);
                }
                add(a, scaled(f(x), w))
            });
            if st.unres.get() {
                return [0.0, 0.0];
            }
            if !st.doubt.get() {
                let sum = scaled(acc, h);
                if sl.is_some() && st.raw.get() {
                    st.safe.set(mark + st.hw.get() * sum[0]);
                }
                total = add(total, sum);
                continue 'panel;
            }
            st.altered.set(true);
        }
        if !st.unres.get() && sl.is_none() {
            st.safe.set(mark);
            st.fallback.set(true);
            st.unres.set(true);
        }
        return [0.0, 0.0];
    }
    total
}

#[cfg(test)]
pub(crate) mod tests {
    fn test_ball(origin: V3, radius: f64) -> crate::Part {
        use crate::brep::{Face, Loop, Solid};
        let frame = Frame::new(origin, [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let mut pole = Loop::new(Vec::new());
        pole.vertex = Some(geom::add(origin, [0., 0., -radius]));
        let mut face = Face::new(Surface::Sphere { frame, radius }, vec![pole]);
        face.solid = Some(0);
        crate::Part::new(vec![face], vec![], vec![Solid::new(vec![0])])
    }

    fn quarter_torus(r: f64) -> crate::Part {
        use crate::brep::{Face, Loop, Solid};
        let (x, y, z) = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let frame = Frame::new([0.; 3], x, y, z);
        let a = Frame::new([3. * r, 0., 0.], x, z, [0., -1., 0.]);
        let b = Frame::new([0., 3. * r, 0.], y, z, x);
        let vertices = [[4. * r, 0., 0.], [0., 4. * r, 0.]];
        let arc = |frame, radius, i: usize, j: usize| {
            let curve = Curve::Circle { frame, radius };
            let (u, v) = (vertices[i], vertices[j]);
            let samples = crate::sampling::sample_edge(&curve, u, v, true, i == j);
            Edge::new(curve, u, v, (i, j), true, samples)
        };
        let edges = vec![arc(a, r, 0, 0), arc(frame, 4. * r, 0, 1), arc(b, r, 1, 1)];
        let mut faces = vec![
            Face::new(
                Surface::Torus {
                    frame,
                    major: 3. * r,
                    minor: r,
                },
                vec![Loop::new(vec![
                    (0, false),
                    (1, true),
                    (2, true),
                    (1, false),
                ])],
            ),
            Face::new(
                Surface::Plane { frame: a },
                vec![Loop::new(vec![(0, true)])],
            ),
            Face::new(
                Surface::Plane { frame: b },
                vec![Loop::new(vec![(2, false)])],
            ),
        ];
        faces[2].reversed = true;
        for f in &mut faces {
            f.solid = Some(0);
        }
        crate::Part::new(faces, edges, vec![Solid::new(vec![0, 1, 2])])
    }

    #[test]
    fn a_dome_can_continue_below_the_ball() {
        // Box [-1,1]² × [-3,2] with its top clipped by the upper
        // hemisphere of radius 2. The lower four corners lie outside it.
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/domed_box.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let body = Classifier::for_solid(&part, 0);
        let p = Probe::Box(Bounds {
            min: [-5., -5., -2.9],
            max: [5., 5., 1.95],
        });
        // Integrate 2.9 + min(1.95, sqrt(4 - x² - y²)) over the square.
        let v = common_volume(&body, &p).unwrap();
        assert!((v / 18.8721497126 - 1.).abs() < 1e-6, "{v}");
    }

    pub(super) fn fixture(name: &str) -> crate::Part {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        crate::step::read_step_file(&path).unwrap()
    }

    #[test]
    fn a_spline_dome_is_empty_or_full_only_by_proof() {
        // A 40 x 20 block under z = 10 + 1e-4 x (40 - x) y (20 - y), so 14 at the crest.
        let part = fixture("spline_dome_block.step");
        let body = Classifier::for_solid(&part, 0);
        let boxed = |min, max| Probe::Box(Bounds { min, max });
        for t in [1e-5, 1e-3] {
            let above = boxed([10., 5., 14. + t], [30., 15., 16.]);
            assert_eq!(common_volume(&body, &above), Some(0.), "{t}");
            assert!(fills_at_most(&body, &above, 0.));
            // One corner lies t under the dome, at (10, 5).
            let below = boxed([10., 5., 12.], [14., 7., 12.25 - t]);
            assert_eq!(common_volume(&body, &below), probe_volume(&below), "{t}");
        }
        // Wide boxes whose lines can all pass beside the crest: 49.3115 mm³ of it once read 0.
        let (min, max) = (
            [-1.8176699822743103, -2.4036309661833, 13.214414280493294],
            [34.501386774632195, 16.717461263743644, 25.19586890669489],
        );
        let wide = boxed(min, max);
        let whole = probe_volume(&wide).unwrap();
        assert!(common_volume(&body, &wide).is_none_or(|v| (v - 49.3115).abs() < 1e-4 * whole));
        assert!(!fills_at_most(&body, &wide, 0.));
    }

    /// The straight edges written as splines through *inner* (fractions of the chord, and the
    /// same offset off it for all): degree 1, or 3 for two inner points of uneven weight.
    fn with_splines(name: &str, inner: &[f64], off: f64) -> crate::Part {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name);
        let mut part = crate::step::read_step_file(&path).unwrap();
        for e in &mut part.edges {
            if !matches!(e.curve, Curve::Line { .. }) {
                continue;
            }
            let (a, b) = (e.start, e.end);
            let mut points = vec![a];
            points.extend(inner.iter().map(|t| {
                let p = geom::add(a, geom::scale(geom::sub(b, a), *t));
                geom::add(p, [0.4 * off, 0.8 * off, -0.4 * off])
            }));
            points.push(b);
            let n = points.len();
            let (degree, knots) = if n == 4 {
                (3, vec![0., 0., 0., 0., 1., 1., 1., 1.])
            } else {
                let mid = (1..n - 1).map(|i| i as f64);
                let end = (n - 1) as f64;
                let knots = [0., 0.].into_iter().chain(mid).chain([end, end]);
                (1, knots.collect())
            };
            let weights = (0..n).map(|i| 1. + i as f64).collect();
            let curve = crate::nurbs::NurbsCurve::new(degree, points, weights, knots).unwrap();
            e.curve = Curve::Nurbs(curve);
            e.samples = crate::sampling::sample_edge(&e.curve, a, b, true, false);
        }
        part
    }
    const GUSSET: &str = "golden_gusset_rib_patterns.step";
    const GUSSET_BOX: Bounds = Bounds {
        min: [-36.78592, -14.3274, 3.84384],
        max: [-19.355976, 12.792175, 17.3027232],
    };

    #[test]
    fn a_spline_on_its_own_chord_is_a_line() {
        // Random points give 2740.8 +- 1.8; without the edges' breaks it read 2698.3 (#944).
        let probe = Probe::Box(GUSSET_BOX);
        for inner in [&[][..], &[0.5], &[0.2, 0.7], &[0.25, 0.25, 0.8]] {
            let part = with_splines(GUSSET, inner, 0.);
            let v = common_volume(&Classifier::for_solid(&part, 0), &probe).unwrap();
            assert!((v - 2738.0003228).abs() < 1e-6, "{inner:?}: {v}");
            // Round solids side by side: nothing shared, and no answer before (#861).
            let part = with_splines("stack.step", inner, 0.);
            let rays = RayCaster::for_solid(&part, 1);
            let body = Classifier::for_solid(&part, 0);
            assert_eq!(
                common_volume(&body, &Probe::Solid(rays)),
                Some(0.),
                "{inner:?}"
            );
        }
    }

    #[test]
    fn a_nearly_straight_spline_between_flat_faces_is_their_common_line() {
        let probe = Probe::Box(GUSSET_BOX);
        let answer = |off| {
            let part = with_splines(GUSSET, &[0.5], off);
            common_volume(&Classifier::for_solid(&part, 0), &probe)
        };
        // The offset is 0.98 of `off` long.
        let v = answer(0.9e-6).unwrap();
        assert!((v - 2738.0003228).abs() < 1e-3, "{v}");
        for off in [2e-6, 1e-4, 1.] {
            assert_eq!(answer(off), None, "{off}");
        }
        // Vertices off the spline: the faces' trims and the line between them differ.
        let mut part = with_splines(GUSSET, &[], 0.);
        for e in &mut part.edges {
            (e.start[0], e.end[0]) = (e.start[0] + 0.5, e.end[0] + 0.5);
        }
        assert_eq!(
            common_volume(&Classifier::for_solid(&part, 0), &probe),
            None
        );
        // One line in two pieces, whole or with a gap; and unclamped, so that it ends halfway
        // between its first two control points and its last two.
        let joined = [0., 0., 0.5, 0.5, 1., 1.];
        for (degree, points, knots, whole) in [
            (1, [0., 0.4, 0.4, 1.], &joined[..], true),
            (1, [0., 0.4, 0.6, 1.], &joined, false),
            (2, [0., 0.4, 0.6, 1.], &[0., 1., 2., 3., 4., 5., 6.], false),
            (
                2,
                [-0.1, 0.1, 0.9, 1.1],
                &[0., 1., 2., 3., 4., 5., 6.],
                true,
            ),
        ] {
            let mut part = with_splines(GUSSET, &[], 0.);
            for e in &mut part.edges {
                let (a, b) = (e.start, e.end);
                let points = points.map(|t| geom::add(a, geom::scale(geom::sub(b, a), t)));
                let (points, knots) = (points.to_vec(), knots.to_vec());
                let curve =
                    crate::nurbs::NurbsCurve::new(degree, points, vec![1.; 4], knots).unwrap();
                e.curve = Curve::Nurbs(curve);
            }
            let v = common_volume(&Classifier::for_solid(&part, 0), &probe);
            assert_eq!(v.is_some(), whole, "{degree} {knots:?}: {v:?}");
            assert!(v.is_none_or(|v| (v - 2738.0003228).abs() < 1e-6), "{v:?}");
        }
        // Beyond its end and back.
        let part = with_splines(GUSSET, &[0.4, 1.3], 0.);
        assert_eq!(
            common_volume(&Classifier::for_solid(&part, 0), &probe),
            None
        );
    }

    #[test]
    fn nearly_parallel_faces_have_no_certain_common_line() {
        // 100 mm from the origin, the round-off of the line passes the floor at 3.6e-7 rad.
        for (angle, certain) in [(1e-5, true), (5e-7, true), (2e-7, false), (0.9e-9, false)] {
            let mut part = with_splines(GUSSET, &[], 0.);
            let e = (0..part.edges.len())
                .find(|&e| matches!(part.edge_faces()[e][..], [_, _]))
                .unwrap();
            let &[f, g] = part.edge_faces()[e].as_slice() else {
                unreachable!()
            };
            let (a, x) = ([100., 0., 0.], [1., 0., 0.]);
            for (face, t) in [(f, 0.), (g, angle)] {
                let (s, c) = f64::sin_cos(t);
                part.faces[face].surface = Surface::Plane {
                    frame: Frame::new(a, x, [0., c, s], [0., -s, c]),
                };
            }
            let b = [90., 0., 0.];
            (part.edges[e].start, part.edges[e].end) = (a, b);
            part.edges[e].curve = Curve::Nurbs(
                crate::nurbs::NurbsCurve::new(1, vec![a, b], vec![1.; 2], vec![0., 0., 1., 1.])
                    .unwrap(),
            );
            assert_eq!(on_common_line(&part, e), certain, "{angle}");
        }
    }

    /// Two rods of radius 10 and length 400: the second turned by *angle* about the common
    /// normal of the axes and moved by *apart* along it, both then tilted. Their seams first
    /// lie on that normal, and are turned from it by *seams* about each rod's own axis.
    pub(super) fn rods(angle: f64, apart: f64, seams: [f64; 2]) -> [crate::Part; 2] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_cylinder.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let end = (0..part.faces.len())
            .find(|&f| matches!(part.faces[f].surface, Surface::Plane { .. }))
            .unwrap();
        let Surface::Plane { frame } = part.faces[end].surface else {
            unreachable!()
        };
        let along = |l: f64| geom::scale(frame.z, l);
        let rod = crate::sweep::extrude_face(&part, end, along(-200.), along(400.)).unwrap();
        let (s, c) = angle.sin_cos();
        let b = rod.solid_bounds(0);
        let mid = geom::scale(geom::add(b.min, b.max), 0.5);
        let mut turn = [[1., 0., 0., 0.], [0., c, -s, 0.], [0., s, c, 0.]];
        for (k, row) in turn.iter_mut().enumerate() {
            row[3] = mid[k] - (0..3).map(|j| row[j] * mid[j]).sum::<f64>();
        }
        turn[0][3] += apart;
        let (s, c) = 0.7f64.sin_cos();
        let (t, d) = 0.4f64.sin_cos();
        let tilt = [
            [c, -s * d, s * t, 0.],
            [s, c * d, -c * t, 0.],
            [0., t, d, 0.],
        ];
        let [one, two] = seams.map(|t| {
            let (s, c) = t.sin_cos();
            let spin = [[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]];
            rod.transformed(&spin).unwrap()
        });
        [
            one.transformed(&tilt).unwrap(),
            two.transformed(&turn).unwrap().transformed(&tilt).unwrap(),
        ]
    }

    /// Radius 10: the chords' product along the common normal, by the midpoint rule in an angle.
    fn rods_share(angle: f64, apart: f64) -> f64 {
        let (lo, hi, n) = (apart - 10., 10., 100_000);
        let slab = |i: usize| {
            let t = PI * (i as f64 + 0.5) / n as f64;
            let y = lo + 0.5 * (hi - lo) * (1. - t.cos());
            let chords = (100. - y * y).max(0.) * (100. - (y - apart).powi(2)).max(0.);
            chords.sqrt() * t.sin()
        };
        (0..n).map(slab).sum::<f64>() * 2. * (hi - lo) * PI / n as f64 / angle.sin()
    }

    #[test]
    fn crossed_rods_share_what_two_directions_agree_on() {
        // A seam on an outline, just beside one, and anywhere. A point sampled on a rim close to an
        // outline can cost an answer.
        let (mut asked, mut answered) = (0, 0);
        let seams = [[0., 0.], [1e-3, -1e-3], [0.7, 2.4]];
        let pairs = [(PI / 2., 0.), (0.3, 0.), (1.1, 7.), (2.5, 12.), (0.9, 16.)];
        for ((angle, apart), seams) in pairs.into_iter().flat_map(|p| seams.map(|s| (p, s))) {
            let [a, b] = rods(angle, apart, seams);
            let exact = rods_share(angle, apart);
            for (body, tool) in [(&a, &b), (&b, &a)] {
                let body = Classifier::for_solid(body, 0);
                let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
                asked += 1;
                let Some(v) = common_volume(&body, &probe) else {
                    continue;
                };
                answered += 1;
                assert!(
                    (v / exact - 1.).abs() < 1e-6,
                    "{angle} {apart}: {v} for {exact}"
                );
                let share = exact / probe_volume(&probe).unwrap();
                assert!(fills_at_most(&body, &probe, share * 1.01));
                assert!(!fills_at_most(&body, &probe, share * 0.99));
                assert!(!fills_at_most(&body, &probe, 0.));
            }
        }
        assert!(answered + 2 >= asked, "{answered} of {asked}");
        // 16/3 r³.
        assert!((rods_share(PI / 2., 0.) - 16000. / 3.).abs() < 1e-3);
    }

    /// A box overlaps a plate, and a pin of the one crosses a post of the other elsewhere. Two
    /// directions once agreed on a wrong value: seen along the pin, the heights where its circle
    /// meets the sides of the post were no breaks. So each direction is asked by itself.
    #[test]
    fn every_direction_alone_measures_a_pin_across_a_post() {
        for (name, exact) in [
            ("pin_across_post_1", 44.6573222689),
            ("pin_across_post_2", 0.1242386627338),
        ] {
            let [a, b] = ["a", "b"].map(|s| fixture(&format!("{name}_{s}.step")));
            for (body, tool) in [(&a, &b), (&b, &a)] {
                let body = Classifier::for_solid(body, 0);
                let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
                let region = overlap(&body.rays().bounds(), &probe.bounds()).unwrap();
                for turn in 0..3 {
                    let free = Free {
                        clear: &[],
                        crossing: true,
                        compared: true,
                        turn,
                        pieces: &[],
                        layers: None,
                    };
                    let (pair, _) = measured_in_frame(
                        &body,
                        &probe,
                        (region, 0.),
                        &|_| false,
                        false,
                        None,
                        (None, Some(free)),
                    )
                    .unwrap();
                    let v = pair[0];
                    assert!((v / exact - 1.).abs() < 1e-8, "{name} {turn}: {v}");
                }
                let v = common_volume(&body, &probe).unwrap();
                assert!((v / exact - 1.).abs() < 1e-8, "{name}: {v}");
            }
        }
    }

    /// Solids that cross at one place and meet slightly at another. Two directions both missed the
    /// second place, agreed, and gave too little: 117.96218 for 118.02377 mm³ on `cylinders_1`.
    #[test]
    fn a_second_small_meeting_is_measured_or_gives_no_answer() {
        let names = |kind: &str, n: usize| (1..=n).map(|i| format!("{kind}_{i}")).collect();
        let names: [Vec<String>; 4] = [
            names("cylinders", 7),
            names("cone", 1),
            names("ball", 2),
            names("ball_elsewhere", 2),
        ];
        let exact = |name: &str| match name {
            // Lines on a grid of 2500 x 2500 in three directions: 31.1759(19) and 8.50806(1).
            "ball_elsewhere_1" => Some(31.176163),
            "ball_elsewhere_2" => Some(8.508062),
            "ball_1" => Some(0.158184),
            _ => None,
        };
        for name in names.concat() {
            let [a, b] = ["a", "b"].map(|s| fixture(&format!("second_meeting/{name}_{s}.step.gz")));
            for (body, tool) in [(&a, &b), (&b, &a)] {
                let body = Classifier::for_solid(body, 0);
                let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
                let v = common_volume(&body, &probe);
                assert!(!fills_at_most(&body, &probe, 0.), "{name}");
                match exact(&name) {
                    Some(e) => {
                        assert!(v.is_none_or(|v| (v / e - 1.).abs() < 1e-4), "{name}: {v:?}")
                    }
                    None => assert_eq!(v, None, "{name}"),
                }
            }
        }
    }

    /// Two tubes with rounded corners, mitred and pushed into each other at the corner. One
    /// pass needs more than 400,000 lines (#954).
    #[test]
    fn mitred_tubes_are_measured_to_the_end() {
        let part = fixture("mitred_tubes_overlapping.step.gz");
        for (one, other) in [(0, 1), (1, 0)] {
            let body = Classifier::for_solid(&part, one);
            let probe = Probe::Solid(RayCaster::for_solid(&part, other));
            let v = common_volume(&body, &probe).unwrap();
            assert!((v / 472.59928426 - 1.).abs() < 1e-9, "{v}");
        }
    }

    /// Seven wires dip 0.1 mm into a frame, over 210 mm in all: beside their lowest line the sum
    /// of the slices doesn't settle (#954).
    #[test]
    fn a_wire_grid_is_measured_but_for_a_thin_layer() {
        let part = fixture("wire_grid_dipping_into_a_frame.step.gz");
        let (r, d) = (1.5_f64, 0.1);
        let segment = r * r * (1. - d / r).acos() - (r - d) * (2. * r * d - d * d).sqrt();
        for (one, other) in [(0, 1), (1, 0)] {
            let body = Classifier::for_solid(&part, one);
            let probe = Probe::Solid(RayCaster::for_solid(&part, other));
            let v = common_volume(&body, &probe).unwrap();
            assert!((v / (210. * segment) - 1.).abs() < 1e-9, "{v}");
            let share = v / probe_volume(&probe).unwrap();
            assert!(fills_at_most(&body, &probe, 1.01 * share));
            assert!(!fills_at_most(&body, &probe, 0.99 * share));
        }
    }

    /// Where solids only touch, a measurement that leaves something out must not say 0.
    #[test]
    fn nothing_is_never_told_with_layers_left_out() {
        for name in ["tab_in_a_slot", "tee_in_its_mould", "block_and_its_cavity"] {
            let part = fixture(&format!("touching/{name}.step.gz"));
            for (one, other) in [(0, 1), (1, 0)] {
                let body = Classifier::for_solid(&part, one);
                let probe = Probe::Solid(RayCaster::for_solid(&part, other));
                UNSETTLED.set(true);
                assert_eq!(volume_but_for_layers(&body, &probe), None, "{name}");
            }
        }
    }

    /// Each way round refuses for reasons of its own, but what two solids share is the same.
    #[test]
    fn the_other_way_round_is_asked_after_a_refusal() {
        let centred = |name: &str, to: V3| {
            let part = fixture(name);
            let [x, y, z] = geom::sub(to, part.solid_bounds(0).centre());
            let motion = [[1., 0., 0., x], [0., 1., 0., y], [0., 0., 1., z]];
            part.transformed(&motion).unwrap()
        };
        let arch = centred("arch_with_pocket.step", [0.; 3]);
        for name in ["ball_between_two_points.step", "equal_cross.step"] {
            let part = centred(name, [1., 0.5, 0.7]);
            let ask = |body: &crate::Part, tool: &crate::Part| {
                let body = Classifier::for_solid(body, 0);
                let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
                let refused = volume_one_way(&body, &probe, f64::INFINITY).is_none();
                (common_volume(&body, &probe).unwrap(), refused)
            };
            let ((one, first), (other, second)) = (ask(&arch, &part), ask(&part, &arch));
            assert!(first != second, "{name}: one way is refused");
            assert!((one / other - 1.).abs() < 1e-9, "{name}: {one} {other}");
            for (body, tool) in [(&arch, &part), (&part, &arch)] {
                let body = Classifier::for_solid(body, 0);
                let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
                let share = one / probe_volume(&probe).unwrap();
                assert!(fills_at_most(&body, &probe, share * 1.01), "{name}");
                assert!(!fills_at_most(&body, &probe, share * 0.99), "{name}");
                assert!(!fills_at_most(&body, &probe, 0.), "{name}");
            }
        }
    }

    /// Two measurements agree to a share of the smaller solid whichever way they are asked, and
    /// a part of a solid is no solid.
    #[test]
    fn the_other_way_round_keeps_the_smaller_scale() {
        let (arch, ball) = ("arch_with_pocket.step", "ball_between_two_points.step");
        let (arch, ball) = (fixture(arch), fixture(ball));
        let probe = Probe::Solid(RayCaster::for_solid(&ball, 0));
        let (_, turned, smaller) = other_way(&Classifier::for_solid(&arch, 0), &probe).unwrap();
        assert_eq!(Some(smaller), probe_volume(&probe));
        assert!(probe_volume(&turned).unwrap() > 30. * smaller);
        let some = Classifier::for_faces(&arch, vec![0, 1, 2]);
        assert!(other_way(&some, &probe).is_none());
        let bounds = Probe::Box(ball.solid_bounds(0));
        assert!(other_way(&Classifier::for_solid(&arch, 0), &bounds).is_none());
    }

    /// A solid that doesn't close has no volume to publish, and a wafer can be passed over.
    #[test]
    fn the_other_way_round_needs_two_sound_solids() {
        let ball = fixture("ball_between_two_points.step");
        // A flat face 0.1 mm off its edges, and a slab 1e-6 mm thick.
        let mut open = fixture("arch_with_pocket.step");
        let flat = (open.faces.iter_mut()).find_map(|f| match &mut f.surface {
            Surface::Plane { frame } => Some(frame),
            _ => None,
        });
        let frame = flat.unwrap();
        frame.origin = geom::add(frame.origin, geom::scale(frame.z, 0.1));
        for (name, part) in [("open", open), ("wafer", fixture("rotated_slab.step"))] {
            assert!(part.solid_is_valid(0), "{name}");
            for (body, tool) in [(&part, &ball), (&ball, &part)] {
                let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
                let turned = other_way(&Classifier::for_solid(body, 0), &probe);
                assert!(turned.is_none(), "{name}");
            }
        }
    }

    /// The lines of one question are not taken from the next.
    #[test]
    fn a_question_leaves_the_lines_as_they_were() {
        let ball = fixture("ball_between_two_points.step");
        let arch = fixture("arch_with_pocket.step");
        let body = Classifier::for_solid(&arch, 0);
        let probe = Probe::Solid(RayCaster::for_solid(&ball, 0));
        let _ = (
            fills_at_most(&body, &probe, 0.5),
            common_volume(&body, &probe),
        );
        assert_eq!(LINES_LEFT.get(), usize::MAX);
        let ((), used) = with_lines(1_000, || {
            let _ = (
                fills_at_most(&body, &probe, 0.5),
                common_volume(&body, &probe),
            );
        });
        assert_eq!(used, 0);
    }

    /// A question that runs out of lines has no answer.
    #[test]
    fn a_question_stops_at_its_lines() {
        let part = fixture("mitred_tubes_overlapping.step.gz");
        let body = Classifier::for_solid(&part, 0);
        let probe = Probe::Solid(RayCaster::for_solid(&part, 1));
        let ask = || volume_one_way(&body, &probe, f64::INFINITY);
        let (answer, used) = with_lines(usize::MAX, ask);
        assert!(answer.is_some() && used > 400_000, "{used}");
        assert_eq!(with_lines(used, ask), (answer, used));
        let (none, spent) = with_lines(used / 8, ask);
        assert!(none.is_none() && spent <= used / 8, "{spent}");
        assert_eq!(LINES_LEFT.get(), usize::MAX);
    }

    #[test]
    fn touching_solids_share_nothing_by_proof() {
        // Rods side by side across each other, just clear, touching and 1e-7 mm deep.
        for apart in [20.001, 20., 20. - 1e-7] {
            let [a, b] = rods(1.1, apart, [0.7, 2.4]);
            for (body, tool) in [(&a, &b), (&b, &a)] {
                let body = Classifier::for_solid(body, 0);
                let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
                assert_eq!(common_volume(&body, &probe), Some(0.), "{apart}");
                assert!(fills_at_most(&body, &probe, 0.), "{apart}");
                assert!(!fills_at_most(&body, &probe, -1.), "{apart}");
            }
        }
        // 1e-5 mm deep is no touch.
        let [a, b] = rods(1.1, 20. - 1e-5, [0.7, 2.4]);
        let body = Classifier::for_solid(&a, 0);
        let probe = Probe::Solid(RayCaster::for_solid(&b, 0));
        assert_eq!(common_volume(&body, &probe), None);
        assert!(!fills_at_most(&body, &probe, 0.));
    }

    #[test]
    fn a_shared_volume_too_small_to_tell_from_none_gives_no_answer() {
        // The agreement limit is 0.126 mm³ of these rods' 125,664.
        let mut seen = [0; 2];
        for i in 0..24 {
            let apart = 19.8 + 0.008 * i as f64;
            let [a, b] = rods(PI / 2., apart, [0.7, 2.4]);
            let exact = rods_share(PI / 2., apart);
            let body = Classifier::for_solid(&a, 0);
            let probe = Probe::Solid(RayCaster::for_solid(&b, 0));
            let limit = AGREEMENT * probe_volume(&probe).unwrap();
            let v = common_volume(&body, &probe);
            assert!(!fills_at_most(&body, &probe, 0.), "{apart}");
            if exact > 2. * limit {
                seen[0] += 1;
                assert!(
                    v.is_some_and(|v| (v - exact).abs() < limit),
                    "{apart}: {v:?}, {exact}"
                );
            } else if exact < 0.5 * limit {
                seen[1] += 1;
                assert_eq!(v, None, "{apart}: {exact}");
            }
        }
        assert!(seen.iter().all(|&n| n > 3), "{seen:?}");
    }

    #[test]
    fn a_box_in_a_spline_bar_keeps_the_flat_end_across_it() {
        // Radius 15, z from 0 to 40, the round side two B-spline surfaces.
        let part = fixture("spline_halves_bar.step");
        let body = Classifier::for_solid(&part, 0);
        let segment = |x: f64| 225. * (x / 15.).acos() - x * (225. - x * x).sqrt();
        for (min, max, expected) in [
            // Clear of the side, but the end z = 40 crosses it: neither empty nor full.
            ([-6., -4., 35.], [-1., 4., 45.], 200.),
            ([-20., -20., -5.], [20., 20., 45.], 9000. * PI),
            // The slice beyond x = 9.
            ([9., -20., 10.], [20., 20., 30.], 20. * segment(9.)),
        ] {
            for probe in [
                Probe::Box(Bounds { min, max }),
                Probe::Prism(box_prism(min, max)),
            ] {
                let v = common_volume(&body, &probe).unwrap();
                assert!((v / expected - 1.).abs() < 1e-7, "{v} for {expected}");
            }
        }
    }

    /// A block as a probe, top down over the middle of the round bar's end at z = 40, its tip
    /// *deep* below it.
    fn upside_down(name: &str, tip: V3, deep: f64) -> crate::Part {
        let turned = [
            [1., 0., 0., -tip[0]],
            [0., -1., 0., tip[1]],
            [0., 0., -1., 40. - deep + tip[2]],
        ];
        fixture(name).transformed(&turned).unwrap()
    }

    #[test]
    fn a_probe_with_a_spline_dome_of_its_own_is_not_read_as_empty() {
        // The probe's dome dips into the bar's flat end; the bar's spline side is near, but
        // clear. The first tip is flat enough for lines to pass beside it; the second is a spike
        // 0.6 mm wide that a search for the probe's extremes can miss.
        let part = fixture("spline_halves_bar.step");
        let body = Classifier::for_solid(&part, 0);
        for (name, tip, deep) in [
            ("spline_dome_block.step", [20., 10., 14.], 0.5),
            ("spline_dome_block.step", [20., 10., 14.], 0.1),
            ("spline_spike_block.step", [17.5, 8.5, 12.25], 1.),
        ] {
            let tool = upside_down(name, tip, deep);
            let probe = Probe::Solid(RayCaster::for_solid(&tool, 0));
            assert!(
                common_volume(&body, &probe).is_none_or(|v| v > 0.),
                "{name} {deep}"
            );
            assert!(!fills_at_most(&body, &probe, 0.), "{name} {deep}");
        }
    }

    #[test]
    fn a_closed_spline_side_gives_no_answer_without_proof() {
        // The same bar with its side one B-spline surface, closed in u (#877). Any answer beside
        // it must be right; none is given today.
        let part = fixture("spline_round_bar.step");
        let body = Classifier::for_solid(&part, 0);
        for (min, max, share) in [
            ([-15.5, -1., 10.], [-14., 1., 12.], None),
            ([12., 9.5, 10.], [14., 11., 12.], Some(0.)),
            ([12., 1., 10.], [14., 5., 12.], Some(1.)),
            ([12., 1., -1.], [14., 5., -0.1], Some(0.)),
        ] {
            let probe = Probe::Box(Bounds { min, max });
            let whole = probe_volume(&probe).unwrap();
            let got = common_volume(&body, &probe).map(|v| v / whole);
            match share {
                Some(share) => assert!(got.is_none_or(|v| (v - share).abs() < 1e-9), "{got:?}"),
                None => assert!(got.is_none_or(|v| 0.1 < v && v < 0.9), "{got:?}"),
            }
            assert!(!fills_at_most(&body, &probe, 0.) || share == Some(0.));
        }
    }

    #[test]
    fn a_rim_off_its_face_leaves_the_pocket_empty_but_a_lip_does_not() {
        // A 12 x 6 pocket down to z = 5 in both, 0.01 mm declared. The rim of the first lies up to
        // 0.00999 mm off the curved face; in the second a lip 0.005 mm wide stands into the mouth
        // from z = 8 up.
        let mouth = Probe::Box(Bounds {
            min: [14., 7., 5.],
            max: [26., 13., 25.],
        });
        let part = fixture("arch_rim_off_the_face.step");
        let body = Classifier::for_solid(&part, 0);
        assert_eq!(common_volume(&body, &mouth), Some(0.));
        assert!(fills_at_most(&body, &mouth, 0.));
        let part = fixture("arch_lip_in_the_mouth.step");
        let body = Classifier::for_solid(&part, 0);
        // The lip holds 0.005 x 6 x 5.64, to a twentieth.
        assert!(common_volume(&body, &mouth).is_none_or(|v| (v / 0.1692 - 1.).abs() < 0.05));
        assert!(!fills_at_most(&body, &mouth, 0.));
    }

    #[test]
    fn an_opening_under_a_face_off_its_edges_reads_no_volume() {
        // A 14 x 8 opening right through the block, whose curved face lies 0.008 or 0.002 mm off
        // its own edges, 0.01 declared. Lines along one axis alone found 0.9 mm³ and 0.1 mm³.
        let opening = Probe::Box(Bounds {
            min: [13., 6., -5.],
            max: [27., 14., 25.],
        });
        for name in [
            "arch_face_off_its_edges_8.step",
            "arch_face_off_its_edges_2.step",
        ] {
            let part = fixture(name);
            let body = Classifier::for_solid(&part, 0);
            assert!(
                common_volume(&body, &opening).is_none_or(|v| v == 0.),
                "{name}"
            );
        }
    }

    fn corner_wedge() -> crate::Part {
        flat_prism_part(&[[3.2, 3.2], [4., 3.2], [3.2, 4.]], 3.2, 4.)
    }

    #[test]
    fn a_wedge_above_a_dome_is_empty_whatever_lies_far_away() {
        // Under the wedge the dome reaches z = 10.6 at most.
        let wedge = flat_prism_part(&[[1., 1.], [3., 1.], [1., 3.]], 11., 13.);
        let probe = Probe::Solid(RayCaster::for_solid(&wedge, 0));
        let far = box_part([100.; 3], [101.; 3]);
        let mut part = compound([far, fixture("spline_dome_block.step")]);
        let empty = |p: &crate::Part| fills_at_most(&Classifier::new(p), &probe, 0.);
        assert!(empty(&part));
        // Lines cannot meet a face of the far block: that solid is not proved to stay out.
        part.faces[0].surface = Surface::Other { kind: "TEST" };
        assert!(!empty(&part));
    }

    #[test]
    fn a_wedge_that_solids_share_is_not_empty() {
        let wedge = corner_wedge();
        let probe = Probe::Solid(RayCaster::for_solid(&wedge, 0));
        let block = |x0, x1| box_part([x0, 3., 3.], [x1, 5., 5.]);
        for parts in [
            // The same block twice, blocks that overlap or meet inside the wedge, and one that
            // is the wedge itself.
            [block(3., 5.), block(3., 5.)],
            [block(3., 3.5), block(3.3, 5.)],
            [block(3., 3.5), block(3.5, 5.)],
            [corner_wedge(), corner_wedge()],
            [test_ball([0.; 3], 7.), test_ball([0.; 3], 7.)],
            [test_ball([0.; 3], 5.6), block(20., 21.)],
        ] {
            let part = compound(parts);
            assert!(!fills_at_most(&Classifier::new(&part), &probe, 0.));
        }
        // A box without its top, the wedge across the opening, and a dome beside it. Its shell is
        // open, so asked by itself it could read as empty.
        let mut open = box_part([-0.95, -0.85, 0.35], [0.4, 1.2, 1.45]);
        open.faces
            .retain(|f| !matches!(f.surface, Surface::Plane { frame } if frame.origin[2] > 1.4 && frame.z[2].abs() > 0.5));
        assert_eq!(open.faces.len(), 5);
        let beside = [[1., 0., 0., -0.75], [0., 1., 0., -0.8], [0., 0., 1., -10.4]];
        let dome = fixture("spline_dome_block.step")
            .transformed(&beside)
            .unwrap();
        let part = compound([open, dome]);
        let wedge = flat_prism_part(&[[0., 0.1], [-0.45, 0.1], [0.3, -0.5]], 0.5, 2.05);
        let probe = Probe::Solid(RayCaster::for_solid(&wedge, 0));
        assert!(!fills_at_most(&Classifier::new(&part), &probe, 0.));
    }

    #[test]
    fn a_hump_on_the_face_is_told_from_one_cut_away() {
        // Two equal humps on one spline face, 11.875 high; an opening right through, with its
        // rim on the walls of the first box, takes the top of the first. Above z = 11.6 the
        // surface is in two pieces: one off the face, one on it.
        let part = fixture("two_humps_one_cut_open.step");
        let body = Classifier::for_solid(&part, 0);
        let boxed = |x1, z0| {
            Probe::Box(Bounds {
                min: [8.5, 6., z0],
                max: [x1, 14., 16.],
            })
        };
        for z0 in [11.6, 5.] {
            let opening = boxed(15.5, z0);
            assert_eq!(common_volume(&body, &opening), Some(0.), "{z0}");
            assert!(fills_at_most(&body, &opening, 0.), "{z0}");
        }
        let both = boxed(38., 11.6);
        assert!(common_volume(&body, &both).is_none_or(|v| v > 1.));
        assert!(!fills_at_most(&body, &both, 0.));
    }

    #[test]
    fn thin_slabs_through_equal_barrels() {
        // Two length-10 cylinders of radius 1 along x and z. Their
        // intersection edges are ellipses, not spline approximations.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/equal_cross.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let body = Classifier::for_solid(&part, 0);
        // Each y section is the union of two strips of width 2 sqrt(1-y²).
        let primitive =
            |y: f64| 20. * (y.asin() + y * (1. - y * y).sqrt()) - 4. * y + 4. * y.powi(3) / 3.;
        for (lo, hi) in [(-0.001, 0.001), (0., 0.001), (-5e-7, 5e-7)] {
            let min = [-5., lo, -5.];
            let max = [5., hi, 5.];
            let expected = primitive(hi) - primitive(lo);
            for probe in [
                Probe::Box(Bounds { min, max }),
                Probe::Prism(box_prism(min, max)),
            ] {
                let v = common_volume(&body, &probe).unwrap();
                assert!((v / expected - 1.).abs() < 1e-6, "{lo} {hi} {v}");
                assert!(!fills_at_most(&body, &probe, 0.));
            }
        }
    }

    #[test]
    fn thin_slabs_through_oblique_barrels() {
        // Equal unit cylinders at 89.9 degrees. In the square [-3,3]²,
        // a strip of half-width w has area 12w, the tilted one 12w/c,
        // and their common parallelogram 4w²/c, where c = cos(0.1°).
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/oblique_cross.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let body = Classifier::for_solid(&part, 0);
        let c = 0.1_f64.to_radians().cos();
        let primitive = |y: f64| {
            (6. + 6. / c) * (y.asin() + y * (1. - y * y).sqrt()) - 4. / c * (y - y.powi(3) / 3.)
        };
        for (lo, hi) in [(-5e-5, 5e-5), (0., 1e-4), (1. - 3e-6, 1.)] {
            let probe = Probe::Box(Bounds {
                min: [-3., lo, -3.],
                max: [3., hi, 3.],
            });
            let v = common_volume(&body, &probe).unwrap();
            let expected = primitive(hi) - primitive(lo);
            assert!((v / expected - 1.).abs() < 1e-6, "{lo} {hi} {v}");
            assert!(!fills_at_most(&body, &probe, 0.));
        }
    }

    #[test]
    fn a_rotated_slab_keeps_its_projected_thickness() {
        // Both placements are rounded independently in STEP. The slab
        // is [-3,3]² by [0,1e-6] along the common normal of unit barrels
        // at 30 degrees. Integrate their clipped strip union over height.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let cross = crate::step::read_step_file(&dir.join("rotated_cross.step")).unwrap();
        let slab = crate::step::read_step_file(&dir.join("rotated_slab.step")).unwrap();
        for (solid, tool) in [(&cross, &slab), (&slab, &cross)] {
            let body = Classifier::for_solid(solid, 0);
            let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
            let v = common_volume(&body, &probe).unwrap();
            assert!((v / 1.816_580_753_730_735e-5 - 1.).abs() < 1e-6, "{v}");
            assert!(!fills_at_most(&body, &probe, 0.));
        }
    }

    #[test]
    fn unequal_barrels_have_straight_sides_in_a_common_normal_slice() {
        // The junction of cylinders of radii 1 and 0.7 at 30 degrees is
        // a spline in STEP. The reference integrates the clipped polygon
        // union with half-widths sqrt(1-y²) and sqrt(0.49-y²).
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/unequal_cross.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let body = Classifier::for_solid(&part, 0);
        let probe = Probe::Box(Bounds {
            min: [-3., -0.15, -3.],
            max: [3., 0.15, 3.],
        });
        let v = common_volume(&body, &probe).unwrap();
        assert!((v / 4.815377158882874 - 1.).abs() < 1e-6, "{v}");
    }

    #[test]
    fn short_curved_chords_keep_their_relative_volume() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let cone = crate::read_step_file(&dir.join("pointed_cone.step")).unwrap();
        let slab = box_part([-2000., -2000., 1999.99999], [2000., 2000., 3000.]);
        let ring = crate::read_step_file(&dir.join("chip_ring.step")).unwrap();
        let ball = test_ball(
            [0.0006441933633608, 0.0005794083188243, 0.004450209043011],
            0.0006159787654459,
        );
        // Compute the apex from the STEP semi-angle, not the seam vertex.
        // The second reference integrates circular lenses in planes
        // normal to the ring axis at 50 decimal digits.
        let slope = 0.463647609001_f64.tan();
        let depth = 1000. / slope - 1999.99999;
        let cap = PI * slope.powi(2) * depth.powi(3) / 3.;
        for (part, tool, expected) in [(&cone, &slab, cap), (&ring, &ball, 1.9863612464155267e-17)]
        {
            for (s, p) in [(part, tool), (tool, part)] {
                let body = Classifier::for_solid(s, 0);
                let probe = Probe::Solid(RayCaster::for_solid(p, 0));
                let v = common_volume(&body, &probe).unwrap();
                assert!((v / expected - 1.).abs() < 1e-6, "{v}");
                assert!(!fills_at_most(&body, &probe, 0.));
            }
        }
    }

    #[test]
    fn a_miter_cut_through_a_cross_keeps_the_end_disk_tip() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/miter_cross.step");
        let part = crate::read_step_file(&path).unwrap();
        let body = Classifier::for_solid(&part, 0);
        let probe = Probe::Box(Bounds {
            min: [-4., 0.95, -4.],
            max: [4., 1., 4.],
        });
        // Integrate the union of the two rectangular sections clipped
        // by the miter plane at each height.
        let v = common_volume(&body, &probe).unwrap();
        assert!((v / 0.16301630321160332 - 1.).abs() < 1e-6, "{v}");
    }

    #[test]
    fn a_narrow_box_through_offset_barrels() {
        // Union of perpendicular cylinders of length 10, radius 1 along
        // x and radius 0.8 along z with its axis offset by 0.5 along y.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/offset_cross.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let body = Classifier::for_solid(&part, 0);
        let p = Probe::Box(Bounds {
            min: [-0.85, 0.3, -1.2],
            max: [0.85, 0.6, 1.2],
        });
        // At fixed y, the union of two strips has area 1.7 h + 2.4 w - h w,
        // with h = 2 sqrt(1 - y²) and w = 2 sqrt(0.64 - (y - 0.5)²).
        let v = common_volume(&body, &p).unwrap();
        assert!((v / 1.2031657691822553 - 1.).abs() < 1e-6, "{v}");
    }

    #[test]
    fn a_sphere_just_entering_a_torus_end_disk_is_not_empty() {
        let bend = quarter_torus(100.);
        let ball = test_ball([-2.928235510167, 392.32398565577, 58.83751387057], 10.);
        for (s, p) in [(&bend, &ball), (&ball, &bend)] {
            let body = Classifier::for_solid(s, 0);
            let probe = Probe::Solid(RayCaster::for_solid(p, 0));
            // Integrate the radial first moment of the two overlapping
            // meridian disks over the sweep angle.
            let v = common_volume(&body, &probe).unwrap();
            assert!((v / 0.0140254282267 - 1.).abs() < 1e-6, "{v}");
            assert!(!fills_at_most(&body, &probe, 0.));
        }
    }

    #[test]
    fn sphere_chords_clip_at_both_planar_rims() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/quarter_sphere_small.step");
        let quarter = crate::step::read_step_file(&path).unwrap();
        let ball = test_ball(
            geom::scale([-0.02258175200313, -0.02258175200313, 0.955000412251], 0.5),
            0.025,
        );
        // Integral of the vertical chord shared by the balls for x,y >= 0.
        for (s, p) in [(&quarter, &ball), (&ball, &quarter)] {
            let v = common_volume(
                &Classifier::for_solid(s, 0),
                &Probe::Solid(RayCaster::for_solid(p, 0)),
            )
            .unwrap();
            assert!((v * 8. / 1.29410062446e-5 - 1.).abs() < 1e-6, "{v}");
        }
    }

    #[test]
    fn a_small_overlap_scales_as_the_cube_of_the_length_unit() {
        let (s, c) = 140_f64.to_radians().sin_cos();
        for k in [1., 10., 100.] {
            let bend = quarter_torus(k);
            let ball = test_ball(geom::scale([3. + 1.01 * c, -0.016, 1.01 * s], k), 0.02 * k);
            let v = common_volume(
                &Classifier::for_solid(&bend, 0),
                &Probe::Solid(RayCaster::for_solid(&ball, 0)),
            )
            .unwrap();
            // Same independent disk moment integral as the end-disk test.
            assert!(
                (v / (k.powi(3) * 9.82275626355e-9) - 1.).abs() < 1e-6,
                "{k} {v}"
            );
        }
    }

    #[test]
    fn spherical_contact_circle_separates_the_two_caps() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seam_ball.step");
        let ball = crate::step::read_step_file(&path).unwrap();
        let Surface::Sphere { radius: r, .. } = ball.faces[0].surface else {
            panic!()
        };
        let direction = geom::unit([0.3, -0.5, 0.8]).unwrap();
        for distance in [0., r, 2. * r - 1e-3, 2. * r] {
            let [x, y, z] = geom::scale(direction, distance);
            let other = ball
                .transformed(&[[1., 0., 0., x], [0., 1., 0., y], [0., 0., 1., z]])
                .unwrap();
            let s = Classifier::for_solid(&ball, 0);
            let p = Probe::Solid(RayCaster::for_solid(&other, 0));
            let h = r - 0.5 * distance;
            let expected = 2. * PI * h * h * (3. * r - h) / 3.;
            let v = common_volume(&s, &p).unwrap();
            assert!(
                (v - expected).abs() <= 1e-9_f64.max(expected * 1e-6),
                "{distance}: {v}"
            );
            assert_eq!(fills_at_most(&s, &p, 0.), h == 0.);
        }
    }

    #[test]
    fn sampled_prism_through_a_tilted_sphere() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seam_ball.step");
        let ball = crate::step::read_step_file(&path).unwrap();
        let Surface::Sphere { frame, radius: r } = ball.faces[0].surface else {
            panic!()
        };
        let [x, y, z] = frame.origin;
        let points = (0..=200)
            .map(|i| {
                let (s, c) = (TAU * i as f64 / 200.).sin_cos();
                [x + 0.6 * r * c, y + 0.6 * r * s, 0.]
            })
            .collect();
        let p = Probe::Prism(Prism {
            axis: 2,
            lo: z - 2. * r,
            hi: z + 2. * r,
            loops: vec![vec![PrismEdge {
                points,
                straight: false,
            }]],
        });
        // Integrate the sphere chord over each of 200 triangular fans,
        // with radial limit 0.6 r cos(π/200) / cos(theta).
        let expected = 173.4074940513852;
        let v = common_volume(&Classifier::for_solid(&ball, 0), &p).unwrap();
        assert!((v / expected - 1.).abs() < 1e-6, "{v}");
    }

    #[test]
    fn shallow_cut_at_the_spline_between_two_cylinders() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/cylinder_intersection.step");
        let part = crate::step::read_step_file(&path).unwrap();
        assert!(
            part.edges
                .iter()
                .any(|e| matches!(e.curve, Curve::Nurbs(_)))
        );
        let s = Classifier::for_solid(&part, 0);
        let p = Probe::Box(Bounds {
            min: [-5., -5., 2.3108894757874063],
            max: [5.; 3],
        });
        // Integrate triangular sections normal to the original y axis.
        let v = common_volume(&s, &p).unwrap();
        assert!((v - 6.638976414059689e-8).abs() < 1e-9, "{v}");
        assert!(!fills_at_most(&s, &p, 0.));
    }

    #[test]
    fn sphere_caps_between_sampling_lines() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seam_ball.step");
        let part = crate::step::read_step_file(&path).unwrap();
        let Surface::Sphere { frame, radius: r } = part.faces[0].surface else {
            panic!()
        };
        let body = Classifier::for_solid(&part, 0);
        for h in [0.01, 0.001, 0.0001] {
            let mut min = geom::sub(frame.origin, [5.; 3]);
            min[0] = frame.origin[0] + r - h;
            let max = geom::add(frame.origin, [5.; 3]);
            let block = box_part(min, max);
            let expected = PI * h * h * (3. * r - h) / 3.;
            let check = |s: &Classifier<'_>, p: Probe<'_>| {
                let v = common_volume(s, &p).unwrap();
                assert!((v / expected - 1.).abs() < 1e-6, "{h}: {v} vs {expected}");
                assert!(!fills_at_most(s, &p, 0.));
            };
            check(&body, Probe::Box(Bounds { min, max }));
            check(&body, Probe::Prism(box_prism(min, max)));
            check(&body, Probe::Solid(RayCaster::for_solid(&block, 0)));
            check(
                &Classifier::for_solid(&block, 0),
                Probe::Solid(RayCaster::for_solid(&part, 0)),
            );
        }
    }

    #[test]
    fn agreeing_gauss_rules_can_share_an_error() {
        // Cancel the difference between the fourth and eighth moments
        // of the two rules. Both give the same wrong integral.
        let k = (1. / 9. - 64. / 11025. - 1. / 81.) / (1. / 5. - 1. / 9.);
        let f = |t: f64| [1. + t.powi(8) - k * t.powi(4), 0.];
        let exact = 2. * (1. + 1. / 9. - k / 5.);
        let a = gauss2(&f, -1., 1.)[0];
        let b = gauss4(&f, -1., 1.)[0];
        assert!((a - b).abs() < 1e-14 && (a - exact).abs() > 0.01);
        let failed = Cell::new(false);
        let v = Rule::Adaptive(1e-10, &failed).interval(&f, -1., 1., 1);
        assert!(!failed.get() && (v[0] - exact).abs() < 1e-9);
    }

    #[test]
    fn an_unsettled_last_split_refuses_the_integral() {
        let failed = Cell::new(false);
        let f = |t: f64| [t.sqrt(), 0.];
        adapt(&f, 0., 1., gauss8(&f, 0., 1.), 1e-12, 0, &failed);
        assert!(failed.get());
    }

    use super::*;

    thread_local! {
        pub(super) static NO_FLOOR_CULLING: Cell<bool> = const { Cell::new(false) };
        pub(super) static REMOTE_SETS: Cell<usize> = const { Cell::new(0) };
        pub(super) static BORE_CONTACTS: Cell<usize> = const { Cell::new(0) };
        pub(super) static SUPPORTS: Cell<usize> = const { Cell::new(0) };
        pub(super) static PLATE_DISABLED: Cell<bool> = const { Cell::new(false) };
        pub(super) static PLATE_ANSWERS: Cell<usize> = const { Cell::new(0) };
        pub(super) static FORCE_FULL: Cell<bool> = const { Cell::new(false) };
        pub(super) static RANGED_LINES: Cell<usize> = const { Cell::new(0) };
        pub(super) static SHARED_LINES: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
        pub(super) static THREE_PLANES: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
        pub(super) static FLAT_CUT_PASSES: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
        pub(super) static FLAT_FALLBACKS: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
        pub(super) static FLAT_EDGES_SCANNED: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
    }

    fn airless_volume(solid: &Classifier<'_>, probe: &Probe<'_>) -> Option<f64> {
        airless_volume_with(solid, probe, None)
    }

    fn shared(
        solid: &Classifier<'_>,
        probe: &Probe<'_>,
        inset: f64,
        stop: &dyn Fn(Pair) -> bool,
    ) -> Option<(Pair, bool)> {
        shared_with_witness(solid, probe, inset, stop, false)
    }

    fn shared_with_witness(
        solid: &Classifier<'_>,
        probe: &Probe<'_>,
        inset: f64,
        stop: &dyn Fn(Pair) -> bool,
        witness: bool,
    ) -> Option<(Pair, bool)> {
        shared_in(solid, probe, inset, stop, witness, None)
    }

    pub(crate) fn line_edge(start: V3, end: V3, vertices: (usize, usize)) -> Edge {
        let dir = geom::sub(end, start);
        Edge::new(
            Curve::Line { origin: start, dir },
            start,
            end,
            vertices,
            true,
            vec![start, end],
        )
    }

    pub(crate) fn extruded_sheet(
        axes: (V3, V3, V3),
        edges: Vec<Edge>,
        loops: Vec<crate::brep::Loop>,
        sweep: V3,
    ) -> crate::Part {
        let frame = Frame::new([0.0; 3], axes.0, axes.1, axes.2);
        let face = crate::brep::Face::new(Surface::Plane { frame }, loops);
        let sheet = crate::Part::new(vec![face], edges, vec![]);
        let part = crate::sweep::extrude_face(&sheet, 0, [0.0; 3], sweep).unwrap();
        assert!(part.solid_is_geometrically_valid(0));
        part
    }

    #[test]
    fn an_unanswered_line_refuses_the_probe_without_sampling_later_lines() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_bored_box.step");
        let mut part = crate::read_step_file(&path).unwrap();
        // The probe edges stay outside the block. Its interior integration lines,
        // along x, reach the side whose surface will become unanswerable.
        let probe = Probe::Box(Bounds {
            min: [-16.0, -16.0, 2.0],
            max: [16.0, 16.0, 3.0],
        });
        assert!(common_volume(&Classifier::new(&part), &probe).is_some_and(|v| v > 0.0));
        let side = RayCaster::for_faces(&part, (0..part.faces.len()).collect())
            .hits([20.0, 10.0, 2.5], [-1.0, 0.0, 0.0], 10.0)
            .unwrap()[0];
        assert!((side.t - 5.0).abs() < 1e-9);
        part.faces[side.face].surface = Surface::Other { kind: "TEST" };
        let solid = Classifier::new(&part);
        SHARED_LINES.set(0);
        assert_eq!(common_volume_despite_unread_faces(&solid, &probe), None);
        assert_eq!(
            SHARED_LINES.get(),
            1,
            "the first unanswered line settles refusal"
        );
        for limit in [0.0, 0.5, 1.0] {
            SHARED_LINES.set(0);
            assert!(!fills_at_most_despite_unread_faces(&solid, &probe, limit));
            assert_eq!(SHARED_LINES.get(), 1);
        }
    }

    #[test]
    fn slicing_follows_the_probe_sides_under_any_axis_permutation() {
        // A quarter turn permutes a box probe's sides; height and lines must stay on the same
        // sides (#505: the coordinate order ran lines along a recess's width one way, its
        // depth the other, and only one direction could be resolved on that part).
        let sides = [0.61, 1.78, 0.1025];
        for perm in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let axes = slice_axes(perm.map(|i| sides[i]));
            assert_eq!(axes.map(|a| perm[a]), [1, 2, 0], "{perm:?}");
        }
    }

    #[test]
    fn planes_of_boxes_apart_give_no_slice_breaks() {
        // Every plane of one box meets planes of the other, but never where both faces are:
        // their arrangement has no shared corner (#530). Overlapping boxes keep theirs.
        let a = Side::of_box(&Bounds {
            min: [0.0; 3],
            max: [1.0; 3],
        });
        let apart = Side::of_box(&Bounds {
            min: [5.0, 0.0, 0.0],
            max: [6.0, 1.0, 1.0],
        });
        let across = Side::of_box(&Bounds {
            min: [0.5, -1.0, 0.0],
            max: [2.0, 0.5, 1.0],
        });
        let z = [0.0, 0.0, 1.0];
        assert_eq!(plane_breaks(&a, &apart, z, 0.5, true).count(), 0);
        assert!(plane_breaks(&a, &across, z, 0.5, true).any(|v| v[0] == 1.0 && v[1] == 0.5));
    }

    pub(crate) fn polygon_ring(sides: usize, shift: [f64; 2], radius: f64, phase: f64) -> Vec<V3> {
        (0..sides)
            .map(|i| {
                let (s, c) = (phase + TAU * i as f64 / sides as f64).sin_cos();
                [shift[0] + radius * c, shift[1] + radius * s, 0.0]
            })
            .collect()
    }

    pub(crate) fn tiered_polygons(sides: usize) -> crate::Part {
        let axes = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let mut parts = Vec::new();
        for (tier, &(z0, r)) in [(0.5, 10.0), (5.5, 12.0), (10.5, 13.0), (15.5, 11.5)]
            .iter()
            .enumerate()
        {
            let pts = polygon_ring(sides, [0.0; 2], r, 0.11 * tier as f64);
            let tier_edges = (0..sides)
                .map(|i| line_edge(pts[i], pts[(i + 1) % sides], (i, (i + 1) % sides)))
                .collect();
            let lp = crate::brep::Loop::new((0..sides).map(|i| (i, true)).collect());
            let raw = extruded_sheet(axes, tier_edges, vec![lp], [0.0, 0.0, 3.8]);
            let (s, c) = (0.02 + 0.005 * tier as f64).sin_cos();
            let tilt = [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, z0]];
            parts.push(raw.transformed(&tilt).unwrap());
        }
        compound(parts)
    }

    fn compound(parts: impl IntoIterator<Item = crate::Part>) -> crate::Part {
        let (mut faces, mut edges, mut solids) = (Vec::new(), Vec::new(), Vec::new());
        let mut vertices = 0;
        for part in parts {
            let (f_base, e_base, v_base) = (faces.len(), edges.len(), vertices);
            for mut e in part.edges {
                e.vertices = (e.vertices.0 + v_base, e.vertices.1 + v_base);
                vertices = vertices.max(e.vertices.0.max(e.vertices.1) + 1);
                edges.push(e);
            }
            for mut f in part.faces {
                f.solid = Some(solids.len());
                for (e, _) in f.loops.iter_mut().flat_map(|lp| &mut lp.edges) {
                    *e += e_base;
                }
                faces.push(f);
            }
            solids.push(crate::brep::Solid::new((f_base..faces.len()).collect()));
        }
        crate::Part::new(faces, edges, solids)
    }

    #[test]
    fn crossing_trapezoids_count_the_overlap_once() {
        let trap = |a, b| flat_prism_part(&[[0., 0.], [1., 0.], [1., a], [0., b]], 0., 1.);
        let part = compound([trap(2., 1.), trap(1., 2.)]);
        let solid = Classifier::new(&part);
        let (min, max) = ([0.; 3], [1., 3., 1.]);
        let tool = box_part(min, max);
        // Integral of max(1 + x, 2 - x), switching at x = 1/2.
        for probe in [
            Probe::Box(Bounds { min, max }),
            Probe::Prism(box_prism(min, max)),
            Probe::Solid(RayCaster::for_solid(&tool, 0)),
        ] {
            assert_shared(&solid, &probe, 1.75, 1e-12, "trapezoids");
            assert!(!fills_at_most(&solid, &probe, 0.5));
        }
    }

    #[test]
    fn overlapping_bars_fill_the_box_including_a_probe_clear_of_every_face() {
        let bar = |x| box_part([x, 0., 0.], [x + 12., 25., 6.]);
        let part = compound([bar(0.), bar(4.)]);
        let solid = Classifier::new(&part);
        let full = Probe::Box(Bounds {
            min: [0.; 3],
            max: [16., 25., 6.],
        });
        assert_eq!(common_volume(&solid, &full), Some(2400.));
        assert!(!fills_at_most(&solid, &full, 0.5));
        assert_eq!(solid.classify([8., 10., 3.]), State::In);
        let inside = Probe::Box(Bounds {
            min: [7., 9., 2.],
            max: [9., 11., 4.],
        });
        assert_eq!(common_volume(&solid, &inside), Some(8.));
    }

    #[test]
    fn separation_requires_a_gap_even_at_a_single_shared_point() {
        let contact = |a: crate::Part, b: crate::Part| {
            let region = Bounds {
                min: [-20.; 3],
                max: [20.; 3],
            };
            let (a, b) = (Classifier::new(&a), Classifier::new(&b));
            assert!(!apart(&a, &b, &region));
            assert!(!apart(&b, &a, &region));
        };
        for min in [[1., 0., 0.], [1., 1., 0.], [1.; 3], [0.25; 3]] {
            // Face, edge, point, and a box wholly inside the first.
            contact(
                box_part([0.; 3], [1.; 3]),
                box_part(min, geom::add(min, [0.5; 3])),
            );
        }
        // Tangency away from the ball's seam. Its edge alone would
        // leave a gap between the sphere and the plane.
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seam_ball.step");
        let ball = crate::step::read_step_file(&path).unwrap();
        let Surface::Sphere { frame, radius } = ball.faces[0].surface else {
            unreachable!()
        };
        let p = geom::add(frame.origin, [radius, 0., 0.]);
        contact(
            ball,
            box_part(geom::sub(p, [0., 1., 1.]), geom::add(p, [1.; 3])),
        );
    }

    #[test]
    fn separate_many_sided_prisms_with_overlapping_boxes_count_individually() {
        let prism = |shift| {
            let xy: Vec<_> = polygon_ring(20, [shift; 2], 1., PI / 20.)
                .into_iter()
                .map(|[x, y, _]| [x, y])
                .collect();
            flat_prism_part(&xy, 0., 2.)
        };
        let probe = Probe::Box(Bounds {
            min: [-2.; 3],
            max: [4.; 3],
        });
        let part = compound([prism(0.), prism(1.6)]);
        // Four times the area of twenty triangles with unit legs.
        assert_shared(
            &Classifier::new(&part),
            &probe,
            40. * (TAU / 20.).sin(),
            1e-12,
            "prisms",
        );
        // Same plane count, but now they intersect. No sum is safe.
        let part = compound([prism(0.), prism(1.)]);
        let solid = Classifier::new(&part);
        assert_eq!(common_volume(&solid, &probe), None);
        assert!(!fills_at_most(&solid, &probe, 1.));
    }

    #[test]
    fn separate_curved_solids_count_their_whole_volume_inside_a_box() {
        let probe = Probe::Box(Bounds {
            min: [-20.; 3],
            max: [20.; 3],
        });
        let shifted = cylinder_part(1., 0., 2.)
            .transformed(&[[1., 0., 0., 1.6], [0., 1., 0., 1.6], [0., 0., 1., 0.]])
            .unwrap();
        let pair = compound([cylinder_part(1., 0., 2.), shifted]);
        assert_shared(&Classifier::new(&pair), &probe, 4. * PI, 1e-14, "cylinders");

        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seam_ball.step");
        let ball = crate::step::read_step_file(&path).unwrap();
        let part = compound([ball, box_part([2.; 3], [4.; 3])]);
        let volume = 4. / 3. * PI * 4.394143392056794_f64.powi(3) + 8.;
        assert_shared(
            &Classifier::new(&part),
            &probe,
            volume,
            1e-14,
            "ball beside box",
        );
    }

    #[test]
    fn cylinder_ends_count_but_intersecting_curved_faces_refuse() {
        let part = compound([
            cylinder_part(1., -2., 4.),
            box_part([-2., -2., 0.], [2., 2., 2.]),
        ]);
        let probe = Probe::Box(Bounds {
            min: [-2., -2., -2.],
            max: [2., 2., 4.],
        });
        let got = common_volume(&Classifier::new(&part), &probe).unwrap();
        assert!((got - (32. + 4. * PI)).abs() < 1e-6, "{got}");

        // Two perpendicular unit cylinders share 16/3. A missed silhouette
        // used to lose a whole arm, even for a box enclosing both cylinders.
        let along_x = [[0., 0., 1., 0.], [0., 1., 0., 0.], [-1., 0., 0., 0.]];
        let z = cylinder_part(1., -3., 3.);
        let x = z.transformed(&along_x).unwrap();
        let crossed = compound([x, z]);
        let solid = Classifier::new(&crossed);
        for r in [4., 2., 1.] {
            let probe = Probe::Box(Bounds {
                min: [-r; 3],
                max: [r; 3],
            });
            assert_eq!(common_volume(&solid, &probe), None);
            assert!(!fills_at_most(&solid, &probe, 1.0));
        }
    }

    fn polygon_prism_probe(sides: usize, shift: [f64; 2], radius: f64, straight: bool) -> Prism {
        let pts = polygon_ring(sides, shift, radius, 0.0);
        let mut loop_edges: Vec<PrismEdge> = (0..sides)
            .map(|i| PrismEdge {
                points: vec![pts[i], pts[(i + 1) % sides]],
                straight: true,
            })
            .collect();
        loop_edges[0].straight = straight;
        Prism {
            axis: 2,
            lo: 0.5,
            hi: 19.5,
            loops: vec![loop_edges],
        }
    }

    #[test]
    fn plane_breaks_visit_only_pairs_live_at_each_slice_and_keep_exact_points() {
        let part = tiered_polygons(32);
        let solid = Classifier::new(&part);
        let prism = polygon_prism_probe(30, [6.0, 2.5], 7.0, true);
        let region = overlap(&solid.rays().bounds(), &prism.bounds()).unwrap();
        let mine = Side::of_solid(solid.rays(), &region, None, &[]).with_extents();
        let theirs = Side::of_prism(&prism).with_extents();
        let z = [0.0, 0.0, 1.0];
        let pairs = live_pairs(&mine, &theirs, z, (0.5, 19.5));
        let all_pairs: Vec<PlanePair> = (0..mine.planes.len())
            .flat_map(|i| {
                (0..theirs.planes.len()).map(move |j| (i, j, f64::NEG_INFINITY, f64::INFINITY))
            })
            .collect();
        for h in [0.5, 2.3, 4.3 - 1e-7, 4.3, 5.5 + 1e-7, 12.7, 19.5] {
            let all = plane_breaks_in(&mine, &theirs, z, h, Some(&all_pairs));
            let live = plane_breaks_in(&mine, &theirs, z, h, Some(&pairs));
            assert_eq!(live, all, "slice h = {h}");
        }

        let probe = Probe::Prism(prism);
        THREE_PLANES.set(0);
        let got = common_volume(&solid, &probe).unwrap();
        let calls = THREE_PLANES.get();
        assert!(got > 0.0 && got < probe_volume(&probe).unwrap());
        assert!(calls < 20_000, "three_planes calls = {calls}");

        let curved_probe = Probe::Prism(polygon_prism_probe(30, [6.0, 2.5], 7.0, false));
        THREE_PLANES.set(0);
        let curved_vol = common_volume(&solid, &curved_probe).unwrap();
        assert!((curved_vol - got).abs() <= 1e-4 * got);
        assert!(THREE_PLANES.get() > 60_000);
    }

    #[test]
    fn a_sliver_where_a_probe_face_cuts_a_curved_face_is_measured() {
        // Box(30, 30, 20) - Cylinder(5, 20): x, y in [-15, 15], z in [-10, 10], bored along z.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_bored_box.step");
        let part = crate::read_step_file(&path).unwrap();
        let solid = Classifier::new(&part);
        // A box reaching y = b just under the bore's top, across |x| <= c, where the bore takes
        // in all of y in [3, b], and on by e past -c: the material is the sliver between the
        // bore and the box's face y = b over x in [-c - e, -c], narrower than the Gauss points
        // across the box come to its side. Lines run along y, so the sliver ends where the face
        // y = b cuts the bore, an x no edge marks (before, the probe read as empty).
        let (b, e) = (4.98f64, 0.02);
        let c = (25.0 - b * b).sqrt();
        let probe = Probe::Box(Bounds {
            min: [-c - e, 3.0, -10.0],
            max: [c, b, 10.0],
        });
        let primitive = |x: f64| 0.5 * (x * (25.0 - x * x).sqrt() + 25.0 * (x / 5.0).asin());
        let want = 20.0 * (b * e - (primitive(-c) - primitive(-c - e)));
        let got = common_volume(&solid, &probe).unwrap();
        assert!(want > 0.0);
        assert!((got - want).abs() <= 1e-6 * want, "{got} vs {want}");
    }

    #[test]
    fn fills_at_most_answers_as_the_whole_volume_does() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_bored_box.step");
        let part = crate::read_step_file(&path).unwrap();
        let solid = Classifier::new(&part);
        let boxed = |min: V3, max: V3| Probe::Box(Bounds { min, max });
        let probes = [
            // In the bore (empty), in the wall (full), across the bore's side, the sliver above,
            // across the whole part and beyond it.
            boxed([-2.0, -2.0, -10.0], [2.0, 2.0, 10.0]),
            boxed([10.0, 10.0, -5.0], [14.0, 14.0, 5.0]),
            boxed([-8.0, -1.0, -10.0], [0.0, 1.0, 10.0]),
            boxed([-4.0, 3.0, -10.0], [4.0, 4.98, 10.0]),
            boxed([-20.0, -20.0, -12.0], [20.0, 20.0, 12.0]),
            boxed([20.0, 20.0, 20.0], [21.0, 21.0, 21.0]),
        ];
        for probe in &probes {
            let whole = probe_volume(probe).unwrap();
            let fraction = common_volume(&solid, probe).unwrap() / whole;
            for limit in [0.0, 1e-9, 0.5 * fraction, fraction, 0.5, 1.0 - 1e-9, 1.0] {
                assert_eq!(
                    fills_at_most(&solid, probe, limit),
                    fraction <= limit,
                    "fraction {fraction}, limit {limit}"
                );
            }
        }
    }

    #[test]
    fn a_material_prefix_can_reject_without_waiting_to_find_air() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/two_solids.step");
        let part = crate::read_step_file(&path).unwrap();
        assert_eq!(part.solids.len(), 2);
        let boxes = [0, 1].map(|i| RayCaster::for_solid(&part, i).bounds());
        let axis = (0..3)
            .find(|&a| boxes[0].max[a] < boxes[1].min[a] || boxes[1].max[a] < boxes[0].min[a])
            .expect("separate solids along a coordinate axis");
        let (first, last) = if boxes[0].min[axis] < boxes[1].min[axis] {
            (boxes[0], boxes[1])
        } else {
            (boxes[1], boxes[0])
        };
        let mut bounds = Bounds::empty();
        for a in 0..3 {
            if a == axis {
                bounds.min[a] = first.centre()[a];
                bounds.max[a] = last.centre()[a];
            } else {
                let lo = first.min[a].max(last.min[a]);
                let hi = first.max[a].min(last.max[a]);
                assert!(lo < hi);
                // A narrow column through material, away from the central bores.
                bounds.min[a] = lo + 0.70 * (hi - lo);
                bounds.max[a] = lo + 0.72 * (hi - lo);
            }
        }
        let probe = Probe::Box(bounds);
        let solid = Classifier::new(&part);
        let Some(([material, air], short)) = shared(&solid, &probe, COORD_FLOOR, &|[m, _]| m > 0.0)
        else {
            panic!("the first material slab must be answerable");
        };
        assert!(short && material > 0.0 && air == 0.0);
        SHARED_LINES.set(0);
        let fraction = common_volume(&solid, &probe).unwrap() / probe_volume(&probe).unwrap();
        let full_queries = SHARED_LINES.get();
        assert!(fraction > 1e-9 && fraction < 1.0);
        SHARED_LINES.set(0);
        assert!(!fills_at_most(&solid, &probe, 1e-9));
        assert!(SHARED_LINES.get() < full_queries);
        for limit in [
            0.0,
            fraction / 2.0,
            fraction,
            fraction.next_up(),
            1.0,
            f64::NAN,
        ] {
            assert_eq!(fills_at_most(&solid, &probe, limit), fraction <= limit);
        }

        // An unknown crossing in the later solid must still prevent acceptance,
        // even though the known material prefix can settle an earlier rejection.
        // The face the probe's integration lines cross first: they run along its middle side.
        let ray_axis = slice_axes(geom::sub(bounds.max, bounds.min))[2];
        let mut origin = bounds.centre();
        origin[axis] = last.min[axis] + 0.25 * (last.max[axis] - last.min[axis]);
        origin[ray_axis] = last.max[ray_axis] + 1.0;
        let direction = [0, 1, 2].map(|a| if a == ray_axis { -1.0 } else { 0.0 });
        let face = solid
            .rays()
            .hits(origin, direction, last.diagonal() + 2.0)
            .unwrap()[0]
            .face;
        let mut unresolved_part = crate::read_step_file(&path).unwrap();
        unresolved_part.faces[face].surface = Surface::Other { kind: "TEST" };
        let unresolved = Classifier::new(&unresolved_part);
        assert!(
            shared(&unresolved, &probe, COORD_FLOOR, &|[m, _]| m > 0.0)
                .is_some_and(|([m, a], short)| short && m > 0.0 && a == 0.0)
        );
        assert_eq!(common_volume(&unresolved, &probe), None);
        for limit in [1e-9, fraction, 1.0] {
            assert!(!fills_at_most(&unresolved, &probe, limit));
        }
    }

    #[test]
    fn a_full_inset_prefix_keeps_the_original_full_volume_convention() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_bored_box.step");
        let part = crate::read_step_file(&path).unwrap();
        let solid = Classifier::new(&part);
        // This box is outside the radius-five bore but overlaps its face box.
        // The bore's x extreme splits a wholly material probe into two slabs.
        let probe = Probe::Box(Bounds {
            min: [4.0, 4.0, 1.0],
            max: [6.0, 4.2, 1.1],
        });
        let ([material, air], short) =
            shared(&solid, &probe, COORD_FLOOR, &|[m, _]| m > 0.0).unwrap();
        assert!(short && material > 0.0 && air == 0.0);
        let whole = probe_volume(&probe).unwrap();
        assert_eq!(common_volume(&solid, &probe), Some(whole));
        // Ray parameters are measured from outside the solid. Their subtraction
        // rounds this short axial span below the box's own length: the exact pass
        // alone would wrongly accept its fraction as an upper limit on fullness.
        let measured = shared(&solid, &probe, 0.0, &|_| false).unwrap().0[0] / whole;
        assert!(measured > 0.0 && measured < 1.0, "{measured}");
        assert!(!fills_at_most(&solid, &probe, measured));
        assert!(!fills_at_most(&solid, &probe, 1.0f64.next_down()));
        assert!(fills_at_most(&solid, &probe, 1.0));
    }

    #[test]
    fn a_rotated_prism_probe_is_sliced_along_its_run() {
        // tools/make_rotated_through_cut_fixtures.py: a 19-sided through-cut, axis-aligned and
        // under a generic rigid motion, each with the prism the through-cut proof probes it
        // with.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rotated_through_cut");
        let read = |name: &str| crate::read_step_file(&dir.join(name)).unwrap();
        // The fixture script's rigid motion: its columns carry the part's x, y and z.
        let (s, c) = 0.37f64.sin_cos();
        let moved_axes = [[c, s * s, -s * c], [0.0, c, s], [s, -s * c, c * c]];
        let moved_origin = [123.456, -78.9, 41.3];
        let mut runs = Vec::new();
        let mut partial = Vec::new();
        for pose in ["base", "moved"] {
            let part = read(&format!("through_cut_19_{pose}.step.gz"));
            let tool = read(&format!("through_cut_19_{pose}_tool.step.gz"));
            let solid = Classifier::new(&part);
            let probe = Probe::Solid(RayCaster::for_solid(&tool, 0));
            SHARED_LINES.set(0);
            let at_most = fills_at_most(&solid, &probe, 1e-9);
            let lines = SHARED_LINES.get();
            runs.push((at_most, common_volume(&solid, &probe), lines));
            // The tool's section swept over z in [-5, 5] of the part's own frame, so half its
            // length lies below the block: moved off the hole's axis by (3, 0), into material
            // and hole alike, and by (4, 4), past the block's sides at x = 5 and y = 5.
            let [ax, ay, az] = if pose == "base" {
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            } else {
                moved_axes
            };
            let origin = if pose == "base" {
                [0.0; 3]
            } else {
                moved_origin
            };
            let local_z = |p: V3| geom::dot(geom::sub(p, origin), az);
            let cap = (0..tool.faces.len())
                .filter(|&f| {
                    matches!(tool.faces[f].surface, Surface::Plane { frame }
                        if (geom::dot(frame.z, az).abs() - 1.0).abs() < 1e-9)
                })
                .min_by(|&a, &b| {
                    let z = |f: usize| local_z(tool.edges[tool.face_edges(f)[0]].start);
                    z(a).total_cmp(&z(b))
                })
                .unwrap();
            let cap_z = local_z(tool.edges[tool.face_edges(cap)[0]].start);
            for (u, v) in [(3.0, 0.0), (4.0, 4.0)] {
                let offset = geom::add(
                    geom::add(geom::scale(ax, u), geom::scale(ay, v)),
                    geom::scale(az, -5.0 - cap_z),
                );
                let swept =
                    crate::sweep::extrude_face(&tool, cap, offset, geom::scale(az, 10.0)).unwrap();
                let probe = Probe::Solid(RayCaster::for_solid(&swept, 0));
                partial.push((
                    common_volume(&solid, &probe).unwrap(),
                    probe_volume(&probe).unwrap(),
                ));
            }
        }
        // Both poses measure the same partial volumes: exact for planar faces up to rounding,
        // so within 1e-9 of the probe's volume.
        for (base, moved) in partial[..2].iter().zip(&partial[2..]) {
            assert!(base.0 > 0.0 && base.0 < 0.75 * base.1, "{partial:?}");
            assert!((base.0 - moved.0).abs() <= 1e-9 * base.1, "{partial:?}");
        }
        let [(base_at_most, base_volume, base), (at_most, volume, moved)] = runs[..] else {
            unreachable!()
        };
        assert!(base_at_most && at_most, "{runs:?}");
        assert_eq!((base_volume, volume), (Some(0.0), Some(0.0)));
        // Before, the moved part took 158 times the base part's lines.
        assert!(moved <= 4 * base, "{runs:?}");
    }

    #[test]
    fn faces_only_a_planar_probes_box_meets_neither_change_nor_cost_its_volume() {
        // tools/make_inclined_pocket_fixtures.py: a 19-sided blind pocket normal to a 15°
        // facet, and the same part with bores whose walls stay 1.25 mm or more below the
        // pocket's floor. The axis-aligned box of a thin slab under that floor reaches them.
        let (s, c) = 15f64.to_radians().sin_cos();
        let n = [0.0, -s, c];
        let mut lines = Vec::new();
        for file in [
            "inclined_polygon_pocket.step.gz",
            "inclined_polygon_pocket_bores_below.step.gz",
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/inclined_pocket")
                .join(file);
            let part = crate::read_step_file(&path).unwrap();
            let solid = Classifier::new(&part);
            let floor = (0..part.faces.len())
                .find(|&f| {
                    let face = &part.faces[f];
                    face.loops.len() == 1
                        && face.loops[0].edges.len() == 19
                        && matches!(face.surface, Surface::Plane { frame }
                            if (geom::dot(frame.z, n).abs() - 1.0).abs() < 1e-9)
                })
                .expect(file);
            // The pocket, a slab over its mouth and a slab under its floor, as the section
            // recess proof probes them.
            let t = 9e-4;
            let probes = [(0.0, 6.0, 0.0), (6.0, t, 0.0), (-t, t, 1.0)];
            let mut counts = Vec::new();
            for (from, along, expected) in probes {
                let swept = crate::sweep::extrude_face(
                    &part,
                    floor,
                    geom::scale(n, from),
                    geom::scale(n, along),
                )
                .unwrap();
                let probe = Probe::Solid(RayCaster::for_solid(&swept, 0));
                SHARED_LINES.set(0);
                let fraction =
                    common_volume(&solid, &probe).unwrap() / probe_volume(&probe).unwrap();
                counts.push(SHARED_LINES.get());
                assert_eq!(fraction, expected, "{file} {from}");
            }
            lines.push(counts);
        }
        // The bores lie outside every probe: the bored part may take at most twice the lines
        // of the part without them (it took over eleven times as many before).
        for (control, bored) in lines[0].iter().zip(&lines[1]) {
            assert!(*bored <= 2 * control, "{lines:?}");
        }
    }

    fn window_plate(dx: f64, slot: [f64; 4], holes: &[(f64, f64, Option<f64>)]) -> crate::Part {
        use crate::brep::Loop;
        let mut edges = Vec::new();
        let mut loops = Vec::new();
        let rectangle = |edges: &mut Vec<Edge>, x0, y0, x1, y1| {
            let points = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| [dx + x, y, 0.]);
            let base = edges.len();
            for i in 0..4 {
                let j = (i + 1) % 4;
                edges.push(line_edge(points[i], points[j], (base + i, base + j)));
            }
            Loop::new((base..base + 4).map(|e| (e, true)).collect())
        };
        loops.push(rectangle(&mut edges, 0., -10., 40., 25.));
        let [left, bottom, right, top] = slot;
        loops.push(rectangle(&mut edges, left, top, right, bottom));
        for &(x, y, seam) in holes {
            if let Some(angle) = seam {
                let (s, c) = angle.sin_cos();
                let frame = Frame::new([dx + x, y, 0.], [c, s, 0.], [-s, c, 0.], [0., 0., 1.]);
                let curve = Curve::Circle { frame, radius: 2. };
                let start = curve.value(0.);
                let samples = crate::sampling::sample_edge(&curve, start, start, true, true);
                let e = edges.len();
                edges.push(Edge::new(curve, start, start, (e, e), true, samples));
                loops.push(Loop::new(vec![(e, false)]));
            } else {
                loops.push(rectangle(&mut edges, x - 2., y + 2., x + 2., y - 2.));
            }
        }
        let axes = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        extruded_sheet(axes, edges, loops, [0., 0., 2.])
    }

    fn window_probes(dx: f64) -> [Probe<'static>; 2] {
        let (min, max) = ([dx + 10., 5., -0.000004], [dx + 30., 10., 2.000004]);
        [
            Probe::Box(Bounds { min, max }),
            Probe::Prism(box_prism(min, max)),
        ]
    }

    // Successful passes for common_volume and fills_at_most respectively.
    // Nonzero volumes keep the original summation. Prisms always use it.
    #[track_caller]
    fn check_window(
        c: &Classifier<'_>,
        probe: &Probe<'_>,
        exact: f64,
        box_passes: [usize; 2],
    ) -> (f64, usize) {
        let run = || {
            PLATE_ANSWERS.set(0);
            let volume = common_volume(c, probe);
            let full = PLATE_ANSWERS.replace(0);
            SHARED_LINES.set(0);
            let empty = fills_at_most(c, probe, 1e-9);
            (
                (volume, empty),
                [full, PLATE_ANSWERS.get()],
                SHARED_LINES.get(),
            )
        };
        let (answer, passes, lines) = run();
        PLATE_DISABLED.set(true);
        let (original, disabled, _) = run();
        PLATE_DISABLED.set(false);
        assert_eq!(disabled, [0, 0]);
        assert_eq!(answer, original);
        let (volume, empty) = (answer.0.unwrap(), answer.1);
        if exact == 0. {
            assert_eq!(volume, 0.);
        } else {
            assert!((volume - exact).abs() < 1e-12, "{volume} vs {exact}");
        }
        assert_eq!(empty, exact == 0.);
        assert_eq!(
            passes,
            if matches!(probe, Probe::Box(_)) {
                box_passes
            } else {
                [0, 0]
            }
        );
        assert!(lines > 0);
        (volume, lines)
    }

    #[test]
    fn stray_wall_trims_outside_the_window_refuse_plate_panels_721() {
        // The slot's lower wall is at y = 5.01 but all four trims stray
        // to y = 4.99. Supply the trim boxes explicitly: face_bounds
        // would normally project the strays back onto the plane.
        let mut part = window_plate(0., [5., 4.99, 35., 11.], &[]);
        let faces = part.solids[0].faces.clone();
        let boxes: Vec<_> = faces.iter().map(|&f| part.face_bounds(f)).collect();
        let wall = faces
            .iter()
            .find_map(|&f| {
                if let Surface::Plane { frame } = &mut part.faces[f].surface
                    && frame.z[1].abs() == 1.
                    && frame.origin[1] == 4.99
                {
                    frame.origin[1] = 5.01;
                    return Some(f);
                }
                None
            })
            .unwrap();
        let part = crate::Part::new(part.faces, part.edges, part.solids);
        let c = Classifier::with_face_boxes(&part, faces, boxes);
        let [probe, _] = window_probes(0.);
        let b = probe.bounds();
        assert!(
            part.edge_deviation(wall)
                .iter()
                .any(|&(_, d)| d > c.rays().edge_tol)
        );
        assert!(c.rays().face_boxes[wall].max[1] < b.min[1] - c.rays().edge_tol);
        for inset in [0., COORD_FLOOR] {
            assert!(plate_panels(&c, &b, inset, Some(&|_| true)).is_none());
        }
        // The original rays run along Y and still meet the wall. Its
        // 0.01 mm intrusion spans 20 mm of width and 2 mm of depth.
        check_window(&c, &probe, 0.4, [0, 0]);
    }

    #[test]
    fn distant_seams_and_shifted_square_holes_do_not_split_window_probes_721() {
        for square in [false, true] {
            for shift in [false, true] {
                let holes = (0..6)
                    .map(|i| {
                        let spacing = if shift && square { 5.3 } else { 5. };
                        let x = 7. + spacing * f64::from(i);
                        let angle = if shift { 0.37 * f64::from(i) } else { 0. };
                        (x, 15., (!square).then_some(angle))
                    })
                    .collect::<Vec<_>>();
                let part = window_plate(0., [10., 5., 30., 10.], &holes);
                let c = Classifier::for_solid(&part, 0);
                let [window, _] = window_probes(0.);
                let (_, lines) = check_window(&c, &window, 0., [1, 1]);
                assert_eq!(lines, 1);

                // Shift the box one mm past the left wall of the opening.
                let [moved, _] = window_probes(-1.);
                let (volume, lines) = check_window(&c, &moved, 10., [0, 2]);
                assert_eq!(lines, 2);
                let fraction = volume / probe_volume(&moved).unwrap();
                assert!(fills_at_most(&c, &moved, fraction));
                assert!(!fills_at_most(&c, &moved, fraction.next_down()));
            }
        }
    }

    // Both Gauss samples of an unsplit panel graze holes on both sides
    // of the window. Even crossing parity is no guard.
    #[test]
    fn distant_paired_grazes_do_not_invert_a_window_721() {
        for dx in [0., 1e12] {
            for seam in [Some(PI / 2.), None] {
                let holes = [-1., 1.]
                    .into_iter()
                    .flat_map(|sign| [0., 15.].map(|y| (18. + sign * 10. / 3f64.sqrt(), y, seam)))
                    .collect::<Vec<_>>();
                let part = window_plate(dx, [5., 6., 35., 9.], &holes);
                let c = Classifier::for_solid(&part, 0);
                for probe in window_probes(dx) {
                    check_window(&c, &probe, 80., [0, 2]);
                }
            }
        }
    }

    #[test]
    fn distant_paired_grazes_on_inset_samples_leave_a_window_empty_721() {
        let holes = [-1., 1.]
            .into_iter()
            .flat_map(|sign| {
                [0., 15.].map(|y| (18. + sign * (10. - 1e-6) / 3f64.sqrt(), y, Some(PI / 2.)))
            })
            .collect::<Vec<_>>();
        let part = window_plate(0., [5., 4., 35., 11.], &holes);
        let c = Classifier::for_solid(&part, 0);
        for probe in window_probes(0.) {
            check_window(&c, &probe, 0., [1, 1]);
        }
    }

    #[test]
    fn inset_wedge_keeps_the_break_at_the_distant_vertex_721() {
        let part = flat_prism_part(
            &[
                [10., -5.],
                [20., -6.],
                [30., -5.],
                [30., 5.],
                [10., 5.0000012],
            ],
            0.,
            2.,
        );
        let c = Classifier::for_solid(&part, 0);
        for probe in window_probes(0.) {
            check_window(&c, &probe, 0.000024, [0, 0]);
        }
    }

    fn box_part(min: V3, max: V3) -> crate::Part {
        let z = min[2];
        let pts = [
            [min[0], min[1], z],
            [max[0], min[1], z],
            [max[0], max[1], z],
            [min[0], max[1], z],
        ];
        let edges = (0..4)
            .map(|i| line_edge(pts[i], pts[(i + 1) % 4], (i, (i + 1) % 4)))
            .collect();
        let lp = crate::brep::Loop::new((0..4).map(|i| (i, true)).collect());
        let frame = Frame::new(
            [0.0, 0.0, z],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        );
        let sheet = crate::Part::new(
            vec![crate::brep::Face::new(Surface::Plane { frame }, vec![lp])],
            edges,
            vec![],
        );
        let part = crate::sweep::extrude_face(&sheet, 0, [0.0; 3], [0.0, 0.0, max[2] - z]).unwrap();
        assert!(part.solid_is_geometrically_valid(0));
        part
    }

    fn drilled_plate(min: V3, max: V3, bores: &[(f64, f64, f64, f64)]) -> crate::Part {
        use crate::brep::Loop;
        let base = box_part(min, max);
        let mut face = base.faces[0].clone();
        let mut edges = base.edges[..4].to_vec();
        for &(x, y, radius, angle) in bores {
            let (s, c) = angle.sin_cos();
            let frame = Frame::new([x, y, min[2]], [c, s, 0.], [-s, c, 0.], [0., 0., 1.]);
            let curve = Curve::Circle { frame, radius };
            let p = geom::add(frame.origin, geom::scale(frame.x, radius));
            let samples = crate::sampling::sample_edge(&curve, p, p, true, true);
            let i = edges.len();
            edges.push(Edge::new(curve, p, p, (i, i), true, samples));
            // The base cap faces down, so a hole walks counterclockwise.
            face.loops.push(Loop::new(vec![(i, true)]));
        }
        let sheet = crate::Part::new(vec![face], edges, vec![]);
        let plate =
            crate::sweep::extrude_face(&sheet, 0, [0.; 3], [0., 0., max[2] - min[2]]).unwrap();
        assert!(plate.solid_is_geometrically_valid(0));
        plate
    }

    fn without_floor_culling(solid: &Classifier<'_>, probe: &Probe<'_>) -> Option<f64> {
        NO_FLOOR_CULLING.set(true);
        let v = common_volume(solid, probe);
        NO_FLOOR_CULLING.set(false);
        v
    }

    #[test]
    fn floor_probe_keeps_the_tip_between_a_box_and_a_seamed_bore() {
        let plate = seam_walls(drilled_plate(
            [-10., -30., 0.],
            [50., 80., 2.],
            &[
                (18., -6.2, 20., PI / 129.),
                (18., 50., 20., 39. * PI / 129.),
            ],
        ));
        let solid = Classifier::for_solid(&plate, 0);
        let b = Bounds {
            min: [10., 5., -0.000004],
            max: [30., 10., 2.000004],
        };
        // Twice the integral of 16.2 - sqrt(400 - x²) up to x = 12,
        // starting where the bore crosses the box's upper side.
        let exact = 0.05396116729355;
        for probe in [Probe::Box(b), Probe::Prism(box_prism(b.min, b.max))] {
            let v = common_volume(&solid, &probe).unwrap();
            assert!((v - exact).abs() < 1e-8, "{v}");
            assert!(!fills_at_most(&solid, &probe, 1e-9));
        }
        let tool = box_part(b.min, b.max);
        let probe = Probe::Solid(RayCaster::for_solid(&tool, 0));
        BORE_CONTACTS.set(0);
        REMOTE_SETS.set(0);
        let v = common_volume(&solid, &probe).unwrap();
        assert!(BORE_CONTACTS.get() > 0);
        assert_eq!(REMOTE_SETS.get(), 0);
        assert!((v - exact).abs() < 1e-8, "{v}");
        assert!(!fills_at_most(&solid, &probe, 1e-9));
    }

    #[test]
    fn floor_probe_keeps_a_seamless_hole_in_a_tilted_slice() {
        let a = std::f64::consts::FRAC_1_SQRT_2;
        let tilt = [[1., 0., 0., 0.], [0., a, -a, 0.], [0., a, a, 0.]];
        let plate = drilled_plate([-15., -15., -1.], [15., 15., 1.], &[(0., 0., 5., 0.)])
            .transformed(&tilt)
            .unwrap();
        let block = box_part([-20., -20., -5.], [20., 20., 0.])
            .transformed(&tilt)
            .unwrap();
        let solid = Classifier::for_solid(&block, 0);
        let probe = Probe::Solid(RayCaster::for_solid(&plate, 0));
        let v = common_volume(&solid, &probe).unwrap();
        assert!((v - (900. - 25. * PI)).abs() < 1e-7, "{v}");
        assert!(fills_at_most(&solid, &probe, 0.51));
        assert!(!fills_at_most(&solid, &probe, 0.49));
    }

    #[test]
    fn floor_probe_keeps_the_oblique_cut_at_a_cylinder_end() {
        let tip = cylinder_part(1., 0., 10.)
            .transformed(&[[0.6, 0., 0.8, 0.], [0., 1., 0., 0.], [-0.8, 0., 0.6, 0.]])
            .unwrap();
        let block = box_part([8.58, -5., -5.], [12., 5., 10.]);
        let v = common_volume(
            &Classifier::for_solid(&block, 0),
            &Probe::Solid(RayCaster::for_solid(&tip, 0)),
        )
        .unwrap();
        // Integral of the unit disk chord times the remaining axial length.
        assert!((v - 0.00011434426883224).abs() < 1e-10, "{v}");
    }

    #[test]
    fn floor_probe_counts_both_uses_of_a_slit_on_the_cap() {
        let mut tool = flat_prism_part(
            &[[0., 0.], [10., 0.], [10., 12.], [5., 12.], [0., 12.]],
            0.,
            20.,
        );
        let slit = tool.edges.len();
        tool.edges
            .push(line_edge([5., 12., 0.], [5., 6., 0.], (3, 10)));
        let walk = &mut tool.faces[0].loops[0].edges;
        let at = walk.iter().position(|&e| e == (2, false)).unwrap();
        walk.splice(at..at, [(slit, true), (slit, false)]);
        let tool = crate::Part::new(tool.faces, tool.edges, tool.solids);
        // Check this cap alone: the intact opposite cap would mask a
        // parity error when checking the projection of the whole probe.
        let cap = RayCaster::for_faces(&tool, vec![0]);
        let frame = Frame::new([2., 8., 0.], [1., 0., 0.], ALONG_Y, [0., 0., 1.]);
        assert!(!clear_of_probe(&cap, frame, 0.1));
        let part = flat_prism_part(
            &[[1., 7.], [3., 7.], [3., 8.], [1.2, 8.], [1.2, 9.], [1., 9.]],
            2.,
            18.,
        );
        let v = common_volume(
            &Classifier::for_solid(&part, 0),
            &Probe::Solid(RayCaster::for_solid(&tool, 0)),
        )
        .unwrap();
        assert!((v - 35.2).abs() < 1e-10, "{v}");
    }

    #[test]
    fn floor_probe_ignores_bore_depths_inside_a_concave_bay() {
        let (s, c) = 13_f64.to_radians().sin_cos();
        let tilt = [[c, 0., s, 0.], [0., 1., 0., 0.], [-s, 0., c, 0.]];
        let tool = flat_prism_part(
            &[
                [-6., -6.],
                [6., -6.],
                [6., 6.],
                [2., 6.],
                [2., -3.],
                [-2., -3.],
                [-2., 6.],
                [-6., 6.],
            ],
            1.,
            9.,
        )
        .transformed(&tilt)
        .unwrap();
        let probe = Probe::Solid(RayCaster::for_solid(&tool, 0));
        let bores = (0..8)
            .map(|i| (0., i as f64 - 2., 0.35, 0.))
            .collect::<Vec<_>>();
        let work = [0., 0.75].map(|step| {
            let mut plate = drilled_plate([-10., -10., 0.], [10., 10., 10.], &bores);
            // Move each lower rim off the base onto its own blind floor.
            for (i, lp) in plate.faces[0].loops.split_off(1).into_iter().enumerate() {
                let rim = &mut plate.edges[lp.edges[0].0];
                let Curve::Circle { frame, .. } = &mut rim.curve else {
                    unreachable!()
                };
                let h = 2. + i as f64 * step;
                frame.origin[2] = h;
                rim.start[2] = h;
                rim.end[2] = h;
                for p in &mut rim.samples {
                    p[2] = h;
                }
                let mut cap = crate::brep::Face::new(Surface::Plane { frame: *frame }, vec![lp]);
                cap.solid = Some(0);
                plate.solids[0].faces.push(plate.faces.len());
                plate.faces.push(cap);
            }
            let plate = seam_walls(plate).transformed(&tilt).unwrap();
            assert!(plate.solid_is_geometrically_valid(0));
            let solid = Classifier::for_solid(&plate, 0);
            SHARED_LINES.set(0);
            REMOTE_SETS.set(0);
            let v = common_volume(&solid, &probe).unwrap();
            assert!(REMOTE_SETS.get() > 0);
            assert!((v - 864.).abs() < 1e-8, "{v}");
            let lines = SHARED_LINES.get();
            assert_eq!(without_floor_culling(&solid, &probe), Some(v));
            lines
        });
        assert!(work[1] <= 2 * work[0], "{work:?}");
    }

    // Sweep a 20 x 10 rectangle with one R2 corner.
    pub(crate) fn rounded_corner_tool() -> crate::Part {
        let axes = ([1., 0., 0.], ALONG_Y, [0., 0., 1.]);
        let points = [
            [-10., -5., 0.],
            [8., -5., 0.],
            [10., -3., 0.],
            [10., 5., 0.],
            [-10., 5., 0.],
        ];
        let mut edges: Vec<_> = (0..5)
            .map(|i| line_edge(points[i], points[(i + 1) % 5], (i, (i + 1) % 5)))
            .collect();
        let arc = Curve::Circle {
            frame: Frame::new([8., -3., 0.], axes.0, axes.1, axes.2),
            radius: 2.,
        };
        let samples = crate::sampling::sample_edge(&arc, points[1], points[2], true, false);
        edges[1] = Edge::new(arc, points[1], points[2], (1, 2), true, samples);
        let lp = crate::brep::Loop::new((0..5).map(|e| (e, true)).collect());
        extruded_sheet(axes, edges, vec![lp], [0., 0., 1.])
    }

    #[test]
    fn floor_probe_skips_empty_slices_beyond_a_tilted_rounded_corner() {
        let tool = rounded_corner_tool();
        // The block covers the half containing that corner at every height.
        let block = box_part([-20., -20., -10.], [20., 0., 10.]);
        let work = [0_f64, 23., 45.].map(|angle| {
            let (s, c) = angle.to_radians().sin_cos();
            let tilt = [[c, 0., s, 0.], [0., 1., 0., 0.], [-s, 0., c, 0.]];
            let part = block.transformed(&tilt).unwrap();
            let moved = tool.transformed(&tilt).unwrap();
            let solid = Classifier::for_solid(&part, 0);
            let probe = Probe::Solid(RayCaster::for_solid(&moved, 0));
            SHARED_LINES.set(0);
            SUPPORTS.set(0);
            let v = common_volume(&solid, &probe).unwrap();
            assert_eq!(SUPPORTS.get() > 0, angle != 0.);
            assert!((v - (96. + PI)).abs() < 1e-7, "{angle}: {v}");
            let lines = SHARED_LINES.get();
            assert_eq!(without_floor_culling(&solid, &probe), Some(v));
            lines
        });
        assert!(work[1] <= 2 * work[0] && work[2] <= 2 * work[0], "{work:?}");
    }

    fn tilted_with_cavity(outer: crate::Part, mut inner: crate::Part) -> crate::Part {
        inner.reverse_faces(&inner.solids[0].faces.clone(), true);
        let mut tool = compound([outer, inner]);
        for f in &mut tool.faces {
            f.solid = Some(0);
        }
        let shell = crate::brep::Solid::new((0..tool.faces.len()).collect());
        crate::Part::new(tool.faces, tool.edges, vec![shell])
            .transformed(&CAVITY_TILT)
            .unwrap()
    }

    const CAVITY_TILT: [[f64; 4]; 3] = [[1., 0., 0., 0.], [0., 0.8, -0.6, 0.], [0., 0.6, 0.8, 0.]];

    fn check_nonfinite_probe(corrupt: impl FnOnce(&mut Surface, &mut Edge)) {
        let outer = cylinder_part(1., -3., 3.);
        let inner = cylinder_part(0.2, -0.4, 0.4)
            .transformed(&[[0.8, 0., 0.6, 0.], [0., 1., 0., 0.], [-0.6, 0., 0.8, 0.]])
            .unwrap();
        let mut tool = tilted_with_cavity(outer, inner);
        // Keep the measurement and its rays clear of the damaged cavity.
        let block = box_part([-0.25, 0.8, 1.25], [0.25, 0.9, 1.75])
            .transformed(&CAVITY_TILT)
            .unwrap();
        let solid = Classifier::for_solid(&block, 0);
        // Exercise support and cache finite face boxes and mass before
        // corruption, so neither an infinite tolerance nor a refused mass
        // can mask which guard declines the damaged probe.
        SUPPORTS.set(0);
        let clean = common_volume(&solid, &Probe::Solid(RayCaster::for_solid(&tool, 0))).unwrap();
        assert!(SUPPORTS.get() > 0);

        let rim = tool.face_edges(5)[0];
        corrupt(&mut tool.faces[5].surface, &mut tool.edges[rim]);
        let p = RayCaster::for_solid(&tool, 0);
        assert!(p.edge_tol.is_finite());
        assert_eq!(probe_support(&p, [0., -0.6, 0.8]), None);
        let probe = Probe::Solid(p);
        let expected = without_floor_culling(&solid, &probe).unwrap();
        assert!(expected > 0.);
        assert_eq!(expected, clean);
        SUPPORTS.set(0);
        assert_eq!(common_volume(&solid, &probe), Some(expected));
        assert_eq!(SUPPORTS.get(), 0);
    }

    #[test]
    fn floor_probe_declines_a_nonfinite_cylinder() {
        check_nonfinite_probe(|wall, _| {
            let Surface::Cylinder { frame, .. } = wall else {
                unreachable!()
            };
            frame.x[0] = f64::NAN;
        });
    }

    #[test]
    fn floor_probe_declines_a_nonfinite_radius() {
        check_nonfinite_probe(|wall, _| {
            let Surface::Cylinder { radius, .. } = wall else {
                unreachable!()
            };
            // Without the guard, max would replace this NaN with the rim radius.
            *radius = f64::NAN;
        });
    }

    #[test]
    fn floor_probe_declines_a_nonfinite_circle_frame() {
        check_nonfinite_probe(|_, rim| {
            let Curve::Circle { frame, .. } = &mut rim.curve else {
                unreachable!()
            };
            // The circle's projected extent uses only its x and y axes.
            frame.z[0] = f64::NAN;
        });
    }

    #[test]
    fn floor_probe_declines_a_nonfinite_axial_endpoint() {
        // The circle still has a finite projection, but its start poisons
        // one axial candidate before the other endpoint can mask it.
        check_nonfinite_probe(|_, rim| rim.start[0] = f64::NAN);
    }

    #[test]
    fn floor_probe_keeps_material_beyond_an_undersized_rim() {
        // The oblique internal cavity makes the integrator slice normal
        // to both axes, across the outer cylinder rather than along it.
        let mut outer = cylinder_part(1., -3., 3.);
        let gap = 0.99 * RayCaster::for_solid(&outer, 0).edge_tol;
        let Surface::Cylinder { radius, .. } = &mut outer.faces[2].surface else {
            unreachable!()
        };
        *radius += gap;
        let inner = cylinder_part(0.2, -0.4, 0.4)
            .transformed(&[[0.8, 0., 0.6, 0.], [0., 1., 0., 0.], [-0.6, 0., 0.8, 0.]])
            .unwrap();
        let tool = tilted_with_cavity(outer, inner);
        let block = box_part([-0.25, 1. + gap * 0.25, -1.], [0.25, 1. + gap * 0.75, 1.])
            .transformed(&CAVITY_TILT)
            .unwrap();
        let solid = Classifier::for_solid(&block, 0);
        let p = RayCaster::for_solid(&tool, 0);
        let (_, hi) = probe_support(&p, [0., 0.8, 0.6]).unwrap();
        assert!(hi >= 1. + gap + p.edge_tol);
        let probe = Probe::Solid(p);
        let expected = without_floor_culling(&solid, &probe).unwrap();
        assert!(expected > 0., "{expected}");
        SUPPORTS.set(0);
        assert_eq!(common_volume(&solid, &probe), Some(expected));
        assert!(SUPPORTS.get() > 0);
    }

    #[test]
    fn floor_probe_keeps_the_cap_band_beyond_the_cylinder() {
        // The wall falls half a tolerance short of both rims. In the
        // matching band outside each rim the caster still accepts a cap
        // crossing. An oblique cavity makes the slices transverse.
        let mut outer = cylinder_part(10., -0.006, 0.006);
        let tol = RayCaster::for_solid(&outer, 0).edge_tol;
        let Surface::Cylinder { radius, .. } = &mut outer.faces[2].surface else {
            unreachable!()
        };
        *radius -= 0.5 * tol;
        let inner = cylinder_part(0.002, -0.004, 0.004)
            .transformed(&[[0.8, 0., 0.6, 0.], [0., 1., 0., 9.997], [-0.6, 0., 0.8, 0.]])
            .unwrap();
        let tool = tilted_with_cavity(outer, inner);
        // The entire block lies 0.6 to 0.7 tolerances above the wall's
        // highest slice, beyond even the full trim circles.
        let block = box_part(
            [-0.002, 10. + 0.1 * tol, -0.00005],
            [0.002, 10. + 0.2 * tol, 0.00005],
        )
        .transformed(&CAVITY_TILT)
        .unwrap();
        let solid = Classifier::for_solid(&block, 0);
        let probe = Probe::Solid(RayCaster::for_solid(&tool, 0));
        let expected = without_floor_culling(&solid, &probe).unwrap();
        assert!(expected > 0., "{expected}");
        SUPPORTS.set(0);
        assert_eq!(common_volume(&solid, &probe), Some(expected));
        assert!(SUPPORTS.get() > 0);
    }

    fn box_prism(min: V3, max: V3) -> Prism {
        let pts = [
            [min[0], min[1], 0.0],
            [max[0], min[1], 0.0],
            [max[0], max[1], 0.0],
            [min[0], max[1], 0.0],
        ];
        let ring = (0..4)
            .map(|i| PrismEdge {
                points: vec![pts[i], pts[(i + 1) % 4]],
                straight: true,
            })
            .collect();
        Prism {
            axis: 2,
            lo: min[2],
            hi: max[2],
            loops: vec![ring],
        }
    }

    fn cylinder_part(radius: f64, z0: f64, z1: f64) -> crate::Part {
        let frame = Frame::new(
            [0.0, 0.0, z0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        );
        let curve = Curve::Circle { frame, radius };
        let seam = [radius, 0.0, z0];
        let samples = crate::sampling::sample_edge(&curve, seam, seam, true, true);
        let edge = Edge::new(curve, seam, seam, (0, 0), true, samples);
        let lp = crate::brep::Loop::new(vec![(0, true)]);
        let sheet = crate::Part::new(
            vec![crate::brep::Face::new(Surface::Plane { frame }, vec![lp])],
            vec![edge],
            vec![],
        );
        let part = crate::sweep::extrude_face(&sheet, 0, [0.0; 3], [0.0, 0.0, z1 - z0]).unwrap();
        assert!(part.solid_is_geometrically_valid(0));
        part
    }

    // The probe covers t in [2, 4]. Its line must still resolve out to t = 16.
    const ALONG_Y: V3 = [0., 1., 0.];

    // Join the swept cylinder's two rim loops with a seam, as on a
    // periodic wall represented by a single rectangular trim.
    fn seamed_wall() -> crate::Part {
        seam_walls(cylinder_part(2., 0., 2.))
    }

    fn seam_walls(mut part: crate::Part) -> crate::Part {
        for wall in &mut part.faces {
            if !matches!(wall.surface, Surface::Cylinder { .. }) {
                continue;
            }
            let [top, bottom] = [0, 1].map(|k| wall.loops[k].edges[0]);
            let [a, b] = [bottom, top].map(|(e, _)| &part.edges[e]);
            let seam = part.edges.len();
            part.edges
                .push(line_edge(a.start, b.start, (a.vertices.0, b.vertices.0)));
            wall.loops = vec![crate::brep::Loop::new(vec![
                bottom,
                (seam, true),
                top,
                (seam, false),
            ])];
        }
        crate::Part::new(part.faces, part.edges, part.solids)
    }

    fn wall_at(x: f64, y: f64) -> crate::Part {
        seamed_wall()
            .transformed(&[[1., 0., 0., x], [0., 1., 0., y], [0., 0., 1., 0.]])
            .unwrap()
    }

    fn probe_box(origin: V3) -> Bounds {
        let [x, y, z] = origin;
        Bounds {
            min: [x - 0.01, y + 2., z - 0.01],
            max: [x + 0.01, y + 4., z + 0.01],
        }
    }

    // Compare the entire result on refusal, including endpoints outside
    // the probe that a blind choice of start parity would discard.
    fn check_refusal(rays: &RayCaster<'_>, origin: V3) {
        let range = rays.ranged_hits(probe_box(origin), ALONG_Y, origin[1], 16.);
        let full = intervals_on(rays, origin, ALONG_Y, 16., None);
        assert_eq!(
            probe_intervals_on(rays, origin, ALONG_Y, 16., None, range.as_ref()),
            full
        );
        assert!(range.is_none_or(|cast| cast(origin).is_none()));
    }

    fn boundary_start(x: f64, z: f64) {
        let part = compound([box_part([-1., -8., 0.5], [1., 5., 1.5]), seamed_wall()]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        for dy in [-0.5 * COORD_FLOOR, 0., 0.5 * COORD_FLOOR] {
            let origin = [x, -10. + dy, z];
            // The distant pair is skippable. The start itself must veto it.
            assert!(
                rays.ranged_hits(probe_box(origin), ALONG_Y, origin[1], 16.)
                    .is_some()
            );
            check_refusal(&rays, origin);
        }
    }

    #[test]
    fn probe_start_on_face() {
        boundary_start(0., 1.)
    }

    #[test]
    fn probe_start_on_edge() {
        boundary_start(1., 1.)
    }

    #[test]
    fn probe_start_on_vertex() {
        boundary_start(1., 1.5)
    }

    #[test]
    fn probe_flush_start_precedes_kept_wall_intersections() {
        let part = compound([
            wall_at(0., 3.),
            box_part([-1., 2., 0.], [1., 7., 2.]),
            wall_at(0., 10.),
        ]);
        let wall = part
            .faces
            .iter()
            .position(|f| matches!(f.surface, Surface::Cylinder { .. }))
            .unwrap();
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        let origin = [0., 0., 1.];
        let range = rays
            .ranged_hits(probe_box(origin), ALONG_Y, 0., 16.)
            .unwrap();
        assert!(range(origin).is_none());
        assert!(part.cache[wall].edge_deviation.get().is_none());
    }

    #[test]
    fn probe_line_skips_pairs_before_or_after_an_inside_start() {
        let part = compound([box_part([-4., -9., 0.], [4., 9., 2.]), seamed_wall()]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        for dir in [ALONG_Y, [0., -1., 0.]] {
            let origin = [0.5, -10. * dir[1], 1.];
            for y in [-8., 6.] {
                let b = Bounds {
                    min: [-1., y, 0.8],
                    max: [1., y + 2., 1.2],
                };
                let range = rays.ranged_hits(b, dir, -10., 20.).unwrap();
                let full = intervals_on(&rays, origin, dir, 20., None).unwrap();
                assert_eq!(full.len(), 2);
                assert_eq!(range(origin).unwrap().len(), 2);
                let reduced =
                    probe_intervals_on(&rays, origin, dir, 20., None, Some(&range)).unwrap();
                let probe = Probe::Box(b).intervals(origin, dir, 20.).unwrap();
                let clip = |spans: &[Span]| {
                    let mut inside = Vec::new();
                    overlap_length(spans, &probe, Some(&mut inside), 0.);
                    inside
                };
                assert_eq!(clip(&full), probe);
                assert_eq!(clip(&reduced), clip(&full));
            }
        }
    }

    #[test]
    fn probe_line_between_two_rows_keeps_local_roots() {
        let at = |y| wall_at(0., y);
        let part = compound([at(-6.), at(0.), at(6.)]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        let b = Bounds {
            min: [-1., -1., 0.8],
            max: [1., 1., 1.2],
        };
        let origin = [0.5, -10., 1.];
        let range = rays.ranged_hits(b, ALONG_Y, -10., 20.).unwrap();
        let full = intervals_on(&rays, origin, ALONG_Y, 20., None).unwrap();
        assert_eq!(full.len(), 3);
        assert_eq!(range(origin).unwrap().len(), 2);
        assert_eq!(
            probe_intervals_on(&rays, origin, ALONG_Y, 20., None, Some(&range)).unwrap(),
            [full[1]]
        );

        // Even two complete cylinders can merge to an odd number of
        // distinct crossings when their roots coincide.
        let part = compound([at(4.), at(8.)]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        assert!(rays.ranged_hits(b, ALONG_Y, -10., 22.).is_none());
    }

    #[test]
    fn probe_line_abstains_at_a_bore_within_tolerance_of_the_end() {
        let origin = [0., -10., 1.];
        let probe = Bounds {
            min: [-0.1, -1., 0.8],
            max: [0.1, 1., 1.2],
        };
        let part = compound([wall_at(0., -3.21), wall_at(0., 3.21)]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        let range = rays.ranged_hits(probe, ALONG_Y, -10., 20.).unwrap();
        assert!(range(origin).unwrap().is_empty());
        assert_eq!(
            intervals_on(&rays, origin, ALONG_Y, 20., None)
                .unwrap()
                .len(),
            2
        );
        let tol = rays.edge_tol;
        for gap in [-0.5 * tol, 0., 0.5 * tol, 2. * tol] {
            // The two outer pairs are clear. The middle bore starts at
            // y = 1 + gap, and its other root is clear of both pairs.
            let part = compound([wall_at(0., -3.21), wall_at(0., 3. + gap), wall_at(0., 7.3)]);
            let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
            let range = rays.ranged_hits(probe, ALONG_Y, -10., 20.).unwrap();
            let full = intervals_on(&rays, origin, ALONG_Y, 20., None).unwrap();
            assert_eq!(full.len(), 3);
            let spans =
                probe_intervals_on(&rays, origin, ALONG_Y, 20., None, Some(&range)).unwrap();
            if gap.abs() <= rays.edge_tol {
                assert!(range(origin).is_none());
                assert_eq!(spans, full);
            } else {
                assert_eq!(range(origin).unwrap().len(), 2);
                assert_eq!(spans, [full[1]]);
            }
        }
    }

    #[test]
    fn probe_fills_on_a_seamed_plate_matches_forced_full_lines() {
        use crate::brep::Loop;
        let axes = ([1., 0., 0.], ALONG_Y, [0., 0., 1.]);
        let corners = [[-5., -5., 0.], [5., -5., 0.], [5., 20., 0.], [-5., 20., 0.]];
        let mut edges: Vec<_> = (0..4)
            .map(|i| line_edge(corners[i], corners[(i + 1) % 4], (i, (i + 1) % 4)))
            .collect();
        let mut loops = vec![Loop::new((0..4).map(|i| (i, true)).collect())];
        for y in [0., 5., 10., 15.] {
            let frame = Frame::new([0., y, 0.], axes.0, axes.1, axes.2);
            let curve = Curve::Circle { frame, radius: 2. };
            let p = [2., y, 0.];
            let samples = crate::sampling::sample_edge(&curve, p, p, true, true);
            let i = edges.len();
            edges.push(Edge::new(curve, p, p, (i, i), true, samples));
            loops.push(Loop::new(vec![(i, false)]));
        }
        let part = seam_walls(extruded_sheet(axes, edges, loops, [0., 0., 2.]));
        assert!(part.solid_is_geometrically_valid(0));
        let classifier = Classifier::for_solid(&part, 0);
        for (y, empty) in [(0., true), (1.5, false)] {
            let probe = Probe::Box(Bounds {
                min: [-1.5, y - 1., 0.8],
                max: [1.5, y + 1., 1.2],
            });
            RANGED_LINES.set(0);
            let fast = fills_at_most(&classifier, &probe, 0.);
            assert!(RANGED_LINES.get() > 0);
            FORCE_FULL.set(true);
            RANGED_LINES.set(0);
            let full = fills_at_most(&classifier, &probe, 0.);
            FORCE_FULL.set(false);
            assert_eq!(RANGED_LINES.get(), 0);
            assert_eq!(fast, full);
            assert_eq!(full, empty);
        }
    }

    #[test]
    fn probe_line_odd_distant_crossing_still_refuses() {
        let part = compound([box_part([-1., -9., 0.], [1., 5., 2.]), seamed_wall()]);
        let origin = [0., -10., 1.];
        let exit = RayCaster::for_solid(&part, 0)
            .hits(origin, ALONG_Y, 16.)
            .unwrap()[1]
            .face;
        let rays = RayCaster::for_faces(
            &part,
            (0..part.faces.len()).filter(|&f| f != exit).collect(),
        );
        assert!(
            rays.ranged_hits(probe_box(origin), ALONG_Y, -10., 16.)
                .is_some()
        );
        assert_eq!(intervals_on(&rays, origin, ALONG_Y, 16., None), None);
        check_refusal(&rays, origin);
    }

    #[test]
    fn probe_line_keeps_both_bore_roots_without_projecting_the_rims() {
        let part = compound([
            box_part([-4., -9., 0.], [4., 5., 2.]),
            cylinder_part(2., 0., 2.),
        ]);
        let wall = part
            .faces
            .iter()
            .position(|f| matches!(f.surface, Surface::Cylinder { .. }))
            .unwrap();
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        let origin = [0.5, -10., 1.];
        let hits = rays.trimmed_hits(origin, ALONG_Y, 16.).unwrap();
        assert_eq!(hits.len(), 4);
        assert!(part.cache[wall].edge_deviation.get().is_none());
        // Every crossing is interior. The ordinary full ray projects the rims.
        assert_eq!(rays.hits(origin, ALONG_Y, 16.).unwrap(), hits);
        assert!(part.cache[wall].edge_deviation.get().is_some());
        assert_eq!(rays.trimmed_hits(origin, ALONG_Y, 16.).unwrap(), hits);
    }

    #[test]
    fn probe_line_grazes_a_distant_bore() {
        // Cast through the outer wall and the bore as one shell. The tangent
        // at t = 10 leaves odd parity until a nudge moves the ray into the bore.
        let part = compound([box_part([-4., -9., 0.], [4., 5., 2.]), seamed_wall()]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        let origin = [-2., -10., 1.];
        let clear = [0., -10., 1.];
        assert!(
            rays.ranged_hits(probe_box(clear), ALONG_Y, -10., 16.)
                .is_some()
        );
        assert!(
            rays.ranged_hits(probe_box(origin), ALONG_Y, -10., 16.)
                .is_none()
        );
        check_refusal(&rays, origin);
        let hits = rays.trimmed_hits(origin, ALONG_Y, 16.).unwrap();
        assert_eq!(hits.iter().map(|h| h.t).collect::<Vec<_>>(), [1., 10., 15.]);
        let spans = intervals_on(&rays, origin, ALONG_Y, 16., None).unwrap();
        assert_eq!(spans.len(), 2);
        assert!(spans[0].1 < 10. && spans[1].0 > 10.);
        assert_eq!(overlap_length(&spans, &[(2., 4.)], None, 1e-9), 2.);
    }

    #[test]
    fn probe_line_keeps_a_tangent_in_the_probe() {
        // Keep a plane and one interior double root. Even parity alone
        // would accept the pair. The bore at t=10 is safe to omit.
        let origin = [0., 0., 1.];
        let part = compound([
            box_part([-1., 1., 0.], [1., 15., 2.]),
            wall_at(2., 3.),
            wall_at(0., 10.),
        ]);
        let exit = RayCaster::for_solid(&part, 0)
            .hits(origin, ALONG_Y, 16.)
            .unwrap()[1]
            .face;
        let rays = RayCaster::for_faces(
            &part,
            (0..part.faces.len()).filter(|&i| i != exit).collect(),
        );
        let range = rays
            .ranged_hits(probe_box(origin), ALONG_Y, 0., 16.)
            .unwrap();
        assert!(range(origin).is_none());
        assert_eq!(
            intervals_on(&rays, origin, ALONG_Y, 16., None),
            Some(vec![(1., 3.), (8., 12.)])
        );
        check_refusal(&rays, origin);
    }

    #[test]
    fn probe_line_reaches_an_unintersectable_distant_face() {
        let origin = [0., 0., 1.];
        let mut part = compound([box_part([-1., 13., 0.], [1., 15., 2.]), wall_at(0., 10.)]);
        let all = (0..part.faces.len()).collect::<Vec<_>>();
        assert!(
            RayCaster::for_faces(&part, all.clone())
                .ranged_hits(probe_box(origin), ALONG_Y, 0., 16.)
                .is_some()
        );
        let far = RayCaster::for_solid(&part, 0)
            .hits(origin, ALONG_Y, 16.)
            .unwrap()[1]
            .face;
        part.faces[far].surface = Surface::Other { kind: "TEST" };
        let rays = RayCaster::for_faces(&part, all);
        assert!(
            rays.ranged_hits(probe_box(origin), ALONG_Y, 0., 16.)
                .is_none()
        );
        check_refusal(&rays, origin);
        assert_eq!(intervals_on(&rays, origin, ALONG_Y, 16., None), None);
    }

    #[test]
    fn probe_line_merges_crossings_straddling_the_end() {
        let origin = [0., 0., 1.];
        let (a, b) = (4. - 2e-10, 4. + 2e-10);
        let part = compound([
            box_part([-1., 2.5, 0.], [1., a, 2.]),
            box_part([-1., b, 0.], [1., 7., 2.]),
            wall_at(0., 11.),
        ]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        // Move the end clear too, to isolate the coincidence check from
        // the check for a hit within tolerance of the probe end.
        for end in [4., 5.] {
            let mut probe = probe_box(origin);
            probe.max[1] = end;
            let range = rays.ranged_hits(probe, ALONG_Y, 0., 16.).unwrap();
            assert!(range(origin).is_none());
            assert_eq!(
                probe_intervals_on(&rays, origin, ALONG_Y, 16., None, Some(&range)),
                None
            );
        }
        let cut = CutState::default();
        let range = rays
            .ranged_hits(probe_box(origin), ALONG_Y, 0., 16.)
            .unwrap();
        let attempted = Cell::new(false);
        let watched = |p| {
            attempted.set(true);
            range(p)
        };
        // The two senses alter the cut before it reaches the cylinder.
        let full = CutState::default();
        assert_eq!(
            probe_intervals_on(&rays, origin, ALONG_Y, 16., Some(&cut), Some(&watched)),
            intervals_on(&rays, origin, ALONG_Y, 16., Some(&full))
        );
        assert!(cut.altered.get() && full.altered.get());
        let planes = RayCaster::for_faces(
            &part,
            part.solids[..2]
                .iter()
                .flat_map(|s| s.faces.iter().copied())
                .collect(),
        );
        // Three distinct distances even after nudging. Planar cuts keep both
        // senses at the narrow gap and record the alteration.
        assert_eq!(intervals_on(&planes, origin, ALONG_Y, 16., None), None);
        let state = CutState::default();
        assert_eq!(
            intervals_on(&planes, origin, ALONG_Y, 16., Some(&state)),
            Some(vec![(2.5, a), (b, 7.)])
        );
        assert!(state.altered.get());
        let cut = CutState::default();
        assert_eq!(
            probe_intervals_on(&planes, origin, ALONG_Y, 16., Some(&cut), Some(&watched)),
            intervals_on(&planes, origin, ALONG_Y, 16., Some(&state))
        );
        assert_eq!(cut.altered.get(), state.altered.get());
        assert!(
            !attempted.get(),
            "a planar cut must never try a ranged cast"
        );
    }

    #[test]
    fn probe_line_has_odd_parity_on_either_side() {
        let origin = [0., 0., 1.];
        let part = compound([box_part([-1., 1., 0.], [1., 15., 2.]), wall_at(0., 10.)]);
        let rays = RayCaster::for_faces(&part, (0..part.faces.len()).collect());
        let range = rays
            .ranged_hits(probe_box(origin), ALONG_Y, 0., 16.)
            .unwrap();
        assert_eq!(range(origin).unwrap().len(), 2);
        let full = intervals_on(&rays, origin, ALONG_Y, 16., None).unwrap();
        assert_eq!(full, [(1., 8.), (12., 15.)]);
        let spans = probe_intervals_on(&rays, origin, ALONG_Y, 16., None, Some(&range)).unwrap();
        assert_eq!(spans, [(1., 15.)]);
        assert_eq!(overlap_length(&full, &[(2., 4.)], None, 1e-9), 2.);
        assert_eq!(overlap_length(&spans, &[(2., 4.)], None, 1e-9), 2.);
        // Lose either distant plane: only one side is now odd. The
        // producer must abstain before the caller checks the remainder.
        for h in RayCaster::for_solid(&part, 0)
            .hits(origin, ALONG_Y, 16.)
            .unwrap()
        {
            let open = RayCaster::for_faces(
                &part,
                (0..part.faces.len()).filter(|&i| i != h.face).collect(),
            );
            let cast = open
                .ranged_hits(probe_box(origin), ALONG_Y, 0., 16.)
                .unwrap();
            assert!(cast(origin).is_none());
            check_refusal(&open, origin);
        }
        // Simulate a broken producer. Never silently discard a last hit.
        let odd = |p| {
            let mut hits = range(p)?;
            hits.pop();
            Some(hits)
        };
        assert_eq!(
            probe_intervals_on(&rays, origin, ALONG_Y, 16., None, Some(&odd)),
            None
        );
    }

    #[test]
    fn tilted_cylinder_tip_between_sampling_lines_771() {
        let tilt = [
            [0.6, 0.0, 0.8, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [-0.8, 0.0, 0.6, 0.0],
        ];
        let tip = cylinder_part(1.0, 0.0, 10.0).transformed(&tilt).unwrap();
        let axes = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let ring = |radius, i| {
            let frame = Frame::new([0.; 3], axes.0, axes.1, axes.2);
            let curve = Curve::Circle { frame, radius };
            let p = [radius, 0., 0.];
            let samples = crate::sampling::sample_edge(&curve, p, p, true, true);
            Edge::new(curve, p, p, (i, i), true, samples)
        };
        let loops = [(0, true), (1, false)].map(|edge| crate::brep::Loop::new(vec![edge]));
        let tube = extruded_sheet(
            axes,
            vec![ring(1., 0), ring(0.5, 1)],
            loops.into(),
            [0., 0., 10.],
        )
        .transformed(&tilt)
        .unwrap();
        let (s, c) = 0.37_f64.sin_cos();
        let rotate = [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0]];

        // In disk coordinate u and axial distance t, x = .8t + .6u, z = .6t - .8u.
        // Integrate the positive axial length times 2 sqrt(r²-u²) analytically.
        // The upper bound on t switches from the box top to the end at u = split.
        let cap = |r: f64, x: f64, top: f64| {
            let split = ((6.0 - top) / 0.8).clamp(-r, r);
            let integral = |k: f64, lo: f64, hi: f64| {
                let primitive = |u: f64| {
                    let h = (r * r - u * u).sqrt();
                    -2.0 * h.powi(3) / 3.0 - k * (u * h + r * r * (u / r).asin())
                };
                primitive(hi) - primitive(k.clamp(lo, hi))
            };
            integral(0.6 * x - 0.8 * top, -r, split) / 0.48
                + 0.75 * integral((x - 8.0) / 0.6, split, r)
        };
        for (part, hollow) in [(&tip, false), (&tube, true)] {
            let moved = part.transformed(&rotate).unwrap();
            for x in [7.5, 7.9, 8.2, 8.45, 8.5, 8.58] {
                for (far, top) in [
                    (12., 10.),
                    (12., 6.5),
                    (12., 5.5),
                    (8.55, 10.),
                    (8.59, 6.5),
                    (12., 30.),
                    (30., 10.),
                    (30., 30.),
                ] {
                    let (lo, hi) = if x < far { (x, far) } else { (far, x) };
                    let volume = |r| cap(r, lo, top) - cap(r, hi, top);
                    let expected = volume(1.) - if hollow { volume(0.5) } else { 0. };
                    let check = |body: &crate::Part, probe: Probe<'_>| {
                        let solid = Classifier::for_solid(body, 0);
                        let v = common_volume(&solid, &probe).unwrap();
                        assert!(
                            (v / expected - 1.0).abs() <= 1e-6,
                            "x={x} far={far} top={top} hollow={hollow}: {v} vs {expected}"
                        );
                        assert!(!fills_at_most(&solid, &probe, 0.0));
                    };
                    let b = Bounds {
                        min: [x, -5., -5.],
                        max: [far, 5., top],
                    };
                    // A prism's loop can also run backwards.
                    check(part, Probe::Prism(box_prism(b.min, b.max)));
                    if x >= far {
                        continue;
                    }
                    check(part, Probe::Box(b));
                    let block = box_part(b.min, b.max);
                    check(part, Probe::Solid(RayCaster::for_solid(&block, 0)));
                    check(&block, Probe::Solid(RayCaster::for_solid(part, 0)));
                    let tool = block.transformed(&rotate).unwrap();
                    check(&moved, Probe::Solid(RayCaster::for_solid(&tool, 0)));
                }
            }
        }

        // Below the absolute tolerance, the ordinary cap primitive loses
        // digits. Integrate 1.5 (d-w) sqrt(2w-w²) for w = 1-u in [0,d]
        // using the first two terms of sqrt(1-w/2), accurate to O(d²).
        let d = 0.0001_f64 / 0.6;
        let expected = 0.4 * 2_f64.sqrt() * d.powf(2.5) * (1. - 3. * d / 28.);
        let probe = Probe::Box(Bounds {
            min: [8.5999, -5., -5.],
            max: [12., 5., 10.],
        });
        let v = common_volume(&Classifier::for_solid(&tip, 0), &probe).unwrap();
        assert!((v / expected - 1.).abs() <= 1e-6, "{v} vs {expected}");

        // The long side stays on X, so the cutting plane is oblique to
        // both axes of a slice. At z >= 6.3, integrate the axial length
        // 4/3 (u - k) against 2 sqrt(1 - u²) from k to 1, with u reversed.
        let block = box_part([-2., -2., 6.3], [9.6, 2., 7.8])
            .transformed(&rotate)
            .unwrap();
        let moved = tip.transformed(&rotate).unwrap();
        let probe = Probe::Solid(RayCaster::for_solid(&block, 0));
        let v = common_volume(&Classifier::for_solid(&moved, 0), &probe).unwrap();
        let k = 0.375_f64;
        let h = (1. - k * k).sqrt();
        let expected = 4. / 3. * (2. / 3. * h.powi(3) - k * (k.acos() - k * h));
        assert!((v / expected - 1.).abs() <= 1e-6, "{v} vs {expected}");
    }

    #[test]
    fn torus_seam_does_not_hide_a_thin_cap_771() {
        // The two seams of a complete torus meet at the outer equator.
        let (x, y, z) = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let frame = Frame::new([0.; 3], x, y, z);
        let circle = |frame, radius| {
            let curve = Curve::Circle { frame, radius };
            let p = [4., 0., 0.];
            let samples = crate::sampling::sample_edge(&curve, p, p, true, true);
            Edge::new(curve, p, p, (0, 0), true, samples)
        };
        let edges = vec![
            circle(frame, 4.),
            circle(Frame::new([3., 0., 0.], x, z, [0., -1., 0.]), 1.),
        ];
        let seam = crate::brep::Loop::new(vec![(0, false), (1, false), (0, true), (1, true)]);
        let face = crate::brep::Face::new(
            Surface::Torus {
                frame,
                major: 3.,
                minor: 1.,
            },
            vec![seam],
        );
        let torus = crate::Part::new(vec![face], edges, vec![crate::brep::Solid::new(vec![0])]);
        let (s, c) = 20_f64.to_radians().sin_cos();
        let (t, d) = 37_f64.to_radians().sin_cos();
        let rotated = torus
            .transformed(&[
                [d, 0., t, 0.],
                [s * t, c, -s * d, 0.],
                [-c * t, s, c * d, 0.],
            ])
            .unwrap();
        let solid = Classifier::for_solid(&rotated, 0);
        let min = [3.3759066301418788, -10., -10.];
        let max = [10.; 3];
        let block = box_part(min, max);
        for probe in [
            Probe::Box(Bounds { min, max }),
            Probe::Prism(box_prism(min, max)),
            Probe::Solid(RayCaster::for_solid(&block, 0)),
        ] {
            let v = common_volume(&solid, &probe).unwrap();
            // Independent integral and OpenCascade agree.
            assert!((v / 0.002731555761759458 - 1.).abs() <= 1e-6, "{v}");
        }
    }

    #[test]
    fn a_fillet_crossing_is_not_a_cylinder_rim_771() {
        use crate::brep::{Face, Loop, Solid};

        // A boss on a plate, with a 2 mm root fillet and a 1 mm top fillet.
        let mut plate = box_part([-15., -15., -5.], [15., 15., 0.]);
        let (x, y, z) = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let axis = |h| Frame::new([0., 0., h], x, y, z);
        let points = [[7., 0., 0.], [5., 0., 2.], [5., 0., 9.], [4., 0., 10.]];
        let circle = |frame, radius, i: usize, j: usize| {
            let curve = Curve::Circle { frame, radius };
            let (p, q) = (points[i], points[j]);
            let samples = crate::sampling::sample_edge(&curve, p, q, true, i == j);
            Edge::new(curve, p, q, (8 + i, 8 + j), true, samples)
        };
        let rim = plate.edges.len();
        for (i, &[r, _, h]) in points.iter().enumerate() {
            plate.edges.push(circle(axis(h), r, i, i));
        }
        plate.faces[1].loops.push(Loop::new(vec![(rim, false)]));
        let seam = plate.edges.len();
        plate.edges.extend([
            circle(Frame::new([7., 0., 2.], x, [0., 0., -1.], y), 2., 0, 1),
            line_edge(points[1], points[2], (9, 10)),
            circle(Frame::new([4., 0., 9.], x, z, [0., -1., 0.]), 1., 2, 3),
        ]);
        for (i, surface) in [
            Surface::Torus {
                frame: Frame::new([0., 0., 2.], x, [0., -1., 0.], [0., 0., -1.]),
                major: 7.,
                minor: 2.,
            },
            Surface::Cylinder {
                frame: axis(0.),
                radius: 5.,
            },
            Surface::Torus {
                frame: axis(9.),
                major: 4.,
                minor: 1.,
            },
        ]
        .into_iter()
        .enumerate()
        {
            let lp = Loop::new(vec![
                (rim + i, true),
                (seam + i, true),
                (rim + i + 1, false),
                (seam + i, false),
            ]);
            let mut face = Face::new(surface, vec![lp]);
            face.reversed = i == 0;
            plate.faces.push(face);
        }
        plate.faces.push(Face::new(
            Surface::Plane { frame: axis(10.) },
            vec![Loop::new(vec![(rim + 3, true)])],
        ));
        let solid = Solid::new((0..plate.faces.len()).collect());
        let part = crate::Part::new(plate.faces, plate.edges, vec![solid]);
        assert!(part.solid_is_geometrically_valid(0));

        let [(sx, cx), (sy, cy), (sz, cz)] = [10_f64, 20., 30.].map(|a| a.to_radians().sin_cos());
        let boss = part
            .transformed(&[
                [cy * cz, -cy * sz, sy, 0.],
                [cx * sz + sx * sy * cz, cx * cz - sx * sy * sz, -sx * cy, 0.],
                [sx * sz - cx * sy * cz, sx * cz + cx * sy * sz, cx * cy, 0.],
            ])
            .unwrap();
        let block = box_part(
            [-21.964760592763263, -21.505166306917396, 10.744554867920872],
            [20.25465987613492, 22.321045862750076, 11.844554867920872],
        );
        let (s, c) = 0.37_f64.sin_cos();
        let rot = [[1., 0., 0., 0.], [0., c, -s, 0.], [0., s, c, 0.]];
        let boss = boss.transformed(&rot).unwrap();
        let block = block.transformed(&rot).unwrap();
        let probe = Probe::Solid(RayCaster::for_solid(&block, 0));
        let v = common_volume(&Classifier::for_solid(&boss, 0), &probe).unwrap();
        // OpenCascade reference for the rounded cap in the rotated frame.
        let reference = 0.10549931249977089;
        assert!((v - reference).abs() <= 1e-6 * reference, "{v}");
    }

    #[test]
    fn touching_tools_share_no_volume_at_concave_edges_771() {
        use crate::Part;
        use crate::brep::{Face, Loop, Solid};

        // Join two extrusions at their common cap planes. For a cut, turn
        // the inner shell inside out. The shared caps become holes in the base.
        fn join(mut base: Part, mut inner: Part, cut: bool, caps: &[(usize, usize)]) -> Part {
            if cut {
                inner.reverse_faces(&inner.solids[0].faces.clone(), true);
            }
            let offset = base.edges.len();
            for e in &mut inner.edges {
                e.vertices.0 += offset;
                e.vertices.1 += offset;
            }
            base.edges.extend(inner.edges);
            for (i, mut face) in inner.faces.into_iter().enumerate() {
                for (edge, _) in face.loops.iter_mut().flat_map(|lp| &mut lp.edges) {
                    *edge += offset;
                }
                if let Some(&(_, cap)) = caps.iter().find(|&&(j, _)| j == i) {
                    base.faces[cap].loops.extend(face.loops);
                } else {
                    base.faces.push(face);
                }
            }
            let solid = Solid::new((0..base.faces.len()).collect());
            let part = Part::new(base.faces, base.edges, vec![solid]);
            assert!(part.solid_is_geometrically_valid(0));
            part
        }
        let check = |part: &Part, tool: &Part| {
            let solid = Classifier::for_solid(part, 0);
            let probe = Probe::Solid(RayCaster::for_solid(tool, 0));
            let volume = common_volume(&solid, &probe);
            let empty = fills_at_most(&solid, &probe, 0.0);
            assert_eq!((volume, empty), (Some(0.0), true));
        };
        // The plug shoulder sits flush against the end of the bushing.
        let shaft = || cylinder_part(5., 0., 10.);
        let bush = join(cylinder_part(8., 0., 10.), shaft(), true, &[(0, 0), (1, 1)]);
        let plug = join(cylinder_part(8., -3., 0.), shaft(), false, &[(0, 1)]);
        // The two STEP placements, as rotations about X, Y and Z in degrees.
        let rotation = |angles: [f64; 3]| {
            let [(sx, cx), (sy, cy), (sz, cz)] = angles.map(|a| a.to_radians().sin_cos());
            [
                [cy * cz, -cy * sz, sy, 0.],
                [cx * sz + sx * sy * cz, cx * cz - sx * sy * sz, -sx * cy, 0.],
                [sx * sz - cx * sy * cz, sx * cz + cx * sy * sz, cx * cy, 0.],
            ]
        };
        let tilt = rotation([25., 10., 0.]);
        check(
            &bush.transformed(&tilt).unwrap(),
            &plug.transformed(&tilt).unwrap(),
        );

        // L-shaped pocket with five rounded corners and one sharp inside corner.
        let points = [
            (22, 20),
            (48, 20),
            (50, 22),
            (50, 28),
            (48, 30),
            (30, 30),
            (30, 48),
            (28, 50),
            (22, 50),
            (20, 48),
            (20, 22),
        ]
        .map(|(x, y)| [f64::from(x), f64::from(y), 0.]);
        let frame = |origin| Frame::new(origin, [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let mut edges = Vec::new();
        for (i, &p) in points.iter().enumerate() {
            let j = (i + 1) % points.len();
            let q = points[j];
            if p[0] == q[0] || p[1] == q[1] {
                edges.push(line_edge(p, q, (i, j)));
            } else {
                // The centre of the counterclockwise quarter circle is
                // half a chord to the left of its midpoint.
                let [dx, dy, _] = geom::sub(q, p);
                let centre = geom::scale(geom::add(geom::add(p, q), [-dy, dx, 0.]), 0.5);
                let arc = Curve::Circle {
                    frame: frame(centre),
                    radius: 2.,
                };
                let samples = crate::sampling::sample_edge(&arc, p, q, true, false);
                edges.push(Edge::new(arc, p, q, (i, j), true, samples));
            }
        }
        let lp = Loop::new((0..edges.len()).map(|i| (i, true)).collect());
        let face = Face::new(
            Surface::Plane {
                frame: frame([0.; 3]),
            },
            vec![lp],
        );
        let sheet = Part::new(vec![face], edges, vec![]);
        let insert =
            || crate::sweep::extrude_face(&sheet, 0, [0., 0., 10.], [0., 0., 10.]).unwrap();
        let pocket = join(
            box_part([0.; 3], [70., 70., 20.]),
            insert(),
            true,
            &[(1, 1)],
        );
        let tilt = rotation([10., 20., 30.]);
        let pocket = pocket.transformed(&tilt).unwrap();
        let tool = insert().transformed(&tilt).unwrap();
        check(&pocket, &tool);
        check(&tool, &pocket);
    }

    fn hollow_box_part(outer: (V3, V3), inner: (V3, V3)) -> crate::Part {
        let mut out = box_part(outer.0, outer.1);
        let inn = box_part(inner.0, inner.1);
        let e_base = out.edges.len();
        for mut e in inn.edges {
            e.vertices = (e.vertices.0 + 8, e.vertices.1 + 8);
            out.edges.push(e);
        }
        for mut f in inn.faces {
            f.reversed = !f.reversed;
            f.solid = Some(0);
            for lp in &mut f.loops {
                lp.edges.reverse();
                for (e, fwd) in &mut lp.edges {
                    *e += e_base;
                    *fwd = !*fwd;
                }
            }
            out.faces.push(f);
        }
        let part = crate::Part::new(
            out.faces,
            out.edges,
            vec![crate::brep::Solid::new((0..12).collect())],
        );
        assert!(part.solid_is_geometrically_valid(0));
        part
    }

    fn split_upright_edge(part: &crate::Part, z: f64) -> crate::Part {
        let upright = |e: &Edge| e.start[2] != e.end[2];
        let e = part.edges.iter().position(upright).unwrap();
        let (old, new) = (&part.edges[e], part.edges.len());
        let mid = [old.start[0], old.start[1], z];
        let mut edges = part.edges.clone();
        edges[e] = line_edge(old.start, mid, (old.vertices.0, 1000));
        edges.push(line_edge(mid, old.end, (1000, old.vertices.1)));
        let mut faces = part.faces.clone();
        for lp in faces.iter_mut().flat_map(|f| &mut f.loops) {
            if let Some(i) = lp.edges.iter().position(|&(k, _)| k == e) {
                let forward = lp.edges[i].1;
                lp.edges.insert(i + usize::from(forward), (new, forward));
            }
        }
        let part = crate::Part::new(faces, edges, part.solids.clone());
        assert!(part.solid_is_geometrically_valid(0));
        part
    }

    fn assert_shared(solid: &Classifier<'_>, probe: &Probe<'_>, want: f64, tol: f64, tag: &str) {
        let whole = probe_volume(probe).unwrap();
        let got = common_volume(solid, probe).unwrap();
        if want == 0.0 {
            assert_eq!(got, 0.0, "{tag}");
            assert!(!fills_at_most(solid, probe, -1e-9), "{tag} below 0");
            assert!(fills_at_most(solid, probe, 0.0), "{tag} at 0");
            assert!(fills_at_most(solid, probe, 1e-9), "{tag} above 0");
        } else if want == whole {
            assert_eq!(got, whole, "{tag}");
            assert!(
                !fills_at_most(solid, probe, 1.0f64.next_down()),
                "{tag} below 1"
            );
            assert!(fills_at_most(solid, probe, 1.0), "{tag} at 1");
            assert!(fills_at_most(solid, probe, 1.0 + 1e-9), "{tag} above 1");
        } else {
            assert!((got - want).abs() <= tol * whole, "{tag}: {got} vs {want}");
            let share = want / whole;
            let margin = (10.0 * tol).max(1e-9);
            assert!(
                !fills_at_most(solid, probe, share - margin),
                "{tag} below {share}"
            );
            assert!(
                fills_at_most(solid, probe, share + margin),
                "{tag} above {share}"
            );
        }
    }

    #[test]
    fn probes_sticking_out_touching_full_or_hollow_measure_exact_shared_volume() {
        let block_part = box_part([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
        let block = Classifier::for_solid(&block_part, 0);

        // One side (#775: 0.5 * 1 * 1.5 = 0.75 of 3.75), as Box, Prism and Solid.
        let (one_min, one_max) = ([0.5, 0.5, 0.5], [3.0, 1.5, 2.0]);
        let one_part = box_part(one_min, one_max);
        let one_box = Probe::Box(Bounds {
            min: one_min,
            max: one_max,
        });
        assert_shared(&block, &one_box, 0.75, 1e-12, "one-box");
        assert_shared(
            &block,
            &Probe::Prism(box_prism(one_min, one_max)),
            0.75,
            1e-12,
            "one-prism",
        );
        assert_shared(
            &block,
            &Probe::Solid(RayCaster::for_solid(&one_part, 0)),
            0.75,
            1e-12,
            "one-solid",
        );

        // Three sides, mostly outside, wholly outside, and only touching a face.
        let boxes: &[(&str, V3, V3, f64)] = &[
            (
                "three-faces",
                [0.25, 0.25, -0.5],
                [1.5, 1.75, 3.5],
                0.75 * 1.5 * 3.0,
            ),
            (
                "three-axes",
                [0.5, 1.0, 2.0],
                [2.5, 4.0, 6.0],
                0.5 * 1.0 * 1.0,
            ),
            (
                "mostly-outside",
                [0.75, 0.5, 0.5],
                [10.75, 1.5, 2.5],
                0.25 * 1.0 * 2.0,
            ),
            ("wholly-outside", [2.0, 0.5, 0.5], [3.0, 1.5, 2.5], 0.0),
            ("touching-face", [1.0, 0.5, 0.5], [2.0, 1.5, 2.5], 0.0),
        ];
        for &(tag, min, max, want) in boxes {
            assert_shared(&block, &Probe::Box(Bounds { min, max }), want, 1e-12, tag);
        }

        // Exactly on the solid's faces: the block itself as the probe.
        let self_probe = Probe::Solid(RayCaster::for_solid(&block_part, 0));
        let self_whole = probe_volume(&self_probe).unwrap();
        assert!((self_whole - 6.0).abs() <= 1e-12);
        assert_shared(&block, &self_probe, self_whole, 0.0, "block-itself");
        assert_shared(
            &block,
            &Probe::Box(Bounds {
                min: [0.0; 3],
                max: [1.0, 2.0, 3.0],
            }),
            6.0,
            0.0,
            "block-box",
        );

        // A rod (r = 1, h = 10) through a shorter knob (R = 2, h = 2), both ways round: pi * r^2 * h.
        let rod_part = cylinder_part(1.0, -3.0, 7.0);
        let knob_part = cylinder_part(2.0, 0.0, 2.0);
        let (rod, knob) = (
            Classifier::for_solid(&rod_part, 0),
            Classifier::for_solid(&knob_part, 0),
        );
        assert_shared(
            &knob,
            &Probe::Solid(RayCaster::for_solid(&rod_part, 0)),
            2.0 * PI,
            1e-4,
            "rod-in-knob",
        );
        assert_shared(
            &rod,
            &Probe::Solid(RayCaster::for_solid(&knob_part, 0)),
            2.0 * PI,
            1e-4,
            "knob-on-rod",
        );

        // Closed [1, 3]^3 hollow inside [0, 4]^3: inside hollow (0) and larger (3^3 - 2^3 = 19).
        let hollow_part = hollow_box_part(([0.0; 3], [4.0; 3]), ([1.0; 3], [3.0; 3]));
        let hollow = Classifier::for_solid(&hollow_part, 0);
        let in_hollow = Probe::Box(Bounds {
            min: [1.25; 3],
            max: [2.75; 3],
        });
        let over_hollow = Probe::Box(Bounds {
            min: [0.5; 3],
            max: [3.5; 3],
        });
        assert_shared(&hollow, &in_hollow, 0.0, 0.0, "in-hollow");
        assert_shared(&hollow, &over_hollow, 27.0 - 8.0, 1e-12, "over-hollow");
    }

    #[test]
    fn fills_at_most_finishing_a_short_inset_pass_does_not_call_a_sticking_out_probe_full() {
        let block_part = box_part([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
        let block = Classifier::for_solid(&block_part, 0);
        // Triangle in (y, z) of area 0.5 * 1.6 * 2.6 = 2.08, swept along x in [0.5, 1.5] (0.5
        // inside, 0.5 past x = 1). Its z span (2.6) is longest and x span (1.0) shortest (so
        // across-slicing clips x to [0.5, 1.0]), and the vertex at z = 1.4 splits the overlap
        // into two full slabs: the inset witness stops after one slab (`short`), and completing
        // the inset pass finds no air inside the overlap even though half the prism sticks out.
        let pts = [[0.0, 0.2, 0.2], [0.0, 1.8, 1.4], [0.0, 0.2, 2.8]];
        let ring = (0..3)
            .map(|i| PrismEdge {
                points: vec![pts[i], pts[(i + 1) % 3]],
                straight: true,
            })
            .collect();
        let probe = Probe::Prism(Prism {
            axis: 0,
            lo: 0.5,
            hi: 1.5,
            loops: vec![ring],
        });
        let ([m1, a1], short) =
            shared_with_witness(&block, &probe, COORD_FLOOR, &|[m, _]| m > 0.0, true).unwrap();
        let ([_, full_air], _) = shared(&block, &probe, COORD_FLOOR, &|_| false).unwrap();
        assert!(
            short
                && m1 > 0.0
                && a1 == 0.0
                && full_air == 0.0
                && airless_volume(&block, &probe) != probe_volume(&probe)
        );
        assert_shared(&block, &probe, 2.08 * 0.5, 1e-12, "short-stickout");
    }

    /// A cap drawn on a spline surface reaching past its trim gives the probe a ray box wider
    /// than its shape. Such a rod wholly inside a block is full, and half out of it is half.
    #[test]
    fn a_probe_with_a_loose_box_is_full_inside_and_measured_where_it_sticks_out() {
        // Block half-widths, and the cap's surface's.
        for (block, cap) in [
            ([2.941341, 3.5], [2.941341, 3.5 + 5e-7]),
            ([2.941341, 3.5], [2.941341, 4.0]),
            ([2.941341, 3.5], [3.1, 4.0]),
            ([1.25, 1.75], [1.5, 2.0]),
            ([1.732049, 1500.0], [2.0, 4.0]),
        ] {
            let mut rod = cylinder_part(1.0, -5.0, 5.0);
            let top = (0..rod.faces.len())
                .find(|&f| {
                    matches!(&rod.faces[f].surface, Surface::Plane { frame } if frame.origin[2] == 5.0)
                })
                .unwrap();
            let Surface::Plane { frame } = rod.faces[top].surface.clone() else {
                unreachable!()
            };
            let at = |u: f64, v: f64| {
                let offset = geom::add(
                    geom::scale(frame.x, u * cap[0]),
                    geom::scale(frame.y, v * cap[1]),
                );
                geom::add(frame.origin, offset)
            };
            let surface = crate::nurbs::NurbsSurface::new(
                1,
                1,
                vec![
                    vec![at(-1.0, -1.0), at(-1.0, 1.0)],
                    vec![at(1.0, -1.0), at(1.0, 1.0)],
                ],
                vec![vec![1.0; 2]; 2],
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            rod.faces[top].surface = Surface::Freeform {
                kind: "B_SPLINE_SURFACE_WITH_KNOTS",
                surface: Box::new(surface),
            };
            let rod = crate::Part::new(rod.faces, rod.edges, rod.solids);
            let probe = Probe::Solid(RayCaster::for_solid(&rod, 0));
            assert!(probe.bounds().max[1] >= cap[1], "{cap:?}: the box is loose");
            let whole = probe_volume(&probe).unwrap();
            assert!((whole - 10.0 * PI).abs() < 1e-9, "{cap:?}: {whole}");
            for (z0, z1, want, tol) in [
                (-6.0, 6.0, whole, 0.0),
                (-6.0, 0.0, 5.0 * PI, 1e-4),
                (0.0, 6.0, 5.0 * PI, 1e-4),
            ] {
                let part = box_part([-block[0], -block[1], z0], [block[0], block[1], z1]);
                // The same block with an upright edge in two adds a slab, so that
                // `fills_at_most` stops its first pass short.
                let cut = split_upright_edge(&part, (z0 + z1) / 2.0 + 0.5);
                for (part, name) in [(&part, "whole edges"), (&cut, "split edge")] {
                    let solid = Classifier::for_solid(part, 0);
                    let tag = format!("{cap:?} {z0} {z1} {name}");
                    assert_shared(&solid, &probe, want, tol, &tag);
                }
            }
        }
    }

    fn flat_prism_part(xy: &[[f64; 2]], z0: f64, z1: f64) -> crate::Part {
        let n = xy.len();
        let edges = (0..n)
            .map(|i| {
                line_edge(
                    [xy[i][0], xy[i][1], z0],
                    [xy[(i + 1) % n][0], xy[(i + 1) % n][1], z0],
                    (i, (i + 1) % n),
                )
            })
            .collect();
        let lp = crate::brep::Loop::new((0..n).map(|i| (i, true)).collect());
        let frame = Frame::new(
            [0.0, 0.0, z0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        );
        let sheet = crate::Part::new(
            vec![crate::brep::Face::new(Surface::Plane { frame }, vec![lp])],
            edges,
            vec![],
        );
        crate::sweep::extrude_face(&sheet, 0, [0.0; 3], [0.0, 0.0, z1 - z0]).unwrap()
    }

    /// Measures the sides at *ys* the other way along the same planes: which of the faces meeting
    /// at an edge a line on it seems to cross depends on that.
    fn turn_sides(part: &mut crate::Part, ys: &[f64]) {
        for face in &mut part.faces {
            if let Surface::Plane { frame } = &mut face.surface
                && frame.z[1].abs() > 0.5
                && ys.iter().any(|y| (frame.origin[1] - y).abs() < 1e-6)
            {
                (frame.x, frame.y) = (frame.x.map(|v| -v), frame.y.map(|v| -v));
            }
        }
    }

    fn xy_prism(xy: &[[f64; 2]], z0: f64, z1: f64) -> Probe<'static> {
        let n = xy.len();
        let ring = (0..n)
            .map(|i| PrismEdge {
                points: vec![
                    [xy[i][0], xy[i][1], 0.0],
                    [xy[(i + 1) % n][0], xy[(i + 1) % n][1], 0.0],
                ],
                straight: true,
            })
            .collect();
        Probe::Prism(Prism {
            axis: 2,
            lo: z0,
            hi: z1,
            loops: vec![ring],
        })
    }

    #[test]
    fn flat_range_cuts_resolve_edge_grazes_thin_walls_and_reversed_inset_loops() {
        let s0 = 5.0 - 5.0 / 3.0f64.sqrt();
        let outline = [
            [-5.0, -30.0],
            [s0, -30.0],
            [s0, -20.0],
            [-2.0, -20.0],
            [-2.0, -2.0],
            [12.0, -2.0],
            [12.0, 2.0],
            [-2.0, 2.0],
            [-2.0, 20.0],
            [s0, 20.0],
            [s0, 30.0],
            [-5.0, 30.0],
        ];
        let e_part = flat_prism_part(&outline, -5.0, 35.0);
        let e_solid = Classifier::for_solid(&e_part, 0);
        let std_box = Probe::Box(Bounds {
            min: [0.0, -10.0, 0.0],
            max: [10.0, 10.0, 30.0],
        });
        assert_eq!(common_volume(&e_solid, &std_box), Some(1200.0));
        assert!(fills_at_most(&e_solid, &std_box, 0.3));
        assert!(!fills_at_most(&e_solid, &std_box, 0.1));

        // The same graze on the probe side. The tall E makes the lines run
        // along y, through the ends of both arms beyond the material.
        let tool = flat_prism_part(&outline, -5., 85.);
        let probe = Probe::Solid(RayCaster::for_solid(&tool, 0));
        for lap in [0., 1.] {
            let bars = compound([
                box_part([0., -10., 0.], [10., lap, 30.]),
                box_part([0., -lap, 0.], [10., 10., 30.]),
            ]);
            assert_shared(&Classifier::new(&bars), &probe, 1200., 1e-12, "E probe");
        }

        // 2 um rounding-trap empty box straddling the arm edge x = s0.
        let trap = Probe::Box(Bounds {
            min: [2.1132476540518708, 2.0, -6.0],
            max: [2.1132496540518715, 9.0, 30.0],
        });
        assert_eq!(common_volume(&e_solid, &trap), Some(0.0));
        assert!(fills_at_most(&e_solid, &trap, 0.0));

        // 2 um thin wall (2e-6 * 4.1 * 30 = 0.000246) beside Gauss-aligned overhanging arms.
        let thin_part = flat_prism_part(
            &[
                [-5.0, -30.0],
                [s0, -30.0],
                [s0, -20.0],
                [-2.0, -20.0],
                [-2.0, 20.0],
                [s0, 20.0],
                [s0, 30.0],
                [-5.0, 30.0],
                [-5.0, 32.0],
                [s0 + 1e-6, 32.0],
                [s0 + 1e-6, -2.05],
                [s0 - 1e-6, -2.05],
                [s0 - 1e-6, 31.0],
                [-5.0, 31.0],
            ],
            -5.0,
            35.0,
        );
        let thin = Classifier::for_solid(&thin_part, 0);
        let wall_probe = Probe::Box(Bounds {
            min: [0.0, -2.05, 0.0],
            max: [10.0, 2.05, 30.0],
        });
        let got_wall = common_volume(&thin, &wall_probe).unwrap();
        assert!((got_wall - 0.000246).abs() < 1e-9, "{got_wall}");
        assert!(!fills_at_most(&thin, &wall_probe, 0.0));

        // Both flat review counterexamples, with forward and reversed prism loops.
        let a = -1e-6 / 3.0f64.sqrt();
        let wedge = [
            [a, 1.99999896],
            [10.0 + a, 1.99999996],
            [10.0 + a, 15.0],
            [a, 15.0],
        ];
        let strip = [
            [-1e-6, 2.000005],
            [10.0, 2.000005],
            [10.0, 15.0],
            [11.0, 15.0],
            [11.0, 2.000004],
            [10.0, 1.99999996],
            [-1e-6, 1.99999896],
        ];
        for (pts, want) in [(&wedge[..], 0.000162), (&strip[..], 0.000162005956794)] {
            let mut rev = pts.to_vec();
            rev.reverse();
            for loop_pts in [pts, &rev[..]] {
                let pr = xy_prism(loop_pts, 0.0, 30.0);
                let got = common_volume(&e_solid, &pr).unwrap();
                assert!((got - want).abs() < 1e-9, "{got} vs {want}");
                assert!(!fills_at_most(&e_solid, &pr, 0.0));
            }
        }

        // Review 1: sub-nanometre opposite-sense crossings behind a remote tooth cut.
        let tips = |bar: f64| {
            let pts = [
                [-12.0, -24.0],
                [-2.0, -24.0],
                [-2.0, -20.0],
                [0.26795190375598804, -20.0],
                [-2.0, -19.999319614428874],
                [-2.0, -bar],
                [12.0, -bar],
                [12.0, bar],
                [-2.0, bar],
                [-2.0, 16.0],
                [1.2679501924311225, 16.0],
                [1.2679501924311225, 17.0],
                [-2.0, 17.0],
                [-2.0, 20.0],
                [0.26795190375598804, 20.0],
                [-2.0, 20.000680385571126],
                [-2.0, 24.0],
                [-12.0, 24.0],
            ];
            flat_prism_part(&pts, -30.0, 30.0)
        };
        let f1_part = tips(9.0);
        let f1 = Classifier::for_solid(&f1_part, 0);
        let f1_box = Probe::Box(Bounds {
            min: [0.0, -12.0, -15.0],
            max: [6.0, 12.0, 15.0],
        });
        assert!((common_volume(&f1, &f1_box).unwrap() - 3240.0).abs() < 1e-9);
        assert!(!fills_at_most(&f1, &f1_box, 0.7));
        // With a bar 0.12 mm wide the fill is 0.5%, under the 1% at which a slot gap is clear (#772).
        let thin_part = tips(0.06);
        let thin = Classifier::for_solid(&thin_part, 0);
        assert!((common_volume(&thin, &f1_box).unwrap() - 21.6).abs() < 1e-9);
        assert!(fills_at_most(&thin, &f1_box, 0.01));

        // Review 2: far Z = 11970..12030 narrow strip, and proven rejection surviving fallback.
        let (d, r) = (0.0000034, 1.26795187392658);
        let f2_base = [
            [-12.0, -24.0],
            [r, -24.0],
            [r, -20.0],
            [-2.0, -20.0],
            [-2.0, -8.0],
            [d, -8.0],
            [d, -9.0],
            [12.0, -9.0],
            [12.0, 9.0],
            [-2.0, 9.0],
            [-2.0, 20.0],
            [r, 20.0],
            [r, 24.0],
            [-12.0, 24.0],
        ];
        let f2_part = flat_prism_part(&f2_base, 11970.0, 12030.0);
        let f2 = Classifier::for_solid(&f2_part, 0);
        let f2_box = Probe::Box(Bounds {
            min: [0.0, -12.0, 11985.0],
            max: [6.0, 12.0, 12015.0],
        });
        assert!((common_volume(&f2, &f2_box).unwrap() - 3239.999898).abs() < 1e-6);
        assert!(!fills_at_most(&f2, &f2_box, 0.7));

        let mut yz2 = vec![[-12.0, 11985.0]];
        for i in 0..=8200 {
            yz2.push([
                12.0 + 0.1 * ((i % 2) as f64),
                11985.0 + 2.0 * (i as f64) / 8200.0,
            ]);
        }
        yz2.extend([[12.0, 12001.0], [12.0, 12015.0], [-12.0, 12015.0]]);
        let m2 = yz2.len();
        let e2s = (0..m2)
            .map(|i| {
                line_edge(
                    [0.0, yz2[i][0], yz2[i][1]],
                    [0.0, yz2[(i + 1) % m2][0], yz2[(i + 1) % m2][1]],
                    (i, (i + 1) % m2),
                )
            })
            .collect();
        let lp2 = crate::brep::Loop::new((0..m2).map(|i| (i, true)).collect());
        let fr2 = Frame::new([0.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let sh2 = crate::Part::new(
            vec![crate::brep::Face::new(
                Surface::Plane { frame: fr2 },
                vec![lp2],
            )],
            e2s,
            vec![],
        );
        let zig2 = crate::sweep::extrude_face(&sh2, 0, [0.0; 3], [6.0, 0.0, 0.0]).unwrap();
        let zig2_probe = Probe::Solid(RayCaster::for_solid(&zig2, 0));
        FLAT_FALLBACKS.set(0);
        assert!(!fills_at_most(&f2, &zig2_probe, 0.6));
        assert!(FLAT_FALLBACKS.get() > 0);

        // Review 3: cutoff boundary on e_original (ratio 0.0100000000137 > 0.01).
        let f3_box = Probe::Box(Bounds {
            min: [2.113248642051871, -20.1, 0.0],
            max: [10.0, -1.8171717170717172, 30.0],
        });
        assert!((common_volume(&e_solid, &f3_box).unwrap() - 43.257636295679).abs() < 1e-9);
        assert!(!fills_at_most(&e_solid, &f3_box, 0.01));
    }

    #[test]
    fn cut_cap_fallback_keeps_mains_answer_and_non_flat_or_open_shapes_skip_cuts() {
        // Point 4: Astra's 4,097-corner zigzag prism on e_different_gauss_arms (> 16,384 cuts).
        let (s0, s1) = (5.0 - 5.0 / 3.0f64.sqrt(), 5.0 + 5.0 / 3.0f64.sqrt());
        let e2_part = flat_prism_part(
            &[
                [-5.0, -30.0],
                [s0, -30.0],
                [s0, -20.0],
                [-2.0, -20.0],
                [-2.0, -2.0],
                [12.0, -2.0],
                [12.0, 2.0],
                [-2.0, 2.0],
                [-2.0, 20.0],
                [s1, 20.0],
                [s1, 30.0],
                [-5.0, 30.0],
            ],
            -5.0,
            35.0,
        );
        let e2 = Classifier::for_solid(&e2_part, 0);
        let n = 4097usize;
        let mut yz = Vec::with_capacity(n + 3);
        yz.push([-10.0, 0.0]);
        for i in 0..=n {
            yz.push([
                10.0 + 0.1 * ((i % 2) as f64),
                30.0 * (i as f64) / (n as f64),
            ]);
        }
        yz.push([-10.0, 30.0]);
        let m = yz.len();
        let edges = (0..m)
            .map(|i| {
                line_edge(
                    [0.0, yz[i][0], yz[i][1]],
                    [0.0, yz[(i + 1) % m][0], yz[(i + 1) % m][1]],
                    (i, (i + 1) % m),
                )
            })
            .collect();
        let lp = crate::brep::Loop::new((0..m).map(|i| (i, true)).collect());
        let frame = Frame::new([0.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let sheet = crate::Part::new(
            vec![crate::brep::Face::new(Surface::Plane { frame }, vec![lp])],
            edges,
            vec![],
        );
        let zig = crate::sweep::extrude_face(&sheet, 0, [0.0; 3], [10.000001, 0.0, 0.0]).unwrap();
        let zig_probe = Probe::Solid(RayCaster::for_solid(&zig, 0));
        FLAT_FALLBACKS.set(0);
        let got_zig = common_volume(&e2, &zig_probe).unwrap();
        assert!(FLAT_FALLBACKS.get() > 0);
        assert!((got_zig - 1200.00012).abs() < 1e-5, "{got_zig}");
        FLAT_FALLBACKS.set(0);
        assert!(fills_at_most(&e2, &zig_probe, 0.25));
        assert!(FLAT_FALLBACKS.get() > 0);

        // Point 5: curved solid, curved probes, several solids and open shells enter 0 times.
        let flat_part = box_part([0.0, 0.0, 0.0], [4.0, 4.0, 4.0]);
        let flat = Classifier::for_solid(&flat_part, 0);
        let bx = Probe::Box(Bounds {
            min: [-1.0, -1.0, -1.0],
            max: [2.0, 2.0, 2.0],
        });
        let cyl_part = cylinder_part(2.0, 0.0, 4.0);
        let cyl = Classifier::for_solid(&cyl_part, 0);
        let mut curved_prism = box_prism([-1.0, -1.0, -1.0], [2.0, 2.0, 2.0]);
        curved_prism.loops[0][0].straight = false;
        let multi_part = tiered_polygons(2);
        let multi = Classifier::new(&multi_part);
        let open_sheet = crate::Part::new(
            vec![flat_part.faces[0].clone()],
            flat_part.edges.clone(),
            vec![],
        );
        let mut uncapped_faces = flat_part.faces[..5].to_vec();
        for f in &mut uncapped_faces {
            f.solid = Some(0);
        }
        let uncapped = crate::Part::new(
            uncapped_faces,
            flat_part.edges.clone(),
            vec![crate::brep::Solid::new((0..5).collect())],
        );

        FLAT_CUT_PASSES.set(0);
        let _ = common_volume(&cyl, &bx);
        let _ = common_volume(&flat, &Probe::Prism(curved_prism));
        let _ = common_volume(&flat, &Probe::Solid(RayCaster::for_solid(&cyl_part, 0)));
        let _ = common_volume(&multi, &bx);
        let _ = common_volume(&Classifier::new(&open_sheet), &bx);
        let _ = common_volume(&Classifier::for_solid(&uncapped, 0), &bx);
        assert_eq!(FLAT_CUT_PASSES.get(), 0);

        let _ = common_volume(&flat, &bx);
        assert!(FLAT_CUT_PASSES.get() > 0);
    }

    fn two_ring_solid(rings: &[(Vec<V3>, Vec<V3>)], (z0, z1): (f64, f64)) -> crate::Part {
        let (mut edges, mut bot, mut top, mut faces, mut vb) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0);
        for (r0, r1) in rings {
            let (n, eb) = (r0.len(), edges.len());
            for r in [r0, r1] {
                for i in 0..n {
                    edges.push(line_edge(r[i], r[(i + 1) % n], (vb + i, vb + (i + 1) % n)));
                }
                vb += n;
            }
            let (et, ev) = (eb + n, edges.len());
            for i in 0..n {
                edges.push(line_edge(r0[i], r1[i], (vb - 2 * n + i, vb - n + i)));
            }
            bot.push(crate::brep::Loop::new(
                (0..n).rev().map(|i| (eb + i, false)).collect(),
            ));
            top.push(crate::brep::Loop::new(
                (0..n).map(|i| (et + i, true)).collect(),
            ));
            for i in 0..n {
                let j = (i + 1) % n;
                let u = geom::unit(geom::sub(r0[j], r0[i])).unwrap();
                let nz = geom::unit(geom::cross(u, geom::sub(r1[i], r0[i]))).unwrap();
                let frame = Frame::new(r0[i], u, geom::cross(nz, u), nz);
                let lp = crate::brep::Loop::new(vec![
                    (eb + i, true),
                    (ev + j, true),
                    (et + i, false),
                    (ev + i, false),
                ]);
                faces.push(crate::brep::Face::new(Surface::Plane { frame }, vec![lp]));
            }
        }
        for (z, lps, rev) in [(z0, bot, true), (z1, top, false)] {
            let frame = Frame::new(
                [0.0, 0.0, z],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            );
            let mut f = crate::brep::Face::new(Surface::Plane { frame }, lps);
            f.reversed = rev;
            faces.push(f);
        }
        let nf = faces.len();
        faces.iter_mut().for_each(|f| f.solid = Some(0));
        crate::Part::new(
            faces,
            edges,
            vec![crate::brep::Solid::new((0..nf).collect())],
        )
    }

    /// Arms ending some 1e-12 mm apart leave panels too thin for a sample to clear, across a
    /// slice or in height. They neither send the query back nor make an empty probe seem touched.
    #[test]
    fn a_panel_thinner_than_rounding_neither_falls_back_nor_counts() {
        let query = |pts: &[[f64; 2]], turned: &[f64], z: (f64, f64), min: V3, max: V3| {
            let mut part = flat_prism_part(pts, z.0, z.1);
            turn_sides(&mut part, turned);
            let solid = Classifier::for_solid(&part, 0);
            let probe = Probe::Box(Bounds { min, max });
            let at_most = |limit| fills_at_most(&solid, &probe, limit);
            (
                common_volume(&solid, &probe).unwrap(),
                at_most(0.0),
                at_most(0.7),
            )
        };
        let arms = |s: f64, t: f64, back: f64, x0: f64, x1: f64| {
            vec![
                [x0, -24.0],
                [s, -24.0],
                [s, -19.0],
                [back, -19.0],
                [back, -9.0],
                [x1, -9.0],
                [x1, 9.0],
                [back, 9.0],
                [back, 15.0],
                [t, 15.0],
                [t, 18.0],
                [back, 18.0],
                [back, 20.0],
                [s, 20.0],
                [s, 24.0],
                [x0, 24.0],
            ]
        };
        let s = 3.0 - 3.0 / 3f64.sqrt();
        let across = arms(s, s + 5e-12, -2.0, -12.0, 12.0);
        for z in [0.0, -10.0] {
            let (min, max) = ([0.0, -12.0, z - 5.0], [6.0, 12.0, z + 25.0]);
            let (v, _, most) = query(&across, &[], (z - 20.0, z + 40.0), min, max);
            assert!((v - 3240.0).abs() < 1e-6 && !most, "{v}");
        }
        // The longest side of the probe, along which slices are taken, crosses the arms' ends.
        let s = -15.0 / 3f64.sqrt();
        for gap in [4e-12, 5e-12] {
            let tall = arms(s, s + gap, -20.0, -30.0, 30.0);
            for z in [30.0, 0.0] {
                let (min, max) = ([-15.0, -12.0, z], [15.0, 12.0, z + 6.0]);
                let (v, _, most) = query(&tall, &[], (z - 12.0, z + 12.0), min, max);
                assert!((v - 3240.0).abs() < 1e-6 && !most, "{v}");
            }
        }

        let (a, x, t) = (1.662286759728529, 1.662286759729163, 1.662286759731529);
        let path = vec![
            [-2.0, -23.0],
            [a, -23.0],
            [a, -21.0],
            [-2.0, -21.0],
            [-2.0, -19.0],
            [x, -19.0],
            [x, -16.0],
            [-2.0, -16.0],
            [-2.0, -14.0],
            [0.5, -14.0],
            [0.5, -12.5],
            [-2.0, -11.5],
            [-2.0, 14.0],
            [x, 14.0],
            [x, 16.0],
            [-2.0, 16.0],
            [-2.0, 18.0],
            [t, 18.0],
            [t, 21.0],
            [-2.0, 21.0],
        ];
        let mut empty = path.clone();
        empty.extend([
            [-2.0, 22.0],
            [12.0, 22.0],
            [12.0, 24.0],
            [-12.0, 24.0],
            [-12.0, -24.0],
            [-2.0, -24.0],
        ]);
        let mut full: Vec<_> = path.into_iter().rev().collect();
        full.extend([
            [-12.0, -23.0],
            [-12.0, -24.0],
            [12.0, -24.0],
            [12.0, 24.0],
            [-12.0, 24.0],
            [-12.0, 21.0],
        ]);
        let (min, max) = ([0.0, -12.0, -15.0], [6.0, 12.0, 15.0]);
        assert_eq!(
            query(&empty, &[-19.0, -16.0], (-30.0, 30.0), min, max),
            (0.0, true, true)
        );
        assert_eq!(
            query(&full, &[14.0, 16.0], (-30.0, 30.0), min, max),
            (4320.0, false, false)
        );
    }

    /// Ranges between a shape's own corners are sampled however thin: many add up, and one may
    /// hold all there is.
    #[test]
    fn thin_ranges_between_the_shapes_own_corners_count() {
        let mut steps = vec![[-3.0, -100.0], [3.0, -100.0], [3.0, 20.0]];
        steps.extend((0..=1500).rev().map(|i| {
            let i = f64::from(i);
            [0.75 + (i - 750.0) * 1.9e-9, 45.0 - 25.0 * i / 1500.0]
        }));
        steps.extend([[-1.0, 45.0], [-1.0, 100.0], [-3.0, 100.0]]);
        let part = flat_prism_part(&steps, -200.0, 200.0);
        let probe = Probe::Box(Bounds {
            min: [0.0, -50.0, -100.0],
            max: [1.5, 50.0, 100.0],
        });
        let v = common_volume(&Classifier::for_solid(&part, 0), &probe).unwrap();
        assert!((v - 24750.0).abs() < 1e-6, "{v}");

        let tip = [
            [-1.0, -100.0],
            [1.0, -100.0],
            [1.0, -90.0],
            [0.28, -90.0],
            [0.25, -49.999998],
            [0.22, -90.0],
            [-0.4, -90.0],
            [-0.4, 100.0],
            [-1.0, 100.0],
        ];
        let part = flat_prism_part(&tip, -200.0, 200.0);
        let probe = Probe::Box(Bounds {
            min: [0.0, -50.0, -100.0],
            max: [0.5, 50.0, 100.0],
        });
        let solid = Classifier::for_solid(&part, 0);
        assert!(common_volume(&solid, &probe).unwrap() > 0.0);
        assert!(!fills_at_most(&solid, &probe, 0.0));
    }

    /// Teeth ending some 2e-9 mm apart, beside the probe, leave as many thin panels out of each
    /// slice. Together they stay within the allowance, or the query is answered without cuts.
    #[test]
    fn all_the_panels_left_out_stay_within_the_allowance() {
        let s = 3.0 - 3.0 / 3f64.sqrt();
        for (teeth, apart, cut) in [(500, 1.9e-9, true), (512, 1.96e-9, false)] {
            let mut pts = vec![[-12.0, -24.0], [s, -24.0], [s, -19.0], [-2.0, -19.0]];
            pts.extend([[-2.0, -9.0], [12.0, -9.0], [12.0, 9.0], [-2.0, 9.0]]);
            for i in 0..teeth {
                let x = s + f64::from(i - teeth / 2) * apart;
                let y = 13.0 + 0.04 * f64::from(i);
                pts.extend([[-2.0, y], [x, y], [x, y + 0.02], [-2.0, y + 0.02]]);
            }
            pts.extend([[-2.0, 40.0], [-12.0, 40.0]]);
            let part = flat_prism_part(&pts, -20.0, 40.0);
            let solid = Classifier::for_solid(&part, 0);
            let probe = Probe::Box(Bounds {
                min: [0.0, -12.0, -5.0],
                max: [6.0, 12.0, 25.0],
            });
            FLAT_FALLBACKS.set(0);
            let v = common_volume(&solid, &probe).unwrap();
            assert_eq!(FLAT_FALLBACKS.get() == 0, cut);
            // 1e-6 mm times the probe's surface.
            assert!(!cut || (v - 3240.0).abs() < 2.088e-3, "{v}");
        }
    }

    /// A probe so narrow that its inset is left out whole, an arm ending beside its middle, is
    /// still exactly full where it stands out of the solid by less than the inset.
    #[test]
    fn a_full_probe_left_out_whole_is_still_full() {
        let x = 4.0 + 1.0005e-6;
        let pts = [
            [-12.0, -24.0],
            [12.0, -24.0],
            [12.0, 9.0],
            [-2.0, 9.0],
            [-2.0, 15.0],
            [x, 15.0],
            [x, 18.0],
            [-12.0, 18.0],
        ];
        let part = flat_prism_part(&pts, -20.0, 40.0);
        let solid = Classifier::for_solid(&part, 0);
        let probe = Probe::Box(Bounds {
            min: [4.0, -6.0, -5.0],
            max: [4.0 + 2.001e-6, 9.0000005, 25.0],
        });
        let whole = probe_volume(&probe).unwrap();
        assert_eq!(common_volume(&solid, &probe), Some(whole));
        assert!(!fills_at_most(&solid, &probe, 0.9999999));
    }

    /// A cut skipped because it falls on the end of its range leaves the sample on the edge, and
    /// how near counts as "on the end" grows with the part's coordinates. Wherever the part lies,
    /// such a sample isn't trusted.
    #[test]
    fn a_sample_whose_cut_is_skipped_is_not_trusted_far_from_the_origin() {
        let (a, r, s) = (5.9999, 5.99992163248654, 5.999904571482307);
        let at = |b: f64, d: [f64; 3]| {
            let pts = [
                [-12.0, -24.0],
                [r, -24.0],
                [r, -21.0],
                [-2.0, -21.0],
                [-2.0, -19.0],
                [s, -19.0],
                [s, -16.0],
                [-2.0, -16.0],
                [-2.0, -b],
                [a, -b],
                [a, b],
                [-2.0, b],
                [-2.0, 16.0],
                [s, 16.0],
                [s, 19.0],
                [-2.0, 19.0],
                [-2.0, 21.0],
                [12.0, 21.0],
                [12.0, 24.0],
                [-12.0, 24.0],
            ]
            .map(|[x, y]| [x + d[0], y + d[1]]);
            let mut part = flat_prism_part(&pts, d[2] - 30.0, d[2] + 30.0);
            turn_sides(&mut part, &[d[1] - 19.0, d[1] - 16.0]);
            let probe = Probe::Box(Bounds {
                min: [d[0], d[1] - 12.0, d[2] - 15.0],
                max: [d[0] + 6.0, d[1] + 12.0, d[2] + 15.0],
            });
            let solid = Classifier::for_solid(&part, 0);
            (
                common_volume(&solid, &probe).unwrap(),
                fills_at_most(&solid, &probe, if b > 1.0 { 0.7 } else { 0.01 }),
            )
        };
        for off in [0.0, 1e3, 1e4, 1e6, 2e8] {
            for axis in 0..3 {
                let mut d = [0.0; 3];
                d[axis] = off;
                for (b, exact) in [(8.40013, 3023.99639922), (0.12, 43.19928)] {
                    let (v, fills) = at(b, d);
                    // Half of 1e-6 mm times the probe's surface.
                    assert!((v - exact).abs() < 1.044e-3, "{b} {d:?}: {v}");
                    assert!(fills || (axis < 2 && off > 1e6), "{b} {d:?}: {v}");
                }
            }
        }
    }

    #[test]
    fn second_flat_review_diamonds_inset_heights_and_small_probe_edge_work() {
        // Findings 1 & 2: diamond through-holes at |nd| = 1e-12, including 1.4 nm holes + 513 notches.
        let build_diamonds = |d: f64, w: f64, b: f64, xs: &[f64], notches: usize| {
            let h = 1e12 * d;
            let (z0, z1) = (-4.0 * h, 4.0 * h);
            let (g, sl) = (
                b + (w - b) * (0.5 + 0.5 / 3.0f64.sqrt()),
                1e-6 * 3.0f64.sqrt() / (2.0 * h),
            );
            let ring_at = |z: f64| {
                let mut r = vec![
                    [-2.0 * w, -1.25 * h, z],
                    [b, -1.25 * h, z],
                    [b, 1.125 * h, z],
                    [2.0 * w, 1.125 * h, z],
                ];
                for i in 0..notches {
                    let y0 = (1.13 + 0.0002 * (i as f64)) * h;
                    let x = g + 2.30e-6 + 1.2e-9 * (i as f64) - z * sl;
                    r.extend([
                        [2.0 * w, y0, z],
                        [x, y0, z],
                        [x, y0 + 0.1, z],
                        [2.0 * w, y0 + 0.1, z],
                    ]);
                }
                r.extend([[2.0 * w, 1.25 * h, z], [-2.0 * w, 1.25 * h, z]]);
                r
            };
            let mut rings = vec![(ring_at(z0), ring_at(z1))];
            for &x in xs {
                let hr = [[x - d, 0.0], [x, h], [x + d, 0.0], [x, -h]];
                rings.push((
                    hr.map(|[px, py]| [px, py, z0]).to_vec(),
                    hr.map(|[px, py]| [px, py, z1]).to_vec(),
                ));
            }
            let probe = Probe::Box(Bounds {
                min: [0.0, -0.625 * h, -2.0 * h],
                max: [w, 0.625 * h, 2.0 * h],
            });
            (
                two_ring_solid(&rings, (z0, z1)),
                probe,
                5.0 * h * h * (b - 5.5 * d),
            )
        };
        let d1 = 3.0 * 2.0f64.powi(-22);
        for (b, xs, lim) in [
            (7.000001, [0.25, 0.5, 0.75, 1.0], 0.7),
            (0.100001, [0.02, 0.04, 0.06, 0.08], 0.01),
        ] {
            let (part, probe, want) = build_diamonds(d1, 10.0, b, &xs, 0);
            let clf = Classifier::for_solid(&part, 0);
            assert!((common_volume(&clf, &probe).unwrap() - want).abs() < 1e-1);
            assert!(fills_at_most(&clf, &probe, lim));
        }
        let d2 = 2.0f64.powi(-28);
        let xs2 = [1, 2, 3, 4].map(|i| (i as f64) * 0.125 / 8.0);
        let (p2, pr2, want2) = build_diamonds(d2, 0.125, 0.087500003, &xs2, 513);
        let clf2 = Classifier::for_solid(&p2, 0);
        FLAT_FALLBACKS.set(0);
        assert!((common_volume(&clf2, &pr2).unwrap() - want2).abs() < 1e-5);
        assert!(fills_at_most(&clf2, &pr2, 0.7));
        assert!(FLAT_FALLBACKS.get() > 0);

        // Finding 3: X-longest inset-empty (Z = 0..4) and inset-full (Z = 0..2) wedges on E-shape.
        let s0 = 5.0 - 5.0 / 3.0f64.sqrt();
        let e_part = flat_prism_part(
            &[
                [-5.0, -30.0],
                [s0, -30.0],
                [s0, -20.0],
                [-2.0, -20.0],
                [-2.0, -2.0],
                [12.0, -2.0],
                [12.0, 2.0],
                [-2.0, 2.0],
                [-2.0, 20.0],
                [s0, 20.0],
                [s0, 30.0],
                [-5.0, 30.0],
            ],
            -5.0,
            35.0,
        );
        let e_solid = Classifier::for_solid(&e_part, 0);
        let a = -1e-6 / 3.0f64.sqrt();
        let w_empty = [
            [a, 1.99999896],
            [10.0 + a, 1.99999996],
            [10.0 + a, 7.0],
            [a, 7.0],
        ];
        let w_full = [
            [a, -1.0],
            [10.0 + a, -1.0],
            [10.0 + a, 2.00000004],
            [a, 2.00000104],
        ];
        for (quad, z1, want, lim, ok) in [
            (w_empty, 4.0, 0.0000216, 0.0, false),
            (w_full, 2.0, 60.0, 0.9999999, true),
        ] {
            let mut rev = quad;
            rev.reverse();
            for q in [quad, rev] {
                let pr = xy_prism(&q, 0.0, z1);
                assert!((common_volume(&e_solid, &pr).unwrap() - want).abs() < 1e-9);
                assert_eq!(fills_at_most(&e_solid, &pr, lim), ok);
            }
        }

        // Finding 4: 1,024-tooth finned extrusion (12,294 edges) small-probe edge work counts.
        let mut fin_xy = vec![[0.0, 0.0], [256.0, 0.0], [256.0, 4.0]];
        for i in (0..1024).rev() {
            let x0 = (i as f64) * 0.25;
            fin_xy.extend([[x0 + 0.125, 4.0], [x0 + 0.125, 7.0], [x0, 7.0]]);
            if i > 0 {
                fin_xy.push([x0, 4.0]);
            }
        }
        let fin_part = flat_prism_part(&fin_xy, -5.0, 305.0);
        assert!(fin_part.edges.len() > 12_000);
        let fin_clf = Classifier::for_solid(&fin_part, 0);
        let base_p = box_part([10.01, 1.0, 0.0], [11.01, 2.0, 3.0]);
        let base_probe = Probe::Solid(RayCaster::for_solid(&base_p, 0));
        FLAT_EDGES_SCANNED.set(0);
        assert_eq!(
            common_volume(&fin_clf, &base_probe),
            probe_volume(&base_probe)
        );
        assert!((probe_volume(&base_probe).unwrap() - 3.0).abs() < 1e-12);
        assert!(!fills_at_most(&fin_clf, &base_probe, 0.5));
        assert_eq!(FLAT_EDGES_SCANNED.get(), 0);

        let teeth_p = box_part([10.01, 3.5, 0.0], [11.01, 4.5, 3.0]);
        let teeth_probe = Probe::Solid(RayCaster::for_solid(&teeth_p, 0));
        assert!((common_volume(&fin_clf, &teeth_probe).unwrap() - 2.25).abs() < 1e-9);
        let moved_clf = fin_clf;
        FLAT_EDGES_SCANNED.set(0);
        assert!((common_volume(&moved_clf, &teeth_probe).unwrap() - 2.25).abs() < 1e-9);
        assert!(!fills_at_most(&moved_clf, &teeth_probe, 0.5));
        assert!(FLAT_EDGES_SCANNED.get() > 0 && FLAT_EDGES_SCANNED.get() < 256);
    }

    /// #858: a prism wholly inside a solid is shared whole, wherever the two stand. Its area came
    /// from products of absolute coordinates; far out those leave nothing of it, and it gave 0.
    #[test]
    fn a_prism_keeps_its_area_far_from_the_origin() {
        let cube = fixture("../../../../tests/fixtures/ties/cube.step");
        let b = cube.solid_bounds(0);
        let edge = b.max[0] - b.min[0];
        let near = [0, 1, 2].map(|k| b.min[k] + 0.25 * edge);
        // Offsets a binary fraction holds exactly, so that the same prism is asked each time.
        for (off, side) in [
            (0.0, 0.25),
            (2f64.powi(20) + 1.0, 2f64.powi(-10)),
            (2f64.powi(27), 0.25),
        ] {
            let moved = cube
                .transformed(&[[1., 0., 0., off], [0., 1., 0., off], [0., 0., 1., 0.]])
                .unwrap();
            let solid = Classifier::for_solid(&moved, 0);
            let side = side * edge;
            let min = [near[0] + off, near[1] + off, near[2]];
            let prism = box_prism(min, min.map(|x| x + side));
            assert!((prism.area() / (side * side) - 1.0).abs() < 1e-9, "{off}");
            let probe = Probe::Prism(prism);
            let shared = common_volume(&solid, &probe).unwrap();
            assert!(
                (shared / side.powi(3) - 1.0).abs() < 1e-9,
                "{off}: {shared}"
            );
            assert!(!fills_at_most(&solid, &probe, 0.5), "{off}");
        }
    }
}
