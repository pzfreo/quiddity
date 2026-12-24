//! Face areas: closed-form and independently integrated cases, and every corpus face's
//! [`Part::face_mass`] area against itself with the part moved by a translation and a generic
//! rotation.
//!
//! The kernel integrates eligible STEP master trims and otherwise projects the 3D edges.

mod common;

use haecceity::step::{IDENTITY, Placement, read_step_file_placed};

/// A floor for faces too small for a relative test to mean anything.
const FLOOR: f64 = 1e-9;
/// A placement must leave every area unchanged: each boundary panel is resolved to 1e-9 of its
/// own terms, and all but one corpus face agree to 1e-12 moved (cgb203 face 51, 4.9e-12).
/// Whether this threshold holds across platforms is open (docs/history/review-2026-10-08.md).
const PLACED: f64 = 1e-9;

/// A non-round translation and 37° about a direction off every axis and diagonal.
fn motion() -> Placement {
    let t = [123.456, -78.9, 41.3];
    let n = (1.0f64 + 4.0 + 9.0).sqrt();
    let (x, y, z) = (1.0 / n, 2.0 / n, 3.0 / n);
    let (s, c) = 37f64.to_radians().sin_cos();
    let k = 1.0 - c;
    [
        [c + x * x * k, x * y * k - z * s, x * z * k + y * s, t[0]],
        [y * x * k + z * s, c + y * y * k, y * z * k - x * s, t[1]],
        [z * x * k - y * s, z * y * k + x * s, c + z * z * k, t[2]],
    ]
}

/// A rigid motion of ten metres along no axis, turned about z.
fn ten_metres() -> Placement {
    let (s, c) = 0.7f64.sin_cos();
    [[c, -s, 0., 3600.], [s, c, 0., 4800.], [0., 0., 1., 8000.]]
}

/// #769. On (u, v, z(u)), z' = P8(2u-1) P16(2u-1) vanishes at every
/// 16-point Gauss node, so the sampled area density looks constant.
fn hidden_slope(width: f64) -> haecceity::Part {
    use haecceity::brep::{Edge, Face, Loop};
    use haecceity::geom::{Curve, Surface};
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};

    // Bernstein ordinates of the integral from 0 to u, antisymmetric about 1/2.
    // Multiply the shifted Legendre ordinates (-1)^(n-i) binom(n,i) in
    // degree 24, then take prefix sums divided by 25.
    let half = [
        0.,
        245157.,
        -3023603.,
        25016673.,
        -149287047.,
        669289915.,
        -2349325965.,
        6642968535.,
        -15430839905.,
        29861339670.,
        -48619746810.,
        67054824606.,
        -78667903314.,
    ];
    let row = |v| {
        half.into_iter()
            .chain(half.into_iter().rev().map(|z| -z))
            .enumerate()
            .map(|(i, z)| [width * i as f64 / 25., v, width * z / 6128925.])
            .collect::<Vec<_>>()
    };
    let knots = [vec![0.; 26], vec![1.; 26]].concat();
    let net = row(0.)
        .into_iter()
        .zip(row(1.))
        .map(|(a, b)| vec![a, b])
        .collect();
    let spline = NurbsSurface::new(
        25,
        1,
        net,
        vec![vec![1.; 2]; 26],
        knots.clone(),
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let surface = Surface::Freeform {
        kind: "BSPLINE",
        surface: Box::new(spline),
    };
    let side = |v| Curve::Nurbs(NurbsCurve::new(25, row(v), vec![1.; 26], knots.clone()).unwrap());
    let line = |u| Curve::Line {
        origin: [width * u, 0., 0.],
        dir: [0., 1., 0.],
    };
    let edges = [
        (side(0.), (0, 1)),
        (line(1.), (1, 2)),
        (side(1.), (3, 2)),
        (line(0.), (0, 3)),
    ]
    .into_iter()
    .map(|(curve, vertices)| {
        let samples = (0..=64)
            .map(|i| curve.value(i as f64 / 64.))
            .collect::<Vec<_>>();
        Edge::new(curve, samples[0], samples[64], vertices, true, samples)
    })
    .collect();
    let boundary = Loop::new(vec![(0, true), (1, true), (2, false), (3, false)]);
    haecceity::Part::new(vec![Face::new(surface, vec![boundary])], edges, vec![])
}

#[test]
fn projected_spline_cannot_hide_slope_at_gauss_nodes() {
    // Independent high-precision integration of sqrt(1 + z'²).
    let exact = 1.001908614809;
    if let Some([area, _]) = hidden_slope(1.).face_mass(0) {
        assert!((area - exact).abs() < 1e-11, "{area}");
    }
    // Ten metres out a narrow strip needs the translated retry. This guards the half-panel check
    // there, not the retry itself: a refusal passes, a value that misses the slope does not.
    let far = hidden_slope(0.02).transformed(&ten_metres()).unwrap();
    if let Some([area, _]) = far.face_mass(0) {
        assert!((area / 0.02 - exact).abs() < 1e-9, "{area}");
    }
}

/// A graph strip over (width·u, v, height(u)) with evenly spaced Bézier `heights`, from v = 0 to
/// `length` at u = 0 and to `end` at u = 1.
fn strip(width: f64, heights: &[f64], length: f64, end: f64) -> haecceity::Part {
    use haecceity::brep::{Edge, Face, Loop};
    use haecceity::geom::{Curve, Surface};
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};

    let degree = heights.len() - 1;
    let row = |v0: f64, v1: f64| -> Vec<[f64; 3]> {
        (heights.iter().enumerate())
            .map(|(i, &z)| {
                let u = i as f64 / degree as f64;
                [width * u, v0 + (v1 - v0) * u, z]
            })
            .collect()
    };
    let knots = [vec![0.; degree + 1], vec![1.; degree + 1]].concat();
    let net = row(0., 0.).into_iter().zip(row(length, length));
    let surface = NurbsSurface::new(
        degree,
        1,
        net.map(|(a, b)| vec![a, b]).collect(),
        vec![vec![1.; 2]; degree + 1],
        knots.clone(),
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let across = |v0, v1| {
        let poles = row(v0, v1);
        Curve::Nurbs(NurbsCurve::new(degree, poles, vec![1.; degree + 1], knots.clone()).unwrap())
    };
    let along = |origin: [f64; 3]| Curve::Line {
        origin,
        dir: [0., 1., 0.],
    };
    let edges = [
        (across(0., 0.), 1., (0, 1)),
        (along([width, 0., heights[degree]]), end, (1, 2)),
        (across(length, end), 1., (3, 2)),
        (along([0., 0., heights[0]]), length, (0, 3)),
    ]
    .into_iter()
    .map(|(curve, last, vertices)| {
        let samples: Vec<_> = (0..=32)
            .map(|i| curve.value(last * i as f64 / 32.))
            .collect();
        Edge::new(curve, samples[0], samples[32], vertices, true, samples)
    })
    .collect();
    let boundary = Loop::new(vec![(0, true), (1, true), (2, false), (3, false)]);
    let surface = Surface::Freeform {
        kind: "BSPLINE",
        surface: Box::new(surface),
    };
    haecceity::Part::new(vec![Face::new(surface, vec![boundary])], edges, vec![])
}

/// #878. A strip 0.02 mm wide and 10 mm long, z = 0.01·c·u², cut obliquely at one end. In world
/// coordinates ten metres out, round-off in the partials alone exceeded the half-panel check's
/// allowance, in the first pass and in the retry.
#[test]
fn a_narrow_spline_strip_keeps_its_area_ten_metres_out() {
    let (width, length, c) = (0.02, 10., 1.5);
    let part = strip(width, &[0., 0., 0.5 * c * width], length, 8.);
    // width · ∫ (10 − 2u) √(1 + c²u²) du
    let root = (1. + c * c).sqrt();
    let exact =
        width * (length * 0.5 * (root + c.asinh() / c) - 2. * (root.powi(3) - 1.) / (3. * c * c));
    let home = part.face_mass(0).unwrap()[0];
    assert!((home / exact - 1.).abs() < 1e-12, "{home} {exact}");
    let far = part.transformed(&ten_metres()).unwrap();
    let far = far.face_mass(0).expect("ten metres out")[0];
    assert!((far / exact - 1.).abs() < 1e-9, "{far} {exact}");
}

/// A strip with one steep hump and few samples on its edges. The end edge's feet slid onto the
/// hump's other side, within the 0.05 mm a hinted search accepts. With #878's retry but without
/// the refusals of misplaced feet (#815), the strip measured 0.012 instead of 2.45, at home and
/// ten metres out. The whole strip or a refusal will do.
#[test]
fn a_steep_hump_is_not_measured_from_its_other_side() {
    let (width, length) = (0.02, 10.);
    // Independent high-precision integration of width · length · sqrt(1 + (height' / width)²).
    let exact = 2.44966659190035;
    let mut heights = [0.; 13];
    heights[2] = 20. * width;
    let part = strip(width, &heights, length, length);
    let far = part.transformed(&ten_metres()).unwrap();
    for part in [part, far] {
        if let Some([area, _]) = part.face_mass(0) {
            assert!((area / exact - 1.).abs() < 1e-9, "{area}");
        }
    }
}

/// The motions a solid's volume must ignore.
fn placements() -> [Placement; 2] {
    let mut shifted = IDENTITY;
    shifted[0][3] = 1000.0;
    shifted[1][3] = -700.0;
    [shifted, motion()]
}

/// A solid whose faces do not quite close (as most files' do not) has the same volume wherever
/// it is placed. This quarter cylinder's edges stop short of its corners, where no strip can
/// close it, so its outward area vectors leave a residue of 1.4e-6 mm². It is a sixtieth of what
/// is refused, and yet measured from the origin these motions would move the volume by more than
/// 1e-7 of it, where 1e-12 is allowed.
#[test]
fn volume_ignores_placement_when_faces_do_not_close() {
    let text = common::fixtures().join("quarter_cylinder_short_edges.step");
    let text = std::fs::read(text).unwrap();
    // The volume, and what it would be about the origin.
    let volume = |placement: &Placement| {
        let part = haecceity::step::read_step_placed(&text, placement).unwrap();
        let flux = (0..part.faces.len()).map(|f| {
            let sense = if part.faces[f].reversed { -1.0 } else { 1.0 };
            sense * part.face_mass(f).unwrap()[1]
        });
        (part.solid_mass(0).unwrap().0, flux.sum::<f64>() / 3.0)
    };
    let (unmoved, about_origin) = volume(&IDENTITY);
    // πr²h/4, less what the corners lack.
    assert!(
        (unmoved - 0.5 * std::f64::consts::PI).abs() < 1e-5,
        "{unmoved}"
    );
    for placement in placements() {
        let (moved, moved_about_origin) = volume(&placement);
        assert!(
            (moved - unmoved).abs() <= 1e-12 * unmoved,
            "{unmoved} moved {moved}"
        );
        assert!((moved_about_origin - about_origin).abs() > 1e-7 * unmoved);
    }
}

/// A cylinder's top cap tilted off its rim circle, up to 0.1 mm at 0.01 rad. Strips close it, but
/// at 0.01 rad they are 1/471 of its area, just over the 1/500 they may be, and the volume is
/// refused wherever the solid is placed, as at 0.02 rad, 1/236; at 0.009 and 0.002 rad they are
/// 1/523 and 1/2,356, and it is published.
#[test]
fn a_tilted_cap_is_refused_alike_in_every_placement() {
    let text = std::fs::read_to_string(common::fixtures().join("rejected_cylinder.step")).unwrap();
    for (tilted, published) in [
        ("#46 = DIRECTION('',(0.0199986667,0.,0.9998000067));", false),
        ("#46 = DIRECTION('',(0.0099998333,0.,0.99995));", false),
        ("#46 = DIRECTION('',(0.0089998785,0.,0.9999595003));", true),
        ("#46 = DIRECTION('',(0.0019999987,0.,0.999998));", true),
    ] {
        let text = text.replace("#46 = DIRECTION('',(0.,0.,1.));", tilted);
        assert!(text.contains(tilted));
        let part = |placement: &Placement| {
            haecceity::step::read_step_placed(text.as_bytes(), placement).unwrap()
        };
        // πr²h, published or not.
        let want = std::f64::consts::PI * 2000.0;
        for placement in [&[IDENTITY][..], &placements()].concat() {
            let part = part(&placement);
            let (volume, _) = part.solid_mass_open_ok(0).unwrap();
            assert!((volume - want).abs() <= 1e-12 * want, "{volume}");
            let answer = part.solid_mass(0).map(|m| m.0);
            assert_eq!(answer, published.then_some(volume));
        }
    }
}

/// A face whose edge runs just outside its B-spline surface's side u = 0 and crosses a knot
/// line there: the foot points are held on the side, where the second partials jump at the
/// knot. `held_side_knot.step`: S(u, v) = (10u, Y(v) + 5u, Z(v)), (Y, Z) quadratic with a knot
/// at v = 1/2, the face's region [0, 1/2] × [0.2, 0.8] with its u = 0 side drawn 0.01 outside
/// (and 0.05 along y, so the knot crossing is not at a knot of the edge's own curve). Its area
/// is ½ ∫ |(10, 5, 0) × (0, Y', Z')| dv, here by Simpson's rule on each polynomial piece. A
/// split placed where the inversion's own parameter (not the foot point's) crosses the knot, or
/// a difference straddling it, left 8e-10 of the area out (1e-8 on cgb242 face 546).
#[test]
fn held_side_crossing_a_knot_line() {
    // C'(v): linear from (12, 16) to (8, −6) on [0, ½], back to (12, 16) on [½, 1].
    let (q0, q1) = ([12.0, 16.0], [8.0, -6.0]);
    let speed = |v: f64| {
        let s = if v < 0.5 { 2.0 * v } else { 2.0 - 2.0 * v };
        let (y, z) = (q0[0] + (q1[0] - q0[0]) * s, q0[1] + (q1[1] - q0[1]) * s);
        0.5 * (100.0 * y * y + 125.0 * z * z).sqrt()
    };
    let simpson = |a: f64, b: f64| {
        let n = 20_000;
        let h = (b - a) / n as f64;
        let inner: f64 = (1..n)
            .map(|k| speed(a + k as f64 * h) * if k % 2 == 1 { 4.0 } else { 2.0 })
            .sum();
        h / 3.0 * (speed(a) + inner + speed(b))
    };
    let want = simpson(0.2, 0.5) + simpson(0.5, 0.8);
    let text = std::fs::read(common::fixtures().join("held_side_knot.step")).unwrap();
    for placement in [IDENTITY, motion()] {
        let part = haecceity::step::read_step_placed(&text, &placement).unwrap();
        let got = part.face_mass(0).unwrap()[0];
        assert!((got - want).abs() <= 1e-12 * want, "{got} vs {want}");
    }
}

/// A face whose own seam is not its closed B-spline surface's seam (cgb217 face 29): in
/// `rotated_seam_band.step` a rational B-spline cylinder (r 4, closed at u = 0 on +x) carries
/// the band z ∈ [−3, 3] with its seam edge at 45°, so both circles cross the surface's seam
/// mid-edge. The walk unwraps across it: area 2π·4·6, flux of the position vector r × area.
#[test]
fn rotated_seam_on_a_closed_bspline_surface() {
    let want = 48.0 * std::f64::consts::PI;
    let text = std::fs::read(common::fixtures().join("rotated_seam_band.step")).unwrap();
    for placement in [IDENTITY, motion()] {
        let part = haecceity::step::read_step_placed(&text, &placement).unwrap();
        let [area, flux] = part.face_mass(0).expect("integrated");
        assert!((area - want).abs() <= 1e-12 * want, "{area} vs {want}");
        if placement == IDENTITY {
            assert!((flux - 4.0 * want).abs() <= 1e-12 * want, "{flux}");
        }
        // The trimming domain unwraps the same way: the band is every u for v in [0.2, 0.8]
        // (z from −3 to 3 of −5 to 5), on either side of both seams.
        let domain = part.domain(0).unwrap();
        for u in [0.0, 0.05, 0.124, 0.126, 0.5, 0.95, 1.0] {
            assert!(domain.contains(u, 0.5), "u {u}");
            assert!(
                !domain.contains(u, 0.1) && !domain.contains(u, 0.9),
                "u {u}"
            );
        }
    }
}

/// A foot point that leaves a held side between an edge's end and the quadrature node beside
/// it (cgb203 face 3, 2.3e-4 of its area). `late_turn.step`: the flat B-spline square
/// S(u, v) = (10u, 10v, 0) carries (−1, 2), (0.001, 8), (5, 8), (5, 2), whose first side runs
/// outside u = 0 and enters the square 1e-3 of its length before its end; the region its foot
/// points bound is that quadrilateral clipped to x ≥ 0.
#[test]
fn foot_point_turning_next_to_an_edge_end() {
    let y = 2.0 + 6.0 / 1.001;
    let clipped = [(0.0, 2.0), (0.0, y), (0.001, 8.0), (5.0, 8.0), (5.0, 2.0)];
    let want = 0.5
        * (0..5)
            .map(|k| {
                let (a, b) = (clipped[k], clipped[(k + 1) % 5]);
                a.0 * b.1 - b.0 * a.1
            })
            .sum::<f64>()
            .abs();
    let text = std::fs::read(common::fixtures().join("late_turn.step")).unwrap();
    for placement in [IDENTITY, motion()] {
        let part = haecceity::step::read_step_placed(&text, &placement).unwrap();
        let got = part.face_mass(0).unwrap()[0];
        assert!((got - want).abs() <= 1e-12 * want, "{got} vs {want}");
    }
}

/// Every corpus face's area is non-negative and the same with the part moved.
#[test]
fn corpus_face_areas_ignore_placement() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let files: Vec<String> = common::load("corpus.json")["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["file"].as_str().unwrap().to_owned())
        .collect();
    let problems: Vec<String> = common::parallel::map(&files, |file| {
        let path = dir.join(file);
        let part = read_step_file_placed(&path, &IDENTITY).unwrap();
        let moved = read_step_file_placed(&path, &motion()).unwrap();
        let mut problems = Vec::new();
        for f in 0..part.faces.len() {
            let got = part.face_mass(f).map(|m| m[0]);
            let placed = moved.face_mass(f).map(|m| m[0]);
            if got.is_some_and(|g| g < 0.0) {
                problems.push(format!("{file} face {f}: negative area {got:?}"));
            }
            let same = match (got, placed) {
                (Some(a), Some(b)) => (a - b).abs() <= PLACED * a.abs().max(b.abs()) + FLOOR,
                (None, None) => true,
                _ => false,
            };
            if !same {
                problems.push(format!("{file} face {f}: area {got:?}, moved {placed:?}"));
            }
        }
        problems
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
