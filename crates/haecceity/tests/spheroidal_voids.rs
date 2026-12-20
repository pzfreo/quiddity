//! Closed spline skins and ambiguous shell declarations (#786).
use haecceity::classify::{Classifier, State};
use std::f64::consts::PI;

// Steiner at depth 1: V_wall = S - M + 4π/3. With equatorial and polar
// radii (6, 3) and (3, 6), respectively, the surface area S and integrated
// mean curvature M reduce to the following (L = ln(2 + √3)).
// Oblate:  S = 72π + 12√3πL, M = 6π + 8√3π²/3.
// Prolate: S = 18π + 8√3π²,  M = 12π + 2√3πL.
const OBLATE: f64 = 251.941_261_541_557_04;
const PROLATE: f64 = 145.463_411_935_669_7;

// For a unit inward offset below the minimum radius of curvature, the area
// at depth t is quadratic with leading coefficient 4π. Its integral is
// the wall volume, so the two endpoint areas sum to 2V + 4π/3.
fn wall_area(volume: f64) -> f64 {
    2.0 * volume + 4.0 * PI / 3.0
}

fn read(name: &str) -> haecceity::Part {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let part = haecceity::read_step_file(&path).unwrap();
    assert_eq!(part.solids.len(), 1);
    part
}

fn check(name: &str, volume: f64, area: f64, tolerance: f64, skins: usize) {
    let part = read(name);
    assert_eq!(part.declared_void_shells(0), 1);
    assert!(!part.solid_void_misplaced(0), "{name}");
    let (v, a) = part.solid_mass(0).unwrap();
    assert!((v - volume).abs() <= tolerance * volume, "{v} vs {volume}");
    assert!((a - area).abs() <= tolerance * area, "{a} vs {area}");

    // The closed spline skins enclose the centre, which is empty space
    // in the solid. Check each separately so two missed hits cannot cancel.
    let mut checked = 0;
    for &f in &part.solids[0].faces {
        if part.face_edges(f).len() == 1 {
            checked += 1;
            let skin = Classifier::for_faces(&part, vec![f]);
            assert_eq!(skin.classify([0.0; 3]), State::In);
            assert_eq!(skin.classify([0.0, 8.0, 0.0]), State::Out);
        }
    }
    assert_eq!(checked, skins);
}

#[test]
fn revolved_oblate_wall() {
    check(
        "revolved_oblate_wall.step",
        OBLATE,
        wall_area(OBLATE),
        1e-9,
        2,
    );
}

#[test]
fn spline_oblate_wall() {
    check(
        "spline_oblate_wall.step",
        OBLATE,
        wall_area(OBLATE),
        1e-8,
        2,
    );
}

#[test]
fn revolved_prolate_wall() {
    check(
        "revolved_prolate_wall.step",
        PROLATE,
        wall_area(PROLATE),
        1e-9,
        2,
    );
}

#[test]
fn spline_prolate_wall() {
    check(
        "spline_prolate_wall.step",
        PROLATE,
        wall_area(PROLATE),
        1e-8,
        2,
    );
}

#[test]
fn grown_box_with_spheroidal_cavity() {
    // A 20 mm cube grown by 1 mm, with the inner skin of the oblate wall.
    // Volume = 20³ + 6·20² + 60π + 4π/3 - (144π - OBLATE).
    // The file lists all eight outer corner patches in the cavity shell.
    let e = 0.75_f64.sqrt();
    let outer_oblate = 72.0 * PI * (1.0 + 0.25 * e.atanh() / e);
    check(
        "grown_box_void.step",
        10_392.236_268_844_801,
        2400.0 + 124.0 * PI + wall_area(OBLATE) - outer_oblate,
        1e-8,
        1,
    );
}

fn refused(name: &str, voids: usize) {
    let part = read(name);
    assert_eq!(part.declared_void_shells(0), voids);
    // All three examples are two measurable, topologically valid cylinders.
    // Refusal must come from the shell declarations, not a broken edge loop.
    assert!(part.solid_is_valid(0));
    assert_eq!(part.shell_count(0), 2);
    let mass = part.solid_mass(0);
    let misplaced = part.solid_void_misplaced(0);
    assert!(
        mass.is_none() && misplaced,
        "{name}: {mass:?}, misplaced={misplaced}"
    );
    assert!(part.solid_volume_refused(0));
}

#[test]
fn declared_outer_spans_both_components() {
    refused("void_split_outer.step", 1);
}

#[test]
fn shared_rim_repeats_direction() {
    // A full circle passes the ordinary edge-direction validity check.
    refused("void_repeat_rim.step", 1);
}

#[test]
fn two_voids_share_edges_with_outer() {
    refused("void_two_shared.step", 2);
}
