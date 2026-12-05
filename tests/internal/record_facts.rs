//! Recognition record facts that callers used to re-derive from the records (#384).
use super::common;
use std::collections::{BTreeMap, BTreeSet};

use quiddity::evidence_view::EvidenceRecord;
use quiddity::recognition::Record;

/// Each record's `members` and `constituent_faces` are the evidence view's, read from the one
/// recognition document: a pattern's members by record id (the caller matches no records), a
/// section recess's floor and end walls, a hole's consulted faces. Records whose claims grew
/// after reconciliation (floors, end walls) keep those faces too.
#[test]
fn members_and_constituent_faces_match_the_evidence_view() {
    let mut files: Vec<String> = std::fs::read_dir(common::fixtures())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("golden_") && n.ends_with(".step"))
        .collect();
    files.sort();
    files.push("specify/nist_ctc_05_asme1_ap242.stp.gz".into());
    files.push("specify/general_locations_plate.step.gz".into());
    let mut compared: BTreeMap<String, usize> = BTreeMap::new();
    for file in &files {
        let part = quiddity::read_step_file(&common::fixtures().join(file)).unwrap();
        let recognised = quiddity::correspondence::recognise(&part);
        let document = quiddity::recognition::document(&recognised, part.faces.len());
        let evidence = quiddity::evidence_view::document(&part, true).unwrap();
        let mut theirs: BTreeMap<&str, Vec<&EvidenceRecord>> = BTreeMap::new();
        for r in &evidence.features {
            let family = if r.family == "passages" {
                "section_passages"
            } else {
                r.family
            };
            theirs.entry(family).or_default().push(r);
        }
        let mut ours: BTreeMap<&str, Vec<&Record>> = BTreeMap::new();
        for r in document.records.iter().filter(|r| !r.is_refusal()) {
            ours.entry(r.family.as_str()).or_default().push(r);
        }
        for (family, records) in ours {
            // The view lists step levels and risers its own way, and section recesses'
            // refusals after them.
            let Some(view) = theirs.get(family) else {
                continue;
            };
            assert!(view.len() >= records.len(), "{file} {family}");
            for (record, view) in records.iter().zip(view) {
                let members: Vec<String> = view
                    .members
                    .iter()
                    .map(|&m| {
                        let member = &evidence.features[m];
                        format!("{}/{}", member.family, member.index)
                    })
                    .collect();
                assert_eq!(record.members, members, "{file} {}", record.id);
                let expected: BTreeSet<usize> = view
                    .constituent_faces
                    .iter()
                    .chain(&record.faces)
                    .copied()
                    .collect();
                assert_eq!(
                    record.constituent_faces,
                    expected.into_iter().collect::<Vec<_>>(),
                    "{file} {}",
                    record.id
                );
                *compared.entry(family.to_owned()).or_default() += 1;
            }
        }
    }
    for family in [
        "holes",
        "hole_patterns",
        "section_recesses",
        "fillet_chains",
        "slots",
    ] {
        assert!(
            compared.get(family).is_some_and(|&n| n > 0),
            "{family}: {compared:?}"
        );
    }
    // The plate's pattern names its six ⌀6.6 holes.
    let part = quiddity::read_step_file(&common::fixtures().join("specify/plate.step.gz")).unwrap();
    let document = quiddity::recognition::document(
        &quiddity::correspondence::recognise(&part),
        part.faces.len(),
    );
    let pattern = document
        .records
        .iter()
        .find(|r| r.family == "hole_patterns")
        .unwrap();
    assert_eq!(
        pattern.members,
        [
            "holes/0", "holes/1", "holes/2", "holes/4", "holes/5", "holes/7"
        ]
    );
}

/// A hole's `bore_faces` are exactly its narrowest cylinders: not a counterbore, spotface or
/// step. They are found where the published diameter's rounding hides them from an
/// exact-radius match (NIST CTC-05's 10.71626 mm bores publish 10.7163). Pattern members
/// carry them too.
#[test]
fn bore_faces_are_the_bore_cylinders_of_each_hole() {
    use quiddity::kernel::geom::Surface;
    let mut stepped = 0;
    let mut rounded = 0;
    let mut holes = 0;
    for file in [
        "specify/general_locations_plate.step.gz",
        "specify/plate.step.gz",
        "specify/nist_ctc_05_asme1_ap242.stp.gz",
        "golden_counterbored_and_countersunk_holes.step",
        "spotface_outer_steps.step",
    ] {
        let part = quiddity::read_step_file(&common::fixtures().join(file)).unwrap();
        let document = quiddity::recognition::document(
            &quiddity::correspondence::recognise(&part),
            part.faces.len(),
        );
        for record in document.records.iter().filter(|r| r.family == "holes") {
            holes += 1;
            let bore: Vec<usize> =
                serde_json::from_value(record.parameters["bore_faces"].clone()).unwrap();
            let diameter = record.parameters["diameter"].as_f64().unwrap();
            let cylinders: Vec<(usize, f64)> = record
                .faces
                .iter()
                .filter_map(|&f| match part.faces[f].surface {
                    Surface::Cylinder { radius, .. } => Some((f, 2.0 * radius)),
                    _ => None,
                })
                .collect();
            // The narrowest cylinders: the published diameter is that size, rounded.
            let narrowest = cylinders
                .iter()
                .map(|&(_, d)| d)
                .fold(f64::INFINITY, f64::min);
            assert!(
                (narrowest - diameter).abs() <= 1e-5 * diameter,
                "{file} {}",
                record.id
            );
            if (narrowest - diameter).abs() >= 1e-6 {
                rounded += 1;
            }
            let exact: Vec<usize> = cylinders
                .iter()
                .filter(|(_, d)| (d - narrowest).abs() < 1e-9)
                .map(|&(f, _)| f)
                .collect();
            assert!(!bore.is_empty(), "{file} {}", record.id);
            assert_eq!(bore, exact, "{file} {}", record.id);
            if cylinders.len() > bore.len() {
                stepped += 1;
            }
        }
        for pattern in document
            .records
            .iter()
            .filter(|r| r.family == "hole_patterns")
        {
            for (member, id) in pattern.parameters["holes"]
                .as_array()
                .unwrap()
                .iter()
                .zip(&pattern.members)
            {
                let hole = document.records.iter().find(|r| &r.id == id).unwrap();
                assert_eq!(
                    member["bore_faces"], hole.parameters["bore_faces"],
                    "{file} {id}"
                );
            }
        }
    }
    assert!(
        holes > 20 && stepped >= 3 && rounded >= 1,
        "{holes} holes, {stepped} stepped, {rounded} rounded"
    );
}

/// A sealed cylindrical void publishes its diameter, length and axis; the volume is the same
/// cylinder's. Other voids publish none.
/// Specify's `cylinder_size` (problems.rs) read this from the void's faces itself.
#[test]
fn a_capped_cylindrical_void_publishes_its_cylinder() {
    use quiddity::kernel::geom::Surface;
    use quiddity::kernel::step::IDENTITY;
    let base =
        quiddity::read_step_file(&common::fixtures().join("sealed_cylindrical_voids.step.gz"))
            .unwrap();
    let (s, c) = 0.37_f64.sin_cos();
    for placement in [
        IDENTITY,
        [[c, 0., s, 123.456], [0., 1., 0., -78.9], [-s, 0., c, 41.3]],
    ] {
        let part = base.transformed(&placement).unwrap();
        let document = quiddity::recognition::document(
            &quiddity::correspondence::recognise(&part),
            part.faces.len(),
        );
        let voids: Vec<_> = document
            .records
            .iter()
            .filter(|r| r.record_type == "InteriorVoid")
            .collect();
        assert_eq!(voids.len(), 3);
        for void in voids {
            let cylinder = &void.parameters["cylinder"];
            let diameter = cylinder["diameter"].as_f64().unwrap();
            let length = cylinder["length"].as_f64().unwrap();
            assert!((diameter - 4.).abs() < 1e-9, "{cylinder}");
            assert!((length - 8.).abs() < 1e-9, "{cylinder}");
            let volume = void.parameters["estimated_volume"].as_f64().unwrap();
            assert!((volume - std::f64::consts::PI * 4. * length).abs() < 1e-6);
            let axis: [f64; 3] = serde_json::from_value(cylinder["axis"].clone()).unwrap();
            let wall = void
                .faces
                .iter()
                .find_map(|&f| match &part.faces[f].surface {
                    Surface::Cylinder { frame, .. } => Some(frame.z),
                    _ => None,
                })
                .unwrap();
            let dot: f64 = (0..3).map(|i| axis[i] * wall[i]).sum();
            assert!(dot.abs() > 1. - 1e-9, "{axis:?} {wall:?}");
        }
    }
    let part = quiddity::read_step_file(&common::fixtures().join("round_groove_ball_race.step.gz"))
        .unwrap();
    let document = quiddity::recognition::document(
        &quiddity::correspondence::recognise(&part),
        part.faces.len(),
    );
    // The race's toroidal chamber is no cylinder.
    let voids: Vec<_> = document
        .records
        .iter()
        .filter(|r| r.family == "interior_voids")
        .collect();
    assert!(!voids.is_empty());
    assert!(voids.iter().all(|v| v.parameters.get("cylinder").is_none()));
}

/// A slot's and a channel's side walls, end walls and unrounded end points, read from its
/// own faces: the end points lie on the end wall planes and on the published axis at `lo` and
/// `hi`, under motion too. Rounded and open ends have no end wall.
#[test]
fn slots_and_channels_publish_their_walls_and_exact_ends() {
    use quiddity::kernel::geom::Surface;
    use quiddity::kernel::step::IDENTITY;
    use serde_json::Value;
    fn vector(v: &Value) -> [f64; 3] {
        match v.as_str() {
            Some("x") => [1., 0., 0.],
            Some("y") => [0., 1., 0.],
            Some("z") => [0., 0., 1.],
            _ => serde_json::from_value(v.clone()).unwrap(),
        }
    }
    let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let record = |file: &str, placement, family: &str| {
        let part = quiddity::read_step_file(&common::fixtures().join(file))
            .unwrap()
            .transformed(&placement)
            .unwrap();
        let document = quiddity::recognition::document(
            &quiddity::correspondence::recognise(&part),
            part.faces.len(),
        );
        let found = document
            .records
            .iter()
            .find(|r| r.family == family)
            .unwrap();
        (part, found.parameters.clone())
    };
    let (s, c) = 0.37_f64.sin_cos();
    for placement in [
        IDENTITY,
        [[c, -s, 0., 12.5], [s, c, 0., -3.25], [0., 0., 1., 7.]],
        [[0., 0., -1., 11.1], [1., 0., 0., 22.2], [0., -1., 0., 33.3]],
    ] {
        // A rectangular blind slot over a floor hole: square ends claimed after reconciliation.
        let (part, slot) = record("pocket_floor_hole.step.gz", placement, "slots");
        assert_eq!(slot["wall_faces"], serde_json::json!([8, 12]), "{slot:?}");
        assert_eq!(slot["end_walls"], serde_json::json!([6, 10]), "{slot:?}");
        let axis = vector(&slot["long_axis"]);
        let origin = slot.get("origin").map_or([0.; 3], vector);
        for (end, at, wall) in [("end_lo", "lo", 6), ("end_hi", "hi", 10)] {
            let point = vector(&slot[end]);
            let Surface::Plane { frame } = &part.faces[wall].surface else {
                panic!("end wall {wall} is not a plane")
            };
            assert!(
                dot(sub(point, frame.origin), frame.z).abs() < 1e-6,
                "{end} {slot:?}"
            );
            let along = dot(sub(point, origin), axis);
            assert!(
                (along - slot[at].as_f64().unwrap()).abs() < 1e-6,
                "{end} {slot:?}"
            );
        }
    }
    // An obround slot's ends are rounded; a channel's are open.
    let (_, slot) = record("specify/general_locations_plate.step.gz", IDENTITY, "slots");
    assert_eq!(slot["wall_faces"], serde_json::json!([8, 10]));
    assert!(slot.get("end_walls").is_none() && slot["end_radius"] == 4.0);
    let (_, channel) = record("golden_open_channels.step", IDENTITY, "channels");
    assert_eq!(channel["wall_faces"], serde_json::json!([3, 5]));
    assert!(channel.get("end_walls").is_none());
    let run = sub(vector(&channel["end_hi"]), vector(&channel["end_lo"]));
    let length = channel["hi"].as_f64().unwrap() - channel["lo"].as_f64().unwrap();
    assert!((dot(run, vector(&channel["long_axis"])) - length).abs() < 1e-9);
}

/// An oriented slot publishes its walls as a principal slot does: the side walls, each end's
/// planar wall, and end points on the centre line that lie on those walls' own planes and on
/// the published axis at `lo` and `hi` (within the section's serialization), under motion too.
#[test]
fn oriented_slots_publish_their_walls_and_exact_ends() {
    use quiddity::kernel::geom::{Surface, dot, sub};
    use quiddity::kernel::step::IDENTITY;
    let vector = |v: &serde_json::Value| -> [f64; 3] { serde_json::from_value(v.clone()).unwrap() };
    let (s, c) = 0.37_f64.sin_cos();
    for placement in [
        IDENTITY,
        [[c, -s, 0., 12.5], [s, c, 0., -3.25], [0., 0., 1., 7.]],
    ] {
        let part = quiddity::read_step_file(&common::fixtures().join("golden_oriented_slots.step"))
            .unwrap()
            .transformed(&placement)
            .unwrap();
        let document = quiddity::recognition::document(
            &quiddity::correspondence::recognise(&part),
            part.faces.len(),
        );
        let slots: Vec<_> = document
            .records
            .iter()
            .filter(|r| r.family == "slots")
            .map(|r| &r.parameters)
            .collect();
        let walls: Vec<_> = slots
            .iter()
            .map(|s| (s["wall_faces"].clone(), s["end_walls"].clone()))
            .collect();
        assert_eq!(
            walls,
            [
                // #503: the frame's y is the file's -y, so the slots and their ends run the
                // other way.
                (serde_json::json!([6, 9]), serde_json::json!([8, 7])),
                (serde_json::json!([10, 13]), serde_json::json!([12, 11])),
                (serde_json::json!([14, 16]), serde_json::json!([17, 15])),
            ]
        );
        for slot in slots {
            let axis = vector(&slot["long_axis"]);
            let origin = vector(&slot["origin"]);
            for (k, (end, at)) in [("end_lo", "lo"), ("end_hi", "hi")].into_iter().enumerate() {
                let point = vector(&slot[end]);
                let wall = slot["end_walls"][k].as_u64().unwrap() as usize;
                let Surface::Plane { frame } = &part.faces[wall].surface else {
                    panic!("end wall {wall} is not a plane")
                };
                assert!(
                    dot(sub(point, frame.origin), frame.z).abs() < 1e-6,
                    "{end} {slot:?}"
                );
                let along = dot(sub(point, origin), axis);
                assert!(
                    (along - slot[at].as_f64().unwrap()).abs() < 1e-3,
                    "{end} {slot:?}"
                );
            }
        }
    }
}

/// NIST FTC-08's two short obround slots are found from their end caps; their side walls,
/// each side split by crossing features, are published from the slot's own wall planes.
#[test]
fn cap_found_slots_publish_their_side_walls() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = quiddity::read_step_file(&dir.join("nist/nist_ftc_08_asme1_rc.stp")).unwrap();
    let document = quiddity::recognition::document(
        &quiddity::correspondence::recognise(&part),
        part.faces.len(),
    );
    let walls: Vec<_> = document
        .records
        .iter()
        .filter(|r| r.family == "slots")
        .map(|r| r.parameters["wall_faces"].clone())
        .collect();
    assert_eq!(
        walls,
        [
            serde_json::json!([151, 153, 155]),
            serde_json::json!([219, 221, 223, 225]),
            serde_json::json!([117, 121]),
        ]
    );
}

/// Equal holes that no pattern claims form hole sets, named by record id: the plate's two
/// ⌀5 holes (its ⌀6.6 holes are a pattern, its ⌀22 counterbore stands alone), and CTC-05's
/// unpatterned ⌀7.94 and ⌀19.05 holes. Members share one specification, and every
/// unpatterned hole that matches a set's is in it.
#[test]
fn equal_unpatterned_holes_form_hole_sets() {
    use std::collections::BTreeSet;
    let sets = |file: &str| {
        let part = quiddity::read_step_file(&common::fixtures().join(file)).unwrap();
        quiddity::recognition::document(
            &quiddity::correspondence::recognise(&part),
            part.faces.len(),
        )
    };
    let document = sets("specify/general_locations_plate.step.gz");
    assert_eq!(document.hole_sets.len(), 1);
    assert_eq!(document.hole_sets[0].members, ["holes/1", "holes/4"]);
    assert_eq!(document.hole_sets[0].faces, [7, 14]);
    assert_eq!(document.hole_sets[0].diameter, 5.0);
    let document = sets("specify/nist_ctc_05_asme1_ap242.stp.gz");
    let sizes: Vec<(usize, f64)> = document
        .hole_sets
        .iter()
        .map(|s| (s.members.len(), s.diameter))
        .collect();
    assert_eq!(sizes, [(4, 7.9375), (10, 19.05)]);
    let record = |id: &str| document.records.iter().find(|r| r.id == id).unwrap();
    let spec = |id: &str| {
        let mut p = record(id).parameters.clone();
        for key in [
            "location",
            "bore_faces",
            "superseded_by",
            "mouth_chamfers",
            "exit_obstructions",
        ] {
            p.remove(key);
        }
        for key in ["cbore", "spotface", "csink"] {
            if let Some(v) = p.get_mut(key).and_then(|v| v.as_object_mut()) {
                v.remove("faces");
                v.remove("location");
            }
        }
        p
    };
    let patterned: BTreeSet<&str> = document
        .records
        .iter()
        .filter(|r| r.family == "hole_patterns")
        .flat_map(|r| r.members.iter().map(String::as_str))
        .collect();
    for set in &document.hole_sets {
        let mut faces: Vec<usize> = Vec::new();
        for member in &set.members {
            assert!(!patterned.contains(member.as_str()), "{member}");
            assert_eq!(spec(member), spec(&set.members[0]), "{member}");
            faces.extend(&record(member).faces);
        }
        faces.sort_unstable();
        assert_eq!(set.faces, faces);
    }
    for hole in document.records.iter().filter(|r| r.family == "holes") {
        if patterned.contains(hole.id.as_str())
            || document
                .hole_sets
                .iter()
                .any(|s| s.members.contains(&hole.id))
        {
            continue;
        }
        assert!(
            document
                .hole_sets
                .iter()
                .all(|s| spec(&hole.id) != spec(&s.members[0])),
            "{} matches a set",
            hole.id
        );
    }
}
