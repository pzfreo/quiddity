//! Direct measurements between picked faces: the distance from coplanar flat faces to a
//! parallel level, or to one hole's (or boss's) axis, and from one axis to a parallel axis (a
//! centre distance), from the faces' exact planes and axes, never their centroids. Ported from
//! specify-core 9963b6df `src/extras.rs` (`distance`, `foot`, `parallel`), where it measures a
//! distance a person picked.
//!
//! The same plane and axis tests ([`plane`], [`axis`], [`coplanar`], [`coaxial`]) are what
//! quiddity's datum candidates group faces with, so a picked distance, a datum group and a
//! coplanar pick agree on what "one level" and "one axis" mean.

use crate::brep::Part;
use crate::geom::{self, Surface, V3};

/// How far apart, mm, two levels along a normal (or two axis lines) may be and still be one.
pub const LEVEL: f64 = 1e-4;
/// How far from ±1 the cosine between two directions may be and still be parallel; also how
/// far from 0 it may be and still be perpendicular.
pub const PARALLEL: f64 = 1e-6;
/// How far apart, mm, two radii may be and still be one diameter.
pub const RADIUS: f64 = 1e-6;

/// A planar face's plane: its outward unit normal (the surface normal, flipped for a reversed
/// face) and a point of it (the surface frame's origin).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "json", derive(serde::Serialize, serde::Deserialize))]
pub struct Plane {
    pub normal: V3,
    pub point: V3,
}

impl Plane {
    /// A plane from its outward unit normal and a point of it, as [`plane`] gives them.
    pub fn new(normal: V3, point: V3) -> Self {
        Self { normal, point }
    }

    /// The plane's level along `direction`: where it cuts that line through the origin.
    pub fn level_along(&self, direction: V3) -> f64 {
        geom::dot(self.point, direction)
    }
}

/// A cylindrical face's axis line and radius: a point of the axis (the surface frame's origin),
/// its unit direction (the frame's z, either way along the line) and the radius.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "json", derive(serde::Serialize, serde::Deserialize))]
pub struct Axis {
    pub point: V3,
    pub direction: V3,
    pub radius: f64,
}

impl Axis {
    /// An axis from a point of it, its unit direction and the radius, as [`axis`] gives them.
    pub fn new(point: V3, direction: V3, radius: f64) -> Self {
        Self {
            point,
            direction,
            radius,
        }
    }

    /// The point of the axis nearest the origin: every face of one hole has the same one.
    pub fn foot(&self) -> V3 {
        let t = geom::dot(self.point, self.direction);
        geom::sub(self.point, geom::scale(self.direction, t))
    }
}

/// Face `face`'s plane, when it is an analytic plane whose surface resolved; `None` for any
/// other face, or an index the part does not have.
pub fn plane(part: &Part, face: usize) -> Option<Plane> {
    let f = part.faces.get(face)?;
    let Surface::Plane { frame } = f.surface else {
        return None;
    };
    if part.unresolved_faces().contains(&face) {
        return None;
    }
    let normal = part.face_normal(face, 0.0, 0.0)?;
    Some(Plane {
        normal,
        point: frame.origin,
    })
}

/// Face `face`'s axis, when it is an analytic cylinder whose surface resolved; `None` for any
/// other face, or an index the part does not have.
pub fn axis(part: &Part, face: usize) -> Option<Axis> {
    let f = part.faces.get(face)?;
    let Surface::Cylinder { frame, radius } = f.surface else {
        return None;
    };
    if part.unresolved_faces().contains(&face) {
        return None;
    }
    Some(Axis {
        point: frame.origin,
        direction: geom::unit(frame.z)?,
        radius,
    })
}

/// Whether two unit directions lie along one line, either way.
pub fn parallel(a: V3, b: V3) -> bool {
    (geom::dot(a, b).abs() - 1.0).abs() < PARALLEL
}

/// Whether two unit directions are square to each other.
pub fn perpendicular(a: V3, b: V3) -> bool {
    geom::dot(a, b).abs() < PARALLEL
}

/// Whether two planes face the same way at one level: coplanar faces, as a datum or a
/// coplanar pick groups them.
pub fn coplanar(a: &Plane, b: &Plane) -> bool {
    geom::dot(a.normal, b.normal) > 1.0 - PARALLEL
        && geom::dot(geom::sub(b.point, a.point), a.normal).abs() < LEVEL
}

/// Whether two axes are one line, whatever their radii.
pub fn same_axis(a: &Axis, b: &Axis) -> bool {
    parallel(a.direction, b.direction)
        && geom::norm(geom::cross(geom::sub(a.point, b.point), b.direction)) < LEVEL
}

/// Whether two cylinders are one diameter on one axis: the faces of one hole or boss.
pub fn coaxial(a: &Axis, b: &Axis) -> bool {
    (a.radius - b.radius).abs() <= RADIUS && same_axis(a, b)
}

/// What [`between`] measured to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
pub enum Target {
    /// Parallel flat faces at one level.
    Plane,
    /// The axis of one hole or boss: cylinders on one axis, running along a flat reference or
    /// parallel to an axis reference.
    Axis,
}

/// A distance [`between`] measured: from the reference level to the target's level, both
/// along the reference's normal. From an axis ([`between_axis_values`]) the direction is
/// instead square to the reference axis, from its line toward the target's, and the levels are
/// the two lines' positions along it, so the distance is the perpendicular distance between
/// the two parallel lines.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
pub struct Measurement {
    pub target: Target,
    /// The distance, mm: `|to_level - from_level|`.
    pub distance: f64,
    /// The first reference face's outward normal, along which both levels are read; from an
    /// axis, the unit vector square to the reference axis from its line toward the target's.
    pub direction: V3,
    /// The reference's level along `direction`.
    pub from_level: f64,
    /// The target's level along `direction`: its plane's, or its axis line's.
    pub to_level: f64,
}

/// Why [`between`] measured nothing: a named reason for each check, in the order they are
/// made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(tag = "reason", rename_all = "snake_case"))]
pub enum MeasureRefusal {
    /// No reference faces were given.
    NoReference,
    /// No faces to measure to were given.
    NoTarget,
    /// A face index the part does not have.
    NoSuchFace { face: usize },
    /// A reference face is not flat (an analytic plane).
    ReferenceNotFlat { face: usize },
    /// A face is both the reference and the target.
    MeasuredFromItself { face: usize },
    /// The reference faces do not all lie along one normal.
    ReferenceNotParallel { face: usize },
    /// The reference faces are not all at one level.
    ReferenceNotOneLevel { face: usize },
    /// A flat target face is not parallel to the reference.
    TargetNotParallel { face: usize },
    /// The flat target faces are not all at one level.
    TargetNotOneLevel { face: usize },
    /// The cylindrical target faces are not all on one axis.
    TargetNotOneAxis { face: usize },
    /// The target's axis does not run along the reference (it crosses the reference's
    /// normal).
    AxisAcrossReference,
    /// The targets are neither all flat nor all cylindrical.
    TargetMixed,
    /// The target lies at the reference's level: there is no distance.
    SameLevel,
    /// The cylindrical reference faces are not all on one axis (as [`same_axis`] tests), or a
    /// reference face is not cylindrical.
    ReferenceNotOneAxis { face: usize },
    /// The target's axis is not parallel to the reference axis.
    AxisNotParallel,
    /// The target's axis is the reference's line: there is no distance.
    SameAxis,
}

impl std::fmt::Display for MeasureRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoReference => write!(f, "no faces to measure from"),
            Self::NoTarget => write!(f, "no faces to measure to"),
            Self::NoSuchFace { face } => write!(f, "face {face} does not exist"),
            Self::ReferenceNotFlat { face } => {
                write!(
                    f,
                    "face {face} is not flat: a distance is measured from flat faces"
                )
            }
            Self::MeasuredFromItself { face } => {
                write!(f, "face {face} cannot be measured from itself")
            }
            Self::ReferenceNotParallel { face } => {
                write!(
                    f,
                    "face {face} is not parallel to the other faces measured from"
                )
            }
            Self::ReferenceNotOneLevel { face } => {
                write!(
                    f,
                    "face {face} is not at the level of the other faces measured from"
                )
            }
            Self::TargetNotParallel { face } => {
                write!(f, "face {face} is not parallel to the faces measured from")
            }
            Self::TargetNotOneLevel { face } => {
                write!(
                    f,
                    "face {face} is not at the level of the other faces measured to"
                )
            }
            Self::TargetNotOneAxis { face } => {
                write!(
                    f,
                    "face {face} is not on the axis of the other faces measured to"
                )
            }
            Self::AxisAcrossReference => {
                write!(f, "the axis does not run along the faces measured from")
            }
            Self::TargetMixed => write!(f, "a distance runs to flat faces or to one axis"),
            Self::SameLevel => write!(f, "those faces are at the same level"),
            Self::ReferenceNotOneAxis { face } => {
                write!(
                    f,
                    "face {face} is not on one axis with the other faces measured from"
                )
            }
            Self::AxisNotParallel => {
                write!(f, "the axis is not parallel to the axis measured from")
            }
            Self::SameAxis => write!(f, "those faces are on the same axis"),
        }
    }
}

impl std::error::Error for MeasureRefusal {}

/// The distance from the coplanar flat faces `from` to `to`: parallel flat faces at one level,
/// or the cylindrical faces of one axis running along the reference (a hole's or a boss's
/// axis). Levels are read from the faces' exact planes and axes along the first reference
/// face's normal; faces are one level within [`LEVEL`] and parallel within [`PARALLEL`].
/// Refused with the first check that fails ([`MeasureRefusal`]). The faces' [`plane`]s and
/// [`axis`]es are measured by [`between_values`].
///
/// When the `from` faces are not all flat but are all cylindrical, they are one reference axis
/// and the distance runs to the parallel axis of the cylinders `to` (a centre distance), as
/// [`between_axis_values`] measures it; a reference mixing flat and cylindrical faces is
/// refused [`MeasureRefusal::ReferenceNotFlat`], as before.
pub fn between(part: &Part, from: &[usize], to: &[usize]) -> Result<Measurement, MeasureRefusal> {
    use MeasureRefusal as R;
    if from.is_empty() {
        return Err(R::NoReference);
    }
    if to.is_empty() {
        return Err(R::NoTarget);
    }
    if let Some(&face) = from.iter().chain(to).find(|&&f| f >= part.faces.len()) {
        return Err(R::NoSuchFace { face });
    }
    let to: Vec<(usize, Option<Plane>, Option<Axis>)> = to
        .iter()
        .map(|&f| (f, plane(part, f), axis(part, f)))
        .collect();
    let planes: Vec<(usize, Option<Plane>)> = from.iter().map(|&f| (f, plane(part, f))).collect();
    if planes.iter().all(|(_, p)| p.is_some()) {
        return between_values(&planes, &to);
    }
    let axes: Vec<(usize, Option<Axis>)> = from.iter().map(|&f| (f, axis(part, f))).collect();
    if axes.iter().all(|(_, a)| a.is_some()) {
        return between_axis_values(&axes, &to);
    }
    between_values(&planes, &to)
}

/// [`between`] on faces' values rather than a part: each face is its index with its
/// [`plane`] (`from`), or its [`plane`] and [`axis`] (`to`), `None` where the face has none, so
/// a caller holding only stored values measures from flat faces exactly as [`between`] does,
/// with the same checks in the same order and the same tolerances. From an axis, [`between`]
/// uses [`between_axis_values`]. [`MeasureRefusal::NoSuchFace`] is the one
/// refusal it never gives: indexes are only names here.
pub fn between_values(
    from: &[(usize, Option<Plane>)],
    to: &[(usize, Option<Plane>, Option<Axis>)],
) -> Result<Measurement, MeasureRefusal> {
    use MeasureRefusal as R;
    if from.is_empty() {
        return Err(R::NoReference);
    }
    if to.is_empty() {
        return Err(R::NoTarget);
    }
    let reference: Vec<(usize, Plane)> = from
        .iter()
        .map(|&(face, p)| p.map(|p| (face, p)).ok_or(R::ReferenceNotFlat { face }))
        .collect::<Result<_, _>>()?;
    if let Some(&(face, _)) = from.iter().find(|(f, _)| to.iter().any(|(t, _, _)| t == f)) {
        return Err(R::MeasuredFromItself { face });
    }
    let (_, first) = reference[0];
    let n = first.normal;
    for (face, p) in &reference {
        if !parallel(p.normal, n) {
            return Err(R::ReferenceNotParallel { face: *face });
        }
    }
    let base = first.level_along(n);
    for (face, p) in &reference {
        if (p.level_along(n) - base).abs() > LEVEL {
            return Err(R::ReferenceNotOneLevel { face: *face });
        }
    }
    let planes: Option<Vec<(usize, Plane)>> = to
        .iter()
        .map(|&(face, p, _)| p.map(|p| (face, p)))
        .collect();
    let axes: Option<Vec<(usize, Axis)>> = to
        .iter()
        .map(|&(face, _, a)| a.map(|a| (face, a)))
        .collect();
    let (target, level) = if let Some(planes) = planes {
        for (face, p) in &planes {
            if !parallel(p.normal, n) {
                return Err(R::TargetNotParallel { face: *face });
            }
        }
        let level = planes[0].1.level_along(n);
        for (face, p) in &planes {
            if (p.level_along(n) - level).abs() > LEVEL {
                return Err(R::TargetNotOneLevel { face: *face });
            }
        }
        (Target::Plane, level)
    } else if let Some(axes) = axes {
        let first = axes[0].1;
        for (face, a) in &axes {
            if !same_axis(a, &first) {
                return Err(R::TargetNotOneAxis { face: *face });
            }
        }
        if !perpendicular(first.direction, n) {
            return Err(R::AxisAcrossReference);
        }
        (Target::Axis, geom::dot(first.point, n))
    } else {
        return Err(R::TargetMixed);
    };
    let distance = (level - base).abs();
    if distance < LEVEL {
        return Err(R::SameLevel);
    }
    Ok(Measurement {
        target,
        distance,
        direction: n,
        from_level: base,
        to_level: level,
    })
}

/// The distance from one axis, the cylindrical faces `from` (a hole's, boss's or bore's), to a
/// parallel axis, the cylindrical faces `to`: the perpendicular distance between the two lines,
/// a centre distance. Faces are given by stored values as in [`between_values`]: each face's
/// index with its [`axis`] (`from`), or its [`plane`] and [`axis`] (`to`). [`between`] measures
/// an all-cylindrical reference with it. The [`Measurement`]'s `direction` is the unit vector
/// square to the reference axis from its line toward the target's; `from_level` and `to_level`
/// are the lines' positions along it.
///
/// Checks, in order, each refused with the first that fails: [`MeasureRefusal::NoReference`],
/// [`MeasureRefusal::NoTarget`], a reference face without an axis
/// ([`MeasureRefusal::ReferenceNotOneAxis`]), a target face without an axis (flat or other: a
/// distance to flat faces is measured from flat faces, so
/// [`MeasureRefusal::ReferenceNotFlat`] on the first reference face, as [`between_values`]
/// refuses it), [`MeasureRefusal::MeasuredFromItself`], reference faces on one axis
/// ([`same_axis`], [`MeasureRefusal::ReferenceNotOneAxis`]), target faces on one axis
/// ([`MeasureRefusal::TargetNotOneAxis`]), the target axis parallel to the reference within
/// [`PARALLEL`] ([`MeasureRefusal::AxisNotParallel`]), and the two lines apart by at least
/// [`LEVEL`] ([`MeasureRefusal::SameAxis`]).
pub fn between_axis_values(
    from: &[(usize, Option<Axis>)],
    to: &[(usize, Option<Plane>, Option<Axis>)],
) -> Result<Measurement, MeasureRefusal> {
    use MeasureRefusal as R;
    if from.is_empty() {
        return Err(R::NoReference);
    }
    if to.is_empty() {
        return Err(R::NoTarget);
    }
    let reference: Vec<(usize, Axis)> = from
        .iter()
        .map(|&(face, a)| a.map(|a| (face, a)).ok_or(R::ReferenceNotOneAxis { face }))
        .collect::<Result<_, _>>()?;
    let targets: Vec<(usize, Axis)> = to
        .iter()
        .map(|&(face, _, a)| a.map(|a| (face, a)))
        .collect::<Option<_>>()
        .ok_or(R::ReferenceNotFlat {
            face: reference[0].0,
        })?;
    if let Some(&(face, _)) = from.iter().find(|(f, _)| to.iter().any(|(t, _, _)| t == f)) {
        return Err(R::MeasuredFromItself { face });
    }
    let (_, first) = reference[0];
    for (face, a) in &reference {
        if !same_axis(a, &first) {
            return Err(R::ReferenceNotOneAxis { face: *face });
        }
    }
    let (_, target) = targets[0];
    for (face, a) in &targets {
        if !same_axis(a, &target) {
            return Err(R::TargetNotOneAxis { face: *face });
        }
    }
    let u = first.direction;
    if !parallel(target.direction, u) {
        return Err(R::AxisNotParallel);
    }
    let apart = geom::sub(target.point, first.point);
    let across = geom::sub(apart, geom::scale(u, geom::dot(apart, u)));
    let distance = geom::norm(across);
    if distance < LEVEL {
        return Err(R::SameAxis);
    }
    let direction = geom::scale(across, 1.0 / distance);
    Ok(Measurement {
        target: Target::Axis,
        distance,
        direction,
        from_level: geom::dot(first.point, direction),
        to_level: geom::dot(target.point, direction),
    })
}
