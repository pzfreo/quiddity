//! The riser faces and planar outer profiles Draftwright reads are public API (#423).

use quiddity::features::{levels, outer_profile};
use quiddity::kernel::step;

#[test]
fn risers_with_faces_and_planar_outer_profile_are_public() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/plate_edge_notches.step");
    let part = step::read_step_file(&path).unwrap();
    let opts = levels::RiserOptions::default();

    let with_faces = levels::risers_with_faces(&part, &opts);
    assert!(!with_faces.is_empty(), "the notched plate has risers");
    let risers: Vec<_> = with_faces.iter().map(|(r, _)| r.clone()).collect();
    assert_eq!(risers, levels::recognise_risers(&part, &opts));
    for (_, faces) in &with_faces {
        assert!(!faces.is_empty() && faces.iter().all(|&f| f < part.faces.len()));
    }

    let profiles = (0..part.faces.len())
        .filter_map(|f| outer_profile::planar_outer_profile(&part, f).ok())
        .count();
    assert!(profiles > 0, "a planar face reads as an outer profile");
}
