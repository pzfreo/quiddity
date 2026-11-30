//! The part faces each datum target lies on (`pmi::target_faces`, for specify-pmi#317).
mod common;

use std::io::Read;

use haecceity::Part;
use haecceity::p21::Document;
use haecceity::pmi::{self, *};
use haecceity::step::{read_part, read_part_definitions};

fn load(name: &str) -> (Part, PartPmi) {
    let raw = std::fs::read(common::fixtures().join("ap242/nist").join(name)).unwrap();
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(raw.as_slice())
        .read_to_end(&mut bytes)
        .unwrap();
    let defs = read_part_definitions(&bytes).unwrap();
    let doc = Document::parse(bytes.clone()).unwrap();
    let mut r = pmi::read(&doc, &defs).unwrap();
    (read_part(&bytes, &defs[0]).unwrap(), r.parts.remove(0))
}

fn by_name(found: &[TargetFaces]) -> Vec<(String, TargetOn)> {
    found
        .iter()
        .map(|t| (format!("{}{}", t.label.as_str(), t.number), t.faces.clone()))
        .collect()
}

fn faces(ids: &[usize]) -> Vec<FaceIndex> {
    ids.iter().copied().map(FaceIndex).collect()
}

#[test]
fn ctc02_point_targets_are_measured_and_the_circle_is_stated() {
    let (part, p) = load("nist_ctc_02_asme1_ap242-e2.stp.gz");
    let found = by_name(&target_faces(&part, &p));
    let measured = |ids: &[usize]| TargetOn::Measured(faces(ids));
    assert_eq!(
        found,
        vec![
            // A sits on the z = -330 plane (face 411), not on face 74 at z = -290.
            ("A1".into(), measured(&[411])),
            ("A2".into(), measured(&[411])),
            ("A3".into(), measured(&[411])),
            ("B1".into(), measured(&[4])),
            ("B2".into(), measured(&[19])),
            ("B3".into(), measured(&[6])),
            ("B4".into(), measured(&[13])),
            ("C1".into(), measured(&[18])),
            ("K1".into(), TargetOn::Stated(faces(&[635]))),
        ]
    );
}

#[test]
fn ctc05_rectangles_without_a_feature_link_are_measured() {
    let (part, p) = load("nist_ctc_05_asme1_ap242.stp.gz");
    assert_eq!(
        by_name(&target_faces(&part, &p)),
        vec![
            ("C1".into(), TargetOn::Measured(faces(&[2]))),
            ("D1".into(), TargetOn::Measured(faces(&[9]))),
        ]
    );
}

#[test]
fn a_target_on_an_edge_is_ambiguous() {
    let (part, mut p) = load("nist_ctc_05_asme1_ap242.stp.gz");
    // Move C1 to the middle of a straight edge of its face 2; the edge's two faces are the
    // candidates.
    let edge = part
        .face_edges(2)
        .into_iter()
        .find(|&e| matches!(part.edges[e].curve, haecceity::geom::Curve::Line { .. }))
        .unwrap();
    let e = &part.edges[edge];
    let mid: [f64; 3] = std::array::from_fn(|i| 0.5 * (e.start[i] + e.end[i]));
    let adjacent = part.edge_faces()[edge].clone();
    assert_eq!(adjacent.len(), 2);
    let t = target_faces(&part, &p)[0].target;
    let old = &p.datum_targets[t.0];
    let origin = mid.map(|x| {
        Length::new(
            Decimal::parse(&format!("{x}")).unwrap(),
            LengthUnit::Millimetre,
        )
    });
    p.datum_targets[t.0] = DatumTarget::new(
        old.number(),
        TargetShape::Point,
        Some(Placement::new(origin)),
        None,
        None,
    )
    .unwrap();
    let found = target_faces(&part, &p);
    let moved = found.iter().find(|f| f.target == t).unwrap();
    assert_eq!(moved.faces, TargetOn::Ambiguous(faces(&adjacent)));
}
