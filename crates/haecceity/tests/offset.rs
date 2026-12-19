//! #788. STEP offsets from brep-bench, including two writers of the same trough.
use haecceity::step::read_step;

const SHRUNK: &str = include_str!("fixtures/offset/elliptic-cylinder-shrunk.step");
const TROUGH: &str = include_str!("fixtures/offset/parabolic-trough.step");

fn close(got: f64, want: f64) {
    assert!((got - want).abs() <= 1e-9 * want.abs(), "{got} vs {want}");
}

fn check(file: &str, volume: f64, area: f64) -> haecceity::Part {
    let part = read_step(file.as_bytes()).unwrap();
    let (v, a) = part.solid_mass(0).expect("regular offset must have mass");
    close(v, volume);
    close(a, area);
    part
}

// These files' 3D edge curves miss the offset by more than the declared
// uncertainty. Require the exact parallel face and refuse the open shell.
fn check_gap(file: &str, face_area: f64) {
    let part = read_step(file.as_bytes()).unwrap();
    assert!(part.unresolved_faces().is_empty());
    let i = part
        .faces
        .iter()
        .position(|f| {
            matches!(
                f.surface,
                haecceity::geom::Surface::Freeform { kind: "OFFSET", .. }
            )
        })
        .unwrap();
    close(part.face_mass(i).unwrap()[0], face_area);
    assert!(part.solid_mass(0).is_none());
    assert!(part.solid_inertia(0).is_none());
}

#[test]
fn elliptic_cylinder_grown() {
    // Height times (ellipse perimeter + 2πd).
    check_gap(
        include_str!("fixtures/offset/elliptic-cylinder-grown.step"),
        10. * (25.526_998_863_398_1 + std::f64::consts::TAU),
    );
}

#[test]
fn elliptic_cylinder_shrunk() {
    let part = check(SHRUNK, 197.907_868_752_308_5, 203.427_475_637_825_46);
    let inertia = part.solid_inertia(0).unwrap();
    close(inertia.centroid[2], 5.);
    close(inertia.volume, 197.907_868_752_308_5);
}

#[test]
fn flat_elliptic_cylinder_grown() {
    check_gap(
        include_str!("fixtures/offset/flat-elliptic-cylinder-grown.step"),
        10. * (42.020_089_079_378 + std::f64::consts::TAU),
    );
}

#[test]
fn parabolic_trough() {
    check(TROUGH, 83.969_504_341_731_04, 204.732_909_551_808_3);
}

#[test]
fn kentron_parabolic_trough() {
    // Parabola arc length less its total turning angle times d.
    check_gap(
        include_str!("fixtures/offset/kentron-parabolic-trough.step"),
        10. * (4. * (2_f64.sqrt() + 1_f64.asinh()) - std::f64::consts::FRAC_PI_2),
    );
}

#[test]
fn degenerate_basis_normal() {
    // Collapse the initial u tangent across the entire end of the basis.
    let collapsed = TROUGH.replace("(#181,#182)", "(#179,#180)");
    for (file, regular) in [(TROUGH, true), (collapsed.as_str(), false)] {
        let part = read_step(file.as_bytes()).unwrap();
        assert_eq!(part.unresolved_faces().is_empty(), regular);
        assert_eq!(part.solid_mass(0).is_some(), regular);
    }
}

#[test]
fn rounded_floor() {
    check(
        include_str!("fixtures/offset/l-tray-with-a-rounded-floor.step"),
        9_191.538_755_721_554,
        9_561.597_745_124_458,
    );
}

#[test]
fn shrink_refuses_at_and_past_minimum_radius() {
    // The same basis must resolve below b²/a. Reject the surface itself at
    // the cusp and beyond, independently of the unchanged trimming edges.
    for (distance, regular) in [("1.", true), ("1.8", false), ("2.", false)] {
        let file = SHRUNK.replace(
            "OFFSET_SURFACE('',#377,1.,",
            &format!("OFFSET_SURFACE('',#377,{distance},"),
        );
        let part = read_step(file.as_bytes()).unwrap();
        assert_eq!(
            part.unresolved_faces().is_empty(),
            regular,
            "d = {distance}"
        );
        assert_eq!(part.solid_mass(0).is_some(), regular, "d = {distance}");
    }
}
