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
//! Two exact shortcuts come first.

use std::f64::consts::{PI, TAU};

use super::brep::Edge;
use super::classify::{Classifier, State};
use super::geom::{self, Bounds, COORD_FLOOR, Curve, Frame, Surface, V3};
use super::rays::{RayCaster, ray_meets_box};

/// A probe region: an axis-aligned box, a solid (its part's first solid), or a planar region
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
                let twice: f64 = lp
                    .iter()
                    .flat_map(|e| e.points.windows(2))
                    .map(|w| w[0][u] * w[1][v] - w[1][u] * w[0][v])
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
const MAX_DEPTH: usize = 5;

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
fn airless_volume(solid: &Classifier<'_>, probe: &Probe<'_>) -> Option<f64> {
    let (sb, pb) = (solid.rays().bounds(), own_box(probe));
    if (0..3).all(|k| pb.min[k] >= sb.min[k] - COORD_FLOOR && pb.max[k] <= sb.max[k] + COORD_FLOOR)
    {
        return probe_volume(probe);
    }
    let region = overlap(&sb, &pb)?;
    Some(measured(solid, probe, region, 0.0, &|_| false, false)?.0[0])
}

/// The volume *probe* shares with the material classified by *solid*.
///
/// Emptiness and fullness are decided exactly, on the probe drawn in by `COORD_FLOOR`: if no
/// material reaches that interior the probe is empty, and if no air does it is full, the part of
/// it outside the solid's box counting as air. Material
/// or air that reaches no deeper than the coordinate tolerance is where the probe's boundary
/// lies on the solid's within the file's own precision, and is what the probes' 1e-6 insets
/// exist to ignore. Anything between is measured on the probe itself.
///
/// `None` when the question cannot be answered: a line the rays cannot resolve (a face they
/// cannot intersect, or crossings whose parity stays odd), a probe clear of every face whose
/// centre the classifier cannot place, or a solid probe whose own volume is unknown. An
/// unanswered line is never read as air.
pub fn common_volume(solid: &Classifier<'_>, probe: &Probe<'_>) -> Option<f64> {
    let ([material, air], _) = shared(solid, probe, COORD_FLOOR, &|_| false)?;
    if material == 0.0 {
        Some(0.0)
    } else if air == 0.0 {
        airless_volume(solid, probe)
    } else {
        Some(shared(solid, probe, 0.0, &|_| false)?.0[0])
    }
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
pub fn fills_at_most(solid: &Classifier<'_>, probe: &Probe<'_>, limit: f64) -> bool {
    let Some(whole) = probe_volume(probe).filter(|&v| v > 0.0) else {
        return false;
    };
    let at_most = |volume: Option<f64>| volume.is_some_and(|v| v / whole <= limit);
    // The passes below run over the probe's ray box. Where its own box is smaller and either
    // reaches past the solid's, only the complete answer knows which one to measure over.
    let (sb, pb, own) = (solid.rays().bounds(), probe.bounds(), own_box(probe));
    let past = (0..3).any(|k| pb.min[k] < sb.min[k] || pb.max[k] > sb.max[k]);
    if past && (pb.min != own.min || pb.max != own.max) {
        return at_most(common_volume(solid, probe));
    }
    // Only rejection may use an original slab out of order. A positive inset
    // witness rules out emptiness; a raw witness above the limit rules out the
    // nonnegative full integral. Acceptance still completes every required pass.
    let witness = (0.0..1.0).contains(&limit);
    let Some(([material, air], short)) = shared_with_witness(
        solid,
        probe,
        COORD_FLOOR,
        &|[m, a]| m > 0.0 && (limit < 1.0 || a > 0.0),
        witness,
    ) else {
        return false;
    };
    if material == 0.0 {
        return at_most(Some(0.0));
    }
    if air == 0.0 && !short {
        return at_most(airless_volume(solid, probe));
    }
    match shared_with_witness(solid, probe, 0.0, &|[m, _]| m / whole > limit, witness) {
        Some(([m, _], false)) => {
            if !at_most(Some(m)) {
                return false;
            }
            if short {
                // A prefix containing material cannot be empty, but it need not
                // have reached air or an unanswered line. Before accepting, finish
                // the inset pass and retain its exact empty/full conventions.
                match shared(solid, probe, COORD_FLOOR, &|_| false) {
                    Some(([0.0, _], _)) => return at_most(Some(0.0)),
                    Some(([_, 0.0], _)) => return at_most(airless_volume(solid, probe)),
                    Some(_) => {}
                    None => return false,
                }
            }
            true
        }
        // Unanswered, or an original raw slab or prefix strictly exceeds *limit*.
        // Nonnegative lengths and positive weights cannot reduce it; equality does not reject.
        _ => false,
    }
}

/// The probe's own volume; `None` for a solid probe whose mass cannot be integrated.
pub fn probe_volume(probe: &Probe<'_>) -> Option<f64> {
    match probe {
        Probe::Box(b) => {
            let s = geom::sub(b.max, b.min);
            Some(s[0] * s[1] * s[2])
        }
        Probe::Solid(rays) => rays.part.solid_mass(0).map(|m| m.0),
        Probe::Prism(prism) => Some(prism.area() * (prism.hi - prism.lo)),
    }
}

impl Probe<'_> {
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
            Probe::Solid(rays) => intervals(rays, origin, dir, reach)?,
            Probe::Prism(prism) => prism.intervals(origin, dir, reach),
        })
    }

    /// Where a straight segment p–q pierces the probe's faces; `None` where a solid probe's
    /// rays cannot resolve the segment.
    fn pierce(&self, p: V3, q: V3) -> Option<Vec<V3>> {
        let Some(dir) = geom::unit(geom::sub(q, p)) else {
            return Some(Vec::new());
        };
        let span = geom::dist(p, q);
        let ts: Vec<f64> = match self {
            Probe::Box(_) | Probe::Prism(_) => self
                .intervals(p, dir, span)?
                .into_iter()
                .flat_map(|(a, b)| [a, b])
                .collect(),
            Probe::Solid(rays) => rays.hits(p, dir, span)?.iter().map(|h| h.t).collect(),
        };
        Some(
            ts.into_iter()
                .map(|t| geom::add(p, geom::scale(dir, t)))
                .collect(),
        )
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

/// A direction with the range of a probe's points along it ([`planar_slabs`]).
type Slab = (V3, f64, f64);

impl<'a> Side<'a> {
    /// The solid's faces whose boxes meet *region* and, when *slabs* are given, reach every
    /// one of them: a face clear of a slab cannot bend a length inside the probe.
    fn of_solid(rays: &'a RayCaster<'a>, region: &Bounds, slabs: Option<&[Slab]>) -> Self {
        let mut faces = faces_meeting(rays, region);
        if let Some(slabs) = slabs {
            faces.retain(|&f| !box_misses_slabs(&rays.face_boxes[f], slabs));
        }
        let part = rays.part;
        let mut ids: Vec<usize> = faces.iter().flat_map(|&f| part.face_edges(f)).collect();
        ids.sort_unstable();
        ids.dedup();
        let edges = ids
            .into_iter()
            .map(|e| Polyline::of(&part.edges[e]))
            .collect();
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
        Side {
            edges,
            extents: vec![None; planes.len()],
            planes,
            curved: !curved_faces.is_empty(),
            curved_faces,
            rays: Some(rays),
        }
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
            let (Some(&first), Some(&last)) = (e.points.first(), e.points.last()) else {
                continue;
            };
            for x in [prism.lo, prism.hi] {
                let points: Vec<V3> = e.points.iter().map(|&p| at(p, x)).collect();
                edges.push(Polyline {
                    points: points.into(),
                    curve: None,
                    straight: e.straight,
                });
            }
            edges.push(Polyline {
                points: vec![at(first, prism.lo), at(first, prism.hi)].into(),
                curve: None,
                straight: true,
            });
            if !e.straight {
                curved = true;
            } else if let Some(n) = geom::unit(geom::cross(geom::sub(last, first), unit_axis)) {
                planes.push((n, geom::dot(n, at(first, prism.lo)), b, None));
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

impl<'a> Polyline<'a> {
    fn of(edge: &'a Edge) -> Self {
        // Conics invert in closed form; other curves keep their samples' crossing, within the
        // chordal error, and the adaptive rule absorbs the difference.
        let conic = matches!(edge.curve, Curve::Circle { .. } | Curve::Ellipse { .. });
        let curve = conic.then_some(&edge.curve);
        let straight = matches!(edge.curve, Curve::Line { .. });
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
fn shared(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
    inset: f64,
    stop: &dyn Fn(Pair) -> bool,
) -> Option<(Pair, bool)> {
    shared_with_witness(solid, probe, inset, stop, false)
}

/// As [`shared`], optionally visiting original slabs for a sufficient rejection
/// before the ordered prefix. A partial witness is never a complete volume.
fn shared_with_witness(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
    inset: f64,
    stop: &dyn Fn(Pair) -> bool,
    witness: bool,
) -> Option<(Pair, bool)> {
    match overlap(&solid.rays().bounds(), &probe.bounds()) {
        Some(region) => measured(solid, probe, region, inset, stop, witness),
        None => Some(([0.0, probe_volume(probe)?], false)),
    }
}

/// As [`shared_with_witness`], over the part of the probe within *region*.
fn measured(
    solid: &Classifier<'_>,
    probe: &Probe<'_>,
    region: Bounds,
    inset: f64,
    stop: &dyn Fn(Pair) -> bool,
    witness: bool,
) -> Option<(Pair, bool)> {
    let rays = solid.rays();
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
    let slabs = match probe {
        Probe::Solid(p) => planar_slabs(p),
        _ => None,
    };
    let mut mine = Side::of_solid(rays, &region, slabs.as_deref());
    let mut theirs = match probe {
        Probe::Box(b) => Side::of_box(b),
        Probe::Solid(p) => Side::of_solid(p, &region, None),
        Probe::Prism(p) => Side::of_prism(p),
    };
    // Slices across the probe's longest side, lines along its middle one (#505); a prism whose
    // run lies off every axis is sliced across its run, where its vertices sit at two heights
    // only.
    let run = match probe {
        Probe::Solid(p) => slabs.as_deref().and_then(prism_run).map(|r| (p, r)),
        _ => None,
    };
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
    if h1 <= h0 || across.1 <= across.0 {
        return Some(([0.0, 0.0], false));
    }
    // The integrators take plain lengths: a line either shape cannot resolve is noted here, and
    // the whole answer refused.
    let unresolved = std::cell::Cell::new(false);
    let length = |h: f64, s: f64| {
        // One unanswered line already refuses this whole pass. Later samples
        // cannot restore an answer, and the accumulated numbers will be discarded:
        // these placeholder zeros must never become a published air/material result.
        if unresolved.get() {
            return [0.0, 0.0];
        }
        #[cfg(test)]
        tests::SHARED_LINES.with(|count| count.set(count.get() + 1));
        let origin = geom::add(
            geom::add(geom::scale(frame.z, h), geom::scale(frame.x, s)),
            geom::scale(frame.y, start),
        );
        let (Some(material), Some(probed)) = (
            intervals(rays, origin, frame.y, reach),
            probe.intervals(origin, frame.y, reach),
        ) else {
            unresolved.set(true);
            return [0.0, 0.0];
        };
        let inside: Vec<(f64, f64)> = probed
            .into_iter()
            .map(|(a, b)| (a + inset, b - inset))
            .filter(|(a, b)| a < b)
            .collect();
        [
            overlap_length(&material, &inside),
            overlap_length(&gaps(&material, reach), &inside),
        ]
    };
    let rule = if mine.curved || theirs.curved {
        Rule::Adaptive(1e-10 * whole)
    } else {
        Rule::Exact
    };

    // Breaks in height: both shapes' vertices and turning points, and each shape's straight
    // edges piercing the other's faces.
    let at = |v: V3, axis: V3| geom::dot(v, axis);
    let mut hs: Vec<f64> = Vec::new();
    for e in mine.edges.iter().chain(&theirs.edges) {
        hs.extend(turning_points(&e.points, frame.z));
    }
    for e in mine.edges.iter().filter(|e| e.straight) {
        for w in e.points.windows(2) {
            hs.extend(probe.pierce(w[0], w[1])?.iter().map(|v| at(*v, frame.z)));
        }
    }
    for e in theirs.edges.iter().filter(|e| e.straight) {
        for w in e.points.windows(2) {
            if let Some(dir) = geom::unit(geom::sub(w[1], w[0])) {
                let hits = rays.hits(w[0], dir, geom::dist(w[0], w[1]))?;
                hs.extend(
                    hits.iter()
                        .map(|hit| at(geom::add(w[0], geom::scale(dir, hit.t)), frame.z)),
                );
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
    let area = |h: f64| {
        if unresolved.get() {
            return [0.0, 0.0];
        }
        let mut ss: Vec<f64> = Vec::new();
        for e in mine.edges.iter().chain(&theirs.edges) {
            ss.extend(crossings(e, frame.z, h, frame.x));
        }
        ss.extend(
            plane_breaks_in(&mine, &theirs, frame.z, h, pairs.as_deref())
                .into_iter()
                .map(|v| at(v, frame.x)),
        );
        for (curved, flat) in [(&mine, &theirs), (&theirs, &mine)] {
            ss.extend(
                plane_cuts(curved, flat, frame.z, h, &region)
                    .into_iter()
                    .map(|v| at(v, frame.x)),
            );
        }
        integrate(&|s| length(h, s), across, ss, rule.per(h1 - h0))
    };
    let total = if witness {
        let slab = |lo, hi| {
            let value = rule.interval(&area, lo, hi, h1 - h0);
            (!unresolved.get()).then_some(value)
        };
        integrate_witness_slabs(&slab, (h0, h1), hs, stop)?
    } else {
        integrate_until(&area, (h0, h1), hs, rule, &|total| {
            unresolved.get() || stop(total)
        })
    };
    (!unresolved.get()).then_some(total)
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

/// The material intervals along a ray that starts outside the solid, by the parity of its
/// crossings. Crossings closer than the kernel can tell apart are one (a ray through an edge
/// meets both faces there); a line still left odd (a graze) is nudged off it, first by
/// nanometres, then by up to the coordinate floor: a line that close to a vertex or edge
/// passes where the file itself does not place the boundary (vertices can lie off their curves:
/// 3e-8 on the tilted pocket parts, `tests/tilted_probe.rs`), and the faces there can each put
/// the crossing outside their trims, or each claim it. Between breaks the length varies
/// continuously, so a line that near stands for the one asked (breaks closer than the floor put
/// Gauss points that near a corner: a probe inset 1e-6 from a face's plane has its vertices
/// 1e-6 from the face's). The nudge is square to the line, so the hits keep their place along
/// it and line up with the other shape's unnudged intervals. `None` when a face the line meets
/// cannot be intersected, or the parity is still odd after the nudges.
fn intervals(rays: &RayCaster<'_>, origin: V3, dir: V3, reach: f64) -> Option<Vec<(f64, f64)>> {
    // A fixed skew direction with its part along the line removed; the second candidate
    // serves a line running along the first.
    let square = |v: V3| geom::sub(v, geom::scale(dir, geom::dot(v, dir)));
    let side = [[1.0, 2.0, 3.0], [3.0, -1.0, 2.0]]
        .map(square)
        .into_iter()
        .max_by(|a, b| geom::norm(*a).total_cmp(&geom::norm(*b)))
        .and_then(geom::unit)?;
    for nudge in [0.0, 1e-9, 2e-9, 3e-9, 1e-7, 3e-7, COORD_FLOOR] {
        let o = geom::add(origin, geom::scale(side, nudge));
        let hits = rays.trimmed_hits(o, dir, reach)?;
        let mut ts: Vec<f64> = Vec::new();
        for h in hits {
            if ts.last().is_none_or(|&last| h.t - last > 1e-9) {
                ts.push(h.t);
            }
        }
        if ts.len().is_multiple_of(2) {
            return Some(ts.chunks(2).map(|c| (c[0], c[1])).collect());
        }
    }
    None
}

/// The total length the two sets of intervals share. A shared stretch shorter than a nanometre
/// is two coincident ends (a probe face lying on a solid face) seen through rounding, and shares
/// nothing.
fn overlap_length(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    let mut total = 0.0;
    for &(a0, a1) in a {
        for &(b0, b1) in b {
            let shared = a1.min(b1) - a0.max(b0);
            if shared > 1e-9 {
                total += shared;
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

/// Where an edge crosses the plane `axis · p = x`, as coordinates along *across*: found between
/// its samples, then, on a curve, solved on the curve itself.
fn crossings(edge: &Polyline<'_>, axis: V3, x: f64, across: V3) -> Vec<f64> {
    let mut out = Vec::new();
    for w in edge.points.windows(2) {
        let (p, q) = (w[0], w[1]);
        let (dp, dq) = (geom::dot(p, axis) - x, geom::dot(q, axis) - x);
        if dp * dq > 0.0 || dp == dq {
            continue;
        }
        let linear = geom::add(p, geom::scale(geom::sub(q, p), dp / (dp - dq)));
        let at = match edge.curve {
            None => linear,
            Some(curve) => on_curve(curve, p, q, axis, x).unwrap_or(linear),
        };
        out.push(geom::dot(at, across));
    }
    out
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
/// straight outline), or by four-point Gauss halved until the halves agree.
#[derive(Clone, Copy)]
enum Rule {
    Exact,
    Adaptive(f64),
}

impl Rule {
    /// One original interval, retaining its tolerance share and arithmetic.
    fn interval(self, f: &dyn Fn(f64) -> Pair, lo: f64, hi: f64, extent: f64) -> Pair {
        match self {
            Rule::Exact => gauss2(f, lo, hi),
            Rule::Adaptive(tol) => {
                let share = tol * (hi - lo) / extent;
                let (coarse, fine) = (gauss2(f, lo, hi), gauss4(f, lo, hi));
                if (0..2).all(|i| (fine[i] - coarse[i]).abs() <= share) {
                    fine
                } else {
                    adapt(f, lo, hi, fine, share, 0)
                }
            }
        }
    }

    /// The rule for an inner integral, its tolerance shared over an outer extent.
    fn per(self, extent: f64) -> Rule {
        match self {
            Rule::Exact => Rule::Exact,
            Rule::Adaptive(tol) => Rule::Adaptive(tol / extent),
        }
    }
}

const GAUSS4: [(f64, f64); 4] = [
    (-0.861_136_311_594_052_6, 0.347_854_845_137_453_9),
    (-0.339_981_043_584_856_3, 0.652_145_154_862_546_1),
    (0.339_981_043_584_856_3, 0.652_145_154_862_546_1),
    (0.861_136_311_594_052_6, 0.347_854_845_137_453_9),
];

/// ∫ f over [lo, hi], by *rule* on each interval between the *breaks* that fall inside it.
fn integrate(f: &dyn Fn(f64) -> Pair, range: (f64, f64), breaks: Vec<f64>, rule: Rule) -> Pair {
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
    rule: Rule,
    stop: &dyn Fn(Pair) -> bool,
) -> (Pair, bool) {
    if hi <= lo {
        return ([0.0, 0.0], false);
    }
    let breaks = integration_breaks((lo, hi), breaks);
    let mut total = [0.0, 0.0];
    for (at, w) in breaks.windows(2).enumerate() {
        let part = rule.interval(f, w[0], w[1], hi - lo);
        total = add(total, part);
        if at + 2 < breaks.len() && stop(total) {
            return (total, true);
        }
    }
    (total, false)
}

/// The same geometric intervals used by the complete and prefix integrators.
fn integration_breaks((lo, hi): (f64, f64), breaks: Vec<f64>) -> Vec<f64> {
    let mut breaks: Vec<f64> = breaks.into_iter().filter(|&x| lo < x && x < hi).collect();
    breaks.extend([lo, hi]);
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|x, y| *x - *y <= 1e-9 * (hi - lo));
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

fn adapt(f: &dyn Fn(f64) -> Pair, x0: f64, x1: f64, whole: Pair, tol: f64, depth: usize) -> Pair {
    let xm = 0.5 * (x0 + x1);
    let (l, r) = (gauss4(f, x0, xm), gauss4(f, xm, x1));
    let both = add(l, r);
    let settled = (0..2).all(|i| (both[i] - whole[i]).abs() <= tol);
    if settled || depth >= MAX_DEPTH {
        return both;
    }
    add(
        adapt(f, x0, xm, l, tol / 2.0, depth + 1),
        adapt(f, xm, x1, r, tol / 2.0, depth + 1),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        pub(super) static SHARED_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(super) static THREE_PLANES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
        assert_eq!(common_volume(&solid, &probe), None);
        assert_eq!(
            SHARED_LINES.get(),
            1,
            "the first unanswered line settles refusal"
        );
        for limit in [0.0, 0.5, 1.0] {
            SHARED_LINES.set(0);
            assert!(!fills_at_most(&solid, &probe, limit));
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
        let (mut faces, mut edges, mut solids) = (Vec::new(), Vec::new(), Vec::new());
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
            let prism = raw.transformed(&tilt).unwrap();
            let (f_base, e_base, v_base) = (faces.len(), edges.len(), 2 * sides * tier);
            for mut e in prism.edges {
                e.vertices = (e.vertices.0 + v_base, e.vertices.1 + v_base);
                edges.push(e);
            }
            for mut f in prism.faces {
                f.solid = Some(tier);
                f.loops
                    .iter_mut()
                    .flat_map(|l| &mut l.edges)
                    .for_each(|(e, _)| *e += e_base);
                faces.push(f);
            }
            solids.push(crate::brep::Solid::new((f_base..faces.len()).collect()));
        }
        crate::Part::new(faces, edges, solids)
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
        let mine = Side::of_solid(solid.rays(), &region, None).with_extents();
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
}
