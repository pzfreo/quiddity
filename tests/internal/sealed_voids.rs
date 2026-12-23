//! Original BREP_WITH_VOIDS geometry with open-hole controls, checked structurally.
use std::collections::BTreeSet;

use super::common;
use quiddity::features::{Context, hole_patterns, holes, interior_voids};
use quiddity::frames::RecordFrame;
use quiddity::kernel::geom::{self, Surface};
use quiddity::kernel::step::IDENTITY;
use quiddity::recognition::{self, FaceAccounting};

#[test]
fn sealed_cylinders_are_only_voids() {
    let base =
        quiddity::read_step_file(&common::fixtures().join("sealed_cylindrical_voids.step.gz"))
            .unwrap();
    assert_eq!(base.solids.len(), 1);
    assert!(base.solid_is_geometrically_valid(0));
    let (s, c) = 0.37_f64.sin_cos();
    for placement in [
        IDENTITY,
        [[c, 0., s, 123.456], [0., 1., 0., -78.9], [-s, 0., c, 41.3]],
        [[0., 0., -1., 11.1], [1., 0., 0., 22.2], [0., -1., 0., 33.3]],
    ] {
        let part = base.transformed(&placement).unwrap();
        let ctx = Context::new(&part);
        let voids = interior_voids::discover_verified(&ctx).unwrap();
        assert_eq!(voids.len(), 3);
        let mut cavity_faces: BTreeSet<usize> = BTreeSet::new();
        for void in &voids {
            assert!(void.record.openings.is_empty());
            assert_eq!(void.record.volume_method, "closed_shell");
            assert!((void.record.estimated_volume - 32. * std::f64::consts::PI).abs() < 1e-7);
            assert_eq!(void.record.grid_pitch, 0.);
            assert_eq!(
                (void.record.enclosed_samples, void.record.air_samples),
                (0, 0)
            );
            assert_eq!(void.defining.len(), 3); // cylinder and two closing disks
            assert!(part.shell_mass(&void.defining).unwrap().0 < 0.);
            assert_eq!(
                void.defining
                    .iter()
                    .filter(|&&face| matches!(
                        part.faces[face].surface,
                        Surface::Cylinder { radius, .. } if (radius - 2.).abs() < 1e-9
                    ))
                    .count(),
                1
            );
            cavity_faces.extend(&void.defining);
        }
        assert_eq!(cavity_faces.len(), 9);
        let found = holes::discover_verified(&ctx, &[]).unwrap();
        assert!(found.is_empty());
        // Record-only and locally degraded consumers use the same candidate filter.
        assert!(holes::recognise_holes(&part, &Default::default()).is_empty());
        assert!(
            holes::discover_locally_degraded(&ctx, &[])
                .unwrap()
                .is_empty()
        );
        let records: Vec<_> = found.iter().map(|h| h.record.clone()).collect();
        assert!(hole_patterns::recognise_hole_patterns(&records).is_empty());

        let recognised = quiddity::correspondence::recognise(&part);
        let doc = recognition::document(&recognised, part.faces.len());
        assert!(doc.failures.is_empty());
        let accounting = doc.face_accounting.as_ref().unwrap();
        assert_eq!(accounting.len(), part.faces.len());
        assert!(
            accounting
                .iter()
                .all(|group| !matches!(group, FaceAccounting::Unexplained))
        );
        for face in &cavity_faces {
            let owners: Vec<_> = doc
                .records
                .iter()
                .filter(|r| r.faces.contains(face))
                .collect();
            assert!(!owners.is_empty());
            assert!(
                owners.iter().all(|r| r.family == "interior_voids"),
                "{owners:?}"
            );
            let FaceAccounting::Feature { record_ids } = &accounting[*face] else {
                panic!("cavity face {face} not accounted to its interior void");
            };
            assert_eq!(
                record_ids,
                &owners.iter().map(|r| r.id.clone()).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn exterior_connected_bores_remain_holes() {
    let base =
        quiddity::read_step_file(&common::fixtures().join("open_hole_controls.step.gz")).unwrap();
    assert_eq!(base.solids.len(), 1);
    assert!(base.solid_is_geometrically_valid(0));
    let (s, c) = 0.37_f64.sin_cos();
    for placement in [
        IDENTITY,
        [[c, 0., s, 123.456], [0., 1., 0., -78.9], [-s, 0., c, 41.3]],
        [[0., 0., -1., 11.1], [1., 0., 0., 22.2], [0., -1., 0., 33.3]],
    ] {
        let part = base.transformed(&placement).unwrap();
        let ctx = Context::new(&part);
        let found = holes::discover_verified(&ctx, &[]).unwrap();
        assert_eq!(found.len(), 3);
        for (diameter, bottom, depth) in [
            (5., holes::Bottom::Through, 24.),
            (6., holes::Bottom::Flat, 6.),
            (7., holes::Bottom::Flat, 6.), // opens into the exterior-connected pocket
        ] {
            let hole = found
                .iter()
                .find(|h| h.record.diameter == diameter)
                .unwrap();
            assert_eq!((hole.record.bottom, hole.record.depth), (bottom, depth));
        }
        let recognised = quiddity::correspondence::recognise(&part);
        let doc = recognition::document(&recognised, part.faces.len());
        assert!(doc.failures.is_empty());
        assert_eq!(
            doc.records.iter().filter(|r| r.family == "holes").count(),
            3
        );
    }
}

#[test]
fn mixed_block_accounts_for_every_sealed_shell_even_when_grid_sampling_misses_one() {
    let part =
        quiddity::read_step_file(&common::fixtures().join("mixed_sealed_voids.step.gz")).unwrap();
    let ctx = Context::new(&part);
    let voids = interior_voids::discover_verified(&ctx).unwrap();
    assert_eq!(voids.len(), 3);
    let cavity_faces: BTreeSet<_> = voids
        .iter()
        .flat_map(|v| v.defining.iter().copied())
        .collect();
    assert_eq!(cavity_faces.len(), 9);
    let holes = holes::discover_verified(&ctx, &[]).unwrap();
    assert_eq!(holes.len(), 3);
    assert!(
        holes
            .iter()
            .all(|h| h.defining.iter().all(|f| !cavity_faces.contains(f)))
    );
    let found = quiddity::correspondence::recognise(&part);
    let doc = recognition::document(&found, part.faces.len());
    assert_eq!(
        doc.records
            .iter()
            .filter(|r| r.family == "interior_voids")
            .count(),
        3
    );
    for face in cavity_faces {
        let FaceAccounting::Feature { record_ids } = &doc.face_accounting.as_ref().unwrap()[face]
        else {
            panic!("unaccounted sealed cavity face {face}");
        };
        assert_eq!(record_ids.len(), 1);
        assert!(record_ids[0].starts_with("interior_voids/"));
    }
}

#[test]
fn cgb217_void_replaces_only_its_subordinate_cylindrical_profiles() {
    let Some(root) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let path = root.join("cadgenbench_inputs/cgb217.step.gz");
    let (output, _) = quiddity::serve::recognise_file(path.to_str().unwrap()).unwrap();
    let doc = output.document;
    let voids: Vec<_> = doc
        .records
        .iter()
        .filter(|r| r.family == "interior_voids")
        .collect();
    assert_eq!(voids.len(), 1);
    let void = voids[0];
    assert_eq!(void.faces, [361, 362, 363]);
    assert_eq!(void.parameters["volume_method"], "closed_shell");
    assert_eq!(void.parameters["openings"], serde_json::json!([]));
    for face in [361, 362, 363] {
        assert_eq!(
            doc.face_accounting.as_ref().unwrap()[face],
            FaceAccounting::Feature {
                record_ids: vec![void.id.clone()],
            }
        );
    }
    let profiles: Vec<_> = doc
        .records
        .iter()
        .filter(|r| r.family == "cylindrical_profiles")
        .collect();
    assert_eq!(profiles.len(), 17); // historical 19, with faces 362 and 363 now owned by the void
    assert!(
        profiles
            .iter()
            .all(|r| !r.faces.iter().any(|f| [361, 362, 363].contains(f)))
    );
    assert_eq!(
        doc.records.iter().filter(|r| r.family == "holes").count(),
        19
    );
    assert_eq!(
        doc.records
            .iter()
            .filter(|r| r.family == "hole_patterns")
            .count(),
        1
    );
}

#[test]
fn sealed_arrays_have_void_claims_in_every_consumer() {
    for name in ["247a52f98035a214", "37e69d8b9cffab0b", "5d85fadf9031e41d"] {
        let path = common::fixtures()
            .join("parts")
            .join(format!("{name}.step.gz"));
        let part = quiddity::read_step_file(&path).unwrap();
        let ctx = Context::new(&part);
        let voids = interior_voids::discover_verified(&ctx).unwrap();
        assert_eq!(voids.len(), 3, "{name}");
        assert_eq!(
            voids.iter().map(|v| v.defining.clone()).collect::<Vec<_>>(),
            [vec![5, 6, 7, 8], vec![9, 10, 11, 12], vec![13, 14, 15, 16]]
        );
        for void in &voids {
            assert!(void.record.openings.is_empty());
            assert!(part.shell_mass(&void.defining).unwrap().0 < 0.);
        }
        assert!(
            holes::discover_verified(&ctx, &[]).unwrap().is_empty(),
            "{name}"
        );
        assert!(
            holes::discover_locally_degraded(&ctx, &[])
                .unwrap()
                .is_empty(),
            "{name}"
        );
        assert!(
            holes::recognise_holes(&part, &Default::default()).is_empty(),
            "{name}"
        );
        let recognised = quiddity::correspondence::recognise(&part);
        let doc = recognition::document(&recognised, part.faces.len());
        assert!(
            doc.records
                .iter()
                .all(|r| r.family != "holes" && r.family != "hole_patterns")
        );
        let published: Vec<_> = doc
            .records
            .iter()
            .filter(|r| r.family == "interior_voids")
            .collect();
        assert_eq!(published.len(), 3);
        for void in published {
            assert_eq!(void.parameters["volume_method"], "closed_shell");
            for face in &void.faces {
                let FaceAccounting::Feature { record_ids } =
                    &doc.face_accounting.as_ref().unwrap()[*face]
                else {
                    panic!("{name}: cavity face {face} is not accounted");
                };
                assert!(record_ids.contains(&void.id));
                assert!(
                    record_ids
                        .iter()
                        .all(|id| !id.starts_with("holes/") && !id.starts_with("hole_patterns/"))
                );
            }
        }
    }
}

/// A block with a round cavity and, on its front, a fin 0.05 thick whose skin's mass is refused.
/// The cavity's own shell is sound. Written by `haecceity::brep_write` from a generated solid.
fn fin_beside_cavity() -> quiddity::Part {
    quiddity::read_step_file(&common::fixtures().join("fin_beside_cavity.step")).unwrap()
}

#[test]
fn a_cavity_is_found_beside_a_refused_skin() {
    let part = fin_beside_cavity();
    let refused: Vec<_> = (0..part.faces.len())
        .filter(|&f| part.face_mass(f).is_none())
        .collect();
    assert_eq!(refused, [0]);
    assert_eq!(part.solid_mass(0), None);

    let ctx = Context::new(&part);
    let voids = interior_voids::discover_verified(&ctx).unwrap();
    assert_eq!(voids.len(), 1);
    let void = &voids[0].record;
    assert_eq!(void.void_faces, [8, 9, 10]);
    assert_eq!(void.volume_method, "closed_shell");
    assert!((void.estimated_volume - 160. * std::f64::consts::PI).abs() < 1e-9);
    let round = void.cylinder.unwrap();
    assert!((round.diameter - 8.).abs() < 1e-12 && (round.length - 10.).abs() < 1e-12);
    // Its wall is no bore.
    assert!(holes::discover_verified(&ctx, &[]).unwrap().is_empty());
}

/// The part keeps its own frame and its bodies their keys, so its features do not depend on how
/// it is placed, nor on a refused skin elsewhere.
#[test]
fn a_refused_skin_costs_neither_the_frame_nor_the_body_keys() {
    let part = fin_beside_cavity();
    let (s, c) = 0.7_f64.sin_cos();
    let (t, d) = 0.4_f64.sin_cos();
    let turn = [
        [c, -s * d, s * t, 40.],
        [s, c * d, -c * t, -70.],
        [0., t, d, 20.],
    ];
    let found = |part: &quiddity::Part| {
        let recognised = quiddity::correspondence::recognise(part);
        let document = recognition::document(&recognised, part.faces.len());
        let RecordFrame::Inferred(frame) = document.frame else {
            panic!("{:?}", document.frame);
        };
        let records: Vec<_> = document
            .records
            .iter()
            .map(|r| (r.family.to_string(), r.faces.clone()))
            .collect();
        let records_of = |r: &&recognition::Record| r.family != "unmeasured_face_refusals";
        let mut features = document.records.iter().filter(records_of);
        assert!(features.clone().count() > 1);
        assert!(features.all(|r| !r.parameters["body_key"].is_null()));
        (frame, records)
    };
    let (frame, records) = found(&part);
    // Before the skin was refused; the middle of the block, but for the fin.
    let origin = [-24.995580198109618, 10., 25.];
    assert!(
        geom::dist(frame.origin, origin) < 1e-6,
        "{:?}",
        frame.origin
    );
    assert_eq!(part.volume_centroid(), None);
    assert!(records.iter().any(|r| r.0 == "step_levels"), "{records:?}");
    assert_eq!(found(&part.transformed(&turn).unwrap()).1, records);
}

/// The same with a fin 1 thick, whose skin is sound, and one plane moved off its edges: the
/// solid's bottom, or an end of the cavity. With the end 0.5 away the strips take 1.1e-3 of the
/// solid's area, less than the 1/500 it may be, and the solid is published, 8π or 0.05% smaller:
/// the file gives the cavity two ends, and that is its volume up to the plane. The cavity's own
/// volume is withheld all the same.
#[test]
fn a_cavity_is_found_where_a_shell_is_left_open() {
    const SOUND: f64 = 50164.01184209;
    let path = common::fixtures().join("fin_beside_cavity.step");
    let text = std::fs::read_to_string(path).unwrap();
    // The fin lies within 0.025 of z = 25, and nothing else near it.
    let thicker = |line: &str| {
        let (start, z) = line.strip_suffix("));")?.rsplit_once(',')?;
        let z: f64 = z.parse().ok()?;
        let near = start.contains("CARTESIAN_POINT") && (z - 25.).abs() < 0.03;
        near.then(|| format!("{start},{:?}));", 25. + 20. * (z - 25.)))
    };
    let lines = text
        .lines()
        .map(|line| thicker(line).unwrap_or(line.to_owned()));
    let sound = lines.collect::<Vec<_>>().join("\n");
    let cases = [
        ("neither", "", "", true, Some(SOUND)),
        (
            "bottom",
            "#114 = CARTESIAN_POINT('',(0.,0.,0.));",
            "#114 = CARTESIAN_POINT('',(0.,0.,-1.));",
            true,
            None,
        ),
        (
            "cavity",
            "#261 = CARTESIAN_POINT('',(-25.,10.,30.));",
            "#261 = CARTESIAN_POINT('',(-25.,10.,30.5));",
            false,
            Some(SOUND - 8. * std::f64::consts::PI),
        ),
        (
            "cavity farther",
            "#261 = CARTESIAN_POINT('',(-25.,10.,30.));",
            "#261 = CARTESIAN_POINT('',(-25.,10.,31.5));",
            false,
            None,
        ),
    ];
    for (moved, from, to, measured, solid) in cases {
        let text = sound.replace(from, to);
        assert_eq!(text != sound, moved != "neither");
        let part = quiddity::kernel::step::read_step(text.as_bytes()).unwrap();
        assert!(
            (0..part.faces.len()).all(|f| part.face_mass(f).is_some()),
            "{moved}"
        );
        let mass = part.solid_mass(0).map(|m| m.0);
        assert_eq!(mass.is_some(), solid.is_some(), "{moved}");
        assert!(
            mass.zip(solid)
                .is_none_or(|(got, volume)| (got - volume).abs() < 1e-5),
            "{moved}: {mass:?}"
        );
        let document = recognition::document(
            &quiddity::correspondence::recognise(&part),
            part.faces.len(),
        );
        let voids: Vec<_> = document
            .records
            .iter()
            .filter(|r| r.family == "interior_voids")
            .collect();
        assert_eq!(voids.len(), 1, "{moved}");
        assert_eq!(voids[0].faces, [8, 9, 10], "{moved}");
        assert_eq!(
            voids[0].parameters["volume_method"], "closed_shell",
            "{moved}"
        );
        // A number that cannot be trusted is not given.
        let volume = voids[0].parameters["estimated_volume"].as_f64();
        assert_eq!(volume.is_some(), measured, "{moved}");
        assert!(
            volume.is_none_or(|v| (v - 160. * std::f64::consts::PI).abs() < 1e-9),
            "{moved}"
        );
    }
}

/// A cavity whose own skin is refused, shaped like the block with a fin: no record claims an
/// unmeasured face (#303), and the evidence says the same.
#[test]
fn a_cavity_with_a_refused_skin_is_left_out_of_the_evidence_too() {
    let path = common::fixtures().join("fin_shaped_cavity.step");
    let part = quiddity::read_step_file(&path).unwrap();
    let refused: Vec<_> = (0..part.faces.len())
        .filter(|&f| part.face_mass(f).is_none())
        .collect();
    assert_eq!(refused, [6]);
    // It is found, and has no volume.
    let found = interior_voids::discover(&Context::new(&part));
    assert_eq!(found.len(), 1);
    assert!(found[0].defining.contains(&6) && found[0].record.estimated_volume.is_nan());
    for framed in [true, false] {
        let evidence = quiddity::evidence_with(&part, framed, &Default::default()).unwrap();
        assert!(!evidence.features.is_empty());
        assert!(
            evidence
                .features
                .iter()
                .all(|f| f.family != "interior_voids")
        );
    }
}
