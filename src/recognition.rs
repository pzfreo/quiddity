//! The versioned recognition document (review finding M5): one record per recognised feature,
//! with its family, its record type name, its defining faces and its record, for draftwright
//! to read.
//!
//! Each feature carries `family`, `record_type`, `record` and `defining_faces`, flattened to
//! draftwright's bridge `Record` (`faces`, `parameters`). Hole patterns are records, with their
//! members' faces; records carry no `dependents` or `named_dimensions`; coordinates are the STEP
//! file's; faces are the file's own indices. The input's SHA256 identifies the exact source
//! file bytes when recognised from a file; in-memory recognition has no source digest.
//!
//! Version 2 (the maintainer's decision on review M8): the part is recognised in its own frame
//! and the records reported in the file's coordinates ([`crate::framed_records`]). `frame` says
//! where the records were found: the inferred frame (origin and axes in the file's coordinates,
//! and its gauge), the reason none could be inferred (the part was then recognised as placed in
//! the file, so its records depend on that placement), or `caller-space` for a part recognised in
//! memory without one. In version 6 every record is self-contained in file coordinates:
//! directions that cannot name a file axis use unit vectors, and their scalar coordinates have
//! an explicit record origin. The top-level frame is provenance only. Version 6 unifies
//! oriented families as well; see docs/recognition-6.md.

use std::collections::BTreeMap;

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::correspondence::Recognition;
use crate::features::Features;
pub use crate::features::evidence::{EvidenceStatus, RunMode};
use crate::features::gussets::GussetRibPattern;
use crate::features::hole_patterns::HolePattern;
use crate::features::oriented_slots::OrientedSlotPattern;
use crate::features::recess_patterns::{PocketPattern, SlotPattern};
use crate::features::section_recess::SectionRecessPattern;
use crate::frames::RecordFrame;

/// Version 7 shares one continuity group table across the freeform surface records.
pub const SCHEMA_VERSION: &str = "quiddity-rust/recognition/7";
/// Historical pre-thread contract, accepted on input but no longer emitted.
pub const LEGACY_SCHEMA_VERSION: &str = "quiddity-rust/recognition/3";

/// The contract emitted for complete recognition documents (all now carry accounting).
pub fn schema_version(_features: &Features) -> &'static str {
    SCHEMA_VERSION
}

/// Stable positive evidence codes; see docs/face-accounting.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BodyReason {
    StockBoxSide,
    StockBoxNotched,
    StockBoxSplit,
    PlateEdge,
    StockWall,
    StockEnvelope,
}

/// A named refusal record and its original reason code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FaceRefusal {
    pub record_id: String,
    pub reason: String,
}

/// Exactly one group per face. Feature claims take precedence over refusals, then body, then
/// supporting faces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "group", rename_all = "snake_case")]
#[non_exhaustive]
pub enum FaceAccounting {
    Feature {
        record_ids: Vec<String>,
    },
    Body {
        reason: BodyReason,
    },
    Refused {
        refusals: Vec<FaceRefusal>,
    },
    Unexplained,
    /// No record claims the face, but these records' evidence consults it: a round boss's
    /// free-end cap. Declared last so the existing variants keep their discriminants.
    Supporting {
        record_ids: Vec<String>,
    },
}

/// One part's recognition, as draftwright reads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RecognitionDocument {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<crate::features::FamilyFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complete: Option<bool>,
    pub schema_version: String,
    /// The recogniser: `quiddity-rust` and its crate version.
    pub package: Package,
    /// Coordinates in every record are the STEP file's (`file`).
    pub coordinate_space: String,
    /// Where the records were found: the part's own frame, or why none could be inferred.
    pub frame: RecordFrame,
    /// The part's face count: faces are indexed `0..face_count` in the file's order, as in
    /// the fingerprints.
    pub face_count: usize,
    /// In `Features`' family order, then each family's own.
    pub records: Vec<Record>,
    /// Equal holes that no hole pattern claims, grouped ([`HoleSet`]). Absent when there are
    /// none and in older documents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hole_sets: Vec<HoleSet>,
    /// Freeform components by ascending id. Absent before version 7 and when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub continuity_groups: Vec<ContinuityGroup>,
    /// Array index is the file face index. None means an older, unaccounted document;
    /// every newly produced document contains exactly `face_count` entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_accounting: Option<Vec<FaceAccounting>>,
    /// Lowercase SHA256 of input file bytes (compressed bytes for .gz), or null in memory.
    #[serde(default)]
    pub source_sha256: Option<String>,
    /// Strict inventory or its local-degradation retry; unknown only in older documents.
    #[serde(default)]
    pub run_mode: RunMode,
    /// Kernel input repairs, naming each affected solid; absent in older or unrepaired input.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_repairs: Vec<String>,
    /// Present only when the part has several solids or a solid with void shells (#300).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bodies: Option<Bodies>,
    /// Present only when the caller set a per-face integration budget
    /// ([`crate::RecognitionOptions::integration_budget`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<Budget>,
    /// Whether any face was fitted to a triangle mesh ([`crate::mesh`]), so that sizes and
    /// positions of the records on it are estimated. Never so for a part recognised as read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mesh_estimated: bool,
}

/// The caller's per-face integration budget and the faces it refused (each also published as
/// an `integration_budget_refusals` record and accounted `refused`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Budget {
    /// The most work units (integrand evaluations) one face's integration may take.
    pub limit: u64,
    /// Faces whose integration would take more, ascending.
    pub refused_faces: Vec<usize>,
    /// How many faces were refused.
    pub count: usize,
    /// Whether the part frame was refused because it needs a refused face (its origin is the
    /// volume centroid over every face): the records are then in file coordinates.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frame_refused: bool,
}

impl Budget {
    /// The budget *part* was measured against, if any.
    pub fn of(part: &crate::kernel::brep::Part) -> Option<Self> {
        part.integration_budget().map(|budget| Self {
            limit: budget.limit,
            refused_faces: budget.refused.clone(),
            count: budget.refused.len(),
            frame_refused: false,
        })
    }
}

/// The solids of a part that is not a single one-shell solid. Recognition runs over every
/// face of the file's part together, so records may pair faces of different solids; callers
/// that need one body at a time can refuse the part or split it by `solid_faces`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Bodies {
    /// Solids of the part (`MANIFOLD_SOLID_BREP`, `BREP_WITH_VOIDS`, faceted B-reps).
    pub solids: usize,
    /// Void shells in all, as the file declares them (`BREP_WITH_VOIDS`), not edge-connected
    /// face groups.
    pub void_shells: usize,
    /// With more than one solid: each solid's face indices, ascending, in file order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solid_faces: Vec<Vec<usize>>,
}

impl Bodies {
    /// The summary of *part*, or `None` for a single solid of one shell (and for no solid).
    pub fn of(part: &crate::kernel::brep::Part) -> Option<Self> {
        let void_shells = (0..part.solids.len())
            .map(|s| part.declared_void_shells(s))
            .sum();
        (part.solids.len() > 1 || void_shells > 0).then(|| Self {
            solids: part.solids.len(),
            void_shells,
            solid_faces: if part.solids.len() > 1 {
                part.solids
                    .iter()
                    .map(|s| {
                        let mut faces = s.faces.clone();
                        faces.sort_unstable();
                        faces
                    })
                    .collect()
            } else {
                Vec::new()
            },
        })
    }
}

/// Two or more holes of one specification (drilling direction, bore, bottom, blind depth,
/// counterbore, spotface, outer and far steps and countersink, each size within quiddity's
/// length tolerance) that no hole pattern claims. A grouping of equal holes, not a layout:
/// nothing is claimed about their spacing. Every member is a recognised hole with faces: a hole
/// that would define a face whose area and centroid cannot be computed (an
/// `unmeasured_face_refusals` face) is no hole record, and no hole claims such a face, so no
/// set holds one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HoleSet {
    /// The holes' record ids (`holes/<n>`), in record order.
    pub members: Vec<String>,
    /// The members' faces, ascending.
    pub faces: Vec<usize>,
    /// The members' bore diameter (the first member's).
    pub diameter: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Package {
    pub name: String,
    pub version: String,
}

/// A connected component of native freeform faces, including isolated faces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContinuityGroup {
    /// The lowest face index in the component.
    pub id: usize,
    /// The original face indices, ascending.
    pub faces: Vec<usize>,
}

pub(crate) fn continuity_groups(features: &Features) -> Vec<ContinuityGroup> {
    let mut groups: Vec<_> = features
        .freeform_surfaces
        .iter()
        .filter(|r| !r.continuity_group.is_empty())
        .map(|r| ContinuityGroup {
            id: r.continuity_group_id,
            faces: r.continuity_group.clone(),
        })
        .collect();
    groups.sort_unstable_by_key(|g| g.id);
    groups
}

impl RecognitionDocument {
    /// Resolve a freeform record's members from this document or a legacy inline list.
    pub fn continuity_group(&self, record: &Record) -> Option<std::borrow::Cow<'_, [usize]>> {
        if record.family != "freeform_surfaces" {
            return None;
        }
        if let Some(id) = record.parameters.get("continuity_group_id") {
            let id = usize::try_from(id.as_u64()?).ok()?;
            let index = self
                .continuity_groups
                .binary_search_by_key(&id, |g| g.id)
                .ok()?;
            Some(std::borrow::Cow::Borrowed(
                &self.continuity_groups[index].faces,
            ))
        } else {
            let faces =
                Vec::<usize>::deserialize(record.parameters.get("continuity_group")?).ok()?;
            Some(std::borrow::Cow::Owned(faces))
        }
    }
}

/// A recognised feature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Record {
    /// `<family>/<index>`, the feature's fingerprint ID.
    pub id: String,
    /// The family's field in [`Features`], its serde key.
    pub family: String,
    /// The record's type name ([`RECORD_TYPES`] or [`DISCOVERY_REFUSAL_TYPES`]).
    pub record_type: String,
    /// Core defining faces, ascending (a pattern's are its members'). These anchor
    /// the fingerprint; use `claimed_faces` for nested treatment claims as well.
    pub faces: Vec<usize>,
    /// The record as the family serialises it.
    pub parameters: Map<String, Value>,
    /// Strict valid-solid proof on defining and consulted faces, or on every pattern member.
    /// Refusals and records from older documents are unproved.
    #[serde(default)]
    pub evidence_status: EvidenceStatus,
    /// A derived record's members, as the ids of their own records in this document, in the
    /// record's member order: a hole, gusset rib, slot or pocket pattern's members, a section
    /// recess pattern's recesses, a fillet chain's fillets, a fillet group's chains. Empty for
    /// every other record and in older documents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    /// The faces that physically belong to the feature, ascending (the evidence view's
    /// `constituent_faces`): its `faces` and the further faces its proof consulted, such as a
    /// hole's floor and the planes it opens from, or a section recess's floor and end walls.
    /// A derived record's are its members'. Empty for refusals and in older documents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constituent_faces: Vec<usize>,
}

impl Record {
    /// A caller-authored record starts unproved; attaching a record does not prove it.
    pub fn new(
        id: String,
        family: String,
        record_type: String,
        faces: Vec<usize>,
        parameters: Map<String, Value>,
    ) -> Self {
        Self {
            id,
            family,
            record_type,
            faces,
            parameters,
            evidence_status: EvidenceStatus::default(),
            members: Vec::new(),
            constituent_faces: Vec::new(),
        }
    }

    /// All claimed faces, including proved hole-mouth treatments. The main `faces`
    /// remain the cylindrical feature's anchor; consulted support planes are not claims.
    /// Fillet chains and groups reuse their members' physical claims.
    pub fn claimed_faces(&self) -> impl Iterator<Item = usize> + '_ {
        let owns_faces = !crate::features::is_fillet_aggregate(&self.family);
        let treatments = (self.family == "holes")
            .then(|| {
                self.parameters
                    .get("mouth_chamfers")
                    .and_then(Value::as_array)
            })
            .flatten()
            .into_iter()
            .flatten()
            .filter_map(|c| c.get("faces").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_u64)
            .filter_map(|f| usize::try_from(f).ok());
        self.faces
            .iter()
            .copied()
            .filter(move |_| owns_faces)
            .chain(treatments)
    }

    /// A published explanation of a refused projection, rather than a feature claim.
    /// Consumers should inspect its type and reason separately from feature evidence status.
    pub fn is_refusal(&self) -> bool {
        is_refusal_type(&self.record_type)
    }
}

/// Whether records of this class are published refusals.
fn is_refusal_type(record_type: &str) -> bool {
    matches!(
        record_type,
        "SectionRecessRefusal" | "ModelledThreadRefusal" | "InteriorVoidRefusal"
    ) || DISCOVERY_REFUSAL_TYPES
        .iter()
        .any(|(_, types)| types.contains(&record_type))
}

/// The record type names for each ordinary family's records, in [`Features`]' order: one, or one
/// per variant of an untagged family ([`record_type`] picks it).
///
/// Discovery-refusal families are listed separately in [`DISCOVERY_REFUSAL_TYPES`]; a reader must
/// handle both lists to read every document.
pub const RECORD_TYPES: &[(&str, &[&str])] = &[
    ("helical_springs", &["HelicalSpring"]),
    ("fillets", &["Fillet"]),
    ("cylindrical_profiles", &["CylindricalProfile"]),
    ("chamfers", &["Chamfer"]),
    ("internal_bevels", &["InternalBevel"]),
    ("bosses", &["BossRecord"]),
    ("angled_steps", &["AngledStep"]),
    ("flats", &["Flat"]),
    ("paired_ramp_steps", &["PairedRampStep"]),
    ("circular_face_patterns", &["CircularFacePattern"]),
    ("oblique_through_steps", &["ObliqueThroughStep"]),
    (
        "polygonal_oblique_through_steps",
        &["PolygonalObliqueThroughStep"],
    ),
    ("circular_blind_steps", &["CircularBlindStep"]),
    ("holes", &["HoleRecord"]),
    ("countersinks", &["CounterSink"]),
    (
        "hole_patterns",
        &[
            "RectGrid",
            "RectangularHoleSet",
            "BoltCircle",
            "LinearArray",
        ],
    ),
    ("gusset_ribs", &["GussetRib"]),
    (
        "gusset_rib_patterns",
        &["GussetRibArray", "GussetRibMirrorPair"],
    ),
    ("thin_wall_bodies", &["ThinWallBody"]),
    ("interior_voids", &["InteriorVoid", "InteriorVoidRefusal"]),
    ("through_steps", &["ThroughStep"]),
    ("local_steps", &["LocalStep"]),
    ("turned_steps", &["TurnedStep"]),
    ("grooves", &["Groove"]),
    ("annular_grooves", &["AnnularGroove"]),
    ("face_grooves", &["FaceGroove"]),
    ("round_grooves", &["RoundGroove"]),
    ("tapers", &["Taper"]),
    ("v_grooves", &["VGroove"]),
    ("plates", &["Plate"]),
    ("turned_bodies", &["TurnedBody"]),
    ("round_bottom_blind_slots", &["RoundBottomBlindSlot"]),
    ("semicircular_blind_slots", &["SemicircularBlindSlot"]),
    ("rectangular_blind_slots", &["RectangularBlindSlot"]),
    ("double_d_bores", &["DoubleDBore"]),
    ("edge_open_circular_pockets", &["EdgeOpenCircularPocket"]),
    ("edge_open_prismatic_recesses", &["EdgeOpenPrismaticRecess"]),
    ("blends", &["Blend"]),
    ("sheet_metal_bodies", &["SheetMetalBody"]),
    ("slots", &["Slot"]),
    ("pockets", &["Pocket"]),
    ("channels", &["Channel"]),
    ("v_channels", &["VChannel"]),
    ("rectangular_through_notches", &["RectangularThroughNotch"]),
    ("slot_patterns", &["SlotGrid", "SlotArray"]),
    ("pocket_patterns", &["PocketGrid", "PocketArray"]),
    ("repeating_radial_profiles", &["RepeatingRadialProfile"]),
    ("freeform_surfaces", &["FreeformSurface"]),
    ("modelled_threads", &["ModelledThread"]),
    ("polygonal_bosses", &["PolygonalBoss"]),
    ("polygonal_stock", &["PolygonalStock"]),
    ("section_passages", &["SectionPassage"]),
    ("prismatic_through_cuts", &["PrismaticThroughCut"]),
    ("prismatic_pockets", &["PrismaticPocket"]),
    ("pads", &["RaisedPad"]),
    ("step_levels", &["FaceLevel"]),
    ("risers", &["RiserEvidence"]),
    (
        "section_recesses",
        &["SectionRecess", "SectionRecessRefusal"],
    ),
    ("fillet_chains", &["FilletChain"]),
    ("fillet_groups", &["FilletGroup"]),
    (
        "section_recess_patterns",
        &["SectionRecessArray", "SectionRecessGrid"],
    ),
    ("modelled_thread_refusals", &["ModelledThreadRefusal"]),
];

/// The record type names for each discovery-refusal family carried in
/// [`Features::discovery_refusals`].
///
/// Unlike the families in [`RECORD_TYPES`], these come from [`Features::discovery_refusals`]
/// rather than ordinary [`Features`] fields, have no feature fingerprint tables, and appear in a
/// document after the [`RECORD_TYPES`] families in family-name order.
///
/// A reader must handle both [`RECORD_TYPES`] and [`DISCOVERY_REFUSAL_TYPES`] to read every
/// document.
pub const DISCOVERY_REFUSAL_TYPES: &[(&str, &[&str])] =
    crate::features::discovery::DiscoveryRefusalFamily::TYPES;

/// The record class names a family's records can have.
pub fn record_types(family: &str) -> Option<&'static [&'static str]> {
    RECORD_TYPES
        .iter()
        .chain(DISCOVERY_REFUSAL_TYPES)
        .find(|(f, _)| *f == family)
        .map(|(_, types)| *types)
}

/// The record type name for record *n* of *family*.
pub fn record_type(features: &Features, family: &str, n: usize) -> &'static str {
    match family {
        "oriented_slots" => "Slot",
        "oriented_chamfers" => "Chamfer",
        "section_recess_patterns" => match &features.section_recess_patterns[n] {
            SectionRecessPattern::Array(_) => "SectionRecessArray",
            SectionRecessPattern::Grid(_) => "SectionRecessGrid",
        },
        "interior_voids" => {
            if n < features.interior_voids.len() {
                "InteriorVoid"
            } else {
                "InteriorVoidRefusal"
            }
        }
        "section_recesses" => {
            if n < features.section_recesses.len() {
                "SectionRecess"
            } else {
                "SectionRecessRefusal"
            }
        }
        "hole_patterns" => match &features.hole_patterns[n] {
            HolePattern::RectGrid { .. } => "RectGrid",
            HolePattern::RectangularHoleSet { .. } => "RectangularHoleSet",
            HolePattern::BoltCircle { .. } => "BoltCircle",
            HolePattern::LinearArray { .. } => "LinearArray",
        },
        "gusset_rib_patterns" => match &features.gusset_rib_patterns[n] {
            GussetRibPattern::Array { .. } => "GussetRibArray",
            GussetRibPattern::MirrorPair { .. } => "GussetRibMirrorPair",
        },
        "slot_patterns" => match &features.slot_patterns[n] {
            SlotPattern::SlotGrid { .. } => "SlotGrid",
            SlotPattern::SlotArray { .. } => "SlotArray",
        },
        "pocket_patterns" => match &features.pocket_patterns[n] {
            PocketPattern::PocketGrid { .. } => "PocketGrid",
            PocketPattern::PocketArray { .. } => "PocketArray",
        },
        "oriented_slot_patterns" => match &features.oriented_slot_patterns[n] {
            OrientedSlotPattern::OrientedSlotGrid { .. } => "SlotGrid",
            OrientedSlotPattern::OrientedSlotArray { .. } => "SlotArray",
        },
        _ => match record_types(family) {
            Some([one]) => one,
            _ => panic!(
                "family {family} has no single record type: add (\"{family}\", \
                 &[\"<Python record class>\"]) to RECORD_TYPES in src/recognition.rs, or a \
                 discovery refusal to discovery_refusal_families! in src/features/discovery.rs"
            ),
        },
    }
}

/// Each family's document records as JSON, in [`Features`]' field order, with section-recess
/// source refusals appended after occurrences (a `serde_json::Value` object
/// would sort the families by name).
pub fn families(
    features: &crate::published_records::PublishedFeatures,
) -> Vec<(String, Vec<Value>)> {
    features.families()
}

/// Working recogniser records before file-coordinate conversion and namespace merging.
pub(crate) fn working_families(features: &Features) -> Vec<(String, Vec<Value>)> {
    struct Ordered(Vec<(String, Vec<Value>)>);
    impl<'de> Deserialize<'de> for Ordered {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Ordered;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("families of records")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                    let mut out = Vec::new();
                    while let Some(entry) = map.next_entry()? {
                        out.push(entry);
                    }
                    Ok(Ordered(out))
                }
            }
            d.deserialize_map(V)
        }
    }
    let text = serde_json::to_string(features).expect("records serialise");
    let mut families = serde_json::from_str::<Ordered>(&text)
        .expect("every family is a list of records")
        .0;
    families
        .iter_mut()
        .find(|(f, _)| f == "interior_voids")
        .unwrap()
        .1
        .extend(
            features
                .interior_void_refusals
                .iter()
                .map(|r| serde_json::to_value(r).expect("void refusal serialises")),
        );
    let (_, recesses) = families
        .iter_mut()
        .find(|(f, _)| f == "section_recesses")
        .unwrap();
    recesses.extend(
        features
            .section_recess_refusals
            .iter()
            .map(|r| serde_json::to_value(r).expect("refusal serialises")),
    );
    families.push((
        "section_recess_patterns".into(),
        features
            .section_recess_patterns
            .iter()
            .map(|r| serde_json::to_value(r).expect("pattern serialises"))
            .collect(),
    ));
    families.push((
        "modelled_thread_refusals".into(),
        features
            .modelled_thread_refusals
            .iter()
            .map(|r| serde_json::to_value(r).expect("thread refusal serialises"))
            .collect(),
    ));
    families.extend(
        features
            .discovery_refusals
            .iter()
            .filter(|(_, r)| !r.is_empty())
            .map(|(&family, refusals)| {
                (
                    family.to_owned(),
                    refusals
                        .iter()
                        .map(|r| serde_json::to_value(r).expect("discovery refusal serialises"))
                        .collect(),
                )
            }),
    );
    families
}

/// The document of *recognition*, a part of *face_count* faces: each record with its
/// fingerprint's faces (or source evidence's defining faces for a refusal).
pub fn document(recognition: &Recognition, face_count: usize) -> RecognitionDocument {
    let marked = |face: usize| recognition.estimated_faces.get(face) == Some(&true);
    let Some(copy) = &recognition.copy else {
        return recognised_document(recognition, face_count, marked);
    };
    // Made on the copy, by its numbers, and put back as a whole. A region has its face's mark.
    let made = recognised_document(&copy.recognition, copy.part.faces.len(), |region| {
        marked(copy.owners.of(region))
    });
    RecognitionDocument {
        source_sha256: recognition.source_sha256.clone(),
        mesh_estimated: recognition.estimated_faces.contains(&true),
        input_repairs: recognition.input_repairs.clone(),
        bodies: recognition.bodies.clone(),
        budget: budget(recognition),
        ..copy.owners.document(made, face_count)
    }
}

/// [`document`] of the faces recognition worked on.
fn recognised_document(
    recognition: &Recognition,
    face_count: usize,
    marked: impl Fn(usize) -> bool,
) -> RecognitionDocument {
    let working = recognition.features.working();
    let faces: BTreeMap<&str, &Vec<usize>> = recognition
        .fingerprints
        .features
        .iter()
        .map(|f| (f.id.as_str(), &f.faces))
        .collect();
    let mut records = Vec::new();
    let families = recognition.features.recognised_families();
    for (family, list) in &families {
        for (n, record) in list.iter().enumerate() {
            let id = format!("{family}/{n}");
            let Value::Object(parameters) = record else {
                panic!("{id} is not a record");
            };
            // Refusals describe source evidence, not recognised geometry to fingerprint.
            let faces = if let Some(refusals) = working.discovery_refusals.get(family.as_str()) {
                refusals[n].faces.clone()
            } else if family == "interior_voids" && n >= working.interior_voids.len() {
                working.interior_void_refusals[n - working.interior_voids.len()]
                    .candidate
                    .void_faces
                    .clone()
            } else if family == "modelled_thread_refusals" {
                working.modelled_thread_refusals[n].faces.clone()
            } else if family == "section_recess_patterns" {
                let mut faces: Vec<_> = working.section_recess_patterns[n]
                    .members()
                    .iter()
                    .flat_map(|&m| {
                        working.section_recesses[m]
                            .evidence()
                            .defining_faces()
                            .iter()
                            .copied()
                    })
                    .collect();
                faces.sort_unstable();
                faces.dedup();
                faces
            } else if family == "section_recesses" && n >= working.section_recesses.len() {
                working.section_recess_refusals[n - working.section_recesses.len()]
                    .evidence()
                    .defining_faces()
                    .to_vec()
            } else {
                faces
                    .get(id.as_str())
                    .unwrap_or_else(|| panic!("{id} has no fingerprint"))
                    .to_vec()
            };
            let (working_family, working_n) = recognition.features.working_record(family, n);
            let ty = record_type(working, working_family, working_n);
            let refusal = is_refusal_type(ty);
            let members = if refusal {
                Vec::new()
            } else {
                member_indices(&recognition.features, family, n, parameters, &families)
                    .map(|(base, at)| at.into_iter().map(|k| format!("{base}/{k}")).collect())
                    .unwrap_or_default()
            };
            // A derived record's are its members', gathered once every record is made.
            let constituent_faces = if refusal || !members.is_empty() {
                Vec::new()
            } else if family == "section_recesses" {
                sorted(working.section_recesses[n].evidence().constituent_faces())
            } else {
                let mut all = working
                    .constituent_faces(working_family, working_n)
                    .unwrap_or_default();
                all.extend(&faces);
                sorted(&all)
            };
            // On fitted faces nothing is proved of the part itself, only of what was fitted.
            let estimated = |f: &usize| marked(*f);
            let status = record_status(&recognition.features, family, n, parameters, &families);
            let evidence_status = match status {
                EvidenceStatus::Verified if faces.iter().any(estimated) => {
                    EvidenceStatus::EstimatedFromMesh
                }
                status => status,
            };
            records.push(Record {
                record_type: ty.into(),
                members,
                constituent_faces,
                faces,
                id,
                family: family.clone(),
                evidence_status,
                parameters: parameters.clone(),
            });
        }
    }
    derived_constituents(&mut records);
    let hole_sets = hole_sets(&records, &working.holes);
    let supports: Vec<(String, &[usize])> = records
        .iter()
        .filter(|r| r.family == "bosses")
        .filter_map(|r| {
            let n: usize = r.id.strip_prefix("bosses/")?.parse().ok()?;
            let cap = working
                .boss_caps
                .get(working.defining.get("bosses")?.get(n)?)?;
            Some((r.id.clone(), cap.as_slice()))
        })
        .collect();
    let face_accounting =
        account_faces(&records, &recognition.body_evidence, &supports, face_count);
    RecognitionDocument {
        failures: working.failures.clone(),
        complete: (!working.failures.is_empty()).then_some(false),
        schema_version: schema_version(working).into(),
        package: Package {
            name: "quiddity-rust".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        },
        coordinate_space: "file".into(),
        frame: recognition.frame.clone(),
        face_count,
        face_accounting: Some(face_accounting),
        records,
        hole_sets,
        continuity_groups: continuity_groups(working),
        source_sha256: recognition.source_sha256.clone(),
        run_mode: working.run_mode,
        input_repairs: recognition.input_repairs.clone(),
        bodies: recognition.bodies.clone(),
        budget: budget(recognition),
        mesh_estimated: recognition.estimated_faces.contains(&true),
    }
}

/// The caller's integration budget, and whether the frame was refused for it.
fn budget(recognition: &Recognition) -> Option<Budget> {
    let mut budget = recognition.budget.clone()?;
    budget.frame_refused = matches!(
        recognition.frame,
        RecordFrame::Refused {
            reason: crate::frames::FrameRefusal::IntegrationBudget
        }
    );
    Some(budget)
}

/// *faces* ascending, each once.
fn sorted(faces: &[usize]) -> Vec<usize> {
    let mut out = faces.to_vec();
    out.sort_unstable();
    out.dedup();
    out
}

/// A derived record's members as their base family and published indices, in the record's
/// member order, or `None` for a record that is not derived. Section recess patterns and
/// fillet chains and groups hold their members' indices. Other patterns hold copies of their
/// members' records; each is the first record of the base family equal to it not yet taken,
/// as the fingerprints find them (a hole's copy carries its `bore_faces`, so equal holes stay
/// distinct). A member with no such record is left out.
fn member_indices(
    features: &crate::published_records::PublishedFeatures,
    family: &str,
    n: usize,
    parameters: &Map<String, Value>,
    families: &[(String, Vec<Value>)],
) -> Option<(&'static str, Vec<usize>)> {
    let working = features.working();
    match family {
        "section_recess_patterns" => {
            return Some((
                "section_recesses",
                working.section_recess_patterns[n].members().to_vec(),
            ));
        }
        "fillet_chains" => return Some(("fillets", working.fillet_chains[n].fillets.clone())),
        "fillet_groups" => {
            return Some(("fillet_chains", working.fillet_groups[n].chains.clone()));
        }
        _ => {}
    }
    let (field, base) = crate::correspondence::fingerprint::family(family)?.members?;
    let members = parameters.get(field).and_then(Value::as_array)?;
    let (_, pool) = families.iter().find(|(f, _)| f == base)?;
    let mut taken = vec![false; pool.len()];
    let at = members
        .iter()
        .filter_map(|member| {
            let k = (0..pool.len()).find(|&k| {
                !taken[k] && crate::correspondence::fingerprint::same_member(base, &pool[k], member)
            })?;
            taken[k] = true;
            Some(k)
        })
        .collect();
    Some((base, at))
}

/// The document's [`HoleSet`]s: equal holes outside every hole pattern's members.
fn hole_sets(records: &[Record], holes: &[crate::features::holes::HoleRecord]) -> Vec<HoleSet> {
    let id = |k: usize| format!("holes/{k}");
    let patterned: std::collections::BTreeSet<usize> = records
        .iter()
        .filter(|r| r.family == "hole_patterns")
        .flat_map(|r| &r.members)
        .filter_map(|m| m.strip_prefix("holes/")?.parse().ok())
        .collect();
    crate::features::hole_patterns::hole_sets(holes, &patterned)
        .into_iter()
        .map(|set| {
            let members: Vec<String> = set.iter().map(|&k| id(k)).collect();
            let faces: Vec<usize> = records
                .iter()
                .filter(|r| members.contains(&r.id))
                .flat_map(|r| r.faces.iter().copied())
                .collect();
            HoleSet {
                diameter: holes[set[0]].diameter,
                faces: sorted(&faces),
                members,
            }
        })
        .collect()
}

/// Each derived record's constituent faces: its own faces and its members' constituent faces
/// (a fillet group's through its chains).
fn derived_constituents(records: &mut [Record]) {
    fn gather(records: &[Record], at: usize, depth: usize, out: &mut Vec<usize>) {
        let record = &records[at];
        out.extend(&record.faces);
        if record.members.is_empty() || depth > 2 {
            out.extend(&record.constituent_faces);
            return;
        }
        for member in &record.members {
            if let Some(m) = records.iter().position(|r| &r.id == member) {
                gather(records, m, depth + 1, out);
            }
        }
    }
    for at in 0..records.len() {
        if records[at].members.is_empty() || records[at].is_refusal() {
            continue;
        }
        let mut faces = Vec::new();
        gather(records, at, 0, &mut faces);
        records[at].constituent_faces = sorted(&faces);
    }
}

/// Derived records inherit every member's proof, including consulted faces absent from the
/// fingerprint. Embedded members are resolved in the same order as fingerprint::derived_faces.
fn record_status(
    features: &crate::published_records::PublishedFeatures,
    family: &str,
    n: usize,
    parameters: &Map<String, Value>,
    families: &[(String, Vec<Value>)],
) -> EvidenceStatus {
    let status = |family: &str, n: usize| {
        let (family, n) = features.working_record(family, n);
        features
            .working()
            .evidence_status
            .get(family)
            .and_then(|s| s.get(n))
            .copied()
            .unwrap_or_default()
    };
    if family == "section_recess_patterns" {
        let members = features.working().section_recess_patterns[n].members();
        return if !members.is_empty()
            && members
                .iter()
                .all(|&m| status("section_recesses", m) == EvidenceStatus::Verified)
        {
            EvidenceStatus::Verified
        } else {
            EvidenceStatus::Unproved
        };
    }
    if let Some((field, base)) =
        crate::correspondence::fingerprint::family(family).and_then(|f| f.members)
    {
        let Some(members) = parameters.get(field).and_then(Value::as_array) else {
            return EvidenceStatus::Unproved;
        };
        let Some((_, pool)) = families.iter().find(|(f, _)| f == base) else {
            return EvidenceStatus::Unproved;
        };
        let mut taken = vec![false; pool.len()];
        return if !members.is_empty()
            && members.iter().all(|member| {
                let Some(k) = (0..pool.len()).find(|&k| {
                    !taken[k]
                        && crate::correspondence::fingerprint::same_member(base, &pool[k], member)
                }) else {
                    return false;
                };
                taken[k] = true;
                status(base, k) == EvidenceStatus::Verified
            }) {
            EvidenceStatus::Verified
        } else {
            EvidenceStatus::Unproved
        };
    }
    status(family, n)
}

/// Partition core defining faces and proved nested treatment claims. `supports` lists records
/// and the faces their evidence consults without claiming them.
fn account_faces(
    records: &[Record],
    body_evidence: &BTreeMap<usize, BodyReason>,
    supports: &[(String, &[usize])],
    face_count: usize,
) -> Vec<FaceAccounting> {
    let mut by_face: Vec<Vec<&Record>> = vec![Vec::new(); face_count];
    for record in records {
        let mut claimed: Vec<_> = record.claimed_faces().collect();
        claimed.sort_unstable();
        claimed.dedup();
        for face in claimed {
            if let Some(owners) = by_face.get_mut(face) {
                owners.push(record);
            }
        }
    }
    by_face
        .into_iter()
        .enumerate()
        .map(|(face, owners)| {
            let record_ids: Vec<_> = owners
                .iter()
                .filter(|r| !r.is_refusal())
                .map(|r| r.id.clone())
                .collect();
            if !record_ids.is_empty() {
                return FaceAccounting::Feature { record_ids };
            }
            let refusals: Vec<_> = owners
                .iter()
                .filter(|r| r.is_refusal())
                .map(|r| FaceRefusal {
                    record_id: r.id.clone(),
                    reason: r.parameters["reason"]
                        .as_str()
                        .expect("named refusal has a reason")
                        .into(),
                })
                .collect();
            if !refusals.is_empty() {
                return FaceAccounting::Refused { refusals };
            }
            if let Some(&reason) = body_evidence.get(&face) {
                return FaceAccounting::Body { reason };
            }
            let record_ids: Vec<_> = supports
                .iter()
                .filter(|(_, faces)| faces.contains(&face))
                .map(|(id, _)| id.clone())
                .collect();
            if record_ids.is_empty() {
                FaceAccounting::Unexplained
            } else {
                FaceAccounting::Supporting { record_ids }
            }
        })
        .collect()
}

#[cfg(test)]
mod accounting_tests {
    use super::*;

    #[test]
    fn nested_mouth_claims_preserve_core_anchors_and_exclude_support_planes() {
        let record=Record {
            id:"holes/0".into(),family:"holes".into(),record_type:"HoleRecord".into(),
            faces:vec![3,10],evidence_status:EvidenceStatus::Verified,
            members:Vec::new(),constituent_faces:Vec::new(),
            parameters:serde_json::from_value(serde_json::json!({
                "mouth_chamfers":[{"faces":[1,1],"location":[0,0,2],"size":0.25,"depth":0.25,"angle":45}],
                "exit_obstructions":[{"faces":[5]}]
            })).unwrap(),
        };
        assert_eq!(record.faces.iter().min(), Some(&3));
        assert!(record.claimed_faces().any(|f| f == 1));
        assert!(!record.claimed_faces().any(|f| f == 5));
        let groups = account_faces(&[record], &BTreeMap::new(), &[], 11);
        assert_eq!(
            groups[1],
            FaceAccounting::Feature {
                record_ids: vec!["holes/0".into()]
            }
        );
        assert_eq!(groups[5], FaceAccounting::Unexplained);
        assert_eq!(groups[3], groups[1]);
        assert_eq!(groups[10], groups[1]);
    }

    #[test]
    fn overlapping_claims_refusals_and_body_have_explicit_precedence() {
        let record = |id: &str, refusal: bool, faces: Vec<usize>| Record {
            id: id.into(),
            family: "test".into(),
            record_type: if refusal {
                "SectionRecessRefusal"
            } else {
                "HoleRecord"
            }
            .into(),
            faces,
            parameters: serde_json::from_value(
                serde_json::json!({"reason":"unsupported_support_geometry"}),
            )
            .unwrap(),
            evidence_status: EvidenceStatus::Unproved,
            members: Vec::new(),
            constituent_faces: Vec::new(),
        };
        let records = vec![
            record("feature/0", false, vec![0]),
            record("feature/1", false, vec![0]),
            record("refusal/0", true, vec![0, 1]),
            record("refusal/1", true, vec![1]),
        ];
        let body = (0..3).map(|f| (f, BodyReason::StockBoxSide)).collect();
        let groups = account_faces(&records, &body, &[], 4);
        assert_eq!(
            groups[0],
            FaceAccounting::Feature {
                record_ids: vec!["feature/0".into(), "feature/1".into()]
            }
        );
        let FaceAccounting::Refused { refusals } = &groups[1] else {
            panic!("refusal lost")
        };
        assert_eq!(
            refusals
                .iter()
                .map(|r| r.record_id.as_str())
                .collect::<Vec<_>>(),
            ["refusal/0", "refusal/1"]
        );
        assert!(
            refusals
                .iter()
                .all(|r| r.reason == "unsupported_support_geometry")
        );
        assert_eq!(
            groups[2],
            FaceAccounting::Body {
                reason: BodyReason::StockBoxSide
            }
        );
        assert_eq!(groups[3], FaceAccounting::Unexplained);
        assert!(account_faces(&[], &BTreeMap::new(), &[], 0).is_empty());
    }

    #[test]
    fn supporting_ranks_below_feature_refused_and_body() {
        let record = |id: &str, faces: Vec<usize>| Record {
            id: id.into(),
            family: "bosses".into(),
            record_type: "BossRecord".into(),
            faces,
            evidence_status: EvidenceStatus::Verified,
            parameters: Map::new(),
            members: Vec::new(),
            constituent_faces: Vec::new(),
        };
        let records = [record("bosses/0", vec![0]), record("bosses/1", vec![1])];
        let body = BTreeMap::from([(2, BodyReason::StockEnvelope)]);
        let supports: [(String, &[usize]); 2] =
            [("bosses/0".into(), &[1, 2, 3]), ("bosses/1".into(), &[3])];
        let groups = account_faces(&records, &body, &supports, 5);
        // Claimed by bosses/1, and consulted by bosses/0: a feature.
        assert_eq!(
            groups[1],
            FaceAccounting::Feature {
                record_ids: vec!["bosses/1".into()]
            }
        );
        assert_eq!(
            groups[2],
            FaceAccounting::Body {
                reason: BodyReason::StockEnvelope
            }
        );
        // Every supporting record is named, in document order.
        assert_eq!(
            groups[3],
            FaceAccounting::Supporting {
                record_ids: vec!["bosses/0".into(), "bosses/1".into()]
            }
        );
        assert_eq!(groups[4], FaceAccounting::Unexplained);
    }
}
