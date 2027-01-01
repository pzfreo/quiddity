//! STEP import through `step-io`, mapped into [`Part`].
//!
//! Mirrors `quiddity.import_step_geometry`: geometry only, assemblies flattened, lengths in
//! millimetres (OpenCascade's default import unit).

mod leniency;
#[cfg(feature = "manifest")]
pub mod manifest;
mod trim_carrier;

use std::collections::HashMap;

mod packed;
pub(crate) use packed::PackedGraph;
mod raw_graph;
pub(crate) use raw_graph::RecordGraph;
#[cfg(test)]
mod memory_tests;

use crate::p21::{Attribute, RawEntity};
use step_io::model as m;
use step_io::scene::{Edge as StepEdge, Face as StepFace, SurfaceKind};

use super::brep::{
    Edge, Face, GeometryPlacement, InstanceTransform, Loop, Part, Pcurve, PcurveSpline,
    ProductLabel, RawCurve2d, RawFrame, RawProfile, Solid, Source, SweptSource, TrimCarrier,
};
use super::geom::{self, Curve, Frame, Surface, V3};
use super::nurbs::{NurbsCurve, NurbsSurface};
use super::sampling::sample_edge;

#[derive(Debug)]
#[non_exhaustive]
pub enum StepError {
    Parse(String),
    Unsupported(String),
    /// The file parses but its shapes are not all there: no solid or shell at all, or
    /// geometry or topology step-io dropped (missing, malformed or of an unknown type).
    Incomplete(String),
    /// The file exceeds a bound the reader keeps so that hostile input cannot exhaust the
    /// stack or memory (a WASM build has little of either): which bound, and by what.
    Limit(String),
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StepError::Parse(s) => write!(f, "STEP parse error: {s}"),
            StepError::Unsupported(s) => write!(f, "unsupported STEP content: {s}"),
            StepError::Incomplete(s) => write!(f, "incomplete STEP geometry: {s}"),
            StepError::Limit(s) => write!(f, "STEP input exceeds a reader bound: {s}"),
        }
    }
}

impl std::error::Error for StepError {}

/// A reference that names no entity of the model. step-io drops an entity whose reference
/// dangles, with everything that references it, so this is a refusal for a broken invariant
/// rather than for any file.
fn dangling() -> StepError {
    StepError::Incomplete("a reference names no entity of the model".into())
}

/// Look-ups for the paths that cannot return a refusal (iterator filters, `Vec` builders).
trait Resolved {
    fn resolved<I: m::EntityId>(&self, id: I) -> &I::Entity;
}

impl Resolved for m::StepModel {
    /// step-io resolves every typed reference against the model it builds and drops an entity
    /// whose reference dangles, together with its referrers, so an id read out of a model
    /// always names an entity of that model.
    #[allow(
        clippy::expect_used,
        reason = "step-io resolves every reference it keeps"
    )]
    fn resolved<I: m::EntityId>(&self, id: I) -> &I::Entity {
        self.get(id)
            .expect("step-io resolves every reference it keeps")
    }
}

/// Bounds on what one file can make the reader follow or build, so that hostile input is
/// refused with [`StepError::Limit`] instead of exhausting the stack or memory (#52). Each is far
/// above any file of the corpus or the fixtures (`tests/robustness.rs` reads them all).
///
/// The others on the read path: step-io refuses parameters nested deeper than
/// [`step_io::parser::MAX_NESTING_DEPTH`] and B-splines of degree above 25; [`NurbsCurve`] and
/// [`NurbsSurface`] refuse degrees above [`crate::nurbs::MAX_DEGREE`]; a B-spline whose
/// multiplicities exceed its knot count is malformed, and is left unresolved without expanding.
pub mod limits {
    /// Assembly levels below the root (`NEXT_ASSEMBLY_USAGE_OCCURRENCE` nesting).
    pub const ASSEMBLY_DEPTH: usize = 64;
    /// Product definitions placed, and solid instances, across every assembly level: a few
    /// levels of repeated occurrences multiply.
    pub const INSTANCES: usize = 100_000;
    /// Faces read across every placed instance (the corpus's most is 2 157).
    pub const FACES: usize = 500_000;
    /// Edges in one face bound (the corpus's most is 92). Several kernel queries walk a
    /// bound's edges per edge.
    pub const LOOP_EDGES: usize = 10_000;
    /// `SURFACE_CURVE`-like wrappers (surface, seam, bounded surface and intersection curves)
    /// between an edge and its 3D curve; a cyclic chain has no end and is refused here.
    pub const CURVE_WRAPPERS: usize = 16;
    /// Match step-io's private SHELL_WRAP_DEPTH in resolve_oriented_closed_shell.
    /// manifest_oracle checks all three uses at this depth and one beyond.
    pub const SHELL_WRAPPERS: usize = 8;
}

/// Refuse a model whose curve wrappers nest deeper than [`limits::CURVE_WRAPPERS`] (or cycle):
/// the reader and step-io's scene follow them to the curve.
fn check_curve_wrappers(model: &m::StepModel) -> Result<(), StepError> {
    let inner = |r: &m::CurveRef| -> Option<m::CurveRef> {
        Some(match r {
            m::CurveRef::SurfaceCurve(i) => model.get(*i)?.curve_3d.clone(),
            m::CurveRef::SeamCurve(i) => model.get(*i)?.curve_3d.clone(),
            m::CurveRef::BoundedSurfaceCurve(i) => model.get(*i)?.curve_3d.clone(),
            m::CurveRef::IntersectionCurve(i) => model.get(*i)?.curve_3d.clone(),
            _ => return None,
        })
    };
    let starts = model
        .all::<m::SurfaceCurve>()
        .map(|(_, c)| &c.curve_3d)
        .chain(model.all::<m::SeamCurve>().map(|(_, c)| &c.curve_3d))
        .chain(
            model
                .all::<m::BoundedSurfaceCurve>()
                .map(|(_, c)| &c.curve_3d),
        )
        .chain(
            model
                .all::<m::IntersectionCurve>()
                .map(|(_, c)| &c.curve_3d),
        );
    for start in starts {
        let mut r = start.clone();
        let mut depth = 1;
        while let Some(next) = inner(&r) {
            depth += 1;
            if depth > limits::CURVE_WRAPPERS {
                return Err(StepError::Limit(format!(
                    "surface curves nested more than {} deep (or cyclic)",
                    limits::CURVE_WRAPPERS
                )));
            }
            r = next;
        }
    }
    Ok(())
}

// Never silently discard an external binding. ANCHOR also permits
// non-entity values. Geometry reads ignore signatures, as step-io does.
fn check_prelude(
    warnings: &[step_io::ParseWarning],
    mut source: Option<&[u8]>,
) -> Result<(), StepError> {
    use step_io::ParseWarning::{Ed3LinesSkipped, Ed3SectionDiscarded};
    for warning in warnings {
        if let Ed3SectionDiscarded { section, .. } | Ed3LinesSkipped { section, .. } = warning {
            if section == "REFERENCE" {
                return Err(StepError::Parse(format!("malformed {section} section")));
            }
            if section == "ANCHOR"
                && let Some(bytes) = source.take()
            {
                crate::p21::streaming::check_anchors(bytes)
                    .map_err(|e| StepError::Parse(e.to_string()))?;
            }
        }
    }
    Ok(())
}

/// A rigid placement, rows of `[R | t]` with `t` in millimetres.
pub type Placement = [[f64; 4]; 3];

pub const IDENTITY: Placement = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// Validate a right-handed rigid motion (no scale, shear or reflection) by a usable distance.
pub(crate) fn validate_placement(outer: &Placement) -> Result<(), StepError> {
    let r = outer.map(|row| [row[0], row[1], row[2]]);
    let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
    if !outer.iter().flatten().all(|&v| geom::usable(v))
        || (det - 1.0).abs() > 1e-12
        || (0..3).any(|i| {
            (0..3).any(|j| (geom::dot(r[i], r[j]) - if i == j { 1.0 } else { 0.0 }).abs() > 1e-12)
        })
    {
        // Frames are rebuilt right-handed (y = z × x), so a reflection would not be honoured.
        return Err(StepError::Unsupported(
            "outer placement must be a proper rotation".into(),
        ));
    }
    Ok(())
}

pub(crate) fn compose(outer: &Placement, inner: &Placement) -> Placement {
    let mut out = [[0.0; 4]; 3];
    for i in 0..3 {
        for j in 0..4 {
            out[i][j] = (0..3).map(|k| outer[i][k] * inner[k][j]).sum::<f64>()
                + if j == 3 { outer[i][3] } else { 0.0 };
        }
    }
    out
}

struct PendingTrim {
    surface: m::SurfaceRef,
    owners: Vec<usize>,
    curve: RawCurve2d,
}

type PendingTrims = std::collections::BTreeMap<usize, Option<PendingTrim>>;

struct Reader<'a> {
    model: &'a m::StepModel,
    /// Length unit → millimetres.
    to_mm: f64,
    /// Plane-angle unit → radians.
    to_rad: f64,
    /// The placement of the solid instance being read.
    placement: Placement,
}

impl Reader<'_> {
    fn place_point(&self, p: V3) -> V3 {
        let x = &self.placement;
        [0, 1, 2].map(|i| x[i][0] * p[0] + x[i][1] * p[1] + x[i][2] * p[2] + x[i][3])
    }

    /// A radius in millimetres, if it can be calculated with.
    fn size(&self, r: f64) -> Option<f64> {
        Some(r * self.to_mm).filter(|&r| geom::usable(r))
    }

    fn place_direction(&self, d: V3) -> V3 {
        let x = &self.placement;
        [0, 1, 2].map(|i| x[i][0] * d[0] + x[i][1] * d[1] + x[i][2] * d[2])
    }

    /// The point in place, or `None` when a coordinate is too large to calculate with.
    fn point(&self, r: &m::CartesianPointRef) -> Option<V3> {
        self.any_point(r).filter(geom::usable_point)
    }

    /// The point in place, however large: for a caller that says what is wrong with it.
    fn any_point(&self, r: &m::CartesianPointRef) -> Option<V3> {
        let m::CartesianPointRef::CartesianPoint(i) = r else {
            return None;
        };
        let c = &self.model.get(m::CartesianPointId(i.0))?.coordinates;
        let get = |k: usize| c.get(k).copied().unwrap_or(0.0) * self.to_mm;
        Some(self.place_point([get(0), get(1), get(2)]))
    }

    fn direction(&self, r: &m::DirectionRef) -> Option<V3> {
        let m::DirectionRef::Direction(i) = r else {
            return None;
        };
        let c = &self.model.get(m::DirectionId(i.0))?.direction_ratios;
        let get = |k: usize| c.get(k).copied().unwrap_or(0.0);
        geom::unit(self.place_direction([get(0), get(1), get(2)]))
    }

    /// A file direction before the instance placement is applied.
    fn raw_direction(&self, r: &m::DirectionRef) -> Option<V3> {
        let m::DirectionRef::Direction(i) = r else {
            return None;
        };
        let c = &self.model.get(m::DirectionId(i.0))?.direction_ratios;
        let get = |k: usize| c.get(k).copied().unwrap_or(0.0);
        geom::unit([get(0), get(1), get(2)])
    }

    /// `AXIS2_PLACEMENT_3D` as OpenCascade builds it: a missing or degenerate reference
    /// direction falls back to `gp_Ax2`'s own choice of x axis for the given z.
    fn frame3(&self, id: m::Axis2Placement3dId) -> Option<Frame> {
        let a = self.model.get(m::Axis2Placement3dId(id.0))?;
        let origin = self.point(&a.location)?;
        let z = match &a.axis {
            Some(d) => self.raw_direction(d)?,
            None => [0.0, 0.0, 1.0],
        };
        let x = a
            .ref_direction
            .as_ref()
            .and_then(|d| self.raw_direction(d))
            .and_then(|r| geom::unit(geom::sub(r, geom::scale(z, geom::dot(r, z)))))
            .unwrap_or_else(|| geom::default_x_axis(z));
        let (x, z) = (self.place_direction(x), self.place_direction(z));
        Some(Frame {
            origin,
            x,
            y: geom::cross(z, x),
            z,
        })
    }

    /// An `AXIS2_PLACEMENT_3D`'s direction ratios as the file gives them.
    fn raw_frame(&self, id: m::Axis2Placement3dId) -> RawFrame {
        let a = self.model.resolved(id);
        let ratios = |d: &m::DirectionRef| {
            let m::DirectionRef::Direction(i) = d else {
                return None;
            };
            let c = &self.model.get(m::DirectionId(i.0))?.direction_ratios;
            Some([0, 1, 2].map(|k| c.get(k).copied().unwrap_or(0.0)))
        };
        RawFrame {
            axis: a.axis.as_ref().and_then(ratios),
            reference: a.ref_direction.as_ref().and_then(ratios),
        }
    }

    /// A cartesian point's coordinates as the file gives them.
    fn raw_point(&self, r: &m::CartesianPointRef) -> Option<V3> {
        let m::CartesianPointRef::CartesianPoint(i) = r else {
            return None;
        };
        let c = &self.model.get(m::CartesianPointId(i.0))?.coordinates;
        Some([0, 1, 2].map(|k| c.get(k).copied().unwrap_or(0.0)))
    }

    /// A direction's ratios as the file gives them.
    fn raw_ratios(&self, r: &m::DirectionRef) -> Option<V3> {
        let m::DirectionRef::Direction(i) = r else {
            return None;
        };
        let c = &self.model.get(m::DirectionId(i.0))?.direction_ratios;
        Some([0, 1, 2].map(|k| c.get(k).copied().unwrap_or(0.0)))
    }

    /// A vector's direction ratios and magnitude as the file gives them.
    fn raw_vector(&self, r: &m::VectorRef) -> Option<(V3, f64)> {
        let m::VectorRef::Vector(i) = r else {
            return None;
        };
        let v = self.model.get(m::VectorId(i.0))?;
        Some((self.raw_ratios(&v.orientation)?, v.magnitude))
    }

    /// A swept surface's profile as the file states it (lines, circles, ellipses and
    /// B-splines; `None` for other profiles).
    fn raw_profile(&self, r: &m::CurveRef) -> Option<RawProfile> {
        let model = self.model;
        let placed = |p: &m::Axis2PlacementRef| {
            let m::Axis2PlacementRef::Axis2Placement3d(id) = p else {
                return None;
            };
            let a = model.get(*id)?;
            Some((self.raw_point(&a.location)?, self.raw_frame(*id)))
        };
        Some(match r {
            m::CurveRef::Line(i) => {
                let l = model.get(m::LineId(i.0))?;
                let (direction, magnitude) = self.raw_vector(&l.dir)?;
                RawProfile::Line {
                    point: self.raw_point(&l.pnt)?,
                    direction,
                    magnitude,
                }
            }
            m::CurveRef::Circle(i) => {
                let c = model.get(m::CircleId(i.0))?;
                let (origin, frame) = placed(&c.position)?;
                RawProfile::Circle {
                    origin,
                    frame,
                    radius: c.radius,
                }
            }
            m::CurveRef::Ellipse(i) => {
                let e = model.get(m::EllipseId(i.0))?;
                let (origin, frame) = placed(&e.position)?;
                RawProfile::Ellipse {
                    origin,
                    frame,
                    semi_axis_1: e.semi_axis_1,
                    semi_axis_2: e.semi_axis_2,
                }
            }
            m::CurveRef::BSplineCurveWithKnots(i) => {
                let b = model.get(m::BSplineCurveWithKnotsId(i.0))?;
                RawProfile::BSpline {
                    degree: b.degree,
                    points: b
                        .control_points_list
                        .iter()
                        .map(|p| self.raw_point(p))
                        .collect::<Option<_>>()?,
                    multiplicities: b.knot_multiplicities.clone(),
                    knots: b.knots.clone(),
                    weights: None,
                }
            }
            m::CurveRef::Complex(c) => {
                let parts = &model.get(m::ComplexEntityId(c.0))?.parts;
                let (degree, refs) = parts.iter().find_map(|p| match p {
                    m::PartialEntity::BSplineCurve {
                        degree,
                        control_points_list,
                        ..
                    } => Some((*degree, control_points_list)),
                    _ => None,
                })?;
                let (multiplicities, knots) = parts.iter().find_map(|p| match p {
                    m::PartialEntity::BSplineCurveWithKnots {
                        knot_multiplicities,
                        knots,
                        ..
                    } => Some((knot_multiplicities.clone(), knots.clone())),
                    _ => None,
                })?;
                let weights = parts.iter().find_map(|p| match p {
                    m::PartialEntity::RationalBSplineCurve { weights_data } => {
                        Some(weights_data.clone())
                    }
                    _ => None,
                });
                RawProfile::BSpline {
                    degree,
                    points: refs
                        .iter()
                        .map(|p| self.raw_point(p))
                        .collect::<Option<_>>()?,
                    multiplicities,
                    knots,
                    weights,
                }
            }
            _ => return None,
        })
    }

    /// A surface of revolution or linear extrusion as the file states it.
    fn swept_source(&self, face: &StepFace<'_>) -> Result<Option<SweptSource>, StepError> {
        match face.surface().kind() {
            SurfaceKind::Revolution(s) => {
                let m::Axis1PlacementRef::Axis1Placement(i) = &s.axis_position else {
                    return Err(StepError::Incomplete(
                        "complex AXIS1_PLACEMENT is not supported".into(),
                    ));
                };
                let Some(axis) = self.model.get(m::Axis1PlacementId(i.0)) else {
                    return Ok(None);
                };
                let profile = if matches!(s.swept_curve, m::CurveRef::Parabola(_)) {
                    // Keep the bounded quadratic in the file's length parameter.
                    // A master pcurve at constant v then gives an exact circle
                    // on both faces, even when its 3D spline is approximate.
                    let Some((arc, _, _)) = self.conic_meridian(face, s) else {
                        return Ok(None);
                    };
                    RawProfile::BSpline {
                        degree: 2,
                        points: arc.control_points,
                        multiplicities: vec![3, 3],
                        knots: vec![arc.knots[0], arc.knots[3]],
                        weights: None,
                    }
                } else if let Some(profile) = self.raw_profile(&s.swept_curve) {
                    profile
                } else {
                    return Ok(None);
                };
                let Some(location) = self.raw_point(&axis.location) else {
                    return Ok(None);
                };
                let axis = match &axis.axis {
                    Some(d) => match self.raw_ratios(d) {
                        Some(r) => Some(r),
                        None => return Ok(None),
                    },
                    None => None,
                };
                Ok(Some(SweptSource::Revolution {
                    profile,
                    location,
                    axis,
                    to_mm: self.to_mm,
                    to_rad: self.to_rad,
                }))
            }
            SurfaceKind::LinearExtrusion(s) => {
                let Some((direction, magnitude)) = self.raw_vector(&s.extrusion_axis) else {
                    return Ok(None);
                };
                let Some(profile) = self.raw_profile(&s.swept_curve) else {
                    return Ok(None);
                };
                Ok(Some(SweptSource::Extrusion {
                    profile,
                    direction,
                    magnitude,
                    to_mm: self.to_mm,
                }))
            }
            _ => Ok(None),
        }
    }

    /// A 2D line or B-spline as the file states it.
    fn raw_curve_2d(&self, item: &m::RepresentationItemRef) -> Option<RawCurve2d> {
        let model = self.model;
        let point = |r: &m::CartesianPointRef| {
            let c = self.raw_point(r)?;
            Some([c[0], c[1]])
        };
        let conic = |placement: &m::Axis2PlacementRef, major, minor| {
            let m::Axis2PlacementRef::Axis2Placement2d(id) = placement else {
                return None;
            };
            let at = model.get(m::Axis2Placement2dId(id.0))?;
            let reference = match &at.ref_direction {
                Some(d) => {
                    let r = self.raw_ratios(d)?;
                    Some([r[0], r[1]])
                }
                None => None,
            };
            Some(RawCurve2d::Conic {
                origin: point(&at.location)?,
                reference,
                major,
                minor,
            })
        };
        Some(match item {
            m::RepresentationItemRef::Line(i) => {
                let l = model.get(m::LineId(i.0))?;
                let (d, magnitude) = self.raw_vector(&l.dir)?;
                RawCurve2d::Line {
                    point: point(&l.pnt)?,
                    direction: [d[0], d[1]],
                    magnitude,
                }
            }
            m::RepresentationItemRef::BSplineCurveWithKnots(i) => {
                let b = model.get(m::BSplineCurveWithKnotsId(i.0))?;
                RawCurve2d::BSpline {
                    degree: b.degree,
                    points: b
                        .control_points_list
                        .iter()
                        .map(point)
                        .collect::<Option<_>>()?,
                    multiplicities: b.knot_multiplicities.clone(),
                    knots: b.knots.clone(),
                    weights: None,
                }
            }
            m::RepresentationItemRef::Complex(c) => {
                let RawProfile::BSpline {
                    degree,
                    points,
                    multiplicities,
                    knots,
                    weights,
                } = self.raw_profile(&m::CurveRef::Complex(*c))?
                else {
                    return None;
                };
                RawCurve2d::BSpline {
                    degree,
                    points: points.into_iter().map(|p| [p[0], p[1]]).collect(),
                    multiplicities,
                    knots,
                    weights,
                }
            }
            m::RepresentationItemRef::Circle(i) => {
                let c = model.get(m::CircleId(i.0))?;
                conic(&c.position, c.radius, None)?
            }
            m::RepresentationItemRef::Ellipse(i) => {
                let c = model.get(m::EllipseId(i.0))?;
                conic(&c.position, c.semi_axis_1, Some(c.semi_axis_2))?
            }
            _ => return None,
        })
    }

    /// A parameter-space curve in file coordinates.
    fn measurement_pcurve(&self, item: &m::RepresentationItemRef) -> Option<RawCurve2d> {
        let model = self.model;
        let point = |r: &m::CartesianPointRef| {
            let c = self.raw_point(r)?;
            Some([c[0], c[1]])
        };
        // ISO knot families specify their knot vector by degree and pole count.
        let family = |degree: i64, controls: &[m::CartesianPointRef], interior: Option<i64>| {
            let (knots, mult) = trim_carrier::standard_knots(degree, controls.len(), interior)?;
            Some(RawCurve2d::BSpline {
                degree,
                points: controls.iter().map(point).collect::<Option<_>>()?,
                knots,
                multiplicities: mult,
                weights: None,
            })
        };
        Some(match item {
            m::RepresentationItemRef::BezierCurve(i) => {
                let c = model.get(m::BezierCurveId(i.0))?;
                family(c.degree, &c.control_points_list, Some(c.degree))?
            }
            m::RepresentationItemRef::QuasiUniformCurve(i) => {
                let c = model.get(m::QuasiUniformCurveId(i.0))?;
                family(c.degree, &c.control_points_list, Some(1))?
            }
            m::RepresentationItemRef::UniformCurve(i) => {
                let c = model.get(m::UniformCurveId(i.0))?;
                family(c.degree, &c.control_points_list, None)?
            }
            _ => return self.raw_curve_2d(item),
        })
    }

    /// A carrier referenced by a pcurve without an incident topological face.
    fn independent_carrier(&self, r: &m::SurfaceRef) -> Result<Option<Surface>, StepError> {
        let m = self.model;
        Ok(match r {
            m::SurfaceRef::Plane(i) => match m.get(m::PlaneId(i.0)) {
                Some(p) => self
                    .placement(&p.position)?
                    .map(|frame| Surface::Plane { frame }),
                None => None,
            },
            m::SurfaceRef::CylindricalSurface(i) => match m.get(m::CylindricalSurfaceId(i.0)) {
                Some(s) => self.placement(&s.position)?.map(|frame| Surface::Cylinder {
                    frame,
                    radius: self.to_mm * s.radius,
                }),
                None => None,
            },
            m::SurfaceRef::ConicalSurface(i) => match m.get(m::ConicalSurfaceId(i.0)) {
                Some(s) => self.placement(&s.position)?.map(|frame| Surface::Cone {
                    frame,
                    radius: self.to_mm * s.radius,
                    semi_angle: self.to_rad * s.semi_angle,
                }),
                None => None,
            },
            m::SurfaceRef::SphericalSurface(i) => match m.get(m::SphericalSurfaceId(i.0)) {
                Some(s) => self.placement(&s.position)?.map(|frame| Surface::Sphere {
                    frame,
                    radius: self.to_mm * s.radius,
                }),
                None => None,
            },
            m::SurfaceRef::ToroidalSurface(i) => match m.get(m::ToroidalSurfaceId(i.0)) {
                Some(s) => self.placement(&s.position)?.map(|frame| Surface::Torus {
                    frame,
                    major: self.to_mm * s.major_radius,
                    minor: self.to_mm * s.minor_radius,
                }),
                None => None,
            },
            _ => self.independent_spline(r),
        })
    }

    /// The pcurves the file gives on a face's surface, by edge index, as it states them (kept to
    /// be written again).
    fn file_pcurves(
        &self,
        face: &StepFace<'_>,
        edge_index: &HashMap<m::EntityKey, usize>,
        face_index: usize,
        trims: &mut PendingTrims,
    ) -> (Vec<(usize, RawCurve2d)>, Vec<usize>) {
        let basis = face.surface().key();
        let mut out = Vec::new();
        let mut primary = Vec::new();
        for bound in face.bounds() {
            for edge in bound.edges() {
                let Some(&index) = edge_index.get(&edge.key()) else {
                    continue;
                };
                let (associated, master) = match &raw_edge_curve(self.model, &edge) {
                    m::CurveRef::SurfaceCurve(i) => {
                        let curve = self.model.resolved(m::SurfaceCurveId(i.0));
                        (&curve.associated_geometry, curve.master_representation)
                    }
                    m::CurveRef::SeamCurve(i) => {
                        let curve = self.model.resolved(m::SeamCurveId(i.0));
                        (&curve.associated_geometry, curve.master_representation)
                    }
                    _ => continue,
                };
                let slot = match master {
                    m::PreferredSurfaceCurveRepresentation::PcurveS1 => Some(0),
                    m::PreferredSurfaceCurveRepresentation::PcurveS2 => Some(1),
                    _ => None,
                };
                if let Some(slot) = slot {
                    let selected = trims.entry(index).or_insert_with(|| {
                        let m::PcurveOrSurfaceRef::Pcurve(p) = associated.get(slot)? else {
                            return None;
                        };
                        let pcurve = self.model.resolved(m::PcurveId(p.0));
                        let m::DefinitionalRepresentationRef::DefinitionalRepresentation(d) =
                            &pcurve.reference_to_curve
                        else {
                            return None;
                        };
                        let definition = self.model.resolved(m::DefinitionalRepresentationId(d.0));
                        let [item] = definition.items.as_slice() else {
                            return None;
                        };
                        Some(PendingTrim {
                            surface: pcurve.basis_surface.clone(),
                            owners: Vec::new(),
                            curve: self.measurement_pcurve(item)?,
                        })
                    });
                    if let Some(trim) = selected
                        && trim.surface.entity_key() == basis
                        && trim.owners.last() != Some(&face_index)
                    {
                        trim.owners.push(face_index);
                        // A seam line has no finite domain of its own. Give it
                        // the same [0,1] parameter as the spatial quadratic:
                        // inverting its pole cannot determine a unique u.
                        if let RawCurve2d::Line {
                            point,
                            direction,
                            magnitude,
                        } = &mut trim.curve
                            && direction[0] == 0.
                            && direction[1] > 0.
                            && *magnitude > 0.
                            && let SurfaceKind::Revolution(s) = face.surface().kind()
                            && matches!(s.swept_curve, m::CurveRef::Parabola(_))
                            && edge.start().map(|v| v.key()) != edge.end().map(|v| v.key())
                            && let Some((arc, _, _)) = self.conic_meridian(face, s)
                        {
                            point[1] = arc.knots[0];
                            *magnitude = arc.knots[3] - arc.knots[0];
                        }
                    }
                }
                for (slot, g) in associated.iter().enumerate() {
                    let m::PcurveOrSurfaceRef::Pcurve(p) = g else {
                        continue;
                    };
                    let pcurve = self.model.resolved(m::PcurveId(p.0));
                    if pcurve.basis_surface.entity_key() != basis {
                        continue;
                    }
                    let m::DefinitionalRepresentationRef::DefinitionalRepresentation(d) =
                        &pcurve.reference_to_curve
                    else {
                        continue;
                    };
                    for item in &self
                        .model
                        .resolved(m::DefinitionalRepresentationId(d.0))
                        .items
                    {
                        if let Some(curve) = self.raw_curve_2d(item) {
                            if matches!(
                                (master, slot),
                                (m::PreferredSurfaceCurveRepresentation::PcurveS1, 0)
                                    | (m::PreferredSurfaceCurveRepresentation::PcurveS2, 1)
                            ) {
                                primary.push(out.len());
                            }
                            out.push((index, curve));
                        }
                    }
                }
            }
        }
        (out, primary)
    }

    /// The file's frame ratios of an analytic surface.
    fn surface_raw_frame(&self, face: &StepFace<'_>) -> Result<Option<RawFrame>, StepError> {
        let position = match face.surface().kind() {
            SurfaceKind::Plane(p) => &p.position,
            SurfaceKind::Cylindrical(c) => &c.position,
            SurfaceKind::Conical(c) => &c.position,
            SurfaceKind::Spherical(s) => &s.position,
            SurfaceKind::Toroidal(t) => &t.position,
            SurfaceKind::DegenerateToroidal(t) => &t.position,
            _ => return Ok(None),
        };
        let m::Axis2Placement3dRef::Axis2Placement3d(id) = position else {
            return Err(StepError::Incomplete(
                "complex AXIS2_PLACEMENT_3D is not supported".into(),
            ));
        };
        Ok(Some(self.raw_frame(*id)))
    }

    /// The file's frame ratios of a circle, ellipse, parabola or hyperbola, looking through
    /// surface and seam curves.
    fn curve_raw_frame(&self, r: &m::CurveRef) -> Option<RawFrame> {
        let model = self.model;
        let position = match r {
            m::CurveRef::Circle(i) => &model.get(m::CircleId(i.0))?.position,
            m::CurveRef::Ellipse(i) => &model.get(m::EllipseId(i.0))?.position,
            m::CurveRef::Hyperbola(i) => &model.get(m::HyperbolaId(i.0))?.position,
            m::CurveRef::Parabola(i) => &model.get(m::ParabolaId(i.0))?.position,
            m::CurveRef::SurfaceCurve(i) => {
                return self.curve_raw_frame(&model.get(m::SurfaceCurveId(i.0))?.curve_3d);
            }
            m::CurveRef::SeamCurve(i) => {
                return self.curve_raw_frame(&model.get(m::SeamCurveId(i.0))?.curve_3d);
            }
            _ => return None,
        };
        let m::Axis2PlacementRef::Axis2Placement3d(id) = position else {
            return None;
        };
        Some(self.raw_frame(*id))
    }

    fn placement(&self, r: &m::Axis2Placement3dRef) -> Result<Option<Frame>, StepError> {
        let m::Axis2Placement3dRef::Axis2Placement3d(id) = r else {
            return Err(StepError::Incomplete(
                "complex AXIS2_PLACEMENT_3D is not supported".into(),
            ));
        };
        Ok(self.frame3(*id))
    }

    /// The face's surface, or `None` when no form of it resolves.
    fn surface(
        &self,
        face: &StepFace<'_>,
        heights: Option<(f64, f64)>,
    ) -> Result<Option<Surface>, StepError> {
        let mm = self.to_mm;
        match face.surface().kind() {
            SurfaceKind::Plane(p) => Ok(self
                .placement(&p.position)?
                .map(|frame| Surface::Plane { frame })),
            SurfaceKind::Cylindrical(c) => {
                Ok(self.placement(&c.position)?.map(|frame| Surface::Cylinder {
                    frame,
                    radius: c.radius * mm,
                }))
            }
            SurfaceKind::Conical(c) => {
                Ok(self.placement(&c.position)?.map(|frame| Surface::Cone {
                    frame,
                    radius: c.radius * mm,
                    semi_angle: c.semi_angle * self.to_rad,
                }))
            }
            SurfaceKind::Spherical(s) => {
                Ok(self.placement(&s.position)?.map(|frame| Surface::Sphere {
                    frame,
                    radius: s.radius * mm,
                }))
            }
            // Measured on its outer sheet; an inner-sheet (spindle) face is left unresolved
            // (`off_selected_sheet`, #613).
            SurfaceKind::Toroidal(t) => {
                Ok(self.placement(&t.position)?.map(|frame| Surface::Torus {
                    frame,
                    major: t.major_radius * mm,
                    minor: t.minor_radius * mm,
                }))
            }
            // Every B-spline form, rational ones included (written as complex entities), is
            // one GeomAbs_BSplineSurface to OpenCascade.
            SurfaceKind::BSpline(_)
            | SurfaceKind::BSplineWithKnots(_)
            | SurfaceKind::QuasiUniform(_)
            | SurfaceKind::Uniform(_)
            | SurfaceKind::Other("RATIONAL_B_SPLINE_SURFACE" | "COMPLEX") => {
                self.freeform(face, "BSPLINE")
            }
            SurfaceKind::Bezier(_) => self.freeform(face, "BEZIER"),
            SurfaceKind::LinearExtrusion(_) => self.freeform(face, "EXTRUSION"),
            SurfaceKind::Revolution(_) => self.freeform(face, "REVOLUTION"),
            // The same torus, on its outer sheet (major + minor·cos v ≥ 0). An inner-sheet face,
            // or `select_outer` false, is left unresolved (`off_selected_sheet`, once the face's
            // edges are read).
            SurfaceKind::DegenerateToroidal(t) => {
                Ok(self.placement(&t.position)?.map(|frame| Surface::Torus {
                    frame,
                    major: t.major_radius * mm,
                    minor: t.minor_radius * mm,
                }))
            }
            SurfaceKind::Offset(o) => Ok(self.offset_surface(face, o, heights)),
            _ => self.freeform(face, "OTHER"),
        }
    }

    /// The point of a `VERTEX_LOOP` bound, if that is what this bound is.
    fn vertex_loop(&self, bound: &step_io::scene::Bound<'_>) -> Option<V3> {
        let r = match bound.key() {
            m::EntityKey::FaceBound(i) => &self.model.get(m::FaceBoundId(i.0))?.bound,
            m::EntityKey::FaceOuterBound(i) => &self.model.get(m::FaceOuterBoundId(i.0))?.bound,
            _ => return None,
        };
        let m::LoopRef::VertexLoop(id) = r else {
            return None;
        };
        let m::VertexRef::VertexPoint(v) = &self.model.get(m::VertexLoopId(id.0))?.loop_vertex
        else {
            return None;
        };
        let m::PointRef::CartesianPoint(c) =
            &self.model.get(m::VertexPointId(v.0))?.vertex_geometry
        else {
            return None;
        };
        self.any_point(&m::CartesianPointRef::CartesianPoint(*c))
    }

    /// The pcurves the file gives for this face's edges, by edge index, in the surface's
    /// parameter units (lengths scaled to millimetres, angles to radians).
    fn pcurves(
        &self,
        face: &StepFace<'_>,
        surface: &Surface,
        edge_index: &HashMap<m::EntityKey, usize>,
        edges: &[Edge],
    ) -> (Vec<(usize, Pcurve)>, Vec<Option<PcurveSpline>>) {
        let basis = face.surface().key();
        let (su, sv) = match surface {
            Surface::Plane { .. } => (self.to_mm, self.to_mm),
            Surface::Cylinder { .. } => (self.to_rad, self.to_mm),
            // STEP's cone v is axial height; OpenCascade's runs along the slant.
            Surface::Cone { semi_angle, .. } => (self.to_rad, self.to_mm / semi_angle.cos()),
            Surface::Sphere { .. } | Surface::Torus { .. } => (self.to_rad, self.to_rad),
            Surface::Freeform { .. } | Surface::Offset(_) | Surface::Other { .. } => {
                return (Vec::new(), Vec::new());
            }
        };
        let scale = |(u, v): (f64, f64)| (u * su, v * sv);
        let mut out = Vec::new();
        // Per pcurve held, its B-spline form when it is one (for writing it back).
        let mut splines = Vec::new();
        for bound in face.bounds() {
            for edge in bound.edges() {
                let Some(&index) = edge_index.get(&edge.key()) else {
                    continue;
                };
                let vertex = |v: Option<step_io::scene::Vertex<'_>>| {
                    v.and_then(|v| v.point())
                        .map(|p| self.place_point(geom::scale(p.xyz(), self.to_mm)))
                };
                let (Some(a), Some(b)) = (vertex(edge.start()), vertex(edge.end())) else {
                    continue;
                };
                let associated = match &raw_edge_curve(self.model, &edge) {
                    m::CurveRef::SurfaceCurve(i) => {
                        &self
                            .model
                            .resolved(m::SurfaceCurveId(i.0))
                            .associated_geometry
                    }
                    m::CurveRef::SeamCurve(i) => {
                        &self.model.resolved(m::SeamCurveId(i.0)).associated_geometry
                    }
                    _ => continue,
                };
                for g in associated {
                    let m::PcurveOrSurfaceRef::Pcurve(p) = g else {
                        continue;
                    };
                    let pcurve = self.model.resolved(m::PcurveId(p.0));
                    if pcurve.basis_surface.entity_key() != basis {
                        continue;
                    }
                    let m::DefinitionalRepresentationRef::DefinitionalRepresentation(d) =
                        &pcurve.reference_to_curve
                    else {
                        continue;
                    };
                    for item in &self
                        .model
                        .resolved(m::DefinitionalRepresentationId(d.0))
                        .items
                    {
                        if let Some((point, dir)) = self.line_2d(item) {
                            let dir = (dir.0 * su, dir.1 * sv);
                            out.push((
                                index,
                                Pcurve::Line {
                                    point: scale(point),
                                    dir,
                                },
                            ));
                            splines.push(None);
                        } else if let Some(points) = self.bspline_poles_2d(item) {
                            let points: Vec<(f64, f64)> = points.into_iter().map(scale).collect();
                            // OpenCascade boxes the pcurve trimmed to the edge. A clamped curve's
                            // end poles are its end points, so the polygon stands for the edge
                            // only when they land on the edge's vertices.
                            let length: f64 = edges[index]
                                .samples
                                .windows(2)
                                .map(|w| geom::dist(w[0], w[1]))
                                .sum();
                            if spans_edge(surface, &points, (a, b), length) {
                                out.push((index, Pcurve::Poles(points)));
                                splines.push(self.bspline_form_2d(item));
                            }
                        }
                    }
                }
            }
        }
        (out, splines)
    }

    /// A 2D B-spline's degree, knots and weights (its poles are [`Self::bspline_poles_2d`]).
    fn bspline_form_2d(&self, item: &m::RepresentationItemRef) -> Option<PcurveSpline> {
        let (degree, multiplicities, knots, weights) = match item {
            m::RepresentationItemRef::BSplineCurveWithKnots(i) => {
                let c = self.model.get(m::BSplineCurveWithKnotsId(i.0))?;
                (c.degree, &c.knot_multiplicities, &c.knots, None)
            }
            m::RepresentationItemRef::Complex(c) => {
                let parts = &self.model.get(m::ComplexEntityId(c.0))?.parts;
                let degree = parts.iter().find_map(|p| match p {
                    m::PartialEntity::BSplineCurve { degree, .. } => Some(*degree),
                    _ => None,
                })?;
                let (mults, knots) = parts.iter().find_map(|p| match p {
                    m::PartialEntity::BSplineCurveWithKnots {
                        knot_multiplicities,
                        knots,
                        ..
                    } => Some((knot_multiplicities, knots)),
                    _ => None,
                })?;
                let weights = parts.iter().find_map(|p| match p {
                    m::PartialEntity::RationalBSplineCurve { weights_data } => {
                        Some(weights_data.clone())
                    }
                    _ => None,
                });
                (degree, mults, knots, weights)
            }
            _ => return None,
        };
        Some(PcurveSpline {
            degree: usize::try_from(degree).ok()?,
            multiplicities: multiplicities
                .iter()
                .map(|&m| usize::try_from(m).ok())
                .collect::<Option<_>>()?,
            knots: knots.clone(),
            weights,
        })
    }

    /// A (rational) B-spline curve written as a STEP complex entity — `B_SPLINE_CURVE` +
    /// `B_SPLINE_CURVE_WITH_KNOTS` (+ `RATIONAL_B_SPLINE_CURVE`) — in NURBS form.
    fn complex_bspline(&self, parts: &[m::PartialEntity]) -> Option<Curve> {
        let (degree, refs) = parts.iter().find_map(|p| match p {
            m::PartialEntity::BSplineCurve {
                degree,
                control_points_list,
                ..
            } => Some((*degree, control_points_list)),
            _ => None,
        })?;
        let (mults, values) = parts.iter().find_map(|p| match p {
            m::PartialEntity::BSplineCurveWithKnots {
                knot_multiplicities,
                knots,
                ..
            } => Some((knot_multiplicities, knots)),
            _ => None,
        })?;
        let points: Vec<V3> = refs.iter().map(|r| self.point(r)).collect::<Option<_>>()?;
        let weights = parts
            .iter()
            .find_map(|p| match p {
                m::PartialEntity::RationalBSplineCurve { weights_data } => {
                    Some(weights_data.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| vec![1.0; points.len()]);
        let knots = expanded_knots(points.len(), values, mults)?;
        NurbsCurve::new(usize::try_from(degree).ok()?, points, weights, knots)?
            .whole()
            .map(Curve::Nurbs)
    }

    /// A 2D `LINE`'s point and direction, unscaled.
    fn line_2d(&self, item: &m::RepresentationItemRef) -> Option<((f64, f64), (f64, f64))> {
        let m::RepresentationItemRef::Line(i) = item else {
            return None;
        };
        let line = self.model.get(m::LineId(i.0))?;
        let m::CartesianPointRef::CartesianPoint(p) = &line.pnt else {
            return None;
        };
        let c = &self.model.get(m::CartesianPointId(p.0))?.coordinates;
        let m::VectorRef::Vector(v) = &line.dir else {
            return None;
        };
        let m::DirectionRef::Direction(d) = &self.model.get(m::VectorId(v.0))?.orientation else {
            return None;
        };
        let r = &self.model.get(m::DirectionId(d.0))?.direction_ratios;
        Some(((*c.first()?, *c.get(1)?), (*r.first()?, *r.get(1)?)))
    }

    fn bspline_poles_2d(&self, item: &m::RepresentationItemRef) -> Option<Vec<(f64, f64)>> {
        let refs = match item {
            m::RepresentationItemRef::BSplineCurveWithKnots(i) => {
                &self
                    .model
                    .get(m::BSplineCurveWithKnotsId(i.0))?
                    .control_points_list
            }
            m::RepresentationItemRef::Complex(c) => self
                .model
                .get(m::ComplexEntityId(c.0))?
                .parts
                .iter()
                .find_map(|part| match part {
                    m::PartialEntity::BSplineCurve {
                        control_points_list,
                        ..
                    } => Some(control_points_list),
                    _ => None,
                })?,
            _ => return None,
        };
        refs.iter()
            .map(|r| {
                let m::CartesianPointRef::CartesianPoint(i) = r else {
                    return None;
                };
                let c = &self.model.get(m::CartesianPointId(i.0))?.coordinates;
                Some((*c.first()?, *c.get(1)?))
            })
            .collect()
    }

    // A closed rim can have just one vertex, anywhere between its height
    // extremes. Cover the whole trim, including the sag between samples.
    fn offset_heights(
        &self,
        face: &StepFace<'_>,
        loops: &[Loop],
        edges: &[Edge],
    ) -> Option<(f64, f64)> {
        let basis = face.surface().basis_surface()?;
        let SurfaceKind::LinearExtrusion(s) = basis.kind() else {
            return None;
        };
        let Curve::Ellipse { frame, .. } = self.curve(&s.swept_curve)? else {
            return None;
        };
        let z = geom::unit(self.place_direction(self.raw_vector(&s.extrusion_axis)?.0))?;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &(e, _) in loops.iter().flat_map(|lp| &lp.edges) {
            for &p in &edges[e].samples {
                let h = geom::dot(geom::sub(p, frame.origin), z);
                if !h.is_finite() {
                    return None;
                }
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        let margin = crate::sampling::CHORD_TOLERANCE;
        (lo < hi).then_some((lo - margin, hi + margin))
    }

    fn offset_surface(
        &self,
        face: &StepFace<'_>,
        o: &m::OffsetSurface,
        heights: Option<(f64, f64)>,
    ) -> Option<Surface> {
        let d = o.distance * self.to_mm;
        if !geom::usable(d) || !matches!(o.self_intersect, m::Logical::False) {
            return None;
        }
        let basis = face.surface().basis_surface()?;
        let surface = match basis.kind() {
            SurfaceKind::LinearExtrusion(s) => self.ellipse_extrusion(heights?, s, d)?,
            SurfaceKind::Revolution(s) if !self.sound_profile(&s.swept_curve) => return None,
            SurfaceKind::Revolution(_)
            | SurfaceKind::BSplineWithKnots(_)
            | SurfaceKind::Bezier(_)
            | SurfaceKind::Uniform(_)
            | SurfaceKind::QuasiUniform(_)
            | SurfaceKind::Other("COMPLEX") => {
                let net = self.placed_net(basis.to_nurbs()?)?;
                net.regular_offset(d, matches!(basis.kind(), SurfaceKind::Revolution(_)))?;
                net
            }
            _ => return None,
        };
        Some(Surface::Offset(Box::new(crate::nurbs::OffsetSurface::new(
            surface, d,
        ))))
    }

    // An unbounded extrusion has no standalone step-io patch. The profile
    // has four exact rational quadrants. Its parallel curve generally doesn't.
    fn ellipse_extrusion(
        &self,
        (lo, hi): (f64, f64),
        s: &m::SurfaceOfLinearExtrusion,
        d: f64,
    ) -> Option<NurbsSurface> {
        let Curve::Ellipse {
            frame,
            major,
            minor,
        } = self.curve(&s.swept_curve)?
        else {
            return None;
        };
        let (axis, magnitude) = self.raw_vector(&s.extrusion_axis)?;
        let z = geom::unit(self.place_direction(axis))?;
        let sense = geom::dot(z, frame.z);
        // Only right cylinders. Growing is regular even past the smallest
        // radius of curvature. Shrinking first folds at a major-axis tip.
        if !(magnitude > 0.
            && major >= minor
            && minor > 0.
            && geom::norm(geom::cross(z, frame.z)) < 1e-12
            && -d * sense < minor * minor / major * (1. - 1e-12))
        {
            return None;
        }
        let x = [1., 1., 0., -1., -1., -1., 0., 1., 1.];
        let y = [0., 1., 1., 1., 0., -1., -1., -1., 0.];
        let points = x
            .into_iter()
            .zip(y)
            .map(|(x, y)| {
                let p = frame.to_world([x * major, y * minor, 0.]);
                [lo, hi].map(|h| geom::add(p, geom::scale(z, h))).to_vec()
            })
            .collect();
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let weights = [1., w, 1., w, 1., w, 1., w, 1.]
            .map(|w| vec![w; 2])
            .to_vec();
        NurbsSurface::new(
            2,
            1,
            points,
            weights,
            vec![0., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 4.],
            vec![lo, lo, hi, hi],
        )
    }

    /// Coincident endpoints alone do not prove the seam is the swept curve.
    fn meridian_frame(&self, profile: &m::CurveRef, seam: &StepEdge<'_>) -> Option<Frame> {
        use step_io::scene::CurveKind;

        let mut curve = seam.curve();
        while let Some(basis) = curve.curve_3d() {
            curve = basis;
        }
        let same = |a: f64, b: f64| a > 0. && a == b;
        let (profile, edge) = match (profile, curve.kind()) {
            (m::CurveRef::Hyperbola(i), CurveKind::Hyperbola(e)) => {
                let h = self.model.get(m::HyperbolaId(i.0))?;
                if !same(h.semi_axis, e.semi_axis) || !same(h.semi_imag_axis, e.semi_imag_axis) {
                    return None;
                }
                (&h.position, &e.position)
            }
            (m::CurveRef::Parabola(i), CurveKind::Parabola(e)) => {
                let p = self.model.get(m::ParabolaId(i.0))?;
                if !same(p.focal_dist, e.focal_dist) {
                    return None;
                }
                (&p.position, &e.position)
            }
            (m::CurveRef::Ellipse(i), CurveKind::Ellipse(e)) => {
                let p = self.model.get(m::EllipseId(i.0))?;
                if !same(p.semi_axis_1, e.semi_axis_1) || !same(p.semi_axis_2, e.semi_axis_2) {
                    return None;
                }
                (&p.position, &e.position)
            }
            _ => return None,
        };
        let frame = |p: &m::Axis2PlacementRef| {
            let m::Axis2PlacementRef::Axis2Placement3d(id) = p else {
                return None;
            };
            self.frame3(*id)
        };
        let f = frame(profile)?;
        (f == frame(edge)?).then_some(f)
    }

    /// A full turn bounded by a meridian used both ways and a closed rim at
    /// each non-pole end. The edge, unlike the whole swept curve, has a finite
    /// exact NURBS form and selects just one half of a pole-to-pole ellipse.
    fn conic_meridian(
        &self,
        face: &StepFace<'_>,
        s: &m::SurfaceOfRevolution,
    ) -> Option<(step_io::scene::NurbsCurve, V3, V3)> {
        use geom::{cross, dist, norm, sub};

        let mut bounds = face.bounds();
        let edges: Vec<_> = bounds.next()?.oriented_edges().take(5).collect();
        if bounds.next().is_some() || edges.len() > 4 {
            return None;
        }
        let mut meridians = edges
            .iter()
            .filter(|(e, _)| e.start().map(|v| v.key()) != e.end().map(|v| v.key()));
        let (seam, sense) = meridians.next()?;
        let (back, reverse) = meridians.next()?;
        if seam.key() != back.key() || sense == reverse || meridians.next().is_some() {
            return None;
        }
        let (a, b) = (seam.start()?, seam.end()?);
        let ellipse = matches!(s.swept_curve, m::CurveRef::Ellipse(_));
        let parabola = matches!(s.swept_curve, m::CurveRef::Parabola(_));
        let raw = Reader {
            placement: IDENTITY,
            to_mm: 1.0,
            ..*self
        };
        let f = raw.meridian_frame(&s.swept_curve, seam)?;
        let m::Axis1PlacementRef::Axis1Placement(i) = &s.axis_position else {
            return None;
        };
        let axis = self.model.get(m::Axis1PlacementId(i.0))?;
        let origin = self.raw_point(&axis.location)?;
        let z = match &axis.axis {
            Some(d) => self.raw_direction(d)?,
            None => [0., 0., 1.],
        };
        let keys = [a.key(), b.key()];
        let (a, b) = (a.point()?.xyz(), b.point()?.xyz());
        let tol = 1e-11 * dist(a, b);
        let radial = |p| norm(cross(sub(p, origin), z));
        let mut rims = [false; 2];
        for (edge, _) in &edges {
            if edge.key() == seam.key() {
                continue;
            }
            let key = edge.start()?.key();
            let i = keys.iter().position(|&k| k == key)?;
            if rims[i] {
                return None;
            }
            let p = [a, b][i];
            let r = raw_edge_curve(self.model, edge);
            if let Some(Curve::Circle { frame, radius }) = raw.curve(&r) {
                if norm(cross(frame.z, z)) > 1e-12
                    || radial(frame.origin) > tol
                    || geom::dot(sub(p, frame.origin), z).abs() > tol
                    || (radius - radial(p)).abs() > tol
                {
                    return None;
                }
            } else if !parabola || !self.parabola_rim(face, &r, f.to_local(p)[1], tol)? {
                return None;
            }
            rims[i] = true;
        }
        if radial(f.origin) > tol || rims != [radial(a) > tol, radial(b) > tol] {
            return None;
        }
        // About local x both signs of y sweep the same sheet. About y
        // the positive hyperbola branch never crosses the axis.
        if norm(cross(f.x, z)) <= 1e-12 {
            if !ellipse && f.to_local(a)[1] * f.to_local(b)[1] < 0.0 {
                return None;
            }
        } else if norm(cross(f.y, z)) > 1e-12 || parabola {
            return None;
        }
        let mut arc = seam.to_nurbs()?;
        if dist(*arc.control_points.first()?, a) > tol || dist(*arc.control_points.last()?, b) > tol
        {
            return None;
        }
        if !seam.same_sense() {
            arc.control_points.reverse();
            arc.weights.reverse();
        }
        let lo = f.to_local(*arc.control_points.first()?)[1];
        let hi = f.to_local(*arc.control_points.last()?)[1];
        if !ellipse && lo >= hi {
            return None;
        }
        if parabola {
            if arc.degree != 2 || arc.control_points.len() != 3 {
                return None;
            }
            arc.knots = vec![lo, lo, lo, hi, hi, hi];
        }
        Some((arc, origin, z))
    }

    /// A closed spline alone does not prove a rim. OpenCascade also gives
    /// its pcurve on the paraboloid, a full turn at constant ordinate.
    fn parabola_rim(&self, face: &StepFace<'_>, r: &m::CurveRef, v: f64, tol: f64) -> Option<bool> {
        let m::CurveRef::SurfaceCurve(i) = r else {
            return None;
        };
        let curve = self.model.get(m::SurfaceCurveId(i.0))?;
        for g in &curve.associated_geometry {
            let m::PcurveOrSurfaceRef::Pcurve(i) = g else {
                continue;
            };
            let pc = self.model.get(m::PcurveId(i.0))?;
            if pc.basis_surface.entity_key() != face.surface().key() {
                continue;
            }
            let m::DefinitionalRepresentationRef::DefinitionalRepresentation(d) =
                &pc.reference_to_curve
            else {
                return None;
            };
            let def = self.model.get(m::DefinitionalRepresentationId(d.0))?;
            let [item] = def.items.as_slice() else {
                return None;
            };
            let poles = self.bspline_poles_2d(item)?;
            let span = poles.last()?.0 - poles.first()?.0;
            return Some(
                (span.abs() * self.to_rad - std::f64::consts::TAU).abs() < 1e-11
                    && poles.iter().all(|&(_, y)| (y - v).abs() <= tol)
                    && poles.windows(2).all(|w| (w[1].0 - w[0].0) * span >= 0.),
            );
        }
        None
    }

    fn conic_revolution(
        &self,
        face: &StepFace<'_>,
        s: &m::SurfaceOfRevolution,
    ) -> Option<step_io::scene::NurbsSurface> {
        use geom::{add, cross, dot, scale, sub};

        // Distinct meridians (e.g. a partial spheroid) still need the original
        // parameter domain. Only a lone doubled seam denotes the whole spheroid.
        if matches!(s.swept_curve, m::CurveRef::Ellipse(_)) {
            let edges: Vec<_> = face.bounds().next()?.edges().take(3).collect();
            if !matches!(&edges[..], [a, b] if a.key() == b.key()) {
                return face.to_nurbs();
            }
        }
        let (arc, origin, z) = self.conic_meridian(face, s)?;

        // Tensor product with four rational quarter circles. Odd rows are
        // intersections of neighbouring tangents, at unchanged axial height.
        let mut control_points = vec![Vec::new(); 9];
        for p in arc.control_points {
            let d = sub(p, origin);
            let centre = add(origin, scale(z, dot(d, z)));
            let x = sub(p, centre);
            let y = cross(z, x);
            let quarters = [x, y, scale(x, -1.), scale(y, -1.), x];
            for (i, pair) in quarters.windows(2).enumerate() {
                control_points[2 * i].push(add(centre, pair[0]));
                control_points[2 * i + 1].push(add(centre, add(pair[0], pair[1])));
            }
            control_points[8].push(add(centre, x));
        }
        let weights = (0..9)
            .map(|i| {
                let w = if i % 2 == 0 {
                    1.0
                } else {
                    std::f64::consts::FRAC_1_SQRT_2
                };
                arc.weights.iter().map(|v| v * w).collect()
            })
            .collect();
        Some(step_io::scene::NurbsSurface {
            degree_u: 2,
            degree_v: arc.degree,
            control_points,
            weights,
            knots_u: vec![0., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 4.],
            knots_v: arc.knots,
        })
    }

    /// The patch of an extruded parabola or hyperbola that covers a face, exactly. The conic
    /// has no end, so the face's edges say how much of it to take: the hulls of their poles,
    /// carried back along the extrusion to the conic's plane.
    fn conic_extrusion(
        &self,
        face: &StepFace<'_>,
        s: &m::SurfaceOfLinearExtrusion,
    ) -> Option<step_io::scene::NurbsSurface> {
        use geom::{add, dot, scale, sub};

        let raw = Reader {
            placement: IDENTITY,
            to_mm: 1.0,
            ..*self
        };
        let position = match &s.swept_curve {
            m::CurveRef::Parabola(i) => &self.model.get(m::ParabolaId(i.0))?.position,
            m::CurveRef::Hyperbola(i) => &self.model.get(m::HyperbolaId(i.0))?.position,
            _ => return None,
        };
        let m::Axis2PlacementRef::Axis2Placement3d(at) = position else {
            return None;
        };
        let f = raw.frame3(*at)?;
        let (ratios, magnitude) = raw.raw_vector(&s.extrusion_axis)?;
        let along = geom::unit(ratios)?;
        // How fast the extrusion leaves the conic's plane. In the plane there is no surface.
        let rise = dot(along, f.z);
        if rise.abs() < 1e-9 || magnitude.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return None;
        }
        let (mut ordinates, mut heights) = ([f64::INFINITY, f64::NEG_INFINITY], [0.0; 2]);
        for edge in face.bounds().flat_map(|b| b.edges().collect::<Vec<_>>()) {
            let hull = edge.to_nurbs()?;
            if hull.weights.iter().any(|w| w.is_nan() || *w <= 0.0) {
                return None;
            }
            for &p in &hull.control_points {
                let h = dot(sub(p, f.origin), f.z) / rise;
                let y = f.to_local(sub(p, scale(along, h)))[1];
                if !(h.is_finite() && y.is_finite()) {
                    return None;
                }
                if ordinates[0] == f64::INFINITY {
                    heights = [h, h];
                }
                ordinates = [ordinates[0].min(y), ordinates[1].max(y)];
                heights = [heights[0].min(h), heights[1].max(h)];
            }
        }
        let ([lo, hi], [low, high]) = (ordinates, heights);
        if lo >= hi || low >= high {
            return None;
        }
        // Both conics are graphs over their local y, so the ends follow from it. The parabola
        // keeps ISO 10303-42's own parameter, y / 2F, in which it is a polynomial.
        let (arc, knots) = match &s.swept_curve {
            m::CurveRef::Parabola(i) => {
                let focal = self.model.get(m::ParabolaId(i.0))?.focal_dist;
                let on = |y: f64| f.to_world([y * y / (4.0 * focal), y, 0.0]);
                let conic = geom::Conic::Parabola {
                    frame: f,
                    focal_dist: focal,
                };
                (
                    conic.arc(on(lo), on(hi))?,
                    [lo, hi].map(|y| y / (2.0 * focal)),
                )
            }
            m::CurveRef::Hyperbola(i) => {
                let h = self.model.get(m::HyperbolaId(i.0))?;
                let (major, minor) = (h.semi_axis, h.semi_imag_axis);
                let on = |y: f64| f.to_world([major * (y / minor).hypot(1.0), y, 0.0]);
                let conic = geom::Conic::Hyperbola(geom::Hyperbola {
                    frame: f,
                    major,
                    minor,
                });
                (conic.arc(on(lo), on(hi))?, [0.0, 1.0])
            }
            _ => return None,
        };
        let Curve::Nurbs(arc) = arc else {
            return None;
        };
        let ends = [low, high].map(|h| scale(along, h));
        Some(step_io::scene::NurbsSurface {
            degree_u: 2,
            degree_v: 1,
            control_points: arc
                .control_points()
                .iter()
                .map(|p| ends.iter().map(|e| add(*p, *e)).collect())
                .collect(),
            weights: arc.weights().iter().map(|w| vec![*w; 2]).collect(),
            knots_u: [[knots[0]; 3], [knots[1]; 3]].concat(),
            knots_v: [[low / magnitude; 2], [high / magnitude; 2]].concat(),
        })
    }

    fn freeform(
        &self,
        face: &StepFace<'_>,
        kind: &'static str,
    ) -> Result<Option<Surface>, StepError> {
        if let SurfaceKind::Revolution(s) = face.surface().kind()
            && !matches!(s.axis_position, m::Axis1PlacementRef::Axis1Placement(_))
        {
            return Err(StepError::Incomplete(
                "complex AXIS1_PLACEMENT is not supported".into(),
            ));
        }
        let nurbs = match face.surface().kind() {
            SurfaceKind::Revolution(m::SurfaceOfRevolution { swept_curve, .. })
            | SurfaceKind::LinearExtrusion(m::SurfaceOfLinearExtrusion { swept_curve, .. })
                if !self.sound_profile(swept_curve) =>
            {
                None
            }
            SurfaceKind::Revolution(m::SurfaceOfRevolution {
                axis_position: m::Axis1PlacementRef::Axis1Placement(i),
                ..
            }) if self
                .model
                .get(m::Axis1PlacementId(i.0))
                .is_some_and(|axis| self.point(&axis.location).is_none()) =>
            {
                None
            }
            SurfaceKind::Revolution(s)
                if matches!(
                    s.swept_curve,
                    m::CurveRef::Hyperbola(_) | m::CurveRef::Parabola(_) | m::CurveRef::Ellipse(_)
                ) =>
            {
                self.conic_revolution(face, s)
            }
            SurfaceKind::LinearExtrusion(s)
                if matches!(
                    s.swept_curve,
                    m::CurveRef::Hyperbola(_) | m::CurveRef::Parabola(_)
                ) =>
            {
                self.conic_extrusion(face, s)
            }
            _ => face.to_nurbs(),
        };
        let Some(mut n) = nurbs else {
            return Ok(None);
        };
        // An unbounded radial LINE has two preimages for every radius. step-io's
        // conservative cover includes both, folding the disk over itself at the
        // axis. Inversion can then change sheets, preserving |Su × Sv| but reversing
        // the signed normal used by mass properties. Keep the half-line containing
        // the profile's origin (the forward half when the origin is on the axis),
        // retaining the profile's direction and a single cover of the disk.
        if let SurfaceKind::Revolution(s) = face.surface().kind()
            && let m::CurveRef::Line(i) = &s.swept_curve
        {
            // Work in file coordinates: deciding which sheet to retain must not
            // depend on cancellation after a large instance translation.
            let point = |r: &m::CartesianPointRef| {
                let m::CartesianPointRef::CartesianPoint(i) = r else {
                    return None;
                };
                let p = &self.model.get(m::CartesianPointId(i.0))?.coordinates;
                Some([0, 1, 2].map(|k| p.get(k).copied().unwrap_or(0.0)))
            };
            let Some(line) = self.model.get(m::LineId(i.0)) else {
                return Ok(None);
            };
            let Some(base) = point(&line.pnt) else {
                return Ok(None);
            };
            let m::VectorRef::Vector(i) = &line.dir else {
                return Ok(None);
            };
            let Some(dir) = self
                .model
                .get(m::VectorId(i.0))
                .and_then(|v| self.raw_direction(&v.orientation))
            else {
                return Ok(None);
            };
            let m::Axis1PlacementRef::Axis1Placement(i) = &s.axis_position else {
                return Err(StepError::Incomplete(
                    "complex AXIS1_PLACEMENT is not supported".into(),
                ));
            };
            let Some(axis) = self.model.get(m::Axis1PlacementId(i.0)) else {
                return Ok(None);
            };
            let Some(origin) = point(&axis.location) else {
                return Ok(None);
            };
            let z = match &axis.axis {
                Some(a) => match self.raw_direction(a) {
                    Some(d) => d,
                    None => return Ok(None),
                },
                None => [0.0, 0.0, 1.0],
            };
            let delta = geom::sub(base, origin);
            let radial = geom::sub(delta, geom::scale(z, geom::dot(delta, z)));
            let along = geom::dot(radial, dir);
            if geom::dot(dir, z).abs() <= 1e-12
                && geom::norm(geom::sub(radial, geom::scale(dir, along)))
                    <= 1e-12 * geom::norm(delta).max(1.0)
            {
                // This correction requires a linear, two-pole profile. Refuse an
                // unexpected dependency conversion instead of indexing or changing
                // a higher-degree surface as though it were a line segment.
                if n.degree_v != 1 || n.control_points.iter().any(|row| row.len() != 2) {
                    return Ok(None);
                }
                let centre = geom::add(origin, geom::scale(z, geom::dot(delta, z)));
                // Every rotated row meets the axis at the same profile parameter.
                let Some(first) = n.control_points.first() else {
                    return Ok(None);
                };
                let (a, b) = (first[0], first[1]);
                let ab = geom::sub(b, a);
                let t = geom::dot(geom::sub(centre, a), ab) / geom::dot(ab, ab);
                // An origin on the axis can acquire either sign through cancellation.
                // Within 1e-12 of the profile cover's length it is on the axis: retain
                // the forward half. A resolved far-side origin still retains its half.
                let backward = along < -1e-12 * geom::norm(ab);
                for row in &mut n.control_points {
                    let at_axis = geom::add(row[0], geom::scale(geom::sub(row[1], row[0]), t));
                    row[usize::from(backward)] = at_axis;
                }
            }
        }
        Ok(self.placed_net(n).map(|surface| Surface::Freeform {
            kind,
            surface: Box::new(surface),
        }))
    }

    fn placed_net(&self, n: step_io::scene::NurbsSurface) -> Option<NurbsSurface> {
        let place = |row: &Vec<[f64; 3]>| -> Vec<V3> {
            row.iter()
                .map(|p| self.place_point(geom::scale(*p, self.to_mm)))
                .collect()
        };
        NurbsSurface::new(
            n.degree_u,
            n.degree_v,
            n.control_points.iter().map(place).collect(),
            n.weights,
            n.knots_u,
            n.knots_v,
        )?
        .whole()
    }

    // Retain a LINE's original direction ratios and placement: normalising before rotating
    // loses bits compared with normalising the rotated ratios (the STEP reader's convention).
    fn line_direction(&self, curve: &m::CurveRef) -> Option<V3> {
        match curve {
            m::CurveRef::Line(i) => {
                let m::VectorRef::Vector(v) = &self.model.get(m::LineId(i.0))?.dir else {
                    return None;
                };
                let m::DirectionRef::Direction(d) = &self.model.get(m::VectorId(v.0))?.orientation
                else {
                    return None;
                };
                let ratios = &self.model.get(m::DirectionId(d.0))?.direction_ratios;
                Some([0, 1, 2].map(|i| ratios.get(i).copied().unwrap_or(0.0)))
            }
            m::CurveRef::SurfaceCurve(i) => {
                self.line_direction(&self.model.get(m::SurfaceCurveId(i.0))?.curve_3d)
            }
            m::CurveRef::SeamCurve(i) => {
                self.line_direction(&self.model.get(m::SeamCurveId(i.0))?.curve_3d)
            }
            _ => None,
        }
    }

    /// The exact 3D curve under a curve reference, looking through surface/seam curves.
    fn curve(&self, r: &m::CurveRef) -> Option<Curve> {
        match r {
            m::CurveRef::Line(i) => {
                let l = self.model.get(m::LineId(i.0))?;
                let origin = self.point(&l.pnt)?;
                let m::VectorRef::Vector(v) = &l.dir else {
                    return None;
                };
                let v = self.model.get(m::VectorId(v.0))?;
                let dir = self.direction(&v.orientation)?;
                Some(Curve::Line { origin, dir })
            }
            m::CurveRef::Circle(i) => {
                let c = self.model.get(m::CircleId(i.0))?;
                let m::Axis2PlacementRef::Axis2Placement3d(p) = &c.position else {
                    return None;
                };
                Some(Curve::Circle {
                    frame: self.frame3(*p)?,
                    radius: self.size(c.radius)?,
                })
            }
            m::CurveRef::Ellipse(i) => {
                let e = self.model.get(m::EllipseId(i.0))?;
                let m::Axis2PlacementRef::Axis2Placement3d(p) = &e.position else {
                    return None;
                };
                Some(Curve::Ellipse {
                    frame: self.frame3(*p)?,
                    major: self.size(e.semi_axis_1)?,
                    minor: self.size(e.semi_axis_2)?,
                })
            }
            m::CurveRef::Complex(c) => {
                self.complex_bspline(&self.model.get(m::ComplexEntityId(c.0))?.parts)
            }
            m::CurveRef::SurfaceCurve(i) => {
                self.curve(&self.model.get(m::SurfaceCurveId(i.0))?.curve_3d)
            }
            m::CurveRef::SeamCurve(i) => self.curve(&self.model.get(m::SeamCurveId(i.0))?.curve_3d),
            _ => None,
        }
    }

    /// Use step-io's typed conic, unwrapping its 3D surface-curve containers. Keep the
    /// established hyperbola endpoint inversion/pole arithmetic for byte-identical results.
    fn conic(&self, edge: &StepEdge<'_>) -> Option<geom::Conic> {
        let mut curve = edge.curve();
        while let Some(basis) = curve.curve_3d() {
            curve = basis;
        }
        match curve.kind() {
            step_io::scene::CurveKind::Hyperbola(h) => {
                let m::Axis2PlacementRef::Axis2Placement3d(p) = &h.position else {
                    return None;
                };
                let frame = self.frame3(*p)?;
                let (major, minor) = (h.semi_axis * self.to_mm, h.semi_imag_axis * self.to_mm);
                (major > 0.0 && minor > 0.0).then_some(geom::Conic::Hyperbola(geom::Hyperbola {
                    frame,
                    major,
                    minor,
                }))
            }
            step_io::scene::CurveKind::Parabola(p) => {
                let m::Axis2PlacementRef::Axis2Placement3d(at) = &p.position else {
                    return None;
                };
                let focal_dist = p.focal_dist * self.to_mm;
                (focal_dist > 0.0).then_some(geom::Conic::Parabola {
                    frame: self.frame3(*at)?,
                    focal_dist,
                })
            }
            _ => None,
        }
    }

    /// Whether a circle, ellipse, hyperbola or parabola has only lengths and a place that can be
    /// calculated with ([`geom::usable`]); `None` for any other curve.
    fn sound_conic(&self, curve: &m::CurveRef) -> Option<bool> {
        let model = self.model;
        let (position, lengths) = match curve {
            m::CurveRef::Circle(i) => {
                let c = model.get(m::CircleId(i.0))?;
                (&c.position, [c.radius, c.radius])
            }
            m::CurveRef::Ellipse(i) => {
                let e = model.get(m::EllipseId(i.0))?;
                (&e.position, [e.semi_axis_1, e.semi_axis_2])
            }
            m::CurveRef::Hyperbola(i) => {
                let h = model.get(m::HyperbolaId(i.0))?;
                (&h.position, [h.semi_axis, h.semi_imag_axis])
            }
            m::CurveRef::Parabola(i) => {
                let p = model.get(m::ParabolaId(i.0))?;
                (&p.position, [p.focal_dist, p.focal_dist])
            }
            _ => return None,
        };
        let placed = match position {
            m::Axis2PlacementRef::Axis2Placement3d(i) => {
                let at = model.get(m::Axis2Placement3dId(i.0))?;
                self.point(&at.location).is_some()
            }
            _ => true,
        };
        Some(placed && lengths.iter().all(|&x| self.size(x).is_some()))
    }

    /// Whether a surface's profile is sound ([`Self::sound_curve`]). A profile that is a line has
    /// no end of its own: it is cut where the face's edges lie, measured from the line's point.
    fn sound_profile(&self, curve: &m::CurveRef) -> bool {
        if let m::CurveRef::Line(i) = curve
            && let Some(line) = self.model.get(m::LineId(i.0))
        {
            return self.point(&line.pnt).is_some();
        }
        self.sound_curve(curve)
    }

    /// Whether every B-spline that a curve is made of is well formed in the file itself, and every
    /// conic of a size and at a place that can be calculated with. step-io cuts a trimmed or
    /// composite curve out of a malformed one without a word, and projects an edge's vertices
    /// onto a conic that misses them: the piece looks sound but need not be the curve the file
    /// means. So where this is false the curve has failed, and no other form of it may be tried.
    fn sound_curve(&self, curve: &m::CurveRef) -> bool {
        let model = self.model;
        let spline = |r: &m::CurveRef| {
            let r = match r {
                m::CurveRef::TrimmedCurve(i) => match model.get(m::TrimmedCurveId(i.0)) {
                    Some(t) => &t.basis_curve,
                    None => return true,
                },
                r => r,
            };
            if let Some(sound) = self.sound_conic(r) {
                return sound;
            }
            if !matches!(
                r,
                m::CurveRef::BSplineCurveWithKnots(_) | m::CurveRef::Complex(_)
            ) {
                return true;
            }
            let Some(RawProfile::BSpline {
                degree,
                points,
                multiplicities,
                knots,
                weights,
            }) = self.raw_profile(r)
            else {
                return true;
            };
            let points: Vec<V3> = points.iter().map(|p| geom::scale(*p, self.to_mm)).collect();
            let weights = weights.unwrap_or_else(|| vec![1.0; points.len()]);
            usize::try_from(degree)
                .ok()
                .zip(expanded_knots(points.len(), &knots, &multiplicities))
                .and_then(|(degree, knots)| {
                    NurbsCurve::new(degree, points, weights, knots)?.whole()
                })
                .is_some()
        };
        let mut curve = curve;
        for _ in 0..16 {
            let basis = match curve {
                m::CurveRef::SurfaceCurve(i) => {
                    model.get(m::SurfaceCurveId(i.0)).map(|c| &c.curve_3d)
                }
                m::CurveRef::SeamCurve(i) => model.get(m::SeamCurveId(i.0)).map(|c| &c.curve_3d),
                m::CurveRef::BoundedSurfaceCurve(i) => model
                    .get(m::BoundedSurfaceCurveId(i.0))
                    .map(|c| &c.curve_3d),
                m::CurveRef::IntersectionCurve(i) => {
                    model.get(m::IntersectionCurveId(i.0)).map(|c| &c.curve_3d)
                }
                _ => None,
            };
            let Some(basis) = basis else { break };
            curve = basis;
        }
        let m::CurveRef::CompositeCurve(i) = curve else {
            return spline(curve);
        };
        let Some(composite) = model.get(m::CompositeCurveId(i.0)) else {
            return true;
        };
        composite.segments.iter().all(|s| match s {
            m::CompositeCurveSegmentRef::CompositeCurveSegment(i) => model
                .get(m::CompositeCurveSegmentId(i.0))
                .is_none_or(|s| spline(&s.parent_curve)),
            m::CompositeCurveSegmentRef::Complex(_) => true,
        })
    }

    /// *vertex_id* numbers the vertices of the instance being read. The flag is `false` when
    /// the edge's curve did not resolve and its chord stands in for it.
    fn edge(
        &self,
        edge: &StepEdge<'_>,
        vertex_id: &mut impl FnMut(m::EntityKey) -> usize,
    ) -> Result<(Edge, bool), StepError> {
        let vertex = |v: Option<step_io::scene::Vertex<'_>>| -> Option<V3> {
            let p = v?.point()?.xyz();
            Some(self.place_point(geom::scale(p, self.to_mm)))
        };
        let (Some(start), Some(end)) = (vertex(edge.start()), vertex(edge.end())) else {
            return Err(StepError::Unsupported(
                "edge without cartesian vertices".into(),
            ));
        };
        // Nothing can stand in for a vertex.
        if !(geom::usable_point(&start) && geom::usable_point(&end)) {
            return Err(StepError::Unsupported(far_vertex()));
        }
        let (Some(v0), Some(v1)) = (edge.start(), edge.end()) else {
            return Err(StepError::Unsupported(
                "edge without cartesian vertices".into(),
            ));
        };
        let vertices = (vertex_id(v0.key()), vertex_id(v1.key()));
        // Exact analytic curves first; then an unbounded conic's arc between the vertices, exactly;
        // otherwise the whole curve in NURBS form, which the edge is cut from by inverting its
        // vertices (wrapping round a closed curve if it must). The
        // edge-bounded NURBS step-io offers is the last resort: it cuts the short span out of a
        // nearly closed curve even when the edge runs the long way round.
        let to_curve = |n: step_io::scene::NurbsCurve| {
            let points = n
                .control_points
                .iter()
                .map(|p| self.place_point(geom::scale(*p, self.to_mm)))
                .collect();
            NurbsCurve::new(n.degree, points, n.weights, n.knots)?
                .whole()
                .map(Curve::Nurbs)
        };
        let raw = raw_edge_curve(self.model, edge);
        let conic = self.conic(edge);
        let curve = self.curve(&raw).or_else(|| {
            if !self.sound_curve(&raw) {
                return None;
            }
            // Our conic arc checks that the vertices actually lie on the curve.
            // A failed check must not be bypassed by a conversion that projects
            // them onto it: that would claim a displaced boundary was resolved.
            if let Some(conic) = &conic {
                return conic.arc(start, end);
            }
            // A whole curve NurbsCurve::new refuses is malformed. The bounded form would
            // cut a sound-looking piece out of it that need not reach both vertices.
            match edge.curve().to_nurbs() {
                Some(whole) => to_curve(whole),
                None => edge.to_nurbs().and_then(to_curve),
            }
        });
        let resolved = curve.is_some();
        // A closed edge has no chord to stand in for its curve.
        if !resolved && vertices.0 == vertices.1 {
            let model = self.model;
            let kind = format!(
                "{:?}",
                match &raw {
                    m::CurveRef::SurfaceCurve(i) =>
                        &model
                            .get(m::SurfaceCurveId(i.0))
                            .ok_or_else(dangling)?
                            .curve_3d,
                    m::CurveRef::SeamCurve(i) =>
                        &model
                            .get(m::SeamCurveId(i.0))
                            .ok_or_else(dangling)?
                            .curve_3d,
                    other => other,
                }
            );
            let kind = kind.split('(').next().unwrap_or_default();
            return Err(unresolved_closed_curve(kind, self.sound_curve(&raw)));
        }
        // An open edge's curve no form resolves is replaced by its chord, which keeps the loop
        // closed where dropping the edge would open it; the part records the substitution.
        let curve = curve.unwrap_or(Curve::Line {
            origin: start,
            dir: geom::sub(end, start),
        });
        let samples = sample_edge(
            &curve,
            start,
            end,
            edge.same_sense(),
            vertices.0 == vertices.1,
        );
        let edge = Edge {
            curve,
            start,
            end,
            vertices,
            same_sense: edge.same_sense(),
            samples,
        };
        Ok((edge, resolved))
    }
}

/// Each knot as often as its multiplicity says. A curve has as many knots as poles plus degree plus
/// one; more is malformed (and refused by `NurbsCurve::new`), so it is not expanded.
fn expanded_knots(poles: usize, values: &[f64], mults: &[i64]) -> Option<Vec<f64>> {
    let count = |m: i64| usize::try_from(m).unwrap_or(0);
    let total = mults
        .iter()
        .take(values.len())
        .try_fold(0usize, |t, &m| t.checked_add(count(m)))?;
    (total <= poles.saturating_add(crate::nurbs::MAX_DEGREE + 1)).then(|| {
        values
            .iter()
            .zip(mults)
            .flat_map(|(k, &m)| std::iter::repeat_n(*k, count(m)))
            .collect()
    })
}

/// Whether a pcurve's end poles map onto the edge's two vertices (in either order).
fn spans_edge(surface: &Surface, poles: &[(f64, f64)], (a, b): (V3, V3), length: f64) -> bool {
    let (Some(&first), Some(&last)) = (poles.first(), poles.last()) else {
        return false;
    };
    let (p, q) = (
        surface.value(first.0, first.1),
        surface.value(last.0, last.1),
    );
    // Files approximate their pcurves; a curve longer than its edge misses a vertex by a large
    // fraction of the edge's length, an approximation by far less.
    let tol = (0.01 * length).max(1e-4);
    let near = |x: V3, y: V3| geom::dist(x, y) <= tol;
    (near(p, a) && near(q, b)) || (near(p, b) && near(q, a))
}

/// The key of a representation named on one side of a `SHAPE_REPRESENTATION_RELATIONSHIP`,
/// for the shape-carrying kinds.
fn rep_key(r: &m::RepresentationOrRepresentationReferenceRef) -> Option<m::EntityKey> {
    use m::RepresentationOrRepresentationReferenceRef as R;
    Some(match r {
        R::ShapeRepresentation(i) => m::EntityKey::ShapeRepresentation(*i),
        R::AdvancedBrepShapeRepresentation(i) => m::EntityKey::AdvancedBrepShapeRepresentation(*i),
        R::ManifoldSurfaceShapeRepresentation(i) => {
            m::EntityKey::ManifoldSurfaceShapeRepresentation(*i)
        }
        _ => return None,
    })
}

/// Surface models OpenCascade transfers: those listed by a representation that a product shape
/// uses, directly or through a plain `SHAPE_REPRESENTATION_RELATIONSHIP`. An unreferenced model
/// is construction geometry the importer never reaches.
fn surface_model_owners(
    model: &m::StepModel,
    rg: &step_io::RefGraph,
    index: m::ShellBasedSurfaceModelId,
) -> Option<Vec<m::EntityKey>> {
    let key = m::EntityKey::ShellBasedSurfaceModel(index);
    let mut reps = rg.referrers(key).to_vec();
    let mut seen = std::collections::HashSet::new();
    let mut owners = None;
    while let Some(rep) = reps.pop() {
        if !seen.insert(rep) {
            continue;
        }
        // Follow shape equivalence transitively, as ProductDef does.
        // An occurrence relationship is not an equivalence.
        for r in rg.referrers(rep) {
            if let m::EntityKey::ShapeRepresentationRelationship(i) = r
                && !rg
                    .referrers(*r)
                    .iter()
                    .any(|c| matches!(c, m::EntityKey::ContextDependentShapeRepresentation(_)))
            {
                let srr = model.resolved(m::ShapeRepresentationRelationshipId(i.0));
                reps.extend([&srr.rep_1, &srr.rep_2].into_iter().filter_map(rep_key));
            }
        }
        for r in rg.referrers(rep) {
            let m::EntityKey::ShapeDefinitionRepresentation(i) = r else {
                continue;
            };
            let owners = owners.get_or_insert_with(Vec::new);
            let sdr = model.resolved(m::ShapeDefinitionRepresentationId(i.0));
            let m::RepresentedDefinitionRef::ProductDefinitionShape(pds) = &sdr.definition else {
                continue;
            };
            match model
                .resolved(m::ProductDefinitionShapeId(pds.0))
                .definition
            {
                m::CharacterizedDefinitionRef::ProductDefinition(d) => {
                    owners.push(m::EntityKey::ProductDefinition(d))
                }
                m::CharacterizedDefinitionRef::ProductDefinitionWithAssociatedDocuments(d) => {
                    owners.push(m::EntityKey::ProductDefinitionWithAssociatedDocuments(d))
                }
                _ => {}
            }
        }
    }
    owners
}

#[derive(Default)]
struct PlacementPaths {
    current: Vec<Placement>,
    definitions: Vec<std::sync::Arc<[Placement]>>,
    current_raw: Vec<Option<InstanceTransform>>,
    raw: Vec<std::sync::Arc<[Option<InstanceTransform>]>>,
    current_products: Vec<ProductLabel>,
    products: Vec<std::sync::Arc<[ProductLabel]>>,
}

/// Every solid reachable from an assembly definition, with its accumulated placement and the
/// index in *placed* of the placed definition it belongs to.
fn collect_instances<'m>(
    def: step_io::scene::ProductDef<'m>,
    placement: Placement,
    to_mm: f64,
    out: &mut Vec<(step_io::scene::Solid<'m>, Placement, Option<usize>)>,
    placed: &mut Vec<(step_io::scene::ProductDef<'m>, Placement)>,
    depth: usize,
    paths: &mut PlacementPaths,
) -> Result<(), StepError> {
    if depth > limits::ASSEMBLY_DEPTH {
        return Err(StepError::Limit(format!(
            "assembly nested more than {} levels deep (or cyclic)",
            limits::ASSEMBLY_DEPTH
        )));
    }
    let too_many = || {
        StepError::Limit(format!(
            "more than {} product or solid instances",
            limits::INSTANCES
        ))
    };
    if placed.len() >= limits::INSTANCES {
        return Err(too_many());
    }
    placed.push((def, placement));
    paths.definitions.push(paths.current.clone().into());
    paths.raw.push(paths.current_raw.clone().into());
    paths.current_products.push(
        def.product()
            .map(|p| ProductLabel {
                id: p.id().to_owned(),
                name: p.name().to_owned(),
            })
            .unwrap_or(ProductLabel {
                id: String::new(),
                name: String::new(),
            }),
    );
    paths.products.push(paths.current_products.clone().into());
    for solid in def.solids() {
        if out.len() >= limits::INSTANCES {
            return Err(too_many());
        }
        out.push((solid, placement, Some(placed.len() - 1)));
    }
    for occurrence in def.occurrences() {
        let Some(child) = occurrence.definition() else {
            continue;
        };
        let local = occurrence
            .transform()
            .and_then(|t| t.matrix())
            .map_or(IDENTITY, |mtx| {
                [0, 1, 2].map(|i| [mtx[i][0], mtx[i][1], mtx[i][2], mtx[i][3] * to_mm])
            });
        // The level as the file states it, when its `from` frame is the standard one.
        const STANDARD: ([f64; 3], [f64; 3], [f64; 3]) =
            ([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let raw = match occurrence.transform() {
            None => Some(InstanceTransform {
                origin: STANDARD.0,
                axis: STANDARD.1,
                reference: STANDARD.2,
            }),
            Some(t)
                if t.matrix().is_some()
                    && (t.from.origin, t.from.axis, t.from.ref_direction) == STANDARD =>
            {
                Some(InstanceTransform {
                    origin: t.to.origin.map(|c| c * to_mm),
                    axis: t.to.axis,
                    reference: t.to.ref_direction,
                })
            }
            Some(_) => None,
        };
        paths.current.push(local);
        paths.current_raw.push(raw);
        collect_instances(
            child,
            compose(&placement, &local),
            to_mm,
            out,
            placed,
            depth + 1,
            paths,
        )?;
        paths.current.pop();
        paths.current_raw.pop();
    }
    paths.current_products.pop();
    Ok(())
}

/// The error with the edge it is about.
fn on_edge(id: u64, e: StepError) -> StepError {
    match e {
        StepError::Unsupported(why) => StepError::Unsupported(format!("edge #{id}: {why}")),
        e => e,
    }
}

fn far_vertex() -> String {
    format!("a vertex has a coordinate beyond {:e} mm", geom::LARGEST)
}

fn unresolved_closed_curve(kind: &str, sound: bool) -> StepError {
    let why = if sound {
        ""
    } else if matches!(kind, "Circle" | "Ellipse" | "Hyperbola" | "Parabola") {
        ": it has a length or a place too large to calculate with"
    } else {
        ": its B-spline has knots, poles, weights or a degree that can't be used"
    };
    StepError::Unsupported(format!(
        "a closed edge's curve ({kind}) does not resolve{why}"
    ))
}

#[allow(
    clippy::unreachable,
    reason = "a step-io scene edge is built from an EDGE_CURVE id"
)]
fn raw_edge_curve(model: &m::StepModel, edge: &StepEdge<'_>) -> m::CurveRef {
    let m::EntityKey::EdgeCurve(id) = edge.key() else {
        unreachable!("edges are EDGE_CURVEs")
    };
    model.resolved(m::EdgeCurveId(id.0)).edge_geometry.clone()
}

/// The file instance (`#N`) behind each face, edge, BREP with voids and product definition.
///
/// step-io keeps no instance ids: it fills each arena of a simple entity type in ascending id
/// order over the instances it keeps, so arena index *k* of a type is the *k*-th kept instance
/// of that type (kept: not in the report's dropped list; the only instances its normalization
/// adds are `COLOUR`s, numbered after every instance of the file). The map is rebuilt from the
/// raw graph on that basis and every face and edge is checked against its record before its id
/// is given out (see [`FileIds::face`], [`FileIds::edge`]); a disagreement is an error, never a
/// guess.
struct FileIds<'a, G: RecordGraph = step_io::parser::Graph> {
    graph: &'a G,
    model: &'a m::StepModel,
    /// Kept instances of each simple type below, in ascending id order: arena index → `#N`.
    by_type: HashMap<&'static str, Vec<u64>>,
    /// Faces and edges already checked.
    checked: HashMap<m::EntityKey, u64>,
}

/// The entity types whose instance ids the reader gives out.
const ID_TYPES: [&str; 8] = [
    "ADVANCED_FACE",
    "BREP_WITH_VOIDS",
    "FACE_SURFACE",
    "EDGE_CURVE",
    "PRODUCT_DEFINITION",
    "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS",
    "PRODUCT_DEFINITION_SHAPE",
    "TRIMMED_CURVE",
];

impl<'a, G: RecordGraph> FileIds<'a, G> {
    fn new(graph: &'a G, model: &'a m::StepModel, report: &step_io::Report) -> Self {
        let dropped: std::collections::HashSet<u64> =
            report.dropped.iter().map(|(id, _)| *id).collect();
        let mut by_type: HashMap<&'static str, Vec<u64>> = HashMap::new();
        for id in graph.ids() {
            if let Some(name) = graph.kind(id)
                && let Some(&kind) = ID_TYPES.iter().find(|&&t| t == name)
                && !dropped.contains(&id)
            {
                by_type.entry(kind).or_default().push(id);
            }
        }
        FileIds {
            graph,
            model,
            by_type,
            checked: HashMap::new(),
        }
    }

    /// The `#N` of an instance of one of the tracked types.
    fn id(&self, key: m::EntityKey) -> Result<u64, StepError> {
        let (kind, index) = match key {
            m::EntityKey::AdvancedFace(i) => ("ADVANCED_FACE", i.0),
            m::EntityKey::BrepWithVoids(i) => ("BREP_WITH_VOIDS", i.0),
            m::EntityKey::FaceSurface(i) => ("FACE_SURFACE", i.0),
            m::EntityKey::EdgeCurve(i) => ("EDGE_CURVE", i.0),
            m::EntityKey::TrimmedCurve(i) => ("TRIMMED_CURVE", i.0),
            m::EntityKey::ProductDefinition(i) => ("PRODUCT_DEFINITION", i.0),
            m::EntityKey::ProductDefinitionWithAssociatedDocuments(i) => {
                ("PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS", i.0)
            }
            m::EntityKey::ProductDefinitionShape(i) => ("PRODUCT_DEFINITION_SHAPE", i.0),
            other => {
                return Err(StepError::Unsupported(format!(
                    "no file instance is kept for {}",
                    step_name(other)
                )));
            }
        };
        self.by_type
            .get(kind)
            .and_then(|ids| ids.get(index as usize))
            .copied()
            .ok_or_else(|| {
                StepError::Unsupported(format!("{kind} {index} read has no instance in the file"))
            })
    }

    /// The `#N` of a face, checked against its record: entity type, bound count, the surface's
    /// entity type, `same_sense`, the surface's location point (its placement's, an axis's, or a
    /// B-spline's first control point) and the `EDGE_CURVE`s of its loops. A surface with no
    /// location point of its own (`SURFACE_OF_LINEAR_EXTRUSION`, `OFFSET_SURFACE`,
    /// `RECTANGULAR_TRIMMED_SURFACE` and other kinds `raw_location` does not name) has no
    /// position check: there the loops' `EDGE_CURVE`s, whose vertices [`FileIds::edge`] checks
    /// by position, are what tells two such faces apart.
    fn face(&mut self, face: &StepFace<'_>) -> Result<u64, StepError> {
        let key = face.key();
        if let Some(&id) = self.checked.get(&key) {
            return Ok(id);
        }
        let id = self.id(key)?;
        let typed_location = self.typed_location(face)?;
        self.check_face(face, id, typed_location.as_deref())
            .map_err(|why| {
                StepError::Unsupported(format!(
                    "face {} read as #{id} does not match that instance: {why}",
                    step_name(key)
                ))
            })?;
        self.checked.insert(key, id);
        Ok(id)
    }

    /// The `#N` of an edge, checked against its record: the vertices' and the curve's entity
    /// types, `same_sense` and both vertices' coordinates.
    fn edge(&mut self, edge: &StepEdge<'_>) -> Result<u64, StepError> {
        let key = edge.key();
        if let Some(&id) = self.checked.get(&key) {
            return Ok(id);
        }
        let id = self.id(key)?;
        self.check_edge(edge, id).map_err(|why| {
            StepError::Unsupported(format!(
                "EDGE_CURVE read as #{id} does not match that instance: {why}"
            ))
        })?;
        self.checked.insert(key, id);
        Ok(id)
    }

    /// The `product_definition_shape` a part's shape is represented through: the one of its
    /// definition a `shape_definition_representation` uses. Its id is checked to name the
    /// definition it is read for.
    fn definition_shape(
        &self,
        def: &step_io::scene::ProductDef<'_>,
        rg: &step_io::RefGraph,
    ) -> Result<u64, String> {
        let me = def.key();
        let mut found = Vec::new();
        for r in rg.referrers(me) {
            let m::EntityKey::ProductDefinitionShape(i) = *r else {
                continue;
            };
            let pds = self
                .model
                .get(m::ProductDefinitionShapeId(i.0))
                .ok_or("a dangling reference")?;
            let names_me = match pds.definition {
                m::CharacterizedDefinitionRef::ProductDefinition(d) => {
                    m::EntityKey::ProductDefinition(d) == me
                }
                m::CharacterizedDefinitionRef::ProductDefinitionWithAssociatedDocuments(d) => {
                    m::EntityKey::ProductDefinitionWithAssociatedDocuments(d) == me
                }
                _ => false,
            };
            let represented = rg
                .referrers(*r)
                .iter()
                .any(|s| matches!(s, m::EntityKey::ShapeDefinitionRepresentation(_)));
            if names_me && represented {
                found.push(*r);
            }
        }
        let [shape] = found[..] else {
            return Err(format!(
                "{} product_definition_shapes with a shape representation",
                found.len()
            ));
        };
        let (id, definition) = (
            self.id(shape).map_err(|e| e.to_string())?,
            self.id(me).map_err(|e| e.to_string())?,
        );
        match self.attribute(id, 2) {
            Some(Attribute::EntityRef(d)) if d == definition => Ok(id),
            _ => Err(format!(
                "#{id} read as the shape of #{definition} does not name it"
            )),
        }
    }

    /// Attribute *index* of simple instance *id*, scoped to this query.
    fn attribute(&self, id: u64, index: usize) -> Option<Attribute> {
        self.graph.attribute_at(id, None, &[index])
    }

    /// The entity type of instance *id*, `COMPLEX` for a complex instance.
    fn kind(&self, id: u64) -> Option<&str> {
        self.graph.kind(id)
    }

    /// The instance attribute *index* of *id* refers to.
    fn reference(&self, id: u64, index: usize) -> Option<u64> {
        match self.attribute(id, index)? {
            Attribute::EntityRef(r) => Some(r),
            _ => None,
        }
    }

    /// A `CARTESIAN_POINT`'s coordinates as written.
    fn raw_point(&self, id: u64) -> Option<Vec<f64>> {
        if self.kind(id)? != "CARTESIAN_POINT" {
            return None;
        }
        let Attribute::List(coordinates) = self.attribute(id, 1)? else {
            return None;
        };
        coordinates
            .iter()
            .map(|c| match c {
                Attribute::Real(x) => Some(*x),
                Attribute::Integer(n) => Some(*n as f64),
                _ => None,
            })
            .collect()
    }

    /// The location point of surface instance *id* as written (see [`FileIds::face`]).
    fn raw_location(&self, id: u64) -> Option<Vec<f64>> {
        let first_pole = |part, index| match self.graph.attribute_at(id, part, &[index, 0, 0])? {
            Attribute::EntityRef(p) => self.raw_point(p),
            _ => None,
        };
        match self.kind(id)? {
            "PLANE"
            | "CYLINDRICAL_SURFACE"
            | "CONICAL_SURFACE"
            | "SPHERICAL_SURFACE"
            | "TOROIDAL_SURFACE"
            | "DEGENERATE_TOROIDAL_SURFACE" => {
                let axis = self.reference(id, 1)?;
                self.raw_point(self.reference(axis, 1)?)
            }
            "SURFACE_OF_REVOLUTION" => {
                let axis = self.reference(id, 2)?;
                self.raw_point(self.reference(axis, 1)?)
            }
            "B_SPLINE_SURFACE"
            | "B_SPLINE_SURFACE_WITH_KNOTS"
            | "BEZIER_SURFACE"
            | "UNIFORM_SURFACE"
            | "QUASI_UNIFORM_SURFACE" => first_pole(None, 3),
            "COMPLEX" => first_pole(Some("B_SPLINE_SURFACE"), 2),
            _ => None,
        }
    }

    fn typed_point(&self, r: &m::CartesianPointRef) -> Option<Vec<f64>> {
        let m::CartesianPointRef::CartesianPoint(i) = r else {
            return None;
        };
        Some(
            self.model
                .get(m::CartesianPointId(i.0))?
                .coordinates
                .to_vec(),
        )
    }

    /// The location point of a face's surface as step-io read it.
    fn typed_location(&self, face: &StepFace<'_>) -> Result<Option<Vec<f64>>, StepError> {
        let model = self.model;
        let placed = |r: &m::Axis2Placement3dRef| -> Result<Option<Vec<f64>>, StepError> {
            let m::Axis2Placement3dRef::Axis2Placement3d(i) = r else {
                return Err(StepError::Incomplete(
                    "complex AXIS2_PLACEMENT_3D is not supported".into(),
                ));
            };
            Ok(model
                .get(m::Axis2Placement3dId(i.0))
                .and_then(|p| self.typed_point(&p.location)))
        };
        let first =
            |rows: &Vec<Vec<m::CartesianPointRef>>| self.typed_point(rows.first()?.first()?);
        match face.surface().kind() {
            SurfaceKind::Plane(s) => placed(&s.position),
            SurfaceKind::Cylindrical(s) => placed(&s.position),
            SurfaceKind::Conical(s) => placed(&s.position),
            SurfaceKind::Spherical(s) => placed(&s.position),
            SurfaceKind::Toroidal(s) => placed(&s.position),
            SurfaceKind::Revolution(s) => {
                let m::Axis1PlacementRef::Axis1Placement(i) = &s.axis_position else {
                    return Err(StepError::Incomplete(
                        "complex AXIS1_PLACEMENT is not supported".into(),
                    ));
                };
                Ok(model
                    .get(m::Axis1PlacementId(i.0))
                    .and_then(|a| self.typed_point(&a.location)))
            }
            SurfaceKind::BSpline(s) => Ok(first(&s.control_points_list)),
            SurfaceKind::BSplineWithKnots(s) => Ok(first(&s.control_points_list)),
            SurfaceKind::QuasiUniform(s) => Ok(first(&s.control_points_list)),
            SurfaceKind::Uniform(s) => Ok(first(&s.control_points_list)),
            SurfaceKind::Bezier(s) => Ok(first(&s.control_points_list)),
            _ => match face.surface().key() {
                m::EntityKey::DegenerateToroidalSurface(i) => {
                    match model.get(m::DegenerateToroidalSurfaceId(i.0)) {
                        Some(s) => placed(&s.position),
                        None => Ok(None),
                    }
                }
                m::EntityKey::ComplexEntity(i) => {
                    Ok(model.get(m::ComplexEntityId(i.0)).and_then(|c| {
                        c.parts.iter().find_map(|p| match p {
                            m::PartialEntity::BSplineSurface {
                                control_points_list,
                                ..
                            } => first(control_points_list),
                            _ => None,
                        })
                    }))
                }
                _ => Ok(None),
            },
        }
    }

    fn check_face(
        &self,
        face: &StepFace<'_>,
        id: u64,
        typed_location: Option<&[f64]>,
    ) -> Result<(), String> {
        let (bounds, surface, same_sense) = match face.key() {
            m::EntityKey::AdvancedFace(i) => {
                let f = self
                    .model
                    .get(m::AdvancedFaceId(i.0))
                    .ok_or("a dangling reference")?;
                (f.bounds.len(), f.face_geometry.entity_key(), f.same_sense)
            }
            m::EntityKey::FaceSurface(i) => {
                let f = self
                    .model
                    .get(m::FaceSurfaceId(i.0))
                    .ok_or("a dangling reference")?;
                (f.bounds.len(), f.face_geometry.entity_key(), f.same_sense)
            }
            other => return Err(format!("a face of type {}", step_name(other))),
        };
        let kind = self.kind(id).unwrap_or("nothing");
        if kind != step_name(face.key()) {
            return Err(format!("it is {kind}"));
        }
        match self.attribute(id, 1) {
            Some(Attribute::List(l)) if l.len() == bounds => {}
            _ => return Err(format!("its bound count is not {bounds}")),
        }
        if face.bounds().count() != bounds {
            return Err("its bound count differs from the readable scene bounds".into());
        }
        let surface_id = self.reference(id, 2).ok_or("no surface reference")?;
        let surface_kind = self.kind(surface_id).unwrap_or("nothing");
        if surface_kind != step_name(surface) {
            return Err(format!(
                "its surface #{surface_id} is {surface_kind}, not {}",
                step_name(surface)
            ));
        }
        if logical(self.attribute(id, 3).as_ref()) != Some(same_sense) {
            return Err(format!("its same_sense is not {same_sense}"));
        }
        if !same_point(self.raw_location(surface_id).as_deref(), typed_location) {
            return Err(format!(
                "its surface #{surface_id} is not where it was read"
            ));
        }
        // The EDGE_CURVEs of its EDGE_LOOPs, as written and as read.
        let mut written = Vec::new();
        if let Some(Attribute::List(list)) = self.attribute(id, 1) {
            for (bound, read_bound) in list.iter().zip(face.bounds()) {
                let Attribute::EntityRef(bound) = bound else {
                    continue;
                };
                if !matches!(self.kind(*bound), Some("FACE_BOUND" | "FACE_OUTER_BOUND")) {
                    continue;
                }
                let Some(lp) = self.reference(*bound, 1) else {
                    continue;
                };
                if self.kind(lp) != Some("EDGE_LOOP") {
                    continue;
                }
                let Some(Attribute::List(oriented)) = self.attribute(lp, 1) else {
                    continue;
                };
                if oriented.len() != read_bound.oriented_edges().count() {
                    return Err(format!(
                        "loop #{lp}'s edge count differs from the readable scene edges"
                    ));
                }
                for oe in &oriented {
                    let Attribute::EntityRef(oe) = oe else {
                        continue;
                    };
                    if self.kind(*oe) != Some("ORIENTED_EDGE") {
                        continue;
                    }
                    if let Some(edge) = self.reference(*oe, 3)
                        && self.kind(edge) == Some("EDGE_CURVE")
                    {
                        written.push(edge);
                    }
                }
            }
        }
        let read = face
            .bounds()
            .flat_map(|b| b.edges().collect::<Vec<_>>())
            .map(|e| self.id(e.key()).map_err(|e| e.to_string()))
            .collect::<Result<Vec<u64>, String>>()?;
        if written != read {
            return Err("its loops' edges are not the edges read".into());
        }
        Ok(())
    }

    fn check_edge(&self, edge: &StepEdge<'_>, id: u64) -> Result<(), String> {
        let m::EntityKey::EdgeCurve(i) = edge.key() else {
            return Err(format!("an edge of type {}", step_name(edge.key())));
        };
        let e = self
            .model
            .get(m::EdgeCurveId(i.0))
            .ok_or("a dangling reference")?;
        let kind = self.kind(id).unwrap_or("nothing");
        if kind != "EDGE_CURVE" {
            return Err(format!("it is {kind}"));
        }
        for (index, vertex) in [(1, &e.edge_start), (2, &e.edge_end)] {
            let written = self.reference(id, index).ok_or("no vertex reference")?;
            let typed = vertex.entity_key();
            if self.kind(written) != Some(&step_name(typed)) {
                return Err(format!("vertex #{written} is not {}", step_name(typed)));
            }
            let read = match vertex {
                m::VertexRef::VertexPoint(v) => {
                    match &self
                        .model
                        .get(m::VertexPointId(v.0))
                        .ok_or("a dangling reference")?
                        .vertex_geometry
                    {
                        m::PointRef::CartesianPoint(c) => Some(
                            self.model
                                .get(m::CartesianPointId(c.0))
                                .ok_or("a dangling reference")?
                                .coordinates
                                .to_vec(),
                        ),
                        _ => None,
                    }
                }
                _ => None,
            };
            let written_point = (self.kind(written) == Some("VERTEX_POINT"))
                .then(|| self.reference(written, 1).and_then(|p| self.raw_point(p)))
                .flatten();
            if !same_point(written_point.as_deref(), read.as_deref()) {
                return Err(format!("vertex #{written} is not where it was read"));
            }
        }
        let curve = self.reference(id, 3).ok_or("no curve reference")?;
        let typed = e.edge_geometry.entity_key();
        if self.kind(curve) != Some(&step_name(typed)) {
            return Err(format!("curve #{curve} is not {}", step_name(typed)));
        }
        if logical(self.attribute(id, 4).as_ref()) != Some(e.same_sense) {
            return Err(format!("its same_sense is not {}", e.same_sense));
        }
        Ok(())
    }
}

/// A BOOLEAN attribute (`.T.` / `.F.`).
fn logical(a: Option<&Attribute>) -> Option<bool> {
    match a? {
        Attribute::Enum(e) if e == "T" => Some(true),
        Attribute::Enum(e) if e == "F" => Some(false),
        _ => None,
    }
}

/// Points exactly equal: step-io's typed coordinates are the same parsed REAL tokens (an
/// INTEGER written where a REAL belongs converts exactly), so any difference means the two are
/// not the same instance. Equal as numbers, not bit for bit: step-io reads a written `-0.0` as
/// `0.0` (NIST CTC-04, FTC-07 and FTC-10, edition 2).
fn same_point(written: Option<&[f64]>, read: Option<&[f64]>) -> bool {
    match (written, read) {
        (Some(a), Some(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y),
        (None, None) => true,
        _ => false,
    }
}

/// The STEP entity type of a typed key (`BSplineSurfaceWithKnots` → `B_SPLINE_SURFACE_WITH_KNOTS`),
/// `COMPLEX` for a complex instance.
fn step_name(key: m::EntityKey) -> String {
    let debug = format!("{key:?}");
    let variant = debug.split('(').next().unwrap_or_default();
    if variant == "ComplexEntity" {
        return "COMPLEX".into();
    }
    let mut out = String::new();
    for (i, c) in variant.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

/// Read a STEP file's bytes into a [`Part`].
pub fn read_step(bytes: &[u8]) -> Result<Part, StepError> {
    read_step_placed(bytes, &IDENTITY)
}

/// Read a STEP file's bytes into a [`Part`] moved by *outer*, a proper rigid motion applied
/// above every instance placement, as if the file's roots were placed by it.
pub fn read_step_placed(bytes: &[u8], outer: &Placement) -> Result<Part, StepError> {
    validate_placement(outer)?;
    build_placed(&Parsed::new(bytes)?, outer)
}

/// Read an owned STEP byte snapshot, releasing its bytes after provenance
/// validation and before allocating the resulting B-rep. Geometry and parse
/// diagnostics are the same as [`read_step`].
pub fn read_step_owned(bytes: Vec<u8>) -> Result<Part, StepError> {
    read_step_placed_owned(bytes, &IDENTITY)
}

/// [`read_step_owned`] moved by *outer*, as [`read_step_placed`] places it.
pub fn read_step_placed_owned(bytes: Vec<u8>, outer: &Placement) -> Result<Part, StepError> {
    validate_placement(outer)?;
    build_placed(&Parsed::owned(bytes)?, outer)
}

/// A product definition the reader placed (an assembly or a part), as file instances.
struct PlacedDefinition {
    /// The `#N` of its `product_definition` (or the `_with_associated_documents` subtype).
    definition: u64,
    /// The `#N` of the `product_definition_shape` its shape is represented through, or why
    /// there is not exactly one.
    shape: Result<u64, String>,
    /// Its product's name ([`product_name`]).
    name: String,
    /// Its product's id ([`product_id`]).
    product_id: String,
    placement: Placement,
}

/// A part read with what placed each of its instances.
struct Read {
    part: Part,
    /// Per instance ([`Source::instance`]), the index in `placed` of the definition placed
    /// there, if a product definition holds it.
    instances: Vec<Option<usize>>,
    placed: Vec<PlacedDefinition>,
}

fn build_placed(parsed: &Parsed<impl RecordGraph>, outer: &Placement) -> Result<Part, StepError> {
    // Resolve STEP's master boundaries in the file's coordinates. The same
    // outer motion applied to the face and its edge cannot change their trim.
    let part = build(parsed, Scope::Placed)?.part;
    if *outer == IDENTITY {
        Ok(part)
    } else {
        part.into_file_placement(outer)
    }
}

/// A STEP file parsed, its shapes checked complete, before any geometry is built.
struct Parsed<G = PackedGraph> {
    model: m::StepModel,
    report: step_io::Report,
    plain_voids: leniency::PlainVoids,
    graph: G,
    declared_units: std::sync::Arc<crate::pmi::DeclaredUnits>,
    angle_uncertainty: Option<f64>,
}

#[cfg(test)]
thread_local! {
    static GEOMETRY_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Parsed {
    fn owned(bytes: Vec<u8>) -> Result<Parsed, StepError> {
        let parsed = Self::new(&bytes)?;
        drop(bytes);
        Ok(parsed)
    }

    fn new(bytes: &[u8]) -> Result<Parsed, StepError> {
        #[cfg(test)]
        GEOMETRY_PARSES.with(|n| n.set(n.get() + 1));
        Self::read(bytes, None)
    }

    fn read(bytes: &[u8], retry: Option<leniency::PlainVoids>) -> Result<Parsed, StepError> {
        let (model, report) = step_io::read(bytes)
            .map_err(|e| StepError::Parse(crate::p21::parse_message(bytes, &e)))?;
        Self::from_model(bytes, model, report, retry, None)
    }

    fn from_model(
        bytes: &[u8],
        model: m::StepModel,
        report: step_io::Report,
        retry: Option<leniency::PlainVoids>,
        manifest_source_max: Option<(u64, Option<u64>)>,
    ) -> Result<Parsed, StepError> {
        let parse_error = |e| StepError::Parse(crate::p21::parse_message(bytes, &e));
        let mut stream = step_io::parser::stream(bytes).map_err(parse_error)?;
        check_prelude(stream.warnings(), Some(bytes))?;
        let mut graph = PackedGraph::from_stream(&mut stream).map_err(parse_error)?;
        drop(stream);
        // The scan checks against its original index before pruning. A retry
        // likewise need not recheck links already checked in the source.
        if manifest_source_max.is_none() && retry.is_none() {
            for &(id, _) in &report.dropped {
                if let Some(record) = graph.record(id) {
                    check_assembly_links(&record, |target| graph.kind(target).is_some())?;
                }
            }
        }
        let mut complex_drops = crate::express::complex_reference_drops(&graph);
        // The scene skips complex faces. Treat an unmappable one as a loss
        // only if a shape actually depends on it.
        complex_drops.extend(graph.unmapped_faces.iter().map(|&id| {
            (
                id,
                if graph.kind(id) == Some("FACE") {
                    "bare FACE has no surface".into()
                } else {
                    "invalid complex face mapping: missing, repeated or malformed parts".into()
                },
            )
        }));
        if let Err(reason) = refuse_dropped_shapes(&graph, &report, &complex_drops) {
            drop(model);
            if retry.is_none()
                && let Some((fixed, plain)) = leniency::repair(
                    bytes,
                    &graph,
                    &report,
                    manifest_source_max.unwrap_or_default(),
                )
            {
                drop(graph);
                return Self::read(&fixed, Some(plain));
            }
            return Err(reason);
        }
        let edits = match std::mem::take(&mut graph.face_edits) {
            // The manifest's scan measures nothing.
            faces if faces.is_empty() && manifest_source_max.is_none() => {
                far_lines(&graph, &model, &report)?
            }
            faces => faces,
        };
        if !edits.is_empty() {
            drop((model, report));
            let fixed = crate::p21::Document::for_repair(bytes.to_vec())
                .and_then(|doc| doc.apply(&edits))
                .map_err(|e| StepError::Parse(e.to_string()))?
                .bytes;
            drop(graph);
            let (model, report) = step_io::read(fixed.as_slice())
                .map_err(|e| StepError::Parse(crate::p21::parse_message(&fixed, &e)))?;
            return Self::from_model(&fixed, model, report, retry, manifest_source_max);
        }
        let declared_units = crate::pmi::declared_length_units(&graph, &graph.header, bytes);
        let angle_uncertainty = angle_uncertainty(&model, &graph, &graph.header, bytes);
        check_curve_wrappers(&model)?;
        Ok(Parsed {
            model,
            report,
            plain_voids: retry.unwrap_or_default(),
            graph,
            declared_units: declared_units.into(),
            angle_uncertainty,
        })
    }
}

/// Write each line that is trimmed too far out to calculate with as the line itself. Some systems
/// write a trim such as 1E30 or 2E100 for a line without an end. It says nothing about the edge or
/// the face, which their vertices and edges bound, but its end would become a spline's pole.
///
/// Half of [`geom::LARGEST`] is too far, so that an instance's placement takes no end beyond it.
fn far_lines(
    graph: &impl RecordGraph,
    model: &m::StepModel,
    report: &step_io::Report,
) -> Result<crate::p21::Edit, StepError> {
    let mut edits = crate::p21::Edit::default();
    let mut ids = None;
    for (key, curve) in model.all::<m::TrimmedCurve>() {
        let Some([start, end]) = line_trims(model, curve) else {
            continue;
        };
        let to_mm = unit_scales(&model.scene().units()).0;
        let far = |(_, p): (f64, V3)| !geom::usable(2. * geom::norm(geom::scale(p, to_mm)));
        if !(far(start) || far(end)) || start.0 == end.0 {
            continue;
        }
        let ids = ids.get_or_insert_with(|| FileIds::new(graph, model, report));
        let id = ids.id(m::EntityKey::TrimmedCurve(key))?;
        // The line's record, under the trimmed curve's own number.
        let simple = |id: Option<u64>| match graph.record(id?)?.into_owned() {
            RawEntity::Simple {
                name, attributes, ..
            } => Some((name, attributes)),
            RawEntity::Complex { .. } => None,
        };
        let basis = ids.reference(id, 1);
        let Some((name, mut line)) = simple(basis) else {
            continue;
        };
        // Trimmed from its far side, it runs against its line.
        if start.0 > end.0 {
            let vector = basis.and_then(|l| ids.reference(l, 2));
            let direction = vector.and_then(|v| ids.reference(v, 1));
            let (Some((v, mut vector)), Some((d, mut direction))) =
                (simple(vector), simple(direction))
            else {
                continue;
            };
            if let Some(Attribute::List(ratios)) = direction.get_mut(1) {
                for ratio in ratios {
                    if let Attribute::Real(x) = ratio {
                        *x = -*x;
                    }
                }
            }
            vector[1] = edits.add(crate::p21::simple(&d, direction)).to_ref();
            line[2] = edits.add(crate::p21::simple(&v, vector)).to_ref();
        }
        edits.replace(id, crate::p21::simple(&name, line));
    }
    Ok(edits)
}

/// Where a trimmed 3D line starts and ends, in file units: how far along the line, and the point.
fn line_trims(model: &m::StepModel, curve: &m::TrimmedCurve) -> Option<[(f64, V3); 2]> {
    let m::CurveRef::Line(line) = &curve.basis_curve else {
        return None;
    };
    let line = model.get(*line)?;
    let point = |r: &m::CartesianPointRef| {
        let m::CartesianPointRef::CartesianPoint(i) = r else {
            return None;
        };
        <V3>::try_from(&model.get(*i)?.coordinates[..]).ok()
    };
    let base = point(&line.pnt)?;
    let m::VectorRef::Vector(vector) = &line.dir else {
        return None;
    };
    let vector = model.get(*vector)?;
    let m::DirectionRef::Direction(direction) = &vector.orientation else {
        return None;
    };
    let ratios = <V3>::try_from(&model.get(*direction)?.direction_ratios[..]).ok()?;
    let direction = geom::unit(ratios)?;
    let place = |trim: &[m::TrimmingSelectRef]| match trim.first()? {
        m::TrimmingSelectRef::ParameterValue(t) => {
            let along = t * vector.magnitude;
            Some((along, geom::add(base, geom::scale(direction, along))))
        }
        m::TrimmingSelectRef::CartesianPoint(p) => {
            let p = point(&m::CartesianPointRef::CartesianPoint(*p))?;
            Some((geom::dot(geom::sub(p, base), direction), p))
        }
        _ => None,
    };
    Some([place(&curve.trim_1)?, place(&curve.trim_2)?])
}

fn angle_uncertainty(
    model: &m::StepModel,
    graph: &impl RecordGraph,
    header: &[RawEntity],
    bytes: &[u8],
) -> Option<f64> {
    model
        .all::<m::UncertaintyMeasureWithUnit>()
        .any(|(_, u)| {
            u.value_component.type_name.is_none_or(|name| {
                matches!(
                    model.text(name),
                    "PLANE_ANGLE_MEASURE" | "POSITIVE_PLANE_ANGLE_MEASURE"
                )
            })
        })
        .then(|| crate::pmi::declared_angle_uncertainty(graph, header, bytes))
        .flatten()
}

/// Which shapes [`build`] reads, and where.
#[derive(Clone, Copy)]
enum Scope<'a> {
    /// Every instance at its file placement.
    Placed,
    /// Only these whole-file instance numbers, at their original placements.
    Selected(&'a [usize]),
    /// Only the instances of product definition `#N` where it is first placed, in its own
    /// coordinates (as its shape representation states them, no placement applied).
    Own(u64),
    /// As `Own`, in a document holding only that product (see [`StepFile::part`]): every
    /// instance number is translated to the whole file's by this table.
    Sub(u64, &'a [usize]),
}

/// The factors taking a model's length to millimetres and its angle to radians.
fn unit_scales(units: &step_io::scene::Units) -> (f64, f64) {
    (
        units.length.as_ref().map_or(1.0, |u| u.to_si * 1000.0),
        units.angle.as_ref().map_or(1.0, |u| u.to_si),
    )
}

/// Reads `parsed` as [`build_any`] does; a file with no face is refused ([`no_faces`]).
fn build(parsed: &Parsed<impl RecordGraph>, scope: Scope<'_>) -> Result<Read, StepError> {
    build_any(parsed, scope)?.ok_or_else(|| no_faces(&parsed.graph))
}

/// What a read with no solid or shell is refused with: the plain refusal when the file carries
/// no semantic PMI, else with the count of its PMI items ([`semantic_pmi_items`]) and that a
/// PMI read reads them without geometry ([`read_pmi_part_definitions`]).
fn no_faces(graph: &impl RecordGraph) -> StepError {
    StepError::Incomplete(match semantic_pmi_items(graph) {
        0 => NO_FACES.into(),
        n => format!(
            "{NO_FACES}; the file carries PMI ({n} item{}), which `pmi read` can read without \
             geometry",
            if n == 1 { "" } else { "s" }
        ),
    })
}

fn unresolved_shell() -> StepError {
    StepError::Incomplete("unresolved oriented closed shell".into())
}

const NO_FACES: &str = "no solid or shell with faces";

/// The file's semantic PMI items, counted as instances of a dimension (`dimensional_size`,
/// `dimensional_location` and their subtypes), a geometric tolerance (`geometric_tolerance` and
/// its subtypes) or a `datum`, simple or as a complex instance's part. One pass over the
/// file's records, made only when a read is refused.
fn semantic_pmi_items(graph: &impl RecordGraph) -> usize {
    const ITEMS: [&str; 4] = [
        "dimensional_size",
        "dimensional_location",
        "geometric_tolerance",
        "datum",
    ];
    let item = |name: &str| {
        let name = name.to_ascii_lowercase();
        ITEMS.iter().any(|a| {
            crate::express::TARGET.is_a(&name, a)
                || (!crate::express::TARGET.is_declared(&name)
                    && crate::express::AP242_ED1.is_a(&name, a))
        })
    };
    graph
        .ids()
        .filter(|&id| match graph.kind(id) {
            Some("COMPLEX") => graph.record(id).is_some_and(|r| match r.as_ref() {
                crate::p21::RawEntity::Complex { parts, .. } => parts.iter().any(|p| item(&p.name)),
                crate::p21::RawEntity::Simple { name, .. } => item(name),
            }),
            Some(name) => item(name),
            None => false,
        })
        .count()
}

/// Reads `parsed`'s shapes in `scope`; `None` when no face is read (no solid or shell).
fn build_any(
    parsed: &Parsed<impl RecordGraph>,
    scope: Scope<'_>,
) -> Result<Option<Read>, StepError> {
    let Parsed {
        model,
        report,
        plain_voids,
        graph,
        declared_units,
        angle_uncertainty,
    } = parsed;
    let mut ids = FileIds::new(graph, model, report);
    let scene = model.scene();
    let units = scene.units();
    let (to_mm, to_rad) = unit_scales(&units);
    let mut reader = Reader {
        model,
        to_mm,
        to_rad,
        placement: IDENTITY,
    };

    // Shells in the order OpenCascade's explorer meets them: placed solid instances, then open
    // shells. Each is read as one instance (a placed solid, or a placement of a surface model),
    // with the placed definition it belongs to.
    let mut shells = Vec::new();
    let mut instance_of: Vec<Option<usize>> = Vec::new();
    // Face counts of the void shells each instance declares (`BREP_WITH_VOIDS`), in order after
    // its outer shell's faces, indexed like `instance_of`.
    let mut declared_voids: Vec<Vec<usize>> = Vec::new();
    let mut plain_instances = HashMap::new();
    let (mut instances, mut placed) = (Vec::new(), Vec::new());
    let mut placement_paths = PlacementPaths::default();
    for root in scene.root_definitions() {
        collect_instances(
            root,
            IDENTITY,
            reader.to_mm,
            &mut instances,
            &mut placed,
            0,
            &mut placement_paths,
        )?;
    }
    if instances.is_empty() {
        instances = scene.all_solids().map(|s| (s, IDENTITY, None)).collect();
    }
    for (solid, placement, def) in instances {
        // The outer shell, then each void shell (whose faces face inward, hence the flip).
        let (outer, _) = solid.outer().ok_or_else(unresolved_shell)?;
        let mut faces: Vec<_> = outer.faces().map(|f| (f, false)).collect();
        let mut voids = Vec::new();
        for (shell, orientation) in solid.voids() {
            let flip = orientation == step_io::Orientation::Reversed;
            let before = faces.len();
            faces.extend(shell.faces().map(|f| (f, flip)));
            voids.push(faces.len() - before);
        }
        // voids() filters out wrappers it cannot resolve. Never report
        // just the outer material when the solid declares a cavity.
        if let m::EntityKey::BrepWithVoids(id) = solid.key()
            && model.get(id).ok_or_else(dangling)?.voids.len() != voids.len()
        {
            return Err(unresolved_shell());
        }
        if !plain_voids.is_empty()
            && matches!(solid.key(), m::EntityKey::BrepWithVoids(_))
            && let Some(shells) = plain_voids.get(&ids.id(solid.key())?)
        {
            if shells.len() != voids.len() {
                return Err(StepError::Incomplete("missing void shell".into()));
            }
            for (&shell, &count) in shells.iter().zip(&voids) {
                if let Some(id) = shell
                    && !matches!(graph.attribute_at(id, None, &[1]), Some(Attribute::List(fs)) if fs.len() == count)
                {
                    return Err(StepError::Incomplete(format!("missing face of void #{id}")));
                }
            }
            plain_instances.insert(instance_of.len(), shells);
        }
        shells.push((true, placement, faces, instance_of.len()));
        instance_of.push(def);
        declared_voids.push(voids);
    }
    let rg = model.ref_graph();
    for surface in scene.all_surface_models() {
        let m::EntityKey::ShellBasedSurfaceModel(index) = surface.key() else {
            return Err(dangling());
        };
        // Placed like the assembly instances of the product that owns it, once per instance.
        let Some(owners) = surface_model_owners(model, &rg, index) else {
            continue;
        };
        // The scene composes the orientations of nested shells. Its
        // iterator deliberately omits wires and vertices, which have no faces.
        let resolved: Vec<_> = surface.shells().collect();
        let declared = model
            .get(index)
            .ok_or_else(dangling)?
            .sbsm_boundary
            .iter()
            .filter(|s| !matches!(s, m::ShellRef::WireShell(_) | m::ShellRef::VertexShell(_)))
            .count();
        if resolved.len() != declared {
            return Err(unresolved_shell());
        }
        let mut placements: Vec<(Placement, Option<usize>)> = placed
            .iter()
            .enumerate()
            .filter(|(_, (def, _))| owners.contains(&def.key()))
            .map(|(i, (_, p))| (*p, Some(i)))
            .collect();
        if placements.is_empty() {
            placements.push((IDENTITY, None));
        }
        for (placement, def) in placements {
            let instance = instance_of.len();
            instance_of.push(def);
            declared_voids.push(Vec::new());
            for (shell, orientation) in &resolved {
                let flip = *orientation == step_io::Orientation::Reversed;
                shells.push((
                    false,
                    placement,
                    shell.faces().map(|f| (f, flip)).collect(),
                    instance,
                ));
            }
        }
    }

    // Select after enumerating every instance, before building any geometry. Filtering the
    // enumeration itself would renumber the retained bodies and lose their source identity.
    let selected = if let Scope::Selected(keep) = scope {
        if keep.is_empty() {
            return Err(StepError::Unsupported(
                "no placed body instances selected".into(),
            ));
        }
        let mut selected = vec![false; instance_of.len()];
        for &instance in keep {
            let entry = selected.get_mut(instance).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "placed body instance {instance} is out of range ({} instances)",
                    instance_of.len()
                ))
            })?;
            *entry = true;
        }
        Some(selected)
    } else {
        None
    };

    // Own frame: only the shells of the definition's first placement are read, unplaced; every
    // instance keeps the number the whole file's read gives it.
    let own = match scope {
        Scope::Placed | Scope::Selected(_) => None,
        Scope::Own(definition) | Scope::Sub(definition, _) => {
            let mut first = None;
            for (index, (def, _)) in placed.iter().enumerate() {
                if ids.id(def.key())? == definition {
                    first = Some(index);
                    break;
                }
            }
            Some(first.ok_or_else(|| {
                StepError::Unsupported(format!(
                    "product definition #{definition} is not placed in the file"
                ))
            })?)
        }
    };

    let (mut out_faces, mut edges_out, mut solids) = (Vec::new(), Vec::new(), Vec::new());
    let (mut unresolved_faces, mut unresolved_edges) = (Vec::new(), Vec::new());
    let (mut face_sources, mut edge_sources) = (Vec::new(), Vec::new());
    let mut solid_voids: Vec<Vec<usize>> = Vec::new();
    let mut plain_solids = Vec::new();
    let mut line_directions = std::collections::BTreeMap::new();
    let mut conics = std::collections::BTreeMap::new();
    let mut pcurve_splines = Vec::new();
    let (mut face_frames, mut edge_frames) = (
        std::collections::BTreeMap::new(),
        std::collections::BTreeMap::new(),
    );
    let mut swept = std::collections::BTreeMap::new();
    let mut file_pcurves = std::collections::BTreeMap::new();
    let mut primary_pcurves = std::collections::BTreeMap::new();
    let mut measure_trims = PendingTrims::new();
    let mut outer_bounds = std::collections::BTreeMap::new();
    let (mut native_faces, mut native_edges) = (Vec::new(), Vec::new());
    let mut vertex_count = 0;
    for (is_solid, placement, faces, instance) in shells {
        if selected.as_ref().is_some_and(|keep| !keep[instance]) {
            continue;
        }
        reader.placement = match own {
            None => placement,
            Some(own) if instance_of[instance] == Some(own) => IDENTITY,
            Some(_) => continue,
        };
        let context = std::sync::Arc::new(GeometryPlacement::new(
            IDENTITY,
            if own.is_some() {
                std::sync::Arc::from([])
            } else {
                instance_of[instance]
                    .map(|i| placement_paths.definitions[i].clone())
                    .unwrap_or_else(|| std::sync::Arc::from([]))
            },
            if own.is_some() {
                std::sync::Arc::from([])
            } else {
                instance_of[instance]
                    .map(|i| placement_paths.raw[i].clone())
                    .unwrap_or_else(|| std::sync::Arc::from([]))
            },
            // Read in its own frame, a definition is its own root.
            match instance_of[instance] {
                Some(i) if own.is_some() => placement_paths.products[i]
                    .last()
                    .cloned()
                    .into_iter()
                    .collect(),
                Some(i) => placement_paths.products[i].clone(),
                None => std::sync::Arc::from([]),
            },
        ));
        // Edges are shared within one placed shell only; another instance gets its own copies.
        let mut edge_index: HashMap<m::EntityKey, usize> = HashMap::new();
        let mut vertex_index: HashMap<m::EntityKey, usize> = HashMap::new();
        let mut vertex_id = |key: m::EntityKey| {
            let next = vertex_count + vertex_index.len();
            *vertex_index.entry(key).or_insert(next)
        };
        let mut members = Vec::new();
        for (face, flipped) in faces {
            // ADVANCED_FACE and FACE_SURFACE bounds are SET [1:?]. step-io can
            // retain a typed reference to an incompatible complex instance while
            // its scene iterator skips that bound. Refuse before building a Face.
            if face.bounds().next().is_none() {
                return Err(StepError::Incomplete(format!(
                    "face #{} has no readable bounds (expected at least one face loop)",
                    ids.id(face.key())?
                )));
            }
            // Validate raw/scene cardinalities before building partial topology.
            ids.face(&face)?;
            let mut loops = Vec::new();
            let mut declared_outer = Vec::new();
            for bound in face.bounds() {
                if matches!(bound.key(), m::EntityKey::FaceOuterBound(_)) {
                    declared_outer.push(loops.len());
                }
                let mut edges = Vec::new();
                for (edge, forward) in bound.oriented_edges() {
                    if edges.len() >= limits::LOOP_EDGES {
                        return Err(StepError::Limit(format!(
                            "a face bound of more than {} edges",
                            limits::LOOP_EDGES
                        )));
                    }
                    let index = match edge_index.get(&edge.key()) {
                        Some(&i) => i,
                        None => {
                            let (read, resolved) =
                                reader.edge(&edge, &mut vertex_id).map_err(|e| {
                                    match ids.edge(&edge) {
                                        Ok(id) => on_edge(id, e),
                                        Err(_) => e,
                                    }
                                })?;
                            if !resolved {
                                unresolved_edges.push(edges_out.len());
                            }
                            // A substituted chord keeps its own parameterisation, even if
                            // the unresolved STEP entity names an analytic curve.
                            if resolved
                                && matches!(&read.curve, Curve::Line { .. })
                                && let Some(d) =
                                    reader.line_direction(&raw_edge_curve(reader.model, &edge))
                            {
                                line_directions.insert(edges_out.len(), d);
                            }
                            let native = if reader.placement != IDENTITY {
                                let native_reader = Reader {
                                    placement: IDENTITY,
                                    ..reader
                                };
                                let mut native = native_reader.edge(&edge, &mut vertex_id)?.0;
                                native.samples = Vec::new();
                                Some(std::sync::Arc::new(native))
                            } else {
                                None
                            };
                            let native_reader = Reader {
                                placement: IDENTITY,
                                ..reader
                            };
                            if resolved
                                && matches!(&read.curve, Curve::Nurbs(_))
                                && let Some(h) = native_reader.conic(&edge)
                            {
                                conics.insert(edges_out.len(), h);
                            }
                            if let Some(frame) =
                                reader.curve_raw_frame(&raw_edge_curve(reader.model, &edge))
                            {
                                edge_frames.insert(edges_out.len(), frame);
                            }
                            native_edges.push((native, context.clone()));
                            edges_out.push(read);
                            edge_sources.push(Source {
                                entity: ids.edge(&edge)?,
                                instance,
                            });
                            edge_index.insert(edge.key(), edges_out.len() - 1);
                            edges_out.len() - 1
                        }
                    };
                    edges.push((index, forward == step_io::Orientation::Forward));
                }
                // A face of a void shell used reversed is itself used reversed, its bounds with
                // it (ISO 10303-42 `oriented_face`; OpenCascade's reversed shell composes onto
                // its faces' edges the same way).
                if (bound.orientation() == step_io::Orientation::Forward) == flipped {
                    edges.reverse();
                    for e in &mut edges {
                        e.1 = !e.1;
                    }
                }
                let vertex = if edges.is_empty() {
                    reader.vertex_loop(&bound)
                } else {
                    None
                };
                if edges.is_empty() && vertex.is_none() {
                    return Err(StepError::Incomplete(format!(
                        "face #{} has a loop with no edges or vertex",
                        ids.id(face.key())?
                    )));
                }
                if !vertex.iter().all(geom::usable_point) {
                    return Err(StepError::Unsupported(format!(
                        "face #{}: {}",
                        ids.id(face.key())?,
                        far_vertex()
                    )));
                }
                loops.push(Loop { edges, vertex });
            }
            members.push(out_faces.len());
            // A surface no form resolves stays in the part, unevaluable, and is recorded.
            // Heights along the extrusion are invariant under the instance's
            // rigid placement. Reuse them for the unsampled native geometry.
            let heights = reader.offset_heights(&face, &loops, &edges_out);
            let read = reader.surface(&face, heights)?.filter(Surface::usable);
            let off_sheet = off_selected_sheet(&face, &read, &loops, &edges_out);
            let surface = read.filter(|_| !off_sheet).unwrap_or_else(|| {
                unresolved_faces.push(out_faces.len());
                Surface::Other { kind: "UNRESOLVED" }
            });
            close_cone_at_apex(&surface, &mut loops, &edges_out);
            let (pcurves, splines) = reader.pcurves(&face, &surface, &edge_index, &edges_out);
            pcurve_splines.push(splines);
            if let Some(frame) = reader.surface_raw_frame(&face)? {
                face_frames.insert(out_faces.len(), frame);
            }
            if surface.chart().is_some()
                && let Some(source) = reader.swept_source(&face)?
            {
                swept.insert(out_faces.len(), source);
            }
            if let [outer] = declared_outer.as_slice() {
                outer_bounds.insert(out_faces.len(), *outer);
            }
            let (raw, primary) =
                reader.file_pcurves(&face, &edge_index, out_faces.len(), &mut measure_trims);
            if !primary.is_empty() {
                primary_pcurves.insert(out_faces.len(), primary);
            }
            if !raw.is_empty() {
                file_pcurves.insert(out_faces.len(), raw);
            }
            let placed_face = Face {
                surface,
                reversed: (face.orientation() == step_io::Orientation::Forward) == flipped,
                loops,
                solid: is_solid.then_some(solids.len()),
                pcurves,
                rest_of_ball: [false; 2],
            };
            let native = if reader.placement != IDENTITY {
                let native_reader = Reader {
                    placement: IDENTITY,
                    ..reader
                };
                let mut native = placed_face.clone();
                native.surface = native_reader
                    .surface(&face, heights)?
                    .filter(Surface::usable)
                    .filter(|_| !off_sheet)
                    .unwrap_or(Surface::Other { kind: "UNRESOLVED" });
                let bounds: Vec<_> = face.bounds().collect();
                for (i, lp) in native.loops.iter_mut().enumerate() {
                    if lp.edges.is_empty() {
                        lp.vertex = match bounds.get(i) {
                            Some(bound) => native_reader.vertex_loop(bound),
                            None => native.surface.cone_apex(),
                        };
                    }
                }
                Some(std::sync::Arc::new(native))
            } else {
                None
            };
            if out_faces.len() >= limits::FACES {
                return Err(StepError::Limit(format!(
                    "more than {} faces across the placed instances",
                    limits::FACES
                )));
            }
            out_faces.push(placed_face);
            native_faces.push((native, context.clone()));
            face_sources.push(Source {
                entity: ids.face(&face)?,
                instance,
            });
        }
        drop(vertex_id);
        vertex_count += vertex_index.len();
        if is_solid {
            if let Some(shells) = plain_instances.get(&instance) {
                plain_solids.push((solids.len(), *shells));
            }
            solids.push(Solid { faces: members });
            solid_voids.push(declared_voids[instance].clone());
        }
    }
    if out_faces.is_empty() {
        return Ok(None);
    }
    let placed: Vec<PlacedDefinition> = placed
        .into_iter()
        .map(|(def, placement)| {
            let definition = ids.id(def.key())?;
            Ok(PlacedDefinition {
                definition,
                shape: ids.definition_shape(&def, &rg),
                name: product_name(graph, definition),
                product_id: product_id(graph, definition),
                placement,
            })
        })
        .collect::<Result<_, StepError>>()?;
    let declared_length_unit = crate::pmi::agreed_length_unit(face_sources.iter().map(|source| {
        match instance_of[source.instance] {
            Some(index) => declared_units.definitions.get(&placed[index].definition),
            None => declared_units.faces.get(&source.entity),
        }
        .and_then(Option::as_ref)
    }));
    if let Scope::Sub(_, whole) = scope {
        for s in face_sources.iter_mut().chain(edge_sources.iter_mut()) {
            s.instance = *whole
                .get(s.instance)
                .ok_or_else(|| StepError::Unsupported("instance numbering differs".into()))?;
        }
    }
    let mut part = Part::new(out_faces, edges_out, solids)
        .with_declared_length_unit(declared_length_unit)
        .with_unresolved(unresolved_faces, unresolved_edges)
        .with_sources(face_sources, edge_sources)
        .with_declared_voids(solid_voids)
        .with_line_directions(line_directions)
        .with_conics(conics)
        .with_pcurve_splines(pcurve_splines)
        .with_raw_frames(face_frames, edge_frames)
        .with_swept(swept)
        .with_file_pcurves(
            file_pcurves,
            primary_pcurves,
            (reader.to_mm, reader.to_rad),
            units.precision.map(|p| p * reader.to_mm),
        )
        .with_angle_uncertainty(*angle_uncertainty)
        .with_native_geometry(native_faces, native_edges);
    part.outer_bounds = outer_bounds;
    let native = Reader {
        placement: IDENTITY,
        ..reader
    };
    let mut resolved_trims = std::collections::BTreeMap::new();
    for (edge, selected) in measure_trims {
        let operand = match selected {
            Some(trim) => {
                let carrier = if trim.owners.is_empty() {
                    native
                        .independent_carrier(&trim.surface)?
                        .map(|surface| TrimCarrier::Detached(Box::new(surface)))
                } else {
                    Some(TrimCarrier::Faces(trim.owners))
                };
                carrier.map(|carrier| (carrier, trim.curve))
            }
            None => None,
        };
        resolved_trims.insert(edge, operand);
    }
    part.measure_trims = resolved_trims;
    part.measure_uncertainty = (0..part.faces.len())
        .filter_map(|face| {
            let source = part.face_source(face)?;
            Some((
                face,
                *declared_units.face_uncertainty_mm.get(&source.entity)?,
            ))
        })
        .collect();
    for (solid, shells) in plain_solids {
        leniency::orient(&mut part, solid, shells)?;
    }
    let part = part.repair_import_orientation();
    Ok(Some(Read {
        part,
        instances: instance_of,
        placed,
    }))
}

/// One distinct part of a file: a product definition whose shape holds faces, with the numbering
/// of its faces and edges that PMI anchors to. Faces are numbered as specify-core numbers them
/// (OpenCascade's `TopExp::MapShapes` over the part's own shape, not over a placed instance).
/// Edges are haecceity's own numbering, one per `EDGE_CURVE`, in the order the faces' loops give
/// them: it is not specify-core's, whose edges come after OpenCascade's healing (which adds seam
/// and split edges, and reverses some loops on geometric grounds), so an edge index from
/// specify-core does not carry over; anchor edges by their `#N`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PartDefinition {
    /// The `#N` of its `product_definition` (or `product_definition_with_associated_documents`).
    pub product_definition: u64,
    /// The `#N` of the `product_definition_shape` its shape is represented through, which the
    /// part's shape aspects name as `of_shape`.
    pub shape: u64,
    /// Its display name, as OpenCascade's XCAF gives it and specify-core reports it: the name
    /// of an assembly that holds the part as its only component (an exporter's wrapper round a
    /// solid), else its product's name ([`product_name`]: `PRODUCT.name`, or `PRODUCT.id` when
    /// the name is empty, escapes decoded).
    pub name: String,
    /// Its product's id: `PRODUCT.id`, escapes decoded, as the file states it whatever the
    /// name (empty when the product chain does not resolve). Reported beside the part's index,
    /// which is how a part is identified; it need not be unique (exporters often repeat the
    /// name).
    pub product_id: String,
    /// The declaration of this part's own shape-representation context(s), using the same
    /// agreement rule as [`Part::declared_length_unit`], independently of other parts.
    pub declared_length_unit: Option<crate::pmi::LengthUnit>,
    /// Face index → the `#N` of the `ADVANCED_FACE` (or `FACE_SURFACE`) it was read from.
    pub faces: Vec<u64>,
    /// Edge index → the `#N` of its `EDGE_CURVE`.
    pub edges: Vec<u64>,
    /// Where each instance of the part is placed, in the reader's order.
    pub placements: Vec<PartPlacement>,
    face_index: HashMap<u64, usize>,
    edge_index: HashMap<u64, usize>,
    /// False for a part of a file with no solid or shell ([`read_pmi_part_definitions`]).
    geometry: bool,
}

/// One placement of a part: rows of `[R | t]` with `t` in millimetres, and the instances of the
/// [`Part`] read with it ([`crate::brep::Source::instance`]): one per solid or surface model of
/// the part.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PartPlacement {
    pub placement: Placement,
    pub instances: Vec<usize>,
}

impl PartDefinition {
    /// Whether the part's shape was read: false only for a part of a file with no solid or
    /// shell, read for its PMI by [`read_pmi_part_definitions`], which has no faces or edges
    /// and whose placements name no instance.
    pub fn has_geometry(&self) -> bool {
        self.geometry
    }

    /// The index of the face read from `ADVANCED_FACE` *entity*, if it is one of this part's.
    pub fn face_index(&self, entity: u64) -> Option<usize> {
        self.face_index.get(&entity).copied()
    }

    /// The index of the edge read from `EDGE_CURVE` *entity*, if it is one of this part's.
    pub fn edge_index(&self, entity: u64) -> Option<usize> {
        self.edge_index.get(&entity).copied()
    }
}

/// A product definition that holds others: the relating side of one or more
/// `next_assembly_usage_occurrence`s.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "manifest", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Assembly {
    /// The `#N` of its `product_definition`.
    pub product_definition: u64,
    /// Its product's name ([`product_name`]).
    pub name: String,
    /// Its components, in file order (ascending `#N` of their occurrences).
    pub components: Vec<Component>,
}

/// One component of an [`Assembly`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "manifest", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Component {
    /// The `#N` of the `next_assembly_usage_occurrence` that places it.
    pub occurrence: u64,
    /// The `#N` of the `product_definition` it places.
    pub definition: u64,
}

/// A STEP file read once: its distinct parts and its assemblies, and each part's [`Part`] in
/// its own coordinates ([`StepFile::part`]), or chosen placed bodies ([`StepFile::placed`]),
/// on demand without parsing the file again.
#[non_exhaustive]
pub struct StepFile {
    parsed: Parsed,
    index: std::sync::OnceLock<PartIndex>,
    /// The distinct parts, as [`read_part_definitions`] gives them.
    pub parts: Vec<PartDefinition>,
    /// The assemblies, depth first from the roots (the assemblies no occurrence places,
    /// ascending `#N`), each where it is first met, as specify-core visits XCAF's assembly
    /// labels.
    pub assemblies: Vec<Assembly>,
}

impl StepFile {
    /// Reads `bytes`; refused as [`read_part_definitions`] refuses.
    pub fn read(bytes: &[u8]) -> Result<StepFile, StepError> {
        let parsed = Parsed::new(bytes)?;
        let assemblies = assemblies(&parsed.graph)?;
        let parts = part_definitions(
            build(&parsed, Scope::Placed)?,
            &assemblies,
            &parsed.declared_units,
        )?;
        Ok(StepFile {
            parsed,
            index: std::sync::OnceLock::new(),
            parts,
            assemblies,
        })
    }

    /// Part *index* of [`StepFile::parts`] in its own coordinates, as [`read_part`] reads it.
    /// Panics if there is no such part, as indexing does.
    pub fn part(&self, index: usize) -> Result<Part, StepError> {
        let def = &self.parts[index];
        // Read from a document of just this part's entities, so the cost follows the part and
        // not the file. Whatever that cannot reproduce exactly is read from the whole file.
        if let Some(part) = self.own_document(def).and_then(|doc| {
            let whole = def.placements.first()?.instances.as_slice();
            let part = build(&doc, Scope::Sub(def.product_definition, whole))
                .ok()?
                .part;
            check_own(&part, def).ok()?;
            // The document carries only the file's first unit context. If step-io takes the
            // file's units from another (the first one was dropped, say), the units differ.
            (part.file_units() == Some(self.index.get()?.scales)).then_some(())?;
            // The edges are as the whole file's read found them (as a set: a repair of
            // inverted shells can reorder them).
            let mut edges: Vec<u64> = (0..part.edges.len())
                .filter_map(|e| part.edge_source(e).map(|s| s.entity))
                .collect();
            edges.sort_unstable();
            edges.dedup();
            let mut want = def.edges.clone();
            want.sort_unstable();
            (edges == want).then_some(())?;
            Some(part)
        }) {
            return Ok(part);
        }
        own_part(&self.parsed, def)
    }

    /// The entities that make `def` readable on its own, parsed as a file: its product
    /// definition chain, its shape representations (with those they relate to) and everything
    /// they reach, and the file's own unit context, which sets the units of every read.
    fn own_document(&self, def: &PartDefinition) -> Option<Parsed<step_io::parser::Graph>> {
        let graph = &self.parsed.graph;
        let index = self
            .index
            .get_or_init(|| PartIndex::new(graph, unit_scales(&self.parsed.model.scene().units())));
        let mut seen = std::collections::BTreeSet::new();
        let mut stack: Vec<u64> = index.units.clone();
        stack.push(def.product_definition);
        for pds in index.pds_of_pd.get(&def.product_definition)? {
            stack.push(*pds);
            stack.extend(index.sdr_of_pds.get(pds).into_iter().flatten());
        }
        while let Some(id) = stack.pop() {
            if seen.contains(&id) {
                continue;
            }
            let Some(e) = graph.record(id) else {
                continue;
            };
            seen.insert(id);
            let mut refs = Vec::new();
            raw_references(&e, &mut refs);
            for r in refs {
                // A representation's relationships bring in the representation they relate it to.
                if let Some(links) = index.srr_of_rep.get(&r) {
                    stack.extend(links);
                }
                stack.push(r);
            }
            if let Some(links) = index.srr_of_rep.get(&id) {
                stack.extend(links);
            }
        }
        let mut text = b"ISO-10303-21;\nHEADER;\n".to_vec();
        for h in &graph.header {
            text.extend_from_slice(crate::p21::encode(h).ok()?.as_bytes());
            text.extend_from_slice(b";\n");
        }
        text.extend_from_slice(b"ENDSEC;\nDATA;\n");
        for id in seen {
            let e = graph.record(id)?;
            text.extend_from_slice(format!("#{id}={};\n", crate::p21::encode(&e).ok()?).as_bytes());
        }
        text.extend_from_slice(b"ENDSEC;\nEND-ISO-10303-21;\n");
        let (model, report) = step_io::read(text.as_slice()).ok()?;
        let graph = step_io::parser::parse(text.as_slice()).ok()?;
        Some(Parsed {
            model,
            report,
            plain_voids: self.parsed.plain_voids.clone(),
            graph,
            declared_units: self.parsed.declared_units.clone(),
            angle_uncertainty: self.parsed.angle_uncertainty,
        })
    }

    /// Read the placed bodies selected by their whole-file [`Source::instance`] numbers,
    /// as [`read_step`] places them. These are body-instance numbers, not indices into
    /// [`Self::parts`]; a part definition can have several bodies and placements.
    ///
    /// Every retained face and edge keeps its original source entity and instance number.
    /// Local face, edge, vertex and solid indices are rebuilt, including unresolved-face
    /// and unresolved-edge indices. Geometry stays in file coordinates, without merging
    /// coincident bodies or deciding which copies a caller should keep.
    ///
    /// `keep` is a set: duplicates are ignored and the result follows whole-file traversal
    /// order, regardless of selection order. An empty selection or any unknown instance
    /// number returns [`StepError::Unsupported`]. The parsed file is reused; the selected
    /// geometry is built afresh and existing parts are not changed.
    pub fn placed(&self, keep: &[usize]) -> Result<Part, StepError> {
        build(&self.parsed, Scope::Selected(keep)).map(|read| read.part)
    }
}

/// One distinct part of a file (*part*, from [`read_part_definitions`] of the same bytes) as a
/// [`Part`] in its own coordinates: its shape where it is first placed, read with no placement
/// applied, so a part placed several times, or placed away from the origin, is read once as its
/// shape representation states it. Faces are in `part.faces` order and edges in the order its
/// loops first use them; each face and edge keeps its source (`Source::instance` is the
/// instance's number in the whole file's read, one of `part.placements[0].instances`) and the
/// unresolved faces and edges are recorded as [`read_step`] records them. No placement is
/// inverted, so none needs to be invertible. Refused, naming the part, when its product
/// definition is not placed in the file or a face of *part* is not read exactly once.
pub fn read_part(bytes: &[u8], part: &PartDefinition) -> Result<Part, StepError> {
    own_part(&Parsed::new(bytes)?, part)
}

/// Parsed geometry shared by all callout-bearing parts of one PMI write. Unlike StepFile,
/// the caller already has checked part definitions, so no placed assembly is rebuilt.
pub(crate) struct PartReader(Parsed);
impl PartReader {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, StepError> {
        Parsed::new(bytes).map(Self)
    }
    pub(crate) fn part(&self, def: &PartDefinition) -> Result<Part, StepError> {
        own_part(&self.0, def)
    }
}

/// The reverse links [`StepFile::part`] needs to find one product's entities, built once per file.
struct PartIndex {
    /// `PRODUCT_DEFINITION_SHAPE`s of each product definition.
    pds_of_pd: HashMap<u64, Vec<u64>>,
    /// `SHAPE_DEFINITION_REPRESENTATION`s of each `PRODUCT_DEFINITION_SHAPE`.
    sdr_of_pds: HashMap<u64, Vec<u64>>,
    /// `SHAPE_REPRESENTATION_RELATIONSHIP`s naming each representation.
    srr_of_rep: HashMap<u64, Vec<u64>>,
    /// The first unit contexts of each kind, which step-io takes for the file's units.
    units: Vec<u64>,
    /// The whole file's length-to-millimetre and angle-to-radian factors.
    scales: (f64, f64),
}

impl PartIndex {
    fn new(entities: &impl RecordGraph, scales: (f64, f64)) -> Self {
        let reference = |a: Option<&Attribute>| match a {
            Some(Attribute::EntityRef(n)) => Some(*n),
            _ => None,
        };
        let mut index = PartIndex {
            pds_of_pd: HashMap::new(),
            sdr_of_pds: HashMap::new(),
            srr_of_rep: HashMap::new(),
            units: Vec::new(),
            scales,
        };
        let (mut complex, mut simple) = (None, None);
        for id in entities.ids() {
            let e = entities.indexed_record(id);
            match e.as_ref() {
                RawEntity::Simple {
                    name, attributes, ..
                } => match name.as_str() {
                    "PRODUCT_DEFINITION_SHAPE" => {
                        if let Some(pd) = reference(attributes.get(2)) {
                            index.pds_of_pd.entry(pd).or_default().push(id);
                        }
                    }
                    "SHAPE_DEFINITION_REPRESENTATION" => {
                        if let Some(pds) = reference(attributes.first()) {
                            index.sdr_of_pds.entry(pds).or_default().push(id);
                        }
                    }
                    "SHAPE_REPRESENTATION_RELATIONSHIP" => {
                        for rep in [2, 3]
                            .into_iter()
                            .filter_map(|i| reference(attributes.get(i)))
                        {
                            index.srr_of_rep.entry(rep).or_default().push(id);
                        }
                    }
                    "GLOBAL_UNIT_ASSIGNED_CONTEXT" => {
                        simple.get_or_insert(id);
                    }
                    _ => {}
                },
                RawEntity::Complex { parts, .. } => {
                    if parts
                        .iter()
                        .any(|p| p.name == "GLOBAL_UNIT_ASSIGNED_CONTEXT")
                    {
                        complex.get_or_insert(id);
                    }
                }
            }
        }
        index.units = complex.into_iter().chain(simple).collect();
        index
    }
}

/// Every entity `e` names.
fn raw_references(e: &RawEntity, out: &mut Vec<u64>) {
    fn walk(a: &Attribute, out: &mut Vec<u64>) {
        match a {
            Attribute::EntityRef(n) => out.push(*n),
            Attribute::List(v) => v.iter().for_each(|a| walk(a, out)),
            Attribute::Typed { value, .. } => walk(value, out),
            _ => {}
        }
    }
    match e {
        RawEntity::Simple { attributes, .. } => attributes.iter().for_each(|a| walk(a, out)),
        RawEntity::Complex { parts, .. } => parts
            .iter()
            .flat_map(|p| &p.attributes)
            .for_each(|a| walk(a, out)),
    }
}

fn own_part(parsed: &Parsed<impl RecordGraph>, def: &PartDefinition) -> Result<Part, StepError> {
    let part = build(parsed, Scope::Own(def.product_definition))
        .map_err(|e| {
            StepError::Unsupported(format!(
                "part #{} ({}): {e}",
                def.product_definition, def.name
            ))
        })?
        .part;
    check_own(&part, def)?;
    Ok(part)
}

/// Checks a part read in its own frame against its definition: each face once, in order.
fn check_own(part: &Part, def: &PartDefinition) -> Result<(), StepError> {
    let refuse = |why: String| {
        StepError::Unsupported(format!(
            "part #{} ({}): {why}",
            def.product_definition, def.name
        ))
    };
    let mut read: HashMap<u64, usize> = HashMap::new();
    for f in 0..part.faces.len() {
        if let Some(s) = part.face_source(f) {
            *read.entry(s.entity).or_default() += 1;
        }
    }
    for (index, entity) in def.faces.iter().enumerate() {
        let n = read.get(entity).copied().unwrap_or(0);
        if n != 1 {
            return Err(refuse(format!(
                "face {index} (#{entity}) is read {n} times, not once"
            )));
        }
    }
    let in_order = part.faces.len() == def.faces.len()
        && (0..part.faces.len())
            .all(|f| part.face_source(f).map(|s| s.entity) == Some(def.faces[f]));
    if !in_order {
        return Err(refuse(format!(
            "its shape reads {} faces, not its {} in their order",
            part.faces.len(),
            def.faces.len()
        )));
    }
    Ok(())
}

/// A product definition's product name as OpenCascade's XCAF names its label:
/// `PRODUCT_DEFINITION.formation` → `PRODUCT_DEFINITION_FORMATION.of_product` →
/// `PRODUCT.name`, or `PRODUCT.id` when the name is empty (NIST FTC-08 and CTC-04 state their
/// title as the id), with escapes decoded by step-io. Malformed escapes are retained
/// by the parser (a name is never refused for that); empty when the
/// chain does not resolve.
fn product_name(graph: &impl RecordGraph, definition: u64) -> String {
    let [id, name] = product_texts(graph, definition);
    if name.is_empty() { id } else { name }
}

/// A product definition's `PRODUCT.id`, through the same chain as [`product_name`] and decoded
/// the same way; empty when the chain does not resolve.
fn product_id(graph: &impl RecordGraph, definition: u64) -> String {
    let [id, _] = product_texts(graph, definition);
    id
}

/// `[PRODUCT.id, PRODUCT.name]` of a product definition (see [`product_name`]).
fn product_texts(graph: &impl RecordGraph, definition: u64) -> [String; 2] {
    let attribute = |id: u64, index: usize| graph.attribute_at(id, None, &[index]);
    let reference = |id: u64, index: usize| match attribute(id, index)? {
        Attribute::EntityRef(r) => Some(r),
        _ => None,
    };
    let Some(product) = reference(definition, 2).and_then(|formation| reference(formation, 2))
    else {
        return [String::new(), String::new()];
    };
    let text = |index: usize| match attribute(product, index) {
        Some(Attribute::String(raw)) => raw,
        _ => String::new(),
    };
    [text(0), text(1)]
}

// The assembly skeleton retained by the manifest. A placement frame is
// geometry: only frames reached from the assembly or a shape matter.
fn is_assembly(n: &str) -> bool {
    matches!(
        n,
        "PRODUCT"
            | "PRODUCT_DEFINITION"
            | "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS"
            | "PRODUCT_DEFINITION_FORMATION"
            | "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"
            | "PRODUCT_DEFINITION_SHAPE"
            | "SHAPE_DEFINITION_REPRESENTATION"
            | "NEXT_ASSEMBLY_USAGE_OCCURRENCE"
            | "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"
            | "ITEM_DEFINED_TRANSFORMATION"
            | "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION"
            | "REPRESENTATION_RELATIONSHIP"
            | "SHAPE_REPRESENTATION_RELATIONSHIP"
    )
}

// An occurrence can place a part without a context-dependent representation.
// Losing either end silently changes the number of instances in the scene.
fn check_assembly_links(
    record: &RawEntity,
    present: impl Fn(u64) -> bool,
) -> Result<(), StepError> {
    let structural = match record {
        RawEntity::Simple { name, .. } => is_assembly(name),
        RawEntity::Complex { parts, .. } => parts.iter().any(|p| is_assembly(&p.name)),
    };
    if structural {
        let mut refs = Vec::new();
        raw_references(record, &mut refs);
        if let Some(target) = refs.into_iter().find(|&id| !present(id)) {
            return Err(StepError::Incomplete(format!(
                "assembly record #{} references missing entity #{target}",
                record.id()
            )));
        }
    }
    Ok(())
}

/// The file's assemblies (see [`StepFile::assemblies`]).
fn assemblies(graph: &impl RecordGraph) -> Result<Vec<Assembly>, StepError> {
    use std::collections::{BTreeMap, HashSet};
    let reference = |a: Option<&Attribute>| match a {
        Some(Attribute::EntityRef(n)) => Some(*n),
        _ => None,
    };
    // Assembly → its components, in file order (the graph iterates ids ascending).
    let mut components: BTreeMap<u64, Vec<Component>> = BTreeMap::new();
    let mut placed = HashSet::new();
    for occurrence in graph.ids() {
        if graph.kind(occurrence) != Some("NEXT_ASSEMBLY_USAGE_OCCURRENCE") {
            continue;
        }
        let entity = graph.indexed_record(occurrence);
        if let RawEntity::Simple {
            name, attributes, ..
        } = entity.as_ref()
            && name == "NEXT_ASSEMBLY_USAGE_OCCURRENCE"
            && let (Some(relating), Some(definition)) =
                (reference(attributes.get(3)), reference(attributes.get(4)))
        {
            components.entry(relating).or_default().push(Component {
                occurrence,
                definition,
            });
            placed.insert(definition);
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<u64> = components
        .keys()
        .copied()
        .filter(|k| !placed.contains(k))
        .rev()
        .collect();
    while let Some(definition) = stack.pop() {
        let Some(children) = components.get(&definition) else {
            continue;
        };
        if !seen.insert(definition) {
            continue;
        }
        stack.extend(children.iter().rev().map(|c| c.definition));
        out.push(Assembly {
            product_definition: definition,
            name: product_name(graph, definition),
            components: children.clone(),
        });
    }
    // A component unreachable from every root belongs to, or descends
    // from, a cycle of product-definition usages.
    if seen.len() != components.len() {
        return Err(StepError::Unsupported(
            "assembly cycle unreachable from any root".into(),
        ));
    }
    Ok(out)
}

/// The distinct parts of a STEP file, in specify-core's order (depth first through the assembly
/// from its roots, each part where it is first placed; a part placed twice is one part with two
/// placements), each with its faces and edges numbered as in its own shape. Refused when a shape
/// with faces belongs to no product definition (nothing to anchor its PMI to), or a part's
/// product definition has not exactly one represented `product_definition_shape`.
/// [`StepFile::read`] gives the same parts with the assemblies, and each part's [`Part`].
pub fn read_part_definitions(bytes: &[u8]) -> Result<Vec<PartDefinition>, StepError> {
    StepFile::read(bytes).map(|file| file.parts)
}

/// The distinct parts of a STEP file for reading its PMI. A file with a solid or shell gives
/// exactly [`read_part_definitions`]'s parts. A file with no solid or shell that carries
/// semantic PMI (refused by [`read_part_definitions`]) gives its parts without geometry
/// ([`PartDefinition::has_geometry`] false): each product definition placed in the file that
/// places no other, in the same order and named the same way, with no faces or edges. A file
/// with neither is refused as [`read_part_definitions`] refuses it.
pub fn read_pmi_part_definitions(bytes: &[u8]) -> Result<Vec<PartDefinition>, StepError> {
    let parsed = Parsed::new(bytes)?;
    let assemblies = assemblies(&parsed.graph)?;
    match build_any(&parsed, Scope::Placed)? {
        Some(read) => part_definitions(read, &assemblies, &parsed.declared_units),
        None if semantic_pmi_items(&parsed.graph) > 0 => {
            let parts = bare_part_definitions(&parsed, &assemblies)?;
            if parts.is_empty() {
                return Err(no_faces(&parsed.graph));
            }
            Ok(parts)
        }
        None => Err(no_faces(&parsed.graph)),
    }
}

/// The parts of a file with no solid or shell (see [`read_pmi_part_definitions`]).
fn bare_part_definitions(
    parsed: &Parsed,
    assemblies: &[Assembly],
) -> Result<Vec<PartDefinition>, StepError> {
    let Parsed {
        model,
        report,
        graph,
        declared_units,
        ..
    } = parsed;
    let ids = FileIds::new(graph, model, report);
    let scene = model.scene();
    let (to_mm, _) = unit_scales(&scene.units());
    let (mut solids, mut placed, mut paths) = (Vec::new(), Vec::new(), PlacementPaths::default());
    for root in scene.root_definitions() {
        collect_instances(
            root,
            IDENTITY,
            to_mm,
            &mut solids,
            &mut placed,
            0,
            &mut paths,
        )?;
    }
    let rg = model.ref_graph();
    let mut part_of_definition: HashMap<u64, usize> = HashMap::new();
    let mut parts: Vec<PartDefinition> = Vec::new();
    for (def, placement) in placed {
        if def.occurrences().next().is_some() {
            continue;
        }
        let definition = ids.id(def.key())?;
        let placement = PartPlacement {
            placement,
            instances: Vec::new(),
        };
        if let Some(&known) = part_of_definition.get(&definition) {
            parts[known].placements.push(placement);
            continue;
        }
        let name = product_name(graph, definition);
        let shape = ids
            .definition_shape(&def, &rg)
            .map_err(|why| StepError::Unsupported(format!("part #{definition} ({name}): {why}")))?;
        let name = assemblies
            .iter()
            .find(|a| {
                matches!(a.components[..], [ref c] if c.definition == definition)
                    && !a.name.is_empty()
            })
            .map_or(name, |a| a.name.clone());
        part_of_definition.insert(definition, parts.len());
        parts.push(PartDefinition {
            product_definition: definition,
            shape,
            name,
            product_id: product_id(graph, definition),
            declared_length_unit: declared_units
                .definitions
                .get(&definition)
                .cloned()
                .flatten(),
            faces: Vec::new(),
            edges: Vec::new(),
            placements: vec![placement],
            face_index: HashMap::new(),
            edge_index: HashMap::new(),
            geometry: false,
        });
    }
    Ok(parts)
}

/// The distinct parts of a whole file's read (see [`read_part_definitions`]), each named after
/// an assembly of `assemblies` that holds it alone, if one does.
fn part_definitions(
    read: Read,
    assemblies: &[Assembly],
    declared_units: &crate::pmi::DeclaredUnits,
) -> Result<Vec<PartDefinition>, StepError> {
    let Read {
        part,
        instances,
        placed,
    } = read;
    if let Some(orphan) = instances.iter().position(Option::is_none) {
        return Err(StepError::Unsupported(format!(
            "instance {orphan} of the file's shapes belongs to no product definition"
        )));
    }
    // Each lookup below is built once for the file, not searched per part: a file of many
    // parts would otherwise cost every part a pass over every instance, face, part and assembly.
    let mut instances_of: Vec<Vec<usize>> = vec![Vec::new(); placed.len()];
    for (i, owner) in instances.iter().enumerate() {
        if let Some(&index) = owner.as_ref() {
            instances_of[index].push(i);
        }
    }
    let mut faces_of_instance: Vec<Vec<usize>> = vec![Vec::new(); instances.len()];
    for f in 0..part.faces.len() {
        if let Some(s) = part.face_source(f)
            && let Some(faces) = faces_of_instance.get_mut(s.instance)
        {
            faces.push(f);
        }
    }
    let mut sole_component_name: HashMap<u64, &str> = HashMap::new();
    for a in assemblies {
        if let [c] = a.components[..]
            && !a.name.is_empty()
        {
            sole_component_name.entry(c.definition).or_insert(&a.name);
        }
    }
    let mut part_of_definition: HashMap<u64, usize> = HashMap::new();
    let mut parts: Vec<PartDefinition> = Vec::new();
    for (index, def) in placed.iter().enumerate() {
        let mine = std::mem::take(&mut instances_of[index]);
        if mine.is_empty() {
            continue;
        }
        let placement = PartPlacement {
            placement: def.placement,
            instances: mine.clone(),
        };
        if let Some(&known) = part_of_definition.get(&def.definition) {
            parts[known].placements.push(placement);
            continue;
        }
        let shape = def.shape.clone().map_err(|why| {
            StepError::Unsupported(format!("part #{} ({}): {why}", def.definition, def.name))
        })?;
        let mut ours: Vec<usize> = mine
            .iter()
            .flat_map(|&i| faces_of_instance[i].iter().copied())
            .collect();
        ours.sort_unstable();
        let faces: Vec<u64> = ours
            .iter()
            .filter_map(|&f| part.face_source(f).map(|s| s.entity))
            .collect();
        // Edges as OpenCascade's explorer meets them: face by face, loop by loop, a loop's edges
        // in the order the file lists them, backwards when the bound's orientation differs from
        // the face's `same_sense` (a loop's edges here are already backwards when its bound is
        // used reversed, and again when its face is, in a void shell used reversed: so backwards
        // exactly when the face is reversed); an edge two faces or two of the part's solids
        // share is one edge.
        let mut edges: Vec<u64> = Vec::new();
        let mut edge_index = HashMap::new();
        for &f in &ours {
            let in_order = |l: &Loop| -> Vec<usize> {
                let order = l.edges.iter().map(|&(e, _)| e);
                if !part.faces[f].reversed {
                    order.collect()
                } else {
                    order.rev().collect()
                }
            };
            for e in part.faces[f].loops.iter().flat_map(in_order) {
                if let Some(s) = part.edge_source(e)
                    && !edge_index.contains_key(&s.entity)
                {
                    edge_index.insert(s.entity, edges.len());
                    edges.push(s.entity);
                }
            }
        }
        let face_index = faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
        // Named after the first assembly (in visiting order) that holds it alone and has a
        // name, as specify-core's `_part_name` names it.
        let name = sole_component_name
            .get(&def.definition)
            .map_or_else(|| def.name.clone(), |&name| name.to_string());
        part_of_definition.insert(def.definition, parts.len());
        parts.push(PartDefinition {
            product_definition: def.definition,
            shape,
            name,
            product_id: def.product_id.clone(),
            declared_length_unit: declared_units
                .definitions
                .get(&def.definition)
                .cloned()
                .flatten(),
            faces,
            edges,
            placements: vec![placement],
            face_index,
            edge_index,
            geometry: true,
        });
    }
    Ok(parts)
}

/// Refuses a file whose shapes lost entities when step-io read it: an entity a shape
/// representation reaches through its items that is missing from the file or was dropped
/// (malformed, or of a type step-io does not model), or a shape representation dropped itself.
/// Entities no shape reaches (presentation, PMI) may be dropped without harm.
fn refuse_dropped_shapes(
    graph: &impl RecordGraph,
    report: &step_io::Report,
    complex_drops: &[(u64, String)],
) -> Result<(), StepError> {
    use crate::p21::{Attribute, RawEntity};
    use std::collections::{BTreeSet, HashSet};

    fn refs(a: &Attribute, out: &mut Vec<u64>) {
        match a {
            Attribute::EntityRef(n) => out.push(*n),
            Attribute::List(l) => l.iter().for_each(|x| refs(x, out)),
            Attribute::Typed { value, .. } => refs(value, out),
            _ => {}
        }
    }
    fn name(e: &RawEntity) -> String {
        match e {
            RawEntity::Simple { name, .. } => name.clone(),
            RawEntity::Complex { parts, .. } => {
                let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
                format!("({})", names.join(" "))
            }
        }
    }

    if report.dropped.is_empty() && complex_drops.is_empty() {
        return Ok(());
    }
    let dropped: HashMap<u64, (step_io::DropKind, &str)> = complex_drops
        .iter()
        .map(|(id, detail)| {
            (
                *id,
                (step_io::DropKind::NonstandardReference, detail.as_str()),
            )
        })
        .chain(
            report
                .dropped
                .iter()
                .map(|(id, r)| (*id, (r.kind.clone(), r.detail.as_str()))),
        )
        .collect();
    let (mut lost, mut missing) = (BTreeSet::new(), BTreeSet::new());
    let mut stack = Vec::new();
    for id in graph.ids() {
        let entity = graph.indexed_record(id);
        // A representation's items, not its context: units and tolerances are not shapes.
        let items = match entity.as_ref() {
            RawEntity::Simple {
                name, attributes, ..
            } if name.ends_with("SHAPE_REPRESENTATION") => attributes.get(1),
            RawEntity::Complex { parts, .. }
                if parts
                    .iter()
                    .any(|p| p.name.ends_with("SHAPE_REPRESENTATION")) =>
            {
                parts
                    .iter()
                    .find(|p| p.name == "REPRESENTATION")
                    .and_then(|p| p.attributes.get(1))
            }
            _ => continue,
        };
        if dropped.contains_key(&id) {
            lost.insert(id);
        }
        if let Some(items) = items {
            refs(items, &mut stack);
        }
    }
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(entity) = graph.record(id) else {
            missing.insert(id);
            continue;
        };
        if dropped.contains_key(&id) {
            lost.insert(id);
        }
        match entity.as_ref() {
            RawEntity::Simple { attributes, .. } => {
                attributes.iter().for_each(|a| refs(a, &mut stack))
            }
            RawEntity::Complex { parts, .. } => parts
                .iter()
                .flat_map(|p| &p.attributes)
                .for_each(|a| refs(a, &mut stack)),
        }
    }
    if lost.is_empty() && missing.is_empty() {
        return Ok(());
    }
    // Name the causes: the missing entities, and the dropped ones not dropped merely because
    // something they refer to was.
    let mut causes: Vec<String> = missing
        .iter()
        .map(|id| format!("#{id} is referenced but not in the file"))
        .collect();
    causes.extend(lost.iter().filter_map(|id| {
        let reason = &dropped[id];
        (reason.0 != step_io::DropKind::Cascade).then(|| {
            format!(
                "#{id} {} was dropped ({:?}: {})",
                name(&graph.indexed_record(*id)),
                reason.0,
                reason.1
            )
        })
    }));
    if causes.is_empty() {
        causes.extend(
            lost.iter()
                .map(|id| format!("#{id} {} was dropped", name(&graph.indexed_record(*id)))),
        );
    }
    let shown = causes.len().min(5);
    let more = if causes.len() > shown {
        format!(" and {} more", causes.len() - shown)
    } else {
        String::new()
    };
    Err(StepError::Incomplete(format!(
        "{}{more} ({} shape entities lost)",
        causes[..shown].join("; "),
        lost.len()
    )))
}

/// A cone face bounded by a single loop running round the axis (a drill point written as just
/// its rim circle, with no seam and no `VERTEX_LOOP`) can only be the part of the cone between
/// that loop and the apex — the other side is unbounded. OpenCascade's import completes it with
/// a seam and a degenerate edge at the apex; here it gets the apex's vertex loop, the form such
/// a face takes when the file writes it out, so its domain, area and bounds reach the apex.
fn close_cone_at_apex(surface: &Surface, loops: &mut Vec<Loop>, edges: &[Edge]) {
    let (Surface::Cone { frame, .. }, Some(apex)) = (surface, surface.cone_apex()) else {
        return;
    };
    if loops
        .iter()
        .any(|lp| lp.vertex.is_some() || lp.edges.is_empty())
    {
        return;
    }
    // A loop that already reaches the apex (along a seam, as OpenCascade writes a cone) bounds
    // the face there itself.
    let reach = frame.to_local(apex)[2].abs().max(1.0) * 1e-7;
    if loops.iter().flat_map(|lp| &lp.edges).any(|&(e, _)| {
        edges[e]
            .samples
            .iter()
            .any(|&p| geom::dist(p, apex) < reach)
    }) {
        return;
    }
    // Turns round the axis: the swept angle of the loop's samples, each step taken the short
    // way round.
    let turns = |lp: &Loop| {
        let angles: Vec<f64> = lp
            .edges
            .iter()
            .flat_map(|&(e, forward)| {
                let samples = &edges[e].samples;
                let ordered: Box<dyn Iterator<Item = &V3>> = if forward {
                    Box::new(samples.iter())
                } else {
                    Box::new(samples.iter().rev())
                };
                ordered.map(|&p| {
                    let l = frame.to_local(p);
                    l[1].atan2(l[0])
                })
            })
            .collect();
        let swept: f64 = angles
            .iter()
            .zip(angles.iter().cycle().skip(1))
            .map(|(a, b)| {
                let d = b - a;
                d - std::f64::consts::TAU * (d / std::f64::consts::TAU).round()
            })
            .sum();
        (swept / std::f64::consts::TAU).round() != 0.0
    };
    if loops.iter().filter(|lp| turns(lp)).count() == 1 {
        loops.push(Loop {
            edges: Vec::new(),
            vertex: Some(apex),
        });
    }
}

/// Read a STEP file from disk, transparently gunzipping `*.gz`.
pub fn read_step_file(path: &std::path::Path) -> Result<Part, Box<dyn std::error::Error>> {
    Ok(read_step_owned(step_file_bytes(path)?)?)
}

/// [`read_step_file`] moved by *outer* (see [`read_step_placed`]).
pub fn read_step_file_placed(
    path: &std::path::Path,
    outer: &Placement,
) -> Result<Part, Box<dyn std::error::Error>> {
    Ok(read_step_placed_owned(step_file_bytes(path)?, outer)?)
}

/// A STEP file's bytes, gunzipped when the name ends in `.gz`.
fn step_file_bytes(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    decode_step_file_bytes(path, std::fs::read(path)?)
}

/// Decode a file's byte snapshot, gunzipping only when its path ends in `.gz` (in any case).
/// Callers can hash the original bytes before consuming them here, without rereading the file.
pub fn decode_step_file_bytes(path: &std::path::Path, bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gz"))
    {
        use std::io::Read;
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut out)?;
        Ok(out)
    } else {
        Ok(bytes)
    }
}

impl Assembly {
    pub fn new(product_definition: u64, name: String, components: Vec<Component>) -> Self {
        Self {
            product_definition,
            name,
            components,
        }
    }
}
impl Component {
    pub fn new(occurrence: u64, definition: u64) -> Self {
        Self {
            occurrence,
            definition,
        }
    }
}

/// Whether a torus face cannot be read as its torus: a `DEGENERATE_TOROIDAL_SURFACE` with
/// `select_outer` false (the inner sheet, which the torus integrator does not measure), or a
/// `TOROIDAL_SURFACE` or `DEGENERATE_TOROIDAL_SURFACE` with some edge sample nearer the inner sheet
/// than the outer (#598, #613). The outer sheet (major + minor·cos v ≥ 0) is
/// (ρ − major)² + z² = minor², the inner (ρ + major)² + z² = minor²; the inner exists only when
/// minor ≥ major, and the two meet only on the axis.
fn off_selected_sheet(
    face: &StepFace<'_>,
    surface: &Option<Surface>,
    loops: &[Loop],
    edges: &[Edge],
) -> bool {
    let select_outer = match face.surface().kind() {
        SurfaceKind::DegenerateToroidal(t) => t.select_outer,
        SurfaceKind::Toroidal(_) => true,
        _ => return false,
    };
    let Some(Surface::Torus {
        frame,
        major,
        minor,
    }) = surface
    else {
        return false;
    };
    if !select_outer {
        return true;
    }
    if minor < major {
        return false;
    }
    // A sample nearer the inner sheet than the outer is on the inner one, even when the edge
    // curve sits off the surface (B-spline intersection edges can be 1e-5 away); the small
    // margin only keeps rounding on the outer sheet from counting.
    let margin = 1e-12 * minor.max(1.0);
    let sheet = |p: V3, sign: f64| {
        let q = geom::sub(p, frame.origin);
        let z = geom::dot(q, frame.z);
        let rho = geom::norm(geom::sub(q, geom::scale(frame.z, z)));
        ((rho - sign * major).hypot(z) - minor).abs()
    };
    loops
        .iter()
        .flat_map(|lp| &lp.edges)
        .flat_map(|&(i, _)| &edges[i].samples)
        .any(|&p| sheet(p, -1.0) + margin < sheet(p, 1.0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_gz_name_is_gunzipped_in_any_case() {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"ISO-10303-21;").unwrap();
        let gz = gz.finish().unwrap();
        for name in ["a.step.gz", "A.STP.GZ", "a.step.Gz"] {
            let text = super::decode_step_file_bytes(std::path::Path::new(name), gz.clone());
            assert_eq!(text.unwrap(), b"ISO-10303-21;", "{name}");
        }
        let plain = super::decode_step_file_bytes(std::path::Path::new("a.step"), b"x".to_vec());
        assert_eq!(plain.unwrap(), b"x");
    }

    #[cfg(feature = "presentation")]
    #[test]
    fn pmi_writer_shares_one_geometry_parse_between_parts() {
        use crate::{
            p21::Document,
            pmi::{
                self, PartId,
                write::{Mode, PresentationPolicy},
            },
        };
        use std::io::Read;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../tests/fixtures/ap242/write-presentation/assembly_plate_pin_intent.step.gz",
        );
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
            .read_to_end(&mut bytes)
            .unwrap();
        let defs = super::read_part_definitions(&bytes).unwrap();
        let doc = Document::parse(bytes).unwrap();
        let read = pmi::read(&doc, &defs).unwrap();
        assert_eq!(defs.len(), 2);
        assert!(read.parts.iter().all(|p| !p.dimensions.is_empty()));
        let requests: Vec<_> = read
            .parts
            .into_iter()
            .enumerate()
            .map(|(i, p)| (PartId(i), p))
            .collect();
        let before = super::GEOMETRY_PARSES.with(std::cell::Cell::get);
        pmi::write(
            &doc,
            &defs,
            &requests,
            Mode::Replace,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        assert_eq!(
            super::GEOMETRY_PARSES.with(std::cell::Cell::get) - before,
            1,
            "all callout-bearing parts must share one parse, not one parse per part"
        );
    }
    use super::*;
    use crate::hlr::{Plane, Unresolved, View, project, section};

    #[test]
    fn selected_bodies_reuse_the_files_geometry_parse() {
        let bytes = std::fs::read(fixture("ap242/assembly/assembly.step")).unwrap();
        let before = GEOMETRY_PARSES.with(std::cell::Cell::get);
        let file = StepFile::read(&bytes).unwrap();
        file.placed(&[0, 2]).unwrap();
        file.placed(&[1]).unwrap();
        file.part(1).unwrap();
        assert_eq!(GEOMETRY_PARSES.with(std::cell::Cell::get) - before, 1);
    }

    /// Every part of `bytes` read by `StepFile::part` comes from its own document (the
    /// fast path, not the whole-file fallback) and equals the part the whole file's read gives.
    fn assert_parts_from_own_documents(label: &str, bytes: &[u8]) {
        let file = StepFile::read(bytes).unwrap();
        for (index, def) in file.parts.iter().enumerate() {
            let doc = file
                .own_document(def)
                .unwrap_or_else(|| panic!("{label} part {index}: no own document"));
            let whole = def.placements[0].instances.as_slice();
            let fast = build(&doc, Scope::Sub(def.product_definition, whole))
                .unwrap_or_else(|e| panic!("{label} part {index}: {e}"))
                .part;
            let slow = own_part(&file.parsed, def).unwrap();
            let again = file.part(index).unwrap();
            for part in [&fast, &again] {
                assert_eq!(
                    format!("{:?}", part.faces),
                    format!("{:?}", slow.faces),
                    "{label} part {index} faces"
                );
                assert_eq!(
                    format!("{:?}", part.edges),
                    format!("{:?}", slow.edges),
                    "{label} part {index} edges"
                );
                assert_eq!(
                    format!("{:?}", part.solids),
                    format!("{:?}", slow.solids),
                    "{label} part {index} solids"
                );
                assert_eq!(part.unresolved_faces(), slow.unresolved_faces());
                assert_eq!(part.unresolved_edges(), slow.unresolved_edges());
                assert_eq!(part.input_repairs(), slow.input_repairs());
                assert_eq!(part.declared_length_unit(), slow.declared_length_unit());
                for f in 0..slow.faces.len() {
                    assert_eq!(part.face_source(f), slow.face_source(f), "{label} face {f}");
                }
                for e in 0..slow.edges.len() {
                    assert_eq!(part.edge_source(e), slow.edge_source(e), "{label} edge {e}");
                }
            }
        }
    }

    #[test]
    fn a_part_is_read_from_its_own_document_with_the_whole_files_result() {
        for path in [
            "ap242/assembly/assembly.step",
            "ap242/assembly/wrapped.step",
        ] {
            let bytes = std::fs::read(fixture(path)).unwrap();
            assert_parts_from_own_documents(path, &bytes);
        }
    }

    /// A file whose first unit context step-io drops (it names a unit that is not there) and
    /// whose others are in metres, one part's own in millimetres. A part's own document carries
    /// only the first context and the part's own, so it would read that part in other units
    /// than the whole file; `StepFile::part` must then read from the
    /// whole file.
    #[test]
    fn a_part_is_read_from_the_whole_file_when_its_document_would_take_other_units() {
        let text = std::fs::read_to_string(fixture("ap242/assembly/assembly.step")).unwrap();
        // Make room for a first entity, and put every length in metres but the plate's, whose
        // own context stays in millimetres (#960 in the fixture).
        let shifted = shift_entity_numbers(&text);
        let text = shifted
            .replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT($,.METRE.)")
            .replacen(
                "#1960 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT($,.METRE.) );",
                "#1960 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );",
                1,
            )
            .replacen(
                "DATA;\n",
                "DATA;\n#1 = ( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#9999)) REPRESENTATION_CONTEXT('c','d') );\n",
                1,
            );
        let file = StepFile::read(text.as_bytes()).unwrap();
        let whole = unit_scales(&file.parsed.model.scene().units());
        assert_eq!(
            whole.0, 1000.0,
            "the file's units come from a later context"
        );
        let mut other = 0;
        for (index, def) in file.parts.iter().enumerate() {
            let doc = file.own_document(def).unwrap();
            let own = build(
                &doc,
                Scope::Sub(def.product_definition, &def.placements[0].instances),
            );
            other += usize::from(own.is_ok_and(|read| read.part.file_units() != Some(whole)));
            let slow = own_part(&file.parsed, def).unwrap();
            let part = file.part(index).unwrap();
            assert_eq!(part.file_units(), Some(whole), "part {index} units");
            assert_eq!(
                format!("{:?}", part.faces),
                format!("{:?}", slow.faces),
                "part {index}"
            );
        }
        assert!(other > 0, "no part's own document took other units");
    }

    /// `text` with every entity number raised by one thousand.
    fn shift_entity_numbers(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find('#') {
            out.push_str(&rest[..=at]);
            rest = &rest[at + 1..];
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 {
                out.push_str(&(rest[..digits].parse::<u64>().unwrap() + 1000).to_string());
                rest = &rest[digits..];
            }
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn byte_snapshot_decoding_uses_the_same_extension_policy_as_file_reading() {
        use std::io::Write;
        use std::path::Path;
        let plain = b"ISO-10303-21;";
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(plain).unwrap();
        let compressed = encoder.finish().unwrap();
        assert_eq!(
            decode_step_file_bytes(Path::new("part.step.gz"), compressed.clone()).unwrap(),
            plain
        );
        assert_eq!(
            decode_step_file_bytes(Path::new("part.step"), plain.to_vec()).unwrap(),
            plain
        );
        assert_eq!(
            decode_step_file_bytes(Path::new("part.step"), compressed.clone()).unwrap(),
            compressed
        );
        assert!(decode_step_file_bytes(Path::new("part.step.gz"), plain.to_vec()).is_err());
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    /// An edge whose B-spline has malformed knots is recorded as unresolved, in either notation: no
    /// crash, and no piece of the curve in its place (#947). Valid knots past the domain resolve.
    #[test]
    fn malformed_knots_leave_an_edge_unresolved() {
        let file = std::fs::read_to_string(fixture("prismatic_translated.step")).unwrap();
        let read = |degree: usize, poles: &str, knots: &str| {
            let line = "#45 = LINE('',#46,#47);";
            assert_eq!(file.matches(line).count(), 1);
            let middle = "#9001 = CARTESIAN_POINT('',(-20.,0.,14.));\n\
                          #9002 = CARTESIAN_POINT('',(-20.,5.,14.));";
            let form = ".UNSPECIFIED.,.F.,.F.";
            let simple = format!(
                "#45 = B_SPLINE_CURVE_WITH_KNOTS('',{degree},({poles}),{form},{knots},.UNSPECIFIED.);"
            );
            let spline = simple.replace("#45 =", "#9003 =");
            let trimmed =
                format!("{spline}\n#45 = TRIMMED_CURVE('',#9003,(#41),(#43),.T.,.CARTESIAN.);");
            let composite = format!(
                "{spline}\n#9004 = COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.,.T.,#9003);\n\
                 #45 = COMPOSITE_CURVE('',(#9004),.F.);"
            );
            let ones = vec!["1."; poles.split(',').count()].join(",");
            let complex = format!(
                "#45 = ( BOUNDED_CURVE() B_SPLINE_CURVE({degree},({poles}),{form}) \
                 B_SPLINE_CURVE_WITH_KNOTS({knots},.UNSPECIFIED.) CURVE() \
                 GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(({ones})) \
                 REPRESENTATION_ITEM('') );"
            );
            [simple, complex, trimmed, composite].map(|curve| {
                let text = file.replace(line, &format!("{middle}\n{curve}"));
                let part = read_step(text.as_bytes()).unwrap();
                (part.unresolved_edges().len(), part.edges.len())
            })
        };
        let edges = read_step(file.as_bytes()).unwrap().edges.len();
        for (degree, poles, knots) in [
            (1, "#41,#9001,#43", "(2,1,2),(0.,13.,26.)"),
            (2, "#41,#9001,#43,#43", "(3,2,1,1),(0.,2.,3.,4.)"),
            // Broken at 13, but its two poles there are one point.
            (1, "#41,#9001,#9001,#43", "(2,2,2),(0.,13.,26.)"),
        ] {
            assert_eq!(read(degree, poles, knots), [(0, edges); 4], "{knots}");
        }
        for knots in [
            "(2,3),(0.,26.)",
            "(3,2),(0.,26.)",
            "(2,1,2),(0.,30.,26.)",
            "(2,2),(0.,26.)",
        ] {
            assert_eq!(read(1, "#41,#9001,#43", knots), [(1, edges); 4], "{knots}");
        }
        for knots in [
            "(2,3,1),(0.,26.,27.)",
            "(1,3,2),(-1.,0.,26.)",
            "(2,2,2),(0.,13.,26.)",
            "(2,1,1,2),(0.,1.E-320,2.E-320,3.E-320)",
        ] {
            let poles = "#41,#9001,#9002,#43";
            assert_eq!(read(1, poles, knots), [(1, edges); 4], "{knots}");
        }
    }

    /// A closed edge has no chord: the read ends with an error that names it and says why, and the
    /// manifest's scan with the same one, also where the other rim (#21) can't be read (#947).
    #[test]
    fn a_closed_edge_that_cannot_be_read_is_named() {
        let file = std::fs::read_to_string(fixture("broken/unresolved_closed_curve.step")).unwrap();
        let hyperbola = "HYPERBOLA('',#81,10.,5.)";
        let circle = "#25 = CIRCLE('',#26,10.);";
        assert_eq!(
            (
                file.matches(hyperbola).count(),
                file.matches(circle).count()
            ),
            (1, 1)
        );
        let two = file.replace(circle, "#25 = HYPERBOLA('',#26,10.,5.);");
        let error = |text: &str, curve: &str| {
            let text = text.replace(hyperbola, curve);
            let whole = read_step(text.as_bytes()).unwrap_err().to_string();
            let bytes = std::io::Cursor::new(text.into_bytes());
            let scan = super::manifest::scan(bytes, &Default::default()).unwrap_err();
            assert_eq!(scan.to_string(), whole);
            whole
        };
        let plain = "a closed edge's curve (Hyperbola) does not resolve";
        assert!(error(&file, hyperbola).ends_with(&format!(" edge #78: {plain}")));
        assert!(error(&two, hyperbola).ends_with(&format!(" edge #21: {plain}")));
        for (degree, poles, knots) in [
            (2, 7, "(3,4,3),(0.,1.,2.)"),
            (2, 7, "(3,2,5),(0.,1.,2.)"),
            (2, 7, "(3,2,2,3),(0.,2.,1.,3.)"),
            (5, 5, "(5,5),(0.,1.)"),
        ] {
            let poles = vec!["#82"; poles].join(",");
            let why = error(
                &file,
                &format!(
                    "B_SPLINE_CURVE_WITH_KNOTS('',{degree},({poles}),.UNSPECIFIED.,.T.,.F.,{knots},.UNSPECIFIED.)"
                ),
            );
            assert!(why.contains(" edge #78: a closed edge's curve"), "{why}");
            assert!(why.ends_with("a degree that can't be used"), "{why}");
        }
    }

    /// The same for a face's spline surface, along either parameter (#947).
    #[test]
    fn malformed_knots_leave_a_face_unresolved() {
        let file = std::fs::read_to_string(fixture("held_side_knot.step")).unwrap();
        let sound = "(2,2),(3,1,3),(0.,1.),(0.,0.5,1.)";
        assert_eq!(file.matches(sound).count(), 1);
        let unresolved = |knots: &str| {
            let part = read_step(file.replace(sound, knots).as_bytes()).unwrap();
            part.unresolved_faces().len()
        };
        assert_eq!(unresolved(sound), 0);
        for knots in [
            "(2,2),(3,4),(0.,1.),(0.,1.)",
            "(2,2),(4,3),(0.,1.),(0.,1.)",
            "(1,3),(3,1,3),(0.,1.),(0.,0.5,1.)",
            "(2,2),(3,3,1),(0.,1.),(0.,1.,2.)",
            "(2,2),(1,3,3),(0.,1.),(0.,0.5,1.)",
        ] {
            assert_eq!(unresolved(knots), 1, "{knots}");
        }
    }

    /// The same for the profile a surface sweeps, written directly or trimmed (#947).
    #[test]
    fn malformed_knots_of_a_swept_profile_leave_a_face_unresolved() {
        let file = include_str!("../tests/fixtures/paraboloid_tip.step");
        let sweep = "#25=SURFACE_OF_REVOLUTION('',#22,";
        assert_eq!(file.matches(sweep).count(), 1);
        for (knots, unresolved) in [("(2,1,2),(0.,0.5,1.)", 0), ("(2,3),(0.,1.)", 1)] {
            let spline = |id: &str| {
                format!(
                    "{id}=B_SPLINE_CURVE_WITH_KNOTS('',1,(#19,#20,#21),.UNSPECIFIED.,.F.,.F.,\
                     {knots},.UNSPECIFIED.);"
                )
            };
            let trimmed = format!(
                "{}\n#9001=TRIMMED_CURVE('',#9002,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.)),\
                 .T.,.PARAMETER.);",
                spline("#9002")
            );
            for profile in [spline("#9001"), trimmed] {
                let swept = format!("{profile}\n#25=SURFACE_OF_REVOLUTION('',#9001,");
                let part = read_step(file.replace(sweep, &swept).as_bytes()).unwrap();
                assert_eq!(part.unresolved_faces().len(), unresolved, "{profile}");
            }
        }
    }

    /// A pole or a weight too large to calculate with, or a weight too small, leaves its edge
    /// unresolved, and the box is that of the chord in its place. It was a panic in
    /// `sampled_extremes`, or a box out to the pole.
    #[test]
    fn a_number_too_large_leaves_an_edge_unresolved() {
        let file = std::fs::read_to_string(fixture("prismatic_translated.step")).unwrap();
        let line = "#45 = LINE('',#46,#47);";
        assert_eq!(file.matches(line).count(), 1);
        let read = |height: &str, weights: &str| {
            let text = file.replace(
                line,
                &format!(
                    "#9001 = CARTESIAN_POINT('',(-20.,0.,{height}));\n\
                     #45 = ( BOUNDED_CURVE() \
                     B_SPLINE_CURVE(1,(#41,#9001,#43),.UNSPECIFIED.,.F.,.F.) \
                     B_SPLINE_CURVE_WITH_KNOTS((2,1,2),(0.,13.,26.),.UNSPECIFIED.) CURVE() \
                     GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(({weights})) \
                     REPRESENTATION_ITEM('') );"
                ),
            );
            let part = read_step(text.as_bytes()).unwrap();
            (part.unresolved_edges().len(), part.bounds())
        };
        let plain = read_step(file.as_bytes()).unwrap().bounds();
        assert_eq!(read("10.", "1.,1.,1."), (0, plain));
        assert_eq!(read("1.E29", "1.,1.,1.").0, 0);
        for (height, weights) in [
            ("1.E31", "1.,1.,1."),
            ("1.E200", "1.,1.,1."),
            ("-1.E308", "1.,1.,1."),
            ("10.", "1.,1.E200,1."),
            ("10.", "1.E-320,1.E-320,1.E-320"),
        ] {
            assert_eq!(read(height, weights), (1, plain), "{height} {weights}");
        }
    }

    /// The same for a face: a pole, a radius or the place of its frame. An edge is named where
    /// nothing can stand in for what is unusable: a vertex, or the curve of a closed edge.
    #[test]
    fn a_number_too_large_leaves_a_face_unresolved() {
        let read = |name: &str, old: &str, new: &str| {
            let file = std::fs::read_to_string(fixture(name)).unwrap();
            assert_eq!(file.matches(old).count(), 1, "{old}");
            read_step(file.replace(old, new).as_bytes())
        };
        let cylinder = "rejected_cylinder.step";
        for (name, old, new) in [
            ("held_side_knot.step", "(0.0,3.0,4.0)", "(0.0,1.E200,4.0)"),
            (cylinder, "SURFACE('',#32,10.)", "SURFACE('',#32,1.E200)"),
            (
                cylinder,
                "#33 = CARTESIAN_POINT('',(0.,",
                "#33 = CARTESIAN_POINT('',(1.E308,",
            ),
        ] {
            let part = read(name, old, new).unwrap();
            assert_eq!(part.unresolved_faces().len(), 1, "{new}");
            assert!(part.unresolved_edges().is_empty(), "{new}");
            let b = part.bounds();
            assert!(b.min.iter().chain(&b.max).all(|x| x.abs() < 100.), "{b:?}");
        }
        let error = |old: &str, new: &str| read(cylinder, old, new).unwrap_err().to_string();
        let vertex = error(
            "#23 = CARTESIAN_POINT('',(10.,",
            "#23 = CARTESIAN_POINT('',(1.E308,",
        );
        assert!(
            vertex.ends_with(" edge #21: a vertex has a coordinate beyond 1e30 mm"),
            "{vertex}"
        );
        let rim = error("#25 = CIRCLE('',#26,10.)", "#25 = CIRCLE('',#26,1.E200)");
        assert!(
            rim.contains(
                " edge #21: a closed edge's curve (Circle) does not resolve: it has a length"
            ),
            "{rim}"
        );
        // A ball's own vertex belongs to no edge.
        let file = std::fs::read_to_string(fixture("parts/frames/sphere.step")).unwrap();
        let id = file.split_once("VERTEX_LOOP('',").unwrap().1;
        let id = id.split_once(')').unwrap().0;
        let point = file
            .split_once(&format!("{id} = VERTEX_POINT('',"))
            .unwrap()
            .1;
        let point = format!(
            "{} = CARTESIAN_POINT('',(",
            point.split_once(')').unwrap().0
        );
        let (before, after) = file.split_once(&point).unwrap();
        let rest = after.split_once(',').unwrap().1;
        let error = read_step(format!("{before}{point}1.E200,{rest}").as_bytes()).unwrap_err();
        let error = error.to_string();
        assert!(
            error.contains(" face #")
                && error.ends_with(": a vertex has a coordinate beyond 1e30 mm"),
            "{error}"
        );
    }

    /// A number too large never gives another shape without a word: whichever length or point of a
    /// file has it, the read fails, the edge or face is unresolved, or the answers are those of
    /// the sound file. A conic with such a length was taken for no conic, and step-io's conversion,
    /// which projects the vertices onto it, was tried instead.
    #[test]
    fn a_number_too_large_is_told_of_wherever_it_is() {
        let haecceity = "../../crates/haecceity/tests/fixtures";
        let mut wrong = Vec::new();
        let mut told = std::collections::BTreeMap::<&str, usize>::new();
        for name in [
            "parabola_cut_cone.step".to_string(),
            "hyperbola_cut_cone.step".to_string(),
            "large_block_small_fillets.step".to_string(),
            format!("{haecceity}/parabola_prism_oblique.step"),
            format!("{haecceity}/hyperbola_prism_slanted.step"),
            format!("{haecceity}/revolved/occt/cup.step"),
            format!("{haecceity}/revolved/occt/waist.step"),
            format!("{haecceity}/offset/elliptic-cylinder-grown.step"),
        ] {
            let file = std::fs::read_to_string(fixture(&name)).unwrap();
            let sound = read_step(file.as_bytes()).unwrap();
            assert!(sound.unresolved_faces().is_empty() && sound.unresolved_edges().is_empty());
            let (plain, mass) = (sound.bounds(), sound.solid_mass(0));
            let mut at = 0;
            for record in file.split_inclusive(';') {
                let start = at;
                at += record.len();
                let Some(kind) = [
                    "CIRCLE",
                    "ELLIPSE",
                    "HYPERBOLA",
                    "PARABOLA",
                    "OFFSET_SURFACE",
                    "CARTESIAN_POINT",
                ]
                .into_iter()
                .find(|kind| record.contains(&format!("{kind}("))) else {
                    continue;
                };
                // Each number of the record but those of a list of names.
                let numbers = record.split([',', '(', ')']).filter(|t| t.contains('.'));
                let numbers = numbers.filter(|t| t.trim().parse::<f64>().is_ok());
                // One coordinate of a point is enough.
                let count = if kind == "CARTESIAN_POINT" { 1 } else { 9 };
                for number in numbers.take(count) {
                    let from = start + (number.as_ptr() as usize - record.as_ptr() as usize);
                    let mut text = file.clone();
                    text.replace_range(from..from + number.len(), "1.E31");
                    let Ok(part) = read_step(text.as_bytes()) else {
                        *told.entry(kind).or_default() += 1;
                        continue;
                    };
                    if !part.unresolved_faces().is_empty() || !part.unresolved_edges().is_empty() {
                        *told.entry(kind).or_default() += 1;
                        continue;
                    }
                    let b = part.bounds();
                    let off = (0..3)
                        .map(|k| (b.min[k] - plain.min[k]).abs() + (b.max[k] - plain.max[k]).abs());
                    let moved = off.fold(0., f64::max) > 1e-6;
                    let volume = part.solid_mass(0).map_or(mass, Some);
                    let apart =
                        |v: (f64, f64)| mass.is_some_and(|m| (v.0 - m.0).abs() > 1e-6 * m.0);
                    if moved || volume.is_some_and(apart) {
                        wrong.push(format!("{name}: {} {volume:?} {b:?}", record.trim()));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert_eq!(told.len(), 6, "{told:?}");
    }

    /// A line trimmed out to a number that stands for "no end" is the line itself: the edge and the
    /// swept face are read as with the bare line, whatever the number, its sign, the side the trim
    /// starts from and the length unit (the limit on sizes refused the trimmed line's end).
    #[test]
    fn a_line_trimmed_without_an_end_is_the_line() {
        let inch = |file: &str| {
            let mm = "( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )";
            assert!(file.contains(mm));
            let inch = "( CONVERSION_BASED_UNIT('INCH',#99001) LENGTH_UNIT() NAMED_UNIT(#99002) )";
            let end = "ENDSEC;\nEND-ISO";
            assert_eq!(file.matches(end).count(), 1);
            file.replace(mm, inch).replace(
                end,
                &format!(
                    "#99001 = LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#99003);\n\
                     #99002 = DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n#99003 = {mm};\n{end}"
                ),
            )
        };
        let read = |text: &str| read_step(text.as_bytes()).unwrap();
        let file = |name| std::fs::read_to_string(fixture(name)).unwrap();
        // An edge's own curve, and the line a cylinder is swept from.
        let edge = (file("prismatic_translated.step"), "#45 = LINE('',#46,#47);");
        let barrel = "#31 = CYLINDRICAL_SURFACE('',#32,10.);";
        let axis = "#31 = SURFACE_OF_REVOLUTION('',#9001,#9005);\n\
                    #9002 = CARTESIAN_POINT('',(10.,0.,0.));\n\
                    #9003 = VECTOR('',#9004,1.);\n#9004 = DIRECTION('',(0.,0.,1.));\n\
                    #9005 = AXIS1_PLACEMENT('',#9006,#9004);\n\
                    #9006 = CARTESIAN_POINT('',(0.,0.,0.));\n";
        let swept = file("rejected_cylinder.step")
            .replace(barrel, &format!("{axis}#9001 = LINE('',#9002,#9003);"));
        for (text, line) in [edge, (swept, "#9001 = LINE('',#9002,#9003);")] {
            assert_eq!(text.matches(line).count(), 1);
            let trimmed = |from: &str, to: &str, sense: &str| {
                let (id, bare) = line.split_once(" = ").unwrap();
                let trims = format!("(PARAMETER_VALUE({from})),(PARAMETER_VALUE({to}))");
                let trimmed =
                    format!("{id} = TRIMMED_CURVE('',#9100,{trims},{sense},.PARAMETER.);");
                text.replace(line, &format!("#9100 = {bare}\n{trimmed}"))
            };
            let same = |text: &str, bare: &Part| {
                let part = read(text);
                assert!(part.unresolved_faces().is_empty() && part.unresolved_edges().is_empty());
                assert!(part.solid_is_valid(0));
                assert_eq!(part.solid_mass(0), bare.solid_mass(0));
                assert_eq!(part.bounds(), bare.bounds());
                part
            };
            let (mm, inches) = (read(&text), read(&inch(&text)));
            assert!(mm.solid_mass(0).is_some());
            for far in ["1.E+30", "1.0000001E+30", "1.E+35", "2.E+100", "1.E+308"] {
                let less = format!("-{far}");
                for (from, to) in [("0.", far), (&*less, "0."), (&*less, far)] {
                    let text = trimmed(from, to, ".T.");
                    same(&text, &mm);
                    same(&inch(&text), &inches);
                }
                // Against the line. The swept face then looks inward, which the reader turns back.
                let part = read(&trimmed(far, &less, ".F."));
                assert!(part.unresolved_faces().is_empty() && part.unresolved_edges().is_empty());
                let (Some(turned), Some(plain)) = (part.solid_mass(0), mm.solid_mass(0)) else {
                    panic!("{far}: {:?}", part.solid_mass(0));
                };
                assert!(
                    (turned.0 - plain.0).abs() < 1e-9 * plain.0,
                    "{turned:?} {plain:?}"
                );
            }
        }
    }

    /// `rejected_cylinder.step` with its top plane written as an `OFFSET_SURFACE`, which the
    /// kernel does not model: the face is kept and recorded, its solid is not valid, and a
    /// drawing of the part is refused.
    #[test]
    fn an_unresolved_surface_is_recorded() {
        let part = read_step_file(&fixture("broken/unresolved_surface.step")).unwrap();
        assert_eq!(part.faces.len(), 3);
        assert_eq!(part.unresolved_faces(), [1]);
        assert!(part.unresolved_edges().is_empty());
        assert!(matches!(part.faces[1].surface, Surface::Other { .. }));
        assert!(!part.solid_is_valid(0));
        let refused = Unresolved {
            faces: vec![1],
            edges: Vec::new(),
        };
        let view = View::new([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(project(&part, &view).unwrap_err(), refused);
        let plane = Plane::new([0.0; 3], [0.0, 1.0, 0.0]).unwrap();
        assert_eq!(section(&part, &plane).unwrap_err(), refused);
    }

    /// The same cylinder with its seam line written as a hyperbola that misses one of its
    /// vertices: the open edge's chord stands in for it, recorded, and the solid is not valid.
    #[test]
    fn an_unresolved_open_edge_is_recorded() {
        let part = read_step_file(&fixture("broken/unresolved_open_curve.step")).unwrap();
        assert!(part.unresolved_faces().is_empty());
        assert_eq!(part.unresolved_edges(), [1]);
        assert!(!part.solid_is_valid(0));
        let view = View::new([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(project(&part, &view).unwrap_err().edges, [1]);
    }

    /// A cone frustum (radii 10 and 5, height 10) cut by the plane x = 4, which meets the cone
    /// in a hyperbola. OpenCascade 7.6.3 wrote the file (`BRepAlgoAPI_Cut`, AP214) and gives
    /// the volume 1484.900072670101 and area 793.444301743642. The hyperbola edges resolve
    /// exactly: each lies on both the plane and the cone, and the solid is valid.
    #[test]
    fn a_hyperbola_edge_resolves_exactly() {
        let part = read_step_file(&fixture("hyperbola_cut_cone.step")).unwrap();
        assert!(part.unresolved_faces().is_empty() && part.unresolved_edges().is_empty());
        assert!(part.solid_is_valid(0));
        let on_cut = |p: V3| {
            let off_plane = (p[0] - 4.0).abs();
            let off_cone = (p[0].hypot(p[1]) - (10.0 - 0.5 * p[2])).abs();
            off_plane.max(off_cone)
        };
        let hyperbolas: Vec<_> = part
            .edges
            .iter()
            .filter_map(|e| match &e.curve {
                Curve::Nurbs(c) => Some(c),
                _ => None,
            })
            .collect();
        assert!(!hyperbolas.is_empty());
        for c in hyperbolas {
            for i in 0..=64 {
                assert!(on_cut(c.value(f64::from(i) / 64.0)) < 1e-9);
            }
        }
        let (volume, area) = part.solid_mass(0).unwrap();
        assert!(
            (volume - 1484.900072670101).abs() < 1e-6 * 1484.9,
            "{volume}"
        );
        assert!((area - 793.444301743642).abs() < 1e-6 * 793.4, "{area}");
    }

    /// Open CASCADE 8.0, cone (10, 5, 10) cut by x + z/2 = 4 parallel to a
    /// generator. Independent 60-digit integration: with r=10-z/2, c=r-6,
    /// A(r)=r²(π/2+asin(c/r))+c*sqrt(r²-c²), V=2∫[5,10] A(r)dr.
    /// Area sums the two caps, the remaining cone and the planar section.
    /// The exported master pcurves approximate the exact spatial parabola.
    /// OCCT gives V=1178.246345909645 from them, an open shell: the cone's and the plane's
    /// copies of the parabola are 2e-7 apart. Closed between those copies and the exact
    /// curve, the volume is the integral's 1178.246346046747 (#670). Direct Green
    /// integrals along both selected degree-seven cone pcurves, including their
    /// projection onto the cut plane, give A=723.863727303646. OCCT uses its own
    /// pcurve on the plane.
    /// Keep both independent references and change only the master declaration.
    #[test]
    fn a_parabola_boundary_resolves_and_moves_exactly() {
        let path = fixture("parabola_cut_cone.step");
        let part = read_step_file(&path).unwrap();
        assert!(part.unresolved_faces().is_empty() && part.unresolved_edges().is_empty());
        assert_eq!(part.solids.len(), 1);
        assert!(part.solid_is_valid(0));
        let conics: Vec<_> = part
            .edges
            .iter()
            .filter_map(|e| match &e.curve {
                Curve::Nurbs(c) => Some(c),
                _ => None,
            })
            .collect();
        assert!(!conics.is_empty());
        for c in conics {
            for i in 0..=64 {
                let p = c.value(f64::from(i) / 64.0);
                assert!((p[0] + 0.5 * p[2] - 4.0).abs() < 1e-9);
                assert!((p[0].hypot(p[1]) - (10.0 - 0.5 * p[2])).abs() < 1e-9);
            }
        }
        let (s, c) = 0.37_f64.sin_cos();
        let at = [
            [c, -s, 0.0, 17.0],
            [s, c, 0.0, -23.0],
            [0.0, 0.0, 1.0, 11.0],
        ];
        let moved = part.transformed(&at).unwrap();
        let reread = read_step_file_placed(&path, &at).unwrap();
        assert!(moved.solid_is_valid(0));
        let check_mass = |p: &Part, volume: f64, area: f64| {
            let (v, a) = p.solid_mass(0).unwrap();
            assert!((v - volume).abs() < 1e-8, "{v} (expected {volume})");
            assert!((a - area).abs() < 1e-8, "{a} (expected {area})");
        };
        for p in [&part, &moved, &reread] {
            check_mass(p, 1178.246346046747, 723.863727303646);
        }
        let file = std::fs::read_to_string(&path).unwrap();
        assert_eq!(file.matches(".PCURVE_S1.").count(), 6);
        let spatial = file.replace(".PCURVE_S1.", ".CURVE_3D.");
        let original = read_step(spatial.as_bytes()).unwrap();
        let transformed = original.transformed(&at).unwrap();
        let placed = read_step_placed(spatial.as_bytes(), &at).unwrap();
        for p in [&original, &transformed, &placed] {
            check_mass(p, 1178.246346046747, 723.8637273389423);
        }
        for (a, b) in moved.edges.iter().zip(&reread.edges) {
            assert_eq!(a.vertices, b.vertices);
            assert_eq!(a.samples, b.samples);
        }
    }

    fn trimmed_parabola_endpoints(bytes: &[u8]) -> (V3, V3) {
        let (model, report) = step_io::read(bytes).unwrap();
        assert!(report.dropped.is_empty());
        let scene = model.scene();
        let n = scene
            .all_geometric_sets()
            .flat_map(|s| s.elements().collect::<Vec<_>>())
            .find_map(|e| {
                if let step_io::scene::SetElement::Curve(c) = e {
                    c.to_nurbs()
                } else {
                    None
                }
            })
            .unwrap();
        let c = NurbsCurve::new(n.degree, n.control_points, n.weights, n.knots).unwrap();
        let (a, b) = c.domain();
        (c.value(a), c.value(b))
    }

    /// OCCT writes length-valued parameters ±4 for F=2, and points (2, ±4, 0).
    /// ISO's parameters at those points are ±1. Even with .PARAMETER. as master,
    /// the supplied points determine the span, matching step-io and OCCT's geometry.
    #[test]
    fn an_occt_trimmed_parabola_follows_its_points() {
        let bytes = std::fs::read(fixture("occt_trimmed_parabola.step")).unwrap();
        let (a, b) = trimmed_parabola_endpoints(&bytes);
        assert!(geom::dist(a, [2.0, -4.0, 0.0]) < 1e-12, "{a:?}");
        assert!(geom::dist(b, [2.0, 4.0, 0.0]) < 1e-12, "{b:?}");
        // Put the OCCT-written trimmed curve under an edge as well, exercising
        // haecceity's reader fallback and sampling, not only step-io's conversion.
        let mut text = String::from_utf8(bytes).unwrap();
        let end = text.rfind("ENDSEC;").unwrap();
        text.insert_str(end, "#30=VERTEX_POINT('',#22);\n#31=VERTEX_POINT('',#23);\n#32=EDGE_CURVE('',#30,#31,#16,.T.);\n");
        let (model, report) = step_io::read(text.as_bytes()).unwrap();
        assert!(report.dropped.is_empty());
        let scene = model.scene();
        let edge = scene.all_edges().next().unwrap();
        let reader = Reader {
            model: &model,
            to_mm: 1.0,
            to_rad: 1.0,
            placement: IDENTITY,
        };
        let (edge, resolved) = reader
            .edge(&edge, &mut |key| match key {
                m::EntityKey::VertexPoint(i) => i.0 as usize,
                _ => unreachable!(),
            })
            .unwrap();
        assert!(resolved);
        assert!(edge.samples.len() > 2);
        for p in edge.samples {
            assert!((p[0] - p[1] * p[1] / 8.0).abs() < 1e-10, "{p:?}");
            assert!(p[1].abs() <= 4.0 + 1e-12, "{p:?}");
        }
    }

    /// With no trim points, assume ISO 10303-42's dimensionless u:
    /// (F*u², 2F*u). There is no geometric evidence for an OCCT-specific rescaling.
    #[test]
    fn a_parameter_only_parabola_uses_the_standard_convention() {
        let text = std::fs::read_to_string(fixture("occt_trimmed_parabola.step"))
            .unwrap()
            .replace("\r\n", "\n");
        let text = text
            .replace("(#22,PARAMETER_VALUE(-4.))", "(PARAMETER_VALUE(-4.))")
            .replace("(#23,\n    PARAMETER_VALUE(4.))", "(PARAMETER_VALUE(4.))");
        assert!(!text.contains("(#22,") && !text.contains("(#23,"));
        let (a, b) = trimmed_parabola_endpoints(text.as_bytes());
        assert!(geom::dist(a, [32.0, -16.0, 0.0]) < 1e-12, "{a:?}");
        assert!(geom::dist(b, [32.0, 16.0, 0.0]) < 1e-12, "{b:?}");
    }

    /// The unbroken cylinder records nothing, stays valid and is drawn.
    #[test]
    fn a_resolved_part_records_nothing() {
        let part = read_step_file(&fixture("rejected_cylinder.step")).unwrap();
        assert!(part.unresolved_faces().is_empty() && part.unresolved_edges().is_empty());
        assert!(part.solid_is_valid(0));
        let view = View::new([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
        assert!(!project(&part, &view).unwrap().is_empty());
    }

    /// The id map is checked against the records, not only against entity types: two planar
    /// faces of one loop each, with the same sense, swapped in the map, pass every type check
    /// and are refused on where their planes are; likewise two edges on one kind of curve on where
    /// their vertices are.
    #[test]
    fn a_permuted_instance_map_is_refused() {
        let bytes = std::fs::read(fixture("prismatic.step")).unwrap();
        let (model, report) = step_io::read(bytes.as_slice()).unwrap();
        let graph = step_io::parser::parse(bytes.as_slice()).unwrap();
        let packed = PackedGraph::parse(bytes.as_slice()).unwrap();
        check_permuted_instance_map(&graph, &model, &report);
        check_permuted_instance_map(&packed, &model, &report);
    }

    fn check_permuted_instance_map(
        graph: &impl RecordGraph,
        model: &m::StepModel,
        report: &step_io::Report,
    ) {
        let scene = model.scene();
        let faces: Vec<StepFace<'_>> = scene.all_faces().collect();
        let edges: Vec<StepEdge<'_>> = faces
            .iter()
            .flat_map(|f| {
                f.bounds()
                    .flat_map(|b| b.edges().collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut ids = FileIds::new(graph, model, report);
        for f in &faces {
            ids.face(f).unwrap();
        }
        for e in &edges {
            ids.edge(e).unwrap();
        }

        let index = |key: m::EntityKey| match key {
            m::EntityKey::AdvancedFace(i) => i.0,
            m::EntityKey::EdgeCurve(i) => i.0,
            _ => unreachable!(),
        };
        let planar = |f: &&StepFace<'_>| {
            matches!(f.surface().kind(), SurfaceKind::Plane(_)) && f.bounds().count() == 1
        };
        // Planes at different points (the edge check alone would catch planes at one point).
        let location = |f: &StepFace<'_>| {
            let id = ids.id(f.key()).unwrap();
            ids.raw_location(ids.reference(id, 2).unwrap())
        };
        let (a, b) = faces
            .iter()
            .filter(planar)
            .flat_map(|a| faces.iter().filter(planar).map(move |b| (a, b)))
            .find(|(a, b)| a.orientation() == b.orientation() && location(a) != location(b))
            .expect("two planar one-loop faces of one sense");
        let mut permuted = FileIds::new(graph, model, report);
        permuted
            .by_type
            .get_mut("ADVANCED_FACE")
            .unwrap()
            .swap(index(a.key()) as usize, index(b.key()) as usize);
        let (ia, ib) = (permuted.id(a.key()).unwrap(), permuted.id(b.key()).unwrap());
        assert_eq!(permuted.kind(ia), permuted.kind(ib));
        let surface = |id| permuted.kind(permuted.reference(id, 2).unwrap());
        assert_eq!(surface(ia), Some("PLANE"));
        assert_eq!(surface(ia), surface(ib));
        let error = permuted.face(a).unwrap_err().to_string();
        assert!(error.contains("is not where it was read"), "{error}");

        let curve = |e: &StepEdge<'_>| step_name(raw_edge_curve(model, e).entity_key());
        let (c, d) = edges
            .iter()
            .flat_map(|c| edges.iter().map(move |d| (c, d)))
            .find(|(c, d)| {
                c.key() != d.key() && c.same_sense() == d.same_sense() && curve(c) == curve(d)
            })
            .expect("two edges on one kind of curve, of one sense");
        let mut permuted = FileIds::new(graph, model, report);
        permuted
            .by_type
            .get_mut("EDGE_CURVE")
            .unwrap()
            .swap(index(c.key()) as usize, index(d.key()) as usize);
        let error = permuted.edge(c).unwrap_err().to_string();
        assert!(error.contains("is not where it was read"), "{error}");
    }

    #[test]
    fn broken_files_are_refused() {
        let error = |name: &str| read_step_file(&fixture(name)).unwrap_err().to_string();
        for name in [
            "golden_simple_through_hole_no_bounds.step",
            "kissing_cylinders_knife_no_bounds.step",
        ] {
            let err = error(&format!("broken/{name}"));
            assert!(
                err.contains("NonstandardReference: ADVANCED_FACE: 'bounds' references"),
                "{name}: {err}"
            );
        }
        assert!(error("broken/empty_data.step").contains("no solid or shell"));
        assert!(error("broken/truncated.step").contains("parse error"));
        assert!(error("broken/truncated_closed.step").contains("#105 is referenced"));
        assert!(error("broken/deleted_face.step").contains("#109 is referenced"));
        assert!(error("broken/unresolved_closed_curve.step").contains("closed edge's curve"));
        assert_eq!(
            error("broken/truck_pub_shaft_hole.step.gz"),
            "STEP parse error: parse error at line 639, column 1: duplicate entity #539"
        );
    }
}
