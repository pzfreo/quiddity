//! The simulated datum of each target datum per datum system (`pmi::datum_frames`, for
//! specify-pmi#317).
mod common;

use std::io::Read;

use haecceity::Part;
use haecceity::p21::Document;
use haecceity::pmi::{self, *};
use haecceity::step::{read_part, read_part_definitions};

/// Positions in millimetres: the targets are written to about 1e-4 mm.
const MM: f64 = 1e-3;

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

fn labels(f: &DatumFrame) -> Vec<&str> {
    f.datums.iter().map(|d| d.label.as_str()).collect()
}

/// The datum's plane, basis and faces; panics when it is not a simulated plane.
fn simulated(f: &DatumFrame, label: &str) -> (DatumPlane, Basis, Vec<usize>) {
    let d = f.datums.iter().find(|d| d.label.as_str() == label).unwrap();
    match &d.simulated {
        Simulated::Plane {
            plane,
            basis,
            faces,
        } => (plane.clone(), *basis, faces.iter().map(|f| f.0).collect()),
        other => panic!("{label}: {other:?}"),
    }
}

/// The plane's normal is `normal` and it passes through `on`.
fn assert_plane(plane: &DatumPlane, normal: [f64; 3], on: [f64; 3]) {
    for (got, want) in plane.normal.iter().zip(normal) {
        assert!((got - want).abs() < 1e-9, "{plane:?}");
    }
    assert!(plane.offset(on).abs() < MM, "{plane:?} vs {on:?}");
}

fn reason(f: &DatumFrame, label: &str) -> NotDetermined {
    let d = f.datums.iter().find(|d| d.label.as_str() == label).unwrap();
    match &d.simulated {
        Simulated::NotDetermined { reason, .. } => *reason,
        other => panic!("{label}: {other:?}"),
    }
}

/// A tolerance citing the datums `ids` as primary, secondary, tertiary.
fn cite(p: &mut PartPmi, ids: &[usize]) {
    let compartments = ids
        .iter()
        .map(|&d| {
            let mut c = Compartment::default();
            c.references = vec![DatumReference::new(DatumId(d))];
            c
        })
        .collect();
    let mut t = p.tolerances[0].clone();
    t.datums = Some(DatumSystem::new(compartments).unwrap());
    p.tolerances.push(t);
}

/// A new datum `label` from the given targets.
fn datum(p: &mut PartPmi, label: &str, targets: Vec<DatumTargetId>) -> usize {
    p.datums
        .push(Datum::new(DatumLabel::new(label).unwrap(), None, targets).unwrap());
    p.datums.len() - 1
}

fn point_target(p: &mut PartPmi, number: u32, at: [f64; 3]) -> DatumTargetId {
    let origin = at.map(|x| {
        Length::new(
            Decimal::parse(&format!("{x}")).unwrap(),
            LengthUnit::Millimetre,
        )
    });
    p.datum_targets.push(
        DatumTarget::new(
            number,
            TargetShape::Point,
            Some(Placement::new(origin)),
            None,
            None,
        )
        .unwrap(),
    );
    DatumTargetId(p.datum_targets.len() - 1)
}

#[test]
fn ctc02_a_b_c_and_k() {
    let (part, p) = load("nist_ctc_02_asme1_ap242-e2.stp.gz");
    let frames = datum_frames(&part, &p);
    // Of 14 datum systems, only A|B|C and K cite target datums.
    assert_eq!(
        frames.iter().map(labels).collect::<Vec<_>>(),
        vec![vec!["A", "B", "C"], vec!["K"]]
    );
    let abc = &frames[0];

    let (a, basis, faces) = simulated(abc, "A");
    assert_eq!(
        (basis, faces),
        (Basis::ThreeOrMoreCoplanarTargets, vec![411])
    );
    // Material on +z: the outward normal of face 411, not the targets' stated +z axis.
    assert_plane(&a, [0.0, 0.0, -1.0], [0.0, 0.0, -330.0]);
    let a_findings = &abc.datums[0].findings;
    assert_eq!(a_findings.len(), 3);
    assert!(
        a_findings
            .iter()
            .all(|f| matches!(f, FrameFinding::AxisDisagrees { .. }))
    );

    let (b, basis, faces) = simulated(abc, "B");
    assert_eq!(
        (basis, faces),
        (Basis::CentrePlaneFromOpposedTargets, vec![4, 6, 13, 19])
    );
    assert_plane(&b, [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
    let draft: Vec<(usize, f64)> = abc.datums[1]
        .findings
        .iter()
        .filter_map(|f| match f {
            FrameFinding::Draft { face, degrees } => Some((face.0, *degrees)),
            _ => None,
        })
        .collect();
    assert_eq!(draft.len(), 4);
    assert!(
        draft.iter().all(|&(_, d)| (d - 2.0).abs() < 1e-6),
        "{draft:?}"
    );

    let (c, basis, faces) = simulated(abc, "C");
    assert_eq!(
        (basis, faces),
        (Basis::PerpendicularToHigherThroughTargets, vec![18])
    );
    assert_plane(&c, [0.0, -1.0, 0.0], [0.0, 9.778, 0.0]);

    let (k, basis, faces) = simulated(&frames[1], "K");
    assert_eq!((basis, faces), (Basis::AreaTargetFace, vec![635]));
    assert_plane(&k, [0.0, -1.0, 0.0], [0.0, 812.0, 0.0]);
    assert_eq!(frames[1].plane(&DatumLabel::new("K").unwrap()), Some(&k));
}

#[test]
fn ctc05_rectangles_give_their_face_planes() {
    let (part, p) = load("nist_ctc_05_asme1_ap242.stp.gz");
    let frames = datum_frames(&part, &p);
    assert_eq!(
        frames.iter().map(labels).collect::<Vec<_>>(),
        vec![vec!["C"], vec!["D"]]
    );
    for (f, label, x, face) in [(&frames[0], "C", 1.0, 2), (&frames[1], "D", -1.0, 9)] {
        let (plane, basis, faces) = simulated(f, label);
        assert_eq!((basis, faces), (Basis::AreaTargetFace, vec![face]));
        assert_plane(&plane, [x, 0.0, 0.0], [x * 263.525, 0.0, 0.0]);
        // The rectangles' stated axes agree with their faces.
        assert!(f.datums[0].findings.is_empty());
    }
}

#[test]
fn an_opposed_pair_gives_the_centre_plane() {
    let (part, mut p) = load("nist_ctc_05_asme1_ap242.stp.gz");
    // A primary from three mirrored pairs of points on the opposed faces 2 (x = 263.525) and
    // 9 (x = -263.525).
    let yz = [[10.0, 30.0], [-10.0, 30.0], [0.0, 40.0]];
    let mut targets = Vec::new();
    for (i, [y, z]) in yz.into_iter().enumerate() {
        let n = 2 * i as u32;
        targets.push(point_target(&mut p, n + 1, [263.525, y, z]));
        targets.push(point_target(&mut p, n + 2, [-263.525, y, z]));
    }
    let e = datum(&mut p, "E", targets.clone());
    cite(&mut p, &[e]);
    let frames = datum_frames(&part, &p);
    let (plane, basis, faces) = simulated(frames.last().unwrap(), "E");
    assert_eq!(
        (basis, faces),
        (Basis::CentrePlaneFromOpposedTargets, vec![2, 9])
    );
    // The normal is the first target's side.
    assert_plane(&plane, [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]);

    // Move the second point 1 mm along y: no longer mirror images.
    let mut q = p.clone();
    targets[1] = point_target(&mut q, 2, [-263.525, 11.0, 30.0]);
    let e = datum(&mut q, "F", targets);
    cite(&mut q, &[e]);
    let frames = datum_frames(&part, &q);
    assert_eq!(
        reason(frames.last().unwrap(), "F"),
        NotDetermined::NotSymmetric
    );
}

#[test]
fn non_coplanar_and_too_few_targets_are_not_determined() {
    let (part, p) = load("nist_ctc_02_asme1_ap242-e2.stp.gz");
    let a = &p.datums[0];
    assert_eq!(a.label().as_str(), "A");
    let (a1, a2) = (a.targets()[0], a.targets()[1]);

    // A fourth point on face 151, a -z face 22 mm below A's face 411: a stepped datum.
    let mut q = p.clone();
    let on_151 = [-98.1, 364.5, -352.0];
    let a4 = point_target(&mut q, 4, on_151);
    q.datums[0] = Datum::new(a.label().clone(), None, vec![a1, a2, a.targets()[2], a4]).unwrap();
    let on = target_faces(&part, &q);
    assert_eq!(
        on.iter().find(|t| t.target == a4).unwrap().faces,
        TargetOn::Measured(vec![FaceIndex(151)])
    );
    let frames = datum_frames(&part, &q);
    assert_eq!(reason(&frames[0], "A"), NotDetermined::NonCoplanar);
    // B and C have no primary to be perpendicular to.
    assert_eq!(reason(&frames[0], "B"), NotDetermined::HigherNotDetermined);

    // Two points cannot make a primary plane.
    let mut q = p.clone();
    q.datums[0] = Datum::new(a.label().clone(), None, vec![a1, a2]).unwrap();
    assert_eq!(
        reason(&datum_frames(&part, &q)[0], "A"),
        NotDetermined::TooFew
    );
}
