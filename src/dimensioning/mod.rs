//! Requirement planning for prismatic holes, patterns and support-plane levels.
//!
//! Ported and adapted from pzfreo/draftwright (same copyright owner),
//! `src/dims/holes.rs` (wants, lattice, line, pitch, consolidation),
//! `src/bridge/holes.rs::established_with`, `src/dims/levels.rs` (ownership, shoulders, repeats),
//! the step-section ownership boundary in `src/dims/steps.rs`,
//! `src/dims/pmi_policy.rs` (datum origins), and `src/{dims,lint}/redundancy.rs`
//! (physical intervals and bounded station walks), origin/main 1c830977.
//! View selection, labels, layout and editor schemes are deliberately absent.
//! See `docs/dimensioning.md` for the input contract and slice boundary.

mod depth;
mod levels;
#[cfg(feature = "presentation")]
mod located;
mod recognition;
mod rules;
mod stated;
#[cfg(test)]
mod tests;

use crate::kernel::pmi;
#[cfg(feature = "presentation")]
pub use located::{Located, LocatedBy, located};
use serde::{Deserialize, Serialize};
pub use stated::coincident;

/// Half the published resolution (0.01 mm): a length below it reads 0.00, so a location shorter
/// than it is a coincidence (`zero length`), and a plane that close to a bound is on the bound.
pub(super) const RESOLUTION: f64 = 0.005;

/// Persistent within a part's face namespace; never a recognition vector index.
pub type Id = String;
pub type FeatureId = String;
pub type Point = [f64; 3];

/// A physical support in the input's part frame. Plane identities include all coplanar faces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Support {
    pub feature: FeatureId,
    pub faces: Vec<usize>,
    pub body: Option<usize>,
    pub at: Point,
    pub plane: bool,
    /// For a curved end (`end:` support) on a cylinder: where the bound touches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangent: Option<Box<Tangent>>,
}

/// Where a part's bound touches a cylinder face: a point on the tangent line, on `face`, and
/// the cylinder's axis (a point, unit direction) and radius, so a writer can anchor a location
/// to the tangent rather than the axis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Tangent {
    pub face: usize,
    pub point: Point,
    pub axis_point: Point,
    pub axis: Point,
    pub radius: f64,
}

impl Support {
    /// A support of `faces` at `at`; `body` starts unset.
    #[must_use]
    pub fn new(feature: FeatureId, faces: Vec<usize>, at: Point, plane: bool) -> Self {
        Self {
            feature,
            faces,
            body: None,
            at,
            plane,
            tangent: None,
        }
    }
}

/// Hole specifications preserve every machined quantity, independently of printed callouts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Hole {
    pub support: Support,
    pub direction: Point,
    pub diameter: f64,
    /// From the surface the hole opens on (the face it is drilled from, outside any mouth
    /// chamfer, countersink or recess), to the bottom. None for through holes: their material
    /// traversal length is not a size requirement.
    /// For an unknown bottom it is the bore's measured extent, which `plan` reports as conveyed
    /// rather than stating as a blind depth, unless a `specified` depth of this hole states it.
    /// Sloping planar entries are measured from the axis/entry-plane intersection.
    pub depth: Option<f64>,
    /// Through material segment length, used only to count drilling across narrow slits.
    pub traversal: Option<f64>,
    pub bottom: crate::features::holes::Bottom,
    pub details: Vec<Size>,
    /// The faces `depth` is measured from: the planar face the hole is drilled from and its
    /// coplanar faces in the body; empty when that face is not planar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start: Vec<usize>,
    /// The faces its sizes and locations are carried on: `support.faces` without a planar
    /// floor (a floor is the depth's, not the hole's axis or diameter). Empty: `support.faces`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carriers: Vec<usize>,
    /// The bore depth's stage (the bore-diameter cylinder faces) and its two ends with their
    /// anchors, as `Size::stage`/`Size::ends` for a step's depth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stage: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<DepthEnd>,
    /// The internal screw thread modelled in this hole's bore, as recognition measured it
    /// (`modelled_threads`): on the hole's solid, coaxial, its minor diameter the bore's,
    /// overlapping the bore along the axis. None when the bore carries no modelled thread (a
    /// cosmetic or PMI-only thread is not geometry: see [`Input::threaded`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<HoleThread>,
    /// A blind hole's drilling depth as a threaded hole states it: the bore's own length plus
    /// the mouth chamfer at its opening, without any recess or countersink (Draftwright's
    /// settled rule, 25 Nov). Published where it can differ from `depth` (a counterbore,
    /// spotface, outer step or countersink); None otherwise and for through holes. `plan`
    /// states it as the `bore.depth` of a threaded hole ([`Input::is_threaded`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill: Option<Drill>,
}

/// A hole's modelled internal thread ([`Hole::thread`]), in millimetres. No nominal
/// designation is inferred.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HoleThread {
    /// The thread's faces (flanks, crests, roots and runouts), ascending.
    pub faces: Vec<usize>,
    pub major_diameter: f64,
    pub minor_diameter: f64,
    pub pitch: f64,
    /// `right` or `left`.
    pub hand: String,
    pub starts: usize,
    /// The threaded length along the axis.
    pub length: f64,
    /// From the hole's mouth (`support.at`) along `direction` to the thread's deep end: a
    /// blind hole's full-thread depth.
    pub depth: f64,
}

/// A blind hole's threaded drilling depth ([`Hole::drill`]): its nominal, the faces it starts
/// from (the planar face at its start, perpendicular to the axis, in the hole's body; empty
/// when there is none) and its two ends, as [`Hole::depth`], [`Hole::start`] and
/// [`Hole::ends`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Drill {
    pub depth: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<DepthEnd>,
}

impl Hole {
    /// The bore depth `plan` states, with the faces it starts from and its ends: for a
    /// *threaded* hole with a [`Hole::drill`], that; else [`Hole::depth`], [`Hole::start`] and
    /// [`Hole::ends`].
    #[must_use]
    pub fn bore_depth(&self, threaded: bool) -> Option<(f64, &[usize], &[DepthEnd])> {
        match self.drill.as_ref() {
            Some(d) if threaded && self.depth.is_some() => Some((d.depth, &d.start, &d.ends)),
            _ => self.depth.map(|d| (d, &self.start[..], &self.ends[..])),
        }
    }
}

/// A recognised feature's own size, stated as recognised: a turned step's diameter (its
/// cylinder faces), or a turned or stock envelope's outer size where no step states it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FeatureSize {
    /// The feature (`turned_steps:<faces>`, ...) and the faces the size is measured on, at a
    /// point on its axis (`plane` false).
    pub support: Support,
    pub size: Size,
}

impl FeatureSize {
    /// The size `size` of the feature at `support`.
    #[must_use]
    pub fn new(support: Support, size: Size) -> Self {
        Self { support, size }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Size {
    /// e.g. bore.diameter, counterbore.depth, countersink.angle. A mouth chamfer below the
    /// countersink ratio is `mouth_chamfer.size` (its radial size, mm) and
    /// `mouth_chamfer.angle` (degrees, to the surface the hole opens on); `far_mouth_chamfer.*`
    /// at a through hole's far end.
    pub role: String,
    pub nominal: f64,
    pub kind: SizeKind,
    /// For a depth, the faces it is measured from (the planar surface the step opens on, with
    /// its coplanar faces in the body); empty for other sizes or a nonplanar start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start: Vec<usize>,
    /// For a depth, the cylinder faces of the stage it measures; for a step's diameter, that
    /// step's own cylinder faces; for a mouth chamfer's size and angle, its cone faces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stage: Vec<usize>,
    /// For a depth, its two ends (from, to) with their anchors; empty when unresolved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<DepthEnd>,
}

impl Size {
    /// A size of `nominal` for `role`.
    #[must_use]
    pub fn new(role: String, nominal: f64, kind: SizeKind) -> Self {
        Self {
            role,
            nominal,
            kind,
            start: vec![],
            stage: vec![],
            ends: vec![],
        }
    }
}
/// What a depth's endpoint lies on, at its station along the hole axis: the planar faces
/// perpendicular to the axis there that bound the stage (a floor, the surface it opens on), else
/// the circular rim edges there (a drill-point shoulder), else a point on the axis derived from
/// the stage's cylinder faces (a sloping or nonplanar entry: CAx-IF PMI RP §5.1.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Anchor {
    Faces(Vec<usize>),
    Edges(Vec<usize>),
    AxisPoint { point: Point, faces: Vec<usize> },
}
/// One end of a depth: its exact station (`dot(point, hole direction)` in the part frame) and
/// what lies there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DepthEnd {
    pub station: f64,
    pub anchor: Anchor,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SizeKind {
    Diameter,
    Length,
    Angle,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Pattern {
    pub members: Vec<FeatureId>,
    pub arrangement: Arrangement,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Arrangement {
    Grid,
    Line,
    BoltCircle { centre: Point, diameter: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Plane {
    pub support: Support,
    pub axis: usize,
    /// Separate solids never acquire a common plane interval owner.
    pub body: usize,
}
/// A plane whose normal is no principal axis: its coplanar faces in one body, on the line of
/// `direction` (the unit normal, pointing to a positive first non-zero component, shared exactly
/// by every plane parallel to it). `support.at` is the plane's point nearest the origin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Inclined {
    pub support: Support,
    pub direction: Point,
    pub body: usize,
    /// The plane's inclination to its nearest principal direction, in degrees. `plan` defers a
    /// plane within `Policy::draft_angle_max_deg` as a draft face; `None` (an `Input` written
    /// before inclinations were recorded) is always located.
    #[serde(default)]
    pub inclination_deg: Option<f64>,
}
/// One step level's faces on no principal plane, each with its inclination to the height axis
/// in degrees. `plan` defers those within `Policy::draft_angle_max_deg` as draft faces, one
/// deferral per level and 0.1 degree; the others are `Input.inclined` planes like any other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct InclinedLevel {
    pub faces: Vec<(usize, f64)>,
}
/// Recognised step supports after feature ownership, in the part's height direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct StepLevels {
    pub axis: usize,
    pub heights: Vec<Support>,
    pub shoulders: Vec<Plane>,
    /// Bore floors a depth measures from a located entry: never located, reported as conveyed
    /// by those holes' depths.
    #[serde(default)]
    pub floors: Vec<MeasuredFloor>,
}
/// A blind bore's floor plane and the holes whose depths measure it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MeasuredFloor {
    pub plane: Plane,
    pub holes: Vec<FeatureId>,
}
impl Default for StepLevels {
    fn default() -> Self {
        Self {
            axis: 2,
            heights: vec![],
            shoulders: vec![],
            floors: vec![],
        }
    }
}
/// An explicit boundary of this slice, anchored to physical faces where available.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Deferred {
    pub id: Id,
    pub faces: Vec<usize>,
    pub family: String,
    /// Why it is deferred, when the family alone does not say (e.g. an inclined plane's angle).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
/// A datum the plan may measure from: its faces, or a stated plane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Datum {
    pub label: String,
    /// The datum's faces: its feature's, or for a datum set by datum targets the faces its
    /// targets lie on (they need not lie on its plane).
    pub faces: Vec<usize>,
    /// The datum plane when it is stated rather than found from `faces` (a datum set by targets,
    /// such as a centre plane between opposed faces). It wins over `faces` as an origin: a normal
    /// on a principal axis gives that axis's origin, any other normal the origin of the inclined
    /// line parallel to it. The origin is a `datum:<label>` support at this plane's point, with
    /// this datum's `faces` (see `docs/dimensioning.md`). In the `Input`'s frame;
    /// `Input::from_recognition` takes it in the part's coordinates, as it takes the faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<DatumPlane>,
}

impl Datum {
    /// A `Datum` from its required fields; the others start empty.
    #[must_use]
    pub fn new(label: String, faces: Vec<usize>) -> Self {
        Self {
            label,
            faces,
            plane: None,
        }
    }
    /// A datum given by its plane (a point on it and its normal), with the faces its targets
    /// lie on (possibly none).
    #[must_use]
    pub fn with_plane(label: String, faces: Vec<usize>, at: Point, normal: Point) -> Self {
        Self {
            label,
            faces,
            plane: Some(DatumPlane {
                at,
                normal,
                body: None,
            }),
        }
    }
    /// The feature id of the origin support a stated plane gives: `datum:<label>`.
    #[must_use]
    pub fn plane_feature(&self) -> FeatureId {
        format!("datum:{}", self.label)
    }
}

/// A stated datum plane: a point on it and its normal (any length, either sense).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DatumPlane {
    pub at: Point,
    pub normal: Point,
    /// The solid its origin support belongs to: `Input::from_recognition` sets it when the
    /// datum's faces all lie on one solid; None otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<usize>,
}
// `Datum` is `Eq`; a datum plane's coordinates are finite.
impl Eq for DatumPlane {}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Origin {
    #[default]
    Automatic,
    Minimum,
    Maximum,
    Datum(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Policy {
    pub origins: [Origin; 3],
    pub general_tolerance: bool,
    /// Keep determined, untoleranced intervals as references rather than conveying them away.
    pub references: bool,
    /// A plane inclined to its nearest principal direction by at most this many degrees is a
    /// draft face: deferred (`inclined plane`, with its inclination), never a level or an
    /// inclined location. 5 by default; 0 locates every inclined plane. Applied by `plan`, so
    /// the same `Input` plans under any limit.
    #[serde(default = "default_draft_angle_max_deg")]
    pub draft_angle_max_deg: f64,
}
fn default_draft_angle_max_deg() -> f64 {
    5.
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            origins: std::array::from_fn(|_| Origin::Automatic),
            general_tolerance: true,
            references: false,
            draft_angle_max_deg: default_draft_angle_max_deg(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Tolerance {
    Untoleranced,
    General,
    Basic,
    /// An opaque exact tolerance/precision contract supplied by the consumer.
    Explicit(String),
}

/// A location contract (an answered `hole.location` or `hole.position`): its member holes are
/// located with `tolerance` from the datums it names, by their own hole grammar, before any
/// coincident consolidation, and these claims win over generated locations as specified ones do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Contract {
    /// Hole feature ids (`hole:<faces>`).
    pub members: Vec<FeatureId>,
    pub tolerance: Tolerance,
    /// Datum labels the locations measure from (a position's datum frame); empty: the contract
    /// governs only its members' pitches and bolt circle diameter.
    #[serde(default)]
    pub datums: Vec<String>,
}

impl Contract {
    /// A contract locating `members` with `tolerance` from the datums labelled `datums`.
    #[must_use]
    pub fn new(members: Vec<FeatureId>, tolerance: Tolerance, datums: Vec<String>) -> Self {
        Self {
            members,
            tolerance,
            datums,
        }
    }
}

/// Typed input; all positions and axes are in `frame` coordinates, lengths in millimetres.
/// `specified` contains already stated requirements; these win over generated equivalents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Input {
    pub frame: crate::frames::PartFrame,
    pub bounds: [Point; 2],
    pub holes: Vec<Hole>,
    /// Recognised feature sizes other than holes': turned diameters, envelope sizes.
    #[serde(default)]
    pub sizes: Vec<FeatureSize>,
    pub patterns: Vec<Pattern>,
    /// All principal planes, including deferred ones, remain available to datum lookup.
    pub planes: Vec<Plane>,
    /// Where a bound of the part has no principal plane: the curved face(s) touching it, per
    /// axis, bound and body (`support.plane` false, `at` the tangent station on the bound).
    #[serde(default)]
    pub ends: Vec<Plane>,
    /// Planes on no principal axis that a location may measure (not chamfers, fillets, blends
    /// or a hole's own faces); parallel ones are located from one another. Every candidate is
    /// kept with its inclination: `plan` defers those within `Policy::draft_angle_max_deg`
    /// (draft faces), so one `Input` plans under any limit.
    #[serde(default)]
    pub inclined: Vec<Inclined>,
    /// Step-level faces on no principal plane, with their inclinations: `plan` defers those
    /// within `Policy::draft_angle_max_deg` (see `InclinedLevel`).
    #[serde(default)]
    pub inclined_levels: Vec<InclinedLevel>,
    pub steps: StepLevels,
    /// False when the envelope belongs to a later-slice round/turned/stock owner.
    pub cartesian_envelope: bool,
    pub deferred: Vec<Deferred>,
    pub datums: Vec<Datum>,
    /// Round axes may corroborate small bolt circles; they are not dimensioned in slice 1.
    pub round_axes: Vec<(Point, Point)>,
    pub specified: Vec<Required>,
    /// Location contracts; their claims are added to `specified` as `contract:<id>`.
    #[serde(default)]
    pub contracts: Vec<Contract>,
    /// Features (hole ids) a position tolerance controls: a General location shared with
    /// unpositioned features keeps only those (see `docs/dimensioning.md`).
    #[serde(default)]
    pub positioned: Vec<FeatureId>,
    /// Holes (ids; a pattern's members one by one) the caller knows are threaded, as a thread
    /// callout in the file's PMI owns them, whether or not the thread is modelled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threaded: Vec<FeatureId>,
    /// Faces whose plane another planner locates (for example the walls of a pocket, slot or
    /// section recess a caller dimensions by its own callouts). A shoulder level
    /// (`StepLevels::shoulders`) with any of these faces is not located: `plan` reports its
    /// location as conveyed, with no `by` and `why` "deferred: owned by the caller's planner".
    /// Empty (the default, and JSON without the field): every shoulder is located.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owned_elsewhere: Vec<usize>,
    pub policy: Policy,
}

impl Input {
    /// Whether hole *h* is threaded: a modelled thread ([`Hole::thread`]) or one the caller
    /// marks ([`Input::threaded`]).
    #[must_use]
    pub fn is_threaded(&self, h: &Hole) -> bool {
        h.thread.is_some() || self.threaded.contains(&h.support.feature)
    }

    /// Hole *h*'s planned bore depth ([`Hole::bore_depth`]).
    #[must_use]
    pub fn bore_depth<'h>(&self, h: &'h Hole) -> Option<(f64, &'h [usize], &'h [DepthEnd])> {
        h.bore_depth(self.is_threaded(h))
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Kind {
    Size {
        feature: FeatureId,
        role: String,
        kind: SizeKind,
    },
    /// The distance between `from` and `to` along `direction`: a unit vector, the normal of
    /// the planes it measures (pointing to a positive first non-zero component), so a principal
    /// location is along `[1, 0, 0]`, `[0, 1, 0]` or `[0, 0, 1]`. JSON written before 0.7.0 with
    /// an integer `axis` reads as that axis's direction.
    Location {
        from: Support,
        to: Support,
        #[serde(alias = "axis", deserialize_with = "direction_or_axis")]
        direction: Point,
    },
}

/// A location's direction, or an older JSON's principal axis index.
fn direction_or_axis<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Point, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Axis(usize),
        Direction(Point),
    }
    match Either::deserialize(d)? {
        Either::Axis(k) if k < 3 => Ok(axis_direction(k)),
        Either::Axis(k) => Err(serde::de::Error::custom(format!(
            "axis {k} is not 0, 1 or 2"
        ))),
        Either::Direction(p) => Ok(p),
    }
}

/// The unit direction of principal axis `k` (0, 1 or 2).
#[must_use]
pub fn axis_direction(k: usize) -> Point {
    let mut d = [0.; 3];
    d[k] = 1.;
    d
}

impl Kind {
    /// A location's principal axis (0, 1 or 2), if its direction is one; `None` for a size or
    /// an oblique location.
    #[must_use]
    pub fn axis(&self) -> Option<usize> {
        match self {
            Kind::Location { direction, .. } => (0..3).find(|&k| *direction == axis_direction(k)),
            Kind::Size { .. } => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PatternRole {
    FirstMember,
    Centre,
    Pitch { intervals: usize },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Required {
    pub id: Id,
    pub kind: Kind,
    pub nominal: f64,
    pub count: usize,
    pub pattern: Option<PatternRole>,
    pub tolerance: Tolerance,
    pub reference: Option<Vec<Id>>,
    /// All quantities stated by this requirement, including displaced coincident claims.
    pub covers: Vec<FeatureId>,
    /// For a depth, the faces it is measured from (its feature's `Size::start`); for a specified
    /// depth of another value on the same feature, the plane it then starts from (e.g. a
    /// counterbore floor). Empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start: Vec<usize>,
}

impl Required {
    /// A `Required` from its required fields; the others start empty.
    #[must_use]
    pub fn new(id: Id, kind: Kind, nominal: f64, count: usize, tolerance: Tolerance) -> Self {
        Self {
            id,
            kind,
            nominal,
            count,
            pattern: None,
            tolerance,
            reference: None,
            covers: Vec::new(),
            start: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Conveyed {
    pub id: Id,
    /// Empty only for explicit deferrals (why starts with "deferred:") and for quantities that
    /// are not established: an unknown bottom's depth ("bottom is unknown") and a location with
    /// no physical support ("no physical support"), and a zero-length location ("zero length"),
    /// and a location a round outline's axis states ("on the axis:").
    pub by: Vec<Id>,
    pub why: String,
}

impl Required {
    /// Lower into a consumer's PMI feature table. Stable planner ids are separate from the
    /// kernel's arena indices. Angle sizes use Equal selection; nominals remain in degrees.
    pub fn dimension_kind(
        &self,
        mut feature: impl FnMut(&str) -> pmi::FeatureId,
    ) -> pmi::DimensionKind {
        match &self.kind {
            Kind::Size {
                feature: id, kind, ..
            } => pmi::DimensionKind::Size {
                feature: feature(id),
                kind: if *kind == SizeKind::Diameter {
                    pmi::SizeKind::Diameter
                } else {
                    pmi::SizeKind::Other(
                        if *kind == SizeKind::Angle {
                            "angle"
                        } else {
                            "length"
                        }
                        .into(),
                    )
                },
                path: None,
                angle: (*kind == SizeKind::Angle).then_some(pmi::AngleSelection::Equal),
            },
            Kind::Location { from, to, .. } => pmi::DimensionKind::Location {
                from: feature(&from.feature),
                to: feature(&to.feature),
                kind: pmi::LocationKind::LinearDistance,
                path: None,
                directed: false,
                angle: None,
            },
        }
    }
}
impl Pattern {
    pub fn id(&self) -> FeatureId {
        rules::group_id(&self.members)
    }
    /// Populate the consumer's feature arena without leaking its indices into planner ids.
    pub fn pmi_feature(&self, mut member: impl FnMut(&str) -> pmi::FeatureId) -> pmi::Feature {
        let mut members = self.members.clone();
        members.sort();
        members.dedup();
        pmi::Feature::Group {
            members: members.iter().map(|m| member(m)).collect(),
            kind: pmi::GroupKind::PatternOfFeatures,
        }
    }
}

/// Deterministic, view- and wording-independent planning. No input or recognition is mutated.
pub fn plan(input: &Input) -> (Vec<Required>, Vec<Conveyed>) {
    rules::plan(&recognition::with_draft_limit(input))
}

/// The group support (feature `pattern[...]`, at its centre) of every established grid and bolt
/// circle in `input`, as `plan`'s locations name it, so a caller can resolve a pattern's faces to
/// its origin without planning each pattern on its own. Sorted by feature.
pub fn pattern_origins(input: &Input) -> Vec<Support> {
    rules::pattern_origins(input)
}
