//! #787. Full turns of conics with OpenCascade pcurves and with 3D edges alone.

use std::path::Path;

fn check(writer: &str, name: &str, volume: f64, area: f64) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/revolved")
        .join(writer)
        .join(format!("{name}.step"));
    let part = haecceity::read_step_file(&path).unwrap();
    assert_eq!(part.solids.len(), 1);
    let (v, a) = part.solid_mass(0).unwrap_or_else(|| {
        panic!(
            "{writer}/{name}: no mass, unresolved faces {:?}",
            part.unresolved_faces()
        )
    });
    for (what, got, want) in [("volume", v, volume), ("area", a, area)] {
        assert!(
            (got - want).abs() <= 1e-9 * want,
            "{writer}/{name} {what}: {got} vs {want}"
        );
    }
}

macro_rules! both_writers {
    ($case:ident, $name:literal, $volume:expr, $area:expr) => {
        mod $case {
            #[test]
            fn opencascade() {
                super::check("occt", $name, $volume, $area);
            }

            #[test]
            fn spatial() {
                super::check("spatial", $name, $volume, $area);
            }
        }
    };
}

// V = 256π, A = 64π + 8π(2√22 + 18 asinh(√13/3)/√13).
both_writers!(hyperboloid, "waist", 804.247719318987, 564.4508882371365);
// V = 64π, A = 48π + 8π(√91 − 2 − 0.9 ln((10 + √91)/9)).
both_writers!(two_sheets, "cap", 201.06192982974676, 322.7472450737855);
// V = 256π, A = 64π + 32π(5√5 − 1)/3.
both_writers!(paraboloid, "bowl", 804.247719318987, 542.208393846961);
// V = 625π/3, A = 75π + 50π(3√3 − 1)/3.
both_writers!(cup, "cup", 654.498_469_497_873_5, 455.329_476_094_537_26);
// h = 10⁻⁴, V = 4πh², A = 8πh + 32π((1 + h/2)^(3/2) − 1)/3.
both_writers!(
    tiny_tip,
    "tip",
    1.2566370614359173e-7,
    0.005_026_579_661_408_410_4
);
// V = 4000 + 225π, A = 1600 + 20π + 4π(29√29 − 48√6)/3.
both_writers!(
    tip_on_face,
    "block",
    4_706.858_347_057_703,
    1824.4951605529168
);

#[test]
fn oblate_spheroid() {
    // V = 144π, A = 72π + 12√3π ln(2 + √3).
    check("spatial", "oblate", 452.3893421169302, 312.18777732042184);
}

#[test]
fn inconsistent_meridian_is_refused() {
    // Same poles, but the seam no longer traces the swept ellipse.
    let original = include_str!("fixtures/revolved/spatial/oblate.step");
    let text = original.replace(
        "ELLIPSE('meridian',#4,6.0,3.0)",
        "ELLIPSE('meridian',#4,7.0,3.0)",
    );
    assert_ne!(text, original);
    let part = haecceity::read_step(text.as_bytes()).unwrap();
    assert_eq!(part.solids.len(), 1);
    assert_eq!(part.solid_mass(0), None);
}
