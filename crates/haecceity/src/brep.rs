//! The boundary-representation model the recognisers read: faces, edges and solids, in the
//! traversal order OpenCascade gives a STEP import, so face indices mean the same thing as in
//! OpenCascade-based tools reading the same file.

use std::f64::consts::TAU;
use std::sync::OnceLock;

use super::geom::{self, Bounds, Curve, Surface, V3};
use super::sampling::{edge_interval, extremes_along, sampled_extremes};
use super::uv::{FaceDomain, UvLoop, touches_singular_point};

const AXES: [V3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Edge {
    pub curve: Curve,
    pub start: V3,
    pub end: V3,
    /// Vertex identities (indices into the part's vertices): an edge is closed when its two
    /// ends are the same vertex, not merely coincident points.
    pub vertices: (usize, usize),
    /// Whether start → end follows the curve's parameter direction (`EDGE_CURVE.same_sense`).
    pub same_sense: bool,
    /// Points along the edge, start → end, dense enough to stand in for the exact curve.
    pub samples: Vec<V3>,
}

impl Edge {
    /// A `Edge` from its required fields; the others start empty.
    #[must_use]
    pub fn new(
        curve: Curve,
        start: V3,
        end: V3,
        vertices: (usize, usize),
        same_sense: bool,
        samples: Vec<V3>,
    ) -> Self {
        Self {
            curve,
            start,
            end,
            vertices,
            same_sense,
            samples,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Loop {
    /// Edge indices with their use direction in this loop (`true` = start → end).
    pub edges: Vec<(usize, bool)>,
    /// A loop made of a single vertex (`VERTEX_LOOP`): the apex of a cone, the pole of a sphere.
    pub vertex: Option<V3>,
}

impl Loop {
    /// A `Loop` from its required fields; the others start empty.
    #[must_use]
    pub fn new(edges: Vec<(usize, bool)>) -> Self {
        Self {
            edges,
            vertex: None,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Face {
    pub surface: Surface,
    /// `TopAbs_REVERSED`: the face's material side is against the surface normal.
    pub reversed: bool,
    pub loops: Vec<Loop>,
    pub solid: Option<usize>,
    /// The file's parameter-space curves (pcurves) for this face's edges, by edge. OpenCascade
    /// sizes a face's parameter range from its pcurves, not from the 3D edges (which may sit
    /// off the surface within tolerance), so [`Part::uv_bounds`] uses them where given.
    pub pcurves: Vec<(usize, Pcurve)>,
}

impl Face {
    /// A `Face` from its required fields; the others start empty.
    #[must_use]
    pub fn new(surface: Surface, loops: Vec<Loop>) -> Self {
        Self {
            surface,
            reversed: false,
            loops,
            solid: None,
            pcurves: Vec::new(),
        }
    }
}

/// How a solid turns where two faces meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Arc {
    /// The material forms a wedge at the edge.
    Convex,
    /// The material wraps round the edge.
    Concave,
    /// The outward normals agree there (a split face, or a tangent blend).
    Smooth,
    Unknown,
}

/// A pcurve, reduced to what sizing a parameter range needs.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Pcurve {
    /// A B-spline spanning exactly its edge: its control polygon (OpenCascade boxes poles).
    Poles(Vec<(f64, f64)>),
    /// A straight line in parameter space: a point on it and its direction.
    Line { point: (f64, f64), dir: (f64, f64) },
}

/// The B-spline form of a pcurve held as [`Pcurve::Poles`] (degree, distinct knots with their
/// multiplicities, and weights when rational), as the file gave it: what writing it back needs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PcurveSpline {
    pub(crate) degree: usize,
    pub(crate) knots: Vec<f64>,
    pub(crate) multiplicities: Vec<usize>,
    pub(crate) weights: Option<Vec<f64>>,
}

/// An `AXIS2_PLACEMENT_3D`'s axis and reference direction ratios as the file gives them,
/// before the reader normalises them (`None` where the file leaves one out).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RawFrame {
    pub(crate) axis: Option<V3>,
    pub(crate) reference: Option<V3>,
}

/// A swept surface as the file states it (file units, before the reader's conversion to
/// NURBS): writing it again in a file of the same length unit converts back to the same
/// NURBS, so the face keeps its kind.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SweptSource {
    Revolution {
        profile: RawProfile,
        location: V3,
        axis: Option<V3>,
        /// The file's length unit in millimetres.
        to_mm: f64,
        /// The file's plane angle unit in radians.
        to_rad: f64,
    },
    Extrusion {
        profile: RawProfile,
        direction: V3,
        magnitude: f64,
        to_mm: f64,
    },
}

impl SweptSource {
    pub(crate) fn to_mm(&self) -> f64 {
        match self {
            SweptSource::Revolution { to_mm, .. } | SweptSource::Extrusion { to_mm, .. } => *to_mm,
        }
    }
}

/// A pcurve's 2D curve as the file states it (parameter values unscaled).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RawCurve2d {
    Line {
        point: [f64; 2],
        direction: [f64; 2],
        magnitude: f64,
    },
    BSpline {
        degree: i64,
        points: Vec<[f64; 2]>,
        multiplicities: Vec<i64>,
        knots: Vec<f64>,
        weights: Option<Vec<f64>>,
    },
    Conic {
        origin: [f64; 2],
        reference: Option<[f64; 2]>,
        major: f64,
        minor: Option<f64>,
    },
}

#[derive(Clone, Debug)]
pub(super) enum TrimCarrier {
    Faces(Vec<usize>),
    Detached(Box<Surface>),
}

impl RawCurve2d {
    /// Change units independently on the two parameter axes. Unequal scaling
    /// of a rotated conic is represented by its exact rational quadrants.
    pub(crate) fn scaled(&self, su: f64, sv: f64) -> Option<RawCurve2d> {
        let scale = |[u, v]: [f64; 2]| [u * su, v * sv];
        if !su.is_finite() || !sv.is_finite() || su <= 0. || sv <= 0. {
            return None;
        }
        Some(match self {
            Self::Line {
                point,
                direction,
                magnitude,
            } => {
                let norm = direction[0].hypot(direction[1]);
                if !norm.is_finite() || norm == 0. || !magnitude.is_finite() || *magnitude <= 0. {
                    return None;
                }
                let d = scale([direction[0] / norm, direction[1] / norm]);
                let factor = d[0].hypot(d[1]);
                RawCurve2d::Line {
                    point: scale(*point),
                    direction: [d[0] / factor, d[1] / factor],
                    magnitude: magnitude * factor,
                }
            }
            Self::BSpline {
                degree,
                points,
                multiplicities,
                knots,
                weights,
            } => RawCurve2d::BSpline {
                degree: *degree,
                points: points.iter().copied().map(scale).collect(),
                multiplicities: multiplicities.clone(),
                knots: knots.clone(),
                weights: weights.clone(),
            },
            Self::Conic {
                origin,
                reference,
                major,
                minor,
            } => {
                let [x, y] = reference.unwrap_or([1., 0.]);
                let n = x.hypot(y);
                let b = minor.unwrap_or(*major);
                if !n.is_finite()
                    || n == 0.
                    || !major.is_finite()
                    || *major <= 0.
                    || !b.is_finite()
                    || b <= 0.
                {
                    return None;
                }
                let controls = [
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
                let points = controls
                    .map(|(a, c)| {
                        scale([
                            origin[0] + (a * *major * x - c * b * y) / n,
                            origin[1] + (a * *major * y + c * b * x) / n,
                        ])
                    })
                    .to_vec();
                let w = std::f64::consts::FRAC_1_SQRT_2;
                RawCurve2d::BSpline {
                    degree: 2,
                    points,
                    multiplicities: vec![3, 2, 2, 2, 3],
                    knots: vec![0., 1., 2., 3., 4.],
                    weights: Some(vec![1., w, 1., w, 1., w, 1., w, 1.]),
                }
            }
        })
    }
}

/// A swept surface's profile curve as the file states it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RawProfile {
    Line {
        point: V3,
        direction: V3,
        magnitude: f64,
    },
    Circle {
        origin: V3,
        frame: RawFrame,
        radius: f64,
    },
    Ellipse {
        origin: V3,
        frame: RawFrame,
        semi_axis_1: f64,
        semi_axis_2: f64,
    },
    BSpline {
        degree: i64,
        points: Vec<V3>,
        multiplicities: Vec<i64>,
        knots: Vec<f64>,
        weights: Option<Vec<f64>>,
    },
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Solid {
    pub faces: Vec<usize>,
}

impl Solid {
    /// A `Solid` from its required fields; the others start empty.
    #[must_use]
    pub fn new(faces: Vec<usize>) -> Self {
        Self { faces }
    }
}

/// One assembly level's placement as the file states it, when its `from` frame is the
/// standard one (origin, z and x axes): the `to` frame's origin (in millimetres) and its axis
/// and reference direction ratios with defaults filled. Writing it again as the placement of a
/// component reproduces the reader's transform bit for bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InstanceTransform {
    pub(crate) origin: V3,
    pub(crate) axis: V3,
    pub(crate) reference: V3,
}

/// A product as the file names it: `PRODUCT.id` and `PRODUCT.name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProductLabel {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// Retained native instance placement, composed in the reader's original order.
#[derive(Clone, Debug)]
pub(super) struct GeometryPlacement {
    outer: super::step::Placement,
    path: std::sync::Arc<[super::step::Placement]>,
    /// Per level of `path`, its placement as the file states it (`None` when not standard).
    raw: std::sync::Arc<[Option<InstanceTransform>]>,
    /// The products from the root definition down to the instance's own (one more than `path`
    /// has levels; empty where the reader placed the shape through no product).
    products: std::sync::Arc<[ProductLabel]>,
}

impl GeometryPlacement {
    pub(super) fn new(
        outer: super::step::Placement,
        path: std::sync::Arc<[super::step::Placement]>,
        raw: std::sync::Arc<[Option<InstanceTransform>]>,
        products: std::sync::Arc<[ProductLabel]>,
    ) -> Self {
        Self {
            outer,
            path,
            raw,
            products,
        }
    }
    fn placement(&self) -> super::step::Placement {
        self.path
            .iter()
            .fold(self.outer, |at, child| super::step::compose(&at, child))
    }
}

// Identity reads already own their native primitives: retain only a shared context until
// the first transform. Each instance has one context, not one matrix per primitive.
type Native<T> = (Option<std::sync::Arc<T>>, std::sync::Arc<GeometryPlacement>);

/// Per-face values derived from the geometry, computed on first use.
#[derive(Debug, Default)]
pub(super) struct FaceCache {
    pub(super) carrier: OnceLock<std::sync::Arc<Surface>>,
    pub(super) closed_spans: OnceLock<(f64, f64)>,
    pub(super) collapsed_sides: OnceLock<(Option<f64>, Option<f64>)>,
    pub(super) declared: OnceLock<Option<Box<crate::mass::DeclaredBoundary>>>,
    pub(super) preferred_paths: OnceLock<Option<Box<crate::mass::PreferredPaths>>>,
    pub(super) mesh_declared: OnceLock<Option<Box<crate::mass::DeclaredBoundary>>>,
    pub(super) mesh_loops: OnceLock<(Vec<usize>, Option<Vec<UvLoop>>)>,
    pub(super) uv_loops: OnceLock<Option<Vec<UvLoop>>>,
    pub(super) domain: OnceLock<Option<FaceDomain>>,
    pub(super) closed_domain: OnceLock<Option<Box<FaceDomain>>>,
    pub(super) bounds: OnceLock<Bounds>,
    pub(super) mass: OnceLock<super::mass::FaceMass>,
    // All potential holes, separately for projected and STEP boundaries.
    pub(super) candidate_overlap: [OnceLock<Option<bool>>; 2],
    pub(super) overlap: OnceLock<bool>,
    pub(super) offset_gap: OnceLock<bool>,
    /// Whether a spline face's normal was seen to reverse (#815).
    pub(super) folded: OnceLock<bool>,
    /// The loop directions the integration publishing `mass` applied (#591).
    pub(super) sides: OnceLock<super::mass::Recorded>,
    /// The side net's verdict on the published mass ([`Part::net_refusal`]).
    pub(super) net: OnceLock<Option<&'static str>>,
    /// Whether the published mass's walk is not believed ([`Part::mass_refused`]).
    pub(super) belied: OnceLock<bool>,
    pub(super) sphere_patch: OnceLock<Option<Box<super::mass::SpherePatch>>>,
    /// The strips closing the face's copies of its edges onto their 3D curves (#670).
    pub(super) strips: OnceLock<Box<super::mass::FaceStrips>>,
    /// The same, summed exactly: only where those do not close a shell.
    pub(super) exact_strips: OnceLock<Box<super::mass::ExactStrips>>,
    pub(super) moments: OnceLock<Option<super::mass::FaceMoments>>,
    pub(super) raw_moments: OnceLock<super::mass::RawMoments>,
    pub(super) file_integrals_carried: OnceLock<()>,
    pub(super) edge_deviation: OnceLock<Vec<(usize, f64)>>,
    pub(super) uv_bounds: OnceLock<Option<(f64, f64, f64, f64)>>,
    pub(super) recovered: OnceLock<Option<Surface>>,
    /// Whether this declared void face has a point outside its solid's outer shell (#609,
    /// `Part::void_misplaced`). Ray parity ignores face senses, so a repair that only reverses
    /// faces leaves it standing.
    pub(super) outside_outer: OnceLock<bool>,
    /// The coordinate round-off of a face whose mass was measured re-centred on one of its
    /// vertices (#616).
    pub(super) recentred: OnceLock<f64>,
    /// (integrand width, whether mass was observed, whether the loops are the file's selected
    /// trim rather than the projected 3D edges) of the integrations whose cheaper along-v
    /// trials were both refused: only integrands the face and the triple identify.
    refused_trials: std::sync::Mutex<Vec<(usize, bool, bool)>>,
}

impl FaceCache {
    pub(super) fn trial_refused(&self, key: (usize, bool, bool)) -> bool {
        self.refused_trials
            .lock()
            .is_ok_and(|refused| refused.contains(&key))
    }

    /// Copy the along-v refusals to the same face of a rigidly moved part.
    pub(super) fn carry_refusals(&self, to: &FaceCache) {
        if let (Ok(from), Ok(mut into)) = (self.refused_trials.lock(), to.refused_trials.lock()) {
            into.clone_from(&from);
        }
    }

    pub(super) fn refuse_trial(&self, key: (usize, bool, bool)) {
        if let Ok(mut refused) = self.refused_trials.lock()
            && !refused.contains(&key)
        {
            refused.push(key);
        }
    }
}

impl Edge {
    /// Whether the edge starts and ends at the same vertex (a full circle, a closed spline).
    pub fn is_closed(&self) -> bool {
        self.vertices.0 == self.vertices.1
    }

    /// The point halfway along the edge by arc length (build123d `Edge.center()`): exact for
    /// lines and circular arcs, measured along the samples otherwise.
    pub fn midpoint(&self) -> V3 {
        match &self.curve {
            Curve::Line { .. } => geom::scale(geom::add(self.start, self.end), 0.5),
            Curve::Circle { .. } => {
                let (a, b) = edge_interval(
                    &self.curve,
                    self.start,
                    self.end,
                    self.same_sense,
                    self.is_closed(),
                );
                self.curve.value(0.5 * (a + b))
            }
            _ => {
                let lengths: Vec<f64> = self
                    .samples
                    .windows(2)
                    .map(|w| geom::dist(w[0], w[1]))
                    .collect();
                let half = 0.5 * lengths.iter().sum::<f64>();
                let mut run = 0.0;
                for (w, len) in self.samples.windows(2).zip(&lengths) {
                    if run + len >= half && *len > 0.0 {
                        let t = (half - run) / len;
                        return geom::add(w[0], geom::scale(geom::sub(w[1], w[0]), t));
                    }
                    run += len;
                }
                self.end
            }
        }
    }

    /// The vertex points (one for a closed edge), as build123d's `edge.vertices()` gives them.
    pub fn vertex_points(&self) -> Vec<V3> {
        if self.is_closed() {
            vec![self.start]
        } else {
            vec![self.start, self.end]
        }
    }
}

/// Whether the face's domain holds a neighbourhood of (u, v): the points a step of *h* away
/// in u and in v, each way, are all inside it (the point itself is never read). A point on the
/// domain's boundary, a seam included, is inside or not by round-off, so the answer there would
/// follow the part's placement; this one is "no" there, and placement-independent elsewhere.
pub(super) fn holds(domain: &FaceDomain, u: f64, v: f64, (hu, hv): (f64, f64)) -> bool {
    [(-hu, 0.0), (hu, 0.0), (0.0, -hv), (0.0, hv)]
        .iter()
        .all(|&(du, dv)| domain.contains(u + du, v + dv))
}

/// The file instance a face or edge of a [`Part`] was read from: the `#N` of its
/// `ADVANCED_FACE` (or `FACE_SURFACE`) or `EDGE_CURVE`, and the placed instance it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Source {
    /// The instance id (`#N`) in the file.
    pub entity: u64,
    /// Which placed instance of a shape the face or edge is part of: the reader's placed solids,
    /// numbered in whole-file reading order, then each placement of a surface model.
    /// A solid's instance number equals its index in the whole-file read's [`Part::solids`].
    /// Reading selected bodies or one part definition keeps that original number, which
    /// need not equal the solid's index in the resulting part.
    pub instance: usize,
}

pub type FaceSource = Source;
pub type EdgeSource = Source;

/// A part's boundary representation: faces, edges and solids in OpenCascade's traversal order.
///
/// Immutable once queried: [`Part::repair_inverted_shells`] (which STEP import applies) is the
/// only change, and it takes the part by value before any query. `faces`, `edges` and `solids`
/// are public for reading only:
/// the per-face caches (parameter-space loops and bounds, boxes, mass, recovered surfaces),
/// the edge-to-face map and the solid validity are computed lazily from them on first use and
/// never recomputed, so a change to the topology after any query leaves those answers stale.
/// Build a new `Part` instead.
#[derive(Debug)]
pub struct Part {
    pub faces: Vec<Face>,
    pub edges: Vec<Edge>,
    pub solids: Vec<Solid>,
    pub(super) cache: Vec<FaceCache>,
    /// Default ray boxes, indexed by face of this immutable part. Transforms start fresh;
    /// orientation repairs clear these and the edge queries with the affected face caches.
    pub(super) ray_face_boxes: OnceLock<Vec<Bounds>>,
    /// Edge boxes, polyline run boxes and lazy cracks, indexed by edge of this part.
    pub(super) ray_edges: OnceLock<super::rays::RayEdges>,
    edge_faces: OnceLock<Vec<Vec<usize>>>,
    edge_intervals: OnceLock<Vec<OnceLock<(f64, f64)>>>,
    pub(super) selected_curves: OnceLock<Vec<OnceLock<super::mass::SelectedCurve>>>,
    pub(super) selected_curve_pool: super::mass::SelectedCurvePool,
    valid_solids: OnceLock<Vec<bool>>,
    bad_faces: OnceLock<Vec<OnceLock<Vec<usize>>>>,
    unresolved_faces: Vec<usize>,
    unresolved_edges: Vec<usize>,
    face_sources: Vec<Source>,
    edge_sources: Vec<Source>,
    input_repairs: Vec<String>,
    // Face counts of the void shells each solid declares in the file (`BREP_WITH_VOIDS`), whose
    // faces end the solid's face list in that order; empty for built parts.
    declared_voids: Vec<Vec<usize>>,
    // Each face's sense as STEP import left it, after its orientation repairs; empty for built
    // parts. A solid whose faces still carry these senses is the file's, as read (#610).
    file_senses: Vec<bool>,
    // STEP LINE direction ratios before normalisation, for reader-equivalent rotations.
    line_directions: std::collections::BTreeMap<usize, V3>,
    conics: std::collections::BTreeMap<usize, geom::Conic>,
    // Per face, per entry of its `pcurves`, the B-spline form of a `Pcurve::Poles`.
    pcurve_splines: Vec<Vec<Option<PcurveSpline>>>,
    // The file's frame ratios of analytic surfaces and of circle, ellipse and conic edges.
    face_frames: std::collections::BTreeMap<usize, RawFrame>,
    edge_frames: std::collections::BTreeMap<usize, RawFrame>,
    swept: std::collections::BTreeMap<usize, SweptSource>,
    // Every face's pcurves as the file states them, by edge (unscaled; the reader holds a
    // reduced form of an analytic face's, and none of a freeform face's).
    file_pcurves: std::collections::BTreeMap<usize, Vec<(usize, RawCurve2d)>>,
    // Slots in file_pcurves explicitly selected as the master representation by STEP.
    primary_pcurves: std::collections::BTreeMap<usize, Vec<usize>>,
    // An entry with no operand records an unreadable S1/S2: the whole face falls back.
    pub(super) measure_trims: std::collections::BTreeMap<usize, Option<(TrimCarrier, RawCurve2d)>>,
    pub(super) measure_uncertainty: std::collections::BTreeMap<usize, f64>,
    pub(super) boundary_policy: super::mass::BoundaryPolicy,
    /// Only a copy to place a frame by ([`Part::for_frame`]): the walk may cross narrow knot spans.
    pub(super) only_for_frame: bool,
    /// Temporary, for 0.7.4 (#858): only recognition's view of a part with a spline face closed
    /// in one parameter. It reads the trims of such faces as 0.7.3 did, so what recognition sees
    /// of them, and refuses, is unchanged. To go once recognition in a part's own frame reads as
    /// much as in the file's axes.
    pub(super) strips_as_before: bool,
    // Sorted public refusals carried into the recognition view.
    pub(super) overlap_refusals: Vec<usize>,
    pub(super) master_deviations: OnceLock<super::mass::EdgeDeviations>,
    recognition_view: OnceLock<std::sync::Arc<Part>>,
    pub(super) outer_bounds: std::collections::BTreeMap<usize, usize>,
    // The file's length and plane angle units in millimetres and radians.
    file_units: Option<(f64, f64)>,
    declared_length_unit: Option<crate::pmi::LengthUnit>,
    // The file's length uncertainty, in millimetres.
    file_uncertainty: Option<f64>,
    angle_uncertainty: Option<f64>,
    native_faces: Vec<Native<Face>>,
    native_edges: Vec<Native<Edge>>,
    // The per-face integration budget this part was measured against; carried by transforms.
    pub(super) integration_budget: Option<std::sync::Arc<super::mass::IntegrationBudget>>,
    // Keep the file-frame inputs so successive rigid motions only round the integrals once.
    pub(super) integral_origin: Option<super::mass::IntegralOrigin>,
    pub(super) integral_reference: OnceLock<Option<(V3, f64)>>,
    pub(super) solid_inertias: super::mass::SolidInertiaCache,
    /// The side net's loop readings and solid polarities.
    pub(super) net: super::mass::NetCache,
}

impl Part {
    /// Resolve the spatial edge's interval once, even when several incident
    /// faces compare it with their selected parameter curves.
    pub(super) fn edge_interval(&self, edge: usize) -> (f64, f64) {
        let intervals = self
            .edge_intervals
            .get_or_init(|| self.edges.iter().map(|_| OnceLock::new()).collect());
        *intervals[edge].get_or_init(|| {
            let edge = &self.edges[edge];
            edge_interval(
                &edge.curve,
                edge.start,
                edge.end,
                edge.same_sense,
                edge.is_closed(),
            )
        })
    }

    /// Build caller-supplied topology with fresh query caches. Each face must have
    /// at least one loop and all indices must refer to members of this part.
    /// STEP import enforces the nonempty-bounds invariant before constructing faces.
    pub fn new(faces: Vec<Face>, edges: Vec<Edge>, solids: Vec<Solid>) -> Self {
        let cache = faces.iter().map(|_| FaceCache::default()).collect();
        Part {
            faces,
            edges,
            solids,
            cache,
            ray_face_boxes: OnceLock::new(),
            ray_edges: OnceLock::new(),
            edge_faces: OnceLock::new(),
            edge_intervals: OnceLock::new(),
            selected_curves: OnceLock::new(),
            selected_curve_pool: Default::default(),
            valid_solids: OnceLock::new(),
            bad_faces: OnceLock::new(),
            unresolved_faces: Vec::new(),
            unresolved_edges: Vec::new(),
            face_sources: Vec::new(),
            edge_sources: Vec::new(),
            input_repairs: Vec::new(),
            declared_voids: Vec::new(),
            file_senses: Vec::new(),
            line_directions: Default::default(),
            conics: Default::default(),
            pcurve_splines: Vec::new(),
            face_frames: Default::default(),
            edge_frames: Default::default(),
            swept: Default::default(),
            file_pcurves: Default::default(),
            primary_pcurves: Default::default(),
            measure_trims: Default::default(),
            measure_uncertainty: Default::default(),
            boundary_policy: Default::default(),
            only_for_frame: false,
            strips_as_before: false,
            overlap_refusals: Vec::new(),
            master_deviations: OnceLock::new(),
            recognition_view: OnceLock::new(),
            outer_bounds: Default::default(),
            file_units: None,
            declared_length_unit: None,
            file_uncertainty: None,
            angle_uncertainty: None,
            native_faces: Vec::new(),
            native_edges: Vec::new(),
            integration_budget: None,
            integral_origin: None,
            integral_reference: OnceLock::new(),
            solid_inertias: OnceLock::new(),
            net: Default::default(),
        }
    }

    /// The same part with fresh measurement caches and any resolved STEP master intervals.
    pub(super) fn fresh_copy(&self) -> Self {
        self.copy_with_boundary(self.boundary_policy)
    }

    fn copy_with_boundary(&self, policy: super::mass::BoundaryPolicy) -> Self {
        let mut part = Self::new(self.faces.clone(), self.edges.clone(), self.solids.clone());
        part.unresolved_faces = self.unresolved_faces.clone();
        part.unresolved_edges = self.unresolved_edges.clone();
        part.face_sources = self.face_sources.clone();
        part.edge_sources = self.edge_sources.clone();
        part.input_repairs = self.input_repairs.clone();
        part.declared_voids = self.declared_voids.clone();
        part.file_senses = self.file_senses.clone();
        part.line_directions = self.line_directions.clone();
        part.conics = self.conics.clone();
        part.pcurve_splines = self.pcurve_splines.clone();
        part.face_frames = self.face_frames.clone();
        part.edge_frames = self.edge_frames.clone();
        part.swept = self.swept.clone();
        part.file_pcurves = self.file_pcurves.clone();
        part.primary_pcurves = self.primary_pcurves.clone();
        part.measure_trims = self.measure_trims.clone();
        part.measure_uncertainty = self.measure_uncertainty.clone();
        part.outer_bounds = self.outer_bounds.clone();
        part.file_units = self.file_units;
        part.declared_length_unit = self.declared_length_unit.clone();
        part.file_uncertainty = self.file_uncertainty;
        part.angle_uncertainty = self.angle_uncertainty;
        part.native_faces = self.native_faces.clone();
        part.native_edges = self.native_edges.clone();
        part.boundary_policy = policy;
        part.only_for_frame = self.only_for_frame;
        part.strips_as_before = self.strips_as_before;
        part.overlap_refusals = if policy == self.boundary_policy {
            self.overlap_refusals.clone()
        } else {
            self.public_overlaps()
        };
        if policy == self.boundary_policy {
            part.integration_budget = self.integration_budget.clone();
            part.integral_origin = self.integral_origin.clone();
            part.master_deviations = self.master_deviations.clone();
            for (face, to) in part.cache.iter().enumerate() {
                self.carry_declared_boundary(face, to, &super::step::IDENTITY);
            }
        } else {
            part.integral_origin = self
                .integral_origin
                .as_ref()
                .map(super::mass::IntegralOrigin::for_recognition);
        }
        part
    }

    fn public_overlaps(&self) -> Vec<usize> {
        (0..self.faces.len())
            .filter(|&i| {
                let face = &self.faces[i];
                matches!(face.surface, Surface::Plane { .. })
                    && face.loops.len() > 1
                    && self.candidate_overlap(i, self.declared_boundary(i)) != Some(false)
            })
            .filter(|&i| self.face_has_hole_overlap(i))
            .collect()
    }

    fn needs_recognition_boundaries(&self) -> bool {
        self.boundary_policy == super::mass::BoundaryPolicy::Master
            && (!self.measure_trims.is_empty()
                || self.faces.iter().enumerate().any(|(i, face)| {
                    matches!(face.surface, Surface::Plane { .. })
                        && face.loops.len() > 1
                        && self.candidate_overlap(i, None) != Some(false)
                }))
    }

    /// Whether recognition still has to be given the old reading of a spline face that closes in
    /// v only, or in one point at a side ([`Part::strips_as_before`]): the faces #858 changes.
    fn needs_strips_as_before(&self) -> bool {
        !self.strips_as_before
            && (0..self.faces.len()).any(|face| {
                self.faces[face].surface.chart().is_some() && {
                    let (u, v) = self.face_closed_spans(face);
                    v.is_finite() && !u.is_finite()
                        || self.face_collapsed_sides(face) != (None, None)
                }
            })
    }

    fn needs_recognition_view(&self) -> bool {
        self.needs_recognition_boundaries() || self.needs_strips_as_before()
    }

    /// Geometry with its own recognition caches, for quiddity's inventory and frame.
    /// Public mass queries on the original part keep their STEP boundary, and read a spline face
    /// closed in one parameter by its trims ([`Part::strips_as_before`]).
    #[doc(hidden)]
    pub fn recognition_part(&self) -> &Self {
        if !self.needs_recognition_view() {
            return self;
        }
        self.recognition_view.get_or_init(|| {
            let mut part = self.copy_with_boundary(self.recognition_policy());
            part.read_strips_as_before(self);
            std::sync::Arc::new(match &self.integration_budget {
                Some(budget) => part.with_integration_budget(budget.limit),
                None => part,
            })
        })
    }

    fn recognition_policy(&self) -> super::mass::BoundaryPolicy {
        if self.needs_recognition_boundaries() {
            super::mass::BoundaryPolicy::Recognition
        } else {
            self.boundary_policy
        }
    }

    /// Takes the old reading where *source* needs it, for its integrals' source too.
    fn read_strips_as_before(&mut self, source: &Self) {
        if source.needs_strips_as_before() {
            self.strips_as_before = true;
            self.integral_origin = source
                .integral_origin
                .as_ref()
                .map(super::mass::IntegralOrigin::for_recognition);
        }
    }

    pub(super) fn recognition_source(&self) -> std::sync::Arc<Self> {
        self.recognition_part();
        self.recognition_view
            .get()
            .cloned()
            .unwrap_or_else(|| std::sync::Arc::new(self.copy_integral_source()))
    }

    /// Use the recognition caches for a newly loaded STEP part without cloning its geometry.
    #[doc(hidden)]
    pub fn into_recognition_part(mut self) -> Self {
        if !self.needs_recognition_view() {
            return self;
        }
        let (policy, before) = (self.recognition_policy(), self.needs_strips_as_before());
        if policy != self.boundary_policy {
            self.overlap_refusals = self.public_overlaps();
        }
        self.cache = self.faces.iter().map(|_| FaceCache::default()).collect();
        self.net = Default::default();
        self.boundary_policy = policy;
        self.strips_as_before |= before;
        self.integral_origin = self
            .integral_origin
            .as_ref()
            .map(super::mass::IntegralOrigin::for_recognition);
        self.recognition_view = OnceLock::new();
        self.solid_inertias = OnceLock::new();
        match self.integration_budget.take() {
            Some(budget) => self.with_integration_budget(budget.limit),
            None => self,
        }
    }

    /// Rebase only the carrier evaluator. Parameter-space trims still refer to the
    /// original face, and native positions keep assembly translations out of the evaluation.
    pub(super) fn local_face_surface(&self, face: usize, origin: V3) -> Surface {
        let (surface, mut placement) = self
            .native_faces
            .get(face)
            .and_then(|(face, at)| Some((&face.as_ref()?.surface, at.placement())))
            .unwrap_or((&self.faces[face].surface, super::step::IDENTITY));
        for (row, shift) in placement.iter_mut().zip(origin) {
            row[3] -= shift;
        }
        surface.placed(&placement)
    }

    /// Reindex this part's faces, carrying their STEP provenance and master boundaries.
    /// `order[new]` is the old face index and must be a permutation of all faces.
    pub fn with_faces_in_order(&self, order: &[usize]) -> Option<Self> {
        if order.len() != self.faces.len() {
            return None;
        }
        let mut index = vec![usize::MAX; order.len()];
        for (new, &old) in order.iter().enumerate() {
            if std::mem::replace(index.get_mut(old)?, new) != usize::MAX {
                return None;
            }
        }
        let mut part = self.fresh_copy();
        let remap = |old: usize| index[old];
        part.faces = reorder(&self.faces, order);
        part.overlap_refusals
            .iter_mut()
            .for_each(|i| *i = remap(*i));
        part.overlap_refusals.sort_unstable();
        part.cache = order.iter().map(|_| FaceCache::default()).collect();
        for (new, &old) in order.iter().enumerate() {
            self.carry_declared_boundary(old, &part.cache[new], &super::step::IDENTITY);
        }
        for solid in &mut part.solids {
            for face in &mut solid.faces {
                *face = remap(*face);
            }
        }
        part.face_sources = reorder(&self.face_sources, order);
        if !self.file_senses.is_empty() {
            part.file_senses = reorder(&self.file_senses, order);
        }
        part.native_faces = reorder(&self.native_faces, order);
        part.pcurve_splines = reorder(&self.pcurve_splines, order);
        if let Some(origin) = &self.integral_origin {
            part.integral_origin = Some(origin.with_faces_in_order(order)?);
        }
        part.face_frames = remap_keys(part.face_frames, &index);
        part.swept = remap_keys(part.swept, &index);
        part.file_pcurves = remap_keys(part.file_pcurves, &index);
        part.primary_pcurves = remap_keys(part.primary_pcurves, &index);
        part.outer_bounds = remap_keys(part.outer_bounds, &index);
        part.measure_uncertainty = remap_keys(part.measure_uncertainty, &index);
        for (carrier, _) in part.measure_trims.values_mut().flatten() {
            if let TrimCarrier::Faces(owners) = carrier {
                for face in owners {
                    *face = remap(*face);
                }
            }
        }
        let remap_sorted = |faces: &mut Vec<usize>| {
            for face in faces.iter_mut() {
                *face = remap(*face);
            }
            faces.sort_unstable();
        };
        remap_sorted(&mut part.unresolved_faces);
        if let Some(budget) = &mut part.integration_budget {
            let budget = std::sync::Arc::make_mut(budget);
            budget.work = reorder(&budget.work, order);
            remap_sorted(&mut budget.refused);
        }
        Some(part)
    }

    pub(super) fn repair_import_orientation(self) -> Self {
        let mut part = self.repair_import_senses();
        part.file_senses = part.faces.iter().map(|f| f.reversed).collect();
        part
    }

    fn repair_import_senses(mut self) -> Self {
        if self.measure_trims.is_empty() {
            return self.repair_inverted_shells();
        }
        self.boundary_policy = super::mass::BoundaryPolicy::Projected;
        let mut part = self.repair_inverted_shells();
        part.boundary_policy = super::mass::BoundaryPolicy::Master;
        for cache in &mut part.cache {
            if cache.mass.get().is_some() || cache.declared.get().is_some() {
                *cache = FaceCache::default();
            }
        }
        part
    }

    /// Copy this loaded part through a finite proper rigid motion, without reading STEP.
    /// Face, edge, solid, vertex and source indices and parameter-space curves are preserved.
    /// Caller-space geometry caches are rebuilt lazily. For parts with STEP master pcurves,
    /// the resolved boundaries and integrals come from the source coordinates on demand.
    /// Successive placements compose before applying the motion to native primitives or
    /// source integrals, avoiding intermediate rounding in both.
    pub fn transformed(
        &self,
        placement: &super::step::Placement,
    ) -> Result<Self, super::step::StepError> {
        let mut part = self.transformed_geometry(placement)?;
        if !self.measure_trims.is_empty() {
            part.integral_origin = Some(self.placed_integral_origin(placement));
        }
        Ok(part)
    }

    pub(super) fn into_file_placement(
        self,
        placement: &super::step::Placement,
    ) -> Result<Self, super::step::StepError> {
        let mut part = self.transformed_geometry(placement)?;
        if !self.measure_trims.is_empty() {
            part.integral_origin = Some(super::mass::IntegralOrigin::new(self, *placement));
        }
        Ok(part)
    }

    pub(crate) fn transformed_geometry(
        &self,
        placement: &super::step::Placement,
    ) -> Result<Self, super::step::StepError> {
        super::step::validate_placement(placement)?;
        let direction = |at: &super::step::Placement, p: V3| {
            at.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2])
        };
        let point = |at: &super::step::Placement, p: V3| {
            let d = direction(at, p);
            [0, 1, 2].map(|i| d[i] + at[i][3])
        };
        let frame = |at: &super::step::Placement, f: &mut geom::Frame| {
            let direct = f.direct();
            f.origin = point(at, f.origin);
            f.x = direction(at, f.x);
            f.z = direction(at, f.z);
            f.y = geom::scale(geom::cross(f.z, f.x), if direct { 1.0 } else { -1.0 });
        };
        let identity = std::sync::Arc::new(GeometryPlacement::new(
            super::step::IDENTITY,
            std::sync::Arc::from([]),
            std::sync::Arc::from([]),
            std::sync::Arc::from([]),
        ));
        // Share both the imported context and its composed replacement across all primitives
        // of an instance. Native geometry is copied only when a part is actually transformed.
        let mut contexts = std::collections::HashMap::new();
        let mut moved_context = |at: &std::sync::Arc<GeometryPlacement>| {
            contexts
                .entry(std::sync::Arc::as_ptr(at) as usize)
                .or_insert_with(|| {
                    let mut moved = (**at).clone();
                    moved.outer = super::step::compose(placement, &moved.outer);
                    std::sync::Arc::new(moved)
                })
                .clone()
        };
        let native_faces: Vec<_> = self
            .faces
            .iter()
            .enumerate()
            .map(|(i, face)| {
                let (native, context) = self
                    .native_faces
                    .get(i)
                    .map_or((None, &identity), |(native, context)| {
                        (native.as_ref(), context)
                    });
                (
                    Some(
                        native
                            .cloned()
                            .unwrap_or_else(|| std::sync::Arc::new(face.clone())),
                    ),
                    moved_context(context),
                )
            })
            .collect();
        let native_edges: Vec<_> = self
            .edges
            .iter()
            .enumerate()
            .map(|(i, edge)| {
                let (native, context) = self
                    .native_edges
                    .get(i)
                    .map_or((None, &identity), |(native, context)| {
                        (native.as_ref(), context)
                    });
                (
                    Some(native.cloned().unwrap_or_else(|| {
                        let mut native = edge.clone();
                        native.samples = Vec::new();
                        std::sync::Arc::new(native)
                    })),
                    moved_context(context),
                )
            })
            .collect();
        let mut faces: Vec<_> = self
            .faces
            .iter()
            .enumerate()
            .map(|(i, face)| {
                let source = self
                    .native_faces
                    .get(i)
                    .and_then(|(native, _)| native.as_deref())
                    .unwrap_or(face);
                Face {
                    surface: source.surface.clone(),
                    reversed: face.reversed,
                    loops: face.loops.clone(),
                    solid: face.solid,
                    pcurves: face.pcurves.clone(),
                }
            })
            .collect();
        for (index, face) in faces.iter_mut().enumerate() {
            let (native, context) = &native_faces[index];
            let at = context.placement();
            // Every face has a native form here (built above).
            if let Some(native) = native {
                for (bound, source) in face.loops.iter_mut().zip(&native.loops) {
                    bound.vertex = source.vertex;
                }
            }
            let point = |p| point(&at, p);
            match &mut face.surface {
                Surface::Plane { frame: f }
                | Surface::Cylinder { frame: f, .. }
                | Surface::Cone { frame: f, .. }
                | Surface::Sphere { frame: f, .. }
                | Surface::Torus { frame: f, .. } => frame(&at, f),
                Surface::Freeform { surface, .. } => surface.transform_points(point),
                Surface::Offset(s) => s.transform_points(point),
                Surface::Other { .. } => {}
            }
            for bound in &mut face.loops {
                bound.vertex = bound.vertex.map(point);
            }
        }
        let mut edges: Vec<_> = self
            .edges
            .iter()
            .enumerate()
            .map(|(i, edge)| {
                let source = self
                    .native_edges
                    .get(i)
                    .and_then(|(native, _)| native.as_deref())
                    .unwrap_or(edge);
                Edge {
                    curve: source.curve.clone(),
                    start: source.start,
                    end: source.end,
                    vertices: edge.vertices,
                    same_sense: edge.same_sense,
                    samples: Vec::new(),
                }
            })
            .collect();
        for (index, edge) in edges.iter_mut().enumerate() {
            let at = native_edges[index].1.placement();
            let point = |p| point(&at, p);
            edge.start = point(edge.start);
            edge.end = point(edge.end);
            match &mut edge.curve {
                Curve::Line { origin, dir } => {
                    *origin = point(*origin);
                    *dir = if let Some(ratios) = self.line_directions.get(&index) {
                        let moved =
                            at.map(|r| r[0] * ratios[0] + r[1] * ratios[1] + r[2] * ratios[2]);
                        geom::unit(moved).unwrap_or(moved)
                    } else {
                        direction(&at, *dir)
                    };
                }
                Curve::Circle { frame: f, .. } | Curve::Ellipse { frame: f, .. } => frame(&at, f),
                Curve::Nurbs(curve) => curve.transform_points(point),
            }
            if let Some(native) = self.conics.get(&index) {
                let mut conic = native.clone();
                frame(&at, conic.frame_mut());
                if let Some(curve) = conic.arc(edge.start, edge.end) {
                    edge.curve = curve;
                }
            }
            edge.samples = super::sampling::sample_edge(
                &edge.curve,
                edge.start,
                edge.end,
                edge.same_sense,
                edge.is_closed(),
            );
        }
        let mut part = Self::new(faces, edges, self.solids.clone());
        part.unresolved_faces = self.unresolved_faces.clone();
        part.unresolved_edges = self.unresolved_edges.clone();
        part.face_sources = self.face_sources.clone();
        part.edge_sources = self.edge_sources.clone();
        part.input_repairs = self.input_repairs.clone();
        part.declared_voids = self.declared_voids.clone();
        part.file_senses = self.file_senses.clone();
        part.line_directions = self.line_directions.clone();
        part.conics = self.conics.clone();
        part.pcurve_splines = self.pcurve_splines.clone();
        part.face_frames = self.face_frames.clone();
        part.edge_frames = self.edge_frames.clone();
        part.swept = self.swept.clone();
        part.file_pcurves = self.file_pcurves.clone();
        part.primary_pcurves = self.primary_pcurves.clone();
        part.measure_trims = self.measure_trims.clone();
        part.measure_uncertainty = self.measure_uncertainty.clone();
        part.outer_bounds = self.outer_bounds.clone();
        part.file_units = self.file_units;
        part.declared_length_unit = self.declared_length_unit.clone();
        part.file_uncertainty = self.file_uncertainty;
        part.angle_uncertainty = self.angle_uncertainty;
        part.native_faces = native_faces;
        part.native_edges = native_edges;
        part.boundary_policy = self.boundary_policy;
        part.strips_as_before = self.strips_as_before;
        part.overlap_refusals = self.overlap_refusals.clone();
        part.master_deviations = self.master_deviations.clone();
        part.integration_budget = self.integration_budget.clone();
        Ok(part)
    }

    /// [`Part::transformed`], keeping this part's face integrals: recognition's move into the
    /// part frame it inferred, whose inference has just integrated the solids' faces here (it is not
    /// for general use: recognition-internal, and it may change without a semver bump. `transformed` serves general use with no history: what a part was asked
    /// before never changes what its copy answers). Each face's shared moment integration
    /// (made now where missing), the mass it selected and its along-v trial refusals are
    /// carried through the motion by `Part::carry_integrals`. They integrate p and sᵤ × sᵥ over
    /// the unchanged parameter domain, and a proper rotation turns both and keeps |sᵤ × sᵥ|, so
    /// each is an exact function of the old integrals, the motion and the two parts' reference
    /// points (the faces' moment frames, the box centres and lengths), to round-off. A whole
    /// sphere's closed forms, refusals, groups whose reference exists in only one part and the
    /// faces the integration budget refused (whose verdict is carried) carry nothing; those
    /// integrate again, or stay refused.
    #[doc(hidden)]
    pub fn transformed_carrying_integrals(
        &self,
        placement: &super::step::Placement,
    ) -> Result<Self, super::step::StepError> {
        let part = self.transformed_geometry(placement)?;
        self.carry_integrals(&part, placement);
        Ok(part)
    }

    /// [`Part::transformed_carrying_integrals`] for a caller that inventories the moved part
    /// through its [`Part::recognition_part`] and reads only some of its own integrals
    /// (recognition-internal; it may change without a semver bump). When this part has STEP
    /// master pcurves, that view is a separate copy which integrates its faces afresh in the new
    /// coordinates whatever is carried, so the moved part's master integrals are not carried
    /// either: each one asked for is integrated in the new coordinates when asked. The
    /// dimensioning planner still asks for every face's mass (`solid_mass`, through its body
    /// keys) and some faces' areas, but not the higher moments, whose carrying was most of the
    /// move's cost on a trimmed part (#553). Otherwise the recognition view is the moved part itself, and the
    /// integrals are carried as `transformed_carrying_integrals` carries them. Either way the moved
    /// part reads spline faces closed in one parameter as recognition does
    /// ([`Part::strips_as_before`]).
    #[doc(hidden)]
    pub fn transformed_for_recognition_view(
        &self,
        placement: &super::step::Placement,
    ) -> Result<Self, super::step::StepError> {
        let view = self.recognition_part();
        if view.boundary_policy == self.boundary_policy {
            return view.transformed_carrying_integrals(placement);
        }
        let mut part = self.transformed_geometry(placement)?;
        part.strips_as_before = view.strips_as_before;
        Ok(part)
    }

    // Keep native geometry for placed instances so later rigid motions compose their
    // placements before touching coordinates, just as STEP import does (one rounding).
    pub(super) fn with_native_geometry(
        mut self,
        faces: Vec<Native<Face>>,
        edges: Vec<Native<Edge>>,
    ) -> Self {
        self.native_faces = faces;
        self.native_edges = edges;
        self
    }

    pub(super) fn with_conics(
        mut self,
        conics: std::collections::BTreeMap<usize, geom::Conic>,
    ) -> Self {
        self.conics = conics;
        self
    }

    pub(super) fn with_pcurve_splines(mut self, splines: Vec<Vec<Option<PcurveSpline>>>) -> Self {
        self.pcurve_splines = splines;
        self
    }

    pub(super) fn with_raw_frames(
        mut self,
        faces: std::collections::BTreeMap<usize, RawFrame>,
        edges: std::collections::BTreeMap<usize, RawFrame>,
    ) -> Self {
        self.face_frames = faces;
        self.edge_frames = edges;
        self
    }

    pub(super) fn with_swept(
        mut self,
        swept: std::collections::BTreeMap<usize, SweptSource>,
    ) -> Self {
        self.swept = swept;
        self
    }

    pub(super) fn with_file_pcurves(
        mut self,
        pcurves: std::collections::BTreeMap<usize, Vec<(usize, RawCurve2d)>>,
        primary: std::collections::BTreeMap<usize, Vec<usize>>,
        units: (f64, f64),
        uncertainty: Option<f64>,
    ) -> Self {
        self.file_pcurves = pcurves;
        self.primary_pcurves = primary;
        self.file_units = Some(units);
        self.file_uncertainty = uncertainty;
        self
    }

    pub(crate) fn with_declared_length_unit(
        mut self,
        unit: Option<crate::pmi::LengthUnit>,
    ) -> Self {
        self.declared_length_unit = unit;
        self
    }

    /// The length unit declared by this part's shape-representation context(s).
    ///
    /// Uses the product definition's shape representations, mapped sources and plain
    /// shape-equivalence links (conservatively followed in both directions). Only
    /// representations whose own items contain faces contribute. Placement relationships,
    /// unrelated PMI contexts and assembly wrappers do not choose the unit. For shapes
    /// without a product definition, uses the representations containing their faces.
    /// Every contributing context must declare a resolvable length unit and all must agree;
    /// otherwise this returns `None`, including absent, invalid or conflicting declarations.
    /// A combined assembly read follows the same rule across its retained parts. Use
    /// [`crate::step::StepFile::part`] for each part's own declaration.
    ///
    /// Metadata is best-effort: a metadata read error returns `None` for every part without
    /// changing geometry import or its errors. Caller-built parts have no declaration.
    /// Rigid transforms preserve it. This is metadata only: geometry and geometry queries
    /// remain in millimetres.
    #[must_use]
    pub fn declared_length_unit(&self) -> Option<crate::pmi::LengthUnit> {
        self.declared_length_unit.clone()
    }

    /// The length uncertainty (modelling precision) of the file the part was read from, in
    /// millimetres.
    pub fn file_uncertainty(&self) -> Option<f64> {
        self.file_uncertainty
    }

    /// The smallest declared STEP plane angle uncertainty, in radians.
    #[must_use]
    pub fn file_angle_uncertainty(&self) -> Option<f64> {
        self.angle_uncertainty
    }

    pub(super) fn with_angle_uncertainty(mut self, uncertainty: Option<f64>) -> Self {
        self.angle_uncertainty = uncertainty;
        self
    }

    /// Preserve the file's explicit authority without asking an integral to choose it.
    /// This is metadata, so writing never depends on a prior mass/moment query.
    pub(crate) fn master_pcurve(&self, face: usize, slot: usize) -> bool {
        self.primary_pcurves
            .get(&face)
            .is_some_and(|slots| slots.contains(&slot))
    }

    pub(crate) fn primary_pcurves(
        &self,
        face: usize,
    ) -> impl Iterator<Item = &(usize, RawCurve2d)> {
        self.primary_pcurves
            .get(&face)
            .into_iter()
            .flatten()
            .filter_map(move |&slot| self.file_pcurves(face).get(slot))
    }

    /// The pcurves the file gives on face *face*'s surface, by edge, as it states them.
    pub(crate) fn file_pcurves(&self, face: usize) -> &[(usize, RawCurve2d)] {
        self.file_pcurves.get(&face).map_or(&[], Vec::as_slice)
    }

    /// The length and plane angle units (millimetres, radians) of the file the part was read
    /// from.
    pub(crate) fn file_units(&self) -> Option<(f64, f64)> {
        self.file_units
    }

    /// Face *face*'s swept surface as the file states it, before [`Self::face_placement`].
    pub(crate) fn face_swept(&self, face: usize) -> Option<&SweptSource> {
        self.swept.get(&face)
    }

    /// The file's frame ratios of face *face*'s analytic surface, before
    /// [`Self::face_placement`].
    pub(crate) fn face_frame(&self, face: usize) -> Option<&RawFrame> {
        self.face_frames.get(&face)
    }

    /// The file's frame ratios of edge *edge*'s circle, ellipse or conic, before
    /// [`Self::edge_placement`].
    pub(crate) fn edge_frame(&self, edge: usize) -> Option<&RawFrame> {
        self.edge_frames.get(&edge)
    }

    /// Face *face*'s native geometry (in the frame of the file definition it was read from)
    /// with that definition's placement levels as the file states them, when the part holds
    /// them all: `None` for a part moved after reading, or placed by a level the file states
    /// another way. An empty list for a face read where it lies.
    pub(crate) fn face_instance(
        &self,
        face: usize,
    ) -> Option<(&Face, &[Option<InstanceTransform>], usize)> {
        let (native, context) = self.native_faces.get(face)?;
        if context.outer != super::step::IDENTITY {
            return None;
        }
        let key = std::sync::Arc::as_ptr(context) as usize;
        Some((
            native.as_deref().unwrap_or(&self.faces[face]),
            &context.raw,
            key,
        ))
    }

    /// The products face *face*'s instance was read through, from the root definition down to
    /// its own; empty when the part holds none.
    pub(crate) fn face_products(&self, face: usize) -> &[ProductLabel] {
        self.native_faces
            .get(face)
            .map_or(&[], |(_, context)| &context.products)
    }

    /// Edge *edge*'s native geometry (see [`Self::face_instance`]).
    pub(crate) fn native_edge(&self, edge: usize) -> &Edge {
        self.native_edges
            .get(edge)
            .and_then(|(native, _)| native.as_deref())
            .unwrap_or(&self.edges[edge])
    }

    /// The placement from the frame face *face* was read in to the part's coordinates.
    pub(crate) fn face_placement(&self, face: usize) -> super::step::Placement {
        self.native_faces
            .get(face)
            .map_or(super::step::IDENTITY, |(_, context)| context.placement())
    }

    /// The B-spline form of entry *slot* of face *face*'s `pcurves`, when the file gave one.
    pub(crate) fn pcurve_spline(&self, face: usize, slot: usize) -> Option<&PcurveSpline> {
        self.pcurve_splines.get(face)?.get(slot)?.as_ref()
    }

    /// Edge *edge*'s exact parabola or hyperbola where it lies on one (its curve is then the
    /// arc in NURBS form), in the frame of the file it was read from, before
    /// [`Self::edge_placement`].
    pub(crate) fn edge_conic(&self, edge: usize) -> Option<&geom::Conic> {
        self.conics.get(&edge)
    }

    /// A straight edge's `LINE` direction ratios as the file gave them, before
    /// [`Self::edge_placement`] and normalisation.
    pub(crate) fn edge_line_ratios(&self, edge: usize) -> Option<V3> {
        self.line_directions.get(&edge).copied()
    }

    /// The placement from the frame edge *edge* was read in to the part's coordinates.
    pub(crate) fn edge_placement(&self, edge: usize) -> super::step::Placement {
        self.native_edges
            .get(edge)
            .map_or(super::step::IDENTITY, |(_, context)| context.placement())
    }

    pub(super) fn with_line_directions(
        mut self,
        directions: std::collections::BTreeMap<usize, V3>,
    ) -> Self {
        self.line_directions = directions;
        self
    }

    /// Records, for every face and every edge in index order, the instance it was read from.
    pub(super) fn with_sources(mut self, faces: Vec<Source>, edges: Vec<Source>) -> Self {
        assert_eq!(faces.len(), self.faces.len());
        assert_eq!(edges.len(), self.edges.len());
        self.face_sources = faces;
        self.edge_sources = edges;
        self
    }

    pub(super) fn with_declared_voids(mut self, voids: Vec<Vec<usize>>) -> Self {
        assert_eq!(voids.len(), self.solids.len());
        self.declared_voids = voids;
        self
    }

    /// Whether solid *solid* is as STEP import left it: read from a file, its faces' senses
    /// unchanged since the import's orientation repairs (#610). False for built parts.
    pub(super) fn solid_as_read(&self, solid: usize) -> bool {
        !self.file_senses.is_empty()
            && self.solids[solid]
                .faces
                .iter()
                .all(|&f| self.file_senses.get(f) == Some(&self.faces[f].reversed))
    }

    /// The void shells solid *solid* declares in the file (`BREP_WITH_VOIDS`); 0 for a solid
    /// of one outer shell and for a part not read from a file. Unlike [`Part::shell_count`] this
    /// is what the file states, not a count of edge-connected face groups.
    pub fn declared_void_shells(&self, solid: usize) -> usize {
        self.declared_voids.get(solid).map_or(0, Vec::len)
    }

    /// The faces of solid *solid* outside its declared void shells: its outer shell.
    pub(super) fn declared_outer_faces(&self, solid: usize) -> &[usize] {
        let faces = &self.solids[solid].faces;
        let voids: usize = self.declared_voids.get(solid).map_or(0, |v| v.iter().sum());
        &faces[..faces.len().saturating_sub(voids)]
    }

    /// The faces of each void shell solid *solid* declares, in file order.
    pub(super) fn declared_void_faces(&self, solid: usize) -> Vec<&[usize]> {
        let Some(counts) = self.declared_voids.get(solid) else {
            return Vec::new();
        };
        let faces = &self.solids[solid].faces;
        let Some(mut at) = faces.len().checked_sub(counts.iter().sum()) else {
            return Vec::new();
        };
        counts
            .iter()
            .map(|&n| {
                at += n;
                &faces[at - n..at]
            })
            .collect()
    }

    /// The file instance face *face* was read from; `None` for a part not read from a file.
    pub fn face_source(&self, face: usize) -> Option<FaceSource> {
        self.face_sources.get(face).copied()
    }

    /// The file instance edge *edge* was read from; `None` for a part not read from a file.
    pub fn edge_source(&self, edge: usize) -> Option<EdgeSource> {
        self.edge_sources.get(edge).copied()
    }

    /// Records the faces whose surface (`Surface::Other`, unevaluable) and the edges whose curve
    /// (its chord stands in) the reader could not resolve.
    pub(super) fn with_unresolved(mut self, mut faces: Vec<usize>, mut edges: Vec<usize>) -> Self {
        // Ascending, so that [`Self::check_solid`] looks each face or edge up by search rather
        // than by scanning every unresolved one in the file.
        faces.sort_unstable();
        faces.dedup();
        edges.sort_unstable();
        edges.dedup();
        self.unresolved_faces = faces;
        self.unresolved_edges = edges;
        self
    }

    /// The faces whose surface did not resolve: they carry `Surface::Other`, which evaluates
    /// to NaN and meets no ray.
    pub fn unresolved_faces(&self) -> &[usize] {
        &self.unresolved_faces
    }

    /// The edges whose curve did not resolve: each carries its chord in its place.
    pub fn unresolved_edges(&self) -> &[usize] {
        &self.unresolved_edges
    }

    /// Whether *other* is exactly this B-rep: the same faces, edges and solids in the same
    /// order, with bit-equal defining geometry (surfaces, curves, vertices, pcurves) and trim
    /// topology. Entity IDs, names and cached samples are not compared. Stricter than geometric
    /// equality, it also covers surfaces whose area the kernel cannot integrate. A part with an
    /// unresolved face or edge, or no faces, is never the same as anything.
    pub fn same_brep(&self, other: &Part) -> bool {
        let (a, b) = (self, other);
        a.faces.len() == b.faces.len()
            && a.edges.len() == b.edges.len()
            && a.solids.len() == b.solids.len()
            && !a.faces.is_empty()
            && a.unresolved_faces.is_empty()
            && b.unresolved_faces.is_empty()
            && a.unresolved_edges.is_empty()
            && b.unresolved_edges.is_empty()
            && a.solids
                .iter()
                .zip(&b.solids)
                .all(|(a, b)| a.faces == b.faces)
            && a.edges.iter().zip(&b.edges).all(|(a, b)| {
                a.curve == b.curve
                    && a.start == b.start
                    && a.end == b.end
                    && a.vertices == b.vertices
                    && a.same_sense == b.same_sense
            })
            && a.faces.iter().zip(&b.faces).all(|(a, b)| {
                a.reversed == b.reversed
                    && a.solid == b.solid
                    && same_surface(&a.surface, &b.surface)
                    && a.loops.len() == b.loops.len()
                    && a.loops
                        .iter()
                        .zip(&b.loops)
                        .all(|(a, b)| a.edges == b.edges && a.vertex == b.vertex)
                    && a.pcurves.len() == b.pcurves.len()
                    && a.pcurves
                        .iter()
                        .zip(&b.pcurves)
                        .all(|((ai, a), (bi, b))| ai == bi && same_pcurve(a, b))
            })
    }

    /// Repairs applied while constructing this part, naming the affected solid (zero-based).
    /// Empty when the input was retained without repair.
    pub fn input_repairs(&self) -> &[String] {
        &self.input_repairs
    }

    pub(super) fn record_inverted_shell_repair(&mut self, solid: usize, reverse_wires: bool) {
        let faces = self.solids[solid].faces.clone();
        self.reverse_faces(&faces, reverse_wires);
        self.record_input_repair(format!("solid {solid}: inverted closed shell repaired"));
    }

    pub(super) fn record_input_repair(&mut self, repair: String) {
        self.input_repairs.push(repair);
    }

    /// Reverse *faces*, and their wires with them if *reverse_wires*.
    pub(super) fn reverse_faces(&mut self, faces: &[usize], reverse_wires: bool) {
        self.integral_origin = None;
        self.solid_inertias = OnceLock::new();
        // Domains can use the face sense to choose a periodic band; no derived answer from
        // the input orientation may survive the repair.
        for &f in faces {
            self.faces[f].reversed = !self.faces[f].reversed;
            if reverse_wires {
                for lp in &mut self.faces[f].loops {
                    lp.edges.reverse();
                    for (_, forward) in &mut lp.edges {
                        *forward = !*forward;
                    }
                }
            }
            self.cache[f] = FaceCache::default();
        }
        self.net = Default::default();
        self.bad_faces = OnceLock::new();
        self.ray_face_boxes = OnceLock::new();
        self.ray_edges = OnceLock::new();
    }

    /// Test the proposed face senses with all STEP boundary declarations in place.
    /// A rejected repair restores the original senses and invalidates its trial queries.
    pub(super) fn try_mixed_normal_repair(
        &mut self,
        solid: usize,
        flips: &[usize],
        proved: impl FnOnce(&Self) -> bool,
    ) {
        let toggle = |part: &mut Self| {
            for &f in flips {
                part.faces[f].reversed = !part.faces[f].reversed;
            }
            for &f in &part.solids[solid].faces {
                part.cache[f] = FaceCache::default();
            }
            part.solid_inertias = OnceLock::new();
            part.net = Default::default();
            part.bad_faces = OnceLock::new();
            part.ray_face_boxes = OnceLock::new();
            part.ray_edges = OnceLock::new();
        };
        let original_origin = self.integral_origin.take();
        toggle(self);
        if proved(self) {
            self.input_repairs.push(format!(
                "solid {solid}: mixed face senses repaired ({} faces)",
                flips.len()
            ));
        } else {
            toggle(self);
            self.integral_origin = original_origin;
        }
    }

    /// The face's axis-aligned box: its boundary plus any interior axis extremes.
    pub fn face_bounds(&self, face: usize) -> Bounds {
        *self.cache[face]
            .bounds
            .get_or_init(|| self.compute_face_bounds(face))
    }

    /// Boundary and surface extrema projected onto a unit direction, without copying
    /// or rotating the part. Uses the same conic/NURBS extrema as `face_bounds`.
    pub fn face_projection_bounds(&self, face: usize, direction: V3) -> Option<(f64, f64)> {
        let direction = geom::unit(direction)?;
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for point in self.face_extreme_points(face, &[direction], self.domain(face)) {
            let t = geom::dot(point, direction);
            if !t.is_finite() {
                return None;
            }
            lo = lo.min(t);
            hi = hi.max(t);
        }
        (lo <= hi).then_some((lo, hi))
    }

    fn compute_face_bounds(&self, face: usize) -> Bounds {
        let mut b = Bounds::empty();
        for p in self.face_extreme_points(face, &AXES, self.domain(face)) {
            b.add(p);
        }
        b
    }

    /// The face's boundary samples plus every point where it may be extreme along one of the
    /// unit directions *dirs* (both senses): circle arcs' exact extremes and the interior
    /// extremes of doubly-curved faces (exact for spheres and tori, sampled for freeform
    /// surfaces) that lie on the face. Their extent along each direction is the face's.
    pub(crate) fn face_extreme_points(
        &self,
        face: usize,
        dirs: &[V3],
        domain: Option<&FaceDomain>,
    ) -> Vec<V3> {
        let f = &self.faces[face];
        let mut out = Vec::new();
        // Where each edge's points start in `out`, to snap them knowing the edge's faces.
        let mut from_edge: Vec<(usize, Option<usize>)> = Vec::new();
        for lp in &f.loops {
            if let Some(p) = lp.vertex {
                from_edge.push((out.len(), None));
                out.push(p);
            }
            for &(e, _) in &lp.edges {
                let edge = &self.edges[e];
                from_edge.push((out.len(), Some(e)));
                out.extend(&edge.samples);
                // Conics' extremes in closed form: their samples are taken in the part's
                // placement, so would put the box's sampling error there too. A B-spline's
                // samples undercut its extremes between them (cgb207 edge 452, 2.7e-4 short).
                if !matches!(edge.curve, Curve::Line { .. }) {
                    let interval = edge_interval(
                        &edge.curve,
                        edge.start,
                        edge.end,
                        edge.same_sense,
                        edge.is_closed(),
                    );
                    out.extend(match edge.curve {
                        Curve::Nurbs(_) => {
                            sampled_extremes(&edge.curve, interval, &edge.samples, dirs)
                        }
                        _ => extremes_along(&edge.curve, interval, dirs),
                    });
                }
            }
        }
        // The face lies on its surface: an edge straying from an analytic surface (within its
        // tolerance) does not carry the box past it (cgb202 torus face 1870: edge 1077 dips
        // 0.0122 below the torus's lowest y). A point within the coordinate floor of the
        // surface is on it, and keeps its exact coordinates.
        // An edge point on a neighbouring plane stays on it: the face ends there, so the snap
        // keeps only its move within that plane (nist_ctc_02 face 210: a tilted bore's top edge
        // 609 lies on the z = 40 plane but 0.033 off the cylinder, and its foot on the
        // cylinder stood 0.0021 mm (2.1 µm) above the plane).
        let edge_faces = self.edge_faces();
        let mut span = from_edge.iter().peekable();
        let mut edge = None;
        for (i, p) in out.iter_mut().enumerate() {
            while let Some(&&(start, e)) = span.peek() {
                if start > i {
                    break;
                }
                edge = e;
                span.next();
            }
            let Some(mut q) = f.surface.foot(*p) else {
                continue;
            };
            if geom::dist(*p, q) <= geom::COORD_FLOOR {
                continue;
            }
            let planes: Vec<&geom::Frame> = edge
                .map_or(&[][..], |e| &edge_faces[e][..])
                .iter()
                .filter(|&&g| g != face)
                .filter_map(|&g| match &self.faces[g].surface {
                    Surface::Plane { frame }
                        if geom::dot(geom::sub(*p, frame.origin), frame.z).abs()
                            <= geom::COORD_FLOOR =>
                    {
                        Some(frame)
                    }
                    _ => None,
                })
                .collect();
            // Alternate projections onto the planes and the surface converge on their
            // intersection (quickly where they cross steeply, as a bore meets its face).
            for _ in 0..if planes.is_empty() { 0 } else { 16 } {
                for frame in &planes {
                    let off = geom::dot(geom::sub(q, frame.origin), frame.z);
                    q = geom::sub(q, geom::scale(frame.z, off));
                }
                let Some(r) = f.surface.foot(q) else { break };
                let step = geom::dist(q, r);
                q = r;
                if step <= 1e-12 {
                    break;
                }
            }
            *p = q;
        }
        // Doubly-curved faces can bulge past their boundary: add their interior extremes that
        // lie on the face.
        let Some(domain) = domain else {
            return out;
        };
        // A candidate counts where the face holds a neighbourhood of it (`holds`): one on the
        // face's boundary adds nothing the edges do not.
        match &f.surface {
            Surface::Sphere { .. } | Surface::Torus { .. } => {
                for (u, v) in f.surface.extreme_parameters_along(dirs) {
                    if holds(domain, u, v, (1e-6 * TAU, 1e-6 * TAU))
                        || touches_singular_point(&f.surface, domain, v)
                    {
                        out.push(f.surface.value(u, v));
                    }
                }
            }
            // A cone face can run to its apex without a vertex there to bound it. The apex is a
            // whole parameter line (u is undefined there), so whether the face reaches it is read
            // round that line, on both sides, between the u steps that a seam at u = 0 would
            // put on the face's boundary.
            Surface::Cone {
                radius, semi_angle, ..
            } => {
                let apex = -radius / semi_angle.sin();
                let reaches = [apex - 1e-4, apex + 1e-4]
                    .into_iter()
                    .any(|v| (0..64).any(|k| domain.contains(TAU * (k as f64 + 0.5) / 64.0, v)));
                if reaches {
                    out.push(f.surface.value(0.0, apex));
                }
            }
            // Sampled: a grid over the surface's parameter domain.
            _ if let Some(surface) = f.surface.chart() => {
                let (u0, u1, v0, v1) = surface.domain();
                let n = 12;
                let h = (1e-6 * (u1 - u0), 1e-6 * (v1 - v0));
                // A side that collapses to a point lies on the domain's boundary, which `holds`
                // leaves to the edges; a cap closed by no edge there reaches it all the same.
                let (ends_u, ends_v) = if self.strips_as_before {
                    Default::default()
                } else {
                    crate::mass::collapsed_ends(&f.surface)
                };
                let reached = |at: &dyn Fn(f64) -> (f64, f64)| {
                    (0..64).any(|k| {
                        let (u, v) = at((k as f64 + 0.5) / 64.0);
                        domain.contains(u, v)
                    })
                };
                let beside = |c: f64, lo: f64, hi: f64| c + 1e-4 * (lo + hi - 2.0 * c);
                for u in ends_u.into_iter().flatten() {
                    if reached(&|t| (beside(u, u0, u1), v0 + (v1 - v0) * t)) {
                        out.push(f.surface.value(u, v0));
                    }
                }
                for v in ends_v.into_iter().flatten() {
                    if reached(&|t| (u0 + (u1 - u0) * t, beside(v, v0, v1))) {
                        out.push(f.surface.value(u0, v));
                    }
                }
                let mut held = Vec::new();
                for i in 0..=n {
                    for j in 0..=n {
                        let u = u0 + (u1 - u0) * i as f64 / n as f64;
                        let v = v0 + (v1 - v0) * j as f64 / n as f64;
                        if holds(domain, u, v, h) {
                            held.push((u, v));
                            out.push(f.surface.value(u, v));
                        }
                    }
                }
                // The grid undercuts an interior bulge (cgb207 face 22, 3.1e-5 short): refine
                // the best grid point along each direction within a grid step.
                let step = ((u1 - u0) / n as f64, (v1 - v0) / n as f64);
                for d in dirs.iter().flat_map(|&d| [d, geom::scale(d, -1.0)]) {
                    let along = |&(u, v): &(f64, f64)| geom::dot(f.surface.value(u, v), d);
                    let Some(best) = held.iter().max_by(|a, b| along(a).total_cmp(&along(b)))
                    else {
                        continue;
                    };
                    let (u, v) = surface.extreme_near(*best, step, d);
                    if holds(domain, u, v, h) {
                        out.push(f.surface.value(u, v));
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// The least and greatest coordinate of *faces* along the unit direction *d*: the extent
    /// along *d* of the box OpenCascade gives the shape turned so that *d* is a coordinate axis.
    pub fn extent_along(&self, faces: &[usize], d: V3) -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &face in faces {
            for p in self.face_extreme_points(face, &[d], self.domain(face)) {
                let s = geom::dot(p, d);
                lo = lo.min(s);
                hi = hi.max(s);
            }
        }
        (lo, hi)
    }

    pub fn bounds(&self) -> Bounds {
        let mut b = Bounds::empty();
        for i in 0..self.faces.len() {
            b.merge(&self.face_bounds(i));
        }
        b
    }

    /// Faces of each edge, in face order (`edge_face_map`). A seam edge lists its face once.
    pub fn edge_faces(&self) -> &[Vec<usize>] {
        self.edge_faces.get_or_init(|| {
            let mut out = vec![Vec::new(); self.edges.len()];
            for face in 0..self.faces.len() {
                for e in self.face_edges(face) {
                    out[e].push(face);
                }
            }
            out
        })
    }

    /// The face's distinct edges in loop order (build123d `face.edges()`): a seam once.
    pub fn face_edges(&self, face: usize) -> Vec<usize> {
        let loops = &self.faces[face].loops;
        let total: usize = loops.iter().map(|lp| lp.edges.len()).sum();
        let mut out = Vec::with_capacity(total);
        if total <= 16 {
            for lp in loops {
                for &(e, _) in &lp.edges {
                    if !out.contains(&e) {
                        out.push(e);
                    }
                }
            }
            return out;
        }
        let (mut min, mut max) = (usize::MAX, 0);
        for lp in loops {
            for &(e, _) in &lp.edges {
                min = min.min(e);
                max = max.max(e);
            }
        }
        if max - min < 4096 {
            let mut bits = [0u64; 64];
            for lp in loops {
                for &(e, _) in &lp.edges {
                    let k = e - min;
                    let mask = 1u64 << (k & 63);
                    let word = &mut bits[k >> 6];
                    if *word & mask == 0 {
                        *word |= mask;
                        out.push(e);
                    }
                }
            }
            return out;
        }
        for lp in loops {
            out.extend(lp.edges.iter().map(|&(e, _)| e));
        }
        let mut sorted = out.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() < out.len() {
            let mut seen = vec![false; sorted.len()];
            out.retain(|e| {
                sorted
                    .binary_search(e)
                    .is_ok_and(|i| !std::mem::replace(&mut seen[i], true))
            });
        }
        out
    }

    /// The edges two faces share, in *a*'s edge order.
    pub fn shared_edges(&self, a: usize, b: usize) -> Vec<usize> {
        let theirs = self.face_edges(b);
        self.face_edges(a)
            .into_iter()
            .filter(|e| theirs.contains(e))
            .collect()
    }

    /// The box of every face of a solid.
    pub fn solid_bounds(&self, solid: usize) -> Bounds {
        let mut b = Bounds::empty();
        for &f in &self.solids[solid].faces {
            b.merge(&self.face_bounds(f));
        }
        b
    }

    /// How the solid turns where two faces meet (`FaceGraph.arc`): `None` when they share no
    /// edge, `Unknown` when their shared edges disagree or a normal cannot be read.
    pub fn arc(&self, a: usize, b: usize) -> Option<Arc> {
        let shared = self.shared_edges(a, b);
        let first = self.arc_at(a, b, *shared.first()?);
        Some(if shared.iter().all(|&e| self.arc_at(a, b, e) == first) {
            first
        } else {
            Arc::Unknown
        })
    }

    /// The turn at one shared edge: walking the edge in *a*'s boundary direction, left (in *a*'s
    /// surface) points into *a*; which side of *b* that is decides convex or concave.
    ///
    /// A face that uses the edge both ways (its own seam) has no one direction there, and which
    /// use stands first is only where its loop starts. The other face's walk decides there, where
    /// [`Self::opposite_use_is_beside`] it.
    fn arc_at(&self, a: usize, b: usize, edge: usize) -> Arc {
        // Which way a face walks the edge; `None` for its own seam.
        let walks = |face: usize| {
            let uses = |way| {
                let mut edges = self.faces[face].loops.iter().flat_map(|l| &l.edges);
                edges.any(|&e| e == (edge, way))
            };
            match (uses(true), uses(false)) {
                (true, true) => None,
                (forward, _) => Some(forward),
            }
        };
        let (a, b, forward) = match (walks(a), walks(b)) {
            (Some(forward), Some(_)) => (a, b, forward),
            (Some(forward), None) if self.opposite_use_is_beside(b, a, edge) => (a, b, forward),
            (None, Some(forward)) if self.opposite_use_is_beside(a, b, edge) => (b, a, forward),
            _ => return Arc::Unknown,
        };
        let ed = &self.edges[edge];
        let (t0, t1) = edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
        let middle = 0.5 * (t0 + t1);
        let h = 1e-6 * (t1 - t0).abs().max(1e-12);
        let tangent = geom::sub(ed.curve.value(middle + h), ed.curve.value(middle - h));
        // The interval already runs start → end; the loop may use the edge the other way.
        let walk = if (t1 >= t0) == forward {
            tangent
        } else {
            geom::scale(tangent, -1.0)
        };
        let (Some(direction), point) = (geom::unit(walk), ed.curve.value(middle)) else {
            return Arc::Unknown;
        };
        let normal = |face: usize| {
            let (u, v) = self.faces[face].surface.parameters(point, None)?;
            self.face_normal(face, u, v)
        };
        let (Some(na), Some(nb)) = (normal(a), normal(b)) else {
            return Arc::Unknown;
        };
        if 1.0 - geom::dot(na, nb) <= geom::SMOOTH_ARC_GAP {
            return Arc::Smooth;
        }
        // A closed edge's recorded direction is not evidence (see `solid_is_valid`): step to
        // its left in *a* and walk the other way if that leaves the face.
        let mut direction = direction;
        if ed.is_closed() {
            let step = 1e-4 * self.face_bounds(a).diagonal().max(1e-9);
            let surface = &self.faces[a].surface;
            let hint = surface.parameters(point, None);
            let on_face = |side: f64| {
                let left = geom::scale(geom::cross(na, direction), side * step);
                let (u, v) = surface.parameters(geom::add(point, left), hint)?;
                Some(self.domain(a)?.contains(u, v))
            };
            // Only clear evidence (the face on the right, not the left) overrides the record.
            if on_face(1.0) == Some(false) && on_face(-1.0) == Some(true) {
                direction = geom::scale(direction, -1.0);
            }
        }
        let into_a = geom::cross(na, direction);
        let first = geom::dot(into_a, nb);
        // (Faces tangent but for a tilt along the edge, normals nearly equal, also leave the
        // first order at round-off; they keep its sign, as OpenCascade's reading does.)
        if first.abs() > geom::SMOOTH_ARC_GAP || geom::dot(na, nb) > 0.0 {
            return if first < 0.0 {
                Arc::Convex
            } else {
                Arc::Concave
            };
        }
        // Outward normals opposite (two surfaces kissing): the first order is round-off, so
        // read the second. Both faces leave the edge along `into_a`; step h along each, place
        // the point on its surface, and measure how far it has moved along the other face's
        // normal from the edge point's own foot (an edge may lie off its surfaces within
        // tolerance). A positive sum puts *a* on the outside of *b*: the material fills all
        // round the edge but a zero-angle notch (concave); a negative one leaves it a
        // zero-angle knife (convex).
        let step = 1e-4 * self.face_bounds(a).diagonal().max(1e-9);
        let lift = |face: usize, other: V3| {
            let surface = &self.faces[face].surface;
            let (u0, v0) = surface.parameters(point, None)?;
            let off = geom::add(point, geom::scale(into_a, step));
            let (u, v) = surface.parameters(off, Some((u0, v0)))?;
            let moved = geom::sub(surface.value(u, v), surface.value(u0, v0));
            self.domain(face)?
                .contains(u, v)
                .then(|| geom::dot(moved, other))
        };
        let (Some(la), Some(lb)) = (lift(a, nb), lift(b, na)) else {
            return Arc::Unknown;
        };
        // Below this the lifts are round-off in the placed points (coplanar faces back to back).
        let floor = 1e-12 * point.iter().fold(1.0f64, |m, c| m.max(c.abs()));
        let sum = la + lb;
        if sum.abs() <= floor {
            Arc::Unknown
        } else if sum < 0.0 {
            Arc::Convex
        } else {
            Arc::Concave
        }
    }

    /// Whether the use of *seam*'s own seam *edge* that runs opposite to *other*'s is surely the
    /// one beside it. Round an edge of a consistent solid or shell the uses alternate, so with up
    /// to four of them opposite ones are neighbours. Not so where either face runs an edge the
    /// same way as its neighbour, or contradicts itself: a loop wound against its own normal. That
    /// is read a step of 1e-4 of the face's size to each side of its edges, so a narrower face is
    /// refused too. So is a B-spline or offset surface on either side (swept ones are held as
    /// B-splines): one seam point may lie at both its ends, where the normals can differ.
    /// Not seen: a whole consistent piece of the solid, joined to the rest along this edge only,
    /// that is inside out; its turn is read from the senses as written, as at any other edge.
    fn opposite_use_is_beside(&self, seam: usize, other: usize, edge: usize) -> bool {
        let solid = self.faces[other].solid;
        let ways = |face: usize, e: usize| {
            let uses = self.faces[face].loops.iter().flat_map(|l| &l.edges);
            uses.filter(move |u| u.0 == e).map(|u| u.1)
        };
        let consistent = |face: usize| {
            self.face_edges(face).into_iter().all(|e| {
                let faces = self.edge_faces()[e].iter();
                let mine = faces.filter(|&&f| self.faces[f].solid == solid);
                let all: Vec<bool> = mine.flat_map(|&f| ways(f, e)).collect();
                let forward = all.iter().filter(|&&w| w).count();
                forward.abs_diff(all.len() - forward) <= 1 && (e != edge || all.len() <= 4)
            })
        };
        // The face lies to the left of its use of an edge, and not to the right.
        let wound = |face: usize, e: usize, forward: bool| -> Option<bool> {
            let (ed, surface) = (&self.edges[e], &self.faces[face].surface);
            let (t0, t1) =
                edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
            let (t, h) = (0.5 * (t0 + t1), 1e-6 * (t1 - t0));
            let along = geom::unit(geom::sub(ed.curve.value(t + h), ed.curve.value(t - h)))?;
            let point = ed.curve.value(t);
            let foot = surface.parameters(point, None)?;
            let left = geom::cross(self.face_normal(face, foot.0, foot.1)?, along);
            let step = 1e-4 * self.face_bounds(face).diagonal().max(1e-9);
            let on_face = |side: f64| {
                let off = geom::add(point, geom::scale(left, side * step));
                let (u, v) = surface.parameters(off, Some(foot))?;
                Some(self.domain(face)?.contains(u, v))
            };
            let side = if forward { 1.0 } else { -1.0 };
            Some(on_face(side)? && !on_face(-side)?)
        };
        // A seam's two uses fit either winding; the seam face's other edges tell.
        let wound_right = |face: usize| {
            let uses = self.faces[face].loops.iter().flat_map(|l| &l.edges);
            uses.copied()
                .filter(|&(e, way)| !ways(face, e).any(|w| w != way))
                .all(|(e, way)| wound(face, e, way) == Some(true))
        };
        self.faces[seam].solid == solid
            && [seam, other]
                .into_iter()
                .all(|f| self.faces[f].surface.chart().is_none() && consistent(f) && wound_right(f))
    }

    /// The face's outward normal at (u, v): the surface normal, flipped for a reversed face.
    pub fn face_normal(&self, face: usize, u: f64, v: f64) -> Option<V3> {
        let f = &self.faces[face];
        let n = f.surface.normal(u, v)?;
        Some(if f.reversed { geom::scale(n, -1.0) } else { n })
    }

    /// The distinct faces sharing an edge with *face*, in the face's own edge order
    /// (`_adjacency.neighbours`).
    pub fn neighbours(&self, face: usize) -> Vec<usize> {
        let edge_faces = self.edge_faces();
        let mut out = Vec::new();
        for lp in &self.faces[face].loops {
            for &(e, _) in &lp.edges {
                for &other in &edge_faces[e] {
                    if other != face && !out.contains(&other) {
                        out.push(other);
                    }
                }
            }
        }
        out
    }

    /// Does this face's surface frame already point out of the solid? `None` for surfaces with
    /// no single frame direction to read (`_adjacency.frame_points_outward`).
    pub fn frame_points_outward(&self, face: usize) -> Option<bool> {
        let f = &self.faces[face];
        let frame = match &f.surface {
            Surface::Plane { frame }
            | Surface::Cylinder { frame, .. }
            | Surface::Sphere { frame, .. } => frame,
            _ => return None,
        };
        Some(!f.reversed == frame.direct())
    }

    /// The topological half of `BRepCheck` validity that the evidence path depends on: every
    /// edge of the solid is used by exactly two faces (or twice by one, as a seam), and two
    /// different faces sharing an open edge run it in opposite directions, so the shell is closed
    /// and orientable. An edge used more often is valid as `BRepCheck_Shell` reads it: as often
    /// each way, the shell not parted there ([`Self::multi_edges_join_one_set`]).
    ///
    /// A closed edge (a full circle) is exempt from the direction test: it joins itself
    /// whichever way it is run, so its recorded direction is not evidence. OpenCascade writes
    /// some toroidal faces' circles the wrong way round and re-derives the direction from the
    /// parameter-space curves on reading.
    ///
    /// A solid with a face or edge whose geometry did not resolve is not valid: its shape is
    /// not known.
    pub fn solid_is_valid(&self, solid: usize) -> bool {
        self.valid_solids.get_or_init(|| {
            (0..self.solids.len())
                .map(|s| self.check_shell(&self.solids[s].faces))
                .collect()
        })[solid]
    }

    /// The faces of solid *solid* whose geometry `BRepCheck`'s face check faults, ascending:
    /// loops that cross or are wound against the outward normal ([`crate::validity`], planar
    /// faces).
    pub fn bad_faces(&self, solid: usize) -> &[usize] {
        self.bad_faces
            .get_or_init(|| (0..self.solids.len()).map(|_| OnceLock::new()).collect())[solid]
            .get_or_init(|| {
                let f = |&i: &usize| self.face_loops_faulted(i);
                let mut bad: Vec<_> = self.solids[solid].faces.iter().copied().filter(f).collect();
                bad.sort_unstable();
                bad.dedup();
                bad
            })
    }

    /// Valid as `BRepCheck_Analyzer::IsValid` reads it, as far as the kernel checks: the
    /// topology sound ([`Part::solid_is_valid`]) and no face faulted ([`Part::bad_faces`]).
    pub fn solid_is_geometrically_valid(&self, solid: usize) -> bool {
        self.solid_is_valid(solid) && self.bad_faces(solid).is_empty()
    }

    /// A cone placed at its apex may bound a face on its far nappe (v < 0),
    /// which ISO 10303-42 allows but the sense checks misread. Re-express it
    /// with the axis reversed, an exact change of parameters, only when the
    /// entire 3D trim lies on that nappe and no parameter-space trim
    /// contradicts it (#789). The same cone outside a plain void still refuses.
    pub(super) fn align_void_cone(&mut self, i: usize) {
        let face = &self.faces[i];
        let Surface::Cone {
            frame,
            radius,
            semi_angle,
        } = face.surface
        else {
            return;
        };
        if semi_angle <= 0. || !face.pcurves.is_empty() || !self.file_pcurves(i).is_empty() {
            return;
        }
        let mut rim = false;
        for &(e, _) in face.loops.iter().flat_map(|l| &l.edges) {
            let edge = &self.edges[e];
            match edge.curve {
                Curve::Circle {
                    frame: c,
                    radius: r,
                } if r > 0.
                    && radius <= r * 1e-14
                    && geom::norm(geom::cross(c.z, frame.z)) < 1e-12 =>
                {
                    let [x, y, z] = frame.to_local(c.origin);
                    if x.hypot(y) + (r + z * semi_angle.tan()).abs() > r * 1e-12 {
                        return;
                    }
                    rim = true;
                }
                Curve::Line { .. } => (),
                _ => return,
            }
            for &p in &edge.samples {
                let [x, y, z] = frame.to_local(p);
                if (x.hypot(y) + z * semi_angle.tan()).abs()
                    > 1e-12 * geom::norm(geom::sub(edge.start, edge.end)).max(z.abs())
                {
                    return;
                }
            }
        }
        if rim {
            let turn = |face: &mut Face| {
                if let Surface::Cone { frame, .. } = &mut face.surface {
                    frame.y = geom::scale(frame.y, -1.);
                    frame.z = geom::scale(frame.z, -1.);
                }
            };
            turn(&mut self.faces[i]);
            if let Some(native) = &mut self.native_faces[i].0 {
                turn(std::sync::Arc::make_mut(native));
            }
            self.face_frames.remove(&i);
        }
    }

    pub(super) fn check_shell(&self, faces: &[usize]) -> bool {
        if faces
            .iter()
            .any(|f| self.unresolved_faces.binary_search(f).is_ok())
        {
            return false;
        }
        // A whole ball closes by itself. With no seam written, its bounds are only points. They
        // must lie on the sphere, as nearly as the file states and round-off at that distance
        // from the origin allows.
        if let &[f] = faces
            && let Surface::Sphere { frame, radius } = self.faces[f].surface
            && !self.faces[f].loops.is_empty()
            && self.faces[f].loops.iter().all(|lp| lp.edges.is_empty())
        {
            let stated = self
                .file_uncertainty
                .filter(|x| x.is_finite() && *x >= 0.)
                .unwrap_or(0.);
            return self.faces[f].loops.iter().all(|lp| {
                lp.vertex.is_some_and(|p| {
                    let roundoff = 16. * f64::EPSILON * geom::norm(p).max(geom::norm(frame.origin));
                    (geom::dist(p, frame.origin) - radius).abs()
                        <= stated + geom::COORD_FLOOR + roundoff
                })
            });
        }
        let mut uses: std::collections::BTreeMap<usize, Vec<(usize, bool)>> = Default::default();
        for &f in faces {
            for lp in &self.faces[f].loops {
                for &(e, forward) in &lp.edges {
                    uses.entry(e).or_default().push((f, forward));
                }
            }
        }
        let sound = !uses.is_empty()
            && !uses
                .keys()
                .any(|e| self.unresolved_edges.binary_search(e).is_ok())
            && uses.iter().all(|(&e, u)| match u.as_slice() {
                [(fa, da), (fb, db)] => fa == fb || da != db || self.edges[e].is_closed(),
                [_] => false,
                _ => {
                    let forward = u.iter().filter(|(_, d)| *d).count();
                    2 * forward == u.len()
                }
            });
        sound && self.multi_edges_join_one_set(&uses)
    }

    /// `BRepCheck_Shell`'s multiple connexity: an edge used more than twice (by more than two
    /// face sides, a seam's two counted) is valid when its uses run as often each way and the
    /// faces around every such edge are one set joined through the other edges. A bore
    /// tangent inside a wall meets the wall along one edge four times (the wall, its neighbour
    /// and the bore's seam twice) and stays one shell; two boxes sewn at an edge fall apart into
    /// two sets there (`InvalidMultiConnexity`).
    fn multi_edges_join_one_set(
        &self,
        uses: &std::collections::BTreeMap<usize, Vec<(usize, bool)>>,
    ) -> bool {
        let multi: Vec<&Vec<(usize, bool)>> = uses.values().filter(|u| u.len() > 2).collect();
        if multi.is_empty() {
            return true;
        }
        let mut set: std::collections::BTreeMap<usize, usize> = Default::default();
        fn root(set: &mut std::collections::BTreeMap<usize, usize>, f: usize) -> usize {
            let parent = *set.entry(f).or_insert(f);
            if parent == f {
                return f;
            }
            let top = root(set, parent);
            set.insert(f, top);
            top
        }
        for u in uses.values().filter(|u| u.len() <= 2) {
            let (a, b) = (root(&mut set, u[0].0), root(&mut set, u[u.len() - 1].0));
            set.insert(a, b);
        }
        let mut roots = multi.iter().flat_map(|u| u.iter()).map(|&(f, _)| f);
        let first = roots.next().map(|f| root(&mut set, f));
        roots.all(|f| Some(root(&mut set, f)) == first)
    }
}

fn reorder<T: Clone>(items: &[T], order: &[usize]) -> Vec<T> {
    order
        .iter()
        .filter_map(|&old| items.get(old).cloned())
        .collect()
}

fn remap_keys<T>(
    values: std::collections::BTreeMap<usize, T>,
    index: &[usize],
) -> std::collections::BTreeMap<usize, T> {
    values
        .into_iter()
        .map(|(old, value)| (index[old], value))
        .collect()
}

/// Bit-equal defining geometry, for [`Part::same_brep`].
fn same_surface(a: &Surface, b: &Surface) -> bool {
    use Surface::*;
    match (a, b) {
        (Plane { frame: a }, Plane { frame: b }) => a == b,
        (
            Cylinder {
                frame: a,
                radius: ar,
            },
            Cylinder {
                frame: b,
                radius: br,
            },
        )
        | (
            Sphere {
                frame: a,
                radius: ar,
            },
            Sphere {
                frame: b,
                radius: br,
            },
        ) => a == b && ar == br,
        (
            Cone {
                frame: a,
                radius: ar,
                semi_angle: aa,
            },
            Cone {
                frame: b,
                radius: br,
                semi_angle: ba,
            },
        ) => a == b && ar == br && aa == ba,
        (
            Torus {
                frame: a,
                major: am,
                minor: an,
            },
            Torus {
                frame: b,
                major: bm,
                minor: bn,
            },
        ) => a == b && am == bm && an == bn,
        (
            Freeform {
                kind: ak,
                surface: a,
            },
            Freeform {
                kind: bk,
                surface: b,
            },
        ) => ak == bk && a.same_net(b),
        (Offset(a), Offset(b)) => a.same_surface(b),
        _ => false,
    }
}

fn same_pcurve(a: &Pcurve, b: &Pcurve) -> bool {
    match (a, b) {
        (Pcurve::Poles(a), Pcurve::Poles(b)) => a == b,
        (Pcurve::Line { point: a, dir: ad }, Pcurve::Line { point: b, dir: bd }) => {
            a == b && ad == bd
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Frame;

    #[test]
    fn face_edges_keeps_first_seen_order_across_plain_bitset_and_wide_spans() {
        let line = Curve::Line {
            origin: [0.0; 3],
            dir: [1.0, 0.0, 0.0],
        };
        let pts = vec![[0.0; 3], [1.0, 0.0, 0.0]];
        let edges: Vec<_> = (0..4110)
            .map(|i| Edge::new(line.clone(), pts[0], pts[1], (i, i + 1), true, pts.clone()))
            .collect();
        let plane = Surface::Plane {
            frame: Frame::new([0.0; 3], AXES[0], AXES[1], AXES[2]),
        };
        for uses in [
            vec![5, 2, 5, 1, 0],
            (0..40).rev().chain([25, 0, 39]).collect(),
            (4080..4105).rev().collect(),
            (4080..4105).rev().chain([0, 4090, 0, 5]).collect(),
        ] {
            let mut expected = Vec::new();
            for &e in &uses {
                if !expected.contains(&e) {
                    expected.push(e);
                }
            }
            let lp = Loop::new(uses.into_iter().map(|e| (e, true)).collect());
            let part = Part::new(
                vec![Face::new(plane.clone(), vec![lp])],
                edges.clone(),
                Vec::new(),
            );
            assert_eq!(part.face_edges(0), expected);
        }
    }
}
