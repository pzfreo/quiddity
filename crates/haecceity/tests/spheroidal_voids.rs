//! Hollow spheroids with a single pole-to-pole seam (#786).
use haecceity::classify::{Classifier, State};
use std::f64::consts::PI;

const OBLATE: f64 = 251.941_261_541_557_04;
const PROLATE: f64 = 145.463_411_935_669_7;

// For a unit inward offset below the minimum radius of curvature, the area
// at depth t is quadratic with leading coefficient 4π. Its integral is
// the wall volume, so the two endpoint areas sum to 2V + 4π/3.
fn wall_area(volume: f64) -> f64 {
    2.0 * volume + 4.0 * PI / 3.0
}

fn check(name: &str, volume: f64, area: f64, tolerance: f64) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let part = haecceity::read_step_file(&path).unwrap();
    assert_eq!(part.solids.len(), 1);
    assert_eq!(part.declared_void_shells(0), 1);
    assert!(!part.solid_void_misplaced(0), "{name}");
    let (v, a) = part.solid_mass(0).unwrap();
    assert!((v - volume).abs() <= tolerance * volume, "{v} vs {volume}");
    assert!((a - area).abs() <= tolerance * area, "{a} vs {area}");

    // Both closed spline skins enclose the centre, which is empty space
    // in the solid. Check each separately so two missed hits cannot cancel.
    for &f in &part.solids[0].faces {
        if part.face_edges(f).len() == 1 {
            let skin = Classifier::for_faces(&part, vec![f]);
            assert_eq!(skin.classify([0.0; 3]), State::In);
            assert_eq!(skin.classify([0.0, 8.0, 0.0]), State::Out);
        }
    }
}

#[test]
fn springrep_oblate_spheroid() {
    check(
        "springrep_oblate-spheroid-hollowed.step",
        OBLATE,
        wall_area(OBLATE),
        1e-9,
    );
}

#[test]
fn next_oblate_spheroid() {
    check(
        "next_oblate-spheroid-hollowed.step",
        OBLATE,
        wall_area(OBLATE),
        1e-8,
    );
}

#[test]
fn springrep_prolate_spheroid() {
    check(
        "springrep_prolate-spheroid-hollowed.step",
        PROLATE,
        wall_area(PROLATE),
        1e-9,
    );
}

#[test]
fn next_prolate_spheroid() {
    check(
        "next_prolate-spheroid-hollowed.step",
        PROLATE,
        wall_area(PROLATE),
        1e-8,
    );
}

#[test]
fn grown_box_with_spheroidal_cavity() {
    // A 20 mm cube grown by 1 mm, with the inner skin of the oblate wall.
    // The file lists all eight outer corner patches in the cavity shell.
    let e = 0.75_f64.sqrt();
    let outer_oblate = 72.0 * PI * (1.0 + 0.25 * e.atanh() / e);
    check(
        "next_box-with-a-spheroidal-cavity-grown.step",
        10_392.236_268_844_801,
        2400.0 + 124.0 * PI + wall_area(OBLATE) - outer_oblate,
        1e-8,
    );
}
