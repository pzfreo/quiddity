//! Family panic boundaries. Shared setup, reconciliation and publication stay outside.
use std::cell::Cell;
#[cfg(test)]
use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
#[cfg(panic = "unwind")]
use std::sync::Once;

use serde::{Deserialize, Serialize};

/// A family that could not be evaluated. Exactly one of `message` and `blocked_by` is set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FamilyFailure {
    pub family: String,
    pub stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_by: Vec<String>,
}

impl FamilyFailure {
    /// A family whose evaluation panicked, rather than one blocked by a dependency.
    pub fn panicked(family: String, stage: String, message: String) -> Self {
        Self {
            family,
            stage,
            message: Some(message),
            blocked_by: Vec::new(),
        }
    }
}

thread_local! {
    static GUARDED: Cell<usize> = const { Cell::new(0) };
    #[cfg(test)]
    pub(super) static INJECT: Cell<Option<(&'static str, &'static str)>> = const { Cell::new(None) };
    /// A face taken for unmeasured. (A budget takes the part's frame as well, and no fixture has
    /// a recess pattern then.)
    #[cfg(test)]
    pub(super) static UNMEASURED: Cell<Option<usize>> = const { Cell::new(None) };
    #[cfg(test)]
    static TRACE: RefCell<Option<Vec<(&'static str, &'static str)>>> = const { RefCell::new(None) };
}

/// Install one dispatcher, rather than swapping process-global hooks around each call.
/// Other threads and uncaught panics still reach the previously installed hook. Embedders
/// installing their own hook later own that policy. No locks are taken per family.
pub(super) fn install_hook() {
    #[cfg(panic = "unwind")]
    static INSTALL: Once = Once::new();
    #[cfg(panic = "unwind")]
    INSTALL.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !GUARDED.with(|depth| depth.get() != 0) {
                previous(info);
            }
        }));
    });
}

struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        GUARDED.with(|depth| depth.set(depth.get() - 1));
    }
}

/// Explicit record inputs, rather than shared lazily initialized geometry analyses. A
/// panicking OnceLock initializer leaves it empty: independent families may retry it.
fn inputs(family: &str, stage: &str) -> &'static [&'static str] {
    match (family, stage) {
        ("holes", _) => &["countersinks"],
        ("fillet_chains", _) => &["fillets"],
        ("fillet_groups", _) => &["fillet_chains"],
        ("hole_patterns", _) => &["countersinks", "holes"],
        ("gusset_rib_patterns", _) => &["gusset_ribs"],
        ("slot_patterns", _) => &["slots"],
        ("pocket_patterns", _) => &["pockets"],
        ("oriented_slot_patterns", _) => &["oriented_slots"],
        ("oriented_slots" | "v_channels", _) => &["section_passages"],
        ("prismatic_through_cuts", _) => super::prismatic_through_cuts::CUT_OWNERS,
        ("rectangular_through_notches", _) => &["plates", "channels"],
        ("freeform_surfaces", _) => &["thin_wall_bodies", "modelled_threads"],
        ("risers", _) => &["step_levels"],
        ("section_recesses", _) => &[
            "prismatic_pockets",
            "section_passages",
            "edge_open_prismatic_recesses",
            "edge_open_circular_pockets",
            "rectangular_blind_slots",
            "round_bottom_blind_slots",
            "pockets",
            "channels",
        ],
        ("turned_bodies", "suppress_od_bosses") => &["bosses"],
        // Residual families consume the complete accepted claims and refusals. Missing
        // input claims must never turn into a falsely evaluated residual surface.
        ("cylindrical_profiles" | "face_grooves" | "round_grooves" | "v_grooves" | "tapers", _) => {
            CLAIM_INPUTS
        }
        _ => &[],
    }
}

const CLAIM_INPUTS: &[&str] = &[
    "freeform_surfaces",
    "holes",
    "countersinks",
    "gusset_ribs",
    "slots",
    "pockets",
    "section_passages",
    "oriented_slots",
    "modelled_threads",
    "helical_springs",
    "step_levels",
    "risers",
    "interior_voids",
    "channels",
    "rectangular_through_notches",
    "polygonal_bosses",
    "pads",
    "prismatic_pockets",
    "chamfers",
    "bosses",
    "angled_steps",
    "flats",
    "paired_ramp_steps",
    "oriented_chamfers",
    "circular_face_patterns",
    "oblique_through_steps",
    "polygonal_oblique_through_steps",
    "circular_blind_steps",
    "through_steps",
    "internal_bevels",
    "local_steps",
    "turned_steps",
    "grooves",
    "annular_grooves",
    "round_bottom_blind_slots",
    "semicircular_blind_slots",
    "rectangular_blind_slots",
    "double_d_bores",
    "edge_open_circular_pockets",
    "edge_open_prismatic_recesses",
    "blends",
    "repeating_radial_profiles",
    "fillets",
    "section_recesses",
    "cylindrical_profiles",
    "face_grooves",
    "round_grooves",
    "v_grooves",
    "tapers",
];

pub(super) fn guarded<T: Default>(
    failures: &mut Vec<FamilyFailure>,
    family: &'static str,
    stage: &'static str,
    work: impl FnOnce() -> T,
) -> T {
    if !failures.is_empty() {
        if failures.iter().any(|f| f.family == family) {
            return T::default();
        }
        let mut blocked_by: Vec<_> = inputs(family, stage)
            .iter()
            .filter(|input| failures.iter().any(|f| f.family == **input))
            .map(|s| (*s).to_owned())
            .collect();
        if !blocked_by.is_empty() {
            blocked_by.sort();
            failures.push(FamilyFailure {
                family: family.into(),
                stage: stage.into(),
                message: None,
                blocked_by,
            });
            return T::default();
        }
    }
    GUARDED.with(|depth| depth.set(depth.get() + 1));
    let scope = Scope;
    // The only persistent mutations in discovery are retryable OnceLocks. Post-passes
    // discard their whole result and rebuild/reconcile without the failed family.
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        #[cfg(test)]
        inject(family, stage, true);
        let value = work();
        #[cfg(test)]
        inject(family, stage, false);
        value
    }));
    drop(scope);
    match result {
        Ok(value) => value,
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "non-string panic payload".into());
            failures.push(FamilyFailure {
                family: family.into(),
                stage: stage.into(),
                message: Some(message),
                blocked_by: Vec::new(),
            });
            T::default()
        }
    }
}

#[cfg(test)]
fn inject(family: &'static str, stage: &'static str, before: bool) {
    if before {
        TRACE.with(|trace| {
            if let Some(trace) = trace.borrow_mut().as_mut() {
                trace.push((family, stage));
            }
        });
    }
    // Discovery fails on entry; post-passes fail after their mutations to exercise revocation.
    if before == (stage == "discover") {
        INJECT.with(|inject| {
            if inject.get() == Some((family, stage)) {
                panic!("injected {family}/{stage}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{self, discovery::tests::island_pocket};

    fn injected<T>(family: &'static str, stage: &'static str, f: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                INJECT.set(None);
            }
        }
        INJECT.set(Some((family, stage)));
        let _reset = Reset;
        f()
    }

    /// Patterns name recesses by index, so they go when a recess does. With the first of six
    /// refused the pattern named a sixth that was not there, and there was no document; with
    /// the third refused it named the wrong ones.
    #[test]
    fn a_refused_recess_takes_the_patterns_with_it() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                UNMEASURED.set(None);
            }
        }
        let _reset = Reset;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/parts/7efc94f6bcc54066.step.gz");
        let records = |refused: Option<usize>, family: &str| {
            UNMEASURED.set(refused);
            let options = crate::RecognitionOptions::default();
            let found = crate::serve::recognise_file_with(path.to_str().unwrap(), &options);
            let records = found.unwrap().0.document.records.into_iter();
            let records = records.filter(|r| r.family == family).map(|r| r.faces);
            records.collect::<Vec<_>>()
        };
        let whole = records(None, "section_recesses");
        assert_eq!(whole.len(), 6);
        assert_eq!(records(None, "section_recess_patterns").len(), 1);
        for wall in [6, 14] {
            let mut rest = whole.clone();
            rest.retain(|faces| !faces.contains(&wall));
            assert_eq!(rest.len(), 5);
            assert_eq!(records(Some(wall), "section_recesses"), rest);
            let patterns = records(Some(wall), "section_recess_patterns");
            assert!(patterns.is_empty(), "{wall}: {patterns:?}");
        }
    }

    fn failed<'a>(failures: &'a [FamilyFailure], family: &str) -> &'a FamilyFailure {
        failures.iter().find(|f| f.family == family).unwrap()
    }

    #[test]
    fn flat_floor_completion_keeps_independent_family_failure_boundaries() {
        let part = crate::read_step_file(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/flat_floor_controls.step.gz"),
        )
        .unwrap();
        let floor = |x| {
            (0..part.faces.len())
                .find(|&f| {
                    let b = part.face_bounds(f);
                    (b.min[2] - 8.).abs() < 1e-7
                        && (b.max[2] - 8.).abs() < 1e-7
                        && b.min[0] < x
                        && b.max[0] > x
                })
                .unwrap()
        };
        let pocket_floor = floor(74.);
        let hole_floor = floor(12.);
        for family in ["holes", "countersinks"] {
            let found = injected(family, "discover", || features::recognise(&part));
            assert_eq!(failed(&found.failures, family).stage, "discover");
            assert!(found.holes.is_empty());
            assert!(
                found.defining["pockets"]
                    .iter()
                    .any(|faces| faces.contains(&pocket_floor))
            );
        }
        let found = injected("pockets", "claim_flat_floor", || features::recognise(&part));
        assert_eq!(failed(&found.failures, "pockets").stage, "claim_flat_floor");
        assert!(found.pockets.is_empty());
        assert!(found.defining["pockets"].is_empty());
        assert!(
            found.defining["holes"]
                .iter()
                .any(|faces| faces.contains(&hole_floor))
        );
    }

    #[test]
    fn shared_analysis_discovers_once_and_preserves_failure_boundaries() {
        use crate::{correspondence, evidence_view, frames::RecordFrame, recognition};
        let part = island_pocket();
        TRACE.with(|trace| trace.replace(Some(Vec::new())));
        let evidence = correspondence::recognise_with_evidence(&part).evidence;
        assert!(evidence.is_ok());
        let trace = TRACE.with(|trace| trace.replace(None)).unwrap();
        assert_eq!(
            trace
                .iter()
                .filter(|step| **step == ("countersinks", "discover"))
                .count(),
            1
        );
        assert_eq!(
            trace
                .iter()
                .filter(|step| **step == ("section_recesses", "section_recess_projection"))
                .count(),
            1
        );
        for (family, stage) in [
            ("pockets", "discover"),
            ("circular_face_patterns", "discover"),
            ("section_recesses", "section_recess_projection"),
            ("slots", "claim_rectangular_end_walls"),
            ("pockets", "claim_floor_spheres"),
            ("cylindrical_profiles", "append"),
        ] {
            let rec = injected(family, stage, || correspondence::recognise(&part));
            let framed = matches!(rec.frame, RecordFrame::Inferred(_));
            let evidence = injected(family, stage, || evidence_view::document(&part, framed))
                .map(|value| serde_json::to_value(value).unwrap());
            let joint = injected(family, stage, || {
                correspondence::recognise_with_evidence(&part)
            });
            let (joint_rec, joint_evidence) = (joint.recognition, joint.evidence);
            assert_eq!(
                serde_json::to_value(&rec).unwrap(),
                serde_json::to_value(&joint_rec).unwrap(),
                "{family}/{stage}"
            );
            assert_eq!(
                serde_json::to_value(recognition::document(&rec, part.faces.len())).unwrap(),
                serde_json::to_value(recognition::document(&joint_rec, part.faces.len())).unwrap(),
                "{family}/{stage}"
            );
            assert_eq!(
                evidence,
                joint_evidence.map(|value| serde_json::to_value(value).unwrap()),
                "{family}/{stage}"
            );
        }
    }

    #[test]
    fn shared_analysis_preserves_returned_projection_failure_ledger() {
        use crate::{correspondence, evidence_view, frames::RecordFrame, recognition};
        let part = crate::read_step_file(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/unowned_recess_solid.step.gz"),
        )
        .unwrap();
        let separate = injected("section_recesses", "returned_error", || {
            correspondence::recognise(&part)
        });
        let framed = matches!(separate.frame, RecordFrame::Inferred(_));
        let evidence = injected("section_recesses", "returned_error", || {
            evidence_view::document(&part, framed)
        })
        .unwrap();
        let shared = injected("section_recesses", "returned_error", || {
            correspondence::recognise_with_evidence(&part)
        });
        let (joint, joint_evidence) = (shared.recognition, shared.evidence);
        let joint_evidence = joint_evidence.expect("a projection error preserves partial evidence");
        let separate_doc = recognition::document(&separate, part.faces.len());
        let joint_doc = recognition::document(&joint, part.faces.len());
        assert_eq!(joint_doc.complete, Some(false));
        assert_eq!(joint_evidence.complete, Some(false));
        for failures in [&joint_doc.failures, &joint_evidence.failures] {
            let failure = failed(failures, "section_recesses");
            assert_eq!(failure.stage, "section_recess_projection");
            assert_eq!(
                failure.message.as_deref(),
                Some("defining faces must be constituent faces")
            );
        }
        // Automatic framing can change the incidental families exposed by this
        // control. Require retained non-recess evidence and compare every field.
        let retained: Vec<_> = joint_evidence
            .features
            .iter()
            .map(|feature| feature.family)
            .collect();
        eprintln!("projection error retained evidence families: {retained:?}");
        assert!(retained.iter().any(|family| *family != "section_recesses"));
        assert_eq!(
            serde_json::to_value(&joint).unwrap(),
            serde_json::to_value(&separate).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&joint_doc).unwrap(),
            serde_json::to_value(&separate_doc).unwrap()
        );
        assert_eq!(
            serde_json::to_value(joint_evidence).unwrap(),
            serde_json::to_value(evidence).unwrap()
        );
    }

    #[test]
    fn pocket_panic_preserves_independent_families_on_annular_island() {
        // The #805 construction: box stock, a box recess and a box island (16 faces).
        let part = island_pocket();
        assert_eq!(part.faces.len(), 16);
        let baseline = features::recognise(&part);
        assert!(!baseline.pads.is_empty());
        let found = injected("pockets", "discover", || features::recognise(&part));
        let failure = failed(&found.failures, "pockets");
        assert_eq!(
            failure.message.as_deref(),
            Some("injected pockets/discover")
        );
        assert!(found.pockets.is_empty());
        assert!(found.defining["pockets"].is_empty());
        assert!(found.evidence_status["pockets"].is_empty());
        assert_eq!(found.pads, baseline.pads);
        let actual = serde_json::to_value(&found).unwrap();
        let expected = serde_json::to_value(&baseline).unwrap();
        for (family, records) in expected.as_object().unwrap() {
            if !found.failures.iter().any(|f| f.family == *family) {
                assert_eq!(actual.get(family), Some(records), "{family}");
            }
        }
        let evidence = injected("pockets", "discover", || {
            crate::evidence_view::document(&part, false)
        })
        .unwrap();
        assert_eq!(evidence.complete, Some(false));
        assert!(evidence.failures.iter().any(|f| f.family == "pockets"));
        assert!(evidence.features.iter().any(|f| f.family == "pads"));
    }

    #[test]
    fn every_discovery_boundary_revokes_its_family() {
        let part = island_pocket();
        let families = crate::evidence_view::PHYSICAL_FAMILIES
            .into_iter()
            .filter(|f| !matches!(*f, "passages" | "section_recesses"))
            .chain([
                "section_passages",
                "annular_grooves",
                "semicircular_blind_slots",
                "v_channels",
                "rectangular_through_notches",
                "hole_patterns",
                "gusset_rib_patterns",
                "slot_patterns",
                "pocket_patterns",
                "oriented_slot_patterns",
                "fillet_chains",
                "fillet_groups",
            ]);
        for family in families {
            let found = injected(family, "discover", || features::recognise(&part));
            let failure = failed(&found.failures, family);
            assert_eq!(failure.message, Some(format!("injected {family}/discover")));
            let records = serde_json::to_value(&found).unwrap();
            if let Some(records) = records.get(family) {
                assert_eq!(records, &serde_json::json!([]), "{family}");
            }
            assert!(
                found.defining.get(family).is_none_or(Vec::is_empty),
                "{family}"
            );
            assert!(
                found.evidence_status.get(family).is_none_or(Vec::is_empty),
                "{family}"
            );
        }
    }

    #[test]
    fn countersink_panic_blocks_holes_and_accepted_hole_patterns() {
        let part = crate::read_step_file(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/filleted_plate_with_holes.step"),
        )
        .unwrap();
        assert!(!features::recognise(&part).holes.is_empty());
        let found = injected("countersinks", "discover", || features::recognise(&part));
        for family in ["holes", "hole_patterns"] {
            let failure = failed(&found.failures, family);
            assert!(failure.blocked_by.iter().any(|f| f == "countersinks"));
            assert!(failure.message.is_none());
        }
        assert!(found.holes.is_empty());
        assert!(found.hole_patterns.is_empty());
        assert!(found.defining["holes"].is_empty());
    }

    #[test]
    fn post_pass_panic_revokes_candidates_claims_and_patterns() {
        let part = crate::read_step_file(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/filleted_plate_with_holes.step"),
        )
        .unwrap();
        let found = injected("holes", "claim_drill_point", || features::recognise(&part));
        assert_eq!(failed(&found.failures, "holes").stage, "claim_drill_point");
        assert!(found.holes.is_empty());
        assert!(found.hole_patterns.is_empty());
        assert!(found.defining["holes"].is_empty());
        assert!(found.evidence_status["holes"].is_empty());
        // A fresh reconciliation without holes is authoritative, not the earlier decisions.
        let ctx = features::Context::new(&part);
        let rebuilt = features::inventory_in_with(&ctx, found.failures.clone())
            .unwrap()
            .unwrap();
        let rebuilt = features::recognise_in(&ctx, rebuilt);
        assert_eq!(found.fillets, rebuilt.fillets);
        assert_eq!(found.fillet_chains, rebuilt.fillet_chains);
        assert_eq!(found.fillet_groups, rebuilt.fillet_groups);

        // This post-pass actually removes an OD boss before the injected panic. Recovery
        // must restore that independent boss and remove the failed body and all its faces.
        let disc = crate::read_step_file(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/turned_body_disc.step"),
        )
        .unwrap();
        assert!(features::recognise(&disc).bosses.is_empty());
        TRACE.with(|trace| trace.replace(Some(Vec::new())));
        let found = injected("turned_bodies", "suppress_od_bosses", || {
            features::recognise(&disc)
        });
        let trace = TRACE.with(|trace| trace.replace(None)).unwrap();
        let failed_pass = trace
            .iter()
            .position(|step| *step == ("turned_bodies", "suppress_od_bosses"))
            .unwrap();
        assert_eq!(
            trace[failed_pass + 1],
            ("countersinks", "discover"),
            "rebuild before any later post-pass can inspect partial state"
        );
        assert!(found.turned_bodies.is_empty());
        assert!(
            found
                .defining
                .get("turned_bodies")
                .is_none_or(Vec::is_empty)
        );
        assert_eq!(found.bosses.len(), 1);
        assert!(!found.defining["bosses"][0].is_empty());
        let rebuilt =
            features::inventory_in_with(&features::Context::new(&disc), found.failures.clone())
                .unwrap()
                .unwrap()
                .accepted();
        assert_eq!(found.bosses, rebuilt.bosses);
    }

    #[test]
    fn projection_and_append_panics_are_reported() {
        let part = island_pocket();
        for (family, stage) in [
            ("section_recesses", "section_recess_projection"),
            ("prismatic_through_cuts", "append"),
            ("cylindrical_profiles", "append"),
            ("face_grooves", "append"),
            ("turned_bodies", "suppress_od_bosses"),
            ("slots", "claim_rectangular_end_walls"),
            ("polygonal_bosses", "claim_terminal_cap"),
        ] {
            let found = injected(family, stage, || features::recognise(&part));
            assert_eq!(failed(&found.failures, family).stage, stage);
            assert_eq!(found.pads, features::recognise(&part).pads);
        }
    }

    #[test]
    fn through_cut_deduplication_waits_for_its_accepted_inputs() {
        let found = injected("section_passages", "discover", || {
            features::recognise(&island_pocket())
        });
        let failure = failed(&found.failures, "prismatic_through_cuts");
        assert!(failure.blocked_by.iter().any(|f| f == "section_passages"));
        assert!(failure.message.is_none());
        assert!(found.prismatic_through_cuts.is_empty());
        assert!(
            found
                .defining
                .get("prismatic_through_cuts")
                .is_none_or(Vec::is_empty)
        );
    }

    #[test]
    fn optional_through_cut_failure_keeps_later_passes_and_floors() {
        let part = island_pocket();
        let baseline = features::recognise(&part);
        TRACE.with(|trace| trace.replace(Some(Vec::new())));
        let found = injected("prismatic_through_cuts", "append", || {
            features::recognise(&part)
        });
        let trace = TRACE.with(|trace| trace.replace(None)).unwrap();
        for step in [
            ("cylindrical_profiles", "append"),
            ("turned_bodies", "suppress_od_bosses"),
            ("face_grooves", "append"),
            ("pockets", "claim_flat_floor"),
        ] {
            assert!(
                trace.contains(&step),
                "later pass {step:?} must run: {trace:?}"
            );
        }
        assert_eq!(found.failures.len(), 1);
        assert_eq!(found.failures[0].family, "prismatic_through_cuts");
        for family in [
            "cylindrical_profiles",
            "turned_bodies",
            "face_grooves",
            "pockets",
        ] {
            assert_eq!(
                found.defining.get(family),
                baseline.defining.get(family),
                "{family}"
            );
        }
    }

    #[test]
    fn document_fields_are_optional_and_failure_order_is_deterministic() {
        let part = island_pocket();
        let baseline = crate::recognition::document(
            &crate::correspondence::recognise(&part),
            part.faces.len(),
        );
        let bytes = serde_json::to_vec(&baseline).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(json.get("failures").is_none());
        assert!(json.get("complete").is_none());
        assert_eq!(
            bytes,
            serde_json::to_vec(&crate::recognition::document(
                &crate::correspondence::recognise(&part),
                part.faces.len()
            ))
            .unwrap()
        );
        let run = || {
            injected("countersinks", "discover", || {
                crate::recognition::document(
                    &crate::correspondence::recognise(&part),
                    part.faces.len(),
                )
            })
        };
        let first = run();
        assert_eq!(first.complete, Some(false));
        assert_eq!(first.failures, run().failures);
        assert!(first.failures.windows(2).all(|w| w[0].family < w[1].family));
        let roundtrip: crate::recognition::RecognitionDocument =
            serde_json::from_value(serde_json::to_value(&first).unwrap()).unwrap();
        assert_eq!(roundtrip.failures, first.failures);
        let evidence = crate::evidence_view::document(&part, false).unwrap();
        let json = serde_json::to_value(evidence).unwrap();
        assert!(json.get("failures").is_none());
        assert!(json.get("complete").is_none());
    }

    #[test]
    fn shared_cli_wheel_and_server_envelope_marks_incomplete() {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/filleted_plate_with_holes.step"),
        )
        .unwrap();
        let (output, warnings) = injected("pockets", "discover", || {
            crate::serve::recognise_bytes("part.step", bytes)
        })
        .unwrap();
        assert_eq!(output.document.complete, Some(false));
        assert!(
            output
                .document
                .failures
                .iter()
                .any(|f| f.family == "pockets")
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("warning: incomplete recognition"))
        );
        assert!(output.document.records.iter().any(|r| r.family == "holes"));
    }

    #[test]
    fn once_lock_retries_and_payloads_are_retained() {
        install_hook();
        let mut failures = Vec::new();
        let cache = std::sync::OnceLock::<usize>::new();
        guarded(&mut failures, "a", "discover", || {
            cache.get_or_init(|| panic!("initializer"));
        });
        assert!(cache.get().is_none());
        assert_eq!(*cache.get_or_init(|| 42), 42);
        guarded::<()>(&mut failures, "b", "discover", || {
            panic::panic_any(String::from("owned"))
        });
        guarded::<()>(&mut failures, "c", "discover", || panic::panic_any(42));
        assert_eq!(
            failures
                .iter()
                .map(|f| f.message.as_deref())
                .collect::<Vec<_>>(),
            vec![
                Some("initializer"),
                Some("owned"),
                Some("non-string panic payload")
            ]
        );
    }

    #[test]
    fn hook_suppresses_only_guarded_panics() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["features::isolation::tests::hook_probe", "--nocapture"])
            .env("QUIDDITY_HOOK_PROBE", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!stderr.contains("caught-family-marker"), "{stderr}");
        assert!(stderr.contains("uncaught-marker"), "{stderr}");
    }

    #[test]
    fn hook_probe() {
        if std::env::var_os("QUIDDITY_HOOK_PROBE").is_none() {
            return;
        }
        panic::set_hook(Box::new(|info| eprintln!("previous-hook: {info}")));
        install_hook();
        guarded::<()>(&mut Vec::new(), "test", "discover", || {
            panic!("caught-family-marker")
        });
        assert!(
            std::thread::spawn(|| panic!("uncaught-marker"))
                .join()
                .is_err()
        );
    }
}
