//! Face levels leave out drafted faces unless asked; asked, each comes flagged with its draft
//! angle and both ends of its span (#424).

use quiddity::FaceLevelOptions;
use quiddity::features::levels::face_levels_with_faces;
use quiddity::kernel::step;

#[test]
fn drafted_levels_come_only_when_asked_with_their_angle_and_span() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/pocket_sloped_floor.step.gz");
    let part = step::read_step_file(&path).unwrap();
    let mut opts = FaceLevelOptions::default();
    opts.min_area_frac = 0.01;

    let flat = face_levels_with_faces(&part, &opts);
    assert!(flat.iter().all(|(l, _)| l.draft.is_none()));
    assert!(
        !flat.iter().any(|(_, faces)| faces.contains(&10)),
        "the sloped floor is no flat level"
    );

    // Within Policy::draft_angle_max_deg's default (5 degrees): the 1.91 degree floor comes back.
    opts.drafted_levels_max_deg = Some(5.0);
    let with = face_levels_with_faces(&part, &opts);
    let drafted: Vec<_> = with.iter().filter(|(l, _)| l.draft.is_some()).collect();
    assert_eq!(drafted.len(), 1);
    let (level, faces) = drafted[0];
    let d = level.draft.unwrap();
    assert_eq!(faces, &vec![10]);
    assert!((d.angle_deg - 1.91).abs() < 0.01, "{}", d.angle_deg);
    assert!(
        (d.lo - 6.0).abs() < 1e-6 && (d.hi - 7.0).abs() < 1e-6,
        "{d:?}"
    );
    assert_eq!(level.z, d.lo);
    // The flat levels are unchanged by asking.
    let rest: Vec<_> = with
        .iter()
        .filter(|(l, _)| l.draft.is_none())
        .cloned()
        .collect();
    assert_eq!(rest, flat);

    // A limit below its inclination leaves it out.
    opts.drafted_levels_max_deg = Some(1.0);
    assert_eq!(face_levels_with_faces(&part, &opts), flat);
}
