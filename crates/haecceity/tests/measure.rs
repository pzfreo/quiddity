//! Picked distances ([`haecceity::measure::between`]) on Specify's plate
//! (`tests/fixtures/specify/plate.step.gz`, specify-core 9963b6df `tests/fixtures/parts/plate.step`),
//! with the expectations of specify-core's `tests/call_out.rs`
//! (`a_distance_to_a_holes_axis_is_measured_from_a_plane_along_it`,
//! `a_call_out_that_does_not_suit_its_faces_is_refused`'s distance rows) and the plate's
//! thickness, from the faces' boxes rather than their planes.

mod common;

use haecceity::Part;
use haecceity::geom::Surface;
use haecceity::measure::{
    Axis, MeasureRefusal, Plane, Target, axis, between, between_axis_values, between_values, plane,
};

fn plate() -> Part {
    haecceity::read_step_file(&common::fixtures().join("specify/plate.step.gz")).unwrap()
}

/// The plate's faces by role: its top and bottom (the planes facing up and down), a side (a
/// plane square to the bores) and the Ø8 bore.
fn roles(part: &Part) -> (usize, usize, usize, usize) {
    let facing = |z: f64| {
        (0..part.faces.len())
            .find(|&f| {
                matches!(part.faces[f].surface, Surface::Plane { .. })
                    && (part.face_normal(f, 0.0, 0.0).unwrap()[2] - z).abs() < 1e-9
            })
            .unwrap()
    };
    let side = (0..part.faces.len())
        .find(|&f| {
            matches!(part.faces[f].surface, Surface::Plane { .. })
                && part.face_normal(f, 0.0, 0.0).unwrap()[2].abs() < 1e-9
        })
        .unwrap();
    let bore = (0..part.faces.len())
        .find(|&f| {
            matches!(part.faces[f].surface, Surface::Cylinder { radius, .. } if (radius - 4.0).abs() < 1e-6)
        })
        .unwrap();
    (facing(1.0), facing(-1.0), side, bore)
}

#[test]
fn plate_distances_and_refusals_match_specify() {
    let part = plate();
    let (top, bottom, side, bore) = roles(&part);

    // The thickness: top to bottom, as the faces' boxes give it.
    let thickness = part.face_bounds(top).min[2] - part.face_bounds(bottom).min[2];
    let levels = between(&part, &[bottom], &[top]).unwrap();
    assert_eq!(levels.target, Target::Plane);
    assert!((levels.distance - thickness).abs() < 1e-9, "{levels:?}");
    assert!((levels.distance - 10.0).abs() < 1e-9);

    // The bore's axis from a side: call_out.rs's expectation, the side's level to the axis,
    // here from the side's box and the bore's box centre.
    let axis = between(&part, &[side], &[bore]).unwrap();
    assert_eq!(axis.target, Target::Axis);
    let n = axis.direction;
    let k = (0..3)
        .max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs()))
        .unwrap();
    let b = part.face_bounds(bore);
    let expected = ((b.min[k] + b.max[k]) / 2.0 - part.face_bounds(side).min[k]).abs();
    assert!(
        (axis.distance - expected).abs() <= 1e-5,
        "{axis:?} vs {expected}"
    );

    // call_out.rs's refusals, by reason.
    assert_eq!(
        between(&part, &[], &[top]),
        Err(MeasureRefusal::NoReference)
    );
    assert_eq!(
        between(&part, &[top], &[top]),
        Err(MeasureRefusal::MeasuredFromItself { face: top })
    );
    assert_eq!(
        between(&part, &[bottom], &[side]),
        Err(MeasureRefusal::TargetNotParallel { face: side })
    );
    assert_eq!(
        between(&part, &[top], &[bore]),
        Err(MeasureRefusal::AxisAcrossReference)
    );
    assert_eq!(
        between(&part, &[bore], &[top]),
        Err(MeasureRefusal::ReferenceNotFlat { face: bore })
    );
    assert_eq!(
        between(&part, &[top], &[99999]),
        Err(MeasureRefusal::NoSuchFace { face: 99999 })
    );
    assert_eq!(
        between(&part, &[top, side], &[bottom]),
        Err(MeasureRefusal::ReferenceNotParallel { face: side })
    );
    assert_eq!(
        between(&part, &[bottom], &[top, bore]),
        Err(MeasureRefusal::TargetMixed)
    );
}

/// Faces' stored values, as a caller without the part keeps them: each face's plane, and for a
/// target its plane and axis.
type Values = (
    Vec<(usize, Option<Plane>)>,
    Vec<(usize, Option<Plane>, Option<Axis>)>,
);

fn values(part: &Part, from: &[usize], to: &[usize]) -> Values {
    (
        from.iter().map(|&f| (f, plane(part, f))).collect(),
        to.iter()
            .map(|&f| (f, plane(part, f), axis(part, f)))
            .collect(),
    )
}

#[test]
fn between_values_measures_and_refuses_as_between() {
    let part = plate();
    let (top, bottom, side, bore) = roles(&part);
    // Every case above but the missing face, which values cannot name.
    let cases: [(&[usize], &[usize]); 9] = [
        (&[bottom], &[top]),
        (&[side], &[bore]),
        (&[], &[top]),
        (&[top], &[top]),
        (&[bottom], &[side]),
        (&[top], &[bore]),
        (&[bore], &[top]),
        (&[top, side], &[bottom]),
        (&[bottom], &[top, bore]),
    ];
    for (from, to) in cases {
        let expected = between(&part, from, to);
        let (f, t) = values(&part, from, to);
        assert_eq!(between_values(&f, &t), expected, "{from:?} -> {to:?}");

        // Stored as JSON and read back, the values still measure the same.
        #[cfg(feature = "json")]
        {
            let f: Vec<(usize, Option<Plane>)> =
                serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
            let t: Vec<(usize, Option<Plane>, Option<Axis>)> =
                serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
            assert_eq!(
                between_values(&f, &t),
                expected,
                "{from:?} -> {to:?} (JSON)"
            );
        }
    }
    assert!((between(&part, &[bottom], &[top]).unwrap().distance - 10.0).abs() < 1e-9);
}

/// The cylindrical faces of the plate's hole whose axis passes through (x, y): the plate's holes
/// all run along z.
fn hole(part: &Part, x: f64, y: f64) -> Vec<usize> {
    let faces: Vec<usize> = (0..part.faces.len())
        .filter(|&f| {
            axis(part, f).is_some_and(|a| {
                let foot = a.foot();
                (foot[0] - x).abs() < 1e-9 && (foot[1] - y).abs() < 1e-9
            })
        })
        .collect();
    assert!(!faces.is_empty(), "no hole at ({x}, {y})");
    faces
}

/// A centre distance on the plate (#572): its Ø6.6 holes sit at x = -30, 0, 30 and
/// y = -15, 15 (the plate's STEP), its Ø8 bore at the origin.
#[test]
fn centre_distance_between_two_holes() {
    let part = plate();
    let (top, _, side, bore) = roles(&part);
    let a = hole(&part, -30.0, -15.0);
    let b = hole(&part, 0.0, -15.0);
    let c = hole(&part, 30.0, 15.0);

    let ab = between(&part, &a, &b).unwrap();
    assert_eq!(ab.target, Target::Axis);
    assert!((ab.distance - 30.0).abs() < 1e-9, "{ab:?}");
    // From a's line toward b's: +x.
    assert!((ab.direction[0] - 1.0).abs() < 1e-12, "{ab:?}");
    assert!((ab.from_level - -30.0).abs() < 1e-9 && ab.to_level.abs() < 1e-9);
    assert!(((ab.to_level - ab.from_level) - ab.distance).abs() < 1e-12);

    let ac = between(&part, &a, &c).unwrap();
    assert!((ac.distance - 4500f64.sqrt()).abs() < 1e-9, "{ac:?}");
    let to_bore = between(&part, &c, &[bore]).unwrap();
    assert!((to_bore.distance - 1125f64.sqrt()).abs() < 1e-9);

    // Refusals for an axis reference.
    assert_eq!(
        between(&part, &a, &a),
        Err(MeasureRefusal::MeasuredFromItself { face: a[0] })
    );
    assert_eq!(
        between(&part, &[a[0], b[0]], &c),
        Err(MeasureRefusal::ReferenceNotOneAxis { face: b[0] })
    );
    assert_eq!(
        between(&part, &a, &[b[0], c[0]]),
        Err(MeasureRefusal::TargetNotOneAxis { face: c[0] })
    );
    // A flat target from an axis is refused as before: distances to flat faces run from flat
    // faces.
    assert_eq!(
        between(&part, &a, &[top]),
        Err(MeasureRefusal::ReferenceNotFlat { face: a[0] })
    );
    assert_eq!(
        between(&part, &a, &[top, b[0]]),
        Err(MeasureRefusal::ReferenceNotFlat { face: a[0] })
    );
    // A reference mixing flat and cylindrical faces is still not flat.
    assert_eq!(
        between(&part, &[side, a[0]], &b),
        Err(MeasureRefusal::ReferenceNotFlat { face: a[0] })
    );

    // between_axis_values on the faces' stored values agrees with between.
    let stored = |from: &[usize], to: &[usize]| {
        let f: Vec<(usize, Option<Axis>)> = from.iter().map(|&f| (f, axis(&part, f))).collect();
        let (_, t) = values(&part, &[], to);
        between_axis_values(&f, &t)
    };
    let cases: [(&[usize], &[usize]); 6] = [
        (&a, &b),
        (&a, &c),
        (&c, &[bore]),
        (&a, &a),
        (&a, &[b[0], c[0]]),
        (&a, &[top]),
    ];
    for (from, to) in cases {
        assert_eq!(
            stored(from, to),
            between(&part, from, to),
            "{from:?} -> {to:?}"
        );
    }
    assert_eq!(stored(&[a[0], b[0]], &c), between(&part, &[a[0], b[0]], &c));
}

#[test]
fn axis_refusals_on_values() {
    let z = [0.0, 0.0, 1.0];
    let at = |x: f64, y: f64, direction: [f64; 3]| Some(Axis::new([x, y, 0.0], direction, 3.0));
    // Parallel, the other way along the line, and from a point further up the axis.
    let m = between_axis_values(
        &[(0, at(0.0, 0.0, z))],
        &[(
            1,
            None,
            Some(Axis::new([3.0, 4.0, 7.0], [0.0, 0.0, -1.0], 5.0)),
        )],
    )
    .unwrap();
    assert_eq!(m.target, Target::Axis);
    assert!((m.distance - 5.0).abs() < 1e-12, "{m:?}");
    assert!((m.direction[0] - 0.6).abs() < 1e-12 && (m.direction[1] - 0.8).abs() < 1e-12);
    assert!(m.direction[2].abs() < 1e-12);
    // Not parallel.
    let tilted = [0.6, 0.0, 0.8];
    assert_eq!(
        between_axis_values(&[(0, at(0.0, 0.0, z))], &[(1, None, at(10.0, 0.0, tilted))]),
        Err(MeasureRefusal::AxisNotParallel)
    );
    // The same line, a point further along it.
    assert_eq!(
        between_axis_values(
            &[(0, at(0.0, 0.0, z))],
            &[(1, None, Some(Axis::new([0.0, 0.0, 12.0], z, 1.0)))]
        ),
        Err(MeasureRefusal::SameAxis)
    );
    // Reference cylinders on two lines; a reference face with no axis.
    assert_eq!(
        between_axis_values(
            &[(0, at(0.0, 0.0, z)), (2, at(1.0, 0.0, z))],
            &[(1, None, at(10.0, 0.0, z))]
        ),
        Err(MeasureRefusal::ReferenceNotOneAxis { face: 2 })
    );
    assert_eq!(
        between_axis_values(
            &[(0, at(0.0, 0.0, z)), (2, None)],
            &[(1, None, at(10.0, 0.0, z))]
        ),
        Err(MeasureRefusal::ReferenceNotOneAxis { face: 2 })
    );
    assert_eq!(
        between_axis_values(&[], &[(1, None, at(10.0, 0.0, z))]),
        Err(MeasureRefusal::NoReference)
    );
    assert_eq!(
        between_axis_values(&[(0, at(0.0, 0.0, z))], &[]),
        Err(MeasureRefusal::NoTarget)
    );
}
