//! The simulated datum of each datum that targets establish, per datum system
//! ([`datum_frames`]). The rules, their sources and their grades are in `docs/step-ap242.md`,
//! "Datum reference frames from datum targets".
use super::targets::{TargetFaces, TargetOn, on_face_tolerance, stated_faces, target_faces};
use crate::{
    Part,
    cloud::FaceProbe,
    geom::{self, Surface, V3},
    pmi::*,
};

/// Linear tolerance, relative to the part's bounding diagonal, for "targets lie in one plane",
/// "two targets agree after projection" and "opposed targets pair symmetrically". 1e-5 of the
/// diagonal is about 0.01 mm on a 1 m part: well above the round-off of the written target
/// coordinates (NIST CTC-02 writes them as single-precision floats, about 6e-5 mm at 700 mm,
/// and its mirrored B targets differ by 1.4e-5 mm), and well below any stepped-datum offset.
pub const FRAME_LINEAR_TOLERANCE: f64 = 1e-5;

/// Absolute floor of the linear tolerance, in millimetres, for very small parts.
const LINEAR_FLOOR_MM: f64 = 1e-6;

/// Angular tolerance, in radians, above which a face's inclination to its simulated datum is
/// reported as draft, and a target's stated axis as disagreeing with its face (1e-4 rad is
/// about 0.006°: above the round-off of written directions, below any real draft).
pub const FRAME_ANGLE_TOLERANCE: f64 = 1e-4;

/// A plane: a point on it and its unit normal. For a plane taken from faces the normal points
/// away from their material (the faces' outward normal, never the file's target axis); for a
/// centre plane between opposed targets it points to the side of the datum's first listed
/// target. Millimetres, part coordinates.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[non_exhaustive]
pub struct DatumPlane {
    pub point: V3,
    pub normal: V3,
}

impl DatumPlane {
    /// The signed distance of `q` from the plane, positive on the normal's side.
    #[must_use]
    pub fn offset(&self, q: V3) -> f64 {
        geom::dot(geom::sub(q, self.point), self.normal)
    }
}

/// The datum reference frame of one datum system that cites a datum with targets.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[non_exhaustive]
pub struct DatumFrame {
    pub system: DatumSystem,
    /// The tolerances citing this system, ascending.
    pub tolerances: Vec<ToleranceId>,
    /// Every datum the system cites, in precedence order.
    pub datums: Vec<FrameDatum>,
}

impl DatumFrame {
    /// The plane of the datum labelled `label` in this frame: its simulated plane, or the plane
    /// of its feature when that is one flat plane.
    #[must_use]
    pub fn plane(&self, label: &DatumLabel) -> Option<&DatumPlane> {
        self.datums
            .iter()
            .find(|d| &d.label == label)
            .and_then(|d| d.simulated.plane())
    }
}

/// One datum of a frame.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[non_exhaustive]
pub struct FrameDatum {
    /// 0 primary, 1 secondary, 2 tertiary: the compartment the datum is cited in.
    pub precedence: usize,
    pub datum: DatumId,
    pub label: DatumLabel,
    /// The datum's targets and their faces ([`target_faces`]).
    pub targets: Vec<TargetFaces>,
    pub simulated: Simulated,
    /// Facts about the targets and faces, whatever the result.
    pub findings: Vec<FrameFinding>,
}

/// The simulated datum.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum Simulated {
    /// A plane derived from the datum's targets by `basis`.
    Plane {
        plane: DatumPlane,
        basis: Basis,
        /// The faces the targets lie on, ascending.
        faces: Vec<FaceIndex>,
    },
    /// The datum has a datum feature: its faces stand, and any targets only mark where it is
    /// contacted. `plane` is set only when the faces are flat and lie in one plane; no plane or
    /// axis is computed otherwise.
    FromFeature {
        faces: Vec<FaceIndex>,
        plane: Option<DatumPlane>,
    },
    /// No simulated datum: never a best fit or a guess.
    NotDetermined { reason: NotDetermined, text: String },
}

impl Simulated {
    /// The plane, when there is one.
    #[must_use]
    pub fn plane(&self) -> Option<&DatumPlane> {
        match self {
            Simulated::Plane { plane, .. } => Some(plane),
            Simulated::FromFeature { plane, .. } => plane.as_ref(),
            Simulated::NotDetermined { .. } => None,
        }
    }
}

/// How a simulated plane was derived. Each rule's source and its grade are in
/// `docs/step-ap242.md`; [`Basis::grade`] gives the grade.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum Basis {
    /// A primary datum from three or more non-collinear targets lying in one plane: that plane
    /// (Y14.5M-1994 §4.6, as quoted, clause number unverified).
    ThreeOrMoreCoplanarTargets,
    /// A secondary or tertiary datum: the plane perpendicular to the higher-precedence datums,
    /// through its targets; the faces' own normals and draft are ignored (secondary sources).
    PerpendicularToHigherThroughTargets,
    /// Targets of one letter on two opposed surfaces: the centre plane midway between them
    /// (equalizing; Y14.5M-1994 §4.6.6 and 2009 §4.24.6 as quoted, to be confirmed against a
    /// copy of the standard).
    CentrePlaneFromOpposedTargets,
    /// A single area target on a flat face: that face's plane (inferred).
    AreaTargetFace,
}

impl Basis {
    /// A label a consumer can show.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Basis::ThreeOrMoreCoplanarTargets => "plane through three or more coplanar targets",
            Basis::PerpendicularToHigherThroughTargets => {
                "perpendicular to higher-precedence datums, through the targets"
            }
            Basis::CentrePlaneFromOpposedTargets => {
                "centre plane from opposed targets (equalizing)"
            }
            Basis::AreaTargetFace => "plane of the flat face of a single area target",
        }
    }

    /// The grade of the rule's source.
    #[must_use]
    pub fn grade(self) -> SourceGrade {
        match self {
            Basis::ThreeOrMoreCoplanarTargets | Basis::CentrePlaneFromOpposedTargets => {
                SourceGrade::QuotedUnverified
            }
            Basis::PerpendicularToHigherThroughTargets => SourceGrade::Secondary,
            Basis::AreaTargetFace => SourceGrade::Inferred,
        }
    }
}

/// The grade of a rule's source, as the datum-target standards research (30 Nov 2026) grades
/// it. No licensed copy of the standards was available.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum SourceGrade {
    /// Standard text seen in an official preview or a NIST paper.
    Quoted,
    /// Standard text as quoted by a third party, not checked against the standard.
    QuotedUnverified,
    /// A secondary source (textbook, metrology software, NIST description).
    Secondary,
    /// Inferred: no source states it.
    Inferred,
}

/// Why no simulated datum is reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum NotDetermined {
    /// Too few targets for the datum's precedence (a primary needs three, a secondary two).
    TooFew,
    /// The targets lie on one line (primary) or along the higher datum's normal (secondary).
    Collinear,
    /// The targets do not lie in one plane: a stepped datum, which the standard positions by
    /// basic offsets that are not read.
    NonCoplanar,
    /// Targets on opposed surfaces that do not pair symmetrically.
    NotSymmetric,
    /// The faces of the targets point neither one way nor opposed.
    InconsistentSides,
    /// A movable target: its simulator position is not fixed.
    Movable,
    /// The targets would define an axis or point (a circular-curve target, or a target on a
    /// face that is not flat), which this does not derive.
    DefinesAxis,
    /// A target lies on no single face.
    NoFace,
    /// A target has no position (an area target among several).
    NoPosition,
    /// The datum is part of a common datum (A–B), which this does not derive.
    CommonDatum,
    /// A higher-precedence datum has no plane, so this one has no orientation.
    HigherNotDetermined,
}

/// A fact about a datum's targets or faces.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum FrameFinding {
    /// A face of the datum's targets is inclined to the simulated plane by `degrees` (draft).
    Draft { face: FaceIndex, degrees: f64 },
    /// A target's stated placement axis is not its face's outward normal at the target; the
    /// material side is taken from the face.
    AxisDisagrees {
        target: DatumTargetId,
        number: u32,
        axis: V3,
        outward: V3,
    },
}

/// One target, located.
struct Contact {
    number: u32,
    face: Option<usize>,
    point: Option<V3>,
    outward: Option<V3>,
    shape: TargetShape,
    movable: bool,
}

struct Tol {
    linear: f64,
    on_face: f64,
}

/// For each datum system that cites a datum with targets, in the order tolerances first cite
/// it, the datum reference frame: per cited datum, its simulated plane with the basis it was
/// derived by, or the reason it is not determined. `part` is the part `p` was read for.
#[must_use]
pub fn datum_frames(part: &Part, p: &PartPmi) -> Vec<DatumFrame> {
    let diagonal = part.bounds().diagonal();
    let tol = Tol {
        linear: (FRAME_LINEAR_TOLERANCE * diagonal).max(LINEAR_FLOOR_MM),
        on_face: on_face_tolerance(part),
    };
    let all_targets = target_faces(part, p);
    let mut frames: Vec<DatumFrame> = Vec::new();
    for (t, gt) in p.tolerances.iter().enumerate() {
        let Some(system) = &gt.datums else { continue };
        if let Some(f) = frames.iter_mut().find(|f| &f.system == system) {
            f.tolerances.push(ToleranceId(t));
            continue;
        }
        let cites_targets = system.compartments().iter().any(|c| {
            c.references.iter().any(|r| {
                p.datums
                    .get(r.datum.0)
                    .is_some_and(|d| !d.targets().is_empty())
            })
        });
        if cites_targets {
            frames.push(DatumFrame {
                system: system.clone(),
                tolerances: vec![ToleranceId(t)],
                datums: frame_datums(part, p, system, &all_targets, &tol),
            });
        }
    }
    frames
}

fn frame_datums(
    part: &Part,
    p: &PartPmi,
    system: &DatumSystem,
    all_targets: &[TargetFaces],
    tol: &Tol,
) -> Vec<FrameDatum> {
    let mut out = Vec::new();
    // The higher datums' normals, orthonormalised; `None` once one has no plane.
    let mut higher: Option<Vec<V3>> = Some(Vec::new());
    for (precedence, compartment) in system.compartments().iter().enumerate() {
        let common = compartment.references.len() > 1;
        let mut normal = None;
        for r in &compartment.references {
            let Some(datum) = p.datums.get(r.datum.0) else {
                continue;
            };
            let targets: Vec<TargetFaces> = all_targets
                .iter()
                .filter(|t| t.datum == r.datum)
                .cloned()
                .collect();
            let contacts: Vec<Contact> = targets.iter().map(|t| contact(part, p, t, tol)).collect();
            let simulated = if let Some(feature) = datum.feature() {
                let faces = stated_faces(p, feature);
                let plane = faces_plane(part, &faces, tol);
                Simulated::FromFeature { faces, plane }
            } else if common {
                not(
                    NotDetermined::CommonDatum,
                    "the datum is part of a common datum".into(),
                )
            } else if let Some(h) = &higher {
                match simulate(part, &contacts, h, tol) {
                    Ok((plane, basis)) => {
                        let mut faces: Vec<FaceIndex> = contacts
                            .iter()
                            .filter_map(|c| c.face.map(FaceIndex))
                            .collect();
                        faces.sort_unstable();
                        faces.dedup();
                        Simulated::Plane {
                            plane,
                            basis,
                            faces,
                        }
                    }
                    Err((reason, text)) => not(reason, text),
                }
            } else {
                not(
                    NotDetermined::HigherNotDetermined,
                    "a higher-precedence datum has no plane".into(),
                )
            };
            let findings = findings(&targets, &contacts, &simulated, p);
            if !common {
                normal = simulated.plane().map(|pl| pl.normal);
            }
            out.push(FrameDatum {
                precedence,
                datum: r.datum,
                label: datum.label().clone(),
                targets,
                simulated,
                findings,
            });
        }
        higher = match (higher, normal) {
            (Some(mut h), Some(n)) => {
                let q = project(n, &h);
                match geom::unit(q).filter(|_| geom::norm(q) > FRAME_ANGLE_TOLERANCE) {
                    Some(u) => {
                        h.push(u);
                        Some(h)
                    }
                    None => None,
                }
            }
            _ => None,
        };
    }
    out
}

fn not(reason: NotDetermined, text: String) -> Simulated {
    Simulated::NotDetermined { reason, text }
}

fn contact(part: &Part, p: &PartPmi, t: &TargetFaces, tol: &Tol) -> Contact {
    let target = &p.datum_targets[t.target.0];
    let point = target
        .placement()
        .map(|pl| pl.origin.clone().map(|l| l.mm()));
    let candidates = match &t.faces {
        TargetOn::Stated(f) | TargetOn::Measured(f) | TargetOn::Ambiguous(f) => f.clone(),
        _ => Vec::new(),
    };
    let face = match (candidates.as_slice(), &t.faces, point) {
        (_, TargetOn::Ambiguous(_), _) => None,
        ([one], _, _) => Some(one.0),
        (many, _, Some(q)) if many.len() > 1 => {
            let on: Vec<usize> = many
                .iter()
                .map(|f| f.0)
                .filter(|&f| FaceProbe::new(part, f).distance(q) <= tol.on_face)
                .collect();
            (on.len() == 1).then(|| on[0])
        }
        _ => None,
    };
    let outward = face.and_then(|f| match point {
        Some(q) => part.outward_at(f, q),
        None => face_plane(part, f).map(|pl| pl.normal),
    });
    Contact {
        number: target.number(),
        face,
        point,
        outward,
        shape: target.shape().clone(),
        movable: target.movable().is_some(),
    }
}

/// The plane of a face whose surface is a plane, outward.
fn face_plane(part: &Part, face: usize) -> Option<DatumPlane> {
    let f = &part.faces[face];
    let Surface::Plane { frame } = &f.surface else {
        return None;
    };
    Some(DatumPlane {
        point: frame.origin,
        normal: if f.reversed {
            geom::scale(frame.z, -1.0)
        } else {
            frame.z
        },
    })
}

fn is_flat(part: &Part, face: usize) -> bool {
    matches!(part.faces[face].surface, Surface::Plane { .. })
        || matches!(part.recovered(face), Some(Surface::Plane { .. }))
}

/// The plane of a datum feature's faces, when they are all planes lying in one plane with one
/// outward side.
fn faces_plane(part: &Part, faces: &[FaceIndex], tol: &Tol) -> Option<DatumPlane> {
    let first = face_plane(part, faces.first()?.0)?;
    for f in &faces[1..] {
        let pl = face_plane(part, f.0)?;
        if geom::dot(pl.normal, first.normal) < FRAME_ANGLE_TOLERANCE.cos()
            || first.offset(pl.point).abs() > tol.linear
        {
            return None;
        }
    }
    Some(first)
}

/// `v` with its components along the orthonormal `h` removed.
fn project(v: V3, h: &[V3]) -> V3 {
    h.iter()
        .fold(v, |v, &n| geom::sub(v, geom::scale(n, geom::dot(v, n))))
}

type Derived = Result<(DatumPlane, Basis), (NotDetermined, String)>;

fn simulate(part: &Part, contacts: &[Contact], higher: &[V3], tol: &Tol) -> Derived {
    let name = |c: &Contact| format!("target {}", c.number);
    if contacts.is_empty() {
        return Err((NotDetermined::TooFew, "the datum has no targets".into()));
    }
    if let Some(c) = contacts.iter().find(|c| c.movable) {
        return Err((NotDetermined::Movable, format!("{} is movable", name(c))));
    }
    if let Some(c) = contacts
        .iter()
        .find(|c| matches!(c.shape, TargetShape::CircularCurve { .. }))
    {
        return Err((
            NotDetermined::DefinesAxis,
            format!("{} is a circular curve", name(c)),
        ));
    }
    let mut outward = Vec::new();
    for c in contacts {
        let (Some(face), Some(n)) = (c.face, c.outward) else {
            return Err((
                NotDetermined::NoFace,
                format!("{} lies on no single face", name(c)),
            ));
        };
        if !is_flat(part, face) {
            return Err((
                NotDetermined::DefinesAxis,
                format!("{} lies on face {face}, which is not flat", name(c)),
            ));
        }
        outward.push(n);
    }
    // A single area target on a flat face: that face's plane, made perpendicular to the higher
    // datums.
    if let [c] = contacts
        && matches!(
            c.shape,
            TargetShape::Circle { .. } | TargetShape::Rectangle { .. } | TargetShape::Area(_)
        )
    {
        let n = geom::unit(project(outward[0], higher))
            .filter(|_| geom::norm(project(outward[0], higher)) > FRAME_ANGLE_TOLERANCE);
        let point = c
            .point
            .or_else(|| c.face.and_then(|f| face_plane(part, f)).map(|pl| pl.point));
        return match (n, point) {
            (Some(normal), Some(point)) => {
                Ok((DatumPlane { point, normal }, Basis::AreaTargetFace))
            }
            _ => Err((
                NotDetermined::InconsistentSides,
                format!("{}'s face is parallel to a higher datum", name(c)),
            )),
        };
    }
    let mut points = Vec::new();
    for c in contacts {
        let Some(q) = c.point else {
            return Err((
                NotDetermined::NoPosition,
                format!("{} has no position", name(c)),
            ));
        };
        points.push(q);
    }
    // Each face's outward normal with the higher datums' normals removed: which side it is on.
    let mut sides = Vec::new();
    for (c, n) in contacts.iter().zip(&outward) {
        let q = project(*n, higher);
        if geom::norm(q) <= 0.5 {
            return Err((
                NotDetermined::InconsistentSides,
                format!("{}'s face is nearly parallel to a higher datum", name(c)),
            ));
        }
        sides.push(geom::unit(q).unwrap_or(q));
    }
    let mut side_of = Vec::new();
    for (c, s) in contacts.iter().zip(&sides) {
        let d = geom::dot(*s, sides[0]);
        if d.abs() < 0.5 {
            return Err((
                NotDetermined::InconsistentSides,
                format!(
                    "{}'s face points neither with nor against the others",
                    name(c)
                ),
            ));
        }
        side_of.push(d > 0.0);
    }
    if side_of.iter().all(|&s| s) {
        one_side(&points, &sides, higher, tol)
    } else {
        opposed(&points, &sides, &side_of, higher, tol)
    }
}

fn mean(points: &[V3]) -> V3 {
    let s = points.iter().fold([0.0; 3], |a, &p| geom::add(a, p));
    geom::scale(s, 1.0 / points.len() as f64)
}

/// The farthest of `points` from `from` by `measure`, and that distance.
fn farthest(points: &[V3], measure: impl Fn(V3) -> f64) -> (V3, f64) {
    points
        .iter()
        .map(|&q| (q, measure(q)))
        .fold(([0.0; 3], -1.0), |a, b| if b.1 > a.1 { b } else { a })
}

/// Targets all on faces facing one way.
fn one_side(points: &[V3], sides: &[V3], higher: &[V3], tol: &Tol) -> Derived {
    let plane = through(points, mean(sides), higher, tol, "target")?;
    let basis = if higher.is_empty() {
        Basis::ThreeOrMoreCoplanarTargets
    } else {
        Basis::PerpendicularToHigherThroughTargets
    };
    Ok((plane, basis))
}

/// The plane through `points` perpendicular to the orthonormal `higher` normals (3-2-1: a
/// primary needs three points not on a line, a secondary two apart across the primary's
/// normal, a tertiary one), its normal on the side of `side`; every point must lie on it.
fn through(
    points: &[V3],
    side: V3,
    higher: &[V3],
    tol: &Tol,
    what: &str,
) -> Result<DatumPlane, (NotDetermined, String)> {
    let p0 = points[0];
    let normal = match higher.len() {
        0 => {
            if points.len() < 3 {
                return Err((
                    NotDetermined::TooFew,
                    format!(
                        "a primary datum from {} {what}(s) (three needed)",
                        points.len()
                    ),
                ));
            }
            let (p1, d1) = farthest(points, |q| geom::dist(q, p0));
            let axis = geom::unit(geom::sub(p1, p0)).unwrap_or([1.0, 0.0, 0.0]);
            let off_line = |q: V3| {
                let v = geom::sub(q, p0);
                geom::norm(geom::sub(v, geom::scale(axis, geom::dot(v, axis))))
            };
            let (p2, d2) = farthest(points, off_line);
            if d1 <= tol.linear || d2 <= tol.linear {
                return Err((
                    NotDetermined::Collinear,
                    format!("the {what}s lie on one line"),
                ));
            }
            geom::unit(geom::cross(geom::sub(p1, p0), geom::sub(p2, p0)))
        }
        1 => {
            if points.len() < 2 {
                return Err((
                    NotDetermined::TooFew,
                    format!("a secondary datum from one {what} (two needed)"),
                ));
            }
            let (p1, d) = farthest(points, |q| geom::norm(project(geom::sub(q, p0), higher)));
            if d <= tol.linear {
                return Err((
                    NotDetermined::Collinear,
                    format!("the {what}s lie along the primary datum's normal"),
                ));
            }
            geom::unit(geom::cross(higher[0], project(geom::sub(p1, p0), higher)))
        }
        _ => geom::unit(geom::cross(higher[0], higher[1])),
    };
    let Some(mut normal) = normal else {
        return Err((
            NotDetermined::Collinear,
            format!("the {what}s define no plane"),
        ));
    };
    if geom::dot(normal, side) < 0.0 {
        normal = geom::scale(normal, -1.0);
    }
    let plane = DatumPlane {
        point: mean(points),
        normal,
    };
    let worst = points
        .iter()
        .map(|&q| plane.offset(q).abs())
        .fold(0.0, f64::max);
    if worst > tol.linear {
        return Err((
            NotDetermined::NonCoplanar,
            format!(
                "the {what}s are up to {worst:.4} mm out of one plane (a stepped datum needs basic offsets, which are not read)"
            ),
        ));
    }
    Ok(plane)
}

/// Targets on two opposed sides: the centre plane, from symmetric pairs.
fn opposed(points: &[V3], sides: &[V3], side_of: &[bool], higher: &[V3], tol: &Tol) -> Derived {
    let pick = |s: bool| -> Vec<usize> { (0..points.len()).filter(|&i| side_of[i] == s).collect() };
    let (one, other) = (pick(true), pick(false));
    if one.len() != other.len() {
        return Err((
            NotDetermined::NotSymmetric,
            format!(
                "{} target(s) on one side and {} on the other",
                one.len(),
                other.len()
            ),
        ));
    }
    let side_mean = |ix: &[usize]| mean(&ix.iter().map(|&i| sides[i]).collect::<Vec<_>>());
    let n0 = geom::unit(geom::sub(side_mean(&one), side_mean(&other))).unwrap_or(sides[0]);
    // Pair each target with the nearest one opposite, seen along n0.
    let mut unused = other.clone();
    let mut pairs = Vec::new();
    for &a in &one {
        let across = |b: usize| geom::norm(project(geom::sub(points[b], points[a]), &[n0]));
        let k = (0..unused.len())
            .min_by(|&x, &y| across(unused[x]).total_cmp(&across(unused[y])))
            .unwrap_or(0);
        pairs.push((points[a], points[unused.remove(k)]));
    }
    // The centre plane passes through the pairs' midpoints, by the same 3-2-1 counts as
    // targets on one side, and each pair must be mirror images in it.
    let middles: Vec<V3> = pairs
        .iter()
        .map(|&(a, b)| geom::scale(geom::add(a, b), 0.5))
        .collect();
    let plane = through(&middles, n0, higher, tol, "opposed pair midpoint")?;
    for &(a, b) in &pairs {
        let skew = geom::norm(project(geom::sub(a, b), &[plane.normal]));
        if skew > tol.linear {
            return Err((
                NotDetermined::NotSymmetric,
                format!("opposed targets at {a:?} and {b:?} are not mirror images ({skew:.4} mm)"),
            ));
        }
    }
    Ok((plane, Basis::CentrePlaneFromOpposedTargets))
}

fn findings(
    targets: &[TargetFaces],
    contacts: &[Contact],
    simulated: &Simulated,
    p: &PartPmi,
) -> Vec<FrameFinding> {
    let mut out = Vec::new();
    for (t, c) in targets.iter().zip(contacts) {
        let axis = p.datum_targets[t.target.0]
            .placement()
            .and_then(|pl| pl.axis.as_ref())
            .and_then(|a| geom::unit(a.0.clone().map(|x| x.to_f64())));
        if let (Some(axis), Some(outward)) = (axis, c.outward)
            && geom::dot(axis, outward) < FRAME_ANGLE_TOLERANCE.cos()
        {
            out.push(FrameFinding::AxisDisagrees {
                target: t.target,
                number: c.number,
                axis,
                outward,
            });
        }
    }
    if let Simulated::Plane { plane, .. } = simulated {
        let mut seen = Vec::new();
        for c in contacts {
            let (Some(face), Some(n)) = (c.face, c.outward) else {
                continue;
            };
            if seen.contains(&face) {
                continue;
            }
            seen.push(face);
            let angle = geom::dot(n, plane.normal).abs().min(1.0).acos();
            if angle > FRAME_ANGLE_TOLERANCE {
                out.push(FrameFinding::Draft {
                    face: FaceIndex(face),
                    degrees: angle.to_degrees(),
                });
            }
        }
    }
    out
}
