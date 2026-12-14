//! Revision correspondence (`docs/correspondence.md`, "Tests").
//!
//! - Invariance: every corpus part, read under each rigid motion, corresponds with its unmoved
//!   self with every feature and every face carried, each to the very feature (same defining
//!   faces) and face (same index) it is. It runs in `tests/invariance.rs`, on the same readings
//!   as recognition's invariance.
//! - Revision pairs: build123d parts revised as a designer would (`tools/make_revision_fixtures.py`,
//!   `tests/fixtures/revisions/`), each feature's class checked against the expected one, each
//!   carried feature's faces (patterns aside) checked carried onto its partner's, and every face of a whole-part
//!   motion checked carried.
//!
//! Differences are listed with verdicts in `tests/fixtures/references/correspondence.json`; the test
//! fails on an unlisted one and on a listed one that has gone.

use super::common;

use std::collections::BTreeMap;

use quiddity::correspondence::{self, Class, Correspondence, Fingerprints};
use serde_json::Value;

fn faces_of<'a>(f: &'a Fingerprints, id: &str) -> &'a [usize] {
    &f.features.iter().find(|x| x.id == id).unwrap().faces
}

fn known() -> Vec<Value> {
    let known = common::load("references/correspondence.json");
    let known = known.as_array().unwrap().clone();
    common::check_verdicts("references/correspondence.json", &known);
    known
}

/// The revision pairs: each case's expected class for named features, by the feature's
/// family and position (fixture `expected.json`, written by `tools/make_revision_fixtures.py`).
#[test]
fn revision_pairs_have_their_expected_classes() {
    let root = common::fixtures().join("revisions");
    let cases = common::load("revisions/expected.json");
    let known: Vec<(String, String)> = known()
        .iter()
        .filter(|k| k["test"] == "revisions")
        .map(|k| {
            (
                k["case"].as_str().unwrap().to_string(),
                k["check"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let mut problems = Vec::new();
    let mut seen = Vec::new();
    let mut checked = 0;
    for case in cases["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let read = |which: &str| {
            let file = case[format!("{which}_file")]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{name}.{which}.step.gz"));
            let part = quiddity::read_step_file(&root.join(file)).unwrap();
            correspondence::caller_space_recognise(&part).fingerprints
        };
        let (old, new) = (read("old"), read("new"));
        let c = correspondence::correspond(&old, &new).unwrap();
        let mut results: Vec<(String, bool, String)> = Vec::new();
        // Alignment.
        let aligned = case["aligned"].as_bool().unwrap();
        results.push((
            "aligned".into(),
            c.alignment.found == aligned,
            format!("expected aligned {aligned}, got {:?}", c.alignment),
        ));
        // Each expectation names a feature by family and nearest old (or new) position.
        for exp in case["expect"].as_array().unwrap() {
            let family = exp["family"].as_str().unwrap();
            let class = exp["class"].as_str().unwrap();
            let label = exp["label"].as_str().unwrap();
            let check = format!("{label}: {family} {class}");
            let (ok, got) = check_expectation(&old, &new, &c, exp);
            results.push((check, ok, got));
        }
        // Every other feature: carried.
        let expected_ids = expected_ids(&old, &new, case);
        for e in &c.features {
            if expected_ids.contains(&e.old) {
                continue;
            }
            results.push((
                format!("other {}: carried", e.old),
                e.class == Class::Carried,
                format!("{:?} {:?} {:?}", e.class, e.candidates, e.changes),
            ));
        }
        for id in &c.new_features {
            if !expected_ids.contains(id) {
                results.push((format!("other new {id}"), false, "unexpectedly new".into()));
            }
        }
        // Faces: each carried feature's faces carried onto its partner's faces, and with nothing
        // expected to change (a whole-part motion), every face carried and none new.
        // (A pattern's faces are its members', which are checked as features in their own right.)
        // For #134 a carried supporting feature may have an adapted, trimmed face. Check
        // those explicitly, including the partner, without weakening untouched-face checks.
        let face_expect: Vec<_> = case["face_expect"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        for exp in &face_expect {
            let f = exp["old"].as_u64().unwrap() as usize;
            let fe = &c.faces[f];
            results.push((
                format!("#134 trimmed face {f}"),
                serde_json::to_value(fe.class).unwrap() == exp["class"]
                    && serde_json::to_value(fe.new).unwrap() == exp["new"]
                    && exp["changes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .all(|k| fe.changes.contains_key(k.as_str().unwrap())),
                format!("{fe:?}"),
            ));
        }
        for e in &c.features {
            if e.class != Class::Carried || e.old.split('/').next().unwrap().ends_with("_patterns")
            {
                continue;
            }
            let theirs = faces_of(&new, e.new.as_deref().unwrap());
            for &f in faces_of(&old, &e.old) {
                if face_expect
                    .iter()
                    .any(|exp| exp["old"].as_u64() == Some(f as u64))
                {
                    continue;
                }
                let fe = &c.faces[f];
                results.push((
                    format!("faces of {}: face {f} carried", e.old),
                    fe.class == Class::Carried && fe.new.is_some_and(|n| theirs.contains(&n)),
                    format!("{:?} → {:?} {:?}", fe.class, fe.new, fe.changes),
                ));
            }
        }
        if case["expect"].as_array().unwrap().is_empty() {
            let moved: Vec<String> = c
                .faces
                .iter()
                .filter(|e| e.class != Class::Carried)
                .map(|e| format!("{} {:?}", e.old, e.class))
                .collect();
            results.push((
                "every face carried".into(),
                moved.is_empty() && c.new_faces.is_empty(),
                format!("{moved:?}, new {:?}", c.new_faces),
            ));
        }
        for (check, ok, got) in results {
            checked += 1;
            let key = (name.to_string(), check.clone());
            if known.contains(&key) {
                if ok {
                    problems.push(format!("{key:?} is listed but now holds: remove it"));
                }
                seen.push(key);
            } else if !ok {
                problems.push(format!("{name}: {check}: {got}"));
            }
        }
    }
    for key in &known {
        if !seen.contains(key) {
            problems.push(format!("{key:?} is listed but was not checked"));
        }
    }
    eprintln!("{checked} revision checks");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The feature of *family* in *f* nearest *at*.
fn nearest(f: &Fingerprints, family: &str, at: &Value) -> Option<String> {
    let at: Vec<f64> = at.as_array()?.iter().map(|x| x.as_f64().unwrap()).collect();
    f.features
        .iter()
        .filter(|x| x.family == family && x.position.is_some())
        .min_by(|a, b| {
            let d = |p: [f64; 3]| (0..3).map(|i| (p[i] - at[i]).powi(2)).sum::<f64>();
            d(a.position.unwrap()).total_cmp(&d(b.position.unwrap()))
        })
        .map(|x| x.id.clone())
}

fn expected_ids(old: &Fingerprints, new: &Fingerprints, case: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for exp in case["expect"].as_array().unwrap() {
        let family = exp["family"].as_str().unwrap();
        if let Some(id) = nearest(old, family, &exp["old_at"]) {
            out.push(id);
        }
        if let Some(id) = nearest(new, family, &exp["new_at"]) {
            out.push(id);
        }
        for at in exp["also"].as_array().into_iter().flatten() {
            if let Some(id) = nearest(old, family, at) {
                out.push(id);
            }
        }
    }
    out
}

/// Whether the correspondence gives the expectation's feature its class (and, where given, its
/// partner and changed fields).
fn check_expectation(
    old: &Fingerprints,
    new: &Fingerprints,
    c: &Correspondence,
    exp: &Value,
) -> (bool, String) {
    let family = exp["family"].as_str().unwrap();
    let class = exp["class"].as_str().unwrap();
    if class == "absent" {
        let absent = !old
            .features
            .iter()
            .chain(&new.features)
            .any(|f| f.family == family);
        return (absent, format!("{family} must be absent in both revisions"));
    }
    let new_id = nearest(new, family, &exp["new_at"]);
    if class == "new" {
        let Some(id) = new_id else {
            return (false, format!("no new {family} near {}", exp["new_at"]));
        };
        return (
            c.new_features.contains(&id),
            format!("{id} is not new: {:?}", c.new_features),
        );
    }
    let Some(id) = nearest(old, family, &exp["old_at"]) else {
        return (false, format!("no old {family} near {}", exp["old_at"]));
    };
    let e = c.features.iter().find(|e| e.old == id).unwrap();
    let got = format!(
        "{id}: {:?} → {:?} {:?} {:?}",
        e.class, e.new, e.candidates, e.changes
    );
    let class_ok = serde_json::to_value(e.class).unwrap() == class;
    let partner_ok = match class {
        "carried" | "adapted" => e.new.is_some() && e.new == new_id,
        "ambiguous" => new_id.is_none_or(|n| e.candidates.contains(&n)),
        _ => true,
    };
    let changes: BTreeMap<&str, ()> = exp["changes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|k| (k.as_str().unwrap(), ()))
        .collect();
    let changes_ok = changes.keys().all(|k| e.changes.contains_key(*k));
    (class_ok && partner_ok && changes_ok, got)
}

/// Specify #271: fingerprints stored by quiddity 0.5.5 (`fingerprint/4`, made as
/// `tests/fixtures/correspondence/README.md` says) are read by this quiddity, and the unchanged
/// part keeps every face and feature.
///
/// Its verdict is `changed`, by one size, deliberately: #670 closes the drilled void's shell
/// (faces 361–363), so its volume is now 27.0630 mm³ where 0.5.5 stored the open shell's 27.0961.
/// An independent quadrature over the analytic drill cone and bore gives 27.063152. The maintainer
/// ruled that such answers are re-checked once, with no fingerprint version bump.
#[test]
fn stored_earlier_fingerprints_of_an_unchanged_part_keep_its_faces_and_features() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let mut stored = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::GzDecoder::new(
            &include_bytes!("../fixtures/correspondence/cgb217.fingerprint4.json.gz")[..],
        ),
        &mut stored,
    )
    .unwrap();
    let old: Fingerprints = serde_json::from_str(&stored).unwrap();
    assert_eq!(old.fingerprint_version, "quiddity-rust/fingerprint/4");
    let part = quiddity::read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    let new = correspondence::recognise(&part).fingerprints;
    let c = correspondence::correspond(&old, &new).unwrap();
    assert_eq!(c.fingerprint_version, correspondence::FINGERPRINT_VERSION);
    assert_eq!(
        c.verdict,
        correspondence::Verdict::Changed,
        "{:?}",
        c.alignment
    );
    let changed: Vec<(&str, Vec<&str>)> = c
        .features
        .iter()
        .filter(|e| !e.changes.is_empty())
        .map(|e| {
            (
                e.old.as_str(),
                e.changes.keys().map(String::as_str).collect(),
            )
        })
        .collect();
    // Since #730 the 60 mm boss (faces 321, 330-342) reads as a turned step, as `quiddity
    // evidence` already gave it, and the 95 mm step above it starts 1 mm higher.
    assert_eq!(
        changed,
        [
            ("bosses/4", vec!["family"]),
            ("interior_voids/0", vec!["sizes.estimated_volume"]),
            ("turned_steps/0", vec!["sizes.length"])
        ]
    );
    assert_eq!(
        c.face_map(),
        (0..old.faces.len()).map(Some).collect::<Vec<_>>()
    );
}

/// A turned part compared with itself is unchanged under the identity (#503 review): the anchors
/// lie on its axis, so the turn about it is free until it is resolved, and a hypothesis turned
/// half way round must not lose to the end-for-end flip as equally far from the identity.
#[test]
fn a_turned_part_compared_with_itself_is_unchanged() {
    let part = quiddity::read_step_file(&common::fixtures().join("specify/bearing-lm10uu.step.gz"))
        .unwrap();
    let prints = correspondence::recognise(&part).fingerprints;
    let c = correspondence::correspond(&prints, &prints).unwrap();
    assert_eq!(
        c.verdict,
        correspondence::Verdict::Unchanged,
        "{:?}",
        c.alignment
    );
    for i in 0..3 {
        for j in 0..3 {
            let identity = if i == j { 1.0 } else { 0.0 };
            assert!(
                (c.alignment.rotation[i][j] - identity).abs() < 1e-9,
                "{:?}",
                c.alignment
            );
        }
    }
    assert_eq!(
        c.face_map(),
        (0..prints.faces.len()).map(Some).collect::<Vec<_>>()
    );
}

/// Of a symmetric part's twins, equally near the identity, the one keeping the files' face
/// numbers is taken (#503): `prismatic_rot_y90` is `prismatic` turned +90° about Y, and the
/// −90° turn that fits as well must not be taken and renumber its faces.
#[test]
fn a_tie_between_twins_keeps_the_face_numbers() {
    let prints = |name: &str| {
        let part = quiddity::read_step_file(&common::fixtures().join(name)).unwrap();
        correspondence::recognise(&part).fingerprints
    };
    let (old, new) = (prints("prismatic.step"), prints("prismatic_rot_y90.step"));
    let c = correspondence::correspond(&old, &new).unwrap();
    assert_eq!(
        c.face_map(),
        (0..old.faces.len()).map(Some).collect::<Vec<_>>(),
        "{:?}",
        c.alignment
    );
}

/// quiddity 0.5.4 recognised blends where 0.5.5 and later recognise fillets: each stored blend
/// is paired with its fillet across families, as an adapted feature with a `family` change.
#[test]
fn string_post_blends_of_0_5_4_map_to_fillets() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let mut stored = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::GzDecoder::new(
            &include_bytes!("../fixtures/correspondence/string_post.fingerprint4.json.gz")[..],
        ),
        &mut stored,
    )
    .unwrap();
    let old: Fingerprints = serde_json::from_str(&stored).unwrap();
    let part = quiddity::read_step_file(&dir.join("gramel/string_post.step")).unwrap();
    let new = correspondence::recognise(&part).fingerprints;
    let c = correspondence::correspond(&old, &new).unwrap();
    assert_eq!(c.verdict, correspondence::Verdict::Changed);
    let map = c.feature_map();
    let blends: Vec<_> = old
        .features
        .iter()
        .filter(|f| f.family == "blends")
        .collect();
    assert!(!blends.is_empty());
    for blend in blends {
        let target = map
            .get(&blend.id)
            .unwrap_or_else(|| panic!("{} unmapped: {:?}", blend.id, c.features));
        let fillet = new.features.iter().find(|f| &f.id == target).unwrap();
        assert_eq!(fillet.family, "fillets", "{} -> {target}", blend.id);
        let entry = c.features.iter().find(|e| e.old == blend.id).unwrap();
        assert_eq!(entry.class, Class::Adapted);
        assert_eq!(entry.changes["family"].old, "blends");
        assert_eq!(entry.changes["family"].new, "fillets");
        assert!(!c.new_features.contains(target));
    }
}

/// An edge maps through the face map to the edge between the mapped faces, with its convexity;
/// the edges of a removed hole's faces have no counterpart.
#[test]
fn edges_follow_the_face_map() {
    let root = common::fixtures().join("revisions");
    let read = |which: &str| {
        let part =
            quiddity::read_step_file(&root.join(format!("hole_removed.{which}.step.gz"))).unwrap();
        correspondence::caller_space_recognise(&part).fingerprints
    };
    let (old, new) = (read("old"), read("new"));
    let c = correspondence::correspond(&old, &new).unwrap();
    let map = c.face_map();
    let pairs: usize = old.faces.iter().map(|x| x.neighbours.len()).sum::<usize>() / 2;
    let edge_map = c.edge_map(&old);
    // Every old adjacency is either mapped or listed with its reason, never both.
    assert_eq!(edge_map.len() + c.edges.len(), pairs);
    for e in &c.edges {
        assert!(!edge_map.contains_key(&e.old));
        assert_ne!(e.fate, correspondence::EdgeFate::Mapped);
        assert!(e.new.is_none());
        if e.fate == correspondence::EdgeFate::FaceUnmapped {
            assert!(e.old.iter().any(|&g| map[g].is_none()));
        }
    }
    for (&[a, b], &[x, y]) in &edge_map {
        assert_eq!(
            [x, y],
            [
                map[a].unwrap().min(map[b].unwrap()),
                map[a].unwrap().max(map[b].unwrap())
            ]
        );
        let label = |f: &Fingerprints, p: usize, q: usize| {
            f.faces[p]
                .neighbours
                .iter()
                .find(|(g, _)| *g == q)
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(label(&old, a, b), label(&new, x, y));
    }
    assert!(
        !edge_map.is_empty() && !c.edges.is_empty(),
        "{} mapped, {} unmapped",
        edge_map.len(),
        c.edges.len()
    );
}

/// A feature's persisted key is its family and its faces, in Specify's `family:i.j.k` form.
#[test]
fn face_key_is_the_persisted_feature_id() {
    let part = quiddity::read_step_file(&common::fixtures().join("filleted_plate_with_holes.step"))
        .unwrap();
    for feature in correspondence::recognise(&part).fingerprints.features {
        let faces: Vec<String> = feature.faces.iter().map(ToString::to_string).collect();
        assert_eq!(
            feature.face_key(),
            format!("{}:{}", feature.family, faces.join("."))
        );
    }
}

/// A shaft with a chamfer on each end is its own mirror. Unmoved it is unchanged; turned, `correspond`
/// says symmetric and gives the map with the two ends swapped, as well as the one it chose.
#[test]
fn a_shaft_with_alike_chamfers_is_symmetric_with_an_end_swap_alternative() {
    let part = quiddity::read_step_file(&common::fixtures().join("bar_chamfered.step.gz")).unwrap();
    let f = correspondence::recognise(&part).fingerprints;
    // Unmoved, every face is still where it was: unchanged, though the end swap fits as well.
    let c = correspondence::correspond(&f, &f).unwrap();
    assert_eq!(
        c.verdict,
        correspondence::Verdict::Unchanged,
        "{:?}",
        c.alignment
    );
    assert!(!c.alternatives.is_empty());
    // Turned a quarter revolution about an axis across the bar: both the turn and the turn
    // followed by the end swap fit, neither keeps the faces in place, so which end is which is a
    // choice.
    let a = f
        .features
        .iter()
        .find(|x| x.family == "chamfers")
        .and_then(|x| x.axis)
        .unwrap();
    let k = if a[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let p = [
        a[1] * k[2] - a[2] * k[1],
        a[2] * k[0] - a[0] * k[2],
        a[0] * k[1] - a[1] * k[0],
    ];
    let n = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    let p = p.map(|x| x / n);
    // A quarter turn about p: R = p p^T + [p]x.
    let r = |i: usize, j: usize| {
        let cross = [[0.0, -p[2], p[1]], [p[2], 0.0, -p[0]], [-p[1], p[0], 0.0]];
        p[i] * p[j] + cross[i][j]
    };
    let turned = part
        .transformed(&[
            [r(0, 0), r(0, 1), r(0, 2), 0.0],
            [r(1, 0), r(1, 1), r(1, 2), 0.0],
            [r(2, 0), r(2, 1), r(2, 2), 0.0],
        ])
        .unwrap();
    let g = correspondence::recognise(&turned).fingerprints;
    let c = correspondence::correspond(&f, &g).unwrap();
    assert_eq!(
        c.verdict,
        correspondence::Verdict::Symmetric,
        "{:?}",
        c.alignment
    );
    let ends: Vec<usize> = f
        .features
        .iter()
        .filter(|x| x.family == "chamfers")
        .map(|x| x.faces[0])
        .collect();
    assert_eq!(ends.len(), 2);
    let swapped = c
        .alternatives
        .iter()
        .any(|map| map[ends[0]] == Some(ends[1]) && map[ends[1]] == Some(ends[0]));
    assert!(swapped, "{:?}", c.alternatives);
    assert_eq!(c.face_map()[ends[0]], Some(ends[0]));
    // Turned a half revolution across the bar (saved flipped end for end): it fills the same
    // space, so the motion that fits best moves nothing, but each face now holds the other end's
    // number. Which end is which is a choice: symmetric, not unchanged (Specify's flipped
    // face_grooves, where a flatness on one end was carried to the other).
    let h = |i: usize, j: usize| 2.0 * p[i] * p[j] - f64::from(u8::from(i == j));
    let flipped = part
        .transformed(&[
            [h(0, 0), h(0, 1), h(0, 2), 0.0],
            [h(1, 0), h(1, 1), h(1, 2), 0.0],
            [h(2, 0), h(2, 1), h(2, 2), 0.0],
        ])
        .unwrap();
    let g = correspondence::recognise(&flipped).fingerprints;
    let c = correspondence::correspond(&f, &g).unwrap();
    assert_eq!(
        c.verdict,
        correspondence::Verdict::Symmetric,
        "{:?} {:?}",
        c.alignment,
        c.face_map()
    );
    let maps: Vec<Vec<Option<usize>>> = std::iter::once(c.face_map())
        .chain(c.alternatives.iter().cloned())
        .collect();
    assert!(maps.iter().any(|m| m[ends[0]] == Some(ends[0])), "{maps:?}");
    assert!(maps.iter().any(|m| m[ends[0]] == Some(ends[1])), "{maps:?}");
}

/// The cross-version tolerance covers measured face values only: a hole moved 0.3 mm is a
/// change even when the old side is an earlier version.
#[test]
fn a_moved_hole_is_changed_across_versions() {
    let part = quiddity::read_step_file(&common::fixtures().join("filleted_plate_with_holes.step"))
        .unwrap();
    let new = correspondence::recognise(&part).fingerprints;
    let mut old = new.clone();
    old.fingerprint_version = "quiddity-rust/fingerprint/4".into();
    assert_ne!(
        correspondence::correspond(&old, &new).unwrap().verdict,
        correspondence::Verdict::Changed
    );
    let hole = old
        .features
        .iter_mut()
        .find(|f| f.family == "holes")
        .unwrap();
    hole.position.as_mut().unwrap()[0] += 0.3;
    let c = correspondence::correspond(&old, &new).unwrap();
    assert_eq!(c.verdict, correspondence::Verdict::Changed);
}

/// Two sets of the same format measured by different quiddities compare measured face values at
/// the cross-version tolerance; the same measurement difference from one producer is a change.
#[test]
fn producers_that_differ_get_the_cross_version_tolerance() {
    let part = quiddity::read_step_file(&common::fixtures().join("filleted_plate_with_holes.step"))
        .unwrap();
    let new = correspondence::recognise(&part).fingerprints;
    assert!(new.producer.as_deref().unwrap().starts_with("quiddity "));
    let mut old = new.clone();
    let face = old.faces.iter_mut().find(|f| f.area.is_some()).unwrap();
    *face.area.as_mut().unwrap() *= 1.015;
    let verdict = |old: &correspondence::Fingerprints, new: &correspondence::Fingerprints| {
        correspondence::correspond(old, new).unwrap().verdict
    };
    // Equal producers: a changed measurement is a change.
    assert_eq!(verdict(&old, &new), correspondence::Verdict::Changed);
    // Different producers, or one missing: tolerated.
    old.producer = Some("quiddity 0.5.5".into());
    assert_ne!(verdict(&old, &new), correspondence::Verdict::Changed);
    old.producer = None;
    assert_ne!(verdict(&old, &new), correspondence::Verdict::Changed);
    // Both missing, same version: strict again.
    let mut bare = new.clone();
    bare.producer = None;
    assert_eq!(verdict(&old, &bare), correspondence::Verdict::Changed);
}

/// A turned part with no symmetry beyond its free turn is unchanged, not symmetric.
#[test]
fn a_stepped_shaft_against_itself_is_unchanged() {
    let part =
        quiddity::read_step_file(&common::fixtures().join("filleted_stepped_shaft.step")).unwrap();
    let f = correspondence::recognise(&part).fingerprints;
    let c = correspondence::correspond(&f, &f).unwrap();
    assert_eq!(c.verdict, correspondence::Verdict::Unchanged);
    assert!(c.alternatives.is_empty());
}

/// A part compared with itself is unchanged, every face carried to itself, even where two faces
/// lie 0.1 µm apart (closer than the margin tells): on a solid, which aligns, and on open shells,
/// which do not.
#[test]
fn a_part_with_near_coincident_faces_against_itself_is_unchanged() {
    for name in ["blend_r5.step", "open_shell.step"] {
        let part = quiddity::read_step_file(&common::fixtures().join(name)).unwrap();
        let mut f = correspondence::recognise(&part).fingerprints;
        // A twin of a plane, 1e-4 mm off along its normal, with the same neighbours.
        let plane = f.faces.iter().find(|x| x.surface == "plane").unwrap();
        let mut twin = plane.clone();
        let n = twin.axis.unwrap();
        let shift = |p: [f64; 3]| [0, 1, 2].map(|i| p[i] + 1e-4 * n[i]);
        twin.index = f.faces.len();
        twin.centroid = shift(twin.centroid);
        twin.support = twin.support.map(shift);
        f.faces.push(twin);
        let c = correspondence::correspond(&f, &f).unwrap();
        assert_eq!(c.verdict, correspondence::Verdict::Unchanged, "{name}");
        assert!(c.questions.is_empty(), "{name}: {:?}", c.questions);
        for e in &c.faces {
            assert_eq!((e.class, e.new), (Class::Carried, Some(e.old)), "{name}");
        }
    }
}

/// The fingerprints of a revision pair's two files, *old* and *new*, under *dir* of the fixtures.
fn revisions(dir: &str, old: &str, new: &str) -> (Fingerprints, Fingerprints) {
    let read = |name: &str| {
        let part = quiddity::read_step_file(&common::fixtures().join(dir).join(name)).unwrap();
        correspondence::recognise(&part).fingerprints
    };
    (read(old), read(new))
}

/// The entry of old feature *id*.
fn feature_entry<'a>(c: &'a Correspondence, id: &str) -> &'a correspondence::Entry<String> {
    c.features.iter().find(|e| e.old == id).unwrap()
}

/// Specify's `a_moved_hole_s_requirements_are_flagged_for_checking` and
/// `a_hole_cut_in_a_pocket_floor_does_not_move_the_pocket`, at the level of facts: a hole moved
/// X −15 moved, and the plate's top, whose centroid the hole's move shifts, did not; a Ø0.5 hole
/// cut through a pocket's floor moves no face of the pocket; and a flat slid 3 mm along a shaft,
/// within its unmoved plane, moved (Specify's `real_flat_moves_alongside_a_chamfer_still_report`).
#[test]
fn moved_is_told_from_exact_surfaces() {
    let (old, new) = revisions(
        "revisions",
        "hole_moved.old.step.gz",
        "hole_moved.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    let moved: Vec<&str> = c
        .features
        .iter()
        .filter(|e| e.moved == Some(true))
        .map(|e| e.old.as_str())
        .collect();
    let hole = feature_entry(&c, "holes/2");
    assert!(hole.changes.contains_key("position"), "{hole:?}");
    assert_eq!(moved, ["holes/2"], "{:?}", c.features);
    let top = feature_entry(&c, "risers/0");
    assert!(top.changes.contains_key("position"), "{top:?}");
    assert_eq!(top.moved, Some(false));

    let (old, new) = revisions(
        "correspondence",
        "pocket_pin.old.step.gz",
        "pocket_pin.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    assert!(
        c.features
            .iter()
            .filter(|e| matches!(e.class, Class::Carried | Class::Adapted))
            .all(|e| e.moved == Some(false)),
        "{:?}",
        c.features
    );
    assert!(c.new_features.iter().any(|id| id.starts_with("holes/")));

    let (old, new) = revisions(
        "correspondence",
        "flat_translated.old.step.gz",
        "flat_translated.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    let flat = feature_entry(&c, "flats/0");
    assert_eq!(flat.moved, Some(true), "{flat:?}");
    let face = old
        .features
        .iter()
        .find(|f| f.id == "flats/0")
        .unwrap()
        .faces[0];
    assert_eq!(c.faces[face].moved, Some(true));
}

/// #514: the gramil shaft shortened 2 mm at its far end. The motion matching the far end keeps
/// 14 of 28 anchors, the file's placement (the near, cutter end) 13: about as well, so the
/// revisions are compared as they lie in their files. No whole-part motion; the far end's plate
/// and slot moved X −2, and the cutter end's hole, channel and section recess did not.
#[test]
fn a_shaft_shortened_at_its_far_end_is_read_in_its_files_placement() {
    let (old, new) = revisions(
        "revisions",
        "gramil_shaft.old.step.gz",
        "gramil_shaft.shorter.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    let a = &c.alignment;
    assert!(a.found, "{a:?}");
    assert!(a.translation.iter().all(|t| t.abs() < 1e-9), "{a:?}");
    for i in 0..3 {
        for j in 0..3 {
            let want = if i == j { 1.0 } else { 0.0 };
            assert!((a.rotation[i][j] - want).abs() < 1e-9, "{a:?}");
        }
    }
    for id in ["plates/0", "slots/0"] {
        let e = feature_entry(&c, id);
        assert_eq!(e.moved, Some(true), "{e:?}");
        let p = &e.changes["position"];
        let dx = p.new[0].as_f64().unwrap() - p.old[0].as_f64().unwrap();
        assert!((dx + 2.0).abs() < 1e-6, "{e:?}");
    }
    for id in ["holes/0", "channels/0", "section_recesses/0"] {
        let e = feature_entry(&c, id);
        assert_eq!(e.class, Class::Carried, "{e:?}");
        assert_eq!(e.moved, Some(false), "{e:?}");
    }
}

/// Specify's `small_and_unaligned_moves_are_reported` (pocket_moved), at the level of facts: a
/// plate with only two anchor holes finds no alignment, so its pocket, moved 3 mm in X, is
/// carried, but its faces moved in the parts' own frames, and `unaligned_position` says where it
/// was and is.
#[test]
fn an_unaligned_moved_feature_tells_its_position() {
    let (old, new) = revisions(
        "correspondence",
        "pocket_moved.old.step.gz",
        "pocket_moved.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    assert!(!c.alignment.found);
    let pocket = c
        .features
        .iter()
        .find(|e| e.moved == Some(true))
        .unwrap_or_else(|| panic!("{:?}", c.features));
    assert_eq!(pocket.class, Class::Carried, "{pocket:?}");
    let p = pocket.unaligned_position.as_ref().unwrap();
    let x = |v: &Value| v[0].as_f64().unwrap();
    assert!((x(&p.new) - x(&p.old) - 3.0).abs() < 1e-6, "{p:?}");
    assert!(
        c.features
            .iter()
            .filter(|e| e.moved != Some(true))
            .all(|e| e.unaligned_position.is_none()),
        "{:?}",
        c.features
    );
}

/// A face that kept its surface is `trimmed`: the pocket's floor, into which pocket_pin cuts a
/// Ø0.5 hole, is adapted (its area and edges changed) on the same plane, and the plate's top,
/// unmoved, is trimmed where no alignment was found; pocket_moved's pocket walls across X, which
/// moved off their planes, are not.
#[test]
fn a_face_that_kept_its_surface_is_trimmed() {
    let (old, new) = revisions(
        "correspondence",
        "pocket_pin.old.step.gz",
        "pocket_pin.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    let adapted: Vec<_> = c
        .faces
        .iter()
        .filter(|e| e.class == Class::Adapted)
        .collect();
    assert!(!adapted.is_empty());
    assert!(adapted.iter().all(|e| e.trimmed), "{adapted:?}");
    assert!(
        c.faces
            .iter()
            .all(|e| e.class == Class::Adapted || !e.trimmed)
    );

    let (old, new) = revisions(
        "correspondence",
        "pocket_moved.old.step.gz",
        "pocket_moved.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    let moved: Vec<_> = c.faces.iter().filter(|e| e.moved == Some(true)).collect();
    assert!(!moved.is_empty());
    for e in &moved {
        let (was, now) = (&old.faces[e.old], &new.faces[e.new.unwrap()]);
        let off = (now.centroid[0] - was.centroid[0]).abs();
        // A wall across X moved off its plane; the floor and walls along X slid within theirs.
        let across_x = was.normal.is_some_and(|n| n[0].abs() > 0.99);
        assert_eq!(e.trimmed, !across_x, "{e:?} moved {off}");
    }
    let unmoved: Vec<_> = c.faces.iter().filter(|e| e.moved == Some(false)).collect();
    assert!(unmoved.iter().all(|e| e.trimmed), "{unmoved:?}");
}

/// A moved face says how its surface moved: pocket_moved's pocket walls across X, moved 3 mm
/// in X where no alignment was found, are offset 3 mm along their normals and untilted; the
/// hole of hole_moved, moved X −15, has its axis moved 15 mm sideways.
#[test]
fn a_moved_face_tells_how_its_surface_moved() {
    let (old, new) = revisions(
        "correspondence",
        "pocket_moved.old.step.gz",
        "pocket_moved.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    let walls: Vec<_> = c
        .faces
        .iter()
        .filter(|e| {
            e.moved == Some(true) && old.faces[e.old].normal.is_some_and(|n| n[0].abs() > 0.99)
        })
        .collect();
    assert_eq!(walls.len(), 2, "{:?}", c.faces);
    for e in walls {
        let n = old.faces[e.old].normal.unwrap()[0];
        assert!((e.offset.unwrap() - 3.0 * n).abs() < 1e-6, "{e:?}");
        assert_eq!((e.tilt, e.axis_move), (None, None), "{e:?}");
    }
    assert!(
        c.faces
            .iter()
            .filter(|e| e.trimmed)
            .all(|e| e.offset.is_none())
    );

    // The new revision read turned 90° about Z and moved: the move is told in its frame, where
    // the old X −15 is Y −15.
    let (old, _) = revisions(
        "revisions",
        "hole_moved.old.step.gz",
        "hole_moved.new.step.gz",
    );
    let path = common::fixtures().join("revisions/hole_moved.new.step.gz");
    let at = [
        [0.0, -1.0, 0.0, 123.456],
        [1.0, 0.0, 0.0, -78.9],
        [0.0, 0.0, 1.0, 41.3],
    ];
    let placed = quiddity::kernel::step::read_step_file_placed(&path, &at).unwrap();
    let new = correspondence::recognise(&placed).fingerprints;
    let c = correspondence::correspond(&old, &new).unwrap();
    assert!(c.alignment.found, "{:?}", c.alignment);
    let hole = old.features.iter().find(|f| f.id == "holes/2").unwrap();
    let wall = hole
        .faces
        .iter()
        .map(|&i| &c.faces[i])
        .find(|e| old.faces[e.old].surface == "cylinder")
        .unwrap();
    let m = wall.axis_move.unwrap_or_else(|| panic!("{wall:?}"));
    assert!(m[0].abs() < 1e-6 && (m[1] + 15.0).abs() < 1e-6, "{wall:?}");
    assert_eq!(wall.tilt, None);
}

/// Specify's `a_symmetric_tie_is_matched_in_the_file_s_frame_and_said`,
/// `a_part_without_symmetry_has_no_tie` and `a_turned_part_has_not_changed`, at the level of
/// facts. A plate symmetric about its centre whose hole at (70, 30) moved to (75, 30): matched
/// in the file's frame, which fits it onto itself, with a 180° turn about Z (through the plate's
/// centre) fitting as well. A plate without symmetry has no other motion. The whole plate turned
/// and moved is unchanged, but moved: the motion does not fit it onto itself.
#[test]
fn alternative_motions_and_self_fit() {
    let (old, new) = revisions(
        "correspondence",
        "symmetric_tie.old.step.gz",
        "symmetric_tie.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    let a = &c.alignment;
    assert!(a.found && a.symmetric && !a.axisymmetric, "{a:?}");
    let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
    let identity = |r: &[[f64; 3]; 3]| {
        (0..3).all(|i| (0..3).all(|j| near(r[i][j], f64::from(u8::from(i == j)))))
    };
    assert!(identity(&a.rotation) && a.translation.iter().all(|&t| near(t, 0.0)));
    assert_eq!(c.self_fit, Some(true));
    let half_z = a.alternative_motions.iter().find(|m| {
        (0..3).all(|i| {
            (0..3).all(|j| {
                let want = if i != j {
                    0.0
                } else if i == 2 {
                    1.0
                } else {
                    -1.0
                };
                near(m.r[i][j], want)
            })
        })
    });
    let half_z = half_z.unwrap_or_else(|| panic!("{:?}", a.alternative_motions));
    // About the plate's centre, (50, 30).
    assert!(near(half_z.point([50.0, 30.0, 0.0])[0], 50.0), "{half_z:?}");
    assert!(near(half_z.point([50.0, 30.0, 0.0])[1], 30.0), "{half_z:?}");

    let (old, new) = revisions(
        "revisions",
        "hole_moved.old.step.gz",
        "hole_moved.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    assert!(!c.alignment.symmetric);
    assert!(c.alignment.alternative_motions.is_empty());
    assert_eq!(c.self_fit, Some(true));

    let (old, new) = revisions(
        "revisions",
        "whole_part_moved.old.step.gz",
        "whole_part_moved.new.step.gz",
    );
    let c = correspondence::correspond(&old, &new).unwrap();
    assert_eq!(c.verdict, correspondence::Verdict::Unchanged);
    assert!(c.alignment.alternative_motions.is_empty());
    assert_eq!(c.self_fit, Some(false));
}

/// Specify's `pocket_section_fold_requires_exact_walls_and_one_adjacent_planar_floor`, at the
/// level of facts: the complex plate's pocket and its section recess are one feature, the
/// recess's faces the pocket's walls and the pocket's one more face a planar floor meeting every
/// wall. Another family, a missing wall, the floor in both, or a floor that is not a plane or
/// misses a wall is no twin.
#[test]
fn a_pocket_and_its_section_recess_are_twins() {
    let part =
        quiddity::read_step_file(&common::fixtures().join("correspondence/complex.old.step.gz"))
            .unwrap();
    let f = correspondence::recognise(&part).fingerprints;
    let twins = f.twins();
    assert_eq!(twins.len(), 1, "{twins:?}");
    let [pocket, section] = twins[0].clone();
    let index = |id: &str| f.features.iter().position(|x| x.id == id).unwrap();
    let (p, s) = (index(&pocket), index(&section));
    assert!(f.features[p].family.ends_with("pockets"));
    assert_eq!(f.features[s].family, "section_recesses");
    let floor = *f.features[p]
        .faces
        .iter()
        .find(|i| !f.features[s].faces.contains(i))
        .unwrap();
    let not_twins = |change: &dyn Fn(&mut Fingerprints)| {
        let mut g = f.clone();
        change(&mut g);
        g.twins().is_empty()
    };
    assert!(not_twins(&|g| g.features[s].family = "slots".into()));
    assert!(not_twins(&|g| {
        g.features[s].faces.pop();
    }));
    assert!(not_twins(&|g| g.features[s].faces.push(floor)));
    assert!(not_twins(&|g| g.faces[floor].surface = "cylinder".into()));
    let wall = f.features[s].faces[0];
    assert!(not_twins(&|g| g.faces[floor]
        .neighbours
        .retain(|(n, _)| *n != wall)));
}

/// Specify's `a_pattern_laid_out_again_is_one_pattern_become_another`,
/// `small_holes_on_a_large_part_only_fold_in_the_same_place` and
/// `distant_small_patterns_on_a_large_part_do_not_fold`, at the level of facts, with
/// `a_hole_that_became_another_kind_of_hole_reads_as_that`'s counterbored holes. 4 holes on a Ø60
/// circle laid out again as 5 on Ø48 about the same centre are one pattern replaced by another;
/// each through hole counterbored is replaced by its counterbored hole on the same axis. On a
/// metre-scale part a counterbored hole 10 mm across from the old one is not in its place, nor
/// is a pattern centred 10 mm away; one whose faces' centre moved along the axis is.
#[test]
fn replacements_are_on_the_same_axis_line() {
    let read = |name: &str| {
        let part = quiddity::read_step_file(&common::fixtures().join("correspondence").join(name))
            .unwrap();
        correspondence::recognise(&part).fingerprints
    };
    let old = read("complex.old.step.gz");
    let pairs = |old: &Fingerprints, new: &Fingerprints| -> Vec<(String, String)> {
        correspondence::correspond(old, new)
            .unwrap()
            .replacements
            .iter()
            .map(|r| (r.old.clone(), r.new.clone()))
            .collect()
    };
    let pattern = read("complex_pattern.new.step.gz");
    assert_eq!(
        pairs(&old, &pattern),
        [("hole_patterns/0".to_string(), "hole_patterns/0".to_string())]
    );
    let bored = read("complex_counterbore.new.step.gz");
    let got = pairs(&old, &bored);
    assert_eq!(got.len(), 4, "{got:?}");
    for (a, b) in &got {
        let (a, b) = (
            old.features.iter().find(|f| &f.id == a).unwrap(),
            bored.features.iter().find(|f| &f.id == b).unwrap(),
        );
        assert_eq!((a.family.as_str(), b.family.as_str()), ("holes", "holes"));
        assert_ne!(a.traits, b.traits, "another kind of hole");
        let (p, q) = (a.position.unwrap(), b.position.unwrap());
        assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 1e-6, "{p:?} {q:?}");
    }
    // A metre-scale part: the tolerance is the scale's, not the holes'.
    let large = |f: &Fingerprints| {
        let mut f = f.clone();
        f.scale = 1000.0;
        f
    };
    let (old, bored, pattern) = (large(&old), large(&bored), large(&pattern));
    assert_eq!(pairs(&old, &bored).len(), 4);
    let (moved, (_, first)) = {
        let mut b = bored.clone();
        let first = got[0].1.clone();
        let hole = b.features.iter_mut().find(|f| f.id == first).unwrap();
        hole.position.as_mut().unwrap()[0] += 10.0;
        (b, got[0].clone())
    };
    let left = pairs(&old, &moved);
    assert_eq!(left.len(), 3, "{left:?}");
    assert!(left.iter().all(|(_, b)| *b != first));
    let mut along = bored.clone();
    let hole = along.features.iter_mut().find(|f| f.id == first).unwrap();
    hole.position.as_mut().unwrap()[2] += 3.0;
    assert_eq!(pairs(&old, &along).len(), 4);
    let mut far = pattern.clone();
    let p = far
        .features
        .iter_mut()
        .find(|f| f.family == "hole_patterns")
        .unwrap();
    p.position.as_mut().unwrap()[0] += 10.0;
    assert!(pairs(&old, &far).is_empty());
}

/// Specify's `chamfer_continuation_requires_carried_faces_matching_sizes_and_tangent_fillet_connections`,
/// `what_a_feature_borders_is_not_a_change_to_it`,
/// `an_end_chamfer_is_one_change_despite_trimmed_recognition_records` and
/// `chamfer_trimming_is_compared_after_the_whole_part_moves`, at the level of facts. Filleting the
/// complex plate's corners carries its two chamfers round the fillets on six new chamfer faces;
/// without the fillets' borders, or at another size, a chamfer face is no continuation. The
/// gramil shaft's new 1.5 × 45° end chamfer only trimmed the end plane and the flat beside it,
/// also when the whole new part moved; a flat moved off its plane is not trimmed.
#[test]
fn chamfers_continue_round_fillets_and_trim_their_neighbours() {
    let read = |name: &str| {
        let part = quiddity::read_step_file(&common::fixtures().join("correspondence").join(name))
            .unwrap();
        correspondence::recognise(&part).fingerprints
    };
    let old = read("complex.old.step.gz");
    let new = read("complex_fillet_all.new.step.gz");
    let c = correspondence::correspond(&old, &new).unwrap();
    assert_eq!(c.continuations.len(), 2, "{:?}", c.continuations);
    let faces_of = |id: &String| -> Vec<usize> {
        new.features
            .iter()
            .find(|f| &f.id == id)
            .unwrap()
            .faces
            .clone()
    };
    let mut faces: Vec<usize> = c
        .continuations
        .iter()
        .flat_map(|k| std::iter::once(&k.anchor).chain(&k.extensions))
        .flat_map(faces_of)
        .collect();
    faces.sort_unstable();
    faces.dedup();
    assert_eq!(faces, [2, 5, 7, 18, 19, 20, 21, 22]);
    let olds: Vec<&str> = c.continuations.iter().map(|k| k.old.as_str()).collect();
    assert_eq!(olds, ["chamfers/0", "chamfers/1"]);
    let other = c.continuations[0].extensions[0].clone();
    // Without the fillets' borders, no chamfer face continues the old ones.
    let fillets: Vec<usize> = new
        .features
        .iter()
        .filter(|f| f.family == "fillets")
        .flat_map(|f| f.faces.clone())
        .collect();
    let mut cut = new.clone();
    for f in &mut cut.faces {
        f.neighbours.retain(|(g, _)| !fillets.contains(g));
    }
    let c = correspondence::correspond(&old, &cut).unwrap();
    assert!(c.continuations.is_empty(), "{:?}", c.continuations);
    // A bevel of another size is not part of it.
    let mut resized = new.clone();
    let bevel = resized.features.iter_mut().find(|f| f.id == other).unwrap();
    *bevel.sizes.get_mut("leg1").unwrap() = 2.0;
    let c = correspondence::correspond(&old, &resized).unwrap();
    assert!(
        c.continuations
            .iter()
            .all(|k| !k.extensions.contains(&other)),
        "{:?}",
        c.continuations
    );

    let shaft = |name: &str| {
        quiddity::read_step_file(&common::fixtures().join("revisions").join(name)).unwrap()
    };
    let (was, now) = (
        shaft("gramil_shaft.old.step.gz"),
        shaft("gramil_shaft.new.step.gz"),
    );
    let trims = |was: &quiddity::kernel::brep::Part, now: &quiddity::kernel::brep::Part| {
        let (f, g) = (
            correspondence::recognise(was).fingerprints,
            correspondence::recognise(now).fingerprints,
        );
        let c = correspondence::correspond(&f, &g).unwrap();
        (f, correspondence::end_chamfer_trims(was, now, &g, &c))
    };
    let (f, t) = trims(&was, &now);
    assert_eq!(t.len(), 1, "{t:?}");
    let trimmed: Vec<usize> = t[0].trimmed.iter().map(|[i, _]| *i).collect();
    let flat = &f.features.iter().find(|x| x.id == "flats/1").unwrap().faces;
    assert!(flat.iter().all(|i| trimmed.contains(i)), "{t:?}");
    assert!(trimmed.contains(&1), "the end plane: {t:?}");
    let moved = now
        .transformed(&[[0., -1., 0., 10.], [1., 0., 0., -8.], [0., 0., 1., 3.]])
        .unwrap();
    let (_, u) = trims(&was, &moved);
    assert_eq!(u.len(), 1, "{u:?}");
    assert_eq!(u[0].trimmed, t[0].trimmed);
    let (f, v) = trims(&was, &shaft("gramil_shaft.flat_moved.step.gz"));
    let deeper = &f.features.iter().find(|x| x.id == "flats/0").unwrap().faces;
    assert!(
        v.iter()
            .all(|t| t.trimmed.iter().all(|[i, _]| !deeper.contains(i))),
        "{v:?}"
    );
}

/// A turned part with one off-axis hole, resized: every anchor left lies on the axis, so the
/// anchors leave the turn about it free, but the hole makes the part no body of revolution, so
/// (#466) the alignment is not axisymmetric and the turn nearest the identity (none) is taken.
/// The hole resized in place has not moved and the part fits itself, a hole moved away from the
/// axis has moved, and a hole made another kind in place is replaced by it.
#[test]
fn a_turned_part_is_compared_about_its_axis() {
    let part =
        quiddity::read_step_file(&common::fixtures().join("filleted_stepped_shaft.step")).unwrap();
    let base = serde_json::to_value(correspondence::recognise(&part).fingerprints).unwrap();
    // A Ø2r × 6 blind axial hole at (x, 0) in the end face 8 (z = 70), as recorded counterbored
    // Ø8 × 2 and through, with a counterbore's neighbourhood, when *bored*.
    let with_hole =
        |r: f64, x: f64, bored: bool| -> Fingerprints {
            let mut f = base.clone();
            let pi = std::f64::consts::PI;
            let end = &mut f["faces"][8];
            end["neighbours"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!([9, "concave"]));
            end["adjacency"]
                .as_array_mut()
                .unwrap()
                .push("cylinder:concave".into());
            let area = end["area"].as_f64().unwrap() - pi * r * r;
            end["area"] = area.into();
            f["faces"].as_array_mut().unwrap().push(serde_json::json!({
                "index": 9, "surface": "cylinder", "parameters": {"radius": r},
                "axis": [0.0, 0.0, 1.0], "support": [x, 0.0, 70.0], "area": 2.0 * pi * r * 6.0,
                "centroid": [x, 0.0, 67.0], "normal": null,
                "neighbours": [[8, "concave"]], "adjacency": ["plane:concave"],
            }));
            f["features"].as_array_mut().unwrap().push(serde_json::json!({
            "id": "holes/0", "family": "holes",
            "traits": {"bottom": "flat", "cbore": "none", "csink": "none", "spotface": "none"},
            "sizes": {"depth": 6.0, "diameter": 2.0 * r}, "axis": [0.0, 0.0, -1.0],
            "position": [x, 0.0, 67.0], "faces": [9],
            "neighbourhood": ["cylinder>in:plane:concave"],
        }));
            if bored {
                let hole = f["features"].as_array_mut().unwrap().last_mut().unwrap();
                hole["traits"]["cbore"] = "present".into();
                hole["traits"]["bottom"] = "through".into();
                hole["sizes"]["cbore.diameter"] = 8.0.into();
                hole["sizes"]["cbore.depth"] = 2.0.into();
                hole["neighbourhood"] = serde_json::json!([
                    "cylinder>in:plane:concave",
                    "plane>in:cylinder:concave",
                    "plane>out:plane:concave"
                ]);
            }
            serde_json::from_value(f).unwrap()
        };
    let old = with_hole(1.5, 5.0, false);
    let c = correspondence::correspond(&old, &with_hole(2.0, 5.0, false)).unwrap();
    // #466: was axisymmetric (the turn about the axis left free, here a half turn); the off-axis
    // hole's cylinder is not revolved about the axis, so the part is not a body of revolution.
    assert!(!c.alignment.axisymmetric, "{:?}", c.alignment);
    let hole = feature_entry(&c, "holes/0");
    assert_eq!(hole.class, Class::Adapted, "{hole:?}");
    assert_eq!(hole.moved, Some(false), "{hole:?}");
    assert_eq!(c.faces[9].moved, Some(false), "{:?}", c.faces[9]);
    // Under the turn taken, the identity, the resized hole's axis has not moved.
    assert_eq!((c.faces[9].axis_move, c.faces[9].tilt), (None, None));
    assert!(
        c.faces[8].trimmed && c.faces[8].offset.is_none(),
        "{:?}",
        c.faces[8]
    );
    assert_eq!(c.self_fit, Some(true));

    let c = correspondence::correspond(&old, &with_hole(1.5, 8.0, false)).unwrap();
    let hole = feature_entry(&c, "holes/0");
    assert_eq!(hole.moved, Some(true), "{hole:?}");
    // From 5 to 8 off the axis: 3 mm outward in the new hole's half-plane.
    let m = c.faces[9]
        .axis_move
        .unwrap_or_else(|| panic!("{:?}", c.faces[9]));
    assert!(
        (m[0] - 3.0).abs() < 1e-6 && m[1].abs() < 1e-6 && m[2].abs() < 1e-6,
        "{:?}",
        c.faces[9]
    );

    let c = correspondence::correspond(&old, &with_hole(1.5, 5.0, true)).unwrap();
    let hole = feature_entry(&c, "holes/0");
    assert!(
        matches!(hole.class, Class::Orphaned | Class::Ambiguous),
        "{hole:?}"
    );
    let pairs: Vec<(&str, &str)> = c
        .replacements
        .iter()
        .map(|r| (r.old.as_str(), r.new.as_str()))
        .collect();
    assert_eq!(pairs, [("holes/0", "holes/0")]);
    let c = correspondence::correspond(&old, &with_hole(1.5, 8.0, true)).unwrap();
    assert!(c.replacements.is_empty(), "{:?}", c.replacements);
}

/// Revision pair *name* of `revisions/`, the new part turned by *r* about the plate's centre
/// (50, 30, 5); and the truth, each old face's index in the new part, from the unturned new
/// part (the turn keeps face indices): the face of its kind and direction (a plane's normal
/// signed, an axis not) whose centroid is nearest, one to one.
fn turned_revision(name: &str, r: [[f64; 3]; 3]) -> (Fingerprints, Fingerprints, Vec<usize>) {
    placed_revision(name, turned_about(r, [50.0, 30.0, 5.0], [0.0; 3]))
}

/// The placement turning by *r* about *c*, then moving by *t*.
fn turned_about(r: [[f64; 3]; 3], c: [f64; 3], t: [f64; 3]) -> [[f64; 4]; 3] {
    std::array::from_fn(|i| {
        let rc: f64 = (0..3).map(|j| r[i][j] * c[j]).sum();
        [r[i][0], r[i][1], r[i][2], c[i] - rc + t[i]]
    })
}

/// As [`turned_revision`], the new part read at placement *at*.
fn placed_revision(name: &str, at: [[f64; 4]; 3]) -> (Fingerprints, Fingerprints, Vec<usize>) {
    let path = |which: &str| {
        common::fixtures()
            .join("revisions")
            .join(format!("{name}.{which}.step.gz"))
    };
    let read = |which: &str, at: [[f64; 4]; 3]| {
        let part = quiddity::kernel::step::read_step_file_placed(&path(which), &at).unwrap();
        correspondence::caller_space_recognise(&part).fingerprints
    };
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let (old, unturned, new) = (
        read("old", identity),
        read("new", identity),
        read("new", at),
    );
    let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
    let truth: Vec<usize> = old
        .faces
        .iter()
        .map(|a| {
            unturned
                .faces
                .iter()
                .filter(|b| {
                    b.surface == a.surface
                        && match (a.axis, b.axis) {
                            (Some(x), Some(y)) if a.surface == "plane" => dot(x, y) > 0.999,
                            (Some(x), Some(y)) => dot(x, y).abs() > 0.999,
                            _ => true,
                        }
                })
                .min_by(|b, c| {
                    let d =
                        |f: [f64; 3]| (0..3).map(|i| (f[i] - a.centroid[i]).powi(2)).sum::<f64>();
                    d(b.centroid).total_cmp(&d(c.centroid))
                })
                .unwrap()
                .index
        })
        .collect();
    let mut sorted = truth.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        truth.len(),
        "{name}: the truth is not one to one"
    );
    (old, new, truth)
}

/// The pairs of *c* that are not the truth: every face carried or adapted onto its truth, and
/// every feature onto the new feature whose faces are its faces' truths.
fn wrong_pairs(
    old: &Fingerprints,
    new: &Fingerprints,
    truth: &[usize],
    c: &Correspondence,
) -> Vec<String> {
    let mut wrong: Vec<String> = c
        .faces
        .iter()
        .filter(|e| {
            !matches!(e.class, Class::Carried | Class::Adapted) || e.new != Some(truth[e.old])
        })
        .map(|e| format!("face {} {:?} → {:?}", e.old, e.class, e.new))
        .collect();
    for e in &c.features {
        let mut want: Vec<usize> = faces_of(old, &e.old).iter().map(|&f| truth[f]).collect();
        want.sort_unstable();
        let right = matches!(e.class, Class::Carried | Class::Adapted)
            && e.new.as_deref().is_some_and(|n| faces_of(new, n) == want);
        if !right {
            wrong.push(format!("feature {} {:?} → {:?}", e.old, e.class, e.new));
        }
    }
    wrong.extend(c.new_features.iter().map(|f| format!("new feature {f}")));
    wrong.extend(c.new_faces.iter().map(|f| format!("new face {f}")));
    wrong
}

/// #427: the plate made 2 mm thicker changes every face but its bottom and top, so no three
/// unchanged anchors agree; what survived aligns it (its holes' axis lines, its side planes, its
/// patterns' axis lines), and every face and feature is paired right whether the new revision
/// was saved as it was, turned a half turn about Z, or turned top for bottom (a half turn about
/// X), the turns no longer matched in the old part's frame.
#[test]
fn a_thickened_plate_is_aligned_by_what_survived() {
    let turns = [
        (
            "unturned",
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ),
        (
            "Rz180",
            [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]],
        ),
        (
            "Rx180",
            [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
        ),
    ];
    for (turn, r) in turns {
        let (old, new, truth) = turned_revision("plate_thickened", r);
        let c = correspondence::correspond(&old, &new).unwrap();
        let a = &c.alignment;
        assert!(a.found && !a.symmetric && !a.axisymmetric, "{turn}: {a:?}");
        assert_eq!(c.verdict, correspondence::Verdict::Changed, "{turn}");
        let wrong = wrong_pairs(&old, &new, &truth, &c);
        assert!(wrong.is_empty(), "{turn}: {wrong:?}");
    }
}

/// #427: a plate that is its own image under three half turns (Rz180, Rx180 and Ry180 about its
/// centre), its four Ø6 corner holes all enlarged to Ø8 (`revisions/symplate`). Its sides and
/// its top and bottom planes align it, and the alignment is symmetric. Saved as it was, every
/// pair is right. Saved turned a half turn about Z, the geometry cannot tell which copy it is:
/// the copy nearest the identity is taken, so each face is paired with the face now where it
/// was, and the result says only `symmetric`; alternatives are reported for unchanged parts
/// alone, so a changed one has none.
#[test]
fn a_changed_symmetric_plate_takes_the_nearest_copy() {
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let half_z = [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]];
    for (turn, r) in [("unturned", identity), ("Rz180", half_z)] {
        let (old, new, truth) = turned_revision("symplate", r);
        let c = correspondence::correspond(&old, &new).unwrap();
        let a = &c.alignment;
        assert!(a.found && a.symmetric && !a.axisymmetric, "{turn}: {a:?}");
        assert_eq!(c.verdict, correspondence::Verdict::Changed, "{turn}");
        assert!(c.alternatives.is_empty(), "{turn}: {:?}", c.alternatives);
        let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
        let unmoved = (0..3).all(|i| {
            near(a.translation[i], 0.0) && (0..3).all(|j| near(a.rotation[i][j], identity[i][j]))
        });
        assert!(unmoved, "{turn}: {a:?}");
        let wrong = wrong_pairs(&old, &new, &truth, &c);
        if turn == "unturned" {
            assert!(wrong.is_empty(), "{turn}: {wrong:?}");
        } else {
            // Each face is paired with the face now where it was: the sides and the four
            // holes swap with their images under the half turn; top and bottom stay.
            for e in &c.faces {
                let n = &new.faces[e.new.unwrap()];
                let o = &old.faces[e.old];
                assert!((0..3).all(|i| near(n.centroid[i], o.centroid[i])), "{e:?}");
            }
            assert_eq!(wrong.len(), 4 + 4 + 4, "{wrong:?}");
        }
    }
}

/// #434: a turned shaft's new 1.5 mm end chamfer only trims its top end plane, whose one
/// neighbour is now the chamfer's cone (`revisions/shaft_chamfered`): the plane is the same
/// face, adapted, not orphaned, however the new revision was saved (turned about its axis,
/// turned end for end, or turned square to it and moved). Every face is paired right, the
/// chamfer's cone the only new face, and the turned body keeps its faces and gains the cone.
#[test]
fn a_chamfer_trimmed_end_face_is_adapted() {
    let (c37, s37) = (37.0_f64.to_radians().cos(), 37.0_f64.to_radians().sin());
    let about_z = |cs: f64, sn: f64| [[cs, -sn, 0.0], [sn, cs, 0.0], [0.0, 0.0, 1.0]];
    let half_x = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];
    let quarter_x = [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
    let mid = [0.0, 0.0, 30.0];
    let placements = [
        ("0°", turned_about(about_z(1.0, 0.0), mid, [0.0; 3])),
        ("37°", turned_about(about_z(c37, s37), mid, [0.0; 3])),
        ("180°", turned_about(about_z(-1.0, 0.0), mid, [0.0; 3])),
        ("Rx180", turned_about(half_x, mid, [0.0; 3])),
        (
            "Rx90 + move",
            turned_about(quarter_x, mid, [40.0, -25.0, 12.0]),
        ),
    ];
    for (turn, at) in placements {
        let (old, new, truth) = placed_revision("shaft_chamfered", at);
        let c = correspondence::correspond(&old, &new).unwrap();
        assert!(
            c.alignment.found && c.alignment.axisymmetric,
            "{turn}: {:?}",
            c.alignment
        );
        let end = &c.faces[2];
        assert!(
            (old.faces[2].centroid[2] - 60.0).abs() < 1e-6,
            "old face 2 is the top end"
        );
        assert!(
            end.class == Class::Adapted
                && end.new == Some(truth[2])
                && end.changes.contains_key("area"),
            "{turn}: {end:?}"
        );
        // The turned body gained the cone: its partner holds its faces' truths and the cone.
        let cone = new.faces.iter().position(|f| f.surface == "cone").unwrap();
        let body = c
            .features
            .iter()
            .find(|e| e.old == "turned_bodies/0")
            .unwrap();
        let mut want: Vec<usize> = faces_of(&old, &body.old)
            .iter()
            .map(|&f| truth[f])
            .collect();
        want.push(cone);
        want.sort_unstable();
        assert_eq!(faces_of(&new, body.new.as_deref().unwrap()), want, "{turn}");
        // Every face right; the cone is the one new face. (Read square to its axis the shaft's
        // shoulders are levels, not risers, in the caller's frame: features are not compared.)
        let wrong: Vec<String> = wrong_pairs(&old, &new, &truth, &c)
            .into_iter()
            .filter(|w| w.starts_with("face ") || w.starts_with("new face "))
            .collect();
        assert_eq!(wrong, [format!("new face {cone}")], "{turn}");
        assert!(
            c.new_features.iter().any(|f| f.starts_with("chamfers/")),
            "{turn}"
        );
    }
}

/// #466: a 100 × 60 × 10 block whose -X end face moved 2 mm outward, so that the anchors left
/// lie on one line through the block: a Ø10 hole on its mid-line and its two ends
/// (`revisions/block_end_moved`), or, with that end also rounded so no side face anchors, a bore
/// along the line, its counterbore and the +X end (`revisions/block_end_rounded`). The anchors
/// leave the turn about the line free, but the block is no body of revolution, so the alignment
/// is not axisymmetric, and the turn taken is the one nearest the identity (none), not the half
/// turn a tie gives: every face but the moved end is paired with itself.
#[test]
fn collinear_anchors_on_a_block_take_no_turn() {
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    for name in ["block_end_moved", "block_end_rounded"] {
        let (old, new, truth) = placed_revision(name, identity);
        let c = correspondence::correspond(&old, &new).unwrap();
        let a = &c.alignment;
        assert!(
            a.found && !a.axisymmetric && a.axis.is_none(),
            "{name}: {a:?}"
        );
        let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
        let unmoved = (0..3).all(|i| {
            near(a.translation[i], 0.0) && (0..3).all(|j| near(a.rotation[i][j], identity[i][j]))
        });
        assert!(unmoved, "{name}: {a:?}");
        let end = old
            .faces
            .iter()
            .position(|f| f.surface == "plane" && f.normal.is_some_and(|n| near(n[0], -1.0)))
            .unwrap();
        let wrong: Vec<String> = wrong_pairs(&old, &new, &truth, &c)
            .into_iter()
            .filter(|w| w.starts_with("face ") && !w.starts_with(&format!("face {end} ")))
            .collect();
        assert!(wrong.is_empty(), "{name}: {wrong:?}");
    }
}

/// A step level's fingerprint axis is its height direction in the caller's axes: a level with no
/// `height_axis` (the frame's z) gets the frame's z, and every level's axis is mapped through the
/// frame's motion, so it lies along the normals of its faces however the part is placed (#564).
#[test]
fn level_axes_are_their_faces_normals() {
    let path = common::fixtures().join("revisions/block_end_rounded.new.step.gz");
    let turned = [
        [1.0, 0.0, 0.0, 123.456],
        [0.0, 0.0, -1.0, -78.9],
        [0.0, 1.0, 0.0, 41.3],
    ];
    for at in [quiddity::kernel::step::IDENTITY, turned] {
        let part = quiddity::kernel::step::read_step_file_placed(&path, &at).unwrap();
        let f = correspondence::recognise(&part).fingerprints;
        let levels: Vec<_> = f
            .features
            .iter()
            .filter(|x| x.family == "step_levels")
            .collect();
        assert!(!levels.is_empty());
        for level in levels {
            let axis = level.axis.unwrap_or_else(|| panic!("{level:?}"));
            for &i in &level.faces {
                let n = f.faces[i].normal.unwrap();
                let along: f64 = (0..3).map(|k| axis[k] * n[k]).sum();
                assert!((along.abs() - 1.0).abs() < 1e-9, "{level:?} face {i} {n:?}");
            }
        }
    }
}
