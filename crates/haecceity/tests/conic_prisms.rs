//! Prisms on a parabola or a hyperbola, and a ball bounded only by points at its poles. The
//! volumes and areas are worked out by hand; no other kernel supplies them.

use haecceity::Part;
use haecceity::classify::{Classifier, State};
use haecceity::step::{Placement, read_step_file, read_step_file_placed, read_step_placed};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

const TURNED: Placement = [
    [0.36, 0.48, -0.8, 17.0],
    [-0.8, 0.6, 0.0, -23.0],
    [0.48, 0.64, 0.6, 11.0],
];

/// The part as read, moved after reading, and read moved: each whole and of this volume.
fn check(name: &str, volume: f64, area: Option<f64>) -> Part {
    let part = read_step_file(&fixture(name)).unwrap();
    let moved = part.transformed(&TURNED).unwrap();
    let placed = read_step_file_placed(&fixture(name), &TURNED).unwrap();
    for p in [&part, &moved, &placed] {
        assert_eq!(p.solids.len(), 1);
        assert!(p.unresolved_faces().is_empty() && p.unresolved_edges().is_empty());
        assert!(p.solid_is_geometrically_valid(0));
        let (v, a) = p.solid_mass(0).unwrap();
        assert!(
            (v - volume).abs() < 1e-7 * volume,
            "{name}: {v}, not {volume}"
        );
        if let Some(area) = area {
            assert!((a - area).abs() < 1e-7 * area, "{name}: {a}, not {area}");
        }
    }
    part
}

/// The segment of x = y²/6 up to x = 6, 9 high and cut off by z = 7 - 0.3x - 0.1y. It has an
/// area of 48 and its centroid at x = 3.6.
#[test]
fn a_parabolic_side_cut_on_a_slant() {
    let part = check(
        "parabola_prism_slanted.step",
        48.0 * (7.0 - 0.3 * 3.6),
        None,
    );
    let c = Classifier::new(&part);
    // Either side of the curved wall at y = 3, where x = 1.5, and of the slanted top.
    assert_eq!(c.classify([1.51, 3.0, 2.0]), State::In);
    assert_eq!(c.classify([1.49, 3.0, 2.0]), State::Out);
    assert_eq!(c.classify([4.0, 0.0, 5.79]), State::In);
    assert_eq!(c.classify([4.0, 0.0, 5.81]), State::Out);
}

/// The same segment pushed along (2, 1, 9), so the curved wall leans.
#[test]
fn a_leaning_parabolic_side() {
    let part = check("parabola_prism_oblique.step", 48.0 * 9.0, None);
    let c = Classifier::new(&part);
    // Half way up, the section has moved by (1, 0.5).
    assert_eq!(c.classify([2.51, 3.5, 4.5]), State::In);
    assert_eq!(c.classify([2.49, 3.5, 4.5]), State::Out);
}

/// The segment of x = 3 cosh t, y = 2 sinh t between t = ±1.6, cut off by the same plane.
#[test]
fn a_hyperbolic_side_cut_on_a_slant() {
    let (x, y) = (3.0 * 1.6_f64.cosh(), 2.0 * 1.6_f64.sinh());
    let area = x * y - 6.0 * 1.6;
    // The first moment about x = 0, from x² = 9 (1 + y²/4).
    let moment = x * x * y - 9.0 * (y + y.powi(3) / 12.0);
    let part = check(
        "hyperbola_prism_slanted.step",
        7.0 * area - 0.3 * moment,
        None,
    );
    let c = Classifier::new(&part);
    let wall = 3.0 * 1.0_f64.hypot(1.0);
    assert_eq!(c.classify([wall + 0.01, 2.0, 2.0]), State::In);
    assert_eq!(c.classify([wall - 0.01, 2.0, 2.0]), State::Out);
}

/// ISO 10303-42 lets a closed surface be bounded by a point alone. A whole ball needs no seam.
#[test]
fn a_ball_bounded_by_a_point_at_each_pole() {
    use std::f64::consts::PI;
    let part = check(
        "ball_between_two_points.step",
        4.0 / 3.0 * PI * 64.0,
        Some(4.0 * PI * 16.0),
    );
    let c = Classifier::new(&part);
    assert_eq!(c.classify([1.0, 2.0, 3.0]), State::In);
    assert_eq!(c.classify([1.0, 2.0, 7.1]), State::Out);
}

/// Points that aren't on the sphere don't bound it. The file's own uncertainty says how far off
/// one may be, wherever the ball lies.
#[test]
fn a_ball_whose_point_is_off_the_sphere_is_not_whole() {
    let text = std::fs::read_to_string(fixture("ball_between_two_points.step")).unwrap();
    let far = |metres: f64| {
        let mut to = TURNED;
        (to[0][3], to[1][3], to[2][3]) = (6e3 * metres, -6e3 * metres, 7e3 * metres);
        to
    };
    let identity = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
    let whole = |top: &str, uncertainty: &str, to: &Placement| {
        let (point, stated) = ("(1.,2.,7.)", "LENGTH_MEASURE(1.E-7)");
        assert!(text.contains(point) && text.contains(stated));
        let written = text
            .replace(point, &format!("(1.,2.,{top})"))
            .replace(stated, &format!("LENGTH_MEASURE({uncertainty})"));
        let part = read_step_placed(written.as_bytes(), to).unwrap();
        assert_eq!(part.solids.len(), 1);
        part.solid_is_valid(0)
    };
    for to in [identity, far(1.0)] {
        for (top, uncertainty, right) in [
            ("7.", "1.E-7", true),
            ("7.0000005", "1.E-7", true),
            ("7.0001", "1.E-7", false),
            ("6.9999", "1.E-7", false),
            ("9.", "1.E-7", false),
            ("7.005", "1.E-2", true),
            ("7.02", "1.E-2", false),
        ] {
            assert_eq!(whole(top, uncertainty, &to), right, "{top} ± {uncertainty}");
        }
    }
    // So far out that round-off alone is more than the file states.
    assert!(whole("7.", "1.E-7", &far(1e8)));
}
