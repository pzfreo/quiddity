//! #787. The same brep-bench solid with OpenCascade's pcurves and Kentron's 3D edges.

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
                super::check("step", $name, $volume, $area);
            }

            #[test]
            fn kentron() {
                super::check("step-kentron", $name, $volume, $area);
            }
        }
    };
}

both_writers!(
    hyperboloid,
    "hyperboloid",
    804.247719318987,
    564.4508882371365
);
both_writers!(
    two_sheets,
    "hyperboloid-of-two-sheets",
    201.06192982974676,
    322.7472450737855
);
both_writers!(paraboloid, "paraboloid", 804.247719318987, 542.208393846961);
both_writers!(
    cup,
    "ball-in-a-paraboloid-cup",
    654.498_469_497_873_5,
    455.329_476_094_537_26
);
both_writers!(
    tiny_tip,
    "paraboloid-tip-a-ten-thousandth-high",
    1.2566370614359173e-7,
    0.005_026_579_661_408_410_4
);
both_writers!(
    tip_on_face,
    "paraboloid-tip-on-face",
    4_706.858_347_057_703,
    1824.4951605529168
);

#[test]
fn oblate_spheroid() {
    check(
        "step-kentron",
        "oblate-spheroid",
        452.3893421169302,
        312.18777732042184,
    );
}

#[test]
fn inconsistent_meridian_is_refused() {
    // Same poles, but the seam no longer traces the swept ellipse.
    let text = include_str!("fixtures/revolved/step-kentron/oblate-spheroid.step")
        .replace("ELLIPSE('',#35,6.,3.)", "ELLIPSE('',#35,7.,3.)");
    let part = haecceity::read_step(text.as_bytes()).unwrap();
    assert_eq!(part.solid_mass(0), None);
}
