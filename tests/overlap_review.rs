//! Synthetic STEP regressions against main f64db6f6. In the 60 × 40 × 20 block,
//! two R4 bores are 5.5 apart in both x and y, or one clips the right rim.
//! The void case uses R4 bores 7 apart and a 10 mm cube declared inside out.
//! The recess has a 12 mm floor with R3 and R1 holes penetrating by 3e-6
//! at one radian, or the R3 cut twice. Only the uncertainty changes below.
use flate2::read::GzDecoder;
use quiddity::{Part, correspondence::recognise_with_evidence, kernel::step::read_step};
use std::io::Read;

fn model(case: &str) -> Part {
    let name = match case {
        "inverted-senses" => "inverted-pair",
        "recess-beyond" => "recess-close",
        name => name,
    };
    let file = std::fs::File::open(format!("tests/overlap_cases/{name}.step.gz")).unwrap();
    let mut text = String::new();
    GzDecoder::new(file).read_to_string(&mut text).unwrap();
    if case == "inverted-senses" {
        text = text
            .lines()
            .map(|line| {
                if line.contains("=FACE_BOUND(") {
                    line.replace(",.F.);", ",.T.);")
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    if case == "recess-beyond" {
        text = text.replace(
            "LENGTH_MEASURE(0.000010000000)",
            "LENGTH_MEASURE(0.000000010000)",
        );
    }
    read_step(text.as_bytes()).unwrap()
}

fn check(case: &str, senses: &str, repair: &[&str], refused: &[usize]) {
    let part = model(case);
    assert_eq!(part.input_repairs(), repair);
    assert_eq!(
        part.faces
            .iter()
            .map(|f| if f.reversed { '1' } else { '0' })
            .collect::<String>(),
        senses
    );
    let result = recognise_with_evidence(&part);
    let doc = quiddity::recognition::document(&result.recognition, part.faces.len());
    let evidence = quiddity::evidence_view::document(&part, false).unwrap();
    let joint = result.evidence.unwrap();
    if case.starts_with("recess") {
        let section = evidence
            .features
            .iter()
            .find(|r| r.family == "section_recesses")
            .unwrap();
        assert_eq!(
            section.record["classification"]["feature_kind"], "edge_open_recess",
            "{:?}",
            section.record
        );
        assert_eq!(section.record["classification"]["section_shape"], "obround");
        assert_eq!(section.defining_faces, [9, 10, 11, 12]);
        assert_eq!(section.constituent_faces, [8, 9, 10, 11, 12]);
        let duplicate = case == "recess-duplicate";
        let holes = if duplicate { 1 } else { 2 };
        assert_eq!(
            doc.records.iter().filter(|r| r.family == "holes").count(),
            holes
        );
        assert_eq!(
            joint
                .features
                .iter()
                .filter(|r| r.family == "holes")
                .count(),
            holes
        );
        if duplicate {
            assert!(doc.records.iter().any(|r|r.family=="edge_open_circular_pockets" && r.faces==[9,10,11,12]));
        }
    } else if case == "inverted-void" {
        assert_eq!(doc.records.len(), 1);
        assert_eq!(doc.records[0].family, "interior_voids");
        assert!(
            (doc.records[0].parameters["estimated_volume"]
                .as_f64()
                .unwrap()
                - 1000.)
                .abs()
                < 1e-9
        );
        for e in [&joint, &evidence] {
            assert_eq!(e.features.len(), 1);
            assert_eq!(e.features[0].defining_faces, [8, 9, 10, 11, 12, 13]);
        }
    } else {
        assert!(
            doc.records.is_empty() && joint.features.is_empty() && evidence.features.is_empty()
        );
    }
    for i in 0..part.faces.len() {
        assert_eq!(
            part.face_mass(i).is_none(),
            refused.contains(&i),
            "mass {i}"
        );
        assert_eq!(
            part.face_moments(i).is_none(),
            refused.contains(&i),
            "moments {i}"
        );
    }
    assert_eq!(part.solid_mass(0).is_some(), refused.is_empty());
    assert_eq!(part.solid_inertia(0).is_some(), refused.is_empty());
    assert_eq!(part.volume_centroid().is_some(), refused.is_empty());
    if refused.is_empty() {
        assert!((part.solid_mass(0).unwrap().0 - 44275.25449722898).abs() < 1e-8);
    }
}

const SHELL: &[&str] = &["solid 0: inverted closed shell repaired"];
#[test]
fn reversed_shell() {
    check("inverted-pair", "11000000", SHELL, &[2, 3]);
}
#[test]
fn reversed_senses() {
    check("inverted-senses", "11000000", SHELL, &[2, 3]);
}
#[test]
fn reversed_clipped_rim() {
    check("inverted-rim", "1000000", SHELL, &[1, 2]);
}
#[test]
fn reversed_void() {
    check(
        "inverted-void",
        "11000000111111",
        &["solid 0: wrongly oriented void shell reversed"],
        &[2, 3],
    );
}
#[test]
fn recess_within_uncertainty() {
    check("recess-close", "1100000000010", &[], &[]);
}
#[test]
fn recess_beyond_uncertainty() {
    check("recess-beyond", "1100000000010", &[], &[2, 8]);
}
#[test]
fn recess_duplicate() {
    check("recess-duplicate", "1100000000010", &[], &[2, 8]);
}
