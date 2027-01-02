//! What a slot, a pocket and a channel each are, given the faces and the reductions
//! (`quiddity._recess_core`). Each family scans one solid: pair facing walls on one axis,
//! recover the recesses whose walls do not pair (obround ends, corner notches), and reduce the
//! candidates to features. `candidate` is a through-void between two walls; `floored_candidate`
//! the same read with a floor found, which makes a pocket (bounded) or a channel (open at both
//! ends of its solid).

#[path = "recess_floor_blends.rs"]
mod floor_blends;

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// Shared by slot, pocket and refusal discovery. Validity depends on run mode,
/// so a context reused across strict/degraded queries keeps separate results.
#[derive(Default)]
pub(super) struct FloorBlendAnalysisCache([std::sync::OnceLock<floor_blends::Analysis>; 2]);

impl FloorBlendAnalysisCache {
    fn get_or_init(
        &self,
        analyse: impl FnOnce() -> floor_blends::Analysis,
    ) -> &floor_blends::Analysis {
        self.0[usize::from(super::evidence::local_degradation())].get_or_init(analyse)
    }
}

use super::Context;
use super::evidence::common_valid_solid;
use super::graph;
use super::placed::{Grid, Placed};
use super::policy::round_measurement;
use super::recess_faces::{
    Cylinder, FLOOR_TOL, Face, Footprint, MERGE_TOL, center, cylinder_faces, end_cap_cover,
    fills_end, footprint, has_floor, overlap_len, planar_faces, union_bb,
};
use super::recess_obround::{
    CompetingCaps, extend_obround_proposals, pockets_from_ends, slots_from_ends,
};
use super::recess_radii::with_proved_corner_radius;
use super::recess_records::{AXES, Channel, Pocket, Recess, Slot};
use super::recess_reduce::{Proposal, collapse_collinear_proposals, merge_proposals_in};
use super::regions::{Strip, WALL_SLACK, covers_gap, cut_gap};
use super::volume_probe::{Spans, prism_is_empty};
use super::wire_seed::{inner_wires, wire_seed};
use crate::kernel::brep::{Arc, Part};
use crate::kernel::geom::{Bounds, COORD_FLOOR};
use crate::kernel::py;

/// Overlaps within this fraction are a tie between length and depth, broken by the part.
const LENGTH_TIE_FRAC: f64 = 0.05;
/// A recess spanning this much of its solid along its length is open, not bounded.
const SLOT_MAX_SPAN_FRAC: f64 = 0.9;

/// The face-graph reads of one scan, each computed once (`FaceGraph`'s caches): neighbours,
/// arcs (symmetric, so cached per unordered pair) and smooth regions.
struct Graph<'a> {
    part: &'a Part,
    neighbours: RefCell<HashMap<usize, Rc<Vec<usize>>>>,
    arcs: RefCell<HashMap<(usize, usize), Option<Arc>>>,
    smooth: RefCell<HashMap<usize, Rc<BTreeSet<usize>>>>,
}

impl<'a> Graph<'a> {
    fn new(part: &'a Part) -> Self {
        Graph {
            part,
            neighbours: RefCell::default(),
            arcs: RefCell::default(),
            smooth: RefCell::default(),
        }
    }

    fn neighbours(&self, face: usize) -> Rc<Vec<usize>> {
        if let Some(n) = self.neighbours.borrow().get(&face) {
            return n.clone();
        }
        let n = Rc::new(self.part.neighbours(face));
        self.neighbours.borrow_mut().insert(face, n.clone());
        n
    }

    fn arc(&self, a: usize, b: usize) -> Option<Arc> {
        let key = (a.min(b), a.max(b));
        if let Some(&arc) = self.arcs.borrow().get(&key) {
            return arc;
        }
        let arc = self.part.arc(a, b);
        self.arcs.borrow_mut().insert(key, arc);
        arc
    }

    fn is_planar(&self, face: usize) -> bool {
        graph::is_planar(self.part, face)
    }

    fn span(&self, face: usize, axis: usize) -> (f64, f64) {
        graph::span(self.part, face, axis)
    }

    /// The maximal region reachable across smooth arcs only (`FaceGraph.smooth_region`).
    fn smooth_region(&self, face: usize) -> Rc<BTreeSet<usize>> {
        if let Some(r) = self.smooth.borrow().get(&face) {
            return r.clone();
        }
        let mut found = BTreeSet::from([face]);
        let mut pending = vec![face];
        while let Some(current) = pending.pop() {
            for &n in self.neighbours(current).iter() {
                if !found.contains(&n) && self.arc(current, n) == Some(Arc::Smooth) {
                    found.insert(n);
                    pending.push(n);
                }
            }
        }
        let region = Rc::new(found);
        let mut cache = self.smooth.borrow_mut();
        for &member in region.iter() {
            cache.insert(member, region.clone());
        }
        region
    }
}

/// Assign run/depth from intrinsic extents; an unresolved geometric tie refuses.
fn slot_axes(axes: [usize; 2], overlaps: [f64; 2], envelope: [f64; 3]) -> Option<(usize, usize)> {
    let [a, b] = axes;
    let difference = overlaps[0] - overlaps[1];
    let near = difference.abs() <= LENGTH_TIE_FRAC * overlaps[0].max(overlaps[1]);
    let score = if near && (envelope[a] - envelope[b]).abs() > COORD_FLOOR {
        envelope[a] - envelope[b]
    } else {
        difference
    };
    if score.abs() <= COORD_FLOOR {
        return None;
    }
    Some(if score > 0.0 { (a, b) } else { (b, a) })
}

/// An orthogonal polygon extruded between two caps. Keep the actual side
/// rectangles in plane order so finding a crossing takes a binary search.
struct Extrusion {
    depth: usize,
    planes: [Vec<Bounds>; 3],
}

impl Extrusion {
    /// Keep the crossing and its samples clear of the probe ends and nearby edges.
    /// With coordinates within ±1000 mm, rays.rs `RayCaster::with_geometry` sets
    /// `edge_tol` to max(4 × sampling.rs `CHORD_TOLERANCE`, diagonal × 1e-9)
    /// = 0.0008 mm. Its separate `OVERSHOOT_BANDS` check needs an edge deviation
    /// above geom.rs `COORD_FLOOR` (1e-6 mm), absent on these Cartesian planes.
    /// Both volume_probe.rs `inset_prism` and volume.rs `inset_in` draw in by
    /// `COORD_FLOOR` per end. Even after both insets the nearest sample in
    /// volume.rs `cut_gauss` (`GAUSS4`, over 6% in) clears 0.0011 mm.
    /// `integration_breaks` passes `sorted_breaks` 1e-9 times the span, at
    /// most 0.000002 mm here, so it cannot merge away a gap this wide.
    const MIN_GAP: f64 = 0.02;

    fn new(scan: &Scan<'_, '_>) -> Option<Self> {
        use crate::kernel::geom::{Curve, Surface};
        let part = scan.ctx.part;
        if scan.faces.len() != part.solids[scan.solid].faces.len() {
            return None;
        }
        let mut caps = scan.faces.iter().filter(|f| {
            part.faces[f.node]
                .loops
                .first()
                .is_some_and(|lp| lp.edges.len() > 4)
        });
        let (a, b) = (caps.next()?, caps.next()?);
        let d = a.axis?;
        if b.axis != Some(d) || caps.next().is_some() || a.bb.min[d] == b.bb.min[d] {
            return None;
        }
        let mut planes: [Vec<Bounds>; 3] = Default::default();
        let axial = |v: [f64; 3]| {
            v.iter().filter(|&&x| x != 0.).count() == 1 && v.iter().any(|x| x.abs() == 1.)
        };
        for f in &scan.faces {
            let k = f.axis?;
            let face = &part.faces[f.node];
            let (Surface::Plane { frame }, [lp]) = (&face.surface, &face.loops[..]) else {
                return None;
            };
            // Exact Cartesian frames and closed, alternating straight runs.
            // Each quad must join corresponding edges of the two caps.
            let edge_count = if k == d { scan.faces.len() - 2 } else { 4 };
            if lp.vertex.is_some()
                || lp.edges.len() != edge_count
                || ![frame.x, frame.y, frame.z].into_iter().all(axial)
                || crate::kernel::geom::cross(frame.x, frame.y) != frame.z
                || !frame.origin.iter().all(|x| x.abs() <= 1000.)
            {
                return None;
            }
            let mut bounds = Bounds::empty();
            for (i, &(id, forward)) in lp.edges.iter().enumerate() {
                let e = &part.edges[id];
                let (next, sense) = lp.edges[(i + 1) % lp.edges.len()];
                let next = &part.edges[next];
                let p = if forward { e.end } else { e.start };
                let axis = (0..3).find(|&j| e.start[j] != e.end[j])?;
                let Curve::Line { origin, dir } = e.curve else {
                    return None;
                };
                let start = if sense { next.start } else { next.end };
                let neighbours = &part.edge_faces()[id];
                if p != start
                    || next.start[axis] != next.end[axis]
                    || p[k] != frame.origin[k]
                    || !p.iter().all(|x| x.abs() <= 1000.)
                    || e.samples != [e.start, e.end]
                    || !(dir[axis].is_normal() && origin[axis].is_finite())
                    || (0..3).any(|j| {
                        j != axis && (e.start[j] != e.end[j] || origin[j] != p[j] || dir[j] != 0.)
                    })
                    || neighbours.len() != 2
                    || (k != d
                        && axis != d
                        && !neighbours.contains(&a.node)
                        && !neighbours.contains(&b.node))
                {
                    return None;
                }
                bounds.add(p);
            }
            if bounds != f.bb || part.domain(f.node).is_none() {
                return None;
            }
            planes[k].push(bounds);
        }
        // The alternating corners put every vertex on three face planes.
        for (k, ps) in planes.iter_mut().enumerate() {
            ps.sort_by(|a, b| a.min[k].total_cmp(&b.min[k]));
            if ps
                .windows(2)
                .any(|w| w[0].min[k] != w[1].min[k] && w[1].min[k] - w[0].min[k] < Self::MIN_GAP)
            {
                return None;
            }
        }
        part.solid_is_geometrically_valid(scan.solid)
            .then_some(Self { depth: d, planes })
    }

    /// A unique side spanning the strip puts material on one side of the
    /// crossing throughout the run. The run is longest, so volume.rs
    /// `slice_axes` casts rays along width or depth. Width rays cross the
    /// side directly. For depth rays the side's long edges split the strip
    /// at the crossing and rays on one side hit both caps. `MIN_GAP` keeps
    /// that split through `sorted_breaks` and the chord above the 1e-9 mm
    /// floor in `measured_in_frame`. Either way the probe cannot report empty.
    fn blocks(&self, spans: Spans, long: usize) -> bool {
        let d = self.depth;
        if long == d || spans[d] != (self.planes[d][0].min[d], self.planes[d][1].min[d]) {
            return false;
        }
        let w = 3 - long - d;
        let (lo, hi) = spans[w];
        let run = spans[long];
        let length = run.1 - run.0;
        let sides = &self.planes[w];
        let i = sides.partition_point(|s| s.min[w] <= lo);
        let Some(side) = sides.get(i) else {
            return false;
        };
        let ends = &self.planes[long];
        let j = ends.partition_point(|s| s.min[long] <= run.0);
        length > (hi - lo).max(spans[d].1 - spans[d].0) + COORD_FLOOR
            && side.min[w] - lo >= Self::MIN_GAP
            && hi - side.min[w] >= Self::MIN_GAP
            && sides.get(i + 1).is_none_or(|s| s.min[w] != side.min[w])
            && (side.min[long], side.max[long]) == run
            && ends.get(j).is_some_and(|s| s.min[long] == run.1)
    }
}

/// One solid's scan: its faces, cylinders, envelope and graph.
struct Scan<'c, 'a> {
    ctx: &'c Context<'a>,
    solid: usize,
    faces: Vec<Face>,
    cylinders: Vec<Cylinder>,
    envelope: Bounds,
    part_ext: [f64; 3],
    graph: Graph<'a>,
    extrusion: OnceCell<Option<Extrusion>>,
    /// The walls that round cuts part, once [`Scan::walls_by_axis`] has joined them (#714).
    joined: OnceCell<Vec<Joined>>,
}

impl<'c, 'a> Scan<'c, 'a> {
    fn new(ctx: &'c Context<'a>, solid: usize) -> Self {
        let part = ctx.part;
        let envelope = super::solid_properties::bounding_box(part, solid);
        Scan {
            ctx,
            solid,
            faces: planar_faces(part, solid),
            cylinders: cylinder_faces(part, solid),
            envelope,
            part_ext: [0, 1, 2].map(|k| envelope.max[k] - envelope.min[k]),
            graph: Graph::new(part),
            extrusion: OnceCell::new(),
            joined: OnceCell::new(),
        }
    }

    /// Walls bucketed by their normal's axis, in first-seen order; an oblique wall has no
    /// axis to pair on and is declined here (ADR 0009). A wall split into coplanar strips is
    /// one wall (#709): see [`Scan::wall_of`].
    fn walls_by_axis(&self) -> Vec<(usize, Vec<Wall>)> {
        let mut by_axis: Vec<(usize, Vec<Wall>)> = Vec::new();
        let mut grouped = BTreeSet::new();
        // Strips beside a countersunk cut: walls only once they are joined.
        let mut loose = BTreeSet::new();
        for f in &self.faces {
            let Some(axis) = f.axis else {
                continue;
            };
            let sunk = !f.wall && self.is_beside_a_sink(f.node);
            if !f.wall && !sunk {
                continue;
            }
            if sunk {
                loose.insert(f.node);
            }
            if grouped.contains(&f.node) {
                continue;
            }
            let wall = self.wall_of(f, axis);
            grouped.extend(wall.members.iter().copied());
            match by_axis.iter_mut().find(|(a, _)| *a == axis) {
                Some((_, walls)) => walls.push(wall),
                None => by_axis.push((axis, vec![wall])),
            }
        }
        if self.cylinders.iter().any(|c| c.concave) {
            for (axis, walls) in &mut by_axis {
                self.join_cut_walls(walls, *axis);
            }
        }
        for (_, walls) in &mut by_axis {
            walls.retain(|w| !w.cuts.is_empty() || !w.members.iter().any(|m| loose.contains(m)));
        }
        self.joined.get_or_init(|| {
            (by_axis.iter().flat_map(|(_, walls)| walls))
                .filter(|w| !w.cuts.is_empty())
                .map(|w| {
                    let cuts = (self.cylinders.iter())
                        .filter(|c| w.cuts.iter().any(|&k| same_cylinder(c, &self.cylinders[k])))
                        .flat_map(|c| self.hole_faces(c))
                        .collect();
                    Joined {
                        strips: w.members.iter().copied().collect(),
                        space: w.face.bb,
                        cuts,
                    }
                })
                .collect()
        });
        by_axis
    }

    /// Whether a planar face has only straight edges but for those a hollow cone cuts into it, and has
    /// one of those.
    fn is_beside_a_sink(&self, face: usize) -> bool {
        use crate::kernel::geom::{Curve, Surface};
        let part = self.ctx.part;
        let sink = |e: usize| {
            part.edge_faces()[e].iter().any(|&f| {
                matches!(part.faces[f].surface, Surface::Cone { .. })
                    && self.graph.arc(face, f) == Some(Arc::Convex)
            })
        };
        let (sunk, rest): (Vec<usize>, Vec<usize>) =
            part.face_edges(face).into_iter().partition(|&e| sink(e));
        let straight = |&e: &usize| matches!(part.edges[e].curve, Curve::Line { .. });
        !sunk.is_empty() && !rest.is_empty() && rest.iter().all(straight)
    }

    /// The faces of the hole that a cut belongs to: those that go on from it round the same axis, as a
    /// counterbore's or a countersink's do, and the flat rings between them.
    fn hole_faces(&self, cut: &Cylinder) -> BTreeSet<usize> {
        let part = self.ctx.part;
        let round = |f: usize| {
            use crate::kernel::geom::Surface::{Cone, Cylinder};
            let (Cylinder { frame, .. } | Cone { frame, .. }) = &part.faces[f].surface else {
                return false;
            };
            frame.z[cut.axis].abs() >= 1.0 - 1e-9
                && (0..3).all(|k| {
                    k == cut.axis || (frame.origin[k] - cut.location[k]).abs() <= COORD_FLOOR
                })
        };
        // A ring lies across the axis, between two of the round faces and within the wider.
        let ring = |f: usize| {
            let across = graph::normal(part, f).is_some_and(|n| n[cut.axis].abs() >= 1.0 - 1e-9);
            let near = self.graph.neighbours(f);
            let (b, mut space) = (part.face_bounds(f), Bounds::empty());
            let rounds = near.iter().filter(|&&o| round(o));
            rounds.for_each(|&o| space.merge(&part.face_bounds(o)));
            across
                && (0..3).filter(|&k| k != cut.axis).all(|k| {
                    b.min[k] >= space.min[k] - COORD_FLOOR && b.max[k] <= space.max[k] + COORD_FLOOR
                })
        };
        let mut out = BTreeSet::from([cut.node]);
        let mut pending = vec![cut.node];
        while let Some(at) = pending.pop() {
            for &f in self.graph.neighbours(at).iter() {
                if !out.contains(&f) && (round(f) || (round(at) && ring(f))) {
                    out.insert(f);
                    pending.push(f);
                }
            }
        }
        out
    }

    /// Strips of one wall that only round cuts into it part are one wall (#714), where that makes the
    /// wall whole: if its end, or that of the wall across, is at a cut too, the strips stay apart, for
    /// together they would give a recess of the wrong length.
    fn join_cut_walls(&self, walls: &mut Vec<Wall>, axis: usize) {
        let pairs = (0..walls.len()).flat_map(|i| (i + 1..walls.len()).map(move |j| (i, j)));
        let mut gaps: Vec<Gap> = pairs
            .filter_map(|(i, j)| self.parting_cut(walls, i, j, axis))
            .collect();
        // Each wall's strips, by their first: joined over the gaps that are left.
        let groups = |gaps: &[Gap]| {
            let mut first: Vec<usize> = (0..walls.len()).collect();
            for gap in gaps {
                let [a, b] = gap.strips.map(|i| first[i]);
                first
                    .iter_mut()
                    .filter(|f| **f == a.max(b))
                    .for_each(|f| *f = a.min(b));
            }
            first
        };
        let first = groups(&gaps);
        let whole = |i: usize, across: usize| {
            let strips = || (0..walls.len()).filter(|&j| first[j] == first[i]);
            let bounds = strips().fold(walls[i].face.bb, |b, j| union_bb(&b, &walls[j].face.bb));
            let ends = (bounds.min[across], bounds.max[across]);
            !strips().any(|j| self.ends_at_a_cut(&walls[j], axis, across, ends))
        };
        gaps.retain(|g| {
            whole(g.strips[0], g.across) && g.opposite.iter().any(|&o| whole(o, g.across))
        });
        if gaps.is_empty() {
            return;
        }
        let first = groups(&gaps);
        for gap in &gaps {
            walls[first[gap.strips[0]]].cuts.push(gap.cut);
        }
        for j in (0..walls.len()).rev().filter(|&j| first[j] != j) {
            let strip = walls.remove(j);
            let wall = &mut walls[first[j]];
            wall.face.bb = union_bb(&wall.face.bb, &strip.face.bb);
            wall.members.extend(strip.members);
            wall.members.sort_unstable();
        }
    }

    /// Whether a strip ends at one of *ends* on a round cut, and not in a rounded corner.
    fn ends_at_a_cut(&self, wall: &Wall, axis: usize, across: usize, ends: (f64, f64)) -> bool {
        let run = 3 - axis - across;
        let strip = strip(&wall.face, axis, across);
        let near = self.wall_neighbours(wall);
        (self.cylinders.iter())
            .filter(|c| c.concave && c.axis == run && near.contains(&c.node))
            .any(|c| {
                let at = |end: f64| {
                    let off = (c.location[axis] - strip.plane).hypot(c.location[across] - end);
                    (off - c.radius).abs() <= WALL_SLACK
                };
                let same = |p: f64, q: f64| (p - q).abs() <= WALL_SLACK;
                (same(strip.across.0, ends.0) && at(ends.0)
                    || same(strip.across.1, ends.1) && at(ends.1))
                    && self.wall_arc(wall, c.node) == Some(Arc::Convex)
            })
    }

    /// The gap between walls *i* and *j*, with the axis across it, and the round cut that both end on,
    /// by its place in `cylinders` ([`cut_gap`]).
    fn parted(
        &self,
        walls: &[Wall],
        i: usize,
        j: usize,
        axis: usize,
    ) -> Option<(usize, (f64, f64), usize)> {
        let (a, b) = (&walls[i].face, &walls[j].face);
        if a.normal[axis] * b.normal[axis] <= 0.0 {
            return None;
        }
        (0..3).filter(|&across| across != axis).find_map(|across| {
            let run = 3 - axis - across;
            let (first, second) = (strip(a, axis, across), strip(b, axis, across));
            let beside = |wall: &Wall| {
                let near = self.wall_neighbours(wall);
                (self.cylinders.iter().enumerate())
                    .filter(|(_, c)| c.concave && c.axis == run && near.contains(&c.node))
                    .find_map(|(k, c)| {
                        let place = [c.location[axis], c.location[across]];
                        Some((cut_gap(&first, &second, place, c.radius)?, k))
                    })
            };
            let (gap, cut) = beside(&walls[i])?;
            beside(&walls[j])?;
            Some((across, gap, cut))
        })
    }

    /// The gap that a round cut leaves between walls *i* and *j*, strips of one wall ([`Scan::parted`]).
    /// The cut must be all that is missing: a wall across that it does not reach covers the gap over the
    /// strips' whole length, with nothing in between. So two recesses with material left between them stay
    /// two, and so do two keyways of one bore, which has no wall across.
    fn parting_cut(&self, walls: &[Wall], i: usize, j: usize, axis: usize) -> Option<Gap> {
        let (across, gap, cut) = self.parted(walls, i, j, axis)?;
        let wall = &walls[i].face;
        let first = strip(wall, axis, across);
        let facing = wall.normal[axis];
        let run = 3 - axis - across;
        // A cut that reaches the wall across, too, goes right through: then the strips are two recesses'.
        let cut_faces: Vec<usize> = (self.cylinders.iter())
            .filter(|c| same_cylinder(c, &self.cylinders[cut]))
            .map(|c| c.node)
            .collect();
        let reached = |w: &Wall| {
            let near = self.wall_neighbours(w);
            cut_faces.iter().any(|f| near.contains(f))
        };
        let opposite: Vec<usize> = (walls.iter().enumerate())
            .filter(|(_, w)| {
                let other = strip(&w.face, axis, across);
                let mut space: Spans = [(0.0, 0.0); 3];
                space[axis] = (first.plane.min(other.plane), first.plane.max(other.plane));
                space[across] = gap;
                space[run] = first.along;
                w.face.normal[axis] * facing < 0.0
                    && (other.plane - first.plane) * facing > COORD_FLOOR
                    && covers_gap(&other, &first, gap)
                    && !reached(w)
                    && prism_is_empty(self.ctx, self.solid, &space, COORD_FLOOR)
            })
            .map(|(o, _)| o)
            .collect();
        (!opposite.is_empty()).then_some(Gap {
            strips: [i, j],
            across,
            cut,
            opposite,
        })
    }

    /// The faces capping one depth end of the recess between two walls ([`end_cap_faces`]). Where a
    /// round cut parts a wall, what the same cut takes from the cap counts as covered, if any of
    /// the cap is left beside it: a pocket is no slot for the hole that takes most of its floor.
    fn end_caps(
        &self,
        walls: [&Wall; 2],
        foot: &Footprint,
        foot_area: f64,
        depth_axis: usize,
        (end, want): (f64, f64),
    ) -> Vec<usize> {
        let (mut covered, selected) = end_cap_cover(&self.faces, foot, depth_axis, end, want);
        // A cap that is itself a wall with a cut counts whole, as the walls do.
        let overlap = |b: &Bounds| {
            let over = |&(k, (lo, hi)): &(usize, (f64, f64))| {
                (b.max[k].min(hi) - b.min[k].max(lo)).max(0.0)
            };
            foot.iter().map(over).product::<f64>()
        };
        let of_caps = (self.joined.get().into_iter().flatten())
            .filter(|w| w.strips.iter().any(|f| selected.contains(f)));
        for wall in of_caps {
            let strips = self.faces.iter().filter(|f| wall.strips.contains(&f.node));
            covered += overlap(&wall.space) - strips.map(|f| overlap(&f.bb)).sum::<f64>();
        }
        let cuts = (walls.iter().flat_map(|w| &w.cuts)).map(|&k| &self.cylinders[k]);
        covered += self.taken_from_cap(cuts, &selected, foot, (depth_axis, end));
        if fills_end(covered, foot_area) {
            selected
        } else {
            Vec::new()
        }
    }

    /// How much of a footprint the *cuts* beside the *selected* faces of one depth end take from it.
    fn taken_from_cap<'s>(
        &'s self,
        cuts: impl Iterator<Item = &'s Cylinder>,
        selected: &[usize],
        foot: &Footprint,
        (depth_axis, end): (usize, f64),
    ) -> f64 {
        let mut cuts: Vec<&Cylinder> = cuts
            .filter(|c| {
                let near = self.graph.neighbours(c.node);
                selected.iter().any(|f| near.contains(f))
            })
            .collect();
        cuts.sort_by_key(|c| c.node);
        cuts.dedup_by_key(|c| c.node);
        let mut covered = 0.0;
        for c in cuts {
            let [(k, across), (l, along)] = *foot;
            if c.axis == depth_axis {
                let centre = [c.location[k], c.location[l]];
                covered += disc_in_box(centre, c.radius, [across, along]);
                continue;
            }
            // The cap lies along the cut: its chord in the cap's plane, as far as the cut goes.
            let off = c.location[depth_axis] - end;
            let reach = (c.radius * c.radius - off * off).max(0.0).sqrt();
            covered += [(k, across), (l, along)]
                .iter()
                .map(|&(k, (lo, hi))| {
                    let (from, to) = if k == c.axis {
                        (c.bb.min[k], c.bb.max[k])
                    } else {
                        (c.location[k] - reach, c.location[k] + reach)
                    };
                    (to.min(hi) - from.max(lo)).max(0.0)
                })
                .product::<f64>();
        }
        covered
    }

    /// What the joined walls of a cut give, or `None` where no wall is joined: then nothing of the
    /// cut-wall reading runs, and a part is read as without it (#714).
    fn cut_readings(&self, by_axis: &[(usize, Vec<Wall>)]) -> Option<CutReadings> {
        if by_axis
            .iter()
            .all(|(_, walls)| walls.iter().all(|w| w.cuts.is_empty()))
        {
            return None;
        }
        #[cfg(test)]
        cut_wall_tests::READINGS.set(cut_wall_tests::READINGS.get() + 1);
        let mut out = CutReadings::default();
        for (axis, walls) in by_axis {
            for (i, a) in walls.iter().enumerate() {
                for b in &walls[i + 1..] {
                    if a.cuts.is_empty() && b.cuts.is_empty() {
                        continue;
                    }
                    if let Some((Floored::Pocket(p), _)) = self.floored_candidate(a, b, *axis, None)
                    {
                        out.whole.push(CutRecess {
                            space: box_of(&p),
                            cuts: a.cuts.iter().chain(&b.cuts).copied().collect(),
                            walls: a.members.iter().chain(&b.members).copied().collect(),
                        });
                    }
                }
                let by = (0..walls.len()).filter(|&j| j != i);
                for (_, _, cut) in by.filter_map(|j| self.parted(walls, i, j, *axis)) {
                    out.strips.push((a.members.clone(), cut));
                }
            }
        }
        Some(out)
    }

    /// The pocket that a reading between walls *a* and *b* is only a slice of: both walls are strips
    /// beside the same cut that the pocket's own wall was joined over, and the slice lies in its
    /// space. Two opposite walls cut at one place leave such slices in the corners.
    fn slice_of<'r>(
        &self,
        cut: &'r Option<CutReadings>,
        [a, b]: [&Wall; 2],
        space: &Spans,
    ) -> Option<&'r CutRecess> {
        let cut = cut.as_ref()?;
        if !a.cuts.is_empty() || !b.cuts.is_empty() {
            return None;
        }
        let one = |k: usize, l: usize| same_cylinder(&self.cylinders[k], &self.cylinders[l]);
        let beside = |wall: &Wall, k: usize| {
            (cut.strips.iter()).any(|(members, l)| *members == wall.members && one(k, *l))
        };
        cut.whole.iter().find(|whole| {
            // Widths are read to 0.01.
            let within = (space.iter().zip(&whole.space))
                .all(|(s, w)| s.0 >= w.0 - 0.01 && s.1 <= w.1 + 0.01);
            within && whole.cuts.iter().any(|&k| beside(a, k) && beside(b, k))
        })
    }

    /// Whether a floor caps either depth end of a slot between two walls ([`has_floor`]), which may be a
    /// wall that a cut parts.
    fn slot_has_floor(&self, walls: [&Wall; 2], s: &Slot) -> bool {
        if self.joined.get().is_none_or(Vec::is_empty) {
            return has_floor(&self.faces, s);
        }
        let (foot, area) = footprint(s);
        [(s.d_lo(), 1.0), (s.d_hi(), -1.0)].into_iter().any(|end| {
            !self
                .end_caps(walls, &foot, area, s.depth_axis(), end)
                .is_empty()
        })
    }

    /// Whether the nearest wall across from *wall* is a piece of a divided one that is no plain
    /// rectangle.
    fn faces_a_piece(&self, wall: &Face, axis: usize) -> bool {
        let ahead = |f: &Face| (f.bb.min[axis] - wall.bb.min[axis]) * wall.normal[axis].signum();
        let across = |f: &&Face| {
            f.axis == Some(axis)
                && f.normal[axis] * wall.normal[axis] < 0.0
                && ahead(f) > COORD_FLOOR
                && (0..3).filter(|&a| a != axis).all(|a| {
                    f.bb.min[a].max(wall.bb.min[a]) < f.bb.max[a].min(wall.bb.max[a]) - COORD_FLOOR
                })
        };
        let near = (self.faces.iter().filter(across))
            .map(&ahead)
            .fold(f64::INFINITY, f64::min);
        let part = self.ctx.part;
        (self.faces.iter().filter(across))
            .filter(|f| ahead(f) <= near + COORD_FLOOR)
            .any(|f| {
                super::regions::wall_region(part, f.node).len() > 1
                    && super::regions::divided_rectangle(part, f.node).is_none()
            })
    }

    /// The wall *face* belongs to: within its coplanar region (`regions::coplanar_region`,
    /// joined across smooth arcs only), the walls of this solid facing the same way that span
    /// *face*'s extent across one in-plane axis and abut it end to end along the other, as a
    /// split wall's strips do. Strips found along both axes, or none, leave the face a wall on
    /// its own. A region that is one plain rectangle is one wall, however it is divided (#714),
    /// if what it faces is a whole wall too: beside a mere piece its own pieces are read.
    fn wall_of(&self, face: &Face, axis: usize) -> Wall {
        if let Some((region, bb)) = super::regions::divided_rectangle(self.ctx.part, face.node) {
            let whole = Face { bb, ..face.clone() };
            if !self.faces_a_piece(&whole, axis) {
                return Wall {
                    face: whole,
                    members: region.into_iter().collect(),
                    cuts: Vec::new(),
                };
            }
        }
        let single = || Wall {
            face: face.clone(),
            members: vec![face.node],
            cuts: Vec::new(),
        };
        let region = super::regions::coplanar_region(self.ctx.part, face.node);
        if region.len() < 2 {
            return single();
        }
        // The region's walls facing the same way; another face of the region (a groove's
        // wall strip, a non-wall face) only ends a run.
        let eligible: Vec<&Face> = region
            .iter()
            .filter_map(|&node| self.faces.iter().find(|f| f.node == node))
            .filter(|f| f.wall && f.axis == Some(axis) && f.normal[axis] * face.normal[axis] > 0.0)
            .collect();
        let bb = eligible.iter().fold(face.bb, |b, f| union_bb(&b, &f.bb));
        let plane: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
        let extents: Vec<f64> = plane.iter().map(|&a| bb.max[a] - bb.min[a]).collect();
        let tol = super::regions::length_tolerance(&extents);
        let near = |a: f64, b: f64| (a - b).abs() <= tol;
        // The run of strips through *face*: walls spanning exactly its extent across, chained
        // to it end to end along (#709).
        let run = |across: usize, along: usize| -> Vec<&Face> {
            let mut strips: Vec<&Face> = eligible
                .iter()
                .copied()
                .filter(|f| {
                    near(f.bb.min[across], face.bb.min[across])
                        && near(f.bb.max[across], face.bb.max[across])
                })
                .collect();
            strips.sort_by(|a, b| py::order(a.bb.min[along], b.bb.min[along]));
            let Some(at) = strips.iter().position(|f| f.node == face.node) else {
                return Vec::new();
            };
            let (mut lo, mut hi) = (at, at);
            while lo > 0 && near(strips[lo - 1].bb.max[along], strips[lo].bb.min[along]) {
                lo -= 1;
            }
            while hi + 1 < strips.len()
                && near(strips[hi].bb.max[along], strips[hi + 1].bb.min[along])
            {
                hi += 1;
            }
            strips[lo..=hi].to_vec()
        };
        let (first, second) = (run(plane[0], plane[1]), run(plane[1], plane[0]));
        // Strips both ways round (a grid of pieces) are not one strip run: no wall is chosen.
        let members = match (first.len() > 1, second.len() > 1) {
            (true, false) => first,
            (false, true) => second,
            _ => return single(),
        };
        let bb = members
            .iter()
            .skip(1)
            .fold(members[0].bb, |b, f| union_bb(&b, &f.bb));
        let mut nodes: Vec<usize> = members.iter().map(|f| f.node).collect();
        nodes.sort_unstable();
        Wall {
            face: Face { bb, ..face.clone() },
            members: nodes,
            cuts: Vec::new(),
        }
    }

    /// A wall's neighbours outside it, in member then neighbour order.
    fn wall_neighbours(&self, wall: &Wall) -> Rc<Vec<usize>> {
        if let [only] = wall.members[..] {
            return self.graph.neighbours(only);
        }
        let mut out: Vec<usize> = Vec::new();
        for &m in &wall.members {
            for &n in self.graph.neighbours(m).iter() {
                if !wall.members.contains(&n) && !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        Rc::new(out)
    }

    /// How a wall meets *face*: the one arc every member touching it agrees on, else `None`.
    fn wall_arc(&self, wall: &Wall, face: usize) -> Option<Arc> {
        if let [only] = wall.members[..] {
            return self.graph.arc(only, face);
        }
        let mut arcs = wall
            .members
            .iter()
            .filter(|&&m| self.graph.neighbours(m).contains(&face))
            .map(|&m| self.graph.arc(m, face));
        let first = arcs.next()?;
        if arcs.all(|a| a == first) {
            first
        } else {
            None
        }
    }

    /// The neighbours two walls share, in the first wall's neighbour order.
    fn wall_common(&self, a: &Wall, b: &Wall) -> Vec<usize> {
        let theirs = self.wall_neighbours(b);
        self.wall_neighbours(a)
            .iter()
            .copied()
            .filter(|n| theirs.contains(n))
            .collect()
    }

    /// The smooth regions met concavely from a wall (`_concave_boundary_regions`).
    fn concave_boundary_regions(&self, wall: &Wall) -> Vec<Rc<BTreeSet<usize>>> {
        let mut out: Vec<Rc<BTreeSet<usize>>> = Vec::new();
        for &n in self.wall_neighbours(wall).iter() {
            if self.wall_arc(wall, n) == Some(Arc::Concave) {
                let region = self.graph.smooth_region(n);
                if !out.contains(&region) {
                    out.push(region);
                }
            }
        }
        out
    }

    /// The long-axis span with curved interruptions at its ends removed: a common non-planar
    /// neighbour the material turns oppositely at (a post replacing a slot's end) is added
    /// material, not the void's end (`_uninterrupted_long_span`).
    fn uninterrupted_long_span(
        &self,
        long_axis: usize,
        (mut lo, mut hi): (f64, f64),
        fa: &Wall,
        fb: &Wall,
    ) -> Option<(f64, f64)> {
        for node in self.wall_common(fa, fb) {
            if self.graph.is_planar(node) {
                continue;
            }
            let arcs = (self.wall_arc(fa, node), self.wall_arc(fb, node));
            let opposed = matches!(
                arcs,
                (Some(Arc::Convex), Some(Arc::Concave)) | (Some(Arc::Concave), Some(Arc::Convex))
            );
            if opposed {
                let bounds = self.graph.span(node, long_axis);
                if bounds.0 <= lo + COORD_FLOOR {
                    lo = lo.max(bounds.1);
                }
                if bounds.1 >= hi - COORD_FLOOR {
                    hi = hi.min(bounds.0);
                }
            }
        }
        (hi - lo > COORD_FLOOR).then_some((lo, hi))
    }

    /// Whether the record's uninterrupted prism, inset by `COORD_FLOOR`, is exactly empty
    /// (`_candidate_has_void_evidence`).
    fn has_void_evidence(&self, spans: Spans, long_axis: usize, fa: &Wall, fb: &Wall) -> bool {
        let Some(long_span) = self.uninterrupted_long_span(long_axis, spans[long_axis], fa, fb)
        else {
            return false;
        };
        let mut probe = spans;
        probe[long_axis] = long_span;
        if self
            .extrusion
            .get_or_init(|| Extrusion::new(self))
            .as_ref()
            .is_some_and(|e| e.blocks(probe, long_axis))
        {
            return false;
        }
        prism_is_empty(self.ctx, self.solid, &probe, COORD_FLOOR)
    }

    /// Whether a reading with a wall that a round cut parts (#714) is one whole recess: neither wall
    /// ends it at another cut, and it is open where it says so: at the end that *open_sign* names, or
    /// for a slot (`None`) at both. As in any recess ([`fills_end`]), flat ledges may stand there in less
    /// than half, and what a cut takes from them counts as theirs. Any other reading is not asked.
    fn cut_recess_is_whole(
        &self,
        walls: [&Wall; 2],
        spans: &Spans,
        long_axis: usize,
        depth_axis: usize,
        open_sign: Option<i32>,
    ) -> bool {
        if walls.iter().all(|w| w.cuts.is_empty()) {
            return true;
        }
        let axis = 3 - long_axis - depth_axis;
        let at_a_cut = |w: &&Wall| self.ends_at_a_cut(w, axis, long_axis, spans[long_axis]);
        if walls.iter().any(at_a_cut) {
            return false;
        }
        let foot = [(axis, spans[axis]), (long_axis, spans[long_axis])];
        let area = foot.iter().map(|(_, (lo, hi))| hi - lo).product();
        let (lo, hi) = spans[depth_axis];
        [(-1, lo, lo - MOUTH_PROBE), (1, hi, hi + MOUTH_PROBE)]
            .into_iter()
            .filter(|(sign, ..)| open_sign.is_none_or(|open| open == *sign))
            .all(|(sign, end, beyond)| {
                let want = -f64::from(sign);
                // A flat floor below a chamfer or a round is near this end, but no ledge at it.
                let level: Vec<Face> = (self.faces.iter())
                    .filter(|f| (center(&f.bb, depth_axis) - end).abs() <= WALL_SLACK)
                    .cloned()
                    .collect();
                let (ledges, faces) = end_cap_cover(&level, &foot, depth_axis, end, want);
                if !faces.is_empty() {
                    let cuts = self.cylinders.iter().filter(|c| c.concave);
                    let taken = self.taken_from_cap(cuts, &faces, &foot, (depth_axis, end));
                    return !fills_end(ledges + taken, area);
                }
                let mut mouth = *spans;
                mouth[depth_axis] = (end.min(beyond), end.max(beyond));
                prism_is_empty(self.ctx, self.solid, &mouth, WALL_SLACK)
            })
    }

    /// Whether a curved region smoothly joining both walls closes either proposed depth end:
    /// a deep obround pocket read along the wrong axis (`_has_smooth_depth_closure`).
    fn has_smooth_depth_closure(
        &self,
        fa: &Wall,
        fb: &Wall,
        depth_axis: usize,
        (lo, hi): (f64, f64),
    ) -> bool {
        let g = &self.graph;
        for &seed in self.wall_neighbours(fa).iter() {
            if g.is_planar(seed) || self.wall_arc(fa, seed) != Some(Arc::Smooth) {
                continue;
            }
            let available: BTreeSet<usize> = g
                .smooth_region(seed)
                .iter()
                .copied()
                .filter(|&n| !g.is_planar(n))
                .collect();
            let mut region = BTreeSet::from([seed]);
            let mut pending = vec![seed];
            while let Some(current) = pending.pop() {
                for &n in g.neighbours(current).iter() {
                    if available.contains(&n)
                        && !region.contains(&n)
                        && g.arc(current, n) == Some(Arc::Smooth)
                    {
                        region.insert(n);
                        pending.push(n);
                    }
                }
            }
            let joins_b = region.iter().any(|&n| {
                fb.members
                    .iter()
                    .any(|&m| g.neighbours(n).contains(&m) && g.arc(n, m) == Some(Arc::Smooth))
            });
            if !joins_b {
                continue;
            }
            let region_lo = region
                .iter()
                .map(|&n| g.span(n, depth_axis).0)
                .fold(f64::INFINITY, f64::min);
            let region_hi = region
                .iter()
                .map(|&n| g.span(n, depth_axis).1)
                .fold(f64::NEG_INFINITY, f64::max);
            if (region_hi - lo).abs() <= COORD_FLOOR || (region_lo - hi).abs() <= COORD_FLOOR {
                return true;
            }
        }
        false
    }

    /// Whether two opposed walls bound one void (`_bounds_one_void`): every shared boundary
    /// face (planar ones preferred) meets both alike, or, with none shared, one concave region
    /// or one smooth region joins them.
    fn bounds_one_void(&self, fa: &Wall, fb: &Wall) -> bool {
        let g = &self.graph;
        let common = self.wall_common(fa, fb);
        if !common.is_empty() {
            let planar: Vec<usize> = common.iter().copied().filter(|&n| g.is_planar(n)).collect();
            let boundary = if planar.is_empty() { common } else { planar };
            return boundary
                .iter()
                .all(|&n| self.wall_arc(fa, n) == self.wall_arc(fb, n));
        }
        let theirs = self.concave_boundary_regions(fb);
        if self
            .concave_boundary_regions(fa)
            .iter()
            .any(|r| theirs.contains(r))
        {
            return true;
        }
        let region = g.smooth_region(fa.face.node);
        fb.members.iter().any(|m| region.contains(m))
    }

    /// The facing pair's centres along the width axis, if the walls are anti-parallel, face
    /// each other across a cavity and bound one void.
    fn facing(&self, fa: &Wall, fb: &Wall, k: usize) -> Option<(f64, f64)> {
        if fa.face.normal[k] * fb.face.normal[k] >= 0.0 {
            return None;
        }
        let (c_a, c_b) = (center(&fa.face.bb, k), center(&fb.face.bb, k));
        if (c_b - c_a) * fa.face.normal[k] <= 0.0 {
            return None;
        }
        self.bounds_one_void(fa, fb).then_some((c_a, c_b))
    }

    /// A through-slot candidate from two facing walls, before the floor test (`_candidate`).
    fn candidate(&self, wa: &Wall, wb: &Wall, axis: usize) -> Option<Slot> {
        let (c_a, c_b) = self.facing(wa, wb, axis)?;
        let (fa, fb) = (&wa.face, &wb.face);
        let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
        let ov: Vec<f64> = others
            .iter()
            .map(|&a| overlap_len(&fa.bb, &fb.bb, a))
            .collect();
        if ov.iter().copied().fold(f64::INFINITY, f64::min) <= 0.0 {
            return None;
        }
        let width = (c_b - c_a).abs();
        // Within the established overlap tie band, the solid's transverse extents decide.
        // If those too are equal, neither XYZ order nor last-bit noise proves a run axis.
        let (long_axis, depth_axis) =
            slot_axes([others[0], others[1]], [ov[0], ov[1]], self.part_ext)?;
        let length = overlap_len(&fa.bb, &fb.bb, long_axis);
        if width > length + COORD_FLOOR || length >= SLOT_MAX_SPAN_FRAC * self.part_ext[long_axis] {
            return None;
        }
        let lo = fa.bb.min[long_axis].max(fb.bb.min[long_axis]);
        let hi = fa.bb.max[long_axis].min(fb.bb.max[long_axis]);
        let d_lo = fa.bb.min[depth_axis].max(fb.bb.min[depth_axis]);
        let d_hi = fa.bb.max[depth_axis].min(fb.bb.max[depth_axis]);
        if self.has_smooth_depth_closure(wa, wb, depth_axis, (d_lo, d_hi)) {
            return None;
        }
        let mut spans: Spans = [(0.0, 0.0); 3];
        spans[axis] = (c_a.min(c_b), c_a.max(c_b));
        spans[long_axis] = (lo, hi);
        spans[depth_axis] = (d_lo, d_hi);
        if !self.has_void_evidence(spans, long_axis, wa, wb)
            || !self.cut_recess_is_whole([wa, wb], &spans, long_axis, depth_axis, None)
        {
            return None;
        }
        Some(Slot {
            width_axis: AXES[axis],
            long_axis: AXES[long_axis],
            width: round_measurement(width, 2),
            length: round_measurement(hi - lo, 2),
            w_center: ((c_a + c_b) / 2.0).into(),
            lo: lo.into(),
            hi: hi.into(),
            d_lo: d_lo.into(),
            d_hi: d_hi.into(),
            body_key: Some(Vec::new().into()),
            end_radius: None,
            corner_radius: None,
            walls: Default::default(),
        })
    }

    /// A floored opposed-wall recess and the floor faces that cap it (`_floored_candidate`):
    /// a bounded `Pocket` without *channel_bounds*, a `Channel` open at both ends of the solid's
    /// envelope with them. The depth axis is the one capped at exactly one end; two such axes
    /// are a corner ambiguity and refuse.
    fn floored_candidate(
        &self,
        wa: &Wall,
        wb: &Wall,
        axis: usize,
        channel_bounds: Option<&Bounds>,
    ) -> Option<(Floored, Vec<usize>)> {
        let (c_a, c_b) = self.facing(wa, wb, axis)?;
        let (fa, fb) = (&wa.face, &wb.face);
        let width = (c_b - c_a).abs();
        let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
        let mut ranges = [(0.0, 0.0); 3];
        for &a in &others {
            let lo = fa.bb.min[a].max(fb.bb.min[a]);
            let hi = fa.bb.max[a].min(fb.bb.max[a]);
            if hi - lo <= 0.0 {
                return None;
            }
            ranges[a] = (lo, hi);
        }
        let mid = (c_a + c_b) / 2.0;
        let w_range = (mid - width / 2.0, mid + width / 2.0);
        let mut candidates: Vec<(Floored, Vec<usize>)> = Vec::new();
        for &depth_axis in &others {
            let long_axis = others.iter().copied().find(|&a| a != depth_axis)?;
            let (d_lo, d_hi) = ranges[depth_axis];
            let (l_lo, l_hi) = ranges[long_axis];
            let foot = [(axis, w_range), (long_axis, (l_lo, l_hi))];
            let foot_area = width * (l_hi - l_lo);
            let cap_lo = self.end_caps([wa, wb], &foot, foot_area, depth_axis, (d_lo, 1.0));
            let cap_hi = self.end_caps([wa, wb], &foot, foot_area, depth_axis, (d_hi, -1.0));
            if usize::from(!cap_lo.is_empty()) + usize::from(!cap_hi.is_empty()) != 1 {
                continue;
            }
            let length = l_hi - l_lo;
            let open_sign = if cap_lo.is_empty() { -1 } else { 1 };
            let selected = if cap_lo.is_empty() { cap_hi } else { cap_lo };
            let mut spans: Spans = [(0.0, 0.0); 3];
            spans[axis] = (c_a.min(c_b), c_a.max(c_b));
            spans[long_axis] = (l_lo, l_hi);
            spans[depth_axis] = (d_lo, d_hi);
            if !self.cut_recess_is_whole([wa, wb], &spans, long_axis, depth_axis, Some(open_sign)) {
                continue;
            }
            let record = match channel_bounds {
                None => {
                    if width > length + COORD_FLOOR
                        || length >= SLOT_MAX_SPAN_FRAC * self.part_ext[long_axis]
                        || !self.has_void_evidence(spans, long_axis, wa, wb)
                    {
                        continue;
                    }
                    Floored::Pocket(Pocket {
                        width_axis: AXES[axis],
                        long_axis: AXES[long_axis],
                        width: round_measurement(width, 2),
                        length: round_measurement(length, 2),
                        depth: round_measurement(d_hi - d_lo, 2),
                        w_center: mid.into(),
                        lo: l_lo.into(),
                        hi: l_hi.into(),
                        d_lo: d_lo.into(),
                        d_hi: d_hi.into(),
                        open_sign,
                        edge_anchored: false,
                        rectangular_boundary: false,
                        floor_radius: None,
                        floor_fillets: Vec::new(),
                        body_key: Some(Vec::new().into()),
                        end_radius: None,
                        corner_radius: None,
                    })
                }
                Some(bounds) => {
                    let (part_lo, part_hi) = (bounds.min[long_axis], bounds.max[long_axis]);
                    if (l_lo - part_lo).abs() > FLOOR_TOL
                        || (l_hi - part_hi).abs() > FLOOR_TOL
                        || !self.has_void_evidence(spans, long_axis, wa, wb)
                    {
                        continue;
                    }
                    // Channels retain their legacy position-shaped record: no later radius
                    // extension or span-derived size reads these published coordinates.
                    Floored::Channel(Channel {
                        width_axis: AXES[axis],
                        long_axis: AXES[long_axis],
                        width: round_measurement(width, 2),
                        w_center: Placed::new(mid, Grid::Decimals(2)),
                        lo: Placed::new(l_lo, Grid::Decimals(2)),
                        hi: Placed::new(l_hi, Grid::Decimals(2)),
                        d_lo: Placed::new(d_lo, Grid::Decimals(2)),
                        d_hi: Placed::new(d_hi, Grid::Decimals(2)),
                        open_sign,
                        body_key: Some(Vec::new().into()),
                        walls: Default::default(),
                    })
                }
            };
            candidates.push((record, selected));
        }
        if candidates.len() != 1 {
            return None;
        }
        candidates.pop()
    }
}

/// A side wall to pair: one planar face, or the coplanar strips of one split face read as
/// their union (`face`, named by the first of its faces in the solid's face order).
struct Wall {
    face: Face,
    members: Vec<usize>,
    /// The round cuts that part its strips, by their place in the scan's cylinders (#714).
    cuts: Vec<usize>,
}

/// A record's box.
fn box_of<R: Recess>(r: &R) -> Spans {
    let mut out: Spans = [(0.0, 0.0); 3];
    let half = r.width() / 2.0;
    out[r.width_axis()] = (r.w_center() - half, r.w_center() + half);
    out[r.long_axis()] = (r.lo(), r.hi());
    out[r.depth_axis()] = (r.d_lo(), r.d_hi());
    out
}

/// A wall beside a cut that runs along the axis that is neither *axis* nor *across*.
fn strip(wall: &Face, axis: usize, across: usize) -> Strip {
    let run = 3 - axis - across;
    Strip {
        plane: wall.bb.min[axis],
        across: (wall.bb.min[across], wall.bb.max[across]),
        along: (wall.bb.min[run], wall.bb.max[run]),
    }
}

/// A gap in a wall that a round cut leaves: the two strips beside it, the axis across it, the cut by its
/// place in the scan's cylinders, and the walls opposite, by their places among the walls.
#[derive(Clone)]
struct Gap {
    strips: [usize; 2],
    across: usize,
    cut: usize,
    opposite: Vec<usize>,
}

/// The area of a disc that lies in a box.
fn disc_in_box(centre: [f64; 2], radius: f64, [(x0, x1), (y0, y1)]: [(f64, f64); 2]) -> f64 {
    const STEPS: u32 = 256;
    let (from, to) = (x0.max(centre[0] - radius), x1.min(centre[0] + radius));
    if to <= from {
        return 0.0;
    }
    let step = (to - from) / f64::from(STEPS);
    let chord = |k: u32| {
        let off = from + (f64::from(k) + 0.5) * step - centre[0];
        let half = (radius * radius - off * off).max(0.0).sqrt();
        (y1.min(centre[1] + half) - y0.max(centre[1] - half)).max(0.0)
    };
    (0..STEPS).map(chord).sum::<f64>() * step
}

/// Whether two faces are of one cylinder.
fn same_cylinder(a: &Cylinder, b: &Cylinder) -> bool {
    let near = |p: f64, q: f64| (p - q).abs() <= COORD_FLOOR;
    a.axis == b.axis
        && near(a.radius, b.radius)
        && (0..3).all(|k| k == a.axis || near(a.location[k], b.location[k]))
}

/// How far beyond a cut recess's open end it must be open, in mm.
const MOUTH_PROBE: f64 = 0.01;

/// A wall that round cuts part: its strips, its box and the cuts' faces.
struct Joined {
    strips: BTreeSet<usize>,
    space: Bounds,
    cuts: BTreeSet<usize>,
}

/// A pocket read from a wall that round cuts part: its space, the cuts, and its two walls.
struct CutRecess {
    space: Spans,
    cuts: Vec<usize>,
    walls: BTreeSet<usize>,
}

/// The pockets read from joined walls, and every wall that is a strip beside a cut, with the cut.
#[derive(Default)]
struct CutReadings {
    whole: Vec<CutRecess>,
    strips: Vec<(Vec<usize>, usize)>,
}

/// The readings that are only slices of a cut pocket, kept out of the merging with it and noted, so
/// that reconciliation drops them where that pocket is given out.
fn apart<R: Recess>(ctx: &Context<'_>, slices: Vec<(Proposal<R>, &CutRecess)>) -> Vec<Proposal<R>> {
    if slices.is_empty() {
        return Vec::new();
    }
    let mut noted = (ctx.cut_slices.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut out = Vec::new();
    for (slice, whole) in slices {
        let pair = (slice.planar.clone(), whole.walls.clone());
        if !noted.contains(&pair) {
            noted.push(pair);
        }
        out.push(slice);
    }
    merge_proposals_in(out, None).merged
}

/// What `floored_candidate` builds.
enum Floored {
    Pocket(Pocket),
    Channel(Channel),
}

/// Why a group of slot readings refuses: their centres chain beyond the merge tolerance, so
/// they are not proved one occurrence, and which of them are separate is undecided.
pub(crate) const SLOT_CHAIN_REFUSAL: &str = "unresolved_colocated_readings";

internal_entry! {
/// Every through-slot of one solid with the faces it was built from (`_slot_proposals_one`):
/// unfloored wall pairs and obround ends, merged, arms rejoined, obround ends extended and
/// corner radii proved. With *strict*, competing cap clusters refuse. A group of readings
/// whose centres chain beyond the merge tolerance is published nowhere, so it joins *refused*.
pub fn slot_proposals(
    ctx: &Context<'_>,
    solid: usize,
    strict: bool,
    refused: &mut Vec<super::discovery::DiscoveryRefusal>,
) -> Result<Vec<Proposal<Slot>>, CompetingCaps> {
    let scan = Scan::new(ctx, solid);
    let mut candidates = Vec::new();
    let by_axis = scan.walls_by_axis();
    let cut = scan.cut_readings(&by_axis);
    let mut slices = Vec::new();
    for (axis, walls) in by_axis {
        for i in 0..walls.len() {
            for j in i + 1..walls.len() {
                if let Some(s) = scan.candidate(&walls[i], &walls[j], axis)
                    && !scan.slot_has_floor([&walls[i], &walls[j]], &s)
                {
                    let slice = scan.slice_of(&cut, [&walls[i], &walls[j]], &box_of(&s));
                    let proposal = Proposal {
                        planar: walls[i].members.iter().chain(&walls[j].members).copied().collect(),
                        ..Proposal::new(s)
                    };
                    match slice {
                        Some(whole) => slices.push((proposal, whole)),
                        None => candidates.push(proposal),
                    }
                }
            }
        }
    }
    candidates.extend(slots_from_ends(&scan.faces, &scan.cylinders));
    let mut merged = merge_proposals_in(candidates, Some(scan.part_ext));
    merged.merged.extend(apart(ctx, slices));
    refused.extend(merged.chained.into_iter().map(|faces| {
        super::discovery::DiscoveryRefusal::new(SLOT_CHAIN_REFUSAL, faces)
    }));
    let merged = collapse_collinear_proposals(ctx, solid, merged.merged);
    let extended = extend_obround_proposals(merged, &scan.cylinders, strict)?;
    // Supported pockets compete in reconciliation; an unsupported closed floor
    // is still positive evidence against a through-slot, independent of a winner.
    let unsupported = &ctx.floor_blends[solid]
        .get_or_init(|| floor_blends::analyse(&scan))
        .unsupported;
    Ok(extended
        .into_iter()
        .filter(|p| !unsupported.iter().any(|r| p.defining().is_subset(r)))
        .map(|p| {
            let record = with_proved_corner_radius(p.record.clone(), &scan.cylinders);
            p.replaced(record)
        })
        .collect())
}
}

internal_entry! {
/// Every bounded pocket of one solid with its faces (`_pocket_proposals_one`): floored wall
/// pairs (walls defining, floor consulted), corner notches (floor and both walls defining) and
/// obround ends (caps defining, floor consulted), reduced as slots are, then each given its
/// complete inner region where one is proved.
pub fn pocket_proposals(
    ctx: &Context<'_>,
    solid: usize,
    strict: bool,
) -> Result<Vec<Proposal<Pocket>>, CompetingCaps> {
    let scan = Scan::new(ctx, solid);
    let mut candidates = Vec::new();
    let by_axis = scan.walls_by_axis();
    let cut = scan.cut_readings(&by_axis);
    let mut slices = Vec::new();
    for (axis, walls) in by_axis {
        for i in 0..walls.len() {
            for j in i + 1..walls.len() {
                if let Some((Floored::Pocket(p), floors)) =
                    scan.floored_candidate(&walls[i], &walls[j], axis, None)
                {
                    // A cap is found only where some face covers the footprint, so there is
                    // always at least one floor face here.
                    debug_assert!(!floors.is_empty());
                    let slice = scan.slice_of(&cut, [&walls[i], &walls[j]], &box_of(&p));
                    let proposal = Proposal {
                        planar: walls[i].members.iter().chain(&walls[j].members).copied().collect(),
                        floors: floors.into_iter().collect(),
                        ..Proposal::new(p)
                    };
                    match slice {
                        Some(whole) => slices.push((proposal, whole)),
                        None => candidates.push(proposal),
                    }
                }
            }
        }
    }
    candidates.extend(corner_notch_proposals(&scan.faces, &scan.envelope));
    candidates.extend(pockets_from_ends(&scan.faces, &scan.cylinders));
    let mut merged = merge_proposals_in(candidates, Some(scan.part_ext)).merged;
    merged.extend(apart(ctx, slices));
    let extended = extend_obround_proposals(merged, &scan.cylinders, strict)?;
    let proposals: Vec<Proposal<Pocket>> = extended
        .into_iter()
        .map(|p| {
            let record = with_proved_corner_radius(p.record.clone(), &scan.cylinders);
            p.replaced(record)
        })
        .collect();
    let analysis = ctx.floor_blends[solid].get_or_init(|| floor_blends::analyse(&scan));
    let mut proposals = proposals;
    if !analysis.proposals.is_empty() || !analysis.unsupported.is_empty() {
        // Complete legacy membership before overlap retirement only when a
        // floor analysis can replace it. Sharp-only parts need one pass below.
        proposals = attach_complete_pocket_regions(&scan, proposals);
        proposals.retain(|p| {
            !analysis.proposals.iter().map(|b| &b.constituent).chain(&analysis.unsupported).any(|r| {
                !p.constituent.is_disjoint(r) || !p.defining().is_disjoint(r)
            })
        });
        if !analysis.proposals.is_empty() {
            proposals.extend(analysis.proposals.iter().cloned());
            proposals.sort_by(|a, b| super::recess_reduce::width_then_centre(&a.record, &b.record));
        }
    }
    let proposals = attach_complete_pocket_regions(&scan, proposals);
    Ok(attach_intact_floor_walls(&scan, proposals)
        .into_iter()
        .map(|mut p| {
            p.record.rectangular_boundary = rectangular_boundary(&scan, &p);
            p
        })
        .collect())
}
}

/// Positive boundary classification, independently of the seed's unproved radii. One intact
/// four-line floor must join exactly the four defining planar walls concavely. Each wall must
/// cover the whole depth and face inward at a floor limit; treatments or extra cavity faces
/// leave the classification unproved. This adds no faces and changes no recognition decision.
fn rectangular_boundary(scan: &Scan<'_, '_>, p: &Proposal<Pocket>) -> bool {
    if p.record.edge_anchored
        || p.record.end_radius.is_some()
        || !p.caps.is_empty()
        || p.planar.len() != 4
        || p.floors.len() != 1
        || p.constituent != p.planar.union(&p.floors).copied().collect()
    {
        return false;
    }
    let floor = *p.floors.first().unwrap();
    let part = scan.ctx.part;
    let g = &scan.graph;
    let [boundary] = &part.faces[floor].loops[..] else {
        return false;
    };
    if boundary.edges.len() != 4
        || boundary.edges.iter().any(|&(edge, _)| {
            !matches!(
                part.edges[edge].curve,
                crate::kernel::geom::Curve::Line { .. }
            )
        })
    {
        return false;
    }
    let wire: Vec<_> = boundary.edges.iter().map(|&(edge, _)| edge).collect();
    if wire_seed(part, floor, &wire) != p.planar {
        return false;
    }
    let depth = p.record.depth_axis();
    let tolerance = super::policy::AXIS_ZERO_COS;
    let floor_at = if p.record.open_sign == 1 {
        p.record.d_lo()
    } else {
        p.record.d_hi()
    };
    let floor_span = g.span(floor, depth);
    if !g.is_planar(floor)
        || graph::normal(part, floor)
            .is_none_or(|n| n[depth] * f64::from(p.record.open_sign) < 1. - tolerance)
        || (floor_span.0 - floor_at).abs() > COORD_FLOOR
        || (floor_span.1 - floor_at).abs() > COORD_FLOOR
    {
        return false;
    }
    let mut sides = BTreeSet::new();
    for &wall in &p.planar {
        let Some(normal) = graph::normal(part, wall).filter(|_| g.is_planar(wall)) else {
            return false;
        };
        let span = g.span(wall, depth);
        if g.arc(floor, wall) != Some(Arc::Concave)
            || (span.0 - p.record.d_lo()).abs() > COORD_FLOOR
            || (span.1 - p.record.d_hi()).abs() > COORD_FLOOR
        {
            return false;
        }
        let side = [p.record.width_axis(), p.record.long_axis()]
            .into_iter()
            .find_map(|axis| {
                let at = g.span(wall, axis);
                let limits = g.span(floor, axis);
                if normal[axis] >= 1. - tolerance
                    && (at.0 - limits.0).abs() <= COORD_FLOOR
                    && (at.1 - limits.0).abs() <= COORD_FLOOR
                {
                    Some((axis, false))
                } else if normal[axis] <= -1. + tolerance
                    && (at.0 - limits.1).abs() <= COORD_FLOOR
                    && (at.1 - limits.1).abs() <= COORD_FLOOR
                {
                    Some((axis, true))
                } else {
                    None
                }
            });
        let Some(side) = side else {
            return false;
        };
        sides.insert(side);
    }
    sides.len() == 4
}

/// One channel with its two side walls (low then high along the width axis) and its floor
/// (`_ChannelProposal`). A side wall split into coplanar strips is named by its first face;
/// `pieces` are its other faces (#709).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ChannelProposal {
    pub record: Channel,
    pub low_wall: usize,
    pub high_wall: usize,
    pub pieces: Vec<usize>,
    pub floor: BTreeSet<usize>,
}

internal_entry! {
/// Every channel candidate of one solid (`_channel_proposals_one`), one per wall pair.
pub fn channel_proposals(ctx: &Context<'_>, solid: usize) -> Vec<ChannelProposal> {
    let scan = Scan::new(ctx, solid);
    let mut out = Vec::new();
    for (axis, walls) in scan.walls_by_axis() {
        for i in 0..walls.len() {
            for j in i + 1..walls.len() {
                let (first, second) = (&walls[i], &walls[j]);
                if let Some((Floored::Channel(record), floor)) =
                    scan.floored_candidate(first, second, axis, Some(&scan.envelope))
                {
                    let pieces = [first, second]
                        .iter()
                        .flat_map(|w| w.members.iter().filter(|&&m| m != w.face.node))
                        .copied()
                        .collect();
                    let (first, second) = (&first.face, &second.face);
                    let (low_wall, high_wall) =
                        if center(&first.bb, axis) <= center(&second.bb, axis) {
                            (first.node, second.node)
                        } else {
                            (second.node, first.node)
                        };
                    out.push(ChannelProposal {
                        record,
                        low_wall,
                        high_wall,
                        pieces,
                        floor: floor.into_iter().collect(),
                    });
                }
            }
        }
    }
    out
}
}

/// The region an opening's inner wire bounds: from the faces on the wire, across concave and
/// smooth arcs only, never back through the opening (`_bounded_inner_region`).
fn bounded_inner_region(g: &Graph<'_>, opening: usize, seed: &BTreeSet<usize>) -> BTreeSet<usize> {
    let mut region = seed.clone();
    let mut pending: Vec<usize> = seed.iter().copied().collect();
    while let Some(current) = pending.pop() {
        for &n in g.neighbours(current).iter() {
            if n == opening || region.contains(&n) {
                continue;
            }
            if matches!(g.arc(current, n), Some(Arc::Concave | Arc::Smooth)) {
                region.insert(n);
                pending.push(n);
            }
        }
    }
    region
}

/// Each pocket given the complete inner region of an opening wire that holds all its faces,
/// where that region is the only one that does, intersects no other region and serves no other
/// pocket (`_attach_complete_pocket_regions`). Its planar end walls or sides smoothly joining
/// both cap clusters also define it. Ambiguity changes nothing. The regions are read
/// within the scanned solid: a region that leaves it has no common valid solid and is
/// dropped.
fn attach_complete_pocket_regions(
    scan: &Scan<'_, '_>,
    proposals: Vec<Proposal<Pocket>>,
) -> Vec<Proposal<Pocket>> {
    if proposals.is_empty() {
        return proposals;
    }
    let part = scan.ctx.part;
    let g = &scan.graph;
    let mut by_region: Vec<(BTreeSet<usize>, BTreeSet<usize>)> = Vec::new();
    for &opening in &part.solids[scan.solid].faces {
        for wire in inner_wires(part, opening) {
            let seed = wire_seed(part, opening, &wire);
            if seed.is_empty() {
                continue;
            }
            let region = bounded_inner_region(g, opening, &seed);
            match by_region.iter_mut().find(|(r, _)| *r == region) {
                Some((_, openings)) => {
                    openings.insert(opening);
                }
                None => by_region.push((region, BTreeSet::from([opening]))),
            }
        }
    }
    let mut regions: Vec<BTreeSet<usize>> = Vec::new();
    for (region, openings) in by_region {
        let members: Vec<usize> = region.union(&openings).copied().collect();
        let Some(solid) = common_valid_solid(part, &members) else {
            continue;
        };
        let covers_solid = part.solids[solid]
            .faces
            .iter()
            .all(|f| openings.contains(f) || region.contains(f));
        if covers_solid {
            continue;
        }
        regions.push(region);
    }
    // Sorted by their sorted face indices (BTreeSet order is that tuple order).
    regions.sort();
    let intersecting: Vec<bool> = (0..regions.len())
        .map(|i| (0..regions.len()).any(|j| j != i && !regions[i].is_disjoint(&regions[j])))
        .collect();
    let matches: Vec<Vec<usize>> = proposals
        .iter()
        .map(|p| {
            let anchors: BTreeSet<usize> = p.defining().union(&p.floors).copied().collect();
            (0..regions.len())
                .filter(|&i| !intersecting[i] && anchors.is_subset(&regions[i]))
                .collect()
        })
        .collect();
    let uses = |index: usize| matches.iter().flatten().filter(|&&i| i == index).count();
    proposals
        .into_iter()
        .zip(&matches)
        .map(|(mut p, m)| {
            if let [only] = m[..]
                && uses(only) == 1
            {
                p.constituent = regions[only].clone();
                // The opposed pair or the two curved ends are only a seed. A complete,
                // uniquely owned cavity also proves its observed planar closing walls.
                let depth = p.record.depth_axis();
                let long = p.record.long_axis();
                let width = p.record.width_axis();
                for &node in &p.constituent {
                    let Some(normal) = graph::normal(part, node).filter(|_| g.is_planar(node))
                    else {
                        continue;
                    };
                    let (low, high) = g.span(node, depth);
                    if high - low <= COORD_FLOOR
                        || low < p.record.d_lo() - COORD_FLOOR
                        || high > p.record.d_hi() + COORD_FLOOR
                    {
                        continue;
                    }
                    let at = g.span(node, long);
                    let closes_end = p.record.end_radius.is_none()
                        && normal[long].abs() >= 1.0 - super::policy::AXIS_ZERO_COS
                        && ((at.0 - p.record.lo()).abs() <= COORD_FLOOR && normal[long] > 0.0
                            || (at.1 - p.record.hi()).abs() <= COORD_FLOOR && normal[long] < 0.0);
                    let joins_caps = !p.caps.is_empty()
                        && normal[width].abs() >= 1.0 - super::policy::AXIS_ZERO_COS
                        && p.caps.iter().all(|caps| {
                            caps.iter()
                                .any(|&cap| g.arc(node, cap) == Some(Arc::Smooth))
                        });
                    if closes_end || joins_caps {
                        p.planar.insert(node);
                    }
                }
            }
            p
        })
        .collect()
}

/// An intact rectangular floor can retain the pocket boundary after another cut opens its
/// mouth wire. All four straight floor edges must meet concave planar walls, including the
/// opposed seed and both inward-facing end planes at the measured run limits. A floor serving
/// competing seeds does not choose between them.
fn attach_intact_floor_walls(
    scan: &Scan<'_, '_>,
    proposals: Vec<Proposal<Pocket>>,
) -> Vec<Proposal<Pocket>> {
    let part = scan.ctx.part;
    let g = &scan.graph;
    let proofs: Vec<Option<(usize, BTreeSet<usize>)>> = proposals
        .iter()
        .map(|p| {
            let [floor] = p.floors.iter().copied().collect::<Vec<_>>()[..] else {
                return None;
            };
            if p.record.edge_anchored || !p.caps.is_empty() || p.planar.len() != 2 {
                return None;
            }
            let [boundary] = &part.faces[floor].loops[..] else {
                return None;
            };
            if boundary.edges.len() != 4
                || boundary.edges.iter().any(|&(edge, _)| {
                    !matches!(
                        part.edges[edge].curve,
                        crate::kernel::geom::Curve::Line { .. }
                    )
                })
            {
                return None;
            }
            let depth = p.record.depth_axis();
            let long = p.record.long_axis();
            let axis_tol = super::policy::AXIS_ZERO_COS;
            let floor_at = if p.record.open_sign == 1 {
                p.record.d_lo()
            } else {
                p.record.d_hi()
            };
            let floor_span = g.span(floor, depth);
            if (floor_span.0 - floor_at).abs() > COORD_FLOOR
                || (floor_span.1 - floor_at).abs() > COORD_FLOOR
                || graph::normal(part, floor)?[depth] * f64::from(p.record.open_sign)
                    < 1. - axis_tol
            {
                return None;
            }
            let wire: Vec<usize> = boundary.edges.iter().map(|&(e, _)| e).collect();
            let walls = wire_seed(part, floor, &wire);
            if walls.len() != 4 || !p.planar.is_subset(&walls) {
                return None;
            }
            for &wall in &walls {
                if !g.is_planar(wall) || g.arc(floor, wall) != Some(Arc::Concave) {
                    return None;
                }
                let normal = graph::normal(part, wall)?;
                let (low, high) = g.span(wall, depth);
                if normal[depth].abs() > axis_tol
                    || high - low <= COORD_FLOOR
                    || low < p.record.d_lo() - COORD_FLOOR
                    || high > p.record.d_hi() + COORD_FLOOR
                {
                    return None;
                }
                if !p.planar.contains(&wall) {
                    let (lo, hi) = g.span(wall, long);
                    if normal[long].abs() < 1. - axis_tol
                        || !((lo - p.record.lo()).abs() <= COORD_FLOOR && normal[long] > 0.
                            || (hi - p.record.hi()).abs() <= COORD_FLOOR && normal[long] < 0.)
                    {
                        return None;
                    }
                }
            }
            let members: Vec<usize> = walls.iter().copied().chain([floor]).collect();
            (common_valid_solid(part, &members) == Some(scan.solid)).then_some((floor, walls))
        })
        .collect();
    proposals
        .into_iter()
        .zip(&proofs)
        .map(|(mut p, proof)| {
            if let Some((floor, walls)) = proof
                && proofs
                    .iter()
                    .flatten()
                    .filter(|(other, _)| other == floor)
                    .count()
                    == 1
            {
                p.planar.extend(walls);
                p.constituent.extend(walls);
                p.constituent.insert(*floor);
            }
            p
        })
        .collect()
}

/// Rectangular blind corner interruptions: a floor touching two adjacent envelope edges with
/// one wall on each of the two footprint axes; of the interpretations of one removed box the
/// uniquely shallowest leg is the depth, and a tie refuses (`_corner_notch_proposals`).
fn corner_notch_proposals(faces: &[Face], pbb: &Bounds) -> Vec<Proposal<Pocket>> {
    let tol = MERGE_TOL;
    let limits = |bb: &Bounds, axis: usize| (bb.min[axis], bb.max[axis]);
    let envelope = [0, 1, 2].map(|a| limits(pbb, a));
    let mut candidates: Vec<(f64, Proposal<Pocket>)> = Vec::new();
    for depth_axis in 0..3 {
        let footprint: Vec<usize> = (0..3).filter(|&a| a != depth_axis).collect();
        let (first_axis, second_axis) = (footprint[0], footprint[1]);
        for floor in faces
            .iter()
            .filter(|f| f.axis == Some(depth_axis) && f.wall)
        {
            let (first_lo, first_hi) = limits(&floor.bb, first_axis);
            let (second_lo, second_hi) = limits(&floor.bb, second_axis);
            let (depth_lo, depth_hi) = limits(&floor.bb, depth_axis);
            let first_span = first_hi - first_lo;
            let second_span = second_hi - second_lo;
            if first_span <= tol || second_span <= tol || (depth_hi - depth_lo).abs() > tol {
                continue;
            }
            let span_of = |a: usize| envelope[a].1 - envelope[a].0;
            if first_span >= SLOT_MAX_SPAN_FRAC * span_of(first_axis)
                || second_span >= SLOT_MAX_SPAN_FRAC * span_of(second_axis)
            {
                continue;
            }
            let first_at_low = (first_lo - envelope[first_axis].0).abs() <= tol;
            let first_at_high = (first_hi - envelope[first_axis].1).abs() <= tol;
            let second_at_low = (second_lo - envelope[second_axis].0).abs() <= tol;
            let second_at_high = (second_hi - envelope[second_axis].1).abs() <= tol;
            let depth_end_gap = (depth_lo - envelope[depth_axis].0)
                .abs()
                .min((depth_lo - envelope[depth_axis].1).abs());
            if !((first_at_low || first_at_high) && (second_at_low || second_at_high))
                || depth_end_gap <= tol
            {
                continue;
            }
            let first_inner = if first_at_low { first_hi } else { first_lo };
            let second_inner = if second_at_low { second_hi } else { second_lo };
            let first_wall = faces.iter().find(|f| {
                f.axis == Some(first_axis)
                    && (center(&f.bb, first_axis) - first_inner).abs() <= tol
                    && overlap_len(&f.bb, &floor.bb, second_axis) >= second_span - tol
            });
            let second_wall = faces.iter().find(|f| {
                f.axis == Some(second_axis)
                    && (center(&f.bb, second_axis) - second_inner).abs() <= tol
                    && overlap_len(&f.bb, &floor.bb, first_axis) >= first_span - tol
            });
            let (Some(first_wall), Some(second_wall)) = (first_wall, second_wall) else {
                continue;
            };
            let first_depth = limits(&first_wall.bb, depth_axis);
            let second_depth = limits(&second_wall.bb, depth_axis);
            if (first_depth.0 - second_depth.0).abs() > tol
                || (first_depth.1 - second_depth.1).abs() > tol
            {
                continue; // a split side cannot define the complete removed box
            }
            let d_lo = first_depth.0.max(second_depth.0);
            let d_hi = first_depth.1.min(second_depth.1);
            if d_hi - d_lo <= tol || !(d_lo - tol <= depth_lo && depth_lo <= d_hi + tol) {
                continue;
            }
            let (width_axis, long_axis, width, length, w_center, lo, hi) =
                if first_span <= second_span {
                    (
                        first_axis,
                        second_axis,
                        first_span,
                        second_span,
                        (first_lo + first_hi) / 2.0,
                        second_lo,
                        second_hi,
                    )
                } else {
                    (
                        second_axis,
                        first_axis,
                        second_span,
                        first_span,
                        (second_lo + second_hi) / 2.0,
                        first_lo,
                        first_hi,
                    )
                };
            let record = Pocket {
                width_axis: AXES[width_axis],
                long_axis: AXES[long_axis],
                width: round_measurement(width, 2),
                length: round_measurement(length, 2),
                depth: round_measurement(d_hi - d_lo, 2),
                w_center: w_center.into(),
                lo: lo.into(),
                hi: hi.into(),
                d_lo: d_lo.into(),
                d_hi: d_hi.into(),
                open_sign: if floor.normal[depth_axis] > 0.0 {
                    1
                } else {
                    -1
                },
                edge_anchored: true,
                rectangular_boundary: false,
                floor_radius: None,
                floor_fillets: Vec::new(),
                body_key: Some(Vec::new().into()),
                end_radius: None,
                corner_radius: None,
            };
            candidates.push((
                d_hi - d_lo,
                Proposal {
                    planar: BTreeSet::from([floor.node, first_wall.node, second_wall.node]),
                    ..Proposal::new(record)
                },
            ));
        }
    }
    // Interpretations of one removed box share its centre: group them, then take the depth
    // only where one leg is uniquely the shallowest.
    let mut groups: Vec<Vec<(f64, Proposal<Pocket>)>> = Vec::new();
    for candidate in candidates {
        let centre = candidate.1.record.region_center();
        match groups
            .iter_mut()
            .find(|g| py::dist(&centre, &g[0].1.record.region_center()) <= tol)
        {
            Some(group) => group.push(candidate),
            None => groups.push(vec![candidate]),
        }
    }
    let mut out = Vec::new();
    for mut group in groups {
        group.sort_by(|a, b| py::order(a.0, b.0));
        if group.len() > 1 && group[1].0 - group[0].0 <= COORD_FLOOR {
            continue;
        }
        out.push(group.swap_remove(0).1);
    }
    out
}

#[cfg(test)]
mod cut_wall_tests {
    thread_local! {
        /// How often the reading of a cut wall ran: never where no wall was joined.
        pub(super) static READINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A part's recesses by family, with width, length and depth, smallest first.
    fn recesses(name: &str) -> Vec<(&'static str, [f64; 3])> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/cut_walls/{name}.step.gz"));
        let mut part = crate::read_step_file(&path).unwrap();
        if name.contains("turned") {
            let frame = crate::frames::infer_part_frame(&part).unwrap();
            part = part.transformed(&frame.normalisation()).unwrap();
        }
        let found = crate::features::inventory(&part).unwrap().accepted();
        let mut out = Vec::new();
        out.extend((found.slots.iter()).map(|s| ("slot", [s.width, s.length, *s.d_hi - *s.d_lo])));
        out.extend((found.pockets.iter()).map(|p| ("pocket", [p.width, p.length, p.depth])));
        out.extend(
            (found.channels.iter())
                .map(|c| ("channel", [c.width, *c.hi - *c.lo, *c.d_hi - *c.d_lo])),
        );
        out.extend(
            (found.rectangular_blind_slots.iter()).map(|b| ("blind", [b.width, b.length, b.depth])),
        );
        out.extend(
            (found.prismatic_pockets.iter()).map(|p| ("ring", [p.sides as f64, 0., p.depth])),
        );
        let notches = found.edge_open_prismatic_recesses.iter();
        out.extend(notches.map(|_| ("notch", [0.; 3])));
        out.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        out
    }

    fn check(name: &str, expected: &[(&str, [f64; 3])], joined: bool) {
        READINGS.set(0);
        let read = recesses(name);
        // Sizes are read to 0.01.
        assert!(
            read.len() == expected.len()
                && read.iter().zip(expected).all(|(r, e)| {
                    r.0 == e.0 && r.1.iter().zip(e.1).all(|(a, b)| (a - b).abs() < 0.0051)
                }),
            "{name}: {read:?}"
        );
        assert_eq!(READINGS.get() > 0, joined, "{name}");
    }

    /// #714: a wall that a hole cuts into strips is one wall, and what is left of the recess's corners
    /// is no recess of its own.
    #[test]
    fn a_wall_cut_by_a_hole_is_one_wall() {
        for (name, expected) in [
            ("pocket", vec![("pocket", [2., 7., 6.])]),
            ("pocket_turned_6_decimals", vec![("pocket", [2., 7., 6.])]),
            ("pocket_cut_by_two_halves", vec![("pocket", [2., 7., 6.])]),
            ("pocket_barely_cut", vec![("pocket", [2., 3., 6.])]),
            ("pocket_cut_in_both_walls", vec![("pocket", [2., 9., 6.])]),
            // The notch is its corner, which is read without the hole's wall, too.
            (
                "pocket_floor_mostly_gone",
                vec![("notch", [0.; 3]), ("pocket", [2., 2., 1.])],
            ),
            ("pocket_end_walls_cut", vec![("pocket", [2., 2., 4.])]),
            ("channel", vec![("channel", [2., 13., 6.])]),
            // Right through: the passage has it.
            ("through_slot", vec![]),
        ] {
            check(name, &expected, true);
        }
    }

    /// Floors with a round, a slot open at one edge: as without the hole.
    #[test]
    fn a_cut_recess_keeps_its_kind() {
        for (name, expected) in [
            ("round_floor", vec![("pocket", [12., 16., 5.])]),
            (
                "round_floor_below_the_cut",
                vec![("pocket", [8., 14., 10.])],
            ),
            ("round_floor_countersunk", vec![("pocket", [8., 16., 10.])]),
            ("round_floor_counterbored", vec![("pocket", [8., 16., 10.])]),
            ("hexagonal_pocket", vec![("ring", [6., 0., 8.])]),
            ("blind_slot", vec![("blind", [8., 20., 12.])]),
        ] {
            check(name, &expected, true);
        }
    }

    /// A ring over a cut is one only if it is as deep as the recess and its walls are whole.
    #[test]
    fn a_ring_over_a_cut_reaches_a_flat_floor() {
        // The hole also takes from the round of an end wall.
        check("small_round_floor", &[], true);
        // This slot, between the walls that no hole cuts, is read without the cut wall, too.
        check("round_floor_square", &[("slot", [10., 10., 7.])], true);
        check("chamfered_floor", &[], true);
        // So narrow that the chamfers take most of the floor: no slot that is open below.
        check("narrow_chamfered_floor", &[], true);
        check("divided_across_the_cut", &[("pocket", [5., 16., 8.])], true);
    }

    /// A reading over a cut is open all over its open end, and as long as both of its walls.
    #[test]
    fn a_cut_recess_is_whole() {
        // The opening itself has no second long wall; these two are what its corners leave in its ends.
        let ends = [("channel", [10.5, 24., 0.5]), ("channel", [10.5, 24., 1.3])];
        check("opening_with_a_wall_mostly_gone", &ends, true);
        check(
            "staggered_holes",
            &[("pocket", [6., 26., 9.]), ("slot", [6.5, 22., 6.])],
            true,
        );
    }

    /// Its walls end at their place as measured, not as published.
    #[test]
    fn a_small_divided_pocket_is_no_ring() {
        check(
            "small_divided_pocket",
            &[("pocket", [2.79, 3.09, 1.5])],
            false,
        );
    }

    /// Nothing is dropped only for lying in the box of a cut recess, or of any other.
    #[test]
    fn a_recess_beside_a_cut_one_stays() {
        let beside = [
            ("pocket", [4., 4., 10.]),
            ("pocket", [4., 14., 10.]),
            ("pocket", [9., 12., 8.]),
            ("pocket", [12., 18., 9.]),
        ];
        check("pocket_beside_a_groove", &beside, true);
        let crossed = [
            ("notch", [0.; 3]),
            ("notch", [0.; 3]),
            ("pocket", [3., 22., 6.]),
            ("slot", [5.5, 9.5, 4.]),
            ("pocket", [6.5, 9.5, 4.]),
            ("pocket", [9., 9.5, 4.]),
        ];
        check("recess_across_a_groove", &crossed, false);
    }

    /// Where the strips can't all be joined, or are no one wall, the cut-wall reading doesn't run.
    #[test]
    fn walls_that_stay_apart_are_read_as_before() {
        let keyway = ("pocket", [2., 8., 4.5 - 8_f64.sqrt()]);
        let side = ("pocket", [4., 6., 7. - 2.24_f64.sqrt() - 5.1]);
        let strips = [
            ("pocket", [8., 10., 2.]),
            ("slot", [8., 10., 2.]),
            ("slot", [8., 10., 4.5]),
        ];
        check("two_keyways", &[keyway, keyway], false);
        let land = [("pocket", [0.1, 2., 6.]), side, side];
        check("land_left_between", &land, false);
        let mut read = recesses("three_holes_one_at_a_corner");
        read.sort_by(|a, b| a.0.cmp(b.0).then(a.1.partial_cmp(&b.1).unwrap()));
        assert!(
            read.len() == 3 && read.iter().zip(strips).all(|(r, e)| r.0 == e.0),
            "{read:?}"
        );
        READINGS.set(0);
        recesses("three_holes_one_at_a_corner");
        assert_eq!(READINGS.get(), 0);
    }
}

#[cfg(test)]
mod void_tests {
    use super::*;
    use crate::features::support_patches::{polygon_part, ruled_prism};
    use crate::kernel::brep::Solid;

    // None means the solid failed validation. Otherwise check blocks itself,
    // and use the fresh context's cache to tell whether the full probe ran.
    fn compare(part: &Part, spans: Spans, long: usize, blocks: Option<bool>) -> bool {
        let ctx = Context::new(part);
        let scan = Scan::new(&ctx, 0);
        let wall = |x| {
            let f = scan
                .faces
                .iter()
                .find(|f| f.axis == Some(0) && f.bb.min[0] == x)
                .unwrap();
            scan.wall_of(f, 0)
        };
        let (left, right) = (wall(0.), wall(4.));
        assert!(left.face.normal[0] > 0. && right.face.normal[0] < 0.);
        let measured = prism_is_empty(&Context::new(part), 0, &spans, COORD_FLOOR);
        assert_eq!(scan.has_void_evidence(spans, long, &left, &right), measured);
        assert_eq!(
            scan.extrusion
                .get()
                .unwrap()
                .as_ref()
                .map(|e| e.blocks(spans, long)),
            blocks,
            "{spans:?}"
        );
        let key = (
            0,
            spans.map(|(a, b)| [a.to_bits(), b.to_bits()]),
            COORD_FLOOR.to_bits(),
        );
        assert_eq!(
            ctx.empty_prisms.lock().unwrap().get(&key).copied(),
            (blocks != Some(true)).then_some(measured)
        );
        measured
    }

    fn prism(depth: f64) -> Spans {
        [(0., 4.), (0., 12.), (0., depth)]
    }

    fn check(part: &Part, depth: f64, empty: bool) {
        assert_eq!(
            compare(part, prism(depth), 1, (!empty).then_some(true)),
            empty
        );
    }

    fn profile([left, right]: [f64; 2]) -> Vec<[f64; 2]> {
        vec![
            [-2., -3.],
            [6., -3.],
            [6., 12.],
            [4., 12.],
            [4., 0.],
            [right, 0.],
            [right, 12.],
            [left, 12.],
            [left, 0.],
            [0., 0.],
            [0., 12.],
            [-2., 12.],
        ]
    }

    fn extrude(base: &[[f64; 2]], depth: f64) -> Part {
        let ring = |z| base.iter().map(|&[x, y]| [x, y, z]).collect::<Vec<_>>();
        ruled_prism(&ring(0.), &ring(depth)).unwrap()
    }

    fn comb(thickness: f64, depth: f64) -> Part {
        extrude(&profile([1., 1. + thickness]), depth)
    }

    #[test]
    fn minimum_gap_keeps_a_material_sample_in_both_ray_directions() {
        let g = Extrusion::MIN_GAP;
        // Subtraction is exact for both the first opening and the tooth.
        for depth in [2., 6.] {
            let part = extrude(&profile([g, 2. * g]), depth);
            assert!(!compare(&part, prism(depth), 1, Some(true)));
        }
    }

    #[test]
    fn each_probe_end_needs_clearance_from_the_crossing() {
        let g = Extrusion::MIN_GAP;
        let part = extrude(&profile([g, 2. * g]), 6.);
        let mut spans = prism(6.);
        spans[0] = (0., 2. * g);
        assert!(!compare(&part, spans, 1, Some(true)));
        for width in [(g / 2., 2. * g), (0., 1.5 * g)] {
            spans[0] = width;
            compare(&part, spans, 1, Some(false));
        }
    }

    #[test]
    fn the_run_must_be_strictly_longest() {
        compare(&comb(1., 12.), prism(12.), 1, Some(false));
    }

    #[test]
    fn a_second_side_in_the_crossing_plane_prevents_rejection() {
        let mut base = profile([1., 2.]);
        // A notch in the back shares x = 1 with the tooth, outside its run.
        base.splice(1..1, [[1., -3.], [1., -1.], [2., -1.], [2., -3.]]);
        compare(&extrude(&base, 6.), prism(6.), 1, Some(false));
    }

    #[test]
    fn the_crossing_must_span_one_complete_strip() {
        let mut base = profile([1., 2.]);
        // The tooth still spans the probe, but another end now falls at y = 4.
        base.splice(2..2, [[6., 4.], [5., 4.], [5., 8.], [6., 8.]]);
        compare(&extrude(&base, 6.), prism(6.), 1, Some(false));
        // Conversely the next end is right but the run starts inside the side.
        let mut spans = prism(6.);
        spans[1].0 = 1.;
        compare(&comb(1., 6.), spans, 1, Some(false));
    }

    #[test]
    fn a_partial_depth_wrong_axis_or_missing_side_needs_a_probe() {
        let part = comb(1., 6.);
        compare(&part, prism(5.), 1, Some(false));
        compare(&part, prism(6.), 2, Some(false));
        let mut spans = prism(6.);
        spans[0] = (6., 7.);
        compare(&part, spans, 1, Some(false));
    }

    #[test]
    fn a_tooth_blocks_both_ray_directions_but_a_sliver_can_measure_empty() {
        for depth in [2., 6.] {
            check(&comb(1., depth), depth, false);
        }
        check(&comb(5e-12, 6.), 6., true);
    }

    // Inspect the tooth before the caps: changing the number of faces also
    // changes the expected cap edge count, an independent reason to decline.
    fn rebuild(mut part: Part, first: usize) -> Part {
        part.faces.swap(0, first);
        let solid = Solid::new((0..part.faces.len()).collect());
        let part = Part::new(part.faces, part.edges, vec![solid]);
        let caps: Vec<_> = part
            .faces
            .iter()
            .enumerate()
            .filter(|(_, f)| f.loops[0].edges.len() > 4)
            .map(|(i, _)| part.face_bounds(i).min[2])
            .collect();
        assert_eq!(caps.len(), 2);
        assert!(caps.contains(&0.) && caps.contains(&6.));
        part
    }

    fn tooth_side(part: &Part, x: f64) -> usize {
        (0..part.faces.len())
            .find(|&i| {
                let b = part.face_bounds(i);
                b.min[0] == x && b.max[0] == x
            })
            .unwrap()
    }

    #[test]
    fn a_window_in_a_comb_tooth_fails_the_single_loop_check() {
        let mut part = comb(1., 6.);
        let sides = [1., 2.].map(|x| tooth_side(&part, x));
        let rim = |x| [[x, 3., 1.], [x, 8., 1.], [x, 8., 5.], [x, 3., 5.]];
        let mut tunnel = ruled_prism(&rim(1.), &rim(2.)).unwrap();
        let offset = part.edges.len();
        let vertices = 2 * part.faces[0].loops[0].edges.len();
        for e in &mut tunnel.edges {
            e.vertices.0 += vertices;
            e.vertices.1 += vertices;
        }
        part.edges.extend(tunnel.edges);
        // Turn the cutter inside out. Its caps become holes in the tooth.
        for (i, mut f) in tunnel.faces.into_iter().enumerate() {
            let edges = &mut f.loops[0].edges;
            edges.reverse();
            for (id, forward) in edges {
                *id += offset;
                *forward = !*forward;
            }
            if let Some(&side) = sides.get(i) {
                part.faces[side].loops.extend(f.loops);
            } else {
                f.reversed = true;
                part.faces.push(f);
            }
        }
        let part = rebuild(part, sides[0]);
        assert!(part.solid_is_geometrically_valid(0));
        assert_eq!(part.faces[0].loops.len(), 2);
        assert!(!compare(&part, prism(6.), 1, None));
    }

    #[test]
    fn a_missing_tooth_end_leaves_an_unpaired_edge() {
        let mut part = comb(1., 6.);
        let side = tooth_side(&part, 1.);
        let end = (0..part.faces.len())
            .find(|&i| {
                let b = part.face_bounds(i);
                b.min == [1., 12., 0.] && b.max == [2., 12., 6.]
            })
            .unwrap();
        part.faces.remove(end);
        let part = rebuild(part, side - usize::from(end < side));
        assert!(!part.solid_is_valid(0));
        assert!(
            part.face_edges(0)
                .iter()
                .any(|&e| part.edge_faces()[e].len() == 1)
        );
        compare(&part, prism(6.), 1, None);
    }

    // Two facing end blocks and, between them, either a single sheet or
    // a thick wall whose window passes the entire inset prism.
    fn between_blocks(window: bool) -> Part {
        let mut points = Vec::new();
        let mut faces = Vec::new();
        let mut block = |xs: [f64; 2], margin: f64, inside: bool| {
            let n = points.len();
            for x in xs {
                let m = margin;
                points.extend([
                    [x, -m, -m],
                    [x, 12. + m, -m],
                    [x, 12. + m, 6. + m],
                    [x, -m, 6. + m],
                ]);
            }
            for mut face in [
                [3, 2, 1, 0],
                [4, 5, 6, 7],
                [0, 1, 5, 4],
                [1, 2, 6, 5],
                [2, 3, 7, 6],
                [3, 0, 4, 7],
            ] {
                if inside {
                    face.reverse();
                }
                faces.push(face.map(|i| n + i).to_vec());
            }
        };
        block([-2., 0.], 0., false);
        block([4., 6.], 0., false);
        block([1., 3.], if window { 2. } else { 0. }, false);
        if window {
            block([1., 3.], 1., true);
        } else {
            faces.truncate(13);
        }
        let mut part = polygon_part(&points, &faces, true).unwrap();
        if window {
            for i in 0..2 {
                let hole = part.faces.remove(18).loops.remove(0);
                part.faces[12 + i].loops.push(hole);
            }
        }
        let solid = Solid::new((0..part.faces.len()).collect());
        Part::new(part.faces, part.edges, vec![solid])
    }

    #[test]
    fn the_probe_fits_through_a_window() {
        let part = between_blocks(true);
        assert!(part.solid_is_geometrically_valid(0));
        check(&part, 6., true);
    }

    #[test]
    fn an_open_sheet_does_not_fill_the_probe() {
        let part = between_blocks(false);
        assert!(!part.solid_is_valid(0));
        check(&part, 6., true);
    }
}

#[cfg(test)]
mod axis_tie_tests {
    use super::*;
    #[test]
    fn tied_overlap_and_envelope_refuses_after_axis_permutation_and_reversal() {
        for axes in [[0, 1], [1, 0], [0, 2], [2, 0], [1, 2], [2, 1]] {
            assert_eq!(slot_axes(axes, [12., 12.], [40.; 3]), None);
            assert_eq!(
                slot_axes(axes, [12.1, 12.], [40.; 3]),
                Some((axes[0], axes[1]))
            );
            let mut envelope = [40.; 3];
            envelope[axes[1]] = 60.;
            assert_eq!(
                slot_axes(axes, [12., 12.], envelope),
                Some((axes[1], axes[0]))
            );
        }
    }
}

#[cfg(test)]
mod pocket_boundary_tests {
    use super::*;
    use crate::kernel::step::{IDENTITY, read_step_file, read_step_file_placed};

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/parts")
            .join(name)
    }

    #[test]
    fn complete_rectangular_and_stubby_obround_pockets_claim_all_walls_under_axis_motion() {
        for (name, rectangular) in [
            ("7f97f8ab4443654f.step.gz", true),
            ("d11127fa3f888a5a.step.gz", false),
        ] {
            for axes in [
                [0, 1, 2],
                [0, 2, 1],
                [1, 0, 2],
                [1, 2, 0],
                [2, 0, 1],
                [2, 1, 0],
            ] {
                let mut at = [[0.; 4]; 3];
                let inversions = (0..3)
                    .map(|i| (i + 1..3).filter(|&j| axes[i] > axes[j]).count())
                    .sum::<usize>();
                for i in 0..3 {
                    at[axes[i]][i] = if i == 0 && inversions % 2 == 1 {
                        -1.
                    } else {
                        1.
                    };
                    at[i][3] = [123.456, -78.9, 41.3][i];
                }
                for placement in [IDENTITY, at] {
                    let part = read_step_file_placed(&fixture(name), &placement).unwrap();
                    let ctx = Context::new(&part);
                    let found = super::super::pockets::discover_verified(&ctx).unwrap();
                    let [pocket] = &found[..] else {
                        panic!("{name}: {found:?}")
                    };
                    assert_eq!(pocket.defining, [6, 7, 8, 9], "{name}: {placement:?}");
                    assert_eq!(pocket.context, [10], "only the floor is consulted");
                    assert_eq!(pocket.record.rectangular_boundary, rectangular);
                    let depth = pocket.record.depth_axis();
                    assert!(
                        graph::normal(&part, 10).unwrap()[depth].abs()
                            > 1. - super::super::policy::AXIS_ZERO_COS
                    );
                }
            }
        }
    }

    #[test]
    fn an_intact_floor_completes_an_intersected_mouth_but_not_competing_seeds() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/interrupted_pocket_mouth.step");
        let part = read_step_file(&path).unwrap();
        let ctx = Context::new(&part);
        let found = super::super::pockets::discover_verified(&ctx).unwrap();
        let [pocket] = &found[..] else {
            panic!("{found:?}")
        };
        assert_eq!(pocket.defining, [9, 10, 11, 14]);
        assert_eq!(pocket.context, [15]);
        assert!(
            !pocket.record.rectangular_boundary,
            "the crossing shortens an end wall"
        );
        let scan = Scan::new(&ctx, 0);
        let mut seed = pocket_proposals(&ctx, 0, true).unwrap().remove(0);
        seed.planar = BTreeSet::from([9, 11]);
        seed.constituent.clear();
        for found in attach_intact_floor_walls(&scan, vec![seed.clone(), seed]) {
            assert_eq!(found.defining(), BTreeSet::from([9, 11]));
            assert!(found.constituent.is_empty());
        }
    }

    #[test]
    fn a_cavity_claimed_by_two_seeds_does_not_expand_either_seed() {
        for name in ["7f97f8ab4443654f.step.gz", "d11127fa3f888a5a.step.gz"] {
            let part = read_step_file(&fixture(name)).unwrap();
            let ctx = Context::new(&part);
            let scan = Scan::new(&ctx, 0);
            let mut seed = pocket_proposals(&ctx, 0, true).unwrap().remove(0);
            seed.planar = if seed.caps.is_empty() {
                BTreeSet::from([6, 8])
            } else {
                BTreeSet::new()
            };
            seed.constituent.clear();
            assert!(!rectangular_boundary(&scan, &seed));
            let defining = seed.defining();
            assert_eq!(defining.len(), 2);
            for found in attach_complete_pocket_regions(&scan, vec![seed.clone(), seed]) {
                assert_eq!(found.defining(), defining);
                assert!(found.constituent.is_empty());
            }
        }
    }
}

/// Closed, floored cavities whose nonanalytic transitions cannot prove a radius.
pub(crate) fn floor_blend_refusals(ctx: &Context<'_>) -> Vec<super::discovery::DiscoveryRefusal> {
    ctx.part
        .solids
        .iter()
        .enumerate()
        .flat_map(|(solid, _)| {
            ctx.floor_blends[solid]
                .get_or_init(|| floor_blends::analyse(&Scan::new(ctx, solid)))
                .unsupported
                .iter()
                .cloned()
                .map(|faces| {
                    super::discovery::DiscoveryRefusal::new("unsupported_floor_transition", faces)
                })
        })
        .collect()
}
