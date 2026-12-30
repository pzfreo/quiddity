//! Rays against a solid's faces — the stand-in for `IntCurvesFace_ShapeIntersector`: every
//! point where a ray meets a face within its trimming loops, with the face it meets. A hit on a
//! face's boundary counts as on the face (OpenCascade reports `ON` points too), so a ray through
//! an edge meets both faces there.
//!
//! Faces are found through a bounding-volume hierarchy of their boxes, so a ray costs about
//! the logarithm of the face count plus the faces it actually passes near.

use super::brep::{Edge, Part};
use super::geom::{self, Bounds, COORD_FLOOR, Surface, V3};
use super::sampling::{CHORD_TOLERANCE, edge_interval};

/// The largest cosine between a ray and a surface's normal at which a tangential root is a touch
/// rather than a crossing: a double root sits where the ray is square to the normal, to within
/// the discriminant's rounding.
const TOUCH_COS: f64 = 1e-6;

/// How many bands of a straying edge a crossing past the neighbouring surface may lie from the
/// edge and still be taken for the edge's overshoot ([`RayCaster::overshoots`]).
///
/// Empirical, not derived (verdict: undetermined). Over the corpus tests (classify, probes,
/// drawings, the recognisers' corpus run) the overshoots that matter are nist_ftc_10's cross
/// bores (face 175, edge 402), up to 1.64 bands from the edge; below 1.8 bands
/// `_recess_reduce` #5 there is refused. The next points past a neighbour lie 22.6 bands and
/// more from their edge (cgb207's faces 175 and 64), and taking those for overshoots breaks
/// parity at 70 bands (classify point cgb207 #286). Every value from 1.8 to 50 gives the same
/// test results; within it the drawings' visibility rays alone see a difference (two dozen
/// of their points on cgb217 and nist_ctc_05 lie 2 to 4 bands from an edge), which no view's
/// score shows. A derivation would follow how far along the surface an edge's stray carries the
/// boundary (the stray over the sine of the angle between the faces); none is made.
const OVERSHOOT_BANDS: f64 = 4.0;

/// One meeting of a ray with a face, `t` along the (unit) direction.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Hit {
    pub t: f64,
    pub face: usize,
}

/// How a ray's crossing meets its face: inside its trim, within the polyline tolerance of an
/// edge (on the boundary, where a neighbour may claim the same crossing), or only in the band
/// of an edge that strays from the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Contact {
    Interior,
    /// Within the tolerance of an edge; *inside* says whether the trim itself contains it.
    Edge {
        inside: bool,
    },
    Band(usize, f64),
}

/// A crossing with how it meets its face and whether the ray touches the surface there
/// tangentially (and so may not cross it at all).
struct Crossing {
    hit: Hit,
    contact: Contact,
    tangent: bool,
    /// The surface parameters of the crossing, where the intersection itself found them.
    uv: Option<(f64, f64)>,
}

/// Exact signed coordinate axes, in local frame order.
fn axes(frame: &geom::Frame) -> Option<[usize; 3]> {
    let [x, y, z] = [frame.x, frame.y, frame.z].map(|v| v.map(f64::abs));
    let [i, j, k] = [x, y, z].map(geom::dominant_axis);
    let unit = |a| [0, 1, 2].map(|b| if a == b { 1. } else { 0. });
    (i != j && j != k && k != i && [x, y, z] == [i, j, k].map(unit)).then_some([i, j, k])
}

pub(super) enum Node {
    Leaf(Vec<usize>),
    Split(Box<Bounds>, Box<Node>, Box<Bounds>, Box<Node>),
}

/// Geometry-only edge queries shared by all ray casters borrowing the same part.
/// Cracks use every adjacent face in the part, independent of selected faces or edge tolerance.
#[derive(Debug)]
pub(super) struct RayEdges {
    boxes: Vec<Bounds>,
    runs: Vec<Vec<Bounds>>,
    cracks: Vec<std::sync::OnceLock<f64>>,
    /// Geometry-only cylinder trim checks, shared across probe passes.
    walls: std::sync::OnceLock<Box<[WallChecks]>>,
    /// The spline edges between flat faces that aren't proved straight ([`super::volume`]).
    pub(super) bent: std::sync::OnceLock<Vec<usize>>,
}

#[derive(Debug, Default)]
struct WallChecks {
    full: std::sync::OnceLock<bool>,
    clearance: std::sync::OnceLock<Option<f64>>,
}

/// The boxes of the faces rays meet, indexed by part face number.
#[derive(Debug, PartialEq)]
pub(super) enum FaceBoxes<'a> {
    /// One per part face, shared by every caster of the part.
    Part(&'a [Bounds]),
    /// Only the faces of one caster: ascending face numbers, each with its box, so the
    /// storage and the work to build it follow the solid, not the part.
    Local(Vec<(usize, Bounds)>),
}

impl std::ops::Index<usize> for FaceBoxes<'_> {
    type Output = Bounds;

    fn index(&self, f: usize) -> &Bounds {
        match self {
            FaceBoxes::Part(boxes) => &boxes[f],
            FaceBoxes::Local(boxes) => {
                // A face rays do not meet has no box: out of range, as indexing a part's would be.
                let i = boxes
                    .binary_search_by_key(&f, |&(face, _)| face)
                    .unwrap_or(boxes.len());
                &boxes[i].1
            }
        }
    }
}

pub struct RayCaster<'a> {
    pub(super) part: &'a Part,
    /// The faces rays meet.
    pub(super) faces: Vec<usize>,
    /// A box that certainly contains each face (freeform faces use their control points).
    pub(super) face_boxes: FaceBoxes<'a>,
    pub(super) edge_boxes: &'a [Bounds],
    /// Per part edge: the box of each run of [`RUN`] polyline segments, padded by
    /// [`run_slack`], so that a search near an edge skips the runs out of reach
    /// ([`Self::polyline_within`]).
    edge_runs: &'a [Vec<Bounds>],
    root: Node,
    pub(super) root_box: Bounds,
    /// A hit this close to a face's boundary is on the boundary. It exceeds the edges' polyline
    /// error, so a hit at a shared edge is never missed by both faces.
    pub(super) edge_tol: f64,
    /// Per part edge, once asked: the furthest it strays from any face's surface it bounds
    /// ([`Self::crack`]).
    cracks: &'a [std::sync::OnceLock<f64>],
    /// The faces rays meet, ascending and without repeats (sized by the solid, not the part).
    member: Vec<usize>,
    /// Whether every face rays meet can be intersected, so that [`Self::hits`] never gives up.
    pub(super) intersectable: bool,
    /// Whole-solid straight edges and box hierarchy for flat range cutting, once asked.
    pub(super) flat: std::sync::OnceLock<Option<Box<super::volume::FlatSolid>>>,
}

impl<'a> RayCaster<'a> {
    /// Rays against the faces of one solid.
    pub fn for_solid(part: &'a Part, solid: usize) -> Self {
        Self::for_faces(part, part.solids[solid].faces.clone())
    }

    pub fn for_faces(part: &'a Part, faces: Vec<usize>) -> Self {
        // Shared boxes only prune candidates; intersections, trim tests and parity still
        // decide crossings. Keep bound construction and polyline sample order unchanged.
        let face_boxes = part.ray_face_boxes.get_or_init(|| {
            (0..part.faces.len())
                .map(|i| match &part.faces[i].surface {
                    // A freeform face's box is its control net's over the knot spans its
                    // parameter domain (padded by 1% each way) reaches, which certainly contains
                    // it. A box of samples, even padded, can miss a feature narrower than their
                    // spacing (#622: a pit 15 mm deep below a box 2.3 mm tall, whose rays then
                    // missed the pit's walls and kept a void crossing it). The whole net is
                    // taken where the domain is unknown.
                    Surface::Freeform { surface, .. } => {
                        // (Kept within the knots where the domain is: a range past them is a
                        // lift round a closed surface, which takes the whole net along it.)
                        let (u0, u1, v0, v1) = surface.domain();
                        let pad = |(a, b): (f64, f64), lo: f64, hi: f64| {
                            let (c, d) = (a - 0.01 * (b - a), b + 0.01 * (b - a));
                            if lo <= a && b <= hi {
                                (c.max(lo), d.min(hi))
                            } else {
                                (c, d)
                            }
                        };
                        let (min, max) = part.classification_domain(i).map_or_else(
                            || surface.control_bounds(),
                            |d| {
                                surface.control_bounds_over(
                                    pad(d.u_range(), u0, u1),
                                    pad(d.v_range(), v0, v1),
                                )
                            },
                        );
                        Bounds { min, max }
                    }
                    Surface::Offset(s) => {
                        let (min, max) = s.chart().control_bounds();
                        Bounds { min, max }
                    }
                    _ => part.face_bounds(i),
                })
                .collect()
        });
        Self::with_geometry(part, faces, FaceBoxes::Part(face_boxes))
    }

    /// Rays against *faces*, each pruned by its box in *face_boxes* (one per entry of *faces*,
    /// in that order), which must certainly contain the face.
    /// Retain these supplied boxes without initializing the default box cache: orientation
    /// proofs rely on that lazy path. Membership, hierarchy and tolerance stay caster-local.
    pub(crate) fn with_face_boxes(
        part: &'a Part,
        faces: Vec<usize>,
        face_boxes: Vec<Bounds>,
    ) -> Self {
        let mut local: Vec<(usize, Bounds)> = faces.iter().copied().zip(face_boxes).collect();
        local.sort_by_key(|&(f, _)| f);
        local.dedup_by_key(|&mut (f, _)| f);
        Self::with_geometry(part, faces, FaceBoxes::Local(local))
    }

    fn with_geometry(part: &'a Part, faces: Vec<usize>, face_boxes: FaceBoxes<'a>) -> Self {
        let edges = part.ray_edges.get_or_init(|| RayEdges {
            boxes: part
                .edges
                .iter()
                .map(|e| {
                    let mut b = Bounds::empty();
                    e.samples.iter().for_each(|p| b.add(*p));
                    b
                })
                .collect(),
            runs: part.edges.iter().map(|e| runs(&e.samples)).collect(),
            walls: std::sync::OnceLock::new(),
            bent: std::sync::OnceLock::new(),
            cracks: (0..part.edges.len())
                .map(|_| std::sync::OnceLock::new())
                .collect(),
        });
        let mut root_box = Bounds::empty();
        for &f in &faces {
            root_box.merge(&face_boxes[f]);
        }
        let edge_tol = (4.0 * CHORD_TOLERANCE).max(root_box.diagonal() * 1e-9);
        let root = build(faces.clone(), &face_boxes);
        let mut member = faces.clone();
        member.sort_unstable();
        member.dedup();
        let intersectable = faces
            .iter()
            .all(|&f| !matches!(part.faces[f].surface, Surface::Other { .. }));
        RayCaster {
            part,
            faces,
            face_boxes,
            edge_boxes: &edges.boxes,
            edge_runs: &edges.runs,
            root,
            root_box,
            edge_tol,
            cracks: &edges.cracks,
            member,
            intersectable,
            flat: std::sync::OnceLock::new(),
        }
    }

    /// The box of the faces rays meet.
    pub fn bounds(&self) -> Bounds {
        self.root_box
    }

    /// Whether any face's box shares volume with *b* (boxes that only touch do not).
    pub fn any_face_box_meets(&self, b: &Bounds) -> bool {
        self.faces.iter().any(|&f| {
            let fb = &self.face_boxes[f];
            (0..3).all(|i| fb.min[i] < b.max[i] && b.min[i] < fb.max[i])
        })
    }

    /// Every hit with `0 < t <= t_max` along the unit direction *dir*, nearest first (equal
    /// distances in face order). `None` when a face the ray reaches has a surface the kernel
    /// cannot intersect.
    pub fn hits(&self, origin: V3, dir: V3, t_max: f64) -> Option<Vec<Hit>> {
        let (crossings, _) = self.crossings(origin, dir, t_max)?;
        Some(crossings.into_iter().map(|c| c.hit).collect())
    }

    /// The hits on *faces* alone, exactly as [`Self::hits`] lists them, where those faces
    /// decide them: `None` when some face rays meet cannot be intersected (`hits` may then give
    /// up) or one of these faces' crossings lies only in an edge's band (it yields to a face
    /// across the edge, which these faces alone cannot say). A ray along a thread's axis
    /// crosses every turn, so asking only about the faces wanted saves the rest.
    pub fn hits_on(&self, faces: &[usize], origin: V3, dir: V3, t_max: f64) -> Option<Vec<Hit>> {
        if !self.intersectable {
            return None;
        }
        let mut out = Vec::new();
        let mut in_surface = false;
        let mut asked: Vec<usize> = faces
            .iter()
            .copied()
            .filter(|f| self.member.binary_search(f).is_ok())
            .collect();
        asked.sort_unstable();
        asked.dedup();
        for i in asked {
            // The hierarchy's boxes hold the face's, so it reaches the face exactly when the
            // ray meets the face's own box.
            if ray_meets_box(origin, dir, t_max, &self.face_boxes[i], self.edge_tol) {
                self.face_crossings(i, (origin, dir, t_max), &mut out, &mut in_surface)?;
            }
        }
        if out.iter().any(|c| matches!(c.contact, Contact::Band(..))) {
            return None;
        }
        out.sort_by(|a, b| crossing_order(&a.hit, &b.hit));
        Some(out.into_iter().map(|c| c.hit).collect())
    }

    /// Whether the ray meets any face beyond `t_min` (and within `t_max`): the question
    /// visibility asks, answered at the first such face. `None` when no face is met but one the
    /// ray reaches has a surface the kernel cannot intersect (as [`Self::hits`]).
    pub fn any_hit(&self, origin: V3, dir: V3, t_min: f64, t_max: f64) -> Option<bool> {
        let mut unanswered = false;
        let met = self.near_first(origin, dir, t_max, |i| {
            let Some((ts, _)) = surface_hits(&self.part.faces[i].surface, origin, dir, t_max)
            else {
                unanswered = true;
                return false;
            };
            ts.iter().filter(|&(t, _)| t > t_min).any(|(t, uv)| {
                self.contact(i, geom::add(origin, geom::scale(dir, t)), uv, false)
                    .is_some()
            })
        });
        if met {
            return Some(true);
        }
        (!unanswered).then_some(false)
    }

    /// Whether [`Self::hits`] lists a hit beyond `after` and up to `until` on a face not among
    /// *skip*, where that is decided without the crossings of *skip* (and of the faces beyond
    /// the first such hit): `None` when some face rays meet cannot be intersected, or the only
    /// crossings found in that stretch lie in an edge's band (they may yield to a face across
    /// the edge). Asked from a face about the others, the face's own crossings, often the
    /// costliest (the ray grazes it at a silhouette), are left out.
    pub fn other_hit(
        &self,
        (origin, dir, t_max): (V3, V3, f64),
        skip: &[usize],
        (after, until): (f64, f64),
    ) -> Option<bool> {
        if !self.intersectable {
            return None;
        }
        let mut banded = false;
        let mut out = Vec::new();
        let met = self.near_first(origin, dir, t_max, |i| {
            if skip.contains(&i) {
                return false;
            }
            out.clear();
            let mut in_surface = false;
            // Every face here can be intersected.
            let _ = self.face_crossings(i, (origin, dir, t_max), &mut out, &mut in_surface);
            out.iter()
                .filter(|c| c.hit.t > after && c.hit.t <= until)
                .any(|c| {
                    let band = matches!(c.contact, Contact::Band(..));
                    banded |= band;
                    !band
                })
        });
        if met {
            Some(true)
        } else {
            (!banded).then_some(false)
        }
    }

    /// Calls *f* with each face whose box the ray meets (within `t_max`), nearer boxes first,
    /// until it answers true; whether it did. Nearer first because any face met answers a
    /// question of whether one is, and along a stack of faces (a thread's turns seen along its
    /// axis) the nearest is the likeliest to.
    fn near_first(
        &self,
        origin: V3,
        dir: V3,
        t_max: f64,
        mut f: impl FnMut(usize) -> bool,
    ) -> bool {
        let entry = |b: &Bounds| ray_box_entry(origin, dir, t_max, b, self.edge_tol);
        let Some(root) = entry(&self.root_box) else {
            return false;
        };
        let mut stack = vec![(root, &self.root)];
        while let Some((_, node)) = stack.pop() {
            match node {
                Node::Split(lb, l, rb, r) => {
                    let mut children = [(entry(lb), &**l), (entry(rb), &**r)];
                    // The farther pushed first, so the nearer is taken next.
                    if children[0].0 < children[1].0 {
                        children.swap(0, 1);
                    }
                    for (at, child) in children {
                        if let Some(at) = at {
                            stack.push((at, child));
                        }
                    }
                }
                Node::Leaf(faces) => {
                    for &i in faces {
                        if ray_meets_box(origin, dir, t_max, &self.face_boxes[i], self.edge_tol)
                            && f(i)
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn wall_checks(&self, i: usize) -> Option<&WallChecks> {
        let edges = self.part.ray_edges.get()?;
        edges
            .walls
            .get_or_init(|| {
                (0..self.part.faces.len())
                    .map(|_| WallChecks::default())
                    .collect()
            })
            .get(i)
    }

    // The run boxes bound the sampled deviations without projecting
    // the rims. Cache the maximum over the wall: only edge_tol and the
    // two root positions vary between casters or lines.
    fn wall_clearance(&self, i: usize, frame: &geom::Frame, radius: f64) -> Option<f64> {
        let [x, y, _] = axes(frame)?;
        let mut clearance = 0_f64;
        let edges = self.part.faces[i].loops.iter().flat_map(|lp| &lp.edges);
        for &(e, _) in edges {
            let b = &self.edge_boxes[e];
            let runs = &self.edge_runs[e];
            if runs.is_empty() {
                return None;
            }
            // Nearest and farthest squared radii of every run. Keep ample
            // slack for projecting to the surface and back, and refuse
            // coordinates large enough to risk overflow in squared distances.
            let mut near = f64::INFINITY;
            let mut far = 0.0_f64;
            for r in runs {
                let range = |k: usize| {
                    let a = r.min[k] - frame.origin[k];
                    let b = frame.origin[k] - r.max[k];
                    (a.max(b).max(0.).powi(2), a.min(b).powi(2))
                };
                let (u, v) = (range(x), range(y));
                near = near.min(u.0 + v.0);
                far = far.max(u.1 + v.1);
            }
            let slack = |p: V3| run_slack(b) + run_slack(&Bounds { min: p, max: p });
            // Include the radius in the rounding allowance even when the
            // samples themselves are much closer to the axis.
            let deviation = (radius - near.sqrt()).max(far.sqrt() - radius)
                + slack(frame.origin)
                + 1e-9 * radius;
            let mut crack = deviation;
            for &f in &self.part.edge_faces()[e] {
                if f == i {
                    continue;
                }
                let Surface::Plane { frame: p } = &self.part.faces[f].surface else {
                    return None;
                };
                let [_, _, k] = axes(p)?;
                let offset = (b.max[k] - p.origin[k]).max(p.origin[k] - b.min[k]);
                crack = crack.max(offset + slack(p.origin));
            }
            let pad = crack.max(OVERSHOOT_BANDS * (COORD_FLOOR + deviation));
            if !(0.0..=1e100).contains(&pad) {
                return None;
            }
            clearance = clearance.max(pad);
        }
        Some(clearance)
    }

    /// The hits that lie on their faces' trimmed regions themselves, not merely within the
    /// tolerance of an edge: the crossings that bound material along a line. A line passing an
    /// edge at a distance sees one face or the other there, never both and never neither. A
    /// line that only touches a face at its boundary (a double root on an edge, as along the
    /// circle where a blend meets a face tangentially) meets it at that one point and does not
    /// pass through it: whatever the line crosses there belongs to the faces across the edge.
    ///
    /// Exactly on an edge, either face, both or neither may report the hit: each reads the point by
    /// its own rounding. [`Self::hits`] is the one to ask there.
    pub fn trimmed_hits(&self, origin: V3, dir: V3, t_max: f64) -> Option<Vec<Hit>> {
        let on_trim = |c: &Crossing| match c.contact {
            Contact::Edge { inside } => {
                let q = geom::add(origin, geom::scale(dir, c.hit.t));
                inside && !(c.tangent && self.touches(c.hit.face, q, c.uv, dir))
            }
            _ => true,
        };
        let clear = |i: usize, qs: [V3; 2], frame: &geom::Frame, radius: f64| {
            let Some(checks) = self.wall_checks(i) else {
                return false;
            };
            let Some(bound) = *checks
                .clearance
                .get_or_init(|| self.wall_clearance(i, frame, radius))
            else {
                return false;
            };
            let pad = bound + self.edge_tol;
            self.part.faces[i]
                .loops
                .iter()
                .flat_map(|lp| &lp.edges)
                .all(|&(e, _)| qs.iter().all(|&q| !self.edge_boxes[e].contains(q, pad)))
        };
        // On a single split the extra traversal costs more than it saves.
        if self.faces.len() > 2 * LEAF && self.intersectable {
            let mut hits = Vec::new();
            let mut ordinary = Vec::new();
            let fallback = self.near_first(origin, dir, t_max, |i| {
                let surface = &self.part.faces[i].surface;
                if let Surface::Cylinder { frame, radius } = surface
                    && self.part.cache[i].edge_deviation.get().is_none()
                    && *radius > 0.
                    && let Some((ts, false)) = surface.ray_hits(origin, dir, t_max)
                    && let [a, b] = ts[..]
                    && let qs = [a, b].map(|t| geom::add(origin, geom::scale(dir, t)))
                    && clear(i, qs, frame, *radius)
                {
                    let domain = self.part.domain(i);
                    for (q, t) in qs.into_iter().zip([a, b]) {
                        if let Some((u, v)) = surface.parameters(q, None)
                            && domain.is_some_and(|d| d.contains(u, v))
                        {
                            hits.push(Hit { t, face: i });
                        }
                    }
                    return false;
                }
                !matches!(surface, Surface::Cylinder { .. } | Surface::Plane { .. })
                    || self
                        .face_crossings(i, (origin, dir, t_max), &mut ordinary, &mut false)
                        .is_none()
            });
            // A band can yield to a crossing on another face. Resolve those
            // together in the original traversal, before filtering edge touches.
            if !fallback
                && !ordinary
                    .iter()
                    .any(|c| matches!(c.contact, Contact::Band(..)))
            {
                hits.extend(ordinary.into_iter().filter(on_trim).map(|c| c.hit));
                hits.sort_unstable_by(crossing_order);
                return Some(hits);
            }
        }
        let (crossings, _) = self.crossings(origin, dir, t_max)?;
        Some(
            crossings
                .into_iter()
                .filter(on_trim)
                .map(|c| c.hit)
                .collect(),
        )
    }

    /// Prepare parallel box probes. Outside the box we need parity, not the
    /// individual endpoints of isolated pairs. Keep all other faces, including
    /// the end walls: their actual crossings give the parity at the box start.
    pub(super) fn ranged_hits(
        &self,
        probe: Bounds,
        dir: V3,
        start: f64,
        reach: f64,
    ) -> Option<impl Fn(V3) -> Option<Vec<Hit>> + '_> {
        let y = geom::dominant_axis(dir.map(f64::abs));
        if !self.intersectable
            || dir.map(f64::abs) != [0, 1, 2].map(|k| if k == y { 1. } else { 0. })
        {
            return None;
        }
        let misses = |b: &Bounds, pad: f64| {
            (0..3)
                .any(|k| k != y && (probe.max[k] < b.min[k] - pad || probe.min[k] > b.max[k] + pad))
        };
        let mut kept = Vec::new();
        let mut pairs = Vec::new();
        let at = |v: f64| v * dir[y] - start;
        let (a, b) = (at(probe.min[y]), at(probe.max[y]));
        let (lo, hi) = (a.min(b), a.max(b));
        for &i in &self.faces {
            if misses(&self.face_boxes[i], self.edge_tol) {
                continue;
            }
            if let Surface::Cylinder { frame, radius: r } = self.part.faces[i].surface {
                let t = at(frame.origin[y]);
                let (l, h) = (t - 1.1 * r, t + 1.1 * r);
                if h < lo || l > hi {
                    // In this scale range, the quadratic has a=1, |b| <=
                    // 2e4 r and discriminant >= .76 r². Even cancellation
                    // costs < 1e-5 r², far from the 1e-12 relative graze
                    // test. Both roots lie strictly inside [l,h].
                    let [x, j, z] = axes(&frame)?;
                    let (bottom, top) = self.part.domain(i)?.v_range();
                    if !(l > 0.
                        && h < reach
                        && reach < 1e4 * r
                        && r > 64. * self.edge_tol
                        && r < 1e50
                        && frame.origin.iter().all(|v| v.abs() < 1e5 * r)
                        && j == y
                        && [probe.min, probe.max].iter().all(|&p| {
                            let v = frame.to_local(p)[2];
                            (p[x] - frame.origin[x]).abs() < 0.9 * r && bottom < v && v < top
                        })
                        && self.part.faces[i]
                            .loops
                            .iter()
                            .flat_map(|lp| &lp.edges)
                            .all(|&(e, _)| misses(&self.edge_boxes[e], r / 16.)))
                    {
                        return None;
                    }
                    if !self
                        .wall_checks(i)?
                        .full
                        .get_or_init(|| self.full_wall(i, [x, y, z]))
                    {
                        return None;
                    }
                    pairs.push((l, h));
                    continue;
                }
            }
            kept.push(i);
        }
        pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        if pairs.is_empty() || pairs.windows(2).any(|w| w[1].0 - w[0].1 <= self.edge_tol) {
            return None;
        }
        // One exclusion range on each side. No per-line walk of the pairs.
        let split = pairs.partition_point(|p| p.1 < lo);
        let omitted = [&pairs[..split], &pairs[split..]].map(|side| {
            Some((
                side.first()?.0 - self.edge_tol,
                side.last()?.1 + self.edge_tol,
            ))
        });
        Some(move |origin: V3| {
            if origin[y] != start * dir[y]
                || !(0..3).all(|k| k == y || (probe.min[k]..=probe.max[k]).contains(&origin[k]))
            {
                return None;
            }
            let p = geom::add(origin, geom::scale(dir, lo));
            // In particular, a flush planar face vetoes every line.
            // Find it before intersecting any of the other kept faces.
            for &i in &kept {
                if self.face_boxes[i].contains(p, self.edge_tol) {
                    let Surface::Cylinder { frame, radius } = self.part.faces[i].surface else {
                        return None;
                    };
                    let q = frame.to_local(p);
                    if (q[0].hypot(q[1]) - radius).abs() <= self.edge_tol
                        || self.part.faces[i]
                            .loops
                            .iter()
                            .flat_map(|lp| &lp.edges)
                            .any(|&(e, _)| self.edge_boxes[e].contains(p, self.edge_tol))
                    {
                        return None;
                    }
                }
            }
            let mut out = Vec::new();
            let mut along = false;
            for &i in &kept {
                if ray_meets_box(origin, dir, reach, &self.face_boxes[i], self.edge_tol) {
                    self.face_crossings(i, (origin, dir, reach), &mut out, &mut along)?;
                }
            }
            // A band might yield to an omitted crossing. A coincidence
            // could turn two crossings into one. Let the full line decide.
            if along
                || !out.len().is_multiple_of(2)
                || out.iter().any(|c| {
                    c.tangent
                        || c.contact != Contact::Interior
                        || (c.hit.t - hi).abs() <= self.edge_tol
                        || omitted
                            .iter()
                            .flatten()
                            .any(|&(a, b)| a <= c.hit.t && c.hit.t <= b)
                })
            {
                return None;
            }
            out.sort_unstable_by(|a, b| crossing_order(&a.hit, &b.hit));
            if out
                .windows(2)
                .any(|w| w[1].hit.t - w[0].hit.t <= self.edge_tol)
            {
                return None;
            }
            Some(out.into_iter().map(|c| c.hit).collect())
        })
    }

    /// Both transverse roots are inside the actual UV trim and clear of
    /// every contact and overshoot band. Check once for the whole bundle.
    fn full_wall(&self, i: usize, [x, y, z]: [usize; 3]) -> bool {
        let Surface::Cylinder { frame, radius: r } = self.part.faces[i].surface else {
            return false;
        };
        let Some([lp]) = self.part.uv_loops(i) else {
            return false;
        };
        let Some(d) = self.part.domain(i) else {
            return false;
        };
        let (bottom, top) = d.v_range();
        // We rely on FaceDomain::contains being constant in the open
        // rim-to-rim rectangle, away from the seam. Its +v ray can only
        // cross the top rim: every segment below is on a rim or the seam.
        // Short steps wrap shared endpoints identically. Both roots are
        // > .4 rad from the seam. Check the centre and just inside both
        // ends of each rim as a guard against changes to containment.
        let seam = |u: f64| u == 0. || u.abs() == std::f64::consts::TAU;
        if lp.points.first() != lp.points.last()
            || !d.contains(std::f64::consts::PI, 0.5 * (top + bottom))
            || ![0.4, std::f64::consts::TAU - 0.4]
                .iter()
                .all(|&u| d.contains(u, bottom.next_up()) && d.contains(u, top.next_down()))
            || !lp.points.windows(2).fold(true, |ok, w| {
                let [(u, v), (a, b)] = [w[0], w[1]];
                ok & (u.abs() <= 7.)
                    & ((u - a).abs() < 1.)
                    & (((v == b) & ((v == bottom) | (v == top))) | ((u == a) & seam(u)))
            })
        {
            return false;
        }
        // Bound the sampled radial error by r/128 and require planar
        // neighbours equally close. r/16 covers both edge_tol + crack
        // and four times (COORD_FLOOR + deviation), including rounding.
        for e in self.part.face_edges(i) {
            let b = &self.edge_boxes[e];
            if b.min[z].abs().max(b.max[z].abs()) > 1e5 * r
                || !self.part.edges[e].samples.iter().fold(true, |ok, p| {
                    let d = (p[x] - frame.origin[x]).powi(2) + (p[y] - frame.origin[y]).powi(2);
                    ok & ((d - r * r).abs() < 0.01 * r * r)
                })
            {
                return false;
            }
            for &f in &self.part.edge_faces()[e] {
                if f == i {
                    continue;
                }
                let Surface::Plane { frame: p } = self.part.faces[f].surface else {
                    return false;
                };
                if axes(&p).is_none_or(|a| a[2] != z)
                    || !p.origin.iter().all(|v| v.abs() < 1e5 * r)
                    || (b.min[z] - p.origin[z])
                        .abs()
                        .max((b.max[z] - p.origin[z]).abs())
                        > r / 128.
                {
                    return false;
                }
            }
        }
        true
    }

    /// Whether a ray along *dir* only touches face *i*'s surface at *q* (at parameters *uv*,
    /// where known): the surface's normal there is square to the ray.
    fn touches(&self, i: usize, q: V3, uv: Option<(f64, f64)>, dir: V3) -> bool {
        let surface = &self.part.faces[i].surface;
        uv.or_else(|| surface.parameters(q, None))
            .and_then(|(u, v)| surface.normal(u, v))
            .is_some_and(|n| geom::dot(n, dir).abs() <= TOUCH_COS)
    }

    /// How many times the ray crosses the faces, for parity; `None` when that cannot be
    /// trusted: the ray runs along a surface, touches one tangentially, passes through an
    /// edge (where its neighbours may both claim, or both miss, the crossing), or crosses two
    /// faces at one point (faces lying on each other, as where two solids touch).
    pub fn crossing_count(&self, origin: V3, dir: V3, t_max: f64) -> Option<usize> {
        self.clean_hits(origin, dir, t_max).map(|hits| hits.len())
    }

    /// The ray's crossings, nearest first, where [`Self::crossing_count`] trusts them; `None`
    /// where it does not.
    pub fn clean_hits(&self, origin: V3, dir: V3, t_max: f64) -> Option<Vec<Hit>> {
        let (crossings, in_surface) = self.crossings(origin, dir, t_max)?;
        let clean = !in_surface
            && crossings
                .iter()
                .all(|c| !c.tangent && !matches!(c.contact, Contact::Edge { .. }))
            && crossings
                .windows(2)
                .all(|w| w[1].hit.t - w[0].hit.t > self.edge_tol);
        clean.then(|| crossings.into_iter().map(|c| c.hit).collect())
    }

    /// The crossings along a ray, nearest first, with whether the ray lies in a surface. A
    /// crossing found only in a crack's band yields to the face across that edge: the ray
    /// crosses the crack once, whichever side of it the surfaces put the crossing.
    fn crossings(&self, origin: V3, dir: V3, t_max: f64) -> Option<(Vec<Crossing>, bool)> {
        let mut out = Vec::new();
        let mut in_surface = false;
        let mut stack = vec![(&self.root_box, &self.root)];
        while let Some((b, node)) = stack.pop() {
            #[cfg(test)]
            RAY_BOX_TESTS.set(RAY_BOX_TESTS.get() + 1);
            if !ray_meets_box(origin, dir, t_max, b, self.edge_tol) {
                continue;
            }
            match node {
                Node::Split(lb, l, rb, r) => {
                    stack.push((lb, l));
                    stack.push((rb, r));
                }
                Node::Leaf(faces) => {
                    for &i in faces {
                        #[cfg(test)]
                        RAY_BOX_TESTS.set(RAY_BOX_TESTS.get() + 1);
                        if !ray_meets_box(origin, dir, t_max, &self.face_boxes[i], self.edge_tol) {
                            continue;
                        }
                        self.face_crossings(i, (origin, dir, t_max), &mut out, &mut in_surface)?;
                    }
                }
            }
        }
        let order = crossing_order;
        out.sort_by(|a, b| order(&a.hit, &b.hit));
        if !out.iter().any(|c| matches!(c.contact, Contact::Band(..))) {
            return Some((out, in_surface));
        }
        let edge_faces = self.part.edge_faces();
        let (mut kept, banded): (Vec<Crossing>, Vec<Crossing>) = out
            .into_iter()
            .partition(|c| !matches!(c.contact, Contact::Band(..)));
        for c in banded {
            let Contact::Band(e, band) = c.contact else {
                continue;
            };
            let partnered = kept.iter().any(|k| {
                k.hit.face != c.hit.face
                    && edge_faces[e].contains(&k.hit.face)
                    && (k.hit.t - c.hit.t).abs() <= 10.0 * band
            });
            if !partnered {
                kept.push(c);
            }
        }
        kept.sort_by(|a, b| order(&a.hit, &b.hit));
        Some((kept, in_surface))
    }

    /// Face *i*'s crossings along the ray, before any yields to a face across an edge
    /// ([`Self::crossings`]), added to *out*; *in_surface* set when the ray lies in its surface.
    /// `None` when its surface cannot be intersected.
    fn face_crossings(
        &self,
        i: usize,
        (origin, dir, t_max): (V3, V3, f64),
        out: &mut Vec<Crossing>,
        in_surface: &mut bool,
    ) -> Option<()> {
        let (ts, tangent) = surface_hits(&self.part.faces[i].surface, origin, dir, t_max)?;
        *in_surface |= tangent && ts.is_empty();
        for (t, uv) in ts.iter() {
            let q = geom::add(origin, geom::scale(dir, t));
            if let Some(contact) = self.contact(i, q, uv, true)
                && !self.overshoots(i, q)
            {
                let hit = Hit { t, face: i };
                out.push(Crossing {
                    hit,
                    contact,
                    tangent,
                    uv,
                });
            }
        }
        Some(())
    }

    /// Whether face *i* holds a point *q* of its surface (by its trim, or an edge's band) only
    /// because an edge that strays from the surface overshoots: *q* lies within a few bands of
    /// the edge and past the surface of the face across it. The file leaves the boundary
    /// uncertain there (a B-spline edge standing for the intersection of two cylinders,
    /// displaced into the opening it bounds), and the two surfaces themselves place the point;
    /// along the surface the uncertainty exceeds the edge's stray, hence the reach. Both faces
    /// must be analytic: a B-spline face may itself approximate its neighbour, and does not
    /// place the point (applied to them, the classifier's rays disagree at four more corpus
    /// points).
    fn overshoots(&self, i: usize, q: V3) -> bool {
        let part = self.part;
        if !exact(&part.faces[i].surface) {
            return false;
        }
        part.edge_deviation(i).iter().any(|&(e, deviation)| {
            let band = COORD_FLOOR + deviation;
            deviation > COORD_FLOOR
                && self.edge_boxes[e].contains(q, OVERSHOOT_BANDS * band)
                && geom::dist(nearest_on_edge(&part.edges[e], q).0, q) <= OVERSHOOT_BANDS * band
                && self.past_neighbour(i, e, band, q)
        })
    }

    /// Whether a point *q* on face *i*'s surface, near its straying edge *e*, lies past the
    /// surface of a face across that edge: on the other side of it from face *i*'s own region
    /// (a point of the face ten bands from the edge, on the side of it the trim holds). The
    /// crossing is then the neighbour's territory, even where the line never crosses the
    /// neighbour (it runs along it). Undecided (false) where either point lies on the
    /// neighbour's surface within the coordinate floor, or the trim holds neither side or both.
    fn past_neighbour(&self, i: usize, e: usize, band: f64, q: V3) -> bool {
        let part = self.part;
        let surface = &part.faces[i].surface;
        // The edge strays from the surface: the way across it is taken from its foot on the
        // surface, so that it runs along the surface.
        let onto = |p: V3| {
            surface
                .parameters(p, None)
                .map(|(u, v)| surface.value(u, v))
        };
        let Some(foot) = onto(nearest_on_edge(&part.edges[e], q).0) else {
            return false;
        };
        let Some(away) = geom::unit(geom::sub(q, foot)) else {
            return false;
        };
        let at = |k: f64| onto(geom::add(foot, geom::scale(away, k * 10.0 * band)));
        let inside: Vec<V3> = [1.0, -1.0]
            .into_iter()
            .filter_map(at)
            .filter(|&p| self.contact(i, p, None, false) == Some(Contact::Interior))
            .collect();
        let [within] = inside[..] else {
            return false;
        };
        let side = |p: V3, s: &Surface| {
            let (u, v) = s.parameters(p, None)?;
            let n = s.normal(u, v)?;
            Some(geom::dot(n, geom::sub(p, s.value(u, v))))
        };
        part.edge_faces()[e].iter().filter(|&&b| b != i).any(|&b| {
            let s = &part.faces[b].surface;
            if !exact(s) {
                return false;
            }
            match (side(q, s), side(within, s)) {
                (Some(x), Some(y)) => {
                    x.abs() > COORD_FLOOR && y.abs() > COORD_FLOOR && (x > 0.0) != (y > 0.0)
                }
                _ => false,
            }
        })
    }

    /// Whether edge *e*'s polyline passes within *reach* of *q*: `polyline_distance(q, samples)
    /// <= reach`, the same distances compared.
    pub(super) fn polyline_within(&self, e: usize, q: V3, reach: f64) -> bool {
        segments_near(&self.part.edges[e].samples, &self.edge_runs[e], q, reach)
            .any(|w| point_segment_distance(q, w[0], w[1]) <= reach)
    }

    /// Whether a point on face *i*'s surface lies on the face: inside its trim, on its boundary
    /// or in the band of an edge that strays from its surface.
    pub(super) fn claims(&self, i: usize, q: V3) -> bool {
        self.contact(i, q, None, false).is_some()
    }

    /// The furthest edge *e* strays from the surface of any face it bounds (sampled): the
    /// widest crack it can leave between them anywhere along it, which bounds the search for
    /// a point in it ([`Self::stray_across`] says how wide it is at the point).
    fn crack(&self, e: usize) -> f64 {
        *self.cracks[e].get_or_init(|| {
            let part = self.part;
            part.edge_faces()[e]
                .iter()
                .flat_map(|&f| part.edge_deviation(f).iter())
                .filter(|&&(edge, _)| edge == e)
                .fold(0.0, |widest, &(_, deviation)| widest.max(deviation))
        })
    }

    /// How far edge *e*'s point *c* lies from the surfaces of the faces across it from face
    /// *i*: the width of the crack the edge leaves there on their side.
    fn stray_across(&self, i: usize, e: usize, c: V3) -> f64 {
        let part = self.part;
        part.edge_faces()[e]
            .iter()
            .filter(|&&b| b != i)
            .filter_map(|&b| {
                let s = &part.faces[b].surface;
                s.parameters(c, None)
                    .map(|(u, v)| geom::dist(s.value(u, v), c))
            })
            .fold(0.0, f64::max)
    }

    /// How a point on face *i*'s surface meets the face, if it does. The band is where the file
    /// itself leaves the boundary uncertain: an edge that strays from this face's surface (a
    /// B-spline face approximating its neighbour) leaves a crack as wide as the stray, which
    /// OpenCascade covers with the edge tolerance it sets on import.
    ///
    /// With *across* (a crossing being counted, where a banded crossing yields to the face
    /// across the edge, [`Self::crossings`]) the band also reaches as far as the edge strays,
    /// at its point nearest *q*, from a face across it: the crack between the two faces is
    /// that wide there whichever face's surface the edge leaves. cgb217's cylinder face 51
    /// meets B-spline face 43 at an edge 2.0 µm off the cylinder and 11.9 µm off face 43
    /// there; a line crossing the cylinder 2.83 µm from it, outside the trim, meets face 43's
    /// surface nowhere near, and OpenCascade (edge tolerance 9.7 µm) counts the crossing on
    /// face 51, as parity requires. The edge's widest stray elsewhere along it is no evidence
    /// at *q* (cgb202's edge between faces 509 and 1863 strays 0.41 mm from face 509 somewhere,
    /// 0.19 µm where a line passes 0.37 mm from it). Without *across* (a hit asked about alone:
    /// visibility, probes) nothing would give the band up to a face across it that the ray
    /// also meets, so it keeps to this face's own stray.
    ///
    /// The trim is tested on polylines, which stray from a curved edge by up to the chord
    /// tolerance, so a point that close to an edge could be put on either side of it. On an
    /// analytic surface the side of each edge near is taken from its curve instead, so the two
    /// faces of an edge decide by the same exact curve and a crossing next to it, or through
    /// it, is claimed by exactly the faces the line crosses. A point nearest an edge's end lies
    /// outside that edge's sliver (chord and arc meet there), and an edge off the surface (a
    /// band) has no side on it to read, so neither changes the answer; nor does anything on a
    /// B-spline face, whose surface cannot be followed past its edges.
    ///
    /// *uv* are the point's parameters where the ray's intersection found them; otherwise they
    /// are found by inverting the surface at *q*.
    fn contact(&self, i: usize, q: V3, uv: Option<(f64, f64)>, across: bool) -> Option<Contact> {
        let part = self.part;
        let surface = &part.faces[i].surface;
        let exact = surface.chart().is_none();
        let domain = part.classification_domain(i);
        let uv = uv.or_else(|| surface.parameters(q, None));
        let mut inside = domain.is_some_and(|d| uv.is_some_and(|(u, v)| d.contains(u, v)));
        let (mut on_edge, mut in_band) = (false, None);
        // Each edge whose curve passes within reach of the point between its ends: the edge,
        // its nearest point and the reach.
        let mut near: Vec<(usize, V3, f64)> = Vec::new();
        for &(e, deviation) in part.edge_deviation(i) {
            let reach = self.edge_tol + deviation;
            // The widest a crack across the edge can be (it holds this face's own stray).
            let crack = if across { self.crack(e) } else { deviation };
            let edge = &part.edges[e];
            // The polyline strays from the curve by less than the edge tolerance.
            let find = self.edge_tol + crack;
            if !self.edge_boxes[e].contains(q, find) || !self.polyline_within(e, q, find) {
                continue;
            }
            // The polyline only finds the edges near; the distance that decides is the curve's,
            // at the tolerance OpenCascade's intersector is loaded with.
            let (c, between_ends, end) = nearest_on_edge(edge, q);
            let d = geom::dist(c, q);
            on_edge |= d <= COORD_FLOOR;
            if in_band.is_none() {
                // Past this face's own stray, only where the edge strays as far from a face
                // across it, there: the crack's widest elsewhere is no evidence at this point.
                let stray = if d <= COORD_FLOOR + deviation {
                    Some(deviation)
                } else if d <= COORD_FLOOR + crack {
                    let wide = self.stray_across(i, e, c).min(crack);
                    (d <= COORD_FLOOR + wide).then_some(wide)
                } else {
                    None
                };
                in_band = stray.map(|s| (e, COORD_FLOOR + s, end));
            }
            // Nearer an end than the point is to the curve, the sliver is too thin to hold it.
            let clear_of_ends = between_ends
                && (edge.is_closed() || geom::dist(c, edge.start).min(geom::dist(c, edge.end)) > d);
            if exact && d <= reach && clear_of_ends && deviation <= COORD_FLOOR {
                near.push((e, c, reach));
            }
        }
        if let Some(uv) = uv {
            for &(e, c, reach) in &near {
                if misplaces(
                    surface,
                    q,
                    uv,
                    &part.edges[e].samples,
                    &self.edge_runs[e],
                    c,
                    reach,
                ) {
                    inside = !inside;
                }
            }
        }
        if on_edge {
            return Some(Contact::Edge { inside });
        }
        if inside {
            return Some(Contact::Interior);
        }
        let (e, band, end) = in_band?;
        // A loose edge's band can cover a crack along it, but cannot continue round
        // its end past a tight trim (FTC-11's arc 4 and generator 93 on cylinder 35).
        // Only for crossings: standalone visibility queries keep their own tolerance.
        if across
            && let Some(vertex) = end
            && part.edge_faces()[e].len() == 2
            && near
                .iter()
                .any(|&(other, c, _)| other != e && self.past_corner(i, q, vertex, other, c))
        {
            return None;
        }
        Some(Contact::Band(e, band))
    }

    /// The band edge's nearest point must be the very corner shared with the
    /// straight boundary. Its foot *c* is already clear of both ends (`near`):
    /// never extend a side through a vertex or across a narrow face.
    fn past_corner(&self, i: usize, q: V3, vertex: usize, other: usize, c: V3) -> bool {
        let part = self.part;
        let edge = &part.edges[other];
        let geom::Curve::Line { dir, .. } = edge.curve else {
            return false;
        };
        if edge.is_closed() || (vertex != edge.vertices.0 && vertex != edge.vertices.1) {
            return false;
        }
        // A folded support need not invert to the right sheet. Check the
        // fit on both analytic surfaces here as well as at the line's ends.
        let owners = &part.edge_faces()[other];
        if owners.len() != 2 {
            return false;
        }
        let mut tolerance = self.crack(other);
        for &f in owners {
            let surface = &part.faces[f].surface;
            if !exact(surface) {
                return false;
            }
            let Some((u, v)) = surface.parameters(c, None) else {
                return false;
            };
            tolerance = tolerance.max(geom::dist(c, surface.value(u, v)));
        }
        // Left of the boundary walk points into the face (as in Part::arc_at).
        // A seam has two walks and no outside.
        let mut uses = part.faces[i]
            .loops
            .iter()
            .flat_map(|lp| &lp.edges)
            .filter(|&&(k, _)| k == other);
        let (Some(&(_, forward)), None) = (uses.next(), uses.next()) else {
            return false;
        };
        let Some(n) = part.normal_at_point(i, c) else {
            return false;
        };
        let Some(left) = geom::unit(geom::cross(n, dir)) else {
            return false;
        };
        let side = geom::dot(geom::sub(q, c), left);
        let outside = if forward == edge.same_sense {
            -side
        } else {
            side
        };
        outside > COORD_FLOOR + tolerance
    }
}

/// Hits nearest first, equal distances in face order.
fn crossing_order(a: &Hit, b: &Hit) -> std::cmp::Ordering {
    a.t.total_cmp(&b.t).then(a.face.cmp(&b.face))
}

/// A ray's hit on a surface: its distance and, where known, its surface parameters.
type SurfaceHit = (f64, Option<(f64, f64)>);

/// [`Surface::ray_hits`] with each hit's surface parameters where the intersection finds them:
/// a B-spline crossing is solved for `(t, u, v)` together, and those parameters are the point's
/// exactly. Inverting the surface at the point again need not find them: from the nearest
/// sample of a folded surface (cgb243's combs, faces 225, 223, 238 and 239) the inversion can
/// settle on a boundary 1.3 to 1.5 mm from the point, and the trim test then misses a crossing
/// well inside the face.
fn surface_hits(surface: &Surface, origin: V3, dir: V3, t_max: f64) -> Option<(SurfaceHits, bool)> {
    if let Some(chart) = surface.chart() {
        let solve = || {
            let (mut hits, grazing) = chart.ray_hits(origin, dir, t_max);
            hits.retain(|&(t, _, _)| t > 1e-12 && t <= t_max);
            (hits, grazing)
        };
        let (hits, grazing) = remembered(surface, (origin, dir, t_max), solve);
        return Some((SurfaceHits::Freeform(hits), grazing));
    }
    let (ts, tangent) = surface.ray_hits(origin, dir, t_max)?;
    Some((SurfaceHits::Analytic(ts), tangent))
}

/// One B-spline surface's hits along one ray, as [`surface_hits`] gives them.
type FreeformHits = (Vec<(f64, f64, f64)>, bool);

/// The rays [`remembering`] keeps the B-spline hits of, at most: one point's visibility asks
/// along its ray to the viewer, and from a point or two beside it, several times.
const REMEMBERED_RAYS: usize = 4;

/// Per ray (origin, direction and reach, as bits), each B-spline surface's hits along it (the
/// surface by address): while [`remembering`], the latest rays asked.
type Remembered = Vec<([u64; 7], Vec<(usize, FreeformHits)>)>;

thread_local! {
    static REMEMBERED: std::cell::RefCell<Option<Remembered>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs *f* with this thread remembering B-spline surfaces' hits along the rays it asks
/// ([`REMEMBERED_RAYS`] at a time), so that asking a ray again (the same surface, origin,
/// direction and reach) reuses the answer rather than solving it again: the answer is the
/// same. Within one question about one part only, as a surface is known by its address.
pub(super) fn remembering<R>(f: impl FnOnce() -> R) -> R {
    struct Forget;
    impl Drop for Forget {
        fn drop(&mut self) {
            REMEMBERED.with(|r| *r.borrow_mut() = None);
        }
    }
    REMEMBERED.with(|r| *r.borrow_mut() = Some(Vec::new()));
    let _forget = Forget;
    f()
}

/// *solve*'s hits of *surface* along *ray*, remembered while [`remembering`].
fn remembered(
    surface: &Surface,
    (origin, dir, t_max): (V3, V3, f64),
    solve: impl FnOnce() -> FreeformHits,
) -> FreeformHits {
    let key = [
        origin[0], origin[1], origin[2], dir[0], dir[1], dir[2], t_max,
    ]
    .map(f64::to_bits);
    let id = surface as *const _ as usize;
    let known = REMEMBERED.with(|r| {
        let r = r.borrow();
        let rays = r.as_ref()?;
        let (_, surfaces) = rays.iter().find(|(k, _)| *k == key)?;
        surfaces
            .iter()
            .find(|(s, _)| *s == id)
            .map(|(_, h)| h.clone())
    });
    if let Some(hits) = known {
        return hits;
    }
    let hits = solve();
    REMEMBERED.with(|r| {
        let mut r = r.borrow_mut();
        let Some(rays) = r.as_mut() else {
            return;
        };
        let at = match rays.iter().position(|(k, _)| *k == key) {
            Some(at) => at,
            None => {
                if rays.len() == REMEMBERED_RAYS {
                    rays.remove(0);
                }
                rays.push((key, Vec::new()));
                rays.len() - 1
            }
        };
        rays[at].1.push((id, hits.clone()));
    });
    hits
}

/// A surface's hits as the intersection returns them, read as [`SurfaceHit`]s without copying
/// them: a ray meets a great many surfaces.
enum SurfaceHits {
    Analytic(Vec<f64>),
    Freeform(Vec<(f64, f64, f64)>),
}

impl SurfaceHits {
    fn is_empty(&self) -> bool {
        match self {
            SurfaceHits::Analytic(ts) => ts.is_empty(),
            SurfaceHits::Freeform(hits) => hits.is_empty(),
        }
    }

    fn iter(&self) -> impl Iterator<Item = SurfaceHit> + '_ {
        let (ts, hits): (&[f64], &[(f64, f64, f64)]) = match self {
            SurfaceHits::Analytic(ts) => (ts, &[]),
            SurfaceHits::Freeform(hits) => (&[], hits),
        };
        ts.iter()
            .map(|&t| (t, None))
            .chain(hits.iter().map(|&(t, u, v)| (t, Some((u, v)))))
    }
}

/// Whether a surface is analytic (exact), not a B-spline that may approximate a neighbour.
fn exact(surface: &Surface) -> bool {
    !matches!(
        surface,
        Surface::Freeform { .. } | Surface::Offset(_) | Surface::Other { .. }
    )
}

/// The point of an edge nearest *q*, and whether it lies between the edge's ends (else it is
/// the nearer end). Also return the vertex at an end, including when inversion
/// clamps to the curve's endpoint, which can differ from the vertex in space.
pub(super) fn nearest_on_edge(edge: &Edge, q: V3) -> (V3, bool, Option<usize>) {
    let t = edge.curve.parameter(q);
    if edge.is_closed() {
        return (edge.curve.value(t), true, None);
    }
    let (a, b) = edge_interval(&edge.curve, edge.start, edge.end, edge.same_sense, false);
    let (lo, hi) = (a.min(b), a.max(b));
    let t = edge
        .curve
        .period()
        .map_or(t, |period| lo + (t - lo).rem_euclid(period));
    if (lo..=hi).contains(&t) {
        let vertex = if t == a {
            Some(edge.vertices.0)
        } else if t == b {
            Some(edge.vertices.1)
        } else {
            None
        };
        (edge.curve.value(t), true, vertex)
    } else if geom::dist(edge.start, q) <= geom::dist(edge.end, q) {
        (edge.start, false, Some(edge.vertices.0))
    } else {
        (edge.end, false, Some(edge.vertices.1))
    }
}

/// Whether an edge's polyline, in *surface*'s parameters as the trim test sees it, puts the
/// point *q* (at parameters *uv*) on the other side of the edge from where its curve does: the
/// way from *q* through *c*, the curve's nearest point, to *beyond* past it crosses the curve
/// once, and must cross the polyline an odd number of times too. Only segments within the
/// length of that way of *q* can cross it.
fn misplaces(
    surface: &Surface,
    q: V3,
    uv: (f64, f64),
    samples: &[V3],
    runs: &[Bounds],
    c: V3,
    beyond: f64,
) -> bool {
    let (pu, pv) = surface.periodic();
    let at = |p: V3| {
        surface.parameters(p, Some(uv)).map(|(u, v)| {
            (
                if pu { geom::nearest_turn(u, uv.0) } else { u },
                if pv { geom::nearest_turn(v, uv.1) } else { v },
            )
        })
    };
    let d = geom::dist(q, c);
    // On the curve to within rounding there is no side to read.
    if d <= 1e-10 {
        return false;
    }
    let end = geom::add(c, geom::scale(geom::sub(c, q), beyond / d));
    let Some(e2) = at(end) else {
        return false;
    };
    let way = (e2.0 - uv.0, e2.1 - uv.1);
    let side = |p: (f64, f64)| way.0 * (p.1 - uv.1) - way.1 * (p.0 - uv.0);
    let along = |p: (f64, f64)| way.0 * (p.0 - uv.0) + way.1 * (p.1 - uv.1);
    let crosses = |a: (f64, f64), b: (f64, f64)| {
        let (sa, sb) = (side(a), side(b));
        if (sa > 0.0) == (sb > 0.0) {
            return false;
        }
        // Where the segment meets the line of the way, as a fraction of it.
        let k = sa / (sa - sb);
        let x = (a.0 + k * (b.0 - a.0), a.1 + k * (b.1 - a.1));
        let s = along(x) / (way.0 * way.0 + way.1 * way.1);
        s > 0.0 && s < 1.0
    };
    let pole = |p: (f64, f64)| surface.singular_v(p.1).is_some();
    let (mut crossings, mut through_pole) = (0usize, false);
    for w in segments_near(samples, runs, q, d + beyond) {
        if point_segment_distance(q, w[0], w[1]) > d + beyond {
            continue;
        }
        let (Some(a), Some(b)) = (at(w[0]), at(w[1])) else {
            continue;
        };
        if pole(a) || pole(b) {
            through_pole = true;
            continue;
        }
        crossings += usize::from(crosses(a, b));
    }
    if through_pole {
        // The trim doesn't follow samples this close to a pole or apex, where the angle swings
        // fast or is any at all: it runs straight in from the sample before them and straight out
        // to the one after (`route_singular_points`).
        let own: Vec<Option<(f64, f64)>> = samples.iter().map(|&p| at(p)).collect();
        for w in own.windows(2) {
            let (Some(a), Some(b)) = (w[0], w[1]) else {
                continue;
            };
            let beside = match (pole(a), pole(b)) {
                (true, false) => b,
                (false, true) => a,
                _ => continue,
            };
            let v = surface.singular_v(if pole(a) { a.1 } else { b.1 });
            crossings += usize::from(v.is_some_and(|v| crosses(beside, (beside.0, v))));
        }
    }
    crossings % 2 == 0
}

/// How many polyline segments a box of [`RayCaster::edge_runs`] holds.
const RUN: usize = 8;

/// The boxes of a polyline's runs of [`RUN`] segments, each padded by [`run_slack`]: a
/// segment's computed distance from a point outside a box so grown by a reach exceeds the
/// reach, whatever the rounding of the nearest point and its distance.
fn runs(samples: &[V3]) -> Vec<Bounds> {
    (0..samples.len().saturating_sub(1).div_ceil(RUN))
        .map(|r| {
            let mut b = Bounds::empty();
            samples[r * RUN..samples.len().min(r * RUN + RUN + 1)]
                .iter()
                .for_each(|p| b.add(*p));
            let slack = run_slack(&b);
            Bounds {
                min: b.min.map(|x| x - slack),
                max: b.max.map(|x| x + slack),
            }
        })
        .collect()
}

/// The padding of a run's box: far beyond the rounding of a nearest point on its segments
/// (a few units in the last place of its coordinates) and of a distance from it.
fn run_slack(b: &Bounds) -> f64 {
    let size = (0..3).fold(0.0f64, |m, k| m.max(b.min[k].abs()).max(b.max[k].abs()));
    1e-9 * (1.0 + size)
}

/// A polyline's segments (as sample pairs, in order) but for the runs whose box (of [`runs`])
/// leaves *q* out by more than *reach*: those segments all lie further than *reach* from it.
fn segments_near<'s>(
    samples: &'s [V3],
    runs: &'s [Bounds],
    q: V3,
    reach: f64,
) -> impl Iterator<Item = &'s [V3]> {
    runs.iter()
        .enumerate()
        .filter(move |(_, b)| b.contains(q, reach))
        .flat_map(move |(r, _)| samples[r * RUN..samples.len().min(r * RUN + RUN + 1)].windows(2))
}

/// The distance from *p* to a polyline.
pub(super) fn polyline_distance(p: V3, samples: &[V3]) -> f64 {
    samples
        .windows(2)
        .map(|w| point_segment_distance(p, w[0], w[1]))
        .fold(f64::INFINITY, f64::min)
}

impl Part {
    /// Each of the face's edges with the furthest its samples lie from the face's surface.
    pub fn edge_deviation(&self, face: usize) -> &[(usize, f64)] {
        self.cache[face].edge_deviation.get_or_init(|| {
            let surface = &self.faces[face].surface;
            self.face_edges(face)
                .into_iter()
                .map(|e| {
                    let mut hint = None;
                    let worst = self.edges[e].samples.iter().fold(0.0f64, |worst, &p| {
                        let Some(uv) = surface.parameters(p, hint) else {
                            return worst;
                        };
                        hint = Some(uv);
                        worst.max(geom::dist(surface.value(uv.0, uv.1), p))
                    });
                    (e, worst)
                })
                .collect()
        })
    }

    /// `Face.position_at(u, v)`: the surface point at fractions (u, v) of the face's
    /// `BRepTools::UVBounds`, with its parameters.
    pub fn position_at(&self, face: usize, u: f64, v: f64) -> Option<(V3, (f64, f64))> {
        let (u0, u1, v0, v1) = self.uv_bounds(face)?;
        let (pu, pv) = (u0 + u * (u1 - u0), v0 + v * (v1 - v0));
        Some((self.faces[face].surface.value(pu, pv), (pu, pv)))
    }

    /// `Face.normal_at(point)`: the face's outward normal at the surface point nearest *p*;
    /// `None` where the surface has no normal (a pole or an apex).
    pub fn normal_at_point(&self, face: usize, p: V3) -> Option<V3> {
        let (u, v) = self.faces[face].surface.parameters(p, None)?;
        self.face_normal(face, u, v)
    }
}

const LEAF: usize = 4;

pub(super) fn build(mut faces: Vec<usize>, boxes: &FaceBoxes) -> Node {
    if faces.len() <= LEAF {
        return Node::Leaf(faces);
    }
    let mid = |f: usize| [0, 1, 2].map(|k| 0.5 * boxes[f].min[k] + 0.5 * boxes[f].max[k]);
    let (mut all, mut sp, mut ok) = (Bounds::empty(), [0.0; 3], true);
    let m0 = mid(faces[faces.len() / 2]);
    for &f in &faces {
        all.merge(&boxes[f]);
        ok &= (boxes[f].min.iter().chain(&boxes[f].max)).all(|x| x.is_finite());
        sp = [0, 1, 2].map(|k| sp[k] + (mid(f)[k] - m0[k]).abs());
    }
    let mut extent = geom::sub(all.max, all.min);
    if ok && sp != [0.0; 3] {
        extent = sp;
    }
    let axis = (0..3)
        .max_by(|&a, &b| extent[a].total_cmp(&extent[b]))
        .unwrap_or(0);
    let centre = |f: usize| boxes[f].min[axis] + boxes[f].max[axis];
    faces.sort_by(|&a, &b| centre(a).total_cmp(&centre(b)).then(a.cmp(&b)));
    let right = faces.split_off(faces.len() / 2);
    let span = |fs: &[usize]| {
        let mut b = Bounds::empty();
        fs.iter().for_each(|&f| b.merge(&boxes[f]));
        b
    };
    let (lb, rb) = (span(&faces), span(&right));
    Node::Split(
        Box::new(lb),
        Box::new(build(faces, boxes)),
        Box::new(rb),
        Box::new(build(right, boxes)),
    )
}

fn point_segment_distance(p: V3, a: V3, b: V3) -> f64 {
    let ab = geom::sub(b, a);
    let len2 = geom::dot(ab, ab);
    let t = if len2 <= 0.0 {
        0.0
    } else {
        (geom::dot(geom::sub(p, a), ab) / len2).clamp(0.0, 1.0)
    };
    geom::dist(p, geom::add(a, geom::scale(ab, t)))
}

pub(super) fn ray_meets_box(p: V3, dir: V3, t_max: f64, b: &Bounds, pad: f64) -> bool {
    ray_box_entry(p, dir, t_max, b, pad).is_some()
}

/// Where the ray enters box *b* (padded by *pad*), as [`ray_meets_box`] decides it meets the
/// box; `None` when it does not.
fn ray_box_entry(p: V3, dir: V3, t_max: f64, b: &Bounds, pad: f64) -> Option<f64> {
    let (mut t0, mut t1) = (0.0f64, t_max + pad);
    for i in 0..3 {
        let (lo, hi) = (b.min[i] - pad, b.max[i] + pad);
        if dir[i].abs() < 1e-300 {
            if p[i] < lo || p[i] > hi {
                return None;
            }
            continue;
        }
        let (mut a, mut c) = ((lo - p[i]) / dir[i], (hi - p[i]) / dir[i]);
        if a > c {
            std::mem::swap(&mut a, &mut c);
        }
        t0 = t0.max(a);
        t1 = t1.min(c);
        if t0 > t1 {
            return None;
        }
    }
    Some(t0)
}

#[cfg(test)]
thread_local! {
    pub(crate) static RAY_BOX_TESTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_geometry_is_shared_but_membership_and_custom_boxes_are_not() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/two_solids.step");
        let loaded = crate::read_step_file(&path).unwrap();
        let part = Part::new(
            loaded.faces.clone(),
            loaded.edges.clone(),
            loaded.solids.clone(),
        );
        let custom_boxes = vec![part.face_bounds(0)];
        let custom = RayCaster::with_face_boxes(&part, vec![0], custom_boxes.clone());
        assert!(part.ray_face_boxes.get().is_none());
        assert_eq!(
            custom.face_boxes,
            FaceBoxes::Local(vec![(0, custom_boxes[0])])
        );
        let first = RayCaster::for_solid(&part, 0);
        let second = RayCaster::for_solid(&part, 1);
        let (FaceBoxes::Part(a), FaceBoxes::Part(b)) = (&first.face_boxes, &second.face_boxes)
        else {
            panic!("solid casters share the part's boxes");
        };
        assert!(std::ptr::eq(a.as_ptr(), b.as_ptr()));
        assert!(std::ptr::eq(
            first.edge_boxes.as_ptr(),
            second.edge_boxes.as_ptr()
        ));
        assert!(std::ptr::eq(
            first.edge_runs.as_ptr(),
            second.edge_runs.as_ptr()
        ));
        assert!(std::ptr::eq(first.cracks.as_ptr(), second.cracks.as_ptr()));
        assert!(std::ptr::eq(
            first.edge_boxes.as_ptr(),
            custom.edge_boxes.as_ptr()
        ));
        assert_ne!(first.faces, second.faces);
        assert_ne!(first.member, second.member);
        assert_ne!(first.root_box, second.root_box);
    }

    /// A caster's membership and supplied boxes are sized by its solid, so building one does
    /// not cost more for the other solids of the file.
    #[test]
    fn caster_storage_is_sized_by_the_solid_not_the_part() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/two_solids.step");
        let loaded = crate::read_step_file(&path).unwrap();
        let part = Part::new(
            loaded.faces.clone(),
            loaded.edges.clone(),
            loaded.solids.clone(),
        );
        for solid in 0..part.solids.len() {
            let faces = part.solids[solid].faces.clone();
            assert!(faces.len() < part.faces.len());
            let boxes: Vec<_> = faces.iter().map(|&f| part.face_bounds(f)).collect();
            let custom = RayCaster::with_face_boxes(&part, faces.clone(), boxes.clone());
            let FaceBoxes::Local(local) = &custom.face_boxes else {
                panic!("supplied boxes are kept locally");
            };
            assert_eq!(local.len(), faces.len());
            assert_eq!(custom.member.len(), faces.len());
            for (&f, b) in faces.iter().zip(&boxes) {
                assert_eq!(&custom.face_boxes[f], b);
            }
            assert_eq!(RayCaster::for_solid(&part, solid).member.len(), faces.len());
        }
    }

    #[test]
    fn shared_ray_queries_keep_hits_and_classification_from_fresh_parts() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        for name in [
            "two_solids.step",
            "rejected_bored_box.step",
            "held_side_knot.step",
        ] {
            let part = crate::read_step_file(&dir.join(name)).unwrap();
            let bounds = part.bounds();
            let span = bounds.diagonal() + 1.0;
            for solid in 0..part.solids.len() {
                let shared = crate::classify::Classifier::for_solid(&part, solid);
                let independent =
                    Part::new(part.faces.clone(), part.edges.clone(), part.solids.clone());
                let fresh = crate::classify::Classifier::for_solid(&independent, solid);
                for point in [bounds.centre(), bounds.min, bounds.max, [0.0; 3]] {
                    assert_eq!(shared.classify(point), fresh.classify(point), "{name}");
                    for direction in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
                        let bits = |hits: Option<Vec<Hit>>| {
                            hits.map(|v| {
                                v.into_iter()
                                    .map(|h| (h.face, h.t.to_bits()))
                                    .collect::<Vec<_>>()
                            })
                        };
                        assert_eq!(
                            bits(shared.rays().hits(point, direction, span)),
                            bits(fresh.rays().hits(point, direction, span)),
                            "{name} solid {solid}"
                        );
                    }
                }
                for edge in part.solids[solid]
                    .faces
                    .iter()
                    .flat_map(|&f| part.face_edges(f))
                {
                    assert_eq!(
                        shared.rays().crack(edge).to_bits(),
                        fresh.rays().crack(edge).to_bits()
                    );
                }
            }
        }
    }

    #[test]
    fn ray_geometry_is_invalidated_by_transform_and_orientation_repair() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/two_solids.step");
        let mut part = crate::read_step_file(&path).unwrap();
        let before = RayCaster::for_solid(&part, 0);
        let moved = part
            .transformed(&[
                [1.0, 0.0, 0.0, 10.0],
                [0.0, 1.0, 0.0, -7.0],
                [0.0, 0.0, 1.0, 4.0],
            ])
            .unwrap();
        assert!(moved.ray_face_boxes.get().is_none());
        assert!(moved.ray_edges.get().is_none());
        let after = RayCaster::for_solid(&moved, 0);
        assert!(!std::ptr::eq(
            before.edge_boxes.as_ptr(),
            after.edge_boxes.as_ptr()
        ));
        assert_ne!(before.root_box, after.root_box);
        drop(before);
        part.record_inverted_shell_repair(0, true);
        assert!(part.ray_face_boxes.get().is_none());
        assert!(part.ray_edges.get().is_none());
        let independent = Part::new(part.faces.clone(), part.edges.clone(), part.solids.clone());
        let repaired = RayCaster::for_solid(&part, 0);
        let fresh = RayCaster::for_solid(&independent, 0);
        assert_eq!(repaired.face_boxes, fresh.face_boxes);
        assert_eq!(repaired.edge_boxes, fresh.edge_boxes);
        assert_eq!(repaired.edge_runs, fresh.edge_runs);
        drop(repaired);
        let flipped = part.solids[0].faces[0];
        part.try_mixed_normal_repair(0, &[flipped], |_| true);
        assert!(part.ray_face_boxes.get().is_none());
        assert!(part.ray_edges.get().is_none());
        let independent = Part::new(part.faces.clone(), part.edges.clone(), part.solids.clone());
        let repaired = RayCaster::for_solid(&part, 0);
        let fresh = RayCaster::for_solid(&independent, 0);
        assert_eq!(repaired.face_boxes, fresh.face_boxes);
        assert_eq!(repaired.edge_boxes, fresh.edge_boxes);
        assert_eq!(repaired.edge_runs, fresh.edge_runs);
    }

    #[test]
    fn any_hit_is_unknown_where_only_an_unintersectable_face_is_reached() {
        // A 30 × 30 × 20 block about the origin, bored through along z.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_bored_box.step");
        let mut part = crate::read_step_file(&path).unwrap();
        let (origin, dir) = ([20.0, 10.0, 0.0], [-1.0, 0.0, 0.0]);
        let all: Vec<usize> = (0..part.faces.len()).collect();
        let side = RayCaster::for_faces(&part, all.clone())
            .hits(origin, dir, 100.0)
            .unwrap()[0];
        assert!((side.t - 5.0).abs() < 1e-9, "the x = 15 side first");
        part.faces[side.face].surface = Surface::Other { kind: "TEST" };
        let rays = RayCaster::for_faces(&part, all);
        // Only the unanswerable side lies within reach; beyond it, the far side is met.
        assert_eq!(rays.any_hit(origin, dir, 0.0, 10.0), None);
        assert_eq!(rays.any_hit(origin, dir, 0.0, 100.0), Some(true));
        assert_eq!(rays.hits(origin, dir, 10.0), None);
        // A ray that reaches no face at all is a clean miss.
        assert_eq!(
            rays.any_hit(origin, [1.0, 0.0, 0.0], 0.0, 100.0),
            Some(false)
        );
    }

    /// The bored box (a 30 × 30 × 20 block about the origin, a radius-5 bore along z) and its
    /// rim at z = 10: the bore's centre there, a unit direction across the bore, and the widest
    /// sliver the rim's polyline leaves (chord to arc), in that direction.
    fn bore_rim() -> (Part, V3, V3, f64) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_bored_box.step");
        let part = crate::read_step_file(&path).unwrap();
        let edge = part
            .edges
            .iter()
            .find(|e| {
                matches!(e.curve, geom::Curve::Circle { .. }) && (e.start[2] - 10.0).abs() < 1e-9
            })
            .unwrap();
        let geom::Curve::Circle { frame, radius } = edge.curve else {
            unreachable!()
        };
        let chord = edge
            .samples
            .windows(2)
            .map(|w| geom::scale(geom::add(w[0], w[1]), 0.5))
            .min_by(|a, b| geom::dist(*a, frame.origin).total_cmp(&geom::dist(*b, frame.origin)))
            .unwrap();
        let across = geom::unit(geom::sub(chord, frame.origin)).unwrap();
        (
            part,
            frame.origin,
            across,
            radius - geom::dist(chord, frame.origin),
        )
    }

    #[test]
    fn a_crossing_beside_a_curved_edge_is_claimed_by_the_face_its_curve_puts_it_on() {
        let (part, centre, across, sliver) = bore_rim();
        assert!(
            sliver > 10.0 * COORD_FLOOR,
            "the polyline leaves a sliver: {sliver}"
        );
        let rays = RayCaster::for_solid(&part, 0);
        let at = |r: f64| geom::add(centre, geom::scale(across, 5.0 + r));
        let through = |q: V3, d: V3| (geom::sub(q, geom::scale(d, 40.0)), d);
        // Down and outwards through the sliver, inside the arc: the ray enters the bore's
        // opening (air) and crosses into the wall, so the top face must not claim it, though
        // its polyline puts the point on it. Then out through the bottom: two crossings.
        let down_out = geom::unit(geom::add(geom::scale(across, 0.3), [0.0, 0.0, -1.0])).unwrap();
        let (o, d) = through(at(-0.5 * sliver), down_out);
        assert_eq!(rays.crossing_count(o, d, 80.0), Some(2));
        let hits = rays.trimmed_hits(o, d, 80.0).unwrap();
        assert_eq!(hits.len(), 2);
        assert!(matches!(
            part.faces[hits[0].face].surface,
            Surface::Cylinder { .. }
        ));
        // Just outside the arc the top face claims it, and the wall takes the ray back into the
        // bore just below: two crossings again.
        let down_in = geom::unit(geom::add(geom::scale(across, -0.02), [0.0, 0.0, -1.0])).unwrap();
        let (o, d) = through(at(0.5 * sliver), down_in);
        assert_eq!(rays.crossing_count(o, d, 80.0), Some(2));
        let first = rays.hits(o, d, 80.0).unwrap()[0].face;
        assert!(matches!(part.faces[first].surface, Surface::Plane { .. }));
        // Through the edge itself (within the coordinate floor): an even count or none, never
        // an odd one, whichever side of the arc the ray passes.
        for r in [0.0, 0.5 * COORD_FLOOR, -0.5 * COORD_FLOOR] {
            for d in [down_out, down_in] {
                let (o, d) = through(at(r), d);
                if let Some(n) = rays.crossing_count(o, d, 80.0) {
                    assert_eq!(n % 2, 0, "{n} crossings through the edge at {r}");
                }
            }
        }
    }

    #[test]
    fn edge_and_tangent_contacts_on_analytic_faces() {
        let (part, centre, across, sliver) = bore_rim();
        let rays = RayCaster::for_solid(&part, 0);
        let at = |r: f64| geom::add(centre, geom::scale(across, 5.0 + r));
        // Up the bore and out through its opening inside the arc, in the sliver: nothing is
        // met, though the top face's polyline takes in the point.
        let up = geom::unit(geom::add(geom::scale(across, 0.01), [0.0, 0.0, 1.0])).unwrap();
        let o = geom::sub(at(-0.5 * sliver), geom::scale(up, 5.0));
        assert_eq!(rays.any_hit(o, up, 0.0, 20.0), Some(false));
        assert!(rays.hits(o, up, 20.0).unwrap().is_empty());
        // Through the rim itself the boundary is met (OpenCascade reports `ON` points), and the
        // count is not trusted.
        let o = geom::sub(at(0.0), geom::scale(up, 5.0));
        assert_eq!(rays.any_hit(o, up, 0.0, 20.0), Some(true));
        assert_eq!(rays.crossing_count(o, up, 20.0), None);
        // Along the bore's wall, touching it at mid-height: met, and not counted.
        let along = geom::cross(across, [0.0, 0.0, 1.0]);
        let touch = geom::sub(at(0.0), [0.0, 0.0, 10.0]);
        let o = geom::sub(touch, geom::scale(along, 3.0));
        assert_eq!(rays.any_hit(o, along, 0.0, 6.0), Some(true));
        assert_eq!(rays.crossing_count(o, along, 6.0), None);
    }

    #[test]
    fn the_runs_skip_only_segments_out_of_reach() {
        // Every edge of the bored box, from points about and on it, at reaches from rounding
        // to the box's size: the runs give the answer the whole polyline does.
        let (part, centre, ..) = bore_rim();
        let rays = RayCaster::for_solid(&part, 0);
        for (e, edge) in part.edges.iter().enumerate() {
            let probes = edge.samples.iter().flat_map(|&p| {
                [0.0, 1e-7, 0.3, 2.0].map(|k| geom::add(p, geom::scale(geom::sub(p, centre), k)))
            });
            for q in probes.chain([centre, [20.0, -3.0, 4.0]]) {
                let d = polyline_distance(q, &edge.samples);
                for reach in [1e-12, 1e-7, 0.01, 0.5, 3.0, 50.0, d, d * (1.0 - 1e-15)] {
                    assert_eq!(
                        rays.polyline_within(e, q, reach),
                        d <= reach,
                        "{e} {q:?} {reach}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_line_touching_a_face_at_its_edge_bounds_no_material_there() {
        // The bored box: a line along y at x = 5 touches the bore (radius 5 about z) at
        // (5, 0, 0), a double root on the bore's seam edge, between the block's sides at
        // y = ±15; it runs in the material all the way.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_bored_box.step");
        let part = crate::read_step_file(&path).unwrap();
        let rays = RayCaster::for_solid(&part, 0);
        let (o, d) = ([5.0, -20.0, 0.0], [0.0, 1.0, 0.0]);
        assert_eq!(rays.hits(o, d, 40.0).unwrap().len(), 3, "the touch is met");
        let ts: Vec<f64> = rays
            .trimmed_hits(o, d, 40.0)
            .unwrap()
            .iter()
            .map(|h| h.t)
            .collect();
        assert_eq!(ts, [5.0, 35.0]);
    }
}
