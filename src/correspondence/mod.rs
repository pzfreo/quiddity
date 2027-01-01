//! Correspondence between two revisions of a part, from their recognition results alone
//! (`docs/correspondence.md`): revision-stable [`fingerprint`]s, and [`correspond`], a pure
//! function of two sets of them.
//!
//! 1. **Align** ([`align`]): a rigid motion from anchors distinctive in both revisions, or the
//!    identity, marked unaligned.
//! 2. **Match the features**: per family, a cost matrix of semantics, neighbourhood and placement,
//!    solved one to one with an "unmatched" option ([`assign`]); each old feature is then carried,
//!    adapted, ambiguous or orphaned, and unmatched new ones are new.
//! 3. **Match the faces**: seeded from coincident faces and matched features' faces, then
//!    propagated over the attributed adjacency graph.
//!
//! Every threshold is in [`Thresholds`], with how it was chosen.

pub mod align;
pub mod assign;
mod congruent;
pub mod fingerprint;
mod moved;
mod replace;
mod treatments;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::features::sheet_metal::{InvalidKFactor, KFactor};
use crate::features::{self, Features};
use crate::framed_records::{self, Mapped};
use crate::frames::{self, PartFrame, RecordFrame};
use crate::kernel::brep::Part;
use crate::kernel::geom::{self, V3};
use crate::published_records::PublishedFeatures;
use crate::regions::Regions;

pub use align::Motion;
pub use congruent::{congruent, congruent_with};
pub use fingerprint::{
    FINGERPRINT_VERSION, FaceFingerprint, FeatureFingerprint, Fingerprints, PRODUCER,
    READABLE_VERSIONS, RegionFingerprint, RegionFingerprints, fingerprint,
};
pub use treatments::{ChamferTrim, Continuation, end_chamfer_trims};

/// A recognition result with its fingerprints: what `quiddity part.step` writes. The families'
/// records are at the top level beside `fingerprints`. The recognition document reports the
/// provenance frame; every record is self-contained in file coordinates.
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Recognition {
    #[serde(flatten)]
    pub features: PublishedFeatures,
    pub fingerprints: Fingerprints,
    #[serde(skip)]
    pub frame: RecordFrame,
    /// SHA256 of the exact input file bytes; absent for caller-supplied in-memory geometry.
    #[serde(skip)]
    pub source_sha256: Option<String>,
    /// Reported kernel input repairs, carried into the recognition document.
    #[serde(skip)]
    pub input_repairs: Vec<String>,
    /// Several solids or void shells, carried into the recognition document.
    #[serde(skip)]
    pub bodies: Option<crate::recognition::Bodies>,
    /// The caller's per-face integration budget, carried into the recognition document.
    #[serde(skip)]
    pub budget: Option<crate::recognition::Budget>,
    /// Positive body evidence in the inferred frame; never a feature claim.
    #[serde(skip)]
    pub(crate) body_evidence: BTreeMap<usize, crate::recognition::BodyReason>,
    /// What to tell of faces that bound several regions ([`crate::regions`]).
    #[serde(skip)]
    pub(crate) face_notes: Vec<String>,
    /// Where a face bounds several regions: what was recognised on the copy with them apart.
    #[serde(skip)]
    pub(crate) copy: Option<Arc<crate::regions::Recognised>>,
    /// Which faces were fitted to a triangle mesh ([`crate::mesh`]); empty where none was.
    #[serde(skip)]
    pub(crate) estimated_faces: Vec<bool>,
}

/// Caller choices for one recognition ([`recognise_with`], [`fingerprints_with`],
/// [`crate::evidence_view::evidence_with`]). The default gives the plain functions' results.
/// Use the same K-factor for both revisions when preparing fingerprints for [`correspond`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecognitionOptions {
    /// The most work units (integrand evaluations) any one face's area and moment integration
    /// may take. A face whose integration would take more is abandoned as soon as it passes the
    /// limit and refused (`integration_budget_refusals`, accounted `refused`); every other face
    /// is still integrated, and the document's `budget` names the refused faces. The verdict
    /// depends only on each face's own geometry, not on face order, threads or the clock, so
    /// the whole integration is bounded by the limit times the face count. `None`: no budget.
    pub integration_budget: Option<u64>,
    pub(crate) k_factor: KFactor,
}

impl RecognitionOptions {
    /// The K-factor used to develop sheet-metal bends. Defaults to 0.5.
    pub fn k_factor(&self) -> f64 {
        self.k_factor.value()
    }

    /// Set a finite K-factor in (0, 1]. A refused value leaves these options intact.
    pub fn set_k_factor(&mut self, value: f64) -> Result<(), InvalidKFactor> {
        self.k_factor = KFactor::try_from(value)?;
        Ok(())
    }

    /// *part* as recognition under these options reads it: measured against the integration
    /// budget, when there is one.
    pub(crate) fn budgeted<'p>(&self, part: &'p Part, budgeted: &'p mut Option<Part>) -> &'p Part {
        let part = part.recognition_part();
        match self.integration_budget {
            Some(limit) => budgeted.insert(part.with_integration_budget(limit)),
            None => part,
        }
    }
}

/// [`recognise`] under *options*. The default options give [`recognise`]'s result.
pub fn recognise_with(part: &Part, options: &RecognitionOptions) -> Recognition {
    let mut budgeted = None;
    recognise_with_k_factor(options.budgeted(part, &mut budgeted), options.k_factor)
}

/// The fingerprints of [`recognise_with`]'s recognition, using the K-factor in *options*.
/// A change in K can change the `flat_pattern_status` trait and make a matched body `adapted`.
pub fn fingerprints_with(part: &Part, options: &RecognitionOptions) -> Fingerprints {
    recognise_with(part, options).fingerprints
}

/// Recognise a loaded part in its inferred frame and map records back to caller space.
/// Nonprincipal directions use vectors and explicit origins; `frame` is provenance only.
/// If frame inference is refused, records are caller-space and `frame` carries the reason.
/// This performs no STEP reads and preserves face and edge indices.
pub fn recognise(part: &Part) -> Recognition {
    recognise_with_k_factor(part, KFactor::default())
}

#[cfg(test)]
thread_local! {
    /// How many recognitions this thread has run: tests count what a call recognises.
    pub(crate) static RECOGNITIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn recognise_with_k_factor(part: &Part, k_factor: KFactor) -> Recognition {
    #[cfg(test)]
    RECOGNITIONS.with(|n| n.set(n.get() + 1));
    let part = part.recognition_part();
    let regions = Regions::of(part);
    let mut recognition = match regions.cut {
        Some((cut, owners)) => {
            let recognition = recognise_copy(&cut, k_factor);
            owners.recognition(part, cut, recognition)
        }
        None => recognise_copy(part, k_factor),
    };
    recognition.face_notes = regions.notes;
    recognition
}

fn recognise_copy(part: &Part, k_factor: KFactor) -> Recognition {
    let frame = match frames::infer_part_frame(part) {
        Ok(frame) => frame,
        Err(reason) => {
            return features::recognise_with(part, k_factor, |ctx, features| {
                publish(part, ctx, features, RecordFrame::Refused { reason })
            });
        }
    };
    recognise_in_frame(part, frame, k_factor)
}

fn recognise_in_frame(part: &Part, frame: PartFrame, k_factor: KFactor) -> Recognition {
    let working = match part.transformed_carrying_integrals(&frame.normalisation()) {
        Ok(working) => working,
        Err(_) => {
            // A failed normalisation must never silently publish caller-space features.
            return normalisation_refused(part);
        }
    };
    features::recognise_with(&working, k_factor, |ctx, features| {
        publish(part, ctx, features, RecordFrame::Inferred(frame))
    })
}

fn normalisation_refused(part: &Part) -> Recognition {
    let features = Features::default();
    Recognition {
        fingerprints: fingerprint(part, &features),
        features: features.into(),
        frame: RecordFrame::Refused {
            reason: frames::FrameRefusal::NonrigidFrame,
        },
        source_sha256: None,
        input_repairs: part.input_repairs().to_vec(),
        bodies: crate::recognition::Bodies::of(part),
        budget: crate::recognition::Budget::of(part),
        body_evidence: BTreeMap::new(),
        face_notes: Vec::new(),
        copy: None,
        estimated_faces: Vec::new(),
    }
}

fn publish(
    part: &Part,
    ctx: &features::Context<'_>,
    features: Features,
    frame: RecordFrame,
) -> Recognition {
    if let RecordFrame::Inferred(inferred) = &frame {
        let working = ctx.part;
        let body_evidence = crate::body::evidence(working, &features);
        let Mapped {
            features,
            fingerprinted,
            motion,
        } = framed_records::to_file(features, inferred, working);
        let _ = motion;
        // Fingerprints read the published values as found in the frame, carried through the exact
        // motion, so they stay intrinsic to the part: publishing on the file's grid would make a
        // derived size (hi − lo) depend on where the part is placed, and a near-aligned frame's
        // publication in the file's axes (#70) would change its axes by the round-off it drops.
        let fingerprints = fingerprint::published_fingerprint_in(part, &fingerprinted, ctx);
        Recognition {
            features,
            fingerprints,
            frame,
            source_sha256: None,
            input_repairs: part.input_repairs().to_vec(),
            bodies: crate::recognition::Bodies::of(part),
            budget: crate::recognition::Budget::of(part),
            body_evidence,
            face_notes: Vec::new(),
            copy: None,
            estimated_faces: Vec::new(),
        }
    } else {
        let features: PublishedFeatures = features.into();
        let fingerprints = fingerprint::published_fingerprint_in(part, &features, ctx);
        Recognition {
            features,
            fingerprints,
            frame,
            source_sha256: None,
            input_repairs: part.input_repairs().to_vec(),
            bodies: crate::recognition::Bodies::of(part),
            budget: crate::recognition::Budget::of(part),
            body_evidence: BTreeMap::new(),
            face_notes: Vec::new(),
            copy: None,
            estimated_faces: Vec::new(),
        }
    }
}

/// Recognise and project evidence from one inventory.
///
/// Evidence uses part coordinates whenever recognition infers a frame, and file
/// coordinates otherwise. This choice is automatic: unlike
/// [`crate::evidence_view::document`], this function has no independent `framed`
/// argument. Call that evidence API directly when a fixed coordinate mode is required.
/// Recognition document parameters remain in file coordinates.
///
/// Evidence failure does not erase recognition.
/// Strict/local-degradation retries and publication post-pass retries remain intact.
pub fn recognise_with_evidence(part: &Part) -> RecognitionWithEvidence {
    recognise_with_evidence_options(part, &RecognitionOptions::default())
}

/// [`recognise_with_evidence`] under *options*, shared by both projections.
pub fn recognise_with_evidence_options(
    part: &Part,
    options: &RecognitionOptions,
) -> RecognitionWithEvidence {
    let mut budgeted = None;
    let (recognition, evidence) =
        joint_analysis(options.budgeted(part, &mut budgeted), options.k_factor);
    RecognitionWithEvidence {
        recognition,
        evidence,
    }
}

/// [`recognise_with_evidence`]'s result: one recognition, and the evidence projected from the
/// same inventory or the reason it could not be.
#[non_exhaustive]
pub struct RecognitionWithEvidence {
    pub recognition: Recognition,
    pub evidence:
        Result<crate::evidence_view::EvidenceDocument, crate::evidence_view::EvidenceViewError>,
}

fn joint_analysis(
    part: &Part,
    k_factor: KFactor,
) -> (
    Recognition,
    Result<crate::evidence_view::EvidenceDocument, crate::evidence_view::EvidenceViewError>,
) {
    let regions = Regions::of(part);
    let (mut recognition, evidence) = match regions.cut {
        Some((cut, owners)) => {
            let (recognition, evidence) = joint_analysis_of_copy(&cut, k_factor);
            let evidence = evidence.map(|document| owners.evidence(part, document));
            (owners.recognition(part, cut, recognition), evidence)
        }
        None => joint_analysis_of_copy(part, k_factor),
    };
    recognition.face_notes = regions.notes;
    (recognition, evidence)
}

fn joint_analysis_of_copy(
    part: &Part,
    k_factor: KFactor,
) -> (
    Recognition,
    Result<crate::evidence_view::EvidenceDocument, crate::evidence_view::EvidenceViewError>,
) {
    use crate::evidence_view::{self, EvidenceViewError};

    let (frame, working) = match frames::infer_part_frame(part) {
        Ok(frame) => match part.transformed_carrying_integrals(&frame.normalisation()) {
            Ok(working) => (RecordFrame::Inferred(frame), Some(working)),
            Err(_) => {
                return (
                    normalisation_refused(part),
                    evidence_view::document_with_k_factor(part, false, k_factor),
                );
            }
        },
        Err(reason) => (RecordFrame::Refused { reason }, None),
    };
    let geometry = working.as_ref().unwrap_or(part);
    let result = features::take_inventory_with(geometry, k_factor, |ctx, mut inventory| {
        let projection = features::published_recesses(ctx, &mut inventory);
        // Clone before publication: post-passes expand face claims and can revoke families.
        // The evidence API has always projected the pre-publication physical inventory.
        let recognised = features::recognise_projected(ctx, inventory.clone(), projection.clone());
        // The shared boundary records returned projection errors in the inventory.
        // Keep the same incomplete evidence as the separate evidence call.
        let evidence = evidence_view::project(
            ctx,
            geometry,
            inventory,
            projection.and_then(Result::ok).unwrap_or_default(),
            &recognised,
        );
        let recognition = publish(part, ctx, recognised, frame.clone());
        let evidence = evidence.map(|view| {
            let evidence_frame = match &frame {
                RecordFrame::Inferred(frame) => Some(*frame),
                _ => None,
            };
            evidence_view::document_from_view(part, evidence_frame, view)
        });
        (recognition, evidence)
    });
    result.unwrap_or_else(|error| {
        let message = error.to_string();
        let ctx = features::Context::new(geometry);
        let refused = features::reconciliation_refusal(geometry, error);
        (
            publish(part, &ctx, refused, frame),
            Err(EvidenceViewError(message)),
        )
    })
}

/// Caller-space recognition for internal regression and geometry tests.
#[cfg(test)]
pub(crate) fn caller_space_recognise(part: &Part) -> Recognition {
    let part = part.recognition_part();
    features::recognise_with(part, KFactor::default(), |ctx, features| {
        let features: PublishedFeatures = features.into();
        let fingerprints = fingerprint::published_fingerprint_in(part, &features, ctx);
        Recognition {
            features,
            fingerprints,
            frame: RecordFrame::CallerSpace,
            source_sha256: None,
            input_repairs: part.input_repairs().to_vec(),
            bodies: crate::recognition::Bodies::of(part),
            budget: crate::recognition::Budget::of(part),
            body_evidence: BTreeMap::new(),
            face_notes: Vec::new(),
            copy: None,
            estimated_faces: Vec::new(),
        }
    })
}

/// The thresholds and weights `correspond` uses. Lengths are relative to the part's scale (the
/// square root of its area, `Fingerprints::scale`); costs are sums of terms each in [0, 1].
///
/// How they were chosen (`docs/correspondence.md` asks for them to be tuned on revision pairs,
/// since no published values transfer; its "Implementation" section has the evidence):
///
/// - The *tolerances* (`same_rel`, `position_tol`, `angle_tol`) only have to absorb round-off:
///   a corpus part read moved and turned gives analytic fingerprints equal to ~1e-9 relative,
///   and so do a build123d revision's unchanged faces. The exception is a kernel defect, not
///   round-off: a sphere face whose boundary runs through the sphere's pole (cgb202's corner
///   patches) gets an area from the kernel that changes several-fold with the placement, listed
///   in `references/correspondence.json`; no tolerance would absorb it. They sit three or four orders above that
///   and well below any design change (a micron on a 100 mm part). `freeform_rel` is looser
///   because the kernel's B-spline quadrature moves with the placement (up to 2e-4 on most
///   faces, more on a few listed in `references/correspondence.json`).
/// - `anchor_candidates`, `anchor_pairs` and `hypotheses` bound the work. Four candidates keep
///   the faces of two-fold and four-fold symmetric parts as anchors; RANSAC needs only one clean
///   hypothesis among them.
/// - `min_inliers` and `min_inlier_fraction`: at least three anchors, and half of those with a
///   candidate, must agree. The aligned revision pairs keep at least 55% of their 7 to 26
///   anchors, the surviving axis lines and planes of changed faces among them (#427): the
///   thickened plate (every face but its top and bottom changed in area) keeps 16 of 17. With
///   these anchors the values needed no retuning.
/// - `cutoff` and `margin`, on the revision pairs: matched features cost 0.06 to 0.5 (a moved
///   hole 0.24, a grown pattern 0.5), so the cut-off of 1 leaves room above the worst. Unaligned,
///   swapping two identical holes 20 mm apart on the 100 mm plate costs about 0.064 and 5 to
///   10 mm apart 0.016 to 0.032: the margin of 0.05 separates the two, so a far repeat is still
///   placed by the identity and a near one is reported ambiguous. Aligned, displacements cost
///   by their logarithm in tolerances, so repeats a few millimetres apart differ by ~0.5.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Thresholds {
    /// Sizes, areas and surface parameters agree when within this relative difference.
    pub same_rel: f64,
    /// A freeform face's area agrees within this relative difference, and its mean normal within
    /// this angle (radians): the kernel's quadrature on B-spline faces changes with the part's
    /// placement by up to about 2e-4 relative (more on a few faces, listed in
    /// `references/correspondence.json`).
    pub freeform_rel: f64,
    /// Points agree after alignment within this fraction of the scale.
    pub position_tol: f64,
    /// Directions agree after alignment within this angle, radians.
    pub angle_tol: f64,
    /// An anchor with more candidates than this in the other revision is not used to align.
    pub anchor_candidates: usize,
    /// On a turned part, items off the axis with up to this many candidates vote for the turn
    /// about it (repeats round a bolt circle have as many candidates as the circle has holes,
    /// or twice that with two alike flanges).
    pub turn_candidates: usize,
    /// At most this many candidate anchor pairs, the most distinctive first.
    pub anchor_pairs: usize,
    /// Hypotheses tried, of each size (two pairs, three pairs), when there are more.
    pub hypotheses: usize,
    pub min_inliers: usize,
    pub min_inlier_fraction: f64,
    /// The file's own placement (the identity) is kept, rather than the motion most anchors
    /// agree with, when at least this share of that motion's inlier count agrees with it too,
    /// by the same inlier test (and at least `min_inliers`): it explains the change about as
    /// well, and CAD exports seldom move a part (#514). Chosen from data: on every revision pair
    /// in quiddity's and Specify's fixtures the identity keeps either all of the best motion's
    /// inliers or none, except the shaft shortened at its far end, where the motion matching
    /// the far end keeps 14 of 28 anchors and the identity (the near end) 13. Any value up to
    /// 13/14 reads that pair in its file's placement; 0.9 is the round one below it.
    #[serde(default = "file_placement_default")]
    pub file_placement: f64,
    pub semantics_weight: f64,
    pub neighbourhood_weight: f64,
    pub placement_weight: f64,
    /// The placement weight's factor when no alignment was found.
    pub unaligned_placement: f64,
    /// A displacement of this fraction of the scale costs the whole position term.
    pub placement_reach: f64,
    /// A match costing more than this is no match (each side left unmatched costs half).
    pub cutoff: f64,
    /// A match whose best alternative costs less than this more is ambiguous.
    pub margin: f64,
    /// Re-solves allowed per family to settle margins the lower bound does not; beyond it the
    /// unsettled entries are reported ambiguous.
    pub resolves: usize,
    /// Two faces on one surface are taken as the same face when their areas agree within this
    /// ratio and their centroids within this fraction of the smaller face's size: the overlap
    /// test, estimated from the fingerprints.
    pub overlap: f64,
    /// When the two revisions' fingerprints are of different versions, measured fields may have
    /// moved between the versions' measurements, so a face's area agrees within this relative
    /// difference, its mean normal within this angle (radians), and its centroid within a tenth
    /// of it as a fraction of the scale. Nothing else is loosened: surface type and parameters,
    /// a face's axis, adjacency, and every feature's sizes and axes keep their usual tolerances,
    /// as does every feature's position except a `freeform_surfaces` feature's, which is its
    /// face's centroid and compares like one.
    ///
    /// Chosen from data: `/4` fingerprints (quiddity 0.5.5) against `/5` of the same files
    /// (cgb217, cgb202, cgb203, cgb207, NIST CTC-01, two Gramel and two MFCAD++ parts). The
    /// Gramel, MFCAD++ and CTC-01 parts did not move (1e-10 or better); a few faces of the four
    /// cadgenbench parts did, all on curved trimmed faces (spheres, tori, cones, cylinders,
    /// B-splines). Their largest movements were, per part (cgb217, cgb202, cgb203, cgb207):
    /// area 0.0092, 0.0192, 0.0060, 0.109 relative; mean normal 0.0017, 0.0053, 0.011, 0.044
    /// rad; centroid 1.2e-4, 1.9e-5, 2.0e-5, 8e-4 of the scale. Every other measured field
    /// (surface parameters, axes, supports, sizes) agreed to 1e-6 or better. 0.03 covers
    /// everything but two faces of cgb207 (a B-spline face, area 0.109, normal 0.044 rad, and a
    /// sphere, area 0.061) with a margin of 1.6 on the next largest (0.0192); those two are
    /// reported adapted rather than hidden by a tolerance wide enough for them.
    pub cross_version_rel: f64,
    /// An orphaned old feature and a new feature of another family are paired when the Jaccard
    /// overlap of their faces under the face map (the old feature's faces mapped onto the new
    /// feature's, over the faces of either that are not shared) is at least this. 0.5 is "most
    /// of the faces": a blend and the fillet that replaced it share all of theirs (1.0), while
    /// two features that merely touch share a minority.
    pub cross_family_overlap: f64,
}

fn file_placement_default() -> f64 {
    0.9
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            same_rel: 1e-6,
            freeform_rel: 1e-3,
            position_tol: 1e-5,
            angle_tol: 1e-5,
            anchor_candidates: 4,
            turn_candidates: 64,
            anchor_pairs: 400,
            hypotheses: 3000,
            min_inliers: 3,
            min_inlier_fraction: 0.5,
            file_placement: file_placement_default(),
            semantics_weight: 1.0,
            neighbourhood_weight: 1.0,
            placement_weight: 1.0,
            unaligned_placement: 0.1,
            placement_reach: 0.25,
            cutoff: 1.0,
            margin: 0.05,
            resolves: 200,
            overlap: 0.8,
            cross_version_rel: 0.03,
            cross_family_overlap: 0.5,
        }
    }
}

/// How an old feature or face fares in the new revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Class {
    /// The same, unchanged. In an unaligned result (`Alignment::found` false) placement is not
    /// compared, since there is no frame to compare it in: carried then means unchanged in
    /// semantics and neighbourhood (a face: parameters, area and adjacency), wherever it is.
    Carried,
    /// The same, with changed parameters (in `changes`; placement only when aligned).
    Adapted,
    /// Two or more candidates within the margin: none is guessed.
    Ambiguous,
    /// No match in the new revision.
    Orphaned,
    /// In the new revision only.
    New,
}

/// The alignment found (or not) between the revisions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Alignment {
    pub found: bool,
    /// Rows of the rotation taking the old revision's frame to the new one's.
    pub rotation: [[f64; 3]; 3],
    pub translation: V3,
    /// Old anchors with a candidate in the new revision, and how many agree with the motion.
    pub anchors: usize,
    pub inliers: usize,
    /// Another, distinct motion fits as many anchors: the part is symmetric, and which of the
    /// symmetric copies is which was decided by preferring the motion nearest the identity. Also
    /// set when every anchor lies on one line and no off-axis repeats fix the turn about it: the
    /// anchors leave that turn free, and the turn nearest the identity is taken.
    pub symmetric: bool,
    /// Every anchor lies on one line, no off-axis repeats fix the turn about it (see `fold`), and
    /// both revisions are bodies of revolution about it (every plane square to it, every
    /// cylinder, cone, torus and sphere on it), so that turn is arbitrary: positions are compared
    /// by their distance along and from the line, and directions by their angle to it.
    pub axisymmetric: bool,
    /// That line in the new revision: a point on it and its direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[V3; 2]>,
    /// When the anchors lay on one line but repeats off it then fixed the turn about it: how many
    /// turns fit them equally, the part's rotational symmetry about the line (1 when the turn is
    /// unique). The turn giving the motion nearest the identity is taken, and `symmetric` is set
    /// when there are several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fold: Option<usize>,
    /// Root mean square distance of the inlier anchors after alignment, mm.
    pub rms: f64,
    /// When `symmetric`: the other rigid motions, each distinct from the one taken and from each
    /// other, that fit as many anchors (old frame to new, like `rotation` and `translation`). On
    /// a part with k-fold symmetry about its axis (`fold`) they are the other k − 1 turns; where
    /// every anchor lies on one line whose turn they leave free (not listed), the flip end for
    /// end where the anchors fit it. Listed whether or not the part changed, so a caller can
    /// say which other motion would have done (another motion relative to the one taken is `m ∘
    /// taken⁻¹`). At most [`MAX_ALTERNATIVES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternative_motions: Vec<Motion>,
}

/// A field that changed: its old and new values (positions and axes in the new frame).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Change {
    pub old: Value,
    pub new: Value,
}

/// One old item's fate. `T` is a feature id or a face index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Entry<T> {
    pub old: T,
    pub class: Class,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<T>,
    /// For an ambiguous entry, every new item within the margin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<T>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub changes: BTreeMap<String, Change>,
    /// The match's cost, where matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// For a carried or adapted entry: whether it moved, after the alignment (in the parts' own
    /// frames when none was found), told from exact surface data. A face moved when its surface
    /// did (a plane offset along its normal or tilted, an axis tilted or off its old line, an
    /// apex or centre moved), or when it slid within its unmoved surface with its whole boundary
    /// (the same area and neighbours, each neighbour where the face's translation puts it). A
    /// feature moved when any of its matched faces did. A face that was only trimmed or
    /// extended (a hole cut into it, a neighbour resized) has not moved, though its centroid
    /// has, as has a resized hole. `None` when nothing matched tells: a freeform face, whose
    /// placement the fingerprints hold only as a centroid, or a feature none of whose faces is
    /// matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<bool>,
    /// For a face entry that is adapted, or carried in an unaligned result (where carried does
    /// not compare placement): the face is the same surface in the same place, after the
    /// alignment (in the parts' own frames when none was found), so at most its boundary changed
    /// (a hole cut into it, a neighbour resized). The same kind of exactly placed surface, its
    /// axis or normal and placing point unmoved (as for `moved`, at `position_tol` and
    /// `angle_tol`), and every surface parameter (a radius) the same within `same_rel`. False
    /// for a freeform face, whose placement is not exact, and never set on a carried face of an
    /// aligned result, which kept its surface by definition. A face that slid within its
    /// unmoved surface is trimmed and also `moved`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trimmed: bool,
    /// How a face's surface moved, on the entries `trimmed` is told for, after the alignment's
    /// motion (in the parts' own frames when none was found), each only where it exceeds the
    /// tolerance `moved` uses: a plane's signed move along its new outward normal, mm, positive
    /// outward (from the old centroid to the new plane). About an axisymmetric alignment's free
    /// line, whose turn is arbitrary, all three are measured relative to the line, as `moved`
    /// and `trimmed` compare: a plane's offset from the line's point, a tilt as the axes' angles
    /// to the line differ, and the axis move with the old placing point turned about the line
    /// into the new one's half-plane, so they agree with `trimmed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    /// How far a plane's outward normal, or a cylinder's, cone's or torus's axis (as a line),
    /// turned, degrees, past `angle_tol`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f64>,
    /// A cylinder's, cone's or torus's sideways axis move, mm: the vector from the old axis
    /// line to the new placing point (axis point, apex, centre), perpendicular to the new
    /// axis, where its length exceeds `position_tol` of the scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_move: Option<V3>,
    /// Unaligned results only (`Alignment::found` false), where `changes` holds no placement:
    /// for a carried or adapted feature that moved (`moved` true), its position before and
    /// after in the parts' own frames, as `changes["position"]` would hold it had an alignment
    /// been found. Its offset then includes any rigid motion of the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unaligned_position: Option<Change>,
}

/// The plain answer to "is this the same part?".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Verdict {
    /// Every old feature and face is carried and nothing is new, and either no other alignment
    /// gives a different face map, or the chosen motion does not turn the part and keeps every
    /// face's number (an unmoved or only translated symmetric part, saved as it was, so its map
    /// is not a guess; `alternatives` still lists the others). A part only moved rigidly is
    /// unchanged.
    Unchanged,
    /// As unchanged, but the part is symmetric and another alignment fits as well and maps the
    /// faces differently, so which old face is which new one is a choice: the part turned, or
    /// it fills the same space with its faces numbered otherwise (alike end for end, saved
    /// flipped). `faces` holds the chosen map and `Correspondence::alternatives` the face map
    /// under each other equally good alignment.
    Symmetric,
    /// Anything else: something was adapted, ambiguous, orphaned or added.
    Changed,
}

/// What `correspond` finds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Correspondence {
    pub fingerprint_version: String,
    pub verdict: Verdict,
    pub alignment: Alignment,
    /// One entry per old feature, in the old result's order.
    pub features: Vec<Entry<String>>,
    /// New features nothing was matched to.
    pub new_features: Vec<String>,
    /// One entry per old face.
    pub faces: Vec<Entry<usize>>,
    pub new_faces: Vec<usize>,
    /// One question per ambiguous entry, for whoever owns the decisions to answer.
    pub questions: Vec<String>,
    /// For a symmetric part: the old face to new face map (by old face index) under each other
    /// equally good alignment, besides the chosen one in `faces`. At most [`MAX_ALTERNATIVES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<Vec<Option<usize>>>,
    /// The old edges that have no counterpart, each with the reason (see [`EdgeEntry`]). Edges
    /// that map are not listed, to keep the document small: [`Correspondence::edge_map`] gives
    /// them all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<EdgeEntry>,
    /// Old holes and hole patterns that nothing was paired with (orphaned or ambiguous) and a new
    /// record of the same family in their place: a pattern laid out again (another count,
    /// circle or spacing about the same centre), a hole made another kind of hole (counterbored,
    /// blind) on the same axis. In place means the axes (a pattern's, its holes') agree as lines and
    /// the placements (a
    /// hole's on its axis, a pattern's at its members' centre) lie on one axis line within
    /// `Thresholds::position_tol` of the scale, after the alignment; the distance along the axis
    /// is free (a counterbore moves a hole's faces' centre along it). Each pair is assigned one
    /// to one per family by that distance. The entries keep their classes: these are what a
    /// caller can read the change as.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replacements: Vec<Replacement>,
    /// Old chamfers that carry on round new fillets: each one's faces lie on a new chamfer of
    /// the same sizes, and new chamfers nothing was paired with continue it across smooth edges
    /// round the fillets (see [`Continuation`]). Only when the new revision adds fillets. The
    /// faces a new turned end chamfer only trimmed need the parts' edges:
    /// [`end_chamfer_trims`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub continuations: Vec<Continuation>,
    /// Whether the motion taken (`Alignment::rotation` and `translation`) takes the old revision
    /// onto itself: true for the identity (also when no alignment was found), and for a motion
    /// that lays every old face on an old face of the same surface, parameters, area and
    /// adjacency, the surfaces compared exactly (a plane's normal and offset, an axis line, an
    /// apex or centre). On an axisymmetric alignment, whose turn about its line is free, they
    /// are compared relative to the line, so the turn taken does not matter. A symmetric part
    /// saved turned onto itself fills the same space, so it has not moved, whatever else
    /// changed; a moved part has. False when a face is freeform and the motion is not the
    /// identity: the fingerprints place a freeform face only by its centroid. `None` in a
    /// correspondence read from JSON written before it was reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_fit: Option<bool>,
}

/// An unpaired old feature and the new one in its place (see `Correspondence::replacements`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Replacement {
    /// The old feature's id.
    pub old: String,
    /// The new feature's id.
    pub new: String,
    /// The assignment's cost: the displacement cost of their distance across the axis.
    pub cost: f64,
}

/// What became of one old edge. The fingerprints identify an edge by the two faces it joins
/// (`FaceFingerprint::neighbours` has one entry per neighbouring face, however many edges
/// the two share), so `old` is that sorted pair and an edge of a pair joined by several edges
/// stands for all of them together: the map is from adjacency to adjacency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct EdgeEntry {
    /// The old edge's two faces, ascending.
    pub old: [usize; 2],
    /// How the solid turns there: `convex`, `concave`, `smooth` or `unknown`.
    pub convexity: String,
    /// The new edge's two faces, ascending: where both old faces are mapped, they are adjacent
    /// in the new revision, and the new edge turns the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<[usize; 2]>,
    pub fate: EdgeFate,
}

/// Whether an old edge has a counterpart, and if not, why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EdgeFate {
    /// Both faces are mapped and meet in the new revision, turning the same way.
    Mapped,
    /// A face of the edge has no counterpart (it is not carried or adapted).
    FaceUnmapped,
    /// Both faces are mapped but no longer meet.
    NotAdjacent,
    /// They meet, but the edge turns another way (convex to concave, say).
    ConvexityChanged,
}

/// The most alternative alignments `correspond` reports for a symmetric part.
pub const MAX_ALTERNATIVES: usize = 24;

impl Correspondence {
    /// The old face to new face map (by old face index) of the chosen alignment: the match of
    /// each carried or adapted face, `None` for any other.
    pub fn face_map(&self) -> Vec<Option<usize>> {
        face_map(&self.faces)
    }

    /// The old edge to new edge map, as sorted face pairs: every old adjacency of *old* (the
    /// old fingerprints this was made from) not listed in `edges`, mapped through the face map.
    /// An old edge absent from the map is in `edges` with its reason.
    pub fn edge_map(&self, old: &Fingerprints) -> BTreeMap<[usize; 2], [usize; 2]> {
        let map = self.face_map();
        let lost: BTreeSet<[usize; 2]> = self.edges.iter().map(|e| e.old).collect();
        let mut out = BTreeMap::new();
        for face in &old.faces {
            for (g, _) in &face.neighbours {
                let key = [face.index, *g];
                if *g <= face.index || lost.contains(&key) {
                    continue;
                }
                if let (Some(Some(x)), Some(Some(y))) = (map.get(face.index), map.get(*g)) {
                    out.insert(key, [(*x).min(*y), (*x).max(*y)]);
                }
            }
        }
        out
    }

    /// The old feature id to new feature id map: every carried or adapted feature, including
    /// one paired with a feature of another family (whose entry has a `family` change).
    /// Ambiguous, orphaned and unmatched features are absent. Ids are
    /// `FeatureFingerprint::id`; `FeatureFingerprint::face_key` gives the persisted form.
    pub fn feature_map(&self) -> BTreeMap<String, String> {
        self.features
            .iter()
            .filter(|e| matches!(e.class, Class::Carried | Class::Adapted))
            .filter_map(|e| Some((e.old.clone(), e.new.clone()?)))
            .collect()
    }
}

/// Pair each orphaned old feature with a new, unmatched feature of another family when most of
/// its faces map onto that feature's faces (the Jaccard overlap, at least
/// `Thresholds::cross_family_overlap`): a blend recognised as a fillet by a later quiddity. A
/// pair is made only when its overlap is strictly the best for both features, so a tie pairs
/// neither. The old entry becomes `Adapted` with a `family` change.
fn pair_across_families(
    old: &Fingerprints,
    new: &Fingerprints,
    th: &Thresholds,
    face_map: &[Option<usize>],
    entries: &mut [Entry<String>],
    new_features: &mut Vec<String>,
) {
    let free: Vec<usize> = (0..new.features.len())
        .filter(|&j| new_features.contains(&new.features[j].id))
        .collect();
    let mut scored: Vec<(f64, usize, usize)> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        if entry.class != Class::Orphaned {
            continue;
        }
        let a = &old.features[i];
        let mapped: BTreeSet<usize> = a.faces.iter().filter_map(|&f| face_map[f]).collect();
        for &j in &free {
            let b = &new.features[j];
            // Fillet chains and groups only aggregate fillets: a fillet's counterpart is the
            // fillet, not the chain or group built over it.
            if b.family == a.family
                || features::is_fillet_aggregate(&a.family)
                || features::is_fillet_aggregate(&b.family)
            {
                continue;
            }
            let shared = b.faces.iter().filter(|f| mapped.contains(f)).count();
            let union = a.faces.len() + b.faces.len() - shared;
            if shared > 0 && shared as f64 / union as f64 >= th.cross_family_overlap {
                scored.push((shared as f64 / union as f64, i, j));
            }
        }
    }
    for &(score, i, j) in &scored {
        let rivals = scored
            .iter()
            .filter(|&&(s, i2, j2)| (i2 == i) != (j2 == j) && s >= score - 1e-12)
            .count();
        if rivals > 0 {
            continue;
        }
        let (a, b) = (&old.features[i], &new.features[j]);
        let entry = &mut entries[i];
        entry.class = Class::Adapted;
        entry.new = Some(b.id.clone());
        entry.changes.insert(
            "family".into(),
            Change {
                old: Value::String(a.family.clone()),
                new: Value::String(b.family.clone()),
            },
        );
        entry.cost = Some(round(1.0 - score));
        new_features.retain(|id| *id != b.id);
    }
}

/// The old edges (pairs of adjacent faces) with no counterpart under *face_map*: a face is
/// unmapped, the mapped faces no longer meet, or they meet turning another way.
fn map_edges(old: &Fingerprints, new: &Fingerprints, face_map: &[Option<usize>]) -> Vec<EdgeEntry> {
    let label = |f: &Fingerprints, a: usize, b: usize| {
        f.faces[a]
            .neighbours
            .iter()
            .find(|(g, _)| *g == b)
            .map(|(_, arc)| arc.clone())
    };
    let mut out = Vec::new();
    for face in &old.faces {
        for (g, arc) in &face.neighbours {
            if *g <= face.index {
                continue;
            }
            let mut entry = EdgeEntry {
                old: [face.index, *g],
                convexity: arc.clone(),
                new: None,
                fate: EdgeFate::FaceUnmapped,
            };
            if let (Some(x), Some(y)) = (face_map[face.index], face_map[*g]) {
                entry.fate = match label(new, x, y) {
                    None => EdgeFate::NotAdjacent,
                    Some(l) if l != *arc => EdgeFate::ConvexityChanged,
                    Some(_) => {
                        entry.new = Some([x.min(y), x.max(y)]);
                        EdgeFate::Mapped
                    }
                };
            }
            if entry.fate != EdgeFate::Mapped {
                out.push(entry);
            }
        }
    }
    out
}

fn face_map(faces: &[Entry<usize>]) -> Vec<Option<usize>> {
    faces
        .iter()
        .map(|e| match e.class {
            Class::Carried | Class::Adapted => e.new,
            _ => None,
        })
        .collect()
}

/// Matches the *old* revision's features and faces to the *new* one's.
pub fn correspond(
    old: &Fingerprints,
    new: &Fingerprints,
) -> Result<Correspondence, CorrespondError> {
    correspond_with(old, new, &Thresholds::default())
}

/// [`correspond`] with explicit thresholds.
pub fn correspond_with(
    old: &Fingerprints,
    new: &Fingerprints,
    th: &Thresholds,
) -> Result<Correspondence, CorrespondError> {
    for (which, f) in [(Revision::Old, old), (Revision::New, new)] {
        validate(which, f)?;
    }
    let apart = |which, prints: &Fingerprints| {
        let apart = prints.apart();
        apart.map_err(|reason| CorrespondError::Malformed { which, reason })
    };
    let (a, b) = (apart(Revision::Old, old)?, apart(Revision::New, new)?);
    if a.is_none() && b.is_none() {
        return Ok(correspond_prints(old, new, th)?.found);
    }
    // A face of several regions is one face of the file, but not one place for the features on
    // it: one run with the regions apart gives the motion and every match.
    let (a, b) = (a.as_ref().unwrap_or(old), b.as_ref().unwrap_or(new));
    Ok(of_file_faces(correspond_prints(a, b, th)?, a, old, new, th))
}

/// A run's answer, the motion it rests on and how many of its questions are about features.
struct Run {
    found: Correspondence,
    motion: Motion,
    told: usize,
}

/// *run*, made with the regions of faces apart (*apart*: the old prints so), with its faces as
/// the file has them. A face of the file gets the new one that it shares most area with, by the
/// regions matched between them, largest first, and each new face goes to one old face only;
/// where two areas are the same to the last digit the lower numbers go first, and where they differ
/// only by rounding, that difference decides. A face none of whose regions is matched is
/// ambiguous where one of them is, else orphaned. Everything else stays the run's, so that the
/// whole answer rests on one motion.
fn of_file_faces(
    run: Run,
    apart: &Fingerprints,
    old: &Fingerprints,
    new: &Fingerprints,
    th: &Thresholds,
) -> Correspondence {
    let Run {
        mut found,
        motion,
        told,
    } = run;
    let fold = |map: &[Option<usize>]| -> Vec<Option<usize>> {
        let mut shared: BTreeMap<(usize, usize), f64> = BTreeMap::new();
        for (i, j) in map.iter().enumerate() {
            if let Some(j) = j {
                let pair = (old.face_of(i), new.face_of(*j));
                *shared.entry(pair).or_default() += apart.faces[i].area.unwrap_or(0.0);
            }
        }
        let mut shared: Vec<_> = shared.into_iter().collect();
        shared.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let (mut own, mut taken) = (vec![None; old.faces.len()], BTreeSet::new());
        for ((a, b), _) in shared {
            if own[a].is_none() && taken.insert(b) {
                own[a] = Some(b);
            }
        }
        own
    };
    let map = fold(&face_map(&found.faces));
    let mut ambiguous: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for e in &found.faces {
        let candidates = e.candidates.iter().map(|&j| new.face_of(j));
        ambiguous
            .entry(old.face_of(e.old))
            .or_default()
            .extend(candidates);
    }
    for candidates in ambiguous.values_mut() {
        candidates.sort_unstable();
        candidates.dedup();
    }
    let ctx = Ctx {
        old,
        new,
        th,
        motion,
        aligned: found.alignment.found,
        axis: found.alignment.axis.map(|[p, d]| (p, d)),
        scale: old.scale.max(new.scale),
        cross_version: old.fingerprint_version != new.fingerprint_version
            || old.producer != new.producer,
    };
    found.questions.truncate(told);
    let (mut faces, new_faces) = ctx.face_entries(&map, &ambiguous, &mut found.questions);
    let moved = moved::faces_moved(old, new, &ctx.frame(), &map, ctx.tolerances());
    moved::mark(
        old,
        new,
        &moved,
        &ctx.frame(),
        ctx.tolerances(),
        found.alignment.found,
        th.same_rel,
        &mut [],
        &mut faces,
    );
    let mut alternatives: Vec<Vec<Option<usize>>> = Vec::new();
    for other in found.alternatives.iter().map(|m| fold(m)) {
        if other != map && !alternatives.contains(&other) {
            alternatives.push(other);
        }
    }
    let same = new_faces.is_empty() && faces.iter().all(|e| e.class == Class::Carried);
    found.verdict = match found.verdict {
        Verdict::Symmetric if same && alternatives.is_empty() => Verdict::Unchanged,
        verdict if same => verdict,
        _ => Verdict::Changed,
    };
    found.edges = map_edges(old, new, &map);
    found.faces = faces;
    found.new_faces = new_faces;
    found.alternatives = alternatives;
    found
}

/// [`correspond_with`] with every face as one place.
fn correspond_prints(
    old: &Fingerprints,
    new: &Fingerprints,
    th: &Thresholds,
) -> Result<Run, CorrespondError> {
    let merged = |f: &Fingerprints| {
        (f.can_merge_legacy_families()
            && f.features.iter().any(|feature| {
                matches!(
                    feature.family.as_str(),
                    "oriented_slots" | "oriented_chamfers" | "oriented_slot_patterns"
                )
            }))
        .then(|| {
            let mut f = f.clone();
            fingerprint::merge_legacy_families(&mut f);
            f
        })
    };
    let old_merged = merged(old);
    let new_merged = merged(new);
    let old = old_merged.as_ref().unwrap_or(old);
    let new = new_merged.as_ref().unwrap_or(new);
    for (which, f) in [(Revision::Old, old), (Revision::New, new)] {
        validate(which, f)?;
    }
    // Measured values may differ when the formats do, or when different quiddities measured
    // them (a missing producer differs from a present one; two missing ones are the same).
    let cross_version =
        old.fingerprint_version != new.fingerprint_version || old.producer != new.producer;
    // Before #564 a step level's axis was read in its frame's letters (or not at all along the
    // frame's z), not in the file's axes: across versions or producers it is not compared.
    let levelless = |f: &Fingerprints| {
        (cross_version && f.features.iter().any(|x| x.family == "step_levels")).then(|| {
            let mut f = f.clone();
            for x in f.features.iter_mut().filter(|x| x.family == "step_levels") {
                x.axis = None;
            }
            f
        })
    };
    let old_levelless = levelless(old);
    let new_levelless = levelless(new);
    let old = old_levelless.as_ref().unwrap_or(old);
    let new = new_levelless.as_ref().unwrap_or(new);
    let (motion, alignment, rivals) = align::align_all(old, new, th);
    let ctx = |motion: Motion| Ctx {
        old,
        new,
        th,
        motion,
        aligned: alignment.found,
        axis: alignment.axis.map(|[p, d]| (p, d)),
        scale: old.scale.max(new.scale),
        cross_version,
    };
    let chosen = ctx(motion);
    let coincident = chosen.coincident_faces();
    let mut questions = Vec::new();
    let (mut features, mut new_features) = chosen.match_features(&coincident, &mut questions);
    let told = questions.len();
    let (mut faces, new_faces) = chosen.match_faces(&features, &coincident, &mut questions);
    // Pairing needs the face map, which is made from the per-family matches above.
    let chosen_map = face_map(&faces);
    // Only across versions or producers: within one build a family change (a level read as a
    // riser after a turn) is the recognition's reading of other faces, not a successor.
    if cross_version {
        pair_across_families(old, new, th, &chosen_map, &mut features, &mut new_features);
    }
    let edges = map_edges(old, new, &chosen_map);
    let moved = moved::faces_moved(old, new, &chosen.frame(), &chosen_map, chosen.tolerances());
    moved::mark(
        old,
        new,
        &moved,
        &chosen.frame(),
        chosen.tolerances(),
        alignment.found,
        th.same_rel,
        &mut features,
        &mut faces,
    );
    // Aggregates (fillet chains and groups) were added to the recognition without a format
    // change: an earlier format has none, so a new one beside an old part is not a change.
    let derived = |id: &String| {
        let family = id.split('/').next().unwrap_or("");
        cross_version
            && features::is_fillet_aggregate(family)
            && !old.features.iter().any(|f| f.family == family)
    };
    let same = new_features.iter().all(derived)
        && new_faces.is_empty()
        && features.iter().all(|e| e.class == Class::Carried)
        && faces.iter().all(|e| e.class == Class::Carried);
    let mut alternatives: Vec<Vec<Option<usize>>> = Vec::new();
    if same && alignment.symmetric {
        let first = face_map(&faces);
        for alt in rivals.into_iter().take(4 * MAX_ALTERNATIVES) {
            let other = ctx(alt);
            let coincident = other.coincident_faces();
            let mut ignored = Vec::new();
            let (fs, _) = other.match_features(&coincident, &mut ignored);
            let (fc, _) = other.match_faces(&fs, &coincident, &mut ignored);
            let map = face_map(&fc);
            if map != first && !alternatives.contains(&map) {
                alternatives.push(map);
                if alternatives.len() == MAX_ALTERNATIVES {
                    break;
                }
            }
        }
    }
    // Symmetric only when another face map exists (a turned part whose only freedom is the turn
    // about its axis, which changes no face, is unchanged) and the part turned: when the chosen
    // motion is a translation at most, every face is still where it was, so the map that keeps
    // it there is not a guess.
    // On an axisymmetric part the turn about the axis is arbitrary and moves no face, so there
    // the part is unturned when the axis keeps its direction.
    // Unturned is not enough when the chosen map renumbers faces: a part that is alike end for
    // end, saved flipped, fills the same space with its faces in the other order, and nothing in
    // the geometry says which end is which. So the chosen map must also keep every face's number.
    let keeps_numbers = chosen_map.iter().enumerate().all(|(i, &m)| m == Some(i));
    let r = alignment.rotation;
    let unrotated = keeps_numbers
        && alignment.found
        && match (alignment.axisymmetric, alignment.axis) {
            (true, Some([_, d])) => {
                let rd: [f64; 3] = std::array::from_fn(|i| (0..3).map(|j| r[i][j] * d[j]).sum());
                (0..3).all(|i| (rd[i] - d[i]).abs() <= th.angle_tol)
            }
            _ => r.iter().enumerate().all(|(i, row)| {
                row.iter()
                    .enumerate()
                    .all(|(j, &x)| (x - f64::from(u8::from(i == j))).abs() <= th.angle_tol)
            }),
        };
    let verdict = match (same, alternatives.is_empty() || unrotated) {
        (true, true) => Verdict::Unchanged,
        (true, false) => Verdict::Symmetric,
        _ => Verdict::Changed,
    };
    let self_fit = Some(moved::self_fit(old, &chosen.frame(), chosen.tolerances()));
    let replacements = chosen.replacements(&features, &new_features);
    let continuations = treatments::continuations(
        old,
        new,
        &features,
        &new_features,
        &chosen_map,
        chosen.value_rel(th.same_rel),
    );
    let found = Correspondence {
        self_fit,
        replacements,
        continuations,
        fingerprint_version: FINGERPRINT_VERSION.into(),
        verdict,
        alignment,
        features,
        new_features,
        faces,
        new_faces,
        questions,
        alternatives,
        edges,
    };
    Ok(Run {
        found,
        motion,
        told,
    })
}

/// Which revision's fingerprints a [`CorrespondError`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Revision {
    Old,
    New,
}

impl std::fmt::Display for Revision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Revision::Old => "old",
            Revision::New => "new",
        })
    }
}

/// Why [`correspond`] refused a revision's fingerprints.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CorrespondError {
    /// The fingerprints are of a format this quiddity does not read: re-fingerprint the part
    /// from its geometry (fingerprints are never migrated).
    UnreadableVersion {
        which: Revision,
        /// The `fingerprint_version` the file carries.
        found: String,
        /// The versions this quiddity reads: [`FINGERPRINT_VERSION`] first, then
        /// [`READABLE_VERSIONS`].
        readable: Vec<String>,
    },
    /// The fingerprints do not hold together (a bad scale, face index or neighbour).
    Malformed { which: Revision, reason: String },
}

impl std::fmt::Display for CorrespondError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CorrespondError::UnreadableVersion {
                which,
                found,
                readable,
            } => write!(
                f,
                "the {which} fingerprints are version {found:?}, not {FINGERPRINT_VERSION:?} or an \
                 earlier one this quiddity reads ({}); fingerprints are not migrated between \
                 versions: re-fingerprint the part from its geometry with this quiddity",
                readable.get(1..).unwrap_or_default().join(", ")
            ),
            CorrespondError::Malformed { which, reason } => {
                write!(f, "the {which} fingerprints {reason}")
            }
        }
    }
}

impl std::error::Error for CorrespondError {}

/// Whether fingerprints read from a file can be compared: of this version, with a finite
/// positive scale, each face at its own index, and every face a feature or a face names among
/// them. A hand-edited or truncated file is refused here rather than indexed out of range.
fn validate(which: Revision, f: &Fingerprints) -> Result<(), CorrespondError> {
    let malformed = |reason: String| CorrespondError::Malformed { which, reason };
    if f.fingerprint_version != FINGERPRINT_VERSION
        && !READABLE_VERSIONS.contains(&f.fingerprint_version.as_str())
    {
        return Err(CorrespondError::UnreadableVersion {
            which,
            found: f.fingerprint_version.clone(),
            readable: std::iter::once(FINGERPRINT_VERSION)
                .chain(READABLE_VERSIONS.iter().copied())
                .map(String::from)
                .collect(),
        });
    }
    if !(f.scale.is_finite() && f.scale > 0.0) {
        return Err(malformed(format!(
            "have scale {}, not a finite positive size",
            f.scale
        )));
    }
    let n = f.faces.len();
    for (i, face) in f.faces.iter().enumerate() {
        if face.index != i {
            return Err(malformed(format!(
                "list face {} at position {i}",
                face.index
            )));
        }
        if let Some((g, _)) = face.neighbours.iter().find(|(g, _)| *g >= n) {
            return Err(malformed(format!(
                "give face {i} neighbour {g}, beyond the {n} faces"
            )));
        }
    }
    for feature in &f.features {
        if let Some(g) = feature.faces.iter().find(|&&g| g >= n) {
            return Err(malformed(format!(
                "give feature {} face {g}, beyond the {n} faces",
                feature.id
            )));
        }
    }
    Ok(())
}

/// Whether two values agree within *rel* of the larger (or absolutely, near zero).
pub(crate) fn same_value(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * a.abs().max(b.abs()).max(1e-3)
}

/// How far apart two sorted multisets of strings are: 0 when equal, 1 when disjoint.
pub(crate) fn multiset_distance(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut common) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => {
                common += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    1.0 - 2.0 * common as f64 / (a.len() + b.len()) as f64
}

/// The entries one multiset has and the other lacks: (removed, added).
fn multiset_changes(a: &[String], b: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) if x == y => {
                i += 1;
                j += 1;
            }
            (Some(x), Some(y)) if x < y => {
                removed.push(x.clone());
                i += 1;
            }
            (Some(x), None) => {
                removed.push(x.clone());
                i += 1;
            }
            (_, Some(y)) => {
                added.push(y.clone());
                j += 1;
            }
            (None, None) => break,
        }
    }
    (removed, added)
}

/// The mean relative difference of two named value sets, a missing name counting 1.
fn sizes_distance(a: &BTreeMap<String, f64>, b: &BTreeMap<String, f64>) -> (f64, usize) {
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let mut sum = 0.0;
    for k in &keys {
        sum += match (a.get(*k), b.get(*k)) {
            (Some(x), Some(y)) => {
                let d = (x - y).abs() / x.abs().max(y.abs()).max(1e-9);
                d.min(1.0)
            }
            _ => 1.0,
        };
    }
    (sum, keys.len())
}

fn round(x: f64) -> f64 {
    let r = (x * 1e6).round() / 1e6;
    if r == 0.0 { 0.0 } else { r }
}

fn rounded(p: V3) -> Value {
    json!(p.map(round))
}

struct Ctx<'a> {
    old: &'a Fingerprints,
    new: &'a Fingerprints,
    th: &'a Thresholds,
    motion: Motion,
    aligned: bool,
    /// The line about which an axisymmetric alignment's turn is free.
    axis: Option<(V3, V3)>,
    scale: f64,
    /// The revisions' fingerprints are of different versions or producers: measured fields
    /// compare at `Thresholds::cross_version_rel`.
    cross_version: bool,
}

impl Ctx<'_> {
    fn tol(&self) -> f64 {
        self.th.position_tol * self.scale
    }

    fn frame(&self) -> moved::Frame {
        moved::Frame {
            m: self.motion,
            axis: self.axis,
        }
    }

    fn tolerances(&self) -> moved::Tolerances {
        moved::Tolerances {
            position: self.tol(),
            angle: self.th.angle_tol,
            area_rel: self.value_rel(self.th.same_rel),
        }
    }

    /// The relative tolerance for a measured value (area, derived size) whose usual one is
    /// *rel*: looser across fingerprint versions.
    fn value_rel(&self, rel: f64) -> f64 {
        if self.cross_version {
            rel.max(self.th.cross_version_rel)
        } else {
            rel
        }
    }

    /// How far old point *p*, moved, is from new point *q*: about an axisymmetric alignment's
    /// line, in distance along it and from it only.
    fn gap(&self, p: V3, q: V3) -> f64 {
        let p = self.motion.point(p);
        match self.axis {
            Some((o, d)) => {
                let split = |x: V3| {
                    let v = geom::sub(x, o);
                    let along = geom::dot(v, d);
                    (along, geom::norm(geom::sub(v, geom::scale(d, along))))
                };
                let ((a1, r1), (a2, r2)) = (split(p), split(q));
                (a1 - a2).hypot(r1 - r2)
            }
            None => geom::dist(p, q),
        }
    }

    /// The cosine between old direction *x*, moved, and new direction *y* (as lines when *line*);
    /// about an axisymmetric alignment's line, how alike their angles to the line are.
    fn agreement(&self, x: V3, y: V3, line: bool) -> f64 {
        let x = self.motion.dir(x);
        let fold = |c: f64| if line { c.abs() } else { c };
        match self.axis {
            Some((_, d)) => {
                let (a, b) = (fold(geom::dot(x, d)), fold(geom::dot(y, d)));
                // The same angle to the line gives 1; the cosine of the angle between them else.
                (a * b + ((1.0 - a * a).max(0.0) * (1.0 - b * b).max(0.0)).sqrt()).min(1.0)
            }
            None => fold(geom::dot(x, y)).min(1.0),
        }
    }

    fn placement_weight(&self) -> f64 {
        self.th.placement_weight
            * if self.aligned {
                1.0
            } else {
                self.th.unaligned_placement
            }
    }

    /// What a displacement of *d* costs, in [0, 1]. Aligned, positions are good to the
    /// tolerance, so the cost rises with the logarithm of the displacement in tolerances: a
    /// shift of a few millimetres already tells two features apart, and the whole reach costs 1.
    /// Unaligned, positions are only a rough guide, and the cost is linear up to the reach.
    fn displacement(&self, d: f64) -> f64 {
        let reach = self.th.placement_reach * self.scale;
        if self.aligned {
            let tol = self.tol();
            ((1.0 + d / tol).ln() / (1.0 + reach / tol).ln()).min(1.0)
        } else {
            (d / reach).min(1.0)
        }
    }

    /// Placement, in [0, 1]: half the axis (as lines), half the position.
    fn placement(&self, a: (Option<V3>, Option<V3>), b: (Option<V3>, Option<V3>)) -> f64 {
        let axis = match (a.0, b.0) {
            (Some(x), Some(y)) => 1.0 - self.agreement(x, y, true),
            (None, None) => 0.0,
            _ => 1.0,
        };
        let position = match (a.1, b.1) {
            (Some(p), Some(q)) => self.displacement(self.gap(p, q)),
            _ => 0.5,
        };
        0.5 * axis + 0.5 * position
    }

    /// Whether new features *a* and *b* are one feature in one place: a coincident copy (a
    /// duplicate solid's), alike in everything but their faces and id (#503).
    fn coincident_features(&self, a: usize, b: usize) -> bool {
        let (x, y) = (&self.new.features[a], &self.new.features[b]);
        x.family == y.family
            && x.traits == y.traits
            && x.neighbourhood == y.neighbourhood
            && x.faces.len() == y.faces.len()
            && same_sizes(&x.sizes, &y.sizes, self.th.same_rel)
            && self.same_place((x.axis, x.position), (y.axis, y.position), false)
    }

    /// Whether new faces *a* and *b* are one face in one place ([`Ctx::coincident_features`]).
    fn coincident_faces_new(&self, a: usize, b: usize) -> bool {
        let (x, y) = (&self.new.faces[a], &self.new.faces[b]);
        x.surface == y.surface
            && x.adjacency == y.adjacency
            && same_sizes(&x.parameters, &y.parameters, self.th.same_rel)
            && match (x.area, y.area) {
                (Some(p), Some(q)) => same_value(p, q, self.th.same_rel),
                (None, None) => true,
                _ => false,
            }
            && self.same_place(
                (x.axis, Some(x.centroid)),
                (y.axis, Some(y.centroid)),
                false,
            )
            && self.same_place((x.normal, x.support), (y.normal, y.support), true)
    }

    /// Two placements in the new revision agree: directions within the angle tolerance (signed
    /// when *signed*), points within the position tolerance; absent in both counts as agreeing.
    fn same_place(
        &self,
        a: (Option<V3>, Option<V3>),
        b: (Option<V3>, Option<V3>),
        signed: bool,
    ) -> bool {
        let cos = self.th.angle_tol.cos();
        let dirs = match (a.0, b.0) {
            (Some(x), Some(y)) => {
                let c = geom::dot(x, y);
                (if signed { c } else { c.abs() }) >= cos
            }
            (None, None) => true,
            _ => false,
        };
        let points = match (a.1, b.1) {
            (Some(p), Some(q)) => geom::dist(p, q) <= self.tol(),
            (None, None) => true,
            _ => false,
        };
        dirs && points
    }

    fn feature_cost(&self, a: &FeatureFingerprint, b: &FeatureFingerprint) -> f64 {
        let trait_keys: BTreeSet<&String> = a.traits.keys().chain(b.traits.keys()).collect();
        let differing = trait_keys
            .iter()
            .filter(|k| a.traits.get(**k) != b.traits.get(**k))
            .count();
        let (size_sum, size_n) = sizes_distance(&a.sizes, &b.sizes);
        let traits = if trait_keys.is_empty() {
            0.0
        } else {
            differing as f64 / trait_keys.len() as f64
        };
        let semantics = (traits + size_sum) / (1.0 + size_n as f64);
        let neighbourhood = multiset_distance(&a.neighbourhood, &b.neighbourhood);
        let placement = self.placement((a.axis, a.position), (b.axis, b.position));
        self.th.semantics_weight * semantics
            + self.th.neighbourhood_weight * neighbourhood
            + self.placement_weight() * placement
    }

    fn feature_changes(
        &self,
        a: &FeatureFingerprint,
        b: &FeatureFingerprint,
    ) -> BTreeMap<String, Change> {
        let mut out = BTreeMap::new();
        let keys: BTreeSet<&String> = a.traits.keys().chain(b.traits.keys()).collect();
        for k in keys {
            if a.traits.get(k) != b.traits.get(k) {
                out.insert(
                    format!("traits.{k}"),
                    Change {
                        old: json!(a.traits.get(k)),
                        new: json!(b.traits.get(k)),
                    },
                );
            }
        }
        let keys: BTreeSet<&String> = a.sizes.keys().chain(b.sizes.keys()).collect();
        for k in keys {
            let (x, y) = (a.sizes.get(k), b.sizes.get(k));
            let same = matches!((x, y), (Some(x), Some(y)) if same_value(*x, *y, self.th.same_rel));
            if !same {
                out.insert(
                    format!("sizes.{k}"),
                    Change {
                        old: json!(x),
                        new: json!(y),
                    },
                );
            }
        }
        if a.neighbourhood != b.neighbourhood {
            let (removed, added) = multiset_changes(&a.neighbourhood, &b.neighbourhood);
            out.insert(
                "neighbourhood".into(),
                Change {
                    old: json!(removed),
                    new: json!(added),
                },
            );
        }
        if self.aligned {
            self.placement_changes(
                &mut out,
                (a.axis, a.position),
                (b.axis, b.position),
                true,
                self.th.angle_tol,
                // A freeform surface's position is its face's centroid.
                a.family == "freeform_surfaces",
            );
        }
        out
    }

    /// Axis (or normal) and position changes, the old ones carried into the new frame. For a
    /// *face* across fingerprint versions, its mean normal and centroid compare at the looser
    /// cross-version tolerance, as does a `freeform_surfaces` feature's position (its face's
    /// centroid); a face's axis, and every other feature's axis and position, never do.
    #[allow(clippy::too_many_arguments)]
    fn placement_changes(
        &self,
        out: &mut BTreeMap<String, Change>,
        a: (Option<V3>, Option<V3>),
        b: (Option<V3>, Option<V3>),
        line: bool,
        angle_tol: f64,
        face: bool,
    ) {
        let angle_tol = if face && !line {
            self.value_rel(angle_tol)
        } else {
            angle_tol
        };
        let tol = if face && self.cross_version {
            self.tol().max(0.1 * self.th.cross_version_rel * self.scale)
        } else {
            self.tol()
        };
        if let (Some(x), Some(y)) = (a.0, b.0)
            && self.agreement(x, y, line) < angle_tol.cos()
        {
            out.insert(
                if line { "axis" } else { "normal" }.into(),
                Change {
                    old: rounded(self.motion.dir(x)),
                    new: rounded(y),
                },
            );
        }
        if let (Some(p), Some(q)) = (a.1, b.1)
            && self.gap(p, q) > tol
        {
            out.insert(
                "position".into(),
                Change {
                    old: rounded(self.motion.point(p)),
                    new: rounded(q),
                },
            );
        }
    }

    // Two concentric chains can have indistinguishable centroids and neighbourhoods.
    // Reserve a counterpart only when every face coincides uniquely and the whole
    // mapped set identifies one record on each side. Incomplete maps retain the costs
    // and ambiguity handling used for the other families.
    fn fillet_face_matches(
        &self,
        olds: &[usize],
        news: &[usize],
        coincident: &[Option<usize>],
    ) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
        let mapped: Vec<_> = olds
            .iter()
            .map(|&i| {
                let faces = &self.old.features[i].faces;
                let mut target = faces
                    .iter()
                    .map(|&f| coincident[f])
                    .collect::<Option<Vec<_>>>()?;
                target.sort_unstable();
                (!target.is_empty()).then_some(target)
            })
            .collect();
        let mut forward = vec![None; olds.len()];
        let mut back = vec![None; news.len()];
        for (r, faces) in mapped.iter().enumerate() {
            let Some(faces) = faces else { continue };
            let mut candidates = news
                .iter()
                .enumerate()
                .filter(|&(_, &j)| self.new.features[j].faces == *faces);
            if let Some((c, _)) = candidates.next()
                && candidates.next().is_none()
                && mapped
                    .iter()
                    .flatten()
                    .filter(|other| *other == faces)
                    .count()
                    == 1
            {
                forward[r] = Some(c);
                back[c] = Some(r);
            }
        }
        (forward, back)
    }

    fn match_features(
        &self,
        coincident: &[Option<usize>],
        questions: &mut Vec<String>,
    ) -> (Vec<Entry<String>>, Vec<String>) {
        let families: BTreeSet<&String> = self
            .old
            .features
            .iter()
            .chain(&self.new.features)
            .map(|f| &f.family)
            .collect();
        let mut entries: Vec<Option<Entry<String>>> = vec![None; self.old.features.len()];
        let mut taken = vec![false; self.new.features.len()];
        for family in families {
            let olds: Vec<usize> = (0..self.old.features.len())
                .filter(|&i| &self.old.features[i].family == family)
                .collect();
            let news: Vec<usize> = (0..self.new.features.len())
                .filter(|&j| &self.new.features[j].family == family)
                .collect();
            let exact = features::is_fillet_aggregate(family)
                .then(|| self.fillet_face_matches(&olds, &news, coincident));
            let costs: Vec<Vec<f64>> = olds
                .iter()
                .enumerate()
                .map(|(r, &i)| {
                    news.iter()
                        .enumerate()
                        .map(|(c, &j)| {
                            if exact.as_ref().is_some_and(|(forward, back)| {
                                forward[r].is_some_and(|other| other != c)
                                    || back[c].is_some_and(|other| other != r)
                            }) {
                                assign::FORBIDDEN
                            } else {
                                self.feature_cost(&self.old.features[i], &self.new.features[j])
                            }
                        })
                        .collect()
                })
                .collect();
            let ids = |js: &[usize]| -> Vec<String> {
                js.iter()
                    .map(|&j| self.new.features[news[j]].id.clone())
                    .collect()
            };
            let outcomes = self.resolve(
                &costs,
                news.len(),
                |r, c| self.old.features[olds[r]].id == self.new.features[news[c]].id,
                |r, c| {
                    self.feature_changes(&self.old.features[olds[r]], &self.new.features[news[c]])
                        .is_empty()
                },
                |a, b| self.coincident_features(news[a], news[b]),
            );
            for (r, outcome) in outcomes.into_iter().enumerate() {
                let a = &self.old.features[olds[r]];
                let entry = match outcome {
                    Outcome::Matched(j, cost) => {
                        taken[news[j]] = true;
                        let b = &self.new.features[news[j]];
                        let changes = self.feature_changes(a, b);
                        Entry {
                            old: a.id.clone(),
                            class: if changes.is_empty() {
                                Class::Carried
                            } else {
                                Class::Adapted
                            },
                            new: Some(b.id.clone()),
                            candidates: Vec::new(),
                            changes,
                            cost: Some(round(cost)),
                            moved: None,
                            trimmed: false,
                            offset: None,
                            tilt: None,
                            axis_move: None,
                            unaligned_position: None,
                        }
                    }
                    Outcome::Ambiguous(js) => {
                        for &j in &js {
                            taken[news[j]] = true;
                        }
                        let candidates = ids(&js);
                        questions.push(format!(
                            "Which of {} is the old {}? They are alike within the margin (a pattern's instances or symmetric features).",
                            candidates.join(", "),
                            a.id
                        ));
                        Entry {
                            old: a.id.clone(),
                            class: Class::Ambiguous,
                            new: None,
                            candidates,
                            changes: BTreeMap::new(),
                            cost: None,
                            moved: None,
                            trimmed: false,
                            offset: None,
                            tilt: None,
                            axis_move: None,
                            unaligned_position: None,
                        }
                    }
                    Outcome::Unmatched => Entry {
                        old: a.id.clone(),
                        class: Class::Orphaned,
                        new: None,
                        candidates: Vec::new(),
                        changes: BTreeMap::new(),
                        cost: None,
                        moved: None,
                        trimmed: false,
                        offset: None,
                        tilt: None,
                        axis_move: None,
                        unaligned_position: None,
                    },
                };
                entries[olds[r]] = Some(entry);
            }
        }
        let new_features = (0..self.new.features.len())
            .filter(|&j| !taken[j])
            .map(|j| self.new.features[j].id.clone())
            .collect();
        (
            entries.into_iter().map(Option::unwrap).collect(),
            new_features,
        )
    }

    /// The assignment over *costs*, each row's outcome settled against the margin: a match whose
    /// best alternative is within the margin, or an unmatched row that could be matched within
    /// it, is ambiguous with every candidate that comes within it. Two exceptions (#503): a
    /// match *unchanged* says is unchanged is not ambiguous with a candidate it would change to
    /// (two coaxial holes 0.5 mm apart in diameter), and a candidate *coincident* with the match
    /// (the same item in the same place in the new revision: a duplicate solid's copy) is no
    /// other answer. Among such copies the one *same* says has the row's own number is taken, as
    /// exporters keep the order.
    fn resolve(
        &self,
        costs: &[Vec<f64>],
        m: usize,
        same: impl Fn(usize, usize) -> bool,
        unchanged: impl Fn(usize, usize) -> bool,
        coincident: impl Fn(usize, usize) -> bool,
    ) -> Vec<Outcome> {
        let unmatched = 0.5 * self.th.cutoff;
        let margin = self.th.margin;
        // Ties broken toward the row's own number, far below any cost that is compared.
        let raw = costs;
        let tied: Vec<Vec<f64>> = (0..raw.len())
            .map(|r| {
                (0..m)
                    .map(|c| raw[r][c] + if same(r, c) { 0.0 } else { TIE })
                    .collect()
            })
            .collect();
        let costs = &tied[..];
        let solution = assign::solve(costs, m, unmatched);
        let mut budget = self.th.resolves;
        let mut spend = || {
            if budget == 0 {
                return false;
            }
            budget -= 1;
            true
        };
        let mut out = Vec::new();
        for (i, raw_row) in raw.iter().enumerate() {
            let current = solution.matched[i];
            // Candidates: columns whose forcing costs less than the margin. The reduced cost is
            // a lower bound on that; only those under it are solved again.
            let mut candidates = Vec::new();
            let mut unsettled = false;
            for j in 0..m {
                if Some(j) == current || solution.reduced(i, Some(j)) >= margin {
                    continue;
                }
                if !spend() {
                    unsettled = true;
                    candidates.push(j);
                    continue;
                }
                if assign::force(costs, m, unmatched, i, j) < margin {
                    candidates.push(j);
                }
            }
            let exact = current.is_some_and(|j| unchanged(i, j));
            if let Some(j) = current {
                candidates.retain(|&c| !coincident(j, c) && (!exact || unchanged(i, c)));
            }
            // Staying unmatched instead of the current match.
            let mut weak = false;
            if current.is_some() && !exact && solution.reduced(i, None) < margin {
                if !spend() {
                    unsettled = true;
                } else if assign::force_unmatched(costs, m, unmatched, i) < margin {
                    weak = true;
                }
            }
            out.push(match current {
                Some(j) if candidates.is_empty() && !weak && !unsettled => {
                    Outcome::Matched(j, raw_row[j])
                }
                None if candidates.is_empty() && !unsettled => Outcome::Unmatched,
                // Several candidates within the margin, or one that is barely better than none.
                _ => {
                    let mut all: Vec<usize> = current.into_iter().chain(candidates).collect();
                    all.sort_unstable();
                    Outcome::Ambiguous(all)
                }
            });
        }
        out
    }
}

/// Whether two size maps have the same keys and values within *rel*.
fn same_sizes(a: &BTreeMap<String, f64>, b: &BTreeMap<String, f64>, rel: f64) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, x)| b.get(k).is_some_and(|y| same_value(*x, *y, rel)))
}

/// What [`Ctx::resolve`] adds to a cost to prefer the row's own number among equal costs.
const TIE: f64 = 1e-9;

enum Outcome {
    Matched(usize, f64),
    Ambiguous(Vec<usize>),
    Unmatched,
}

mod faces;

#[cfg(test)]
mod tests {
    use super::*;

    /// #503: a part compared with itself carries every feature onto itself when it holds a
    /// coincident copy of a feature (a duplicate solid's) and a coaxial one 4% wider: the copy
    /// goes by number, and an unchanged match is not ambiguous with a changed one.
    #[test]
    fn duplicates_and_near_sizes_are_carried_onto_themselves() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/golden_simple_through_hole.step");
        let mut f = recognise(&crate::read_step_file(&path).unwrap()).fingerprints;
        let hole = f
            .features
            .iter()
            .find(|x| x.id == "holes/0")
            .unwrap()
            .clone();
        let mut copy = hole.clone();
        copy.id = "holes/1".into();
        let mut wider = hole;
        wider.id = "holes/2".into();
        *wider.sizes.get_mut("diameter").unwrap() *= 1.04;
        f.features.extend([copy, wider]);
        let c = correspond(&f, &f).unwrap();
        for e in &c.features {
            assert_eq!(e.class, Class::Carried, "{}: {:?}", e.old, e.candidates);
            assert_eq!(e.new.as_deref(), Some(e.old.as_str()));
        }
    }

    /// #503 review: features far from an old one all cost the capped placement, but are not
    /// copies of each other. With two new chains' ids swapped, no old chain is matched to a
    /// chain on the other side of the part.
    #[test]
    fn far_features_are_not_taken_for_coincident_copies() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let read =
            |name: &str| recognise(&crate::read_step_file(&dir.join(name)).unwrap()).fingerprints;
        let old = read("prismatic_axis_z.step");
        let mut new = read("prismatic_axis_x.step");
        for f in &mut new.features {
            f.id = match f.id.as_str() {
                "fillet_chains/1" => "fillet_chains/3".into(),
                "fillet_chains/3" => "fillet_chains/1".into(),
                _ => continue,
            };
        }
        let c = correspond(&old, &new).unwrap();
        let (r, t) = (c.alignment.rotation, c.alignment.translation);
        let position = |f: &Fingerprints, id: &str| {
            f.features
                .iter()
                .find(|x| x.id == id)
                .unwrap()
                .position
                .unwrap()
        };
        for e in c
            .features
            .iter()
            .filter(|e| e.old.starts_with("fillet_chains/"))
        {
            let Some(to) = &e.new else { continue };
            let p = position(&old, &e.old);
            let moved: V3 = std::array::from_fn(|i| geom::dot(r[i], p) + t[i]);
            let gap = geom::dist(moved, position(&new, to));
            assert!(gap < 1.0, "{} -> {to} is {gap} mm away", e.old);
        }
    }

    /// Review finding L2: a fingerprints file naming a face that is not there (a feature's face
    /// 999) was indexed out of range; such files are refused, either side.
    #[test]
    fn correspond_refuses_fingerprints_that_do_not_hold_together() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prismatic.step");
        let good = recognise(&crate::read_step_file(&path).unwrap()).fingerprints;
        assert!(!good.features.is_empty());
        assert!(correspond(&good, &good).is_ok());
        type Mutation = fn(&mut Fingerprints);
        let bad: [(&str, Mutation); 9] = [
            ("face 999, beyond", |f| f.features[0].faces = vec![999]),
            ("neighbour 999", |f| {
                f.faces[0].neighbours.push((999, "convex".into()))
            }),
            ("at position 1", |f| f.faces[1].index = 0),
            ("scale 0", |f| f.scale = 0.0),
            ("scale NaN", |f| f.scale = f64::NAN),
            ("version", |f| f.fingerprint_version = "other".into()),
            ("fingerprint/2", |f| {
                f.fingerprint_version = "quiddity-rust/fingerprint/2".into()
            }),
            ("re-fingerprint the part", |f| {
                f.fingerprint_version = "quiddity-rust/fingerprint/3".into()
            }),
            // /4 and /5 are read (cross-version tolerances); a later, unknown one is not.
            ("fingerprint/7", |f| {
                f.fingerprint_version = "quiddity-rust/fingerprint/7".into()
            }),
        ];
        for (expected, mutate) in bad {
            let mut f = good.clone();
            mutate(&mut f);
            // Read back as `quiddity correspond` reads a file, where JSON can carry it (it has
            // no NaN).
            let f = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap_or(f);
            for (old, new) in [(&f, &good), (&good, &f)] {
                let error = correspond(old, new).unwrap_err();
                assert!(error.to_string().contains(expected), "{expected}: {error}");
            }
        }
    }
}

#[cfg(test)]
mod normalisation_tests {
    use super::*;
    #[test]
    fn invalid_normalisation_refuses_without_caller_space_records() {
        let part = crate::read_step(include_bytes!(
            "../../tests/fixtures/large_block_small_fillets.step"
        ))
        .unwrap();
        let frame = PartFrame {
            origin: [0.; 3],
            x: [1., 0., 0.],
            y: [2e-12, 1., 0.],
            z: [0., 0., 1.],
            gauge: frames::FrameGauge::Full,
        };
        let result = recognise_in_frame(&part, frame, KFactor::default());
        assert_eq!(
            result.frame,
            RecordFrame::Refused {
                reason: frames::FrameRefusal::NonrigidFrame
            }
        );
        let mut expected = serde_json::to_value(Features::default()).unwrap();
        for family in [
            "oriented_slots",
            "oriented_chamfers",
            "oriented_slot_patterns",
        ] {
            expected.as_object_mut().unwrap().remove(family);
        }
        assert_eq!(serde_json::to_value(&result.features).unwrap(), expected);
        assert!(result.fingerprints.features.is_empty());
    }
}
