//! The part faces each datum target lies on ([`target_faces`]).
use crate::{Part, cloud::FaceProbe, pmi::*};

/// Relative tolerance on the part's bounding diagonal for "the origin lies on the face".
///
/// Target origins are written from the exact model, so they lie on their face to modelling
/// precision: on the NIST files (CTC-02, CTC-05, FTC-06) every measured origin is within
/// 1.3e-6 mm of its face, and the next nearest face is at least 8.9 mm away. 1e-6 of the
/// diagonal (about 1 µm on a 1 m part) is well above the round-off of written decimals and of
/// the distance computation, and far below any feature size; it scales with the part so inch
/// and millimetre files behave alike.
pub const TARGET_ON_FACE_TOLERANCE: f64 = 1e-6;

/// Absolute floor, in millimetres, for very small parts.
const TOLERANCE_FLOOR_MM: f64 = 1e-7;

/// The faces one datum target lies on, for the datum it helps establish.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[non_exhaustive]
pub struct TargetFaces {
    pub datum: DatumId,
    pub label: DatumLabel,
    pub target: DatumTargetId,
    /// The target's number: 'A1' is datum A's target 1.
    pub number: u32,
    pub faces: TargetOn,
}

/// How a datum target's faces were found. Face indices use the usual part numbering, ascending.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum TargetOn {
    /// The file's own link names the faces: the area or curve feature of an area or curve
    /// target, else the feature the target lies on (`feature_for_datum_target_relationship`).
    Stated(Vec<FaceIndex>),
    /// The file names no face, and the target's origin lies on exactly one face (this one).
    Measured(Vec<FaceIndex>),
    /// The file names no face, and the target's origin lies on several faces (an edge or vertex).
    Ambiguous(Vec<FaceIndex>),
    /// No face could be found.
    None(NoTargetFaces),
}

/// Why a datum target has no faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "json", derive(serde::Serialize))]
#[cfg_attr(feature = "json", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum NoTargetFaces {
    /// The file names no face and the target has no placement to measure from.
    NoGeometry,
    /// The target's origin lies on no face of the part.
    OnNoFace,
}

/// For each target of each datum (datum order, then the datum's target order), the part faces
/// it lies on. `part` is the part `p` was read for, in the same face numbering.
///
/// Faces the file states win. Otherwise the target's placement origin is measured against
/// every face, within [`TARGET_ON_FACE_TOLERANCE`] of the part's bounding diagonal. Only the
/// origin is used: the target's extent (line length, circle diameter, rectangle size) is not,
/// because one reading of CAx-IF PMI RP Table 10 puts NIST FTC-06's extents 2–14 mm off any
/// face; nor is the placement axis, which NIST CTC-02 states as +z even for targets on a −z
/// face. A target listed by no datum is not reported.
#[must_use]
pub fn target_faces(part: &Part, p: &PartPmi) -> Vec<TargetFaces> {
    let tolerance = on_face_tolerance(part);
    let mut out = Vec::new();
    for (d, datum) in p.datums.iter().enumerate() {
        for &t in datum.targets() {
            let Some(target) = p.datum_targets.get(t.0) else {
                continue;
            };
            out.push(TargetFaces {
                datum: DatumId(d),
                label: datum.label().clone(),
                target: t,
                number: target.number(),
                faces: faces_of(part, p, target, tolerance),
            });
        }
    }
    out
}

/// [`TARGET_ON_FACE_TOLERANCE`] of the part's bounding diagonal, in millimetres.
pub(super) fn on_face_tolerance(part: &Part) -> f64 {
    (TARGET_ON_FACE_TOLERANCE * part.bounds().diagonal()).max(TOLERANCE_FLOOR_MM)
}

fn faces_of(part: &Part, p: &PartPmi, target: &DatumTarget, tolerance: f64) -> TargetOn {
    let stated = match target.shape() {
        TargetShape::Area(f) | TargetShape::Curve(f) => stated_faces(p, *f),
        _ => Vec::new(),
    };
    let stated = if stated.is_empty() {
        target.on().map(|f| stated_faces(p, f)).unwrap_or_default()
    } else {
        stated
    };
    if !stated.is_empty() {
        return TargetOn::Stated(stated);
    }
    let Some(placement) = target.placement() else {
        return TargetOn::None(NoTargetFaces::NoGeometry);
    };
    let origin = placement.origin.clone().map(|l| l.mm());
    let faces: Vec<FaceIndex> = (0..part.faces.len())
        .filter(|&f| {
            part.face_bounds(f).contains(origin, tolerance)
                && FaceProbe::new(part, f).distance(origin) <= tolerance
        })
        .map(FaceIndex)
        .collect();
    match faces.len() {
        0 => TargetOn::None(NoTargetFaces::OnNoFace),
        1 => TargetOn::Measured(faces),
        _ => TargetOn::Ambiguous(faces),
    }
}

/// The faces a feature is made of, through groups and derivations, ascending.
pub(super) fn stated_faces(p: &PartPmi, f: FeatureId) -> Vec<FaceIndex> {
    fn walk(p: &PartPmi, f: FeatureId, depth: usize, out: &mut Vec<FaceIndex>) {
        if depth > p.features.len() {
            return;
        }
        match p.features.get(f.0) {
            Some(Feature::Items(items)) => out.extend(items.iter().filter_map(|a| match a {
                Anchor::Face(face) => Some(*face),
                _ => None,
            })),
            Some(Feature::Group { members, .. } | Feature::Derived { from: members, .. }) => {
                for m in members {
                    walk(p, *m, depth + 1, out);
                }
            }
            Some(Feature::Datum(_)) | None => {}
        }
    }
    let mut out = Vec::new();
    walk(p, f, 0, &mut out);
    out.sort_unstable();
    out.dedup();
    out
}
