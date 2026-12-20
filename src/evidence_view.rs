//! The recognition evidence view (`quiddity.evidence.build_recognition_evidence` and
//! `_project_recognition_evidence`): one recognition run's accepted features and rejected
//! candidates, projected onto the part's faces.
//!
//! Per accepted feature: its family and record, its *defining* faces (those that establish it),
//! its *constituent* faces (those that physically belong to it: a hole's bore and floor, a
//! counterbore's faces), its instance groups (a pattern's members' constituent faces, or a
//! circular face pattern's repeated groups), its *host* faces (for holes and bosses, the planar
//! faces normal to the axis just outside it that it opens from or stands on:
//! `_axial_host_nodes`) and, for a hole pattern, its members. Per projected candidate (every
//! rejected candidate and, transitively, the candidates it is related to): its family, the
//! aggregate's outcome and reason, its defining and constituent faces and its related
//! candidates.
//!
//! References are plain indices, as elsewhere, not opaque run-local handles: a face is its
//! index in `part.faces` (the file's face order), a feature its position in
//! [`RecognitionEvidence::features`] (so a pattern's members are positions there, not copies
//! of their records), and a candidate its position in [`RecognitionEvidence::candidates`]. A
//! feature's `index` is its position among its family's accepted records
//! ([`RecognitionEvidence::record`] reads it), a candidate's its position among its family's
//! physical candidates (before reconciliation).
//!
//! Features come family by family in registry order (`PHYSICAL_DEFINITIONS`), leaving out the
//! recess source families and the section recesses, then the section
//! recesses and their refusals (the aggregate's projection of the recess source families,
//! `section_recess_projection`: family `section_recesses`, indexed recesses first), then the
//! hole patterns; candidates in that family order, then by index. The planar outer-profile
//! evidence is read per face on demand (`RecognitionEvidence::planar_outer_profile`).
//!
//! Not provided: the view's association coverage, a bounded report (`RecognitionReport`) and a
//! legacy framed-view API. The owned [`document`] supports a framed projection.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::features::outer_profile::planar_outer_profile;
use crate::features::reconcile::{Disposition, Family, Outcome, ReasonCode, ReconcileError};
use crate::features::section_recess_family::{SectionRecessFamilyError, SectionRecessProjection};
use crate::features::{
    self, Context, Features, Inventory, angled_steps, bosses, holes, interior_voids, policy,
    polygonal_bosses, section_passages, thin_walls,
};
use crate::kernel::brep::Part;
use crate::kernel::geom::{self, Surface};
use crate::{PlanarOuterProfileEvidence, RefusedPlanarOuterProfile};

/// Physical families in registry order (`PHYSICAL_DEFINITIONS`), followed by the
/// native measured-thread extension.
pub const PHYSICAL_FAMILIES: [&str; 46] = [
    "countersinks",
    "holes",
    "double_d_bores",
    "bosses",
    "polygonal_bosses",
    "polygonal_stock",
    "channels",
    "slots",
    "rectangular_blind_slots",
    "round_bottom_blind_slots",
    "grooves",
    "flats",
    "pockets",
    "prismatic_pockets",
    "edge_open_circular_pockets",
    "edge_open_prismatic_recesses",
    "section_recesses",
    "pads",
    "repeating_radial_profiles",
    "circular_face_patterns",
    "turned_steps",
    "step_levels",
    "risers",
    "chamfers",
    "oriented_chamfers",
    "angled_steps",
    "paired_ramp_steps",
    "gusset_ribs",
    "through_steps",
    "internal_bevels",
    "local_steps",
    "oblique_through_steps",
    "polygonal_oblique_through_steps",
    "circular_blind_steps",
    "passages",
    "oriented_slots",
    "blends",
    "fillets",
    "plates",
    "turned_bodies",
    "thin_wall_bodies",
    "interior_voids",
    "freeform_surfaces",
    "sheet_metal_bodies",
    "modelled_threads",
    "helical_springs",
];

/// The recess source families (`RECESS_SOURCE_FAMILIES`): the view leaves them out of its
/// features (the section recesses aggregate them), though their candidates are projected.
pub const RECESS_SOURCE_FAMILIES: [&str; 8] = [
    "pockets",
    "channels",
    "prismatic_pockets",
    "passages",
    "edge_open_prismatic_recesses",
    "edge_open_circular_pockets",
    "rectangular_blind_slots",
    "round_bottom_blind_slots",
];

/// One accepted feature (a physical occurrence, a section recess or refusal, or a hole pattern).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct EvidenceFeature {
    /// The family's published value (`passages` for the section passages).
    pub family: &'static str,
    /// Its position among the family's accepted records.
    pub index: usize,
    /// Faces, each list sorted.
    pub defining: Vec<usize>,
    pub constituent: Vec<usize>,
    /// Instance groups in order (each sorted), or none.
    pub groups: Vec<Vec<usize>>,
    pub hosts: Vec<usize>,
    /// A derived record's members, as positions in the view's features, in record order.
    pub members: Vec<usize>,
}

/// One projected candidate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct EvidenceCandidate {
    pub family: &'static str,
    /// Its position among the family's physical candidates.
    pub index: usize,
    pub outcome: Outcome,
    /// The rule's reason; `None` is the default acceptance (`default.accepted`).
    pub reason: Option<ReasonCode>,
    pub defining: Vec<usize>,
    pub constituent: Vec<usize>,
    /// Its direct reconciliation links, as positions in the view's candidates.
    pub related: Vec<usize>,
}

impl EvidenceCandidate {
    /// The reason's published value.
    pub fn reason_value(&self) -> &'static str {
        self.reason.map_or("default.accepted", ReasonCode::value)
    }
}

/// The view's refusal: the reconciliation's, or evidence that does not describe one run.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EvidenceViewError(pub String);

impl fmt::Display for EvidenceViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EvidenceViewError {}

impl From<ReconcileError> for EvidenceViewError {
    fn from(error: ReconcileError) -> Self {
        EvidenceViewError(error.0)
    }
}

impl From<SectionRecessFamilyError> for EvidenceViewError {
    fn from(error: SectionRecessFamilyError) -> Self {
        EvidenceViewError(error.0)
    }
}

/// One recognition run's evidence on *part* (`RecognitionEvidence`).
#[derive(Clone, Debug)]
pub struct RecognitionEvidence<'a> {
    part: &'a Part,
    /// The accepted inventory (`features::recognise`'s answer for the same run).
    pub result: Features,
    /// The aggregate's section recesses and refusals (`RecognitionResult.section_recesses`,
    /// `section_recess_refusals`).
    pub section_recesses: SectionRecessProjection,
    pub features: Vec<EvidenceFeature>,
    pub candidates: Vec<EvidenceCandidate>,
    /// The rejected candidates, as positions in `candidates`, in order.
    pub rejected_candidates: Vec<usize>,
}

impl RecognitionEvidence<'_> {
    /// The record of the feature at *position* in `features`, as its JSON.
    pub fn record(&self, position: usize) -> Value {
        let feature = &self.features[position];
        let recesses = &self.section_recesses;
        let record = match feature.family {
            "section_recess_source_refusals" => {
                serde_json::to_value(&recesses.source_refusals[feature.index])
            }
            "section_recesses" => match recesses.section_recesses.get(feature.index) {
                Some(recess) => serde_json::to_value(recess),
                None => serde_json::to_value(
                    &recesses.refusals[feature.index - recesses.section_recesses.len()],
                ),
            },
            family => {
                serde_json::to_value(&self.result).map(|v| v[field(family)][feature.index].clone())
            }
        };
        record.expect("records serialise")
    }

    internal_entry! {
        /// One face's planar outer profile (`RecognitionEvidence.planar_outer_profile`).
        pub fn planar_outer_profile(
            &self,
            face: usize,
        ) -> Result<PlanarOuterProfileEvidence, RefusedPlanarOuterProfile> {
            planar_outer_profile(self.part, face)
        }
    }
}

/// The [`Features`] field (and [`features::Defining`] key) of a published family value.
fn field(family: &str) -> &str {
    match family {
        "passages" => "section_passages",
        other => other,
    }
}

fn sorted(faces: &[usize]) -> Vec<usize> {
    let set: BTreeSet<usize> = faces.iter().copied().collect();
    set.into_iter().collect()
}

internal_entry! {
/// Recognise *part* and project the outcome onto its faces (`build_recognition_evidence`), or
/// a whole-run reconciliation/identity error. Local section-projection failures are recorded
/// in the failure ledger. Where the aggregate retries locally degraded, all of it runs in
/// that mode (`features::take_inventory`).
pub fn build_recognition_evidence(
    part: &Part,
) -> Result<RecognitionEvidence<'_>, EvidenceViewError> {
    features::take_inventory(part, project_inventory)?
}
}

pub(crate) fn project_inventory<'p>(
    ctx: &Context<'p>,
    mut inventory: Inventory,
) -> Result<RecognitionEvidence<'p>, EvidenceViewError> {
    // The shared boundary records returned errors as well as panics in the ledger.
    // A failed recess projection must not discard independent families' evidence.
    let projection = features::project_recesses(ctx, &mut inventory);
    // Step levels and risers are completed after reconciliation (`other_axis_levels`): read
    // them from the same publication the recognition document makes.
    let recognised = features::recognise_projected(ctx, inventory.clone(), projection.clone());
    project(
        ctx,
        ctx.part,
        inventory,
        projection.and_then(Result::ok).unwrap_or_default(),
        &recognised,
    )
}

/// Each physical family's candidates' defining and constituent faces (sorted), by family value.
struct Faces {
    defining: BTreeMap<&'static str, Vec<Vec<usize>>>,
    constituent: BTreeMap<&'static str, Vec<Vec<usize>>>,
    /// The circular face patterns' repeated groups (each sorted, in order).
    groups: Vec<Vec<Vec<usize>>>,
}

/// Each candidate's defining and constituent faces (sorted), in order.
type Pairs = Vec<(Vec<usize>, Vec<usize>)>;

/// The candidates' faces. Where a family publishes wider constituent evidence, its
/// occurrences hold it as their consulted faces, so those families are found again here on a
/// fresh run context and each occurrence checked against the inventory's defining faces;
/// pockets' constituent faces are the reconciliation's evidence, and section passages' come
/// from their ring proposals (`proposal.constituent or proposal.nodes`), searched on the *run*
/// context where it reads *part*, so the search reuses the run's probe answers. Every other
/// family's constituent faces are its defining faces.
fn faces(
    run: &Context<'_>,
    part: &Part,
    inventory: &Inventory,
) -> Result<Faces, EvidenceViewError> {
    let mut defining = BTreeMap::new();
    for family in PHYSICAL_FAMILIES {
        let found: Vec<Vec<usize>> = match family {
            // Not a candidate family: the projection's records carry their own evidence.
            "section_recesses" => Vec::new(),
            family @ ("modelled_threads"
            | "turned_bodies"
            | "helical_springs"
            | "internal_bevels"
            | "local_steps"
            | "polygonal_oblique_through_steps") => inventory
                .physical
                .defining
                .get(family)
                .cloned()
                .unwrap_or_default(),
            other => inventory
                .physical
                .defining
                .get(field(other))
                .ok_or_else(|| EvidenceViewError(format!("{other} has no defining evidence")))?
                .clone(),
        };
        defining.insert(family, found.iter().map(|f| sorted(f)).collect::<Vec<_>>());
    }
    let ctx = Context::new(part);
    let mut wider: BTreeMap<&'static str, Pairs> = BTreeMap::new();
    fn pairs<R>(found: Vec<features::evidence::Occurrence<R>>) -> Pairs {
        found
            .into_iter()
            .map(|o| {
                let both: Vec<usize> = o.defining.iter().chain(&o.context).copied().collect();
                (sorted(&o.defining), sorted(&both))
            })
            .collect()
    }
    // The inventory's own holes, prismatic pockets and edge-open circular pockets (constituent:
    // defining and consulted faces), since a locally degraded run skips some that a discovery
    // here would find again.
    let own = |family: &'static str| -> Pairs {
        defining[family]
            .iter()
            .cloned()
            .zip(inventory.constituent[field(family)].iter().cloned())
            .collect()
    };
    wider.insert("holes", own("holes"));
    macro_rules! wider {
        ($family:literal, $value:expr) => {
            if !inventory
                .physical
                .failures
                .iter()
                .any(|f| f.family == $family)
            {
                $value
            } else {
                Vec::new()
            }
        };
    }
    wider.insert("bosses", wider!("bosses", pairs(bosses::discover(&ctx))));
    wider.insert(
        "angled_steps",
        wider!("angled_steps", pairs(angled_steps::discover(&ctx))),
    );
    wider.insert(
        "polygonal_bosses",
        wider!(
            "polygonal_bosses",
            pairs(polygonal_bosses::discover(&ctx, &Default::default()))
        ),
    );
    wider.insert(
        "interior_voids",
        wider!("interior_voids", pairs(interior_voids::discover(&ctx))),
    );
    wider.insert(
        "thin_wall_bodies",
        wider!("thin_wall_bodies", pairs(thin_walls::discover(&ctx))),
    );
    wider.insert("prismatic_pockets", own("prismatic_pockets"));
    wider.insert(
        "edge_open_circular_pockets",
        own("edge_open_circular_pockets"),
    );
    let spring_faces: BTreeSet<_> = inventory
        .physical
        .helical_springs
        .iter()
        .flat_map(|s| s.faces.iter().copied())
        .collect();
    let groups: Vec<Vec<Vec<usize>>> = wider!(
        "circular_face_patterns",
        inventory
            .circular_face_groups
            .iter()
            .filter(|groups| !groups.iter().flatten().any(|f| spring_faces.contains(f)))
            .cloned()
            .collect()
    );
    wider.insert(
        "circular_face_patterns",
        groups
            .iter()
            .map(|instances| {
                let mut faces = instances.concat();
                faces.sort_unstable();
                faces.dedup();
                (faces.clone(), faces)
            })
            .collect(),
    );
    let pockets: Pairs = defining["pockets"]
        .iter()
        .cloned()
        .zip(
            inventory
                .evidence
                .pocket_constituent
                .iter()
                .map(|f| sorted(f)),
        )
        .collect();
    wider.insert("pockets", pockets);
    let proposals = if defining["passages"].is_empty() {
        Vec::new()
    } else {
        // The run's own context where it reads this part, so its probe answers are reused.
        if std::ptr::eq(run.part, part) {
            section_passages::section_ring_proposals(run)
        } else {
            section_passages::section_ring_proposals(&ctx)
        }
        .map_err(|e| EvidenceViewError(e.to_string()))?
    };
    let passages = defining["passages"]
        .iter()
        .map(|walls| {
            let proposal = proposals
                .iter()
                .find(|p| sorted(&p.nodes) == *walls)
                .ok_or_else(|| {
                    EvidenceViewError("section passage has no ring proposal".to_owned())
                })?;
            let constituent: Vec<usize> = if proposal.constituent.is_empty() {
                walls.clone()
            } else {
                proposal.constituent.iter().copied().collect()
            };
            Ok((walls.clone(), constituent))
        })
        .collect::<Result<Vec<_>, EvidenceViewError>>()?;
    wider.insert("passages", passages);

    // Rediscovered constituent evidence must follow the same whole-spring precedence
    // as inventory registration, including for unrelated features in the same part.
    if !spring_faces.is_empty() {
        for found in wider.values_mut() {
            found.retain(|(d, _)| !d.iter().any(|f| spring_faces.contains(f)));
        }
    }
    let mut constituent = BTreeMap::new();
    for (&family, faces) in &defining {
        let Some(found) = wider.get(family) else {
            constituent.insert(family, faces.clone());
            continue;
        };
        if found.len() != faces.len() || found.iter().zip(faces).any(|((d, _), f)| d != f) {
            return Err(EvidenceViewError(format!(
                "{family} constituent evidence does not match its candidates"
            )));
        }
        constituent.insert(family, found.iter().map(|(_, c)| c.clone()).collect());
    }
    Ok(Faces {
        defining,
        constituent,
        groups,
    })
}

/// Project one completed inventory (`_project_recognition_evidence`). Its accepted step levels
/// and risers are *recognised*'s, the published records after the post-reconciliation
/// completion (levels along every frame axis, flatness and the claimed-face and fin
/// exclusions); their candidates remain the inventory's.
pub(crate) fn project<'p>(
    run: &Context<'_>,
    part: &'p Part,
    inventory: Inventory,
    section_recesses: SectionRecessProjection,
    recognised: &Features,
) -> Result<RecognitionEvidence<'p>, EvidenceViewError> {
    let faces = faces(run, part, &inventory)?;
    let family_of = |family: Family| -> &'static str {
        PHYSICAL_FAMILIES
            .into_iter()
            .find(|f| *f == family.value())
            .expect("a reconciled family is physical")
    };
    let mut rejected: BTreeSet<(&'static str, usize)> = BTreeSet::new();
    let mut decided: BTreeMap<(&'static str, usize), &Disposition> = BTreeMap::new();
    for d in &inventory.dispositions {
        let key = (family_of(d.candidate.family), d.candidate.index);
        decided.insert(key, d);
        if d.outcome == Outcome::Rejected {
            rejected.insert(key);
        }
    }

    let mut out = Vec::new();
    for family in PHYSICAL_FAMILIES {
        if RECESS_SOURCE_FAMILIES.contains(&family) || family == "section_recesses" {
            continue;
        }
        if matches!(family, "step_levels" | "risers") {
            for (index, defining) in recognised.defining[family].iter().enumerate() {
                let defining = sorted(defining);
                out.push(EvidenceFeature {
                    family,
                    index,
                    constituent: defining.clone(),
                    defining,
                    groups: Vec::new(),
                    hosts: Vec::new(),
                    members: Vec::new(),
                });
            }
            continue;
        }
        let mut accepted = 0;
        for (i, defining) in faces.defining[family].iter().enumerate() {
            if rejected.contains(&(family, i)) {
                continue;
            }
            out.push(EvidenceFeature {
                family,
                index: accepted,
                defining: defining.clone(),
                constituent: faces.constituent[family][i].clone(),
                groups: match family {
                    "circular_face_patterns" => faces.groups[i].clone(),
                    _ => Vec::new(),
                },
                hosts: Vec::new(),
                members: Vec::new(),
            });
            accepted += 1;
        }
    }
    // The section recesses, then their refusals, each with the faces its record carries.
    let recesses = section_recesses
        .section_recesses
        .iter()
        .map(|r| r.evidence());
    let refusals = section_recesses.refusals.iter().map(|r| r.evidence());
    for (index, evidence) in recesses.chain(refusals).enumerate() {
        out.push(EvidenceFeature {
            family: "section_recesses",
            index,
            defining: evidence.defining_faces().to_vec(),
            constituent: evidence.constituent_faces().to_vec(),
            groups: Vec::new(),
            hosts: Vec::new(),
            members: Vec::new(),
        });
    }
    for (index, refusal) in section_recesses.source_refusals.iter().enumerate() {
        out.push(EvidenceFeature {
            family: "section_recess_source_refusals",
            index,
            defining: refusal.faces.clone(),
            constituent: refusal.faces.clone(),
            groups: Vec::new(),
            hosts: Vec::new(),
            members: Vec::new(),
        });
    }
    let mut accepted = inventory.clone().accepted();
    accepted.step_levels = recognised.step_levels.clone();
    accepted.risers = recognised.risers.clone();
    for family in ["step_levels", "risers"] {
        accepted
            .defining
            .insert(family, recognised.defining[family].clone());
        if let Some(status) = recognised.evidence_status.get(family) {
            accepted.evidence_status.insert(family, status.clone());
        }
    }

    // Each hole pattern's members are accepted holes, found by their records: patterns hold
    // copies, so a member must equal exactly one hole.
    let hole_features: Vec<usize> = (0..out.len())
        .filter(|&p| out[p].family == "holes")
        .collect();
    if hole_features.len() != accepted.holes.len() {
        return Err(EvidenceViewError(
            "accepted holes do not match their evidence".to_owned(),
        ));
    }
    for (index, pattern) in accepted.hole_patterns.iter().enumerate() {
        let members: Vec<usize> = pattern_holes(pattern)
            .iter()
            .map(|member| {
                let mut equal = accepted
                    .holes
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| *h == member);
                match (equal.next(), equal.next()) {
                    (Some((at, _)), None) => Ok(hole_features[at]),
                    _ => Err(EvidenceViewError(
                        "hole pattern member does not have one accepted evidence identity"
                            .to_owned(),
                    )),
                }
            })
            .collect::<Result<_, _>>()?;
        if members.iter().collect::<BTreeSet<_>>().len() != members.len() {
            return Err(EvidenceViewError(
                "hole pattern repeats an accepted evidence member".to_owned(),
            ));
        }
        let union = |pick: fn(&EvidenceFeature) -> &Vec<usize>| -> Vec<usize> {
            let all: Vec<usize> = members
                .iter()
                .flat_map(|&m| pick(&out[m]).clone())
                .collect();
            sorted(&all)
        };
        let feature = EvidenceFeature {
            family: "hole_patterns",
            index,
            defining: union(|f| &f.defining),
            constituent: union(|f| &f.constituent),
            groups: members
                .iter()
                .map(|&m| out[m].constituent.clone())
                .collect(),
            hosts: Vec::new(),
            members,
        };
        out.push(feature);
    }

    // The derived fillet families use published face claims and explicit member indices.
    let fillet_positions: Vec<_> = (0..out.len())
        .filter(|&p| out[p].family == "fillets")
        .collect();
    accepted.failures.extend(
        recognised
            .failures
            .iter()
            .filter(|f| features::is_fillet_aggregate(&f.family))
            .cloned(),
    );
    accepted
        .failures
        .sort_by(|a, b| (&a.family, &a.stage).cmp(&(&b.family, &b.stage)));
    accepted.fillet_chains.clone_from(&recognised.fillet_chains);
    accepted.fillet_groups.clone_from(&recognised.fillet_groups);
    if !accepted.fillet_chains.is_empty() {
        if fillet_positions.len() != recognised.fillets.len() {
            return Err(EvidenceViewError(
                "accepted fillets do not match their evidence".into(),
            ));
        }
        accepted.fillets.clone_from(&recognised.fillets);
    }
    let chain_start = out.len();
    for (index, chain) in accepted.fillet_chains.iter().enumerate() {
        let members = chain.fillets.iter().map(|&i| fillet_positions[i]).collect();
        out.push(fillet_evidence(
            &out,
            "fillet_chains",
            index,
            &chain.faces,
            members,
        ));
    }
    for (index, group) in accepted.fillet_groups.iter().enumerate() {
        let members = group.chains.iter().map(|&i| chain_start + i).collect();
        out.push(fillet_evidence(
            &out,
            "fillet_groups",
            index,
            &group.faces,
            members,
        ));
    }
    for family in ["fillet_chains", "fillet_groups"] {
        if let Some(faces) = recognised.defining.get(family) {
            accepted.defining.insert(family, faces.clone());
            accepted
                .evidence_status
                .insert(family, recognised.evidence_status[family].clone());
        }
    }

    for feature in &mut out {
        feature.hosts = match feature.family {
            "holes" => {
                let hole = &accepted.holes[feature.index];
                let through = hole.bottom == holes::Bottom::Through;
                axial_hosts(
                    part,
                    &feature.constituent,
                    hole.axis,
                    *hole.location,
                    |offsets| {
                        let lo = offsets.iter().copied().fold(f64::INFINITY, f64::min);
                        let hi = offsets.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                        if through { vec![lo, hi] } else { vec![lo] }
                    },
                )?
            }
            "bosses" => {
                let boss = &accepted.bosses[feature.index];
                let target = -boss.height;
                axial_hosts(
                    part,
                    &feature.constituent,
                    boss.axis,
                    boss.location,
                    |offsets| {
                        // The first offset nearest the target (the first of ties).
                        let mut best = offsets[0];
                        for &o in &offsets[1..] {
                            if (o - target).abs() < (best - target).abs() {
                                best = o;
                            }
                        }
                        vec![best]
                    },
                )?
            }
            _ => Vec::new(),
        };
    }

    // Candidates: every rejected one and, transitively, those it is related to; one without a
    // rule's decision is the default acceptance (no related candidates).
    let related_of = |key: &(&'static str, usize)| -> Vec<(&'static str, usize)> {
        decided.get(key).map_or_else(Vec::new, |d| {
            d.related
                .iter()
                .map(|r| (family_of(r.family), r.index))
                .collect()
        })
    };
    let mut chosen: BTreeSet<(&'static str, usize)> = rejected.clone();
    let mut pending: Vec<(&'static str, usize)> = chosen.iter().copied().collect();
    while let Some(key) = pending.pop() {
        for related in related_of(&key) {
            if chosen.insert(related) {
                pending.push(related);
            }
        }
    }
    let position = |family: &str| PHYSICAL_FAMILIES.iter().position(|f| *f == family);
    let mut ordered: Vec<(&'static str, usize)> = chosen.into_iter().collect();
    ordered.sort_by_key(|&(family, index)| (position(family), index));
    let at: BTreeMap<(&'static str, usize), usize> =
        ordered.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let candidates: Vec<EvidenceCandidate> = ordered
        .iter()
        .map(|key| {
            let (family, index) = *key;
            let disposition = decided.get(key);
            let mut related: Vec<usize> = related_of(key).iter().map(|r| at[r]).collect();
            related.sort_unstable();
            let faces_of = |map: &BTreeMap<&'static str, Vec<Vec<usize>>>| {
                map[family].get(index).cloned().ok_or_else(|| {
                    EvidenceViewError(format!("{family} candidate {index} has no evidence"))
                })
            };
            Ok(EvidenceCandidate {
                family,
                index,
                outcome: disposition.map_or(Outcome::Accepted, |d| d.outcome),
                reason: disposition.map(|d| d.reason),
                defining: faces_of(&faces.defining)?,
                constituent: faces_of(&faces.constituent)?,
                related,
            })
        })
        .collect::<Result<_, EvidenceViewError>>()?;
    let rejected_candidates = (0..candidates.len())
        .filter(|&i| candidates[i].outcome == Outcome::Rejected)
        .collect();
    Ok(RecognitionEvidence {
        part,
        result: accepted,
        section_recesses,
        features: out,
        candidates,
        rejected_candidates,
    })
}

fn fillet_evidence(
    features: &[EvidenceFeature],
    family: &'static str,
    index: usize,
    defining: &[usize],
    members: Vec<usize>,
) -> EvidenceFeature {
    let constituent = members
        .iter()
        .flat_map(|&m| features[m].constituent.iter().copied())
        .chain(defining.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let groups = members
        .iter()
        .map(|&m| {
            features[m]
                .defining
                .iter()
                .copied()
                .filter(|f| defining.binary_search(f).is_ok())
                .collect()
        })
        .collect();
    EvidenceFeature {
        family,
        index,
        defining: defining.to_vec(),
        constituent,
        groups,
        hosts: Vec::new(),
        members,
    }
}

fn pattern_holes(pattern: &features::hole_patterns::HolePattern) -> &[holes::HoleRecord] {
    use features::hole_patterns::HolePattern as P;
    match pattern {
        P::RectGrid { holes, .. }
        | P::RectangularHoleSet { holes, .. }
        | P::BoltCircle { holes, .. }
        | P::LinearArray { holes, .. } => holes,
    }
}

/// The planar faces normal to *axis* immediately outside *constituent*, selected by
/// their axial offsets. Consulted end caps never become hosts merely by being context.
fn axial_hosts(
    part: &Part,
    constituent: &[usize],
    axis: geom::V3,
    location: geom::V3,
    targets: impl Fn(&[f64]) -> Vec<f64>,
) -> Result<Vec<usize>, EvidenceViewError> {
    let inside: BTreeSet<usize> = constituent.iter().copied().collect();
    let boundary: BTreeSet<usize> = constituent
        .iter()
        .flat_map(|&f| part.neighbours(f))
        .filter(|n| !inside.contains(n))
        .collect();
    let mut hosts = Vec::new();
    for face in boundary {
        let Surface::Plane { frame } = &part.faces[face].surface else {
            continue;
        };
        if geom::dot(frame.z, axis).abs() >= 1.0 - 1e-6 {
            let centroid = part
                .face_moments(face)
                .ok_or_else(|| EvidenceViewError(format!("face {face} has no centroid")))?
                .centroid;
            hosts.push((face, geom::dot(geom::sub(centroid, location), axis)));
        }
    }
    if hosts.is_empty() {
        return Ok(Vec::new());
    }
    let offsets: Vec<f64> = hosts.iter().map(|(_, o)| *o).collect();
    let chosen = targets(&offsets);
    let scale = offsets.iter().fold(0.0_f64, |m, o| m.max(o.abs()));
    let tolerance = policy::length_tol(scale, 1e-9);
    Ok(hosts
        .into_iter()
        .filter(|(_, o)| chosen.iter().any(|t| (o - t).abs() <= tolerance))
        .map(|(f, _)| f)
        .collect())
}

/// The evidence format with document-level freeform continuity groups.
pub const SCHEMA_VERSION: &str = "quiddity-rust/evidence/2";

/// Versioned, owned JSON boundary for an evidence run. Face indices always refer to the
/// input STEP part, including when the geometry was transformed to a local frame.
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct EvidenceDocument {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<features::FamilyFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete: Option<bool>,
    pub schema_version: &'static str,
    pub coordinate_space: &'static str,
    pub frame: Option<crate::frames::PartFrame>,
    pub face_count: usize,
    /// Face index → original STEP entity and placed instance, when loaded from STEP.
    pub face_sources: Vec<Option<EvidenceFaceSource>>,
    /// Edge index → original STEP entity (its `EDGE_CURVE`) and placed instance, as for faces.
    pub edge_sources: Vec<Option<EvidenceEdgeSource>>,
    pub features: Vec<EvidenceRecord>,
    /// Freeform components in this evidence run, by ascending id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub continuity_groups: Vec<crate::recognition::ContinuityGroup>,
    pub candidates: Vec<EvidenceCandidate>,
    pub rejected_candidates: Vec<usize>,
    /// Present only when the caller set a per-face integration budget ([`evidence_with`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<crate::recognition::Budget>,
}

/// STEP identity of one face or edge. Names on these entities can bind an export to live CAD
/// faces and edges.
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct EvidenceFaceSource {
    pub entity: u64,
    pub instance: usize,
}

/// STEP identity of one edge, the same shape as a face's.
pub type EvidenceEdgeSource = EvidenceFaceSource;

/// One feature with its record and physical evidence. `index` is family-local;
/// `members` contains positions in the document's features array.
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct EvidenceRecord {
    pub index: usize,
    pub family: &'static str,
    pub record: Value,
    pub defining_faces: Vec<usize>,
    pub constituent_faces: Vec<usize>,
    pub instance_faces: Vec<Vec<usize>>,
    pub host_faces: Vec<usize>,
    pub members: Vec<usize>,
}

/// Project caller-space evidence, or infer a part frame and project in its local coordinates.
/// Framed requests refuse explicitly when a frame cannot be inferred. Neither mode renumbers
/// faces.
pub fn document(part: &Part, framed: bool) -> Result<EvidenceDocument, EvidenceViewError> {
    document_with_k_factor(part, framed, Default::default())
}

pub(crate) fn document_with_k_factor(
    part: &Part,
    framed: bool,
    k_factor: crate::features::sheet_metal::KFactor,
) -> Result<EvidenceDocument, EvidenceViewError> {
    let part = part.recognition_part();
    let frame = if framed {
        Some(
            crate::frames::infer_part_frame(part)
                .map_err(|e| EvidenceViewError(format!("no part frame: {}", e.as_str())))?,
        )
    } else {
        None
    };
    let working = frame
        .as_ref()
        .map(|f| part.transformed_carrying_integrals(&f.normalisation()))
        .transpose()
        .map_err(|e| EvidenceViewError(e.to_string()))?;
    let view = features::take_inventory_with(
        working.as_ref().unwrap_or(part),
        k_factor,
        project_inventory,
    )??;
    Ok(document_from_view(part, frame, view))
}

/// [`document`] under *options* ([`crate::RecognitionOptions`]).
/// The default options give [`document`]'s result.
pub fn evidence_with(
    part: &Part,
    framed: bool,
    options: &crate::RecognitionOptions,
) -> Result<EvidenceDocument, EvidenceViewError> {
    let mut budgeted = None;
    document_with_k_factor(
        options.budgeted(part, &mut budgeted),
        framed,
        options.k_factor,
    )
}

/// Own an already projected view, retaining the original STEP face identities.
pub(crate) fn document_from_view(
    part: &Part,
    frame: Option<crate::frames::PartFrame>,
    view: RecognitionEvidence<'_>,
) -> EvidenceDocument {
    // Lazily serialize this immutable view.result once, only for physical records;
    // select by the same family field and index as record(), in view.features order.
    // The tree dies with this document build. Recesses and source refusals use
    // their separate projection and accessor.
    let physical_records = std::sync::OnceLock::new();
    let features = view
        .features
        .iter()
        .enumerate()
        .map(|(position, feature)| EvidenceRecord {
            index: feature.index,
            family: feature.family,
            record: match feature.family {
                "section_recesses" | "section_recess_source_refusals" => view.record(position),
                family => {
                    let records = physical_records.get_or_init(|| {
                        serde_json::to_value(&view.result).expect("records serialise")
                    });
                    records[field(family)][feature.index].clone()
                }
            },
            defining_faces: feature.defining.clone(),
            constituent_faces: feature.constituent.clone(),
            instance_faces: feature.groups.clone(),
            host_faces: feature.hosts.clone(),
            members: feature.members.clone(),
        })
        .collect();
    EvidenceDocument {
        complete: (!view.result.failures.is_empty()).then_some(false),
        failures: view.result.failures.clone(),
        schema_version: SCHEMA_VERSION,
        continuity_groups: crate::recognition::continuity_groups(&view.result),
        coordinate_space: if frame.is_some() { "part" } else { "file" },
        frame,
        face_count: part.faces.len(),
        face_sources: (0..part.faces.len())
            .map(|face| {
                part.face_source(face).map(|source| EvidenceFaceSource {
                    entity: source.entity,
                    instance: source.instance,
                })
            })
            .collect(),
        edge_sources: (0..part.edges.len())
            .map(|edge| {
                part.edge_source(edge).map(|source| EvidenceEdgeSource {
                    entity: source.entity,
                    instance: source.instance,
                })
            })
            .collect(),
        features,
        candidates: view.candidates,
        rejected_candidates: view.rejected_candidates,
        budget: crate::recognition::Budget::of(part),
    }
}
