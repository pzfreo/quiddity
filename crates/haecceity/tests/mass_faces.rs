//! Seamless periodic bands and refusal of moments from incomplete mass integrals.
mod common;

use haecceity::{geom, step::read_step_file};

fn relative(got: f64, want: f64, tolerance: f64) {
    assert!(
        (got - want).abs() <= tolerance * want.abs(),
        "{got} vs {want}: relative error {}",
        (got - want) / want
    );
}

#[test]
fn nist_stc_10_closed_spline_rims() {
    let part =
        read_step_file(&common::fixtures().join("ap242/nist/nist_stc_10_asme1_ap242-e2.stp.gz"))
            .unwrap();
    // Seven cylinders that once had no mass, and four adjoining faces that had wrong positive
    // areas: each has a mass, and its moments carry the same area.
    for face in [60, 61, 62, 63, 66, 69, 75, 93, 96, 99, 100] {
        let mass = part
            .face_mass(face)
            .unwrap_or_else(|| panic!("face {face}"));
        relative(part.face_moments(face).unwrap().area, mass[0], 2e-6);
    }
    let (volume, area) = part.solid_mass(0).unwrap();
    // CAx-IF validation properties recorded in the STEP file, before export rounding.
    relative(volume, 188312.244641244, 1e-5);
    relative(area, 48486.2744665371, 1e-5);
    let (moment_volume, centre) = part.volume_centroid().unwrap();
    relative(moment_volume, volume, 1e-6);
    let diagonal = geom::dist(part.bounds().min, part.bounds().max);
    // STEP CAx-IF geometric validation centroid, CARTESIAN_POINT #11538.
    let reference = [84.0076805122325, 14.6087293037364, 37.4990364132354];
    assert!(geom::dist(centre, reference) < 1e-6 * diagonal);
}

#[test]
fn nist_ftc_11_torus_band_across_minor_seam() {
    let part =
        read_step_file(&common::fixtures().join("ap242/nist/nist_ftc_11_asme1_ap242-e3.stp.gz"))
            .unwrap();
    // Face #1195: its moments carry its mass's area.
    let area = part.face_mass(3).unwrap()[0];
    relative(part.face_moments(3).unwrap().area, area, 1e-12);
    let domain = part.domain(3).unwrap();
    // The region is v ∈ [3.47922…, 2π], rather than its complementary band.
    for u in [0.2, 2.0, 5.9] {
        assert!(domain.contains(u, 5.0));
        assert!(domain.contains(u, 5.0 - std::f64::consts::TAU));
        assert!(!domain.contains(u, 1.0));
    }
    let (volume, _) = part.solid_mass(0).unwrap();
    let (moment_volume, _) = part.volume_centroid().unwrap();
    relative(moment_volume, volume, 1e-5);
}

fn collapsed_cylinder() -> haecceity::Part {
    let source = read_step_file(&common::fixtures().join("rejected_cylinder.step")).unwrap();
    let mut faces = source.faces;
    let geom::Surface::Cylinder { radius, .. } = &mut faces[0].surface else {
        panic!("cylinder side")
    };
    *radius = 0.0;
    // Import can already have queried the original side to prove shell orientation.
    haecceity::Part::new(faces, source.edges, source.solids)
}

#[test]
fn moments_require_every_mass_integral() {
    // The collapsed side has zero mass; the other two faces have nonzero flux and moments.
    let part = collapsed_cylinder();
    assert!(part.face_mass(0).is_none());
    assert!(part.solid_mass(0).is_none());
    assert!(part.solid_inertia(0).is_none());
    assert!(part.volume_centroid().is_none());
    assert!(part.face_moments(0).is_none());
    assert!(part.face_projected_moments(0, [1.0, 0.0, 0.0]).is_none());
}

/// Publishing mass from a moment pass preserves the standalone quadrature, including its
/// independent refinement. Exercise periodic bands, held sides, knots and near-end corners.
#[test]
fn mass_cache_is_independent_of_moment_query_order() {
    for name in [
        "ap242/nist/nist_stc_10_asme1_ap242-e2.stp.gz",
        "ap242/nist/nist_ftc_11_asme1_ap242-e3.stp.gz",
        "held_side_knot.step",
        "late_turn.step",
        "rotated_seam_band.step",
    ] {
        let path = common::fixtures().join(name);
        let standalone = read_step_file(&path).unwrap();
        let expected: Vec<_> = (0..standalone.faces.len())
            .map(|f| standalone.face_mass(f))
            .collect();
        for first in 0..3 {
            let part = read_step_file(&path).unwrap();
            if first == 0 {
                let cold = part.volume_centroid();
                if !part.solids.is_empty() {
                    assert_eq!(part.volume_centroid(), cold, "{name}: cache warm-up");
                }
            } else {
                let faces: Vec<usize> = if name.contains("stc_10") {
                    vec![60, 61, 62, 63, 66, 69, 75, 93, 96, 99, 100]
                } else if name.contains("ftc_11") {
                    vec![3]
                } else {
                    (0..part.faces.len()).collect()
                };
                for face in faces {
                    if first == 1 {
                        let _ = part.face_moments(face);
                    } else {
                        let _ = part.face_projected_moments(face, [0.0, 0.0, 1.0]);
                    }
                }
            }
            for (face, want) in expected.iter().enumerate() {
                assert_eq!(
                    part.face_mass(face),
                    *want,
                    "{name} face {face}, first {first}"
                );
            }
        }
    }
}

#[test]
fn cold_moments_refuse_missing_mass_before_any_mass_query() {
    for first in 0..3 {
        let part = collapsed_cylinder();
        match first {
            0 => assert!(part.volume_centroid().is_none()),
            1 => assert!(part.face_moments(0).is_none()),
            _ => assert!(part.face_projected_moments(0, [1.0, 0.0, 0.0]).is_none()),
        }
        assert!(part.face_mass(0).is_none());
    }
}

#[test]
fn concurrent_moment_and_mass_queries_publish_the_same_mass() {
    let path = common::fixtures().join("held_side_knot.step");
    let standalone = read_step_file(&path).unwrap();
    let want = standalone.face_mass(0);
    let part = read_step_file(&path).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = part.volume_centroid();
        });
        scope.spawn(|| {
            let _ = part.face_moments(0);
        });
        scope.spawn(|| {
            let _ = part.face_projected_moments(0, [0.0, 0.0, 1.0]);
        });
        scope.spawn(|| {
            assert_eq!(part.face_mass(0), want);
        });
    });
    assert_eq!(part.face_mass(0), want);
}

// Synthetic exact torus: R=10, r=2. Both bands span 4.2 > π and cross a seam.
// The rectangular UV hole lies 3.6..3.8 radians from the first rim: placing it nearest
// that rim chooses the wrong period; it must be placed nearest the band's midpoint.
fn torus_band_with_hole(winds_u: bool, reversed: bool) -> haecceity::Part {
    use geom::{Curve, Frame, Surface};
    use haecceity::brep::{Edge, Face, Loop};
    use std::f64::consts::TAU;

    let frame = Frame::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let mut edges = Vec::new();
    // Isoparametric curves of S(u,v)=((10+2cos v)cos u,(10+2cos v)sin u,2sin v).
    let mut arc = |vary_u: bool, fixed: f64, a: f64, b: f64, closed: bool| {
        let curve = if vary_u {
            Curve::Circle {
                frame: {
                    let mut built = frame;
                    built.origin = [0.0, 0.0, 2.0 * fixed.sin()];
                    built
                },
                radius: 10.0 + 2.0 * fixed.cos(),
            }
        } else {
            let (s, c) = fixed.sin_cos();
            Curve::Circle {
                frame: Frame::new(
                    [10.0 * c, 10.0 * s, 0.0],
                    [c, s, 0.0],
                    [0.0, 0.0, 1.0],
                    [s, -c, 0.0],
                ),
                radius: 2.0,
            }
        };
        let start = curve.value(a);
        let end = if closed { start } else { curve.value(b) };
        let same_sense = b > a;
        let samples = haecceity::sampling::sample_edge(&curve, start, end, same_sense, closed);
        let e = edges.len();
        edges.push(Edge::new(
            curve,
            start,
            end,
            (2 * e, 2 * e + usize::from(!closed)),
            same_sense,
            samples,
        ));
        (e, true)
    };
    let turn = if winds_u == reversed { -TAU } else { TAU };
    let low = arc(winds_u, 5.4, 0.0, turn, true);
    let high = arc(winds_u, 9.6, 0.0, -turn, true);
    let (u0, u1, v0, v1) = if winds_u {
        (TAU - 0.2, TAU + 0.3, 9.0, 9.2)
    } else {
        (9.0, 9.2, TAU - 0.2, TAU + 0.3)
    };
    let mut hole = vec![
        arc(true, v0, u0, u1, false),
        arc(false, u1, v0, v1, false),
        arc(true, v1, u1, u0, false),
        arc(false, u0, v1, v0, false),
    ];
    for (i, &(edge, _)) in hole.iter().enumerate() {
        edges[edge].vertices = (4 + i, 4 + (i + 1) % 4);
    }
    // A hole runs clockwise on a forward face, anticlockwise on a reversed face.
    if !reversed {
        hole.reverse();
        for (_, forward) in &mut hole {
            *forward = false;
        }
    }
    haecceity::Part::new(
        vec![{
            let mut built = Face::new(
                Surface::Torus {
                    frame,
                    major: 10.0,
                    minor: 2.0,
                },
                vec![Loop::new(vec![low]), Loop::new(vec![high]), Loop::new(hole)],
            );
            built.reversed = reversed;
            built
        }],
        edges,
        Vec::new(),
    )
}

fn check_wide_torus_band(winds_u: bool) {
    use std::f64::consts::TAU;
    // ∫∫ r(R+r cos v) du dv, including the rectangular hole's exact area.
    let area =
        |du: f64, v0: f64, v1: f64| du * 2.0 * (10.0 * (v1 - v0) + 2.0 * (v1.sin() - v0.sin()));
    let expected = if winds_u {
        area(TAU, 5.4, 9.6) - area(0.5, 9.0, 9.2)
    } else {
        area(9.6 - 5.4, 0.0, TAU) - area(0.2, TAU - 0.2, TAU + 0.3)
    };
    for reversed in [false, true] {
        let part = torus_band_with_hole(winds_u, reversed);
        let loops = part.uv_loops(0).unwrap();
        for lp in &loops[..2] {
            assert_eq!((lp.winds_u, lp.winds_v), (winds_u, !winds_u));
        }
        assert!(!loops[2].winds_u && !loops[2].winds_v);
        relative(part.face_mass(0).unwrap()[0], expected, 1e-12);
        relative(part.face_moments(0).unwrap().area, expected, 1e-12);
        let domain = part.domain(0).unwrap();
        // (coordinate around the band, coordinate across it). Inside points include
        // the far end of the >π band, and points on either side of the winding seam.
        for (around, across, inside) in [
            (2.0, 5.6, true),
            (2.0, 9.4, true),
            (2.0, 4.0, false),
            (0.0, 9.1, false),
            (TAU + 0.1, 9.1, false),
            (TAU - 0.3, 9.1, true),
            (0.4, 9.1, true),
        ] {
            let (u, v) = if winds_u {
                (around, across)
            } else {
                (across, around)
            };
            for (du, dv) in [(0.0, 0.0), (TAU, -TAU)] {
                assert_eq!(
                    domain.contains(u + du, v + dv),
                    inside,
                    "winds_u={winds_u} reversed={reversed} ({u}, {v}) + ({du}, {dv})"
                );
            }
        }
    }
}

#[test]
fn wide_u_winding_torus_band_with_hole_and_reversed_face() {
    check_wide_torus_band(true);
}

#[test]
fn wide_v_winding_torus_band_with_hole_and_reversed_face() {
    check_wide_torus_band(false);
}

/// S(u,v) = (1e8, 1e8*u, v), u in [0,1e-7], v in [0,1]. The
/// 10-by-1 rectangle is regular despite its very different parameter scales.
#[test]
fn narrow_parameter_sheet_has_analytic_area() {
    let part = read_step_file(&common::fixtures().join("parts/2fe0e2383b80a0b8.step.gz")).unwrap();
    assert!(part.solids.is_empty());
    // OCP 8.0.1.1, BRepGProp::SurfaceProperties, adaptive eps=1e-9; sole face.
    relative(part.face_mass(0).unwrap()[0], 10.0, 1e-6);
    relative(part.face_moments(0).unwrap().area, 10.0, 1e-6);
    relative(part.face_mass(0).unwrap()[1], 1e9, 1e-6);
}

/// #622: a pit one control point deep in a dense B-spline top face, narrower than the spacing
/// of the face's samples, is measured, and a void poking into it is refused. The pit's volume
/// is the control point's depth times the integral of its basis product, (40/57 mm)².
#[test]
fn a_narrow_pit_in_a_spline_face_is_measured_and_a_void_crossing_it_refused() {
    let part = read_step_file(&common::fixtures().join("bspline_pit.step.gz")).unwrap();
    let (volume, _) = part.solid_mass(0).unwrap();
    relative(volume, 64000.0 - 33.75 * (40.0f64 / 57.0).powi(2), 1e-12);
    let crossed =
        read_step_file(&common::fixtures().join("bspline_pit_void_cross.step.gz")).unwrap();
    assert_eq!(crossed.solid_mass(0), None);
}

/// #629: a bicubic face with a C0 knot (multiplicity 3, or #649 a double one whose two control
/// rows coincide, or #657 nearly coincide) across v, the outer parameter of its boundary integral, has the area of an independent tensor Gauss–Legendre quadrature per knot
/// span (24 points, 8 sub-panels; 4 sub-panels agree to 7e-14).
#[test]
fn a_c0_knot_across_the_outer_parameter_keeps_the_exact_area() {
    for (name, want, tolerance) in [
        ("bspline_kink_v.step.gz", 23.250386198258425, 1e-12),
        ("bspline_kink_v_flat.step.gz", 2.4213967365234996, 1e-12),
        // Folded back on itself at the crease, its other sheet within 3e-4 of the boundary:
        // how close each side's inversion lands does not tell which side a point is on.
        ("bspline_fold_rational.step.gz", 2.03964895830801, 1e-12),
        // #649: a 5° crease made from two coincident control rows at a double knot, not a
        // knot of full multiplicity (72% too little before).
        (
            "bspline_crease_coincident.step.gz",
            2.2941991863922766,
            1e-12,
        ),
        // #657: the same crease with no two rows coinciding: 1e-9 of the net apart, and one
        // column 0.01 mm further (72% too little before). The reference is graded toward v = 0.5.
        ("bspline_crease_near.step.gz", 2.296556916518097, 1e-12),
        // #667: a 30° near-coincident crease with weights over 0.01–100 and no pcurves. Its
        // side u = 1 was held at both corners for 1e-12 of v, and lost those strips (4.0e-10
        // too little before); it is now 1.6e-12 low, as its integrand's 1.8e-12 round-off allows.
        ("bspline_crease_rational.step.gz", 2.241714496006074, 3e-12),
    ] {
        let part = read_step_file(&common::fixtures().join(name)).unwrap();
        relative(part.face_mass(0).unwrap()[0], want, tolerance);
    }
}

fn check_rational_rectangle(rows: &[(f64, f64)], knots: Vec<f64>) {
    use haecceity::brep::{Edge, Face, Loop};
    use haecceity::geom::{Curve, Surface};
    use haecceity::nurbs::NurbsSurface;

    let points = [[0., 0., 3.], [4., 0., 3.], [4., 2., 3.], [0., 2., 3.]];
    let surface = NurbsSurface::new(
        1,
        1,
        rows.iter()
            .map(|&(x, _)| vec![[x, 0., 3.], [x, 2., 3.]])
            .collect(),
        rows.iter().map(|&(_, weight)| vec![weight; 2]).collect(),
        knots,
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let edges = (0..4)
        .map(|i| {
            let j = (i + 1) % 4;
            let (start, end) = (points[i], points[j]);
            Edge::new(
                Curve::Line {
                    origin: start,
                    dir: geom::sub(end, start),
                },
                start,
                end,
                (i, j),
                true,
                vec![start, end],
            )
        })
        .collect();
    let face = {
        let mut built = Face::new(
            Surface::Freeform {
                kind: "BSPLINE",
                surface: Box::new(surface),
            },
            vec![Loop::new((0..4).map(|i| (i, true)).collect())],
        );
        built.reversed = false;
        built
    };
    let part = haecceity::Part::new(vec![face], edges, vec![]);
    let [area, flux] = part.face_mass(0).unwrap();
    relative(area, 8., 1e-11);
    relative(flux, 24., 1e-11);
    let moments = part.face_moments(0).unwrap();
    assert!(geom::dist(moments.centroid, [2., 1., 3.]) < 1e-11);
}

#[test]
fn rational_parameter_stretch_preserves_rectangle_integrals() {
    // S(u,v) = (4u/(10 - 9u), 2v, 3). Its edges and all physical
    // integrals are those of a 4-by-2 rectangle despite the rational u rate.
    check_rational_rectangle(&[(0., 10.), (4., 1.)], vec![0., 0., 1., 1.]);
}

#[test]
fn a_clustered_linear_knot_span_keeps_its_share_of_the_rectangle() {
    check_rational_rectangle(
        &[(0., 1.), (1., 1.), (3., 2.), (4., 2.)],
        vec![0., 0., 0.5, 0.5 + 2f64.powi(-36), 1., 1.],
    );
}

/// Independent polygonal Green integrals on a cylinder, with explicit gap closure.
/// Refining these boundary samples converges independently of mass.rs's quadrature,
/// corner/knot splitting, primitive reference and loop placement.
fn cylinder_green(part: &haecceity::Part, face: usize, n: usize) -> (f64, f64) {
    let fc = &part.faces[face];
    let geom::Surface::Cylinder { radius, .. } = fc.surface else {
        panic!("cylinder")
    };
    assert_eq!(fc.loops.len(), 1);
    let mut points: Vec<(f64, f64)> = Vec::new();
    for &(e, forward) in &fc.loops[0].edges {
        let ed = &part.edges[e];
        let (mut a, mut b) = haecceity::sampling::edge_interval(
            &ed.curve,
            ed.start,
            ed.end,
            ed.same_sense,
            ed.is_closed(),
        );
        if !forward {
            std::mem::swap(&mut a, &mut b);
        }
        for k in 0..=n {
            let t = a + (b - a) * k as f64 / n as f64;
            let (mut u, v) = fc.surface.parameters(ed.curve.value(t), None).unwrap();
            if let Some(previous) = points.last() {
                u = geom::nearest_turn(u, previous.0);
            }
            points.push((u, v));
        }
    }
    points.push(points[0]);
    let mut h = 0.0;
    let mut g = 0.0;
    for w in points.windows(2) {
        h -= radius * (w[0].1 + w[1].1) / 2.0 * (w[1].0 - w[0].0);
        g += radius * (w[0].0 + w[1].0) / 2.0 * (w[1].1 - w[0].1);
    }
    (h.abs(), g.abs())
}

#[test]
fn varying_pitch_sweep_closes_open_uv_wires() {
    let part =
        read_step_file(&common::fixtures().join("modelled_threads/varying_pitch_sweep.step.gz"))
            .unwrap();
    // The faces' pcurve wires are open; closing them, both Green paths agree with the
    // projected-boundary integrals.
    for (face, closed) in [
        (4, 98.17068665143155),
        (7, 34.08103140997729),
        (8, 30.228167268731845),
        (17, 152.81565932170744),
        (20, 32.47342792581202),
    ] {
        let mass = part.face_mass(face).unwrap();
        relative(mass[0], closed, 1e-9);
        relative(part.face_moments(face).unwrap().area, closed, 1e-9);
        if matches!(part.faces[face].surface, geom::Surface::Cylinder { .. }) {
            for n in [1024, 4096] {
                let (h, g) = cylinder_green(&part, face, n);
                relative(h, closed, 1e-6);
                relative(g, closed, 1e-6);
            }
        }
        // For spline faces 4/17, projecting the exact 3D curves converges to
        // 98.1706866503/152.8156593289 at 10,000 boundary panels.
    }
    let (volume, area) = part.solid_mass(0).unwrap();
    // Independent UV strips on face 2 (#576), assembled from the trimmed
    // STEP master pcurves, give area 152.81565409318 mm². Substituting its
    // flux and first-moment tensors changes the master solid centroid by
    // 7.1e-13 mm. The projected boundary gives 152.8157192874 mm² there.
    assert!(
        (volume - 2429.5059912910024).abs() <= 1e-6 * 105.69257968032434,
        "{volume}"
    );
    assert!(
        (area - 1499.6392168407274).abs() <= 1e-6 * 31.704345650956384,
        "{area}"
    );
    let (v, c) = part.volume_centroid().unwrap();
    relative(v, 2429.508722080353, 1e-9);
    assert!(
        geom::dist(
            c,
            [
                2.1062804706439307e-5,
                3.1714680413300244e-8,
                3.9991386278060883
            ]
        ) < 1e-9
    );
}

#[test]
fn truck_master_shaft_has_outward_mass_and_exact_caps() {
    let part = read_step_file(&common::fixtures().join("truck_master_shaft_hole.step.gz")).unwrap();
    assert_eq!(
        part.input_repairs(),
        ["solid 0: mixed face senses repaired (20 faces)"]
    );
    // The four shaft quarter cylinders are 300π each.
    for face in 0..4 {
        relative(
            part.face_mass(face).unwrap()[0],
            300.0 * std::f64::consts::PI,
            1e-6,
        );
    }
    // The exact circular 3D rims bound quarter disks; independent 3D-boundary integration
    // converges to these analytic values.
    for (faces, exact) in [
        (&[4, 5, 6, 7][..], 225.0 * std::f64::consts::PI / 4.0),
        (&[11, 12, 13, 18][..], 25.0 * std::f64::consts::PI),
    ] {
        for &face in faces {
            relative(part.face_mass(face).unwrap()[0], exact, 1e-12);
            relative(part.face_moments(face).unwrap().area, exact, 1e-12);
        }
    }
    // Off-surface bore intersection curves (up to 0.12 mm) make the shaft volume
    // intrinsically ambiguous by about 2e-4; analytic design intent is 46139.110 mm³.
    // These pins specify this quadrature's convention, not that geometric uncertainty:
    // the faces' copies of those curves closed by the strips to the curves themselves (#670;
    // as an open shell, the volume read 46140.658 about the vertices' mean and 46140.380
    // about the centroid, the centroid 1.3e-4 off the shaft's axis, now 7e-7).
    // The strips took the feet's motion to first order in their width until they ran from the
    // faces' own feet: the shell was 3.9e-3 mm² open, and its volume 46139.13366 about one point
    // and 46139.13164 about the other. Now it is 7e-10 mm² open, and the two agree. The 16
    // strips along those curves were checked from the file's own curves and surfaces, outside
    // the kernel: 0.023 mm³ off in all before, 3e-10 mm³ since.
    let (volume, area) = part.solid_mass(0).unwrap();
    assert!(
        (volume - 46139.11558182846).abs() <= 1e-6 * 5.187457999658829,
        "{volume}"
    );
    assert!(
        (area - 9333.356287385335).abs() <= 1e-6 * 0.3052675857500873,
        "{area}"
    );
    let (v, c) = part.volume_centroid().unwrap();
    relative(v, 46139.11558183138, 1e-9);
    assert!(
        geom::dist(
            c,
            [
                39.35969236166761,
                4.9615482083765907e-8,
                -7.294061888689856e-7
            ]
        ) < 1e-9
    );
}

/// Face moments and the solid's volume and centroid share one integration per face; neither
/// depends on which is asked first, and both keep the values the two separate integrations
/// gave (pinned from before they were shared, to round-off; the volume and centroid since with
/// the strips closing the faces' copies of its edges, #670, and running from the faces' own
/// feet: the shell, 2.0e-5 mm² open before, is 2e-9 mm² open, and the volume moved by 1.4e-4 mm³,
/// 8e-10 of it, to where [`Part::solid_mass`] has it too, 4.6e-5 mm³ away before).
#[test]
fn face_moments_and_volume_centroid_share_one_integration() {
    let path = common::fixtures().join("ap242/nist/nist_stc_10_asme1_ap242-e2.stp.gz");
    let fresh = || read_step_file(&path).unwrap();
    let moments_first = fresh();
    let all: Vec<_> = (0..moments_first.faces.len())
        .map(|f| moments_first.face_moments(f))
        .collect();
    let centroid_first = fresh();
    let (volume, centre) = centroid_first.volume_centroid().unwrap();
    assert_eq!(moments_first.volume_centroid(), Some((volume, centre)));
    for (face, want) in all.iter().enumerate() {
        assert_eq!(centroid_first.face_moments(face), *want, "face {face}");
    }
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs().max(1.0);
    assert!(close(volume, 188312.8721362536));
    let (alone, _) = fresh().solid_mass(0).unwrap();
    assert!((alone - volume).abs() <= 1e-6, "{alone} {volume}");
    for (a, b) in centre
        .iter()
        .zip([84.00768957460282, 14.608748837743839, 37.49901334208547])
    {
        assert!(close(*a, b), "{centre:?}");
    }
    let m = all[0].unwrap();
    assert!(close(m.area, 908.0473234821043));
    assert!(close(m.centroid[1], 15.946107488877757));
    assert!(close(m.second_moments[2][2], 392675.6831400961));
}

/// Whole spheres and closed splines with only seams have no material boundary.
/// Trimmed spheres must measure the correct side of each wire, including pole crossings.
#[test]
fn spherical_solid_measurements() {
    let dir = common::fixtures().join("brep-conformance");
    // Springrep 2.1.0 references. OCP 7.8 independently checked the whole
    // sphere, lens, box, split sphere and box with spindle caps.
    // For the stretched sphere, the volume and centre also follow from the affine
    // image of the unit ball. Integrating the cofactor of the affine map on the
    // unit sphere independently gives 20.704519167 mm².
    let cases = [
        (
            "whole_sphere",
            13.351809032195062,
            27.21724729010468,
            [-0.8499371627996487, 0.8735405104041485, -0.5747470776814828],
        ),
        (
            "sphere_lens",
            168.69167170610382,
            147.80770375090304,
            [2.099302740899602, 0.0, 0.0],
        ),
        (
            "thin_sphere_lens",
            1.1265494515087496e-9,
            0.0005090673797033365,
            [8.85186604602571, 0.0, 0.0],
        ),
        (
            "thin_sphere_cap",
            1.873084924608645e-9,
            0.000890187686229883,
            [0.0, 0.0, 8.416579384147722],
        ),
        (
            "spherical_box_face",
            553.5097156185955,
            432.0964256877111,
            [4.641539450109799; 3],
        ),
        (
            "spherical_box_with_spindle_caps",
            724.2581849459086,
            434.60950816900345,
            [3.285673925252643, 3.3354995618978527, 2.703472885135289],
        ),
        (
            "split_sphere",
            36.601431000072196,
            54.3796195809381,
            [-1.0872940416786603, 0.1700865678534731, 2.604665400579255],
        ),
        (
            "stretched_sphere",
            7.469846875521929,
            20.70451916683961,
            [-42.23533492325782, 47.10542502072179, 37.7400811722552],
        ),
    ];
    let mut failures = Vec::new();
    for (name, volume, area, centre) in cases {
        let path = dir.join(format!("{name}.step.gz"));
        let part = read_step_file(&path).unwrap();
        // Express volume, area, and centroid errors as lengths in mm.
        let tolerance = if name.starts_with("thin_") {
            1e-9
        } else {
            1e-7
        };
        let mut check = |label: &str, part: &haecceity::Part, centre, centre_tolerance| {
            assert_eq!(part.solids.len(), 1, "{name} {label}");
            let mass = part.solid_mass(0);
            let centroid = part.volume_centroid();
            if !mass.is_some_and(|(v, a)| {
                (v - volume).abs() <= tolerance * area
                    && (a - area).abs() <= tolerance * area.sqrt()
            }) || !centroid.is_some_and(|(v, c)| {
                (v - volume).abs() <= tolerance * area && geom::dist(c, centre) <= centre_tolerance
            }) {
                failures.push(format!(
                    "{name} {label}: mass {mass:?}, volume/centroid {centroid:?}"
                ));
            }
        };
        check("as written", &part, centre, tolerance);

        if name == "spherical_box_with_spindle_caps" {
            let bytes =
                haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap())
                    .unwrap();
            let step = std::str::from_utf8(&bytes).unwrap();
            let mut selected = step.to_owned();
            for (from, to) in [
                (
                    "#348=SURFACE_CURVE('',#205,(#341,#347),.CURVE_3D.);",
                    "#348=SURFACE_CURVE('',#205,(#341,#347),.PCURVE_S2.);",
                ),
                (
                    "#342=CARTESIAN_POINT('',(0.0,1.5707963267948966));",
                    "#342=CARTESIAN_POINT('',(0.0,1.5707963467948966));",
                ),
            ] {
                assert_eq!(selected.matches(from).count(), 1);
                selected = selected.replace(from, to);
            }
            let part = haecceity::read_step(selected.as_bytes()).unwrap();
            let face = (0..part.faces.len())
                .find(|&f| part.face_source(f).unwrap().entity == 2072)
                .unwrap();
            let geom::Surface::Torus { major, minor, .. } = part.faces[face].surface else {
                panic!("expected spindle cap");
            };
            // Full u sweep from the selected latitude to the collapsed pole.
            let rim: f64 = 1.5707963467948966;
            let pole = (-major / minor).acos();
            let expected = std::f64::consts::TAU
                * minor
                * (major * (pole - rim) + minor * (pole.sin() - rim.sin()));
            relative(part.face_mass(face).unwrap()[0], expected, 1e-12);
            relative(part.face_moments(face).unwrap().area, expected, 1e-12);
        }

        // Offset just the spatial rim circle by 1e-12 mm in its plane. Keep
        // the height and radius of the original cap and translate its centre.
        let (rim, moved, offset) = match name {
            "thin_sphere_cap" => (
                "#49=CARTESIAN_POINT('',(0.0,0.0,8.416576578619157));",
                "#49=CARTESIAN_POINT('',(1.E-12,0.0,8.416576578619157));",
                [1e-12, 0.0, 0.0],
            ),
            "thin_sphere_lens" => (
                "#29=CARTESIAN_POINT('',(8.851865945671033,0.0,0.0));",
                "#29=CARTESIAN_POINT('',(8.851865945671033,1.E-12,0.0));",
                [0.0, 1e-12, 0.0],
            ),
            _ => continue,
        };
        let bytes =
            haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
        let step = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(step.matches(rim).count(), 1, "{name}");
        for (source, shift, centre_tolerance) in [
            (moved.to_owned(), offset, 1e-12),
            // Exceed the file's uncertainty and exercise the checked UV flux. The faces' copies
            // of the moved rim, closed by the strips to it (#670), bound the same lens: the
            // lens is nil thick at its rim, so moving its rim along the spheres moves neither
            // its volume nor its centroid at first order (nor its centroid at second, by
            // symmetry). As an open shell its centroid moved with the rim.
            (moved.replace("1.E-12", "1.E-6"), [0.0; 3], 3e-12),
        ] {
            let perturbed = haecceity::read_step(step.replace(rim, &source).as_bytes()).unwrap();
            check(
                "with perturbed rim",
                &perturbed,
                geom::add(centre, shift),
                centre_tolerance,
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn diagonal_inertia(x: f64, y: f64, z: f64) -> [[f64; 3]; 3] {
    [[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]]
}

fn assert_inertia(got: [[f64; 3]; 3], want: [[f64; 3]; 3]) {
    assert!(
        tensor_relative_error(got, want) <= 1e-12,
        "{got:?} vs {want:?}"
    );
    assert_eq!(got[0][1], got[1][0]);
    assert_eq!(got[0][2], got[2][0]);
    assert_eq!(got[1][2], got[2][1]);
}

fn solid_fixture(name: &str) -> haecceity::Part {
    read_step_file(&common::fixtures().join(name)).unwrap()
}

#[test]
fn box_centroidal_inertia() {
    let part = solid_fixture("parts/frames/box_rot_x30.step");
    let volume = 10.0 * 20.0 * 30.0;
    let (x, y, z) = (
        volume * (20.0_f64.powi(2) + 30.0_f64.powi(2)) / 12.0,
        volume * (10.0_f64.powi(2) + 30.0_f64.powi(2)) / 12.0,
        volume * (10.0_f64.powi(2) + 20.0_f64.powi(2)) / 12.0,
    );
    let (s, c) = 30.0_f64.to_radians().sin_cos();
    let yz = s * c * (y - z);
    let got = part.solid_inertia(0).unwrap();
    assert_inertia(
        got.tensor,
        [
            [x, 0.0, 0.0],
            [0.0, c * c * y + s * s * z, yz],
            [0.0, yz, s * s * y + c * c * z],
        ],
    );
    assert!(geom::norm(got.centroid) <= 1e-12);
    relative(got.volume, volume, 1e-12);
}

#[test]
fn cylinder_centroidal_inertia() {
    let part = solid_fixture("ties/symmetric_cylinder.step");
    let (r, h) = (5.0, 20.0);
    let mass = std::f64::consts::PI * r * r * h;
    let across = mass * (3.0 * r * r + h * h) / 12.0;
    assert_inertia(
        part.solid_inertia(0).unwrap().tensor,
        diagonal_inertia(across, across, mass * r * r / 2.0),
    );
}

#[test]
fn sphere_centroidal_inertia() {
    let part = solid_fixture("brep-conformance/whole_sphere.step.gz");
    let r = 1.4716928082270857_f64;
    let moment = 8.0 * std::f64::consts::PI * r.powi(5) / 15.0;
    assert_inertia(
        part.solid_inertia(0).unwrap().tensor,
        diagonal_inertia(moment, moment, moment),
    );

    // This cap's height is about one millionth of the sphere radius. Recover it
    // from the circular rim rather than subtracting nearly equal axial coordinates.
    let cap = solid_fixture("brep-conformance/thin_sphere_cap.step.gz");
    let r = 8.416584995204152_f64;
    let rim = 0.011902845673350104_f64;
    let height = rim.powi(2) / (r + (r * r - rim * rim).sqrt());
    // Write the squared disk radius at depth height*t as height*t*(2*r-height*t).
    // Its first three axial integrals, with the common π*height² factored out.
    let radial = [
        r - height / 3.0,
        2.0 * r / 3.0 - height / 4.0,
        r / 2.0 - height / 5.0,
    ];
    let pi = std::f64::consts::PI;
    let axial =
        pi * height.powi(3) * (2.0 * r * r / 3.0 - r * height / 2.0 + height * height / 10.0);
    let across = axial / 2.0 + pi * height.powi(4) * (radial[2] - radial[1].powi(2) / radial[0]);
    let inertia = cap.solid_inertia(0).unwrap();
    assert_inertia(inertia.tensor, diagonal_inertia(across, across, axial));
    let far = inertia.about([1e155, 0.0, 0.0]);
    let volume = pi * height * height * radial[0];
    let transverse = (volume * 1e155) * 1e155;
    relative(far[1][1], transverse, 1e-12);
    relative(far[2][2], transverse, 1e-12);
}

#[test]
fn cone_centroidal_inertia() {
    let part = solid_fixture("revolution_cone.step.gz");
    let (r, h) = (3.0, 4.0);
    let mass = std::f64::consts::PI * r * r * h / 3.0;
    let across = 3.0 * mass * (r * r / 20.0 + h * h / 80.0);
    assert_inertia(
        part.solid_inertia(0).unwrap().tensor,
        diagonal_inertia(3.0 * mass * r * r / 10.0, across, across),
    );
}

#[test]
fn torus_centroidal_inertia() {
    let part = solid_fixture("full_torus.step");
    let (major, minor) = (10.0, 2.0);
    let mass = 2.0 * std::f64::consts::PI.powi(2) * major * minor * minor;
    let across = mass * (major * major / 2.0 + 5.0 * minor * minor / 8.0);
    assert_inertia(
        part.solid_inertia(0).unwrap().tensor,
        diagonal_inertia(
            across,
            across,
            mass * (major * major + 3.0 * minor * minor / 4.0),
        ),
    );
}

#[test]
fn inertia_parallel_axis_at_large_offset() {
    let source = std::fs::read_to_string(common::fixtures().join("ties/cube.step")).unwrap();
    let centre = [5e12; 3];
    // Bake the translation into 3D STEP points, leaving the pcurves in UV.
    // Importing this file has no unshifted geometry to reuse.
    let text = source
        .lines()
        .map(|line| {
            if let Some((prefix, coords)) = line.split_once("CARTESIAN_POINT('',(")
                && let Some(coords) = coords.strip_suffix("));")
            {
                let point: Vec<_> = coords
                    .split(',')
                    .map(|x| x.parse::<f64>().unwrap())
                    .collect();
                if let [x, y, z] = point.as_slice() {
                    let [x, y, z] = geom::add([*x, *y, *z], centre);
                    return format!("{prefix}CARTESIAN_POINT('',({x:.1},{y:.1},{z:.1}));");
                }
            }
            line.to_owned()
        })
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    let part = haecceity::read_step(text.as_bytes()).unwrap();
    let got = part.solid_inertia(0).unwrap();
    let m = 1000.0;
    let i = m * 200.0 / 12.0;
    assert_eq!(got.centroid, centre);
    assert_inertia(got.tensor, diagonal_inertia(i, i, i));
    assert_inertia(
        got.about(geom::add(centre, [2.0, 3.0, -4.0])),
        [
            [i + 25.0 * m, -6.0 * m, 8.0 * m],
            [-6.0 * m, i + 20.0 * m, 12.0 * m],
            [8.0 * m, 12.0 * m, i + 13.0 * m],
        ],
    );
}

#[test]
fn inertia_subtracts_a_void_shell() {
    let part = solid_fixture("multi_solid/brep_with_voids.step.gz");
    let (outer, inner) = (2.613485151152_f64, 2.133143349978_f64);
    let moment = 8.0 * std::f64::consts::PI * (outer.powi(5) - inner.powi(5)) / 15.0;
    let got = part.solid_inertia(0).unwrap();
    assert_inertia(got.tensor, diagonal_inertia(moment, moment, moment));
    relative(got.volume, part.solid_mass(0).unwrap().0, 1e-12);
}

#[test]
fn inside_out_shell_has_negative_inertia() {
    let mut part = solid_fixture("ties/cube.step");
    for face in &mut part.faces {
        face.reversed = !face.reversed;
    }
    let part = haecceity::Part::new(part.faces, part.edges, part.solids);
    let got = part.solid_inertia(0).unwrap();
    relative(got.volume, -1000.0, 1e-12);
    relative(got.volume, part.solid_mass(0).unwrap().0, 1e-12);
    let moment = -1000.0 * 200.0 / 12.0;
    assert_inertia(got.tensor, diagonal_inertia(moment, moment, moment));
    assert_inertia(
        part.repair_inverted_shells()
            .solid_inertia(0)
            .unwrap()
            .tensor,
        diagonal_inertia(-moment, -moment, -moment),
    );
}

fn shallow_dome(radius: f64, plate: bool) -> haecceity::Part {
    let (fixture, top, rim2) = if plate {
        ("ties/cube.step", 5.0, 50.0)
    } else {
        ("ties/symmetric_cylinder.step", 10.0, 25.0)
    };
    let mut part = solid_fixture(fixture);
    let roof = part
        .faces
        .iter()
        .position(|f| matches!(f.surface, geom::Surface::Plane { frame } if frame.origin[2] == top))
        .unwrap();
    let z = top - (radius * radius - rim2).sqrt();
    let sign = if part.faces[roof].reversed { -1.0 } else { 1.0 };
    part.faces[roof].surface = geom::Surface::Sphere {
        frame: geom::Frame::new(
            [0.0, 0.0, z],
            [1.0, 0.0, 0.0],
            [0.0, sign, 0.0],
            [0.0, 0.0, 1.0],
        ),
        radius,
    };
    if plate {
        for &(e, _) in part.faces[roof].loops.iter().flat_map(|lp| &lp.edges) {
            let edge = &mut part.edges[e];
            let fixed = usize::from(edge.start[0] != edge.end[0]);
            let mut centre = [0.0, 0.0, z];
            centre[fixed] = edge.start[fixed];
            let x = geom::unit(geom::sub(edge.start, centre)).unwrap();
            let mut normal = [0.0; 3];
            normal[fixed] = 1.0;
            let y = geom::cross(normal, x);
            edge.curve = geom::Curve::Circle {
                frame: geom::Frame::new(centre, x, y, normal),
                radius: (radius * radius - 25.0).sqrt(),
            };
            edge.same_sense = geom::dot(geom::sub(edge.end, centre), y) > 0.0;
            edge.samples = haecceity::sampling::sample_edge(
                &edge.curve,
                edge.start,
                edge.end,
                edge.same_sense,
                false,
            );
        }
    }
    for face in &mut part.faces {
        face.pcurves.clear();
    }
    haecceity::Part::new(part.faces, part.edges, part.solids)
}

fn tensor_relative_error(got: [[f64; 3]; 3], want: [[f64; 3]; 3]) -> f64 {
    let error = got
        .into_iter()
        .flatten()
        .zip(want.into_iter().flatten())
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>();
    let scale = want.into_iter().flatten().map(|x| x * x).sum::<f64>();
    (error / scale).sqrt()
}

#[test]
fn shallow_domes_share_centroid_and_inertia() {
    check_shallow_plate_dome();
    check_shallow_cylinder_dome();
}

fn check_shallow_dome(
    part: &haecceity::Part,
    radius: f64,
    expected_z: f64,
    expected_tensor: [[f64; 3]; 3],
) {
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let turn = [[c, -c, 0.0, 0.0], [c, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    // Both closed forms are invariant under this rotation about their symmetry
    // axis at second order. The plate's world bounding box grows under the turn.
    for placed in [part, &part.transformed(&turn).unwrap()] {
        let measured = placed.volume_centroid();
        let inertia = placed.solid_inertia(0);
        if radius >= 1.39e4 {
            let (volume, centroid) = measured.expect("legacy centroid");
            if radius == 1.39e4 {
                // The square roof keeps the legacy result in both placements.
                assert!((volume - 1_000.119_904_086_284_4).abs() <= 5e-9);
                assert!(geom::dist(centroid, [0.0, 0.0, 0.000_599_527_619_312_880_1]) <= 5e-11);
            }
            assert!(inertia.is_none(), "R={radius}, unresolvable inertia");
            continue;
        }
        let (volume, centroid) = measured.unwrap();
        let inertia = inertia.unwrap();
        assert_eq!((volume, centroid), (inertia.volume, inertia.centroid));
        let error = geom::dist(centroid, [0.0, 0.0, expected_z]);
        assert!(
            error <= 1e-9 * part.bounds().diagonal(),
            "R={radius}, centroid error {error} mm"
        );
        let error = tensor_relative_error(inertia.tensor, expected_tensor);
        assert!(error <= 1e-9, "R={radius}, relative inertia error {error}");
    }
}

fn check_shallow_cylinder_dome() {
    for r in [1e2_f64, 1e3, 1e4, 1.023e4, 1e5] {
        let part = shallow_dome(r, false);
        let h = 25.0 / (r + (r * r - 25.0).sqrt());
        let pi = std::f64::consts::PI;
        let cylinder = pi * 25.0 * 20.0;
        let cap = pi * h * h * (r - h / 3.0);
        // Moments of slices of the cap at depth w from its tip. Each slice has
        // squared radius 2rw − w². Heights below use the common rim as zero.
        let cap_mean = h * (4.0 * r - h) / (4.0 * (3.0 * r - h));
        let cap_z2 = pi * h.powi(4) * (r / 6.0 - h / 30.0);
        let centroid = (-10.0 * cylinder + cap * cap_mean) / (cylinder + cap);
        let axial = cylinder * 25.0 / 2.0
            + pi * h.powi(3) * (2.0 * r * r / 3.0 - r * h / 2.0 + h * h / 10.0);
        let across = axial / 2.0 + cylinder * (400.0 / 3.0) + cap_z2
            - (cylinder + cap) * centroid * centroid;
        check_shallow_dome(
            &part,
            r,
            10.0 + centroid,
            diagonal_inertia(across, across, axial),
        );
    }
}

fn check_shallow_plate_dome() {
    // Integrate the dome height exactly through its fourth binomial term in
    // (50 − x² − y²)/k². The first omitted height term is < 9e-12 mm for R >= 100.
    let choose = |n: i32, k: i32| (0..k).fold(1.0, |c, j| c * f64::from(n - j) / f64::from(j + 1));
    let square_moment = |n, extra| {
        let line = |i| 2.0 * 5.0_f64.powi(2 * i + 1) / f64::from(2 * i + 1);
        (0..=n)
            .map(|i| choose(n, i) * line(i + extra) * line(n - i))
            .sum::<f64>()
    };
    let power = |n, extra| {
        (0..=n)
            .map(|i| {
                choose(n, i) * 50.0_f64.powi(n - i) * (-1.0_f64).powi(i) * square_moment(i, extra)
            })
            .sum::<f64>()
    };
    for r in [1e2_f64, 1e3, 1e4, 1.154e4, 1.39e4, 4e4, 1e5] {
        let part = shallow_dome(r, true);
        let k = (r * r - 50.0).sqrt();
        let coefficients = [
            0.5 / k,
            -0.125 / k.powi(3),
            0.0625 / k.powi(5),
            -5.0 / (128.0 * k.powi(7)),
        ];
        let terms = (1..=4).zip(coefficients);
        let cap_volume = terms.clone().map(|(n, c)| c * power(n, 0)).sum::<f64>();
        let horizontal =
            terms.clone().map(|(n, c)| c * power(n, 1)).sum::<f64>() + 10.0 * square_moment(0, 1);
        let mut z = -5000.0;
        let mut z2 = 100000.0 / 3.0;
        for (i, a) in terms.clone() {
            for (j, b) in terms.clone() {
                z += a * b * power(i + j, 0) / 2.0;
                for (l, c) in terms.clone() {
                    z2 += a * b * c * power(i + j + l, 0) / 3.0;
                }
            }
        }
        let across = horizontal + z2 - z * z / (1000.0 + cap_volume);
        check_shallow_dome(
            &part,
            r,
            5.0 + z / (1000.0 + cap_volume),
            diagonal_inertia(across, across, 2.0 * horizontal),
        );
    }
}

#[test]
fn remote_inertia_respects_mass_refusal() {
    let fixture = solid_fixture("golden_simple_through_hole.step");
    let part = haecceity::Part::new(fixture.faces, fixture.edges, fixture.solids);
    assert!(part.solid_inertia(0).is_some());
    let mut at = haecceity::step::IDENTITY;
    for (row, shift) in at.iter_mut().zip([1e12, 2e12, -3e12]) {
        row[3] = shift;
    }
    let moved = part.transformed(&at).unwrap();
    assert!(moved.solid_mass(0).is_none());
    assert!(moved.volume_centroid().is_none());
    assert!(moved.solid_inertia(0).is_none());
}

#[test]
fn recognition_boundary_change_discards_queried_inertia() {
    let part = solid_fixture("modelled_threads/varying_pitch_sweep.step.gz");
    let master = part.solid_inertia(0).unwrap();
    let recognition = part.recognition_part().solid_inertia(0).unwrap();
    assert!((master.volume - recognition.volume).abs() > 1e-5);
    assert_eq!(
        part.into_recognition_part().solid_inertia(0),
        Some(recognition)
    );
}

/// `DEGENERATE_TOROIDAL_SURFACE` is read as its torus when `select_outer` names the sheet the
/// face lies on, and left unresolved, refusing the solid, when it names the other (#598).
#[test]
fn a_degenerate_torus_is_read_on_its_selected_sheet() {
    let path = common::fixtures().join("brep-conformance/spherical_box_with_spindle_caps.step.gz");
    let bytes =
        haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
    let step = std::str::from_utf8(&bytes).unwrap();
    // Both spindle caps lie on the outer sheet (major + minor·cos v ≥ 0).
    let degenerate = |select_outer: &str| {
        let mut text = step.to_owned();
        for (from, major) in [
            (
                "#116=TOROIDAL_SURFACE('',#115,1.334873136121979,1.4912248522153984)",
                "1.334873136121979",
            ),
            (
                "#120=TOROIDAL_SURFACE('',#119,1.3348731361219794,1.4912248522153984)",
                "1.3348731361219794",
            ),
        ] {
            assert_eq!(text.matches(from).count(), 1);
            let id = &from[..4];
            text = text.replace(
                from,
                &format!(
                    "{id}=DEGENERATE_TOROIDAL_SURFACE('',#{},{major},1.4912248522153984,{select_outer})",
                    &from[from.find(",#").unwrap() + 2..from.find(",1.").unwrap()]
                ),
            );
        }
        haecceity::read_step(text.as_bytes()).unwrap()
    };
    let torus = read_step_file(&path).unwrap();
    let outer = degenerate(".T.");
    assert!(outer.unresolved_faces().is_empty());
    assert_eq!(outer.solid_mass(0), torus.solid_mass(0));
    assert!(outer.solid_mass(0).is_some());
    assert_eq!(outer.volume_centroid(), torus.volume_centroid());
    assert_eq!(outer.solid_inertia(0), torus.solid_inertia(0));

    let inner = degenerate(".F.");
    assert_eq!(inner.unresolved_faces().len(), 2);
    assert_eq!(inner.solid_mass(0), None);
    assert_eq!(inner.volume_centroid(), None);
    assert_eq!(inner.solid_inertia(0), None);
}

/// A band of a spindle torus's inner sheet (major 1, minor 2, z from 0.2 to 1), closed by two
/// disks: volume 2.015495. The torus integrator measures the outer sheet, so the face is
/// unresolved whichever sheet `select_outer` names (#598).
const INNER_BAND: &str = r#"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('springrep solid'),'2;1');
FILE_NAME('conformance','',(''),(''),'','springrep','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));
ENDSEC;
DATA;
#1=APPLICATION_CONTEXT('core data for automotive mechanical design processes');
#2=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#1);
#3=PRODUCT_CONTEXT('',#1,'mechanical');
#4=PRODUCT('conformance','conformance','',(#3));
#5=PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,(#4));
#6=PRODUCT_DEFINITION_FORMATION('','',#4);
#7=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');
#8=PRODUCT_DEFINITION('design','',#6,#7);
#9=PRODUCT_DEFINITION_SHAPE('','',#8);
#10=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));
#11=(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.));
#12=(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT());
#13=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#10,'distance_accuracy_value','the kernel linear tolerance');
#14=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#13)) GLOBAL_UNIT_ASSIGNED_CONTEXT((#10,#11,#12)) REPRESENTATION_CONTEXT('','3D'));
#15=CARTESIAN_POINT('',(0.0,0.0,0.0));
#16=DIRECTION('',(0.0,0.0,1.0));
#17=DIRECTION('',(1.0,0.0,0.0));
#18=AXIS2_PLACEMENT_3D('',#15,#16,#17);
#19=DEGENERATE_TOROIDAL_SURFACE('',#18,1.0,2.0,.F.);
#50=CARTESIAN_POINT('',(0.0,0.0,0.2));
#51=DIRECTION('',(0.0,0.0,-1.0));
#52=AXIS2_PLACEMENT_3D('',#50,#51,#17);
#53=PLANE('',#52);
#54=CARTESIAN_POINT('',(0.0,0.0,1.0));
#55=AXIS2_PLACEMENT_3D('',#54,#16,#17);
#56=PLANE('',#55);
#57=AXIS2_PLACEMENT_3D('',#50,#16,#17);
#58=AXIS2_PLACEMENT_3D('',#54,#16,#17);
#60=CARTESIAN_POINT('',(0.9899748742132399,0.0,0.2));
#61=VERTEX_POINT('',#60);
#62=CARTESIAN_POINT('',(0.7320508075688772,0.0,1.0));
#63=VERTEX_POINT('',#62);
#64=CIRCLE('',#57,0.9899748742132399);
#65=EDGE_CURVE('',#61,#61,#64,.T.);
#66=CIRCLE('',#58,0.7320508075688772);
#67=EDGE_CURVE('',#63,#63,#66,.T.);
#68=CARTESIAN_POINT('',(-1.0,0.0,0.0));
#69=DIRECTION('',(0.0,-1.0,0.0));
#70=AXIS2_PLACEMENT_3D('',#68,#69,#17);
#71=CIRCLE('',#70,2.0);
#72=EDGE_CURVE('',#61,#63,#71,.T.);
#80=ORIENTED_EDGE('',*,*,#65,.T.);
#84=EDGE_LOOP('',(#80));
#85=FACE_OUTER_BOUND('',#84,.T.);
#82=ORIENTED_EDGE('',*,*,#67,.F.);
#87=EDGE_LOOP('',(#82));
#88=FACE_BOUND('',#87,.T.);
#86=ADVANCED_FACE('band',(#85,#88),#19,.F.);
#90=ORIENTED_EDGE('',*,*,#65,.F.);
#91=EDGE_LOOP('',(#90));
#92=FACE_OUTER_BOUND('',#91,.T.);
#93=ADVANCED_FACE('bot',(#92),#53,.T.);
#94=ORIENTED_EDGE('',*,*,#67,.T.);
#95=EDGE_LOOP('',(#94));
#96=FACE_OUTER_BOUND('',#95,.T.);
#97=ADVANCED_FACE('top',(#96),#56,.T.);
#98=CLOSED_SHELL('',(#86,#93,#97));
#99=MANIFOLD_SOLID_BREP('',#98);
#100=ADVANCED_BREP_SHAPE_REPRESENTATION('conformance',(#18,#99),#14);
#101=SHAPE_DEFINITION_REPRESENTATION(#9,#100);
ENDSEC;
END-ISO-10303-21;
"#;

#[test]
fn an_inner_sheet_degenerate_torus_face_is_refused() {
    for select_outer in [".F.", ".T."] {
        let from = "DEGENERATE_TOROIDAL_SURFACE('',#18,1.0,2.0,.F.)";
        assert_eq!(INNER_BAND.matches(from).count(), 1);
        let text = INNER_BAND.replace(
            from,
            &format!("DEGENERATE_TOROIDAL_SURFACE('',#18,1.0,2.0,{select_outer})"),
        );
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        assert_eq!(part.unresolved_faces().len(), 1, "{select_outer}");
        assert_eq!(part.solid_mass(0), None, "{select_outer}");
        assert_eq!(part.volume_centroid(), None, "{select_outer}");
        assert_eq!(part.solid_inertia(0), None, "{select_outer}");
    }
}

#[test]
fn an_inner_sheet_spindle_torus_face_is_refused() {
    // #613: the same band on a plain `TOROIDAL_SURFACE`, in both face senses and both boundary
    // forms (two circles, or one loop closed by the seam edge #72).
    let torus = INNER_BAND.replace(
        "DEGENERATE_TOROIDAL_SURFACE('',#18,1.0,2.0,.F.)",
        "TOROIDAL_SURFACE('',#18,1.0,2.0)",
    );
    let seam = torus.replace(
        "#86=ADVANCED_FACE('band',(#85,#88),#19,.F.);",
        "#81=ORIENTED_EDGE('',*,*,#72,.T.);\n#83=ORIENTED_EDGE('',*,*,#72,.F.);\n\
         #89=EDGE_LOOP('',(#80,#81,#82,#83));\n#79=FACE_OUTER_BOUND('',#89,.T.);\n\
         #86=ADVANCED_FACE('band',(#79),#19,.F.);",
    );
    assert_ne!(torus, INNER_BAND);
    assert_ne!(seam, torus);
    for (form, text) in [("circles", &torus), ("seam", &seam)] {
        for sense in [".F.", ".T."] {
            let text = text.replace("#19,.F.);", &format!("#19,{sense});"));
            let part = haecceity::read_step(text.as_bytes()).unwrap();
            let case = format!("{form} {sense}");
            assert_eq!(part.unresolved_faces().len(), 1, "{case}");
            assert_eq!(part.solid_mass(0), None, "{case}");
            assert_eq!(part.volume_centroid(), None, "{case}");
            assert_eq!(part.solid_inertia(0), None, "{case}");
        }
    }
    // Edge circles 1e-5 off the inner sheet (as intersection edges can be) are still on it.
    let off = torus
        .replace("0.9899748742132399", "0.9899848742132399")
        .replace("0.7320508075688772", "0.7320608075688772");
    assert_eq!(off.matches("0.9899848742132399").count(), 2);
    let part = haecceity::read_step(off.as_bytes()).unwrap();
    assert_eq!(part.unresolved_faces().len(), 1);
    assert_eq!(part.solid_mass(0), None);
}

/// A cylinder (r = 0.5, length 2) 1.85e5 mm from the origin (brep-conformance 3.0.1, #616):
/// its side face's foot points once scattered by the coordinates' round-off past the face's
/// error floor, and the face had no mass. springrep 2.2.1 reads it back as below.
#[test]
fn far_from_origin_cylinder_answers() {
    let read = || {
        read_step_file(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/far_cylinder.step"),
        )
        .unwrap()
    };
    // Inertia queried first publishes the same mass.
    let first = read();
    let inertia = first.solid_inertia(0).expect("inertia");
    let part = read();
    let side = part.face_mass(2).expect("side face mass");
    assert_eq!(part.solid_inertia(0), Some(inertia));
    assert_eq!(first.face_mass(2), Some(side));
    assert_eq!(first.solid_mass(0), part.solid_mass(0));
    assert!(
        (side[0] - 2.0 * std::f64::consts::PI).abs() < 1e-9,
        "{side:?}"
    );
    let (volume, area) = part.solid_mass(0).expect("solid mass");
    assert!((volume - 1.5707963268004335).abs() < 1e-8, "{volume}");
    assert!((area - 7.853981633999302).abs() < 1e-8, "{area}");
    let (_, centroid) = part.volume_centroid().expect("centroid");
    let want = [-120748.80445187997, 139251.6384743291, 20018.935142232436];
    assert!(geom::dist(centroid, want) < 1e-7, "{centroid:?}");
}

/// A tube (r = 0.5, wall 1e-5, length 2) 1.85e5 mm out (#616 review): its cylinders measure
/// re-centred, but the coordinates' round-off times its area is far above 1e-9 of its tiny
/// volume, so the solid is refused rather than answered ~1e-5 off.
#[test]
fn far_from_origin_thin_wall_is_refused() {
    let part = read_step_file(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/far_thin_tube.step"),
    )
    .unwrap();
    assert!(part.solid_volume_refused(0));
    assert_eq!(part.solid_mass(0), None);
    assert_eq!(part.volume_centroid(), None);
    assert!(part.solid_inertia(0).is_none());
    // A moved copy carrying the measured integrals stays refused.
    let mut at = haecceity::step::IDENTITY;
    at[0][3] = 1.0;
    let moved = part.transformed_carrying_integrals(&at).unwrap();
    assert!(moved.solid_mass(0).is_none() && moved.volume_centroid().is_none());
    assert!(moved.solid_inertia(0).is_none());
}

/// Two cylinders crossing by a hair (brep-conformance 3.0.1, #670): a lens of 1.7e-8 mm³ whose two
/// faces each integrate their own copy of its one closed edge, lifted from their own pcurves. The
/// copies stray about 1e-11 mm apart, and that open ribbon left the volume 2.8e-7 and the inertia
/// 5e-7 off, wherever it was measured from. Closed, the solid is its exact lens (README), at the
/// file's placement and translated by (−40, 25, 7).
#[test]
fn a_cylinder_sliver_is_its_exact_lens() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/cylinder_sliver.step"),
    )
    .unwrap();
    // Every CARTESIAN_POINT moved by `by`, written back as the shortest round-trip decimal.
    let moved = |by: [f64; 3]| {
        let mut out = String::new();
        for line in text.lines() {
            match line.split_once("CARTESIAN_POINT('',(") {
                Some((head, rest)) => {
                    let (xyz, tail) = rest.split_once("))").unwrap();
                    let xyz: Vec<String> = xyz
                        .split(',')
                        .zip(by)
                        .map(|(x, d)| format!("{:?}", x.parse::<f64>().unwrap() + d))
                        .collect();
                    out += &format!("{head}CARTESIAN_POINT('',({})){tail}\n", xyz.join(","));
                }
                None => out += &format!("{line}\n"),
            }
        }
        out
    };
    // The exact lens of each file as written (README): volume, centroid z, and the inertia
    // tensor's diagonal (its products vanish).
    let cases = [
        (
            [0.0, 0.0, 0.0],
            1.7003197999544108e-08,
            5.343449417842512,
            [
                9.731305021349717e-13,
                9.365515526362407e-13,
                1.9096798603564773e-12,
            ],
        ),
        (
            [-40.0, 25.0, 7.0],
            1.7003198001660767e-08,
            12.34344941784251,
            [
                9.731305023166835e-13,
                9.365515528111222e-13,
                1.9096798607130697e-12,
            ],
        ),
    ];
    for (by, volume, z, diagonal) in cases {
        let part = haecceity::read_step(moved(by).as_bytes()).unwrap();
        let (mass, _) = part.solid_mass(0).expect("solid mass");
        relative(mass, volume, 1e-9);
        let inertia = part.solid_inertia(0).expect("inertia");
        relative(inertia.volume, volume, 1e-9);
        let want = [by[0], by[1], z];
        assert!(
            geom::dist(inertia.centroid, want) < 1e-12,
            "{:?}",
            inertia.centroid
        );
        for i in 0..3 {
            relative(inertia.tensor[i][i], diagonal[i], 1e-9);
            for j in (0..3).filter(|&j| j != i) {
                assert!(inertia.tensor[i][j].abs() < 1e-9 * diagonal[0], "{i}{j}");
            }
        }
    }
}

/// #600: a tube whose side is a rational B-spline closed round its circle (v), with 40 cubic
/// spans along its axis (u), bounded by its rims and a seam walked out along v = 0 and back
/// along v = 1. The seam edge strays from the iso-line by 1e-11 mm (README), as a sweep's fitted
/// seam does: each of its nodes read that as motion across the inner integral's line, and ran
/// an inner integral across the spans (582,496 work units; brep-conformance's twisted sweeps,
/// with 1,388 spans, took 2.4e9 and 700 s). Along the seam v does not move, so it costs no inner
/// integrals: the tube answers well inside a budget it overran, at its exact volume and area.
#[test]
fn a_seam_walked_out_and_back_costs_no_inner_integrals() {
    let part = read_step_file(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/seam_tube_noisy.step"),
    )
    .unwrap()
    .with_integration_budget(150_000);
    let budget = part.integration_budget().unwrap();
    assert!(budget.refused.is_empty(), "{:?}", budget.work);
    let (volume, area) = part.solid_mass(0).expect("solid mass");
    let pi = std::f64::consts::PI;
    relative(volume, pi * 10.0, 1e-13);
    relative(area, 2.0 * pi * 10.0 + 2.0 * pi, 1e-13);
}

/// A part of the pinned corpus, as read (public mass) and as recognition reads it
/// (`quiddity FILE`).
fn corpus_part(file: &str) -> Option<haecceity::Part> {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return None;
    };
    Some(read_step_file(&dir.join(file)).unwrap())
}

fn corpus_recognition_part(file: &str) -> Option<haecceity::Part> {
    corpus_part(file).map(haecceity::Part::into_recognition_part)
}

/// #726: a straight chord bounds a cylinder and two B-spline faces beside it. The chord sits on
/// each B-spline face (to 5e-9) but its helix pcurve on the cylinder, the edge's master, lies
/// its sagitta (5.3e-6) away. Integrated on that neighbour's pcurve, faces 3 and 143 read
/// 5.55e-4 and 5.58e-3 low; on their projected edges they have their converged areas
/// (closest-point projection, two methods at 40 digits agreeing to 2e-18).
#[test]
fn a_neighbours_stray_master_leaves_a_face_on_its_projected_edges() {
    let Some(part) = corpus_recognition_part("cadgenbench/threaded_connector_109.step") else {
        return;
    };
    relative(
        part.face_mass(3).unwrap()[0],
        6.282_909_025_574_594e-4,
        1e-9,
    );
    relative(
        part.face_mass(143).unwrap()[0],
        2.947_672_864_201_095_6e-5,
        1e-9,
    );
}

/// #726: cgb207 face 80, a fillet of radius 1 whose two arcs have their masters on a sphere and a
/// B-spline beside it; the sphere's strays 0.048 mm from its arc, while all four edges lie on
/// the fillet's cylinder to 2e-11. Integrated on the neighbours' pcurves it read 2.2% high; its
/// area is the angle between its lines times their length, 1.4033482476 × 1.4598312049 (the
/// edges' own Green's integral agrees to 8e-13).
#[test]
fn a_fillet_on_its_own_cylinder_ignores_a_strayed_neighbour_master() {
    let Some(part) = corpus_recognition_part("cadgenbench_inputs/cgb207.step") else {
        return;
    };
    relative(part.face_mass(80).unwrap()[0], 2.048_651_563_243, 1e-9);
}

/// #726: public mass (the STEP master boundary) takes the same projected edges where an edge's
/// master lies on a neighbour: cgb207 face 80 read 2.0929, 2.2% high, through the sphere's pcurve.
#[test]
fn public_face_mass_ignores_a_neighbours_master() {
    let Some(part) = corpus_part("cadgenbench_inputs/cgb207.step") else {
        return;
    };
    relative(part.face_mass(80).unwrap()[0], 2.048_651_563_243, 1e-9);
}

/// #726: faces whose edges' masters lie on neighbours, against converged two-method references
/// for the region of each face's own surface bounded by its projected edges (40 digits; the two
/// methods agree to 7e-21 to 1.2e-9). Main integrated them on the neighbours' pcurves (1.3e-2 to
/// 6.9e-2 mm off their edges): +8.6e-2, +2.65e-2, -2.15e-3, -1.09e-2, -1.15e-1 and -2.62e-2.
/// cgb242 554's reference closes its vertex gaps (up to 8.9e-5 mm) straight in parameters, which
/// leaves 1e-9; cgb242 792 has an edge 1.5e-2 mm off its surface, which leaves its projected
/// area defined to about 1e-5. cgb243 543 and cgb242 517 have edges up to 1.5e-3 and 3.0e-4 mm
/// past the side where their surface ends, and their area stops at that side (#729): their
/// references do too, each by one converged method. A surface continued to the edges would give
/// 0.54437567786629 and 2.47159110589798.
#[test]
fn faces_with_neighbour_masters_have_their_projected_areas() {
    let (Some(cgb243), Some(cgb242), Some(cgb202)) = (
        corpus_recognition_part("cadgenbench_inputs/cgb243.step.gz"),
        corpus_recognition_part("cadgenbench_inputs/cgb242.step.gz"),
        corpus_recognition_part("cadgenbench_inputs/cgb202.step.gz"),
    ) else {
        return;
    };
    let area = |part: &haecceity::Part, face: usize| part.face_mass(face).unwrap()[0];
    relative(area(&cgb243, 490), 1.148_989_416_602_13, 1e-9);
    relative(area(&cgb242, 554), 0.012_782_961_847_262, 2e-9);
    relative(area(&cgb242, 792), 2.681_379_252_472_71, 1e-5);
    relative(area(&cgb202, 1231), 40.998_880_594_095_3, 1e-9);
    relative(area(&cgb243, 543), 0.543_561_381_440_5, 2e-8);
    relative(area(&cgb242, 517), 2.471_238_807_814_56, 1e-9);
}

/// #764. All the physical edges are lines. No sample of the left edge
/// lands in the fast band, and no edge sample sees the interior ridge.
#[test]
fn spline_cells_keep_their_mass_from_every_starting_edge() {
    use haecceity::brep::{Edge, Face, Loop};
    use haecceity::geom::{Curve, Surface};
    use haecceity::nurbs::NurbsSurface;

    let d = 1_f64 / 2048.;
    let u: Vec<_> = (0..=8).map(|i| i as f64 / 8.).collect();
    let knots = |x: &[f64]| [vec![0.], x.to_vec(), vec![1.]].concat();
    let a = 17. / 64. - d;
    for (vs, area, flux, z) in [
        (vec![0., a, a + 2. * d, 1.], 1., 1., 1.),
        // Integrate sqrt(1 + z_u² + z_v²) on the two flanks.
        // Position flux is three times the volume under the tent.
        (
            vec![0., 0.5 - d, 0.5, 0.5 + d, 1.],
            1.0004677180824841,
            3. / 4194304.,
            0.,
        ),
    ] {
        let net = u
            .iter()
            .map(|&x| {
                vs.iter()
                    .map(|&v| {
                        if z == 1. {
                            let ramp = ((v - a) / (2. * d)).clamp(0., 1.);
                            [x, v + x * (ramp - v) / 4., z]
                        } else {
                            [
                                x,
                                v,
                                (1. - (2. * x - 1.).abs()) * (1. - (v - 0.5).abs() / d).max(0.)
                                    / 1024.,
                            ]
                        }
                    })
                    .collect()
            })
            .collect();
        let s = NurbsSurface::new(
            1,
            1,
            net,
            vec![vec![1.; vs.len()]; u.len()],
            knots(&u),
            knots(&vs),
        )
        .unwrap();
        for hole in [false, true] {
            for start in 0..4 {
                let surface = Surface::Freeform {
                    kind: "BSPLINE",
                    surface: Box::new(s.clone()),
                };
                let mut edges = Vec::new();
                let mut rect = |points: [geom::V3; 4]| {
                    let base = edges.len();
                    for i in 0..4 {
                        let j = (i + 1) % 4;
                        let (p, q) = (points[i], points[j]);
                        let c = Curve::Line {
                            origin: p,
                            dir: geom::unit(geom::sub(q, p)).unwrap(),
                        };
                        edges.push(Edge::new(c, p, q, (base + i, base + j), true, vec![p, q]));
                    }
                    Loop::new((base..base + 4).map(|e| (e, true)).collect())
                };
                let mut outer = rect([[0., 0., z], [1., 0., z], [1., 1., z], [0., 1., z]]);
                outer.edges.rotate_left(start);
                let mut loops = vec![outer];
                if hole {
                    loops.push(rect([
                        [0.25, 0.625, z],
                        [0.25, 0.875, z],
                        [0.75, 0.875, z],
                        [0.75, 0.625, z],
                    ]));
                }
                let part = haecceity::Part::new(vec![Face::new(surface, loops)], edges, vec![]);
                let removed = if hole { 0.125 } else { 0. };
                let [measured, position] = part.face_mass(0).unwrap();
                relative(measured, area - removed, 1e-12);
                assert!(
                    (position - (flux - z * removed)).abs() < 1e-15,
                    "{position}"
                );
                relative(part.face_moments(0).unwrap().area, area - removed, 1e-12);
            }
        }
    }
}

/// Build a projected loop from curves given in their native direction.
fn spline_with_edges(
    surface: haecceity::nurbs::NurbsSurface,
    boundary: Vec<(geom::Curve, bool)>,
) -> haecceity::Part {
    use haecceity::brep::{Edge, Face, Loop};
    let n = boundary.len();
    let mut edges = Vec::new();
    let mut uses = Vec::new();
    for (i, (curve, forward)) in boundary.into_iter().enumerate() {
        let samples: Vec<_> = (0..=16).map(|j| curve.value(j as f64 / 16.)).collect();
        let next = (i + 1) % n;
        let vertices = if forward { (i, next) } else { (next, i) };
        edges.push(Edge::new(
            curve,
            samples[0],
            samples[16],
            vertices,
            true,
            samples,
        ));
        uses.push((i, forward));
    }
    let surface = geom::Surface::Freeform {
        kind: "BSPLINE",
        surface: Box::new(surface),
    };
    haecceity::Part::new(
        vec![Face::new(surface, vec![Loop::new(uses)])],
        edges,
        vec![],
    )
}

fn unit_line(a: geom::V3, b: geom::V3) -> (geom::Curve, bool) {
    (
        geom::Curve::Line {
            origin: a,
            dir: geom::sub(b, a),
        },
        true,
    )
}

/// Positive, non-separable weights change the parameterization of this
/// planar unit square. The triangle still has determinant 0.6 and z = 1.
#[test]
fn a_spatial_triangle_on_a_rational_bilinear_band() {
    let xs = [0., 0.5, 1.];
    let ys = [0., 0.25, 0.251, 1.];
    let net = xs
        .iter()
        .map(|&x| ys.iter().map(|&y| [x, y, 1.]).collect())
        .collect();
    let knots = |k: &[f64]| [vec![0.], k.to_vec(), vec![1.]].concat();
    let surface = haecceity::nurbs::NurbsSurface::new(
        1,
        1,
        net,
        vec![vec![1.; 4], vec![1., 2., 3., 1.], vec![1.; 4]],
        knots(&xs),
        knots(&ys),
    )
    .unwrap();
    let [a, b, c] = [[0.1, 0.1, 1.], [0.9, 0.2, 1.], [0.5, 0.9, 1.]];
    let part = spline_with_edges(
        surface,
        vec![unit_line(a, b), unit_line(b, c), unit_line(c, a)],
    );
    let [area, flux] = part.face_mass(0).unwrap();
    for value in [area, flux, part.face_moments(0).unwrap().area] {
        assert!((value - 0.3).abs() < 1e-12);
    }
}

/// #764. The first vertex is above the valley at x=1/4 but below the
/// neighbouring peaks at y=0.01. The whole triangle is on the patch.
#[test]
fn a_rational_trim_can_leave_the_rectangle_common_to_all_columns() {
    let d = 1_f64 / 2048.;
    let u: Vec<_> = (0..=8).map(|i| i as f64 / 8.).collect();
    let a = 17. / 64. - d;
    let v = [0., a, a + 2. * d, 1.];
    let mut net = Vec::new();
    let mut weights = Vec::new();
    for (i, &x) in u.iter().enumerate() {
        let bottom = 0.01 * (i % 2) as f64;
        let heights = [bottom, a * (1. - x / 4.), v[2] + x * (1. - v[2]) / 4., 1.];
        net.push(heights.map(|y| [x, y, 1.]).to_vec());
        weights.push(
            (0..4)
                .map(|j| 1. + 0.3 * ((7 * i + 3 * j) % 5) as f64)
                .collect(),
        );
    }
    let knots = |k: &[f64]| [vec![0.], k.to_vec(), vec![1.]].concat();
    let s = haecceity::nurbs::NurbsSurface::new(1, 1, net, weights, knots(&u), knots(&v)).unwrap();
    let [p, q, r] = [[0.25, 0.005, 1.], [0.9, 0.5, 1.], [0.5, 0.9, 1.]];
    let mut edges = vec![unit_line(p, q), unit_line(q, r), unit_line(r, p)];
    for _ in 0..3 {
        let part = spline_with_edges(s.clone(), edges.clone());
        // Half the determinant of (0.65,0.495) and (0.25,0.895).
        // The flux equals the area since z=1 and the normal is +z.
        let [area, flux] = part.face_mass(0).unwrap();
        for value in [area, flux, part.face_moments(0).unwrap().area] {
            assert!((value - 0.229).abs() < 1e-12);
        }
        edges.rotate_left(1);
    }
}

/// #764. Cut a 1/5 square from the flat corner of the tent constructed
/// above. This removes exactly 1/25 of area and zero position flux.
/// Starting on the right or the short horizontal edge used to miss both
/// flanks altogether.
#[test]
fn a_notch_keeps_the_interior_ridge_from_every_start() {
    use haecceity::nurbs::NurbsSurface;
    let d = 1_f64 / 2048.;
    let u: Vec<_> = (0..=8).map(|i| i as f64 / 8.).collect();
    let v = [0., 0.5 - d, 0.5, 0.5 + d, 1.];
    let knots = |x: &[f64]| [vec![0.], x.to_vec(), vec![1.]].concat();
    let net = u
        .iter()
        .map(|&x| {
            let h = (1. - (2. * x - 1.).abs()) / 1024.;
            v.iter()
                .map(|&y| [x, y, if y == 0.5 { h } else { 0. }])
                .collect()
        })
        .collect();
    let surface = NurbsSurface::new(
        1,
        1,
        net,
        vec![vec![1.; v.len()]; u.len()],
        knots(&u),
        knots(&v),
    )
    .unwrap();
    let points = [
        [0.8, 1., 0.],
        [0., 1., 0.],
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 0.8, 0.],
        [0.8, 0.8, 0.],
    ];
    for start in 0..points.len() {
        let boundary = (start..start + points.len())
            .map(|i| unit_line(points[i % points.len()], points[(i + 1) % points.len()]))
            .collect();
        let part = spline_with_edges(surface.clone(), boundary);
        let [area, flux] = part.face_mass(0).unwrap();
        relative(area, 0.9604677180824841, 1e-12);
        assert!((flux - 3. / 4194304.).abs() < 1e-15);
        relative(
            part.face_moments(0).unwrap().area,
            0.9604677180824841,
            1e-12,
        );
    }
}

/// A circle cuts through both flanks between quadrature nodes. Construct
/// the carrier directly from z = 4 (d - |y|)₊ (R² - x² - y²), where x
/// and y are measured from the centre of the unit square. The entire
/// spatial circle is at z = 0.
#[test]
fn a_circular_trim_crosses_both_flanks_of_a_narrow_band() {
    use haecceity::brep::{Edge, Face, Loop};
    use haecceity::nurbs::NurbsSurface;
    use std::f64::consts::FRAC_PI_2;

    let d = 1_f64 / 2048.;
    let radius = 3. / 8.;
    let low = 0.5 - d;
    let high = 0.5 + d;
    let mut net = Vec::new();
    // Quadratic Bernstein coefficients of -(u - 1/2)². Form each
    // cubic flank from its end values and one-sided derivatives.
    for (i, a) in [-0.25, 0.25, -0.25].into_iter().enumerate() {
        let x = i as f64 / 2.;
        let q = radius * radius + a;
        let foot = 4. * d * (q - d * d) / 3.;
        let peak = 4. * d * q;
        net.push(vec![
            [x, 0., 0.],
            [x, low / 3., 0.],
            [x, 2. * low / 3., 0.],
            [x, low, 0.],
            [x, low + d / 3., foot],
            [x, 0.5 - d / 3., 2. * peak / 3.],
            [x, 0.5, peak],
            [x, 0.5 + d / 3., 2. * peak / 3.],
            [x, high - d / 3., foot],
            [x, high, 0.],
            [x, high + low / 3., 0.],
            [x, 1. - low / 3., 0.],
            [x, 1., 0.],
        ]);
    }
    let s = NurbsSurface::new(
        2,
        3,
        net,
        vec![vec![1.; 13]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        [
            vec![0.; 4],
            vec![low; 3],
            vec![0.5; 3],
            vec![high; 3],
            vec![1.; 4],
        ]
        .concat(),
    )
    .unwrap();
    let circle = geom::Curve::Circle {
        frame: geom::Frame::new([0.5, 0.5, 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
        radius,
    };
    let mut edges = Vec::new();
    for i in 0..4 {
        let samples: Vec<_> = (0..=16)
            .map(|j| circle.value(0.117 + FRAC_PI_2 * (i as f64 + j as f64 / 16.)))
            .collect();
        edges.push(Edge::new(
            circle.clone(),
            samples[0],
            samples[16],
            (i, (i + 1) % 4),
            true,
            samples,
        ));
    }
    let surface = geom::Surface::Freeform {
        kind: "BSPLINE",
        surface: Box::new(s),
    };
    let outer = Loop::new((0..4).map(|i| (i, true)).collect());
    let part = haecceity::Part::new(vec![Face::new(surface, vec![outer])], edges, vec![]);
    let [area, flux] = part.face_mass(0).unwrap();
    // Integrate the analytic graph on horizontal chords with y=R sin θ,
    // splitting at -d, 0 and d. The flux is three times the volume
    // under the graph, 32 ∫₀ᵈ (d-y)(R²-y²)^(3/2) dy.
    relative(area, 0.4418449633302063, 1e-12);
    assert!((flux - 2.011655908517512e-7).abs() < 1e-15);
    relative(part.face_moments(0).unwrap().area, area, 1e-12);
}

/// The two arms of the parabola cross both high knots between samples.
/// The whole boundary is at z=1, but the enclosed surface rises above it.
#[test]
fn a_quadratic_trim_returns_through_a_narrow_ridge() {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};
    let c = 197. / 512.;
    let d = 1. / 16384.;
    let v = 1. - d;
    let heights = [1. - c * c, 1. - c * c + c, 1. - (1. - c) * (1. - c)];
    let mut net = Vec::new();
    let mut top = Vec::new();
    for (i, h) in heights.into_iter().enumerate() {
        let x = i as f64 / 2.;
        top.push([x, h, 1.]);
        // Insert a knot halfway across the band. Above v the height is
        // 1 + 8(y-v)(1-(x-c)²-y)/d.
        let mid = 1. + 4. * (h - v);
        let end = 1. + 8. * (h - 1.);
        net.push(vec![
            [x, 0., 1.],
            [x, v / 2., 1.],
            [x, v, 1.],
            [x, v + d / 4., (1. + mid) / 2.],
            [x, v + 3. * d / 4., (mid + end) / 2.],
            [x, 1., end],
        ]);
    }
    let k = vec![0., 0., 0., 1., 1., 1.];
    let s = NurbsSurface::new(
        2,
        2,
        net,
        vec![vec![1.; 6]; 3],
        k.clone(),
        vec![0., 0., 0., v, v, 1. - d / 2., 1., 1., 1.],
    )
    .unwrap();
    let (a, b) = ([0., 0., 1.], [1., 0., 1.]);
    let (l, r) = (top[0], top[2]);
    let edge = geom::Curve::Nurbs(NurbsCurve::new(2, top, vec![1.; 3], k).unwrap());
    let part = spline_with_edges(
        s,
        vec![
            unit_line(a, b),
            unit_line(b, r),
            (edge, false),
            unit_line(l, a),
        ],
    );
    let [area, flux] = part.face_mass(0).unwrap();
    // Tensor Gauss on the smooth pieces at orders 32 and 64. Flux
    // equals the projected area plus three times the volume above z=1.
    relative(area, 0.9033892653190516, 1e-11);
    relative(flux, 710453. / 786432. + 1. / (35. * 268435456.), 1e-11);

    // Move the interior sideways by x(z-1)/100, keeping every boundary
    // point fixed. Only the trim now projects affinely. Elevating to
    // degree three in x gives the controls of the product x(z-1).
    let geom::Surface::Freeform { surface, .. } = &part.faces[0].surface else {
        unreachable!()
    };
    let mut net = Vec::new();
    for i in 0_usize..=3 {
        let t = i as f64 / 3.;
        let left = &surface.control_points[i.saturating_sub(1)];
        let right = &surface.control_points[i.min(2)];
        net.push(
            left.iter()
                .zip(right)
                .map(|(a, b)| {
                    [
                        t * (1. + (a[2] - 1.) / 100.),
                        a[1],
                        t * a[2] + (1. - t) * b[2],
                    ]
                })
                .collect(),
        );
    }
    let warped = NurbsSurface::new(
        3,
        2,
        net,
        vec![vec![1.; 6]; 4],
        vec![0., 0., 0., 0., 1., 1., 1., 1.],
        surface.knots_v.clone(),
    )
    .unwrap();
    let face = haecceity::brep::Face::new(
        geom::Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(warped),
        },
        part.faces[0].loops.clone(),
    );
    let warped = haecceity::Part::new(vec![face], part.edges.clone(), vec![]);
    let [area, flux] = warped.face_mass(0).unwrap();
    // Orders 64 and 96 on the analytic graph above v. For h=z-1
    // and a=1+h/100 the normal is (-h_x, -a h_y, a+x h_x/100).
    relative(area, 0.9033892653199346, 1e-12);
    relative(flux, 0.9033877055914629, 1e-12);
}

/// A strip of a closed surface runs from x=0 to x=1 across the join
/// at x=1/2. The complementary strip turns two corners behind the face.
#[test]
fn a_closed_spline_strip_crosses_the_seam_once() {
    use haecceity::nurbs::NurbsSurface;
    let w = 2_f64.powi(-34);
    let v = [0., w, 0.765625, 0.767578125, 1.];
    let path = [
        (0.5, 1.),
        (0.75, 1.),
        (1., 1.),
        (1., 0.),
        (0., 0.),
        (0., 1.),
        (0.25, 1.),
        (0.5, 1.),
    ];
    let rows = path
        .into_iter()
        .map(|(x, z)| {
            let bump = (0.5_f64 - (x - 0.5_f64).abs()) / 1024.;
            vec![
                [x, 0., z],
                [x, w + bump, z],
                [x, v[2] + bump, z],
                [x, v[3], z],
                [x, 1., z],
            ]
        })
        .collect();
    let s = NurbsSurface::new(
        1,
        1,
        rows,
        vec![vec![1.; 5]; 8],
        vec![0., 0., 1., 2., 3., 4., 5., 6., 7., 7.],
        [vec![0.], v.to_vec(), vec![1.]].concat(),
    )
    .unwrap();
    let [a, b, c, d] = [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]];
    let part = spline_with_edges(
        s,
        vec![
            unit_line(b, c),
            unit_line(c, d),
            unit_line(d, a),
            unit_line(a, b),
        ],
    );
    let [area, flux] = part.face_mass(0).unwrap();
    relative(area, 1., 1e-12);
    relative(flux, 1., 1e-12);
}

/// The lower rounding of a grown elliptic cylinder is a whole spline patch
/// closed in v. Its seam is one edge with two pcurves, at v = 0 and v = 2π.
/// The face must not depend on which is listed first or is the master, and
/// a pair that does not close the loop is refused.
#[test]
fn a_spline_seam_follows_its_own_pcurve_each_way() {
    let file = include_str!("fixtures/offset/flat-elliptic-cylinder-grown.step");
    let edit = |file: &str, from: &str, to: &str| {
        assert_eq!(file.matches(from).count(), 1, "{from}");
        file.replace(from, to)
    };
    let pair = "(#451,#458),.PCURVE_S1.";
    let start = "#461 = CARTESIAN_POINT('',(0.,0.));";
    let mass = |file: &str| {
        let part = haecceity::read_step(file.as_bytes()).unwrap();
        part.face_mass(0)
    };
    for order in [
        pair,
        "(#458,#451),.PCURVE_S1.",
        "(#451,#458),.PCURVE_S2.",
        "(#458,#451),.PCURVE_S2.",
    ] {
        let file = edit(file, pair, order);
        for uses in [
            "#20,#442,#465,#492",
            "#442,#465,#492,#20",
            "#465,#492,#20,#442",
            "#492,#20,#442,#465",
        ] {
            let file = edit(&file, "(#20,#442,#465,#492)", &format!("({uses})"));
            let [area, flux] = mass(&file).unwrap();
            // Gauss-Legendre over the file's patch, orders 16 and 24 per
            // knot span, computed outside haecceity.
            relative(area, 72.288_343_595_896, 1e-12);
            relative(flux, 230.954_840_631_925, 1e-12);
        }
    }
    // Twice the same curve, and one a period too high.
    let same = edit(file, pair, "(#451,#451),.PCURVE_S1.");
    let above = edit(
        file,
        start,
        "#461 = CARTESIAN_POINT('',(0.,12.56637061436));",
    );
    assert_eq!(mass(&same), None);
    assert_eq!(mass(&above), None);
    // An uncertainty longer than the rim does not excuse a missing rim: this
    // order was given an area of 2e-30 mm², the walk returning on itself.
    let loose = |file: &str| {
        edit(
            &edit(file, "(#20,#442,#465,#492)", "(#442,#465,#492,#20)"),
            "LENGTH_MEASURE(2.E-05)",
            "LENGTH_MEASURE(100.)",
        )
    };
    let swapped = edit(file, pair, "(#458,#451),.PCURVE_S1.");
    relative(
        mass(&loose(&swapped)).unwrap()[0],
        72.288_343_595_896,
        1e-12,
    );
    assert_eq!(mass(&loose(&same)), None);

    // The curve at v = 0 moved off, or bent in the middle with its ends kept.
    // The strip between the two was once left out. v is about 11 mm a radian.
    let line = "#460 = LINE('',#461,#462);";
    for (order, off) in [pair, "(#458,#451),.PCURVE_S1."]
        .into_iter()
        .flat_map(|order| [1e-6_f64, -1e-6, 1e-4, -1e-4, 1e-2, -1e-2].map(|off| (order, off)))
    {
        let file = edit(file, pair, order);
        let moved = format!("#461 = CARTESIAN_POINT('',(0.,{off:.6E}));");
        let bent = format!(
            "#460 = B_SPLINE_CURVE_WITH_KNOTS('',2,(#99001,#99002,#99003),.UNSPECIFIED.,\
             .F.,.F.,(3,3),(0.,1.),.UNSPECIFIED.);\n\
             #99001 = CARTESIAN_POINT('',(0.,0.));\n\
             #99002 = CARTESIAN_POINT('',(0.5,{:.6E}));\n\
             #99003 = CARTESIAN_POINT('',(1.,0.));",
            2. * off
        );
        for file in [edit(&file, start, &moved), edit(&file, line, &bent)] {
            // Its own uncertainty is 2e-5 mm. A looser one allows 0.01 mm.
            for (file, limit) in [(loose(&file), 1e-3), (file, 1e-5)] {
                let strays = order != pair && limit == 1e-5 && off.abs() >= limit;
                match mass(&file) {
                    Some([area, _]) if off.abs() < limit => {
                        relative(area, 72.288_343_595_896, 1e-12);
                    }
                    None if off.abs() >= limit && !strays => {}
                    // One case only: the preferred curve itself strays from the
                    // 3D edge by more than the file allows. Then no pcurve
                    // bounds the face, and its 3D edges are projected, as in
                    // 0.7.3: 72.288337923 for 72.288343596, 7.8e-8 low.
                    Some([area, _]) if strays => {
                        relative(area, 72.288_343_595_896, 1e-7);
                    }
                    got => panic!("{off} off gives {got:?}"),
                }
            }
        }
    }

    // Both rims start at a tip, so the wrong pairing leaves no gap either:
    // it was given 1.987 mm². Each wall is integrated between the two rims.
    let lemon = include_str!("fixtures/lemon-rims-from-tips.step");
    relative(mass(lemon).unwrap()[0], 9.326_235_699_410, 1e-12);
    let same = edit(lemon, "(#122,#128),.PCURVE_S1.", "(#122,#122),.PCURVE_S1.");
    assert_eq!(mass(&same), None);
    // A seam is known by its use, even where its master is 1e-7 off the side.
    let mut off = lemon.to_owned();
    for (id, u) in [(117, "0."), (118, "0.1"), (119, "2.")] {
        let point = |v: &str| format!("#{id}=CARTESIAN_POINT('',({u},{v}));");
        off = edit(&off, &point("0."), &point("1.E-07"));
    }
    relative(mass(&off).unwrap()[0], 9.326_235_699_410, 1e-12);
}

/// A slit is walked out and back like a seam, but has one pcurve. It counts
/// for nothing, however many edges it has: five were once too many.
#[test]
fn a_slit_of_five_edges_leaves_a_closed_spline_its_area() {
    let head = include_str!("fixtures/lemon-rims-from-tips.step");
    let mut file = head[..head.find("#21=").unwrap()].to_owned();
    let mut next = 100;
    let mut add = |entity: String| {
        next += 1;
        file += &format!("#{next}={entity};\n");
        next
    };
    let ids = |ids: &[usize]| {
        let ids: Vec<_> = ids.iter().map(|id| format!("#{id}")).collect();
        ids.join(",")
    };
    // A square tube of side 2, its knots uneven along the axis: on the wall
    // x = 1 and for u over 0.1, y = 2v - 1 and z = 1 + (u - 0.1) / 1.9.
    let mut rows = Vec::new();
    for z in [0., 1., 2.] {
        let row = [(1., -1.), (1., 1.), (-1., 1.), (-1., -1.), (1., -1.)]
            .map(|(x, y)| add(format!("CARTESIAN_POINT('',({x:?},{y:?},{z:?}))")));
        rows.push(format!("({})", ids(&row)));
    }
    let tube = add(format!(
        "B_SPLINE_SURFACE_WITH_KNOTS('',1,1,({}),.UNSPECIFIED.,.F.,.T.,.F.,\
         (2,1,2),(2,1,1,1,2),(0.,0.1,2.),(0.,1.,2.,3.,4.),.UNSPECIFIED.)",
        rows.join(",")
    ));
    // The outline of 1.6 in u by 0.6 in v, and the slit into it from P.
    let uv: [(f64, f64); 10] = [
        (0.2, 0.2),
        (0.2, 0.5),
        (0.5, 0.5),
        (0.7, 0.5),
        (0.9, 0.5),
        (1.1, 0.5),
        (1.3, 0.5),
        (0.2, 0.8),
        (1.8, 0.8),
        (1.8, 0.2),
    ];
    let lift = |(u, v): (f64, f64)| [1., 2. * v - 1., 1. + (u - 0.1) / 1.9];
    let points = uv.map(|p| {
        let [x, y, z] = lift(p);
        add(format!("CARTESIAN_POINT('',({x:?},{y:?},{z:?}))"))
    });
    let vertices = points.map(|p| add(format!("VERTEX_POINT('',#{p})")));
    let mut edge = |from: usize, to: usize| {
        let ends =
            [from, to].map(|i| add(format!("CARTESIAN_POINT('',({:?},{:?}))", uv[i].0, uv[i].1)));
        let mut line = |ends: [usize; 2]| {
            add(format!(
                "B_SPLINE_CURVE_WITH_KNOTS('',1,({}),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.)",
                ids(&ends)
            ))
        };
        let (flat, spatial) = (line(ends), line([points[from], points[to]]));
        let flat = add(format!("DEFINITIONAL_REPRESENTATION('',(#{flat}),#30)"));
        let flat = add(format!("PCURVE('',#{tube},#{flat})"));
        let curve = add(format!(
            "SURFACE_CURVE('',#{spatial},(#{flat}),.PCURVE_S1.)"
        ));
        add(format!(
            "EDGE_CURVE('',#{},#{},#{curve},.T.)",
            vertices[from], vertices[to]
        ))
    };
    let outline = [(0, 1), (1, 7), (7, 8), (8, 9), (9, 0)].map(|(a, b)| edge(a, b));
    let slit = [1, 2, 3, 4, 5].map(|i| edge(i, i + 1));
    let out = slit.iter().map(|&e| (e, 'T'));
    let back = slit.iter().rev().map(|&e| (e, 'F'));
    let uses: Vec<_> = [(outline[0], 'T')]
        .into_iter()
        .chain(out)
        .chain(back)
        .chain(outline[1..].iter().map(|&e| (e, 'T')))
        .map(|(e, sense)| add(format!("ORIENTED_EDGE('',*,*,#{e},.{sense}.)")))
        .collect();
    let edges = add(format!("EDGE_LOOP('',({}))", ids(&uses)));
    let bound = add(format!("FACE_BOUND('',#{edges},.T.)"));
    let face = add(format!("ADVANCED_FACE('',(#{bound}),#{tube},.T.)"));
    file += &format!("#21=OPEN_SHELL('',(#{face}));\nENDSEC;\nEND-ISO-10303-21;\n");
    let part = haecceity::read_step(file.as_bytes()).unwrap();
    relative(part.face_mass(0).unwrap()[0], 1.2 * 1.6 / 1.9, 1e-12);
}

/// A tip left open within the file's uncertainty hides little of a face, but
/// 1e-5 of the volume of this thin wall. Each face is measured, the solid is not.
/// Guards against 7d4bc880, which published it. Passes on 5cb9a34f too, where
/// the outer face itself was refused.
#[test]
fn an_open_tip_refuses_a_thin_walled_solid() {
    let file = include_str!("fixtures/hollow-spike-with-an-open-tip.step");
    let part = haecceity::read_step(file.as_bytes()).unwrap();
    // Four trapezoids, from half-width 3 to 0.0012.
    let (wide, tip) = (3_f64, 0.0012_f64);
    let height = 60. * (1. - tip / wide);
    let outer = 4. * (wide + tip) * height.hypot(wide - tip);
    relative(part.face_mass(0).unwrap()[0], outer, 1e-12);
    assert!((0..part.faces.len()).all(|face| part.face_mass(face).is_some()));
    assert!(part.solid_volume_refused(0));
    assert_eq!(part.solid_mass(0), None);
}

/// The elliptic rounding above, turned and moved by a metre in the file. The angle at
/// which its rims start can then round to just under a whole turn.
#[test]
fn a_spline_seam_is_read_the_same_far_from_the_origin() {
    let file = include_str!("fixtures/offset/flat-elliptic-cylinder-grown.step");
    let n = geom::unit([1., 2., 3.]).unwrap();
    let (sin, cos) = 37.13_f64.to_radians().sin_cos();
    let turn = |p: [f64; 3]| {
        let along = geom::scale(n, geom::dot(n, p) * (1. - cos));
        let across = geom::scale(geom::cross(n, p), sin);
        geom::add(geom::add(geom::scale(p, cos), across), along)
    };
    let mut moved = String::new();
    for line in file.lines() {
        let put = |name: &str, shift: [f64; 3]| {
            let (head, rest) = line.split_once(&format!("{name}('',("))?;
            let p: Vec<f64> = rest
                .strip_suffix("));")?
                .split(',')
                .map(|x| x.parse().unwrap())
                .collect();
            let [x, y, z] = geom::add(turn(p.try_into().ok()?), shift);
            Some(format!("{head}{name}('',({x:?},{y:?},{z:?}));"))
        };
        let put =
            put("CARTESIAN_POINT", [700.3, -611.7, 371.9]).or_else(|| put("DIRECTION", [0.; 3]));
        moved += put.as_deref().unwrap_or(line);
        moved.push('\n');
    }
    let part = haecceity::read_step(moved.as_bytes()).unwrap();
    relative(part.face_mass(0).unwrap()[0], 72.288_343_595_896, 1e-10);
}

/// Equal control points with different weights bound a lens. Both ends
/// collapse and the chord between the two rows is zero everywhere.
#[test]
fn coincident_rational_control_rows_can_enclose_area() {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};
    let row = vec![
        [1000., -700., 301.],
        [1000.5, -699., 301.],
        [1001., -700., 301.],
    ];
    let k = vec![0., 0., 0., 1., 1., 1.];
    let weights = vec![vec![1., 2., 1.], vec![1.; 3]];
    let curve = |i: usize| {
        geom::Curve::Nurbs(NurbsCurve::new(2, row.clone(), weights[i].clone(), k.clone()).unwrap())
    };
    let sides = vec![(curve(1), true), (curve(0), false)];
    let s = NurbsSurface::new(1, 2, vec![row; 2], weights, vec![0., 0., 1., 1.], k).unwrap();
    let part = spline_with_edges(s, sides);
    // Integral of y dx on the two rational quadratic arches.
    let area = 1. / 3. - 3_f64.sqrt() * (2. + 3_f64.sqrt()).ln() / 9.;
    relative(part.face_mass(0).unwrap()[0], area, 1e-11);
}

/// The cone continues past its tip at v = 3/4. The seam, used twice,
/// identifies which end of the rim's parameter strip closes at a point.
#[test]
fn a_seam_to_an_interior_apex_orients_the_rim() {
    use haecceity::brep::{Edge, Face, Loop};
    use haecceity::nurbs::NurbsSurface;
    use std::f64::consts::{FRAC_1_SQRT_2, PI};
    let ring = [
        (1., 0.),
        (1., 1.),
        (0., 1.),
        (-1., 1.),
        (-1., 0.),
        (-1., -1.),
        (0., -1.),
        (1., -1.),
        (1., 0.),
    ];
    let net = ring
        .map(|(x, y)| vec![[3. * x, 3. * y, 0.], [-x, -y, 4.]])
        .to_vec();
    let weights = (0..9)
        .map(|i| vec![if i % 2 == 0 { 1. } else { FRAC_1_SQRT_2 }; 2])
        .collect();
    let surface = NurbsSurface::new(
        2,
        1,
        net,
        weights,
        vec![0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let rim = geom::Curve::Circle {
        frame: geom::Frame::new([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
        radius: 3.,
    };
    let a = [3., 0., 0.];
    let tip = [0., 0., 3.];
    let samples = haecceity::sampling::sample_edge(&rim, a, a, true, true);
    let edges = vec![
        Edge::new(
            geom::Curve::Line {
                origin: tip,
                dir: geom::unit(geom::sub(a, tip)).unwrap(),
            },
            tip,
            a,
            (0, 1),
            true,
            vec![tip, a],
        ),
        Edge::new(rim, a, a, (1, 1), true, samples),
    ];
    let mut uses = vec![(0, true), (1, true), (0, false)];
    for _ in 0..3 {
        let face = Face::new(
            geom::Surface::Freeform {
                kind: "BSPLINE",
                surface: Box::new(surface.clone()),
            },
            vec![Loop::new(uses.clone())],
        );
        let part = haecceity::Part::new(vec![face], edges.clone(), vec![]);
        let [area, flux] = part.face_mass(0).unwrap();
        relative(area, 9. * PI * 2_f64.sqrt(), 1e-11);
        relative(flux, 27. * PI, 1e-11);
        relative(part.face_moments(0).unwrap().area, area, 1e-11);
        uses.rotate_left(1);
    }
}

/// A quadratic hemisphere and the actual boundary curves of its control net.
/// The seam's two uses coincide in space but are one turn apart in u.
#[test]
fn a_spline_rim_with_a_doubled_seam_reaches_the_pole() {
    use haecceity::brep::{Edge, Face, Loop};
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};
    use std::f64::consts::{FRAC_1_SQRT_2 as W, PI};
    let a = [1., 0., 0.];
    let pole = [0., 0., 1.];
    let circle = vec![
        a,
        [1., 1., 0.],
        [0., 1., 0.],
        [-1., 1., 0.],
        [-1., 0., 0.],
        [-1., -1., 0.],
        [0., -1., 0.],
        [1., -1., 0.],
        a,
    ];
    let u = vec![0., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 4.];
    let v = vec![0., 0., 0., 1., 1., 1.];
    let w = vec![1., W, 1., W, 1., W, 1., W, 1.];
    let surface = NurbsSurface::new(
        2,
        2,
        circle
            .iter()
            .map(|&p| vec![p, geom::add(p, pole), pole])
            .collect(),
        w.iter().map(|&x| vec![x, x * W, x]).collect(),
        u.clone(),
        v.clone(),
    )
    .unwrap();
    let edge = |curve, end, j| {
        let curve = geom::Curve::Nurbs(curve);
        let samples = haecceity::sampling::sample_edge(&curve, a, end, true, j == 0);
        Edge::new(curve, a, end, (0, j), true, samples)
    };
    let rim = edge(NurbsCurve::new(2, circle, w, u).unwrap(), a, 0);
    let seam = edge(
        NurbsCurve::new(2, vec![a, [1., 0., 1.], pole], vec![1., W, 1.], v).unwrap(),
        pole,
        1,
    );
    let face = Face::new(
        geom::Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(surface),
        },
        vec![Loop::new(vec![(1, false), (0, true), (1, true)])],
    );
    let part = haecceity::Part::new(vec![face], vec![rim, seam], vec![]);
    let [area, flux] = part.face_mass(0).unwrap();
    relative(area, 2. * PI, 1e-11);
    relative(flux, 2. * PI, 1e-11);
    relative(part.face_moments(0).unwrap().area, area, 1e-11);
}

/// Rotate the two complementary circular segments about their chord.
/// The same carrier can produce either the lemon or the spindle.
#[test]
fn a_doubled_meridian_selects_one_sheet_of_a_revolved_circle() {
    use std::f64::consts::PI;
    let (header, _) = INNER_BAND.split_once("#19=").unwrap();
    let (r, h) = (5_f64, 3_f64);
    for d in [-4_f64, 4.] {
        let text = format!(
            "{header}
#19=AXIS1_PLACEMENT('',#15,#16);
#20=CARTESIAN_POINT('',({d:?},0.,0.));
#21=DIRECTION('',(0.,-1.,0.));
#22=DIRECTION('',({x:?},0.,-0.6));
#23=AXIS2_PLACEMENT_3D('',#20,#21,#22);
#24=CIRCLE('',#23,{r:?});
#25=SURFACE_OF_REVOLUTION('',#24,#19);
#26=CARTESIAN_POINT('',(0.,0.,-{h:?}));
#27=CARTESIAN_POINT('',(0.,0.,{h:?}));
#28=VERTEX_POINT('',#26);
#29=VERTEX_POINT('',#27);
#30=EDGE_CURVE('',#28,#29,#24,.T.);
#31=ORIENTED_EDGE('',*,*,#30,.F.);
#32=ORIENTED_EDGE('',*,*,#30,.T.);
#33=EDGE_LOOP('',(#31,#32));
#34=FACE_OUTER_BOUND('',#33,.T.);
#35=ADVANCED_FACE('',(#34),#25,.T.);
#36=CLOSED_SHELL('',(#35));
#37=MANIFOLD_SOLID_BREP('',#36);
#38=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#18,#37),#14);
#39=SHAPE_DEFINITION_REPRESENTATION(#9,#38);
ENDSEC;
END-ISO-10303-21;",
            x = -d / r
        );
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        let angle = (-d / r).acos();
        let area = 4. * PI * r * (h + d * angle);
        let volume = 2. * PI * (2. * h.powi(3) / 3. + d * (r * r * angle + d * h));
        let (v, a) = part.solid_mass(0).unwrap();
        relative(v, volume, 1e-11);
        relative(a, area, 1e-11);
        relative(part.face_moments(0).unwrap().area, area, 1e-11);
    }
}

/// A unit sphere in rational quadrants. The two outer u knots are
/// outside the active range. Its end basis functions still interpolate.
#[test]
fn a_closed_spline_can_have_knots_beyond_its_seam() {
    use haecceity::brep::{Face, Loop, Solid};
    use haecceity::nurbs::NurbsSurface;
    use std::f64::consts::{FRAC_1_SQRT_2 as W, PI};
    let ring = [
        (1., 0.),
        (1., 1.),
        (0., 1.),
        (-1., 1.),
        (-1., 0.),
        (-1., -1.),
        (0., -1.),
        (1., -1.),
        (1., 0.),
    ];
    let net = ring
        .map(|(x, y)| {
            vec![
                [0., 0., -1.],
                [x, y, -1.],
                [x, y, 0.],
                [x, y, 1.],
                [0., 0., 1.],
            ]
        })
        .to_vec();
    let weights = (0..9)
        .map(|i| {
            let w = if i % 2 == 0 { 1. } else { W };
            vec![w, w * W, w, w * W, w]
        })
        .collect();
    let surface = NurbsSurface::new(
        2,
        2,
        net,
        weights,
        vec![-1., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 5.],
        vec![-1., -1., -1., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let mut pole = Loop::new(vec![]);
    pole.vertex = Some([0., 0., -1.]);
    let face = Face::new(
        geom::Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(surface),
        },
        vec![pole],
    );
    let part = haecceity::Part::new(vec![face], vec![], vec![Solid::new(vec![0])]);
    let (volume, area) = part.solid_mass(0).unwrap();
    relative(area, 4. * PI, 1e-11);
    relative(volume, 4. * PI / 3., 1e-11);
}

/// A planar lens with sides x = ±2y(1−y) between the two poles.
/// Write the meridians one degree higher than the carrier.
#[test]
fn open_longitudes_between_two_poles_do_not_wind() {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};
    let a = [0., 0., 1.];
    let b = [0., 1., 1.];
    let surface = NurbsSurface::new(
        1,
        2,
        [-1., 1.].map(|x| vec![a, [x, 0.5, 1.], b]).to_vec(),
        vec![vec![1.; 3]; 2],
        vec![0., 0., 1., 1.],
        vec![0., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let edge = |x| {
        geom::Curve::Nurbs(
            NurbsCurve::new(
                3,
                vec![a, [x, 1. / 3., 1.], [x, 2. / 3., 1.], b],
                vec![1.; 4],
                vec![0., 0., 0., 0., 1., 1., 1., 1.],
            )
            .unwrap(),
        )
    };
    let mut edges = vec![(edge(2. / 3.), true), (edge(-2. / 3.), false)];
    for _ in 0..2 {
        let part = spline_with_edges(surface.clone(), edges.clone());
        let [area, flux] = part.face_mass(0).unwrap();
        relative(area, 2. / 3., 1e-11);
        relative(flux, area, 1e-11);
        edges.rotate_left(1);
    }
}

/// #791. Both top faces are graphs over rectangles with a rectangular
/// cutout. The case integrals use z = 1/2 + 3x²/10 + y/10, plus x^(3/2)/1000
/// on the pierced block. The carrier continues onto a second sheet.
#[test]
fn local_pcurves_choose_the_trimmed_sheet_of_a_folded_patch() {
    for (name, face, volume, area) in [
        (
            "folded-patch-notched-at-its-rim",
            7,
            0.48658855,
            4.126_738_556_694_416,
        ),
        (
            "patch-over-a-near-layer-pierced",
            9,
            0.543_369_075_536_654_8,
            5.070253321350833,
        ),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/{name}.step.gz"));
        let part = read_step_file(&path).unwrap();
        let moments = part.face_moments(face).unwrap();
        relative(part.face_mass(face).unwrap()[0], moments.area, 1e-12);
        let (v, a) = part.solid_mass(0).unwrap();
        relative(v, volume, 1e-11);
        relative(a, area, 1e-10);
    }
}

/// #790. The notched top again, selecting for one edge at a time the pcurve
/// on the folded patch itself instead of its neighbour's.
#[test]
fn a_folded_patch_keeps_its_sheet_when_an_edge_is_selected_on_it() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/folded-patch-notched-at-its-rim.step.gz");
    let bytes =
        haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
    let step = String::from_utf8(bytes).unwrap();
    // The top is ∫∫ √(1.01 + 0.36x²) over 0.09 ≤ x ≤ 1, 0 ≤ y ≤ 1, less
    // the notch over 0.09 ≤ x ≤ 0.5, 0 ≤ y ≤ 0.5.
    let strip = |x: f64| {
        0.5 * x * (1.01 + 0.36 * x * x).sqrt() + 1.01 / 1.2 * (0.6 * x / 1.01_f64.sqrt()).asinh()
    };
    let top = strip(1.) - strip(0.09) - 0.5 * (strip(0.5) - strip(0.09));
    for (neighbour, own) in [
        ("#295", "#302"),
        ("#356", "#363"),
        ("#402", "#409"),
        ("#459", "#466"),
        ("#507", "#516"),
        ("#553", "#573"),
    ] {
        let written = format!("({neighbour},{own}),.PCURVE_S1.");
        assert_eq!(step.matches(&written).count(), 1);
        let text = step.replace(&written, &format!("({own},{neighbour}),.PCURVE_S1."));
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        relative(part.face_mass(7).unwrap()[0], top, 1e-10);
        let (v, a) = part.solid_mass(0).unwrap();
        relative(v, 0.48658855, 1e-11);
        relative(a, 4.126_738_556_694_416, 1e-10);
    }
}

fn ruled_fold_triangle() -> haecceity::Part {
    let net = [0., 0., 0.25]
        .into_iter()
        .enumerate()
        .map(|(i, x)| [0., 1.].map(|v| [x, v + i as f64 / 256., 1.]).to_vec())
        .collect();
    let surface = haecceity::nurbs::NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.; 2]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let [a, b, c] = [[0.25, 0.25, 1.], [0.25, 0.75, 1.], [0., 1. / 128., 1.]];
    spline_with_edges(
        surface,
        vec![unit_line(a, b), unit_line(b, c), unit_line(c, a)],
    )
}

/// #790. S(u,v) = (u²/4, v + u/128, 1). At the left vertex the two
/// partials are parallel. Along each straight edge meeting it, dv/dx has
/// a square-root singularity. With v on the inside, u du/2 = dx.
#[test]
fn a_triangle_ending_at_the_fold_of_a_ruled_patch() {
    for moments_first in [false, true] {
        let part = ruled_fold_triangle();
        if moments_first {
            relative(part.face_moments(0).unwrap().area, 1. / 16., 1e-10);
        }
        let [area, flux] = part.face_mass(0).unwrap();
        for value in [area, flux, part.face_moments(0).unwrap().area] {
            relative(value, 1. / 16., 1e-10);
        }
    }
}

/// #815. Round-off at the converged fold vertex grows with the coordinates.
#[test]
fn a_placed_triangle_ending_at_the_fold_keeps_its_area() {
    let part = ruled_fold_triangle();
    for scale in [1., 10., 100., 1000.] {
        for rotate in [false, true] {
            let mut at = haecceity::step::IDENTITY;
            if rotate {
                // A quarter turn about z.
                at[0] = [0., -1., 0., 0.];
                at[1] = [1., 0., 0., 0.];
            }
            for (row, shift) in at.iter_mut().zip([10., 7., 3.]) {
                row[3] = shift * scale;
            }
            let moved = part.transformed(&at).unwrap();
            let [area, _] = moved.face_mass(0).unwrap();
            relative(area, 1. / 16., 1e-10);
            relative(moved.face_moments(0).unwrap().area, 1. / 16., 1e-10);
        }
    }
}

/// Declared limit of #815 (found by review): a foot at a fold that Newton does
/// not bring within the stall tolerance is refused whatever the cause, here
/// round-off of a rotated copy placed 1e4 mm from the origin (the recentred
/// retry still leaves residuals of 1e-10 to 3e-8 at the fold, above even the
/// 1e-9 cap). Main measures this triangle (0.0625 to 1e-11).
#[test]
fn a_rotated_triangle_far_from_the_origin_is_refused() {
    let part = ruled_fold_triangle();
    let mut at = haecceity::step::IDENTITY;
    at[0] = [0.6, -0.8, 0., 1e4];
    at[1] = [0.8, 0.6, 0., -7e3];
    at[2][3] = 3e3;
    let moved = part.transformed(&at).unwrap();
    assert_eq!(moved.face_mass(0), None);
    assert_eq!(moved.face_moments(0), None);
}

/// S = (u²/4, v + u/256, 1). Moving the left vertex along the fold
/// changes the probe's clearance to v = 0 without changing the area.
fn fold_triangle(height: f64) -> haecceity::Part {
    let net = [0., 0., 0.25]
        .into_iter()
        .enumerate()
        .map(|(i, x)| [0., 1.].map(|v| [x, v + i as f64 / 512., 1.]).to_vec())
        .collect();
    let surface = haecceity::nurbs::NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.; 2]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let [a, b, c] = [[0.25, 0.25, 1.], [0.25, 0.75, 1.], [0., height, 1.]];
    spline_with_edges(
        surface,
        vec![unit_line(a, b), unit_line(b, c), unit_line(c, a)],
    )
}

#[test]
fn a_stalled_side_probe_clear_of_the_other_sides_keeps_the_area() {
    // The lower side's control polygon is at least 0.00195 mm away.
    // The larger of the two probe residuals is about 0.00171 mm.
    let [area, flux] = fold_triangle(1. / 256.).face_mass(0).unwrap();
    relative(area, 1. / 16., 1e-10);
    relative(flux, 1. / 16., 1e-10);
}

#[test]
fn a_stalled_side_probe_within_reach_of_another_side_refuses_the_face() {
    // The corner itself is less than 0.001 mm from the stalled foot.
    assert_eq!(fold_triangle(1. / 1024.).face_mass(0), None);
}

/// The declared limit of the #815 refusal. The #790 triangle with every vertex
/// 1e-7 mm off the surface: Newton reaches the fold and main measures 1/16, but
/// a stall short of the target at a fold leaves the same residual, so the face
/// is refused. (Checked on main: 0.0625.)
#[test]
fn a_foot_at_a_fold_with_the_edge_off_the_surface_is_refused() {
    let net = [0., 0., 0.25]
        .into_iter()
        .enumerate()
        .map(|(i, x)| [0., 1.].map(|v| [x, v + i as f64 / 256., 1.]).to_vec())
        .collect();
    let surface = haecceity::nurbs::NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.; 2]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let z = 1. + 1e-7;
    let [a, b, c] = [[0.25, 0.25, z], [0.25, 0.75, z], [0., 1. / 128., z]];
    let part = spline_with_edges(
        surface,
        vec![unit_line(a, b), unit_line(b, c), unit_line(c, a)],
    );
    assert_eq!(part.face_mass(0), None);
}

/// #815. The closed quadratic runs along y = 0, up x = 3/4 and back
/// along y = (x − 1/4)². Its area is (1/2)³ / 3 = 1/24.
fn parabolic_trim(middle_y: f64) -> haecceity::Part {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};

    let net = [(0., 0.), (0.5, middle_y), (1., 1.)]
        .map(|(u, y)| vec![[u, y, 0.], [u + 1., y, 0.]])
        .to_vec();
    let surface = NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.; 2]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let a = [0.25, 0., 0.];
    let b = [0.5, 0., 0.];
    let rim = NurbsCurve::new(
        2,
        vec![
            a,
            b,
            [0.75, 0., 0.],
            [0.75, 0.125, 0.],
            [0.75, 0.25, 0.],
            b,
            a,
        ],
        vec![1.; 7],
        vec![0., 0., 0., 0.25, 0.25, 0.75, 0.75, 1., 1., 1.],
    )
    .unwrap();
    spline_with_edges(surface, vec![(geom::Curve::Nurbs(rim), true)])
}

/// S = (u + v, u², 0) over the whole patch: the side u = 0 is the fold line
/// y = 0, so every foot on it is a fold foot. The wire lies exactly on the
/// surface and the area is 1; Newton converges only linearly there and stops
/// short of the tolerance, so the face is refused although main measures it
/// (declared limit 3, found by review of #825).
#[test]
fn a_wire_running_along_the_fold_line_is_refused() {
    use haecceity::nurbs::NurbsCurve;

    let net = [(0., 0.), (0.5, 0.), (1., 1.)]
        .map(|(u, y)| vec![[u, y, 0.], [u + 1., y, 0.]])
        .to_vec();
    let surface = haecceity::nurbs::NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.; 2]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let parabola = |from: f64| {
        NurbsCurve::new(
            2,
            vec![[from, 0., 0.], [from + 0.5, 0., 0.], [from + 1., 1., 0.]],
            vec![1.; 3],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap()
    };
    let edges = vec![
        (geom::Curve::Nurbs(parabola(0.)), true),
        unit_line([1., 1., 0.], [2., 1., 0.]),
        (geom::Curve::Nurbs(parabola(1.)), false),
        unit_line([1., 0., 0.], [0.5, 0., 0.]),
        unit_line([0.5, 0., 0.], [0., 0., 0.]),
    ];
    let part = spline_with_edges(surface, edges);
    assert_eq!(part.face_mass(0), None);
    assert_eq!(part.face_moments(0), None);
}

#[path = "common/transferred_fold.rs"]
mod transferred_fold;

/// #815. The parabola stays at least 0.0015 mm from the fold. A failed
/// transfer must leave the spatial boundary available in every query order.
#[test]
fn a_rejected_transfer_keeps_the_projected_area_in_every_query_order() {
    let step = transferred_fold::step(-0.157, 1e-6);
    let mut reference = None;
    for a in 0..4 {
        for b in (0..4).filter(|&b| b != a) {
            for c in (0..4).filter(|&c| c != a && c != b) {
                let order = [a, b, c, 6 - a - b - c];
                let part = haecceity::read_step(step.as_bytes()).unwrap();
                let mut mass = None;
                let mut moments = None;
                let mut projected = None;
                let mut length = None;
                for query in order {
                    match query {
                        0 => mass = part.face_mass(0),
                        1 => moments = part.face_moments(0),
                        2 => projected = part.face_projected_moments(0, [0., 0., 1.]),
                        // Distinct stand-ins verify that both spatial edges were used.
                        _ => length = part.measured_boundary_length(0, |e| 1000. * (e + 1) as f64),
                    }
                }
                assert_eq!(mass.map(|m| m[0]), Some(0.08453333333333336), "{order:?}");
                let f = moments.unwrap();
                let (area, centre) = projected.unwrap();
                for value in [f.area, area] {
                    relative(value, 0.8 * 0.317 / 3., 1e-12);
                }
                assert_eq!(length, Some(3000.));
                let bits = (
                    mass.unwrap().map(f64::to_bits),
                    f.area.to_bits(),
                    f.centroid.map(f64::to_bits),
                    f.area_vector.map(f64::to_bits),
                    f.second_moments.map(|row| row.map(f64::to_bits)),
                    area.to_bits(),
                    centre.map(f64::to_bits),
                );
                assert_eq!(*reference.get_or_insert(bits), bits, "{order:?}");
            }
        }
    }
}

/// The same fold surface S = (u + v, u², 0). The wire is the parabola
/// y = (x − 1)² from x = 0.6 to 1.4, closed by the line y = 0.16, exactly on
/// the surface; it touches the fold line y = 0 only at (1, 0). Its area is
/// 0.16 × 0.8 − 2 × 0.4³ / 3 = 0.085333…, and main measures it. A foot at a
/// single tangential touch of the fold is refused all the same (declared
/// limit 1, found by review of #825).
#[test]
fn a_wire_touching_the_fold_line_is_refused() {
    use haecceity::nurbs::NurbsCurve;

    let net = [(0., 0.), (0.5, 0.), (1., 1.)]
        .map(|(u, y)| vec![[u, y, 0.], [u + 1., y, 0.]])
        .to_vec();
    let surface = haecceity::nurbs::NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.; 2]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let parabola = NurbsCurve::new(
        2,
        vec![[0.6, 0.16, 0.], [1., -0.16, 0.], [1.4, 0.16, 0.]],
        vec![1.; 3],
        vec![0., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let part = spline_with_edges(
        surface,
        vec![
            (geom::Curve::Nurbs(parabola), true),
            unit_line([1.4, 0.16, 0.], [0.6, 0.16, 0.]),
        ],
    );
    assert_eq!(part.face_mass(0), None);
    assert_eq!(part.face_moments(0), None);
}

#[test]
fn a_stalled_projection_refuses_only_its_own_face() {
    // S = (u + v, u², 0). The walk stalls as it leaves the fold at u = 0.
    let stalled = parabolic_trim(0.).face_mass(0);
    // Same thread and same trim on the regular S = (u + v, u, 0).
    let [area, flux] = parabolic_trim(0.5).face_mass(0).unwrap();
    relative(area, 1. / 24., 1e-11);
    assert_eq!(flux, 0.);
    assert_eq!(stalled, None);
}

#[test]
fn moments_first_refuse_a_stalled_projection() {
    let part = parabolic_trim(0.);
    assert!(part.face_moments(0).is_none());
    assert_eq!(part.face_mass(0), None);
}

/// S = (32u², 128v + u, 1). At the left vertex the partials are parallel.
/// Newton stalls there, but the rim is only 1e-10 mm above the surface,
/// inside the 1e-9 mm tolerance for this net.
#[test]
fn a_stalled_projection_within_tolerance_keeps_the_triangle() {
    let surface = haecceity::nurbs::NurbsSurface::new(
        2,
        1,
        vec![
            vec![[0., 0., 1.], [0., 128., 1.]],
            vec![[0., 0.5, 1.], [0., 128.5, 1.]],
            vec![[32., 1., 1.], [32., 129., 1.]],
        ],
        vec![vec![1.; 2]; 3],
        vec![0., 0., 0., 1., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let z = 1. + 1e-10;
    let [a, b, c] = [[32., 32., z], [32., 96., z], [0., 1., z]];
    let part = spline_with_edges(
        surface,
        vec![unit_line(a, b), unit_line(b, c), unit_line(c, a)],
    );
    let [area, flux] = part.face_mass(0).unwrap();
    relative(area, 1024., 1e-11);
    relative(flux, area, 1e-11);
}

/// The side u = 0 of S = (u, uv, 1) collapses to a pole. Its v partial
/// vanishes, so a vertex just above it still uses the pole recovery.
#[test]
fn a_vanishing_partial_at_a_pole_keeps_the_triangle() {
    let pole = [0., 0., 1.];
    let surface = haecceity::nurbs::NurbsSurface::new(
        1,
        1,
        vec![vec![pole, pole], vec![[1., 0., 1.], [1., 1., 1.]]],
        vec![vec![1.; 2]; 2],
        vec![0., 0., 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let a = [0., 0., 1. + 1e-8];
    let (b, c) = ([0.75, 0.125, 1.], [0.75, 0.625, 1.]);
    let part = spline_with_edges(
        surface,
        vec![unit_line(a, b), unit_line(b, c), unit_line(c, a)],
    );
    let [area, flux] = part.face_mass(0).unwrap();
    relative(area, 3. / 16., 1e-11);
    relative(flux, area, 1e-11);
}

/// #790. A strip of S = (d u, v, (u-a)²) with 1/4 <= v <= 3/4.
/// The many spans along u = 1 put little weight on any one inner line.
/// Their combined split discrepancy at the sharp bend used to refuse the face.
#[test]
fn small_split_errors_at_a_bend_accumulate_across_the_boundary() {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};

    let (a, d) = (0.37, 1e-4);
    let knots = vec![0., 0., 0., 1., 1., 1.];
    let point = |u: f64, v| [d * u, v, (u - a).powi(2)];
    let rim = |v, lo, hi| {
        let middle = [0.5 * (lo + hi) * d, v, (lo - a) * (hi - a)];
        vec![point(lo, v), middle, point(hi, v)]
    };
    let net = rim(0., 0., 1.)
        .into_iter()
        .zip(rim(1., 0., 1.))
        .map(|(p, q)| vec![p, q])
        .collect();
    let surface = NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.; 2]; 3],
        knots.clone(),
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    // Give the projection a vertex at the turn and one on each side of it.
    let arc = |v, w: &[f64]| {
        geom::Curve::Nurbs(
            NurbsCurve::new(2, rim(v, w[0], w[1]), vec![1.; 3], knots.clone()).unwrap(),
        )
    };
    let cuts = [0., a - d, a, a + d, 1.];
    let mut edges: Vec<_> = cuts.windows(2).map(|w| (arc(0.25, w), true)).collect();
    let spans: Vec<_> = (0..=64).map(|i| f64::from(i) / 64.).collect();
    let side = NurbsCurve::new(
        1,
        spans.iter().map(|t| point(1., 0.25 + 0.5 * t)).collect(),
        vec![1.; 65],
        [vec![0.], spans, vec![1.]].concat(),
    )
    .unwrap();
    edges.push((geom::Curve::Nurbs(side), true));
    edges.extend(cuts.windows(2).rev().map(|w| (arc(0.75, w), false)));
    edges.push(unit_line(point(0., 0.75), point(0., 0.25)));

    // The normal is (-2(u-a), 0, d), with position flux d(a²-u²).
    let g = |t: f64| 0.25 * (t * t.hypot(d) + d * d * (t / d).asinh());
    let exact = 0.5 * (g(2. * a) + g(2. * (1. - a)));
    for moments_first in [false, true] {
        let part = spline_with_edges(surface.clone(), edges.clone());
        if moments_first {
            relative(part.face_moments(0).unwrap().area, exact, 1e-11);
        }
        let [area, flux] = part.face_mass(0).unwrap();
        relative(area, exact, 1e-11);
        relative(flux, 0.5 * d * (a * a - 1. / 3.), 1e-11);
        relative(part.face_moments(0).unwrap().area, exact, 1e-11);
    }
}

/// Both closed rims reproduce the spline's full knot vectors, poles and
/// weights. The two uses of the seam run in opposite directions.
#[test]
fn closed_spline_rims_bound_a_whole_chamfer() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/chamfer_sweep_caps.step.gz");
    let part = read_step_file(&path).unwrap();
    // Independent de Boor integration of the STEP trim, Gauss orders 8 and 12
    // on each of 604 spans. The solid reference is springrep 2.3.0's.
    let [area, flux] = part.face_mass(3).unwrap();
    relative(area, 6.147_996_493_270_569, 1e-11);
    relative(flux, -4.123_412_722_177_31, 1e-11);
    relative(part.face_moments(3).unwrap().area, area, 1e-11);
    let (v, a) = part.solid_mass(0).unwrap();
    relative(v, 178.645_241_507_200_2, 1e-9);
    relative(a, 202.006_420_150_561_4, 1e-9);
}

#[test]
fn fitted_rims_need_not_project_into_the_corner_rectangle() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/chamfer_repeated_knot.step.gz");
    let part = read_step_file(&path).unwrap();
    // The corner-tangent projection puts the first vertex at u = 1.026...
    // De Boor on the file's actual pcurves and all 390 surface spans,
    // Gauss orders 8 and 12. Solid V and A from springrep 2.3.0.
    let [area, flux] = part.face_mass(6).unwrap();
    relative(area, 31.276_317_089_326_78, 1e-11);
    relative(flux, -84.892_451_073_891_13, 1e-11);
    relative(part.face_moments(6).unwrap().area, area, 1e-11);
    let (v, a) = part.solid_mass(0).unwrap();
    relative(v, 2_560.159_285_020_757, 1e-9);
    relative(a, 1_281.519_283_947_129_7, 1e-9);

    // Keep the same vertices and pcurves but bow a 3D master away from
    // the patch. A local pcurve alone cannot authorize the answer.
    let bytes =
        haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
    let step = String::from_utf8(bytes).unwrap();
    let changed = step.replace(
        "#1953=CARTESIAN_POINT('',(0.0,",
        "#1953=CARTESIAN_POINT('',(0.01,",
    );
    assert_ne!(step, changed);
    let part = haecceity::read_step(changed.as_bytes()).unwrap();
    assert!(part.face_mass(6).is_none());
}

#[test]
fn fitted_rims_on_a_rational_strip_without_an_affine_chart() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fillet_repeated_knot.step.gz");
    let part = read_step_file(&path).unwrap();
    // Rational de Boor, Gauss orders 12 and 16 on each of 262 spans
    // with the end trims integrated separately. Solid from springrep 2.3.0.
    let [area, flux] = part.face_mass(6).unwrap();
    relative(area, 27.358_017_731_646_7, 1e-11);
    relative(flux, -79.659_784_018_919_26, 1e-11);
    relative(part.face_moments(6).unwrap().area, area, 1e-11);
    let (v, a) = part.solid_mass(0).unwrap();
    relative(v, 2_567.428_547_668_121, 1e-9);
    relative(a, 1_286.029_735_486_653_2, 1e-9);
}

/// #790. At height z the original rectangle occupies one angular interval
/// per radius. Turning it adds π/2 to each interval. Integrate that union
/// and its exposed surfaces, including the two flat sectors at z = ±2.
#[test]
fn a_turned_coin_has_a_complete_patch_tangent_at_its_rim() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/coin-turned-about-a-line-through-its-rim.step.gz");
    let part = read_step_file(&path).unwrap();
    // Face #2127 is the planar ruled patch at z = -2. Integrating the
    // STEP quintic rows span by span gives this area (55-digit arithmetic).
    let area = 0.196_349_540_829_770_62;
    relative(part.face_moments(6).unwrap().area, area, 1e-12);
    let [a, flux] = part.face_mass(6).unwrap();
    relative(a, area, 1e-12);
    relative(flux, 2. * area, 1e-12);
    let (v, a) = part.solid_mass(0).unwrap();
    // Other faces already measured on the base approximate the circular sweep with polynomials.
    relative(v, 46.547_001_074_934_47, 1e-9);
    relative(a, 71.455_057_153_901_05, 1e-9);
}

/// #790. A quarter sphere of radius 3 joins two straight runs. Its
/// generating circle covers the sphere twice, with opposite normals.
#[test]
fn round_pipe_meridians_bound_one_quarter_of_the_sphere() {
    use std::f64::consts::PI;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/round-cornered-pipe.step.gz");
    let part = read_step_file(&path).unwrap();
    let [a, flux] = part.face_mass(2).unwrap();
    relative(a, 9. * PI, 1e-12);
    relative(flux, -27. * PI, 1e-12);
    relative(part.face_moments(2).unwrap().area, 9. * PI, 1e-12);
    // Subtract one quarter of the cylinders' Steinmetz overlap and
    // the two covered strips, then add the outer ball quadrant.
    let (v, a) = part.solid_mass(0).unwrap();
    relative(v, 549. * PI - 36., 1e-12);
    relative(a, 387. * PI - 36., 1e-12);
}

/// The end wall is 60° of the zone |z| ≤ 1/2 of the sphere ρ² + z² = 121.25.
/// The pin's rim splits it into two faces, each on a circle revolved about z:
/// that circle covers the zone twice, with opposite normals. The rim leaves
/// the start plane by φ(z) = atan(√(1/4 − z²)/11), and dA = R dφ dz.
#[test]
fn a_revolved_rim_keeps_its_sheet_of_the_sphere_from_every_loop_start() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/pin-swung-through-ring-sector.step.gz");
    let bytes =
        haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
    let step = String::from_utf8(bytes).unwrap();
    let r = 121.25_f64.sqrt();
    let lune = 0.392_901_712_857_782_77;
    let areas = [(7, lune), (10, r * std::f64::consts::FRAC_PI_3 - lune)];
    let loops = [
        vec!["#1032", "#1033"],
        vec!["#1117", "#1118", "#1119", "#1120"],
    ];
    for start in 0..4 {
        let mut text = step.clone();
        for edges in &loops {
            let mut turned = edges.clone();
            turned.rotate_left(start % edges.len());
            let written = format!("EDGE_LOOP('',({}))", edges.join(","));
            assert_eq!(text.matches(&written).count(), 1);
            text = text.replace(&written, &format!("EDGE_LOOP('',({}))", turned.join(",")));
        }
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        for (face, want) in areas {
            let [area, flux] = part.face_mass(face).unwrap();
            // Open CASCADE's fitted edges weave up to 6e-8 mm either side of
            // the exact sections. The net area between them is 7.4e-11 mm² on
            // the first face and 5.5e-11 mm² on the second.
            relative(area, want, 1e-10 / want);
            relative(flux, r * want, 1e-10 / want);
            relative(part.face_moments(face).unwrap().area, area, 1e-12);
        }
        let (volume, area) = part.solid_mass(0).unwrap();
        // Coordinates written to 1e-12 mm, and four faces on the fitted edges,
        // move the volume by at most 1e-9 mm³ and the area by 1e-9 mm².
        relative(volume, 53.843_407_424_025_07, 2e-11);
        relative(area, 198.492_307_787_489_7, 1e-11);
    }
}

fn changed_trim_refuses(name: &str, face: usize, from: &str, to: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/{name}.step.gz"));
    let bytes =
        haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
    let step = String::from_utf8(bytes).unwrap();
    assert_eq!(step.matches(from).count(), 1);
    let part = haecceity::read_step(step.replace(from, to).as_bytes()).unwrap();
    assert!(part.face_mass(face).is_none());
}

fn bench_trim(name: &str, faces: &[(usize, f64, f64)], solid: (f64, f64), tolerance: f64) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/{name}.step.gz"));
    let part = read_step_file(&path).unwrap();
    for &(face, area, flux) in faces {
        let [a, f] = part.face_mass(face).unwrap();
        relative(a, area, 1e-10);
        relative(f, flux, 1e-10);
        relative(part.face_moments(face).unwrap().area, area, 1e-10);
    }
    let (v, a) = part.solid_mass(0).unwrap();
    relative(v, solid.0, tolerance);
    relative(a, solid.1, tolerance);
}

#[test]
fn split_spline_rims_and_a_repeated_seam() {
    // Rational de Boor on the full strip, orders 12 and 16 per knot span.
    bench_trim(
        "nb-tee",
        &[(5, 26.503_809_871_364_77, 146.440_019_180_099_17)],
        (4_786.206_212_384_999, 1_906.169_728_39),
        1e-10,
    );
    // Bow one spatial segment while keeping the vertices and all pcurves.
    changed_trim_refuses(
        "nb-tee",
        5,
        "#680=CARTESIAN_POINT('',(0.122",
        "#680=CARTESIAN_POINT('',(0.132",
    );
}

#[test]
fn transferred_spherical_trims_cut_into_the_fillet() {
    // De Boor on each knot cell minus the projected spherical pcurve's
    // strip, split at contacts with u0, Gauss orders 14 and 20.
    // Solid reference from OCCT GProp on this particular export.
    bench_trim(
        "oc-vane",
        &[
            (3, 207.164_511_995_294_4, -1_872.666_376_078_372_2),
            (6, 207.034_629_879_948_03, -1_871.520_070_381_162),
        ],
        (199_664.851_452_732_75, 68_173.026_853_174_33),
        1e-9,
    );
    // A small change on the other patch leaves the transverse endpoints
    // intact but breaks equality of the shared rational control nets.
    changed_trim_refuses(
        "oc-vane",
        3,
        "#1442 = CARTESIAN_POINT('',(87.781811",
        "#1442 = CARTESIAN_POINT('',(87.781812",
    );
}

#[test]
fn spatial_lens_trim_is_separated_from_the_terminal_span() {
    // De Boor on both cubic edges and the rational sphere, projecting
    // radially. Outer/inner orders 6/10 and 9/14 per span.
    bench_trim(
        "sr-lens",
        &[(0, 62.831_853_047_940_62, 163.362_817_910_332_46)],
        (108.908_545_324_446_17, 125.663_706_143_591_72),
        5e-10,
    );
    // Pull the terminal control hull into the plane of the trim.
    changed_trim_refuses(
        "sr-lens",
        0,
        "#53=CARTESIAN_POINT('',(-8.0,",
        "#53=CARTESIAN_POINT('',(0.0,",
    );
}

/// A profile sheet over y in [0, 1], as a spline of the given degree with
/// `inner` knots inserted from the profile's homogeneous blossom, trimmed to
/// `trim` by edges that keep the profile's own single span.
fn profile_sheet(
    blossom: impl Fn(&[f64]) -> [f64; 3],
    degree: usize,
    inner: &[f64],
    trim: [f64; 2],
    moved: Option<(usize, geom::V3)>,
    start: usize,
) -> haecceity::Part {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};
    let clamp =
        |inner: &[f64], p: usize| [vec![0.; p + 1], inner.to_vec(), vec![1.; p + 1]].concat();
    let poles = |knots: &[f64], y: f64| -> (Vec<geom::V3>, Vec<f64>) {
        (0..knots.len() - degree - 1)
            .map(|i| {
                let [x, z, w] = blossom(&knots[i + 1..=i + degree]);
                ([x / w, y, z / w], w)
            })
            .unzip()
    };
    let knots = clamp(inner, degree);
    let columns = [0., 0.5, 1.].map(|y| poles(&knots, y));
    let mut net: Vec<Vec<_>> = (0..columns[0].0.len())
        .map(|i| columns.iter().map(|c| c.0[i]).collect())
        .collect();
    if let Some((row, by)) = moved {
        net[row][1] = geom::add(net[row][1], by);
    }
    let weights = columns[0].1.iter().map(|&w| vec![w; 3]).collect();
    let surface = NurbsSurface::new(degree, 2, net, weights, knots, clamp(&[], 2)).unwrap();
    let side = |y: f64| {
        let k = clamp(&[], degree);
        let (points, weights) = poles(&k, y);
        NurbsCurve::new(degree, points, weights, k).unwrap()
    };
    let [low, high] = trim.map(side);
    let line = |t: f64, a: &NurbsCurve, b: &NurbsCurve| unit_line(a.value(t), b.value(t));
    let mut edges = vec![line(1., &low, &high), line(0., &high, &low)];
    edges.insert(0, (geom::Curve::Nurbs(low), true));
    edges.insert(2, (geom::Curve::Nurbs(high), false));
    edges.rotate_left(start);
    spline_with_edges(surface, edges)
}

/// A narrow terminal knot span on a curved profile hides nothing when it
/// continues the next span's polynomial. One profile is the cubic
/// (u - 4u³/3, 2u²), of speed 1 + 4u² and so of length 7/3; the other is a
/// rational unit arc of 120°. A pole of the run that leaves the polynomial
/// is still refused, although every edge still lies on the surface.
#[test]
fn a_narrow_end_span_may_continue_a_curved_profile() {
    let cubic = |t: &[f64]| {
        let [a, b, c] = [t[0], t[1], t[2]];
        [
            (a + b + c) / 3. - 4. * a * b * c / 3.,
            2. * (a * b + b * c + c * a) / 3.,
            1.,
        ]
    };
    let h = 3_f64.sqrt() / 2.;
    let arc = move |t: &[f64]| {
        let (a, b) = (t[0], t[1]);
        let [p, q, r] = [(1. - a) * (1. - b), a + b - 2. * a * b, a * b];
        [p + q / 2. - r / 2., h * (q + r), p + q / 2. + r]
    };
    let d = 1_f64 / 32768.;
    let third = 2. * std::f64::consts::PI / 3.;
    for start in 0..4 {
        for trim in [[0., 1.], [0.25, 0.75]] {
            let width = trim[1] - trim[0];
            for (part, area, flux) in [
                (
                    profile_sheet(cubic, 3, &[1. - 2. * d, 1. - d], trim, None, start),
                    7. / 3.,
                    -6. / 5.,
                ),
                (
                    profile_sheet(arc, 2, &[d], trim, None, start),
                    third,
                    -third,
                ),
            ] {
                let [a, f] = part.face_mass(0).unwrap();
                relative(a, area * width, 1e-12);
                relative(f, flux * width, 1e-12);
                relative(part.face_moments(0).unwrap().area, area * width, 1e-12);
            }
        }
        // The next to last of the cubic's six rows is on no edge.
        for by in [1e-3, 1e-6, 1e-11] {
            let inner = [1. - 2. * d, 1. - d];
            for by in [[by, 0., 0.], [0., by, 0.], [0., 0., by]] {
                let part = profile_sheet(cubic, 3, &inner, [0., 1.], Some((4, by)), start);
                assert!(part.face_mass(0).is_none(), "{by:?}");
            }
        }
    }
}

/// A spline face closed in v between two rims, with no seam edge, is measured (#853): a boss of
/// radius 8 and height 10, rounded at 2.
#[test]
fn a_rounded_edge_closed_in_v_without_a_seam_edge_is_measured() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/boss_rounded_no_seam.step");
    let part = read_step_file(&path).unwrap();
    let pi = std::f64::consts::PI;
    let (volume, area) = part.solid_mass(0).unwrap();
    relative(volume, 1768. * pi / 3. + 12. * pi * pi, 1e-12);
    relative(area, 236. * pi + 12. * pi * pi, 1e-12);
}

/// S(u, v) = (200 u (1 − u), 20 v, gap u): a sheet 20 mm wide bent back on
/// itself 50 mm out, its legs ending the gap apart. The profile's length is
/// ∫ √(200² s² + gap²) ds over 0 ≤ s ≤ 1. Its loop begins at the given side.
fn hairpin(gap: f64, first: usize) -> (haecceity::Part, f64) {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};

    let profile = [[0., 0.], [100., gap / 2.], [0., gap]];
    let at = |i: usize, y: f64| [profile[i][0], y, profile[i][1]];
    let knots = || vec![0., 0., 0., 1., 1., 1.];
    let surface = NurbsSurface::new(
        2,
        1,
        (0..3).map(|i| vec![at(i, 0.), at(i, 20.)]).collect(),
        vec![vec![1.; 2]; 3],
        knots(),
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let bend = |y: f64| {
        let points = (0..3).map(|i| at(i, y)).collect();
        geom::Curve::Nurbs(NurbsCurve::new(2, points, vec![1.; 3], knots()).unwrap())
    };
    let mut edges = vec![
        (bend(0.), true),
        unit_line(at(2, 0.), at(2, 20.)),
        (bend(20.), false),
        unit_line(at(0, 20.), at(0, 0.)),
    ];
    edges.rotate_left(first);
    let a = 200f64;
    let length = 0.5 * a.hypot(gap) + gap * gap / (2. * a) * (a / gap).asinh();
    (spline_with_edges(surface, edges), 20. * length)
}

/// Seeded feet of the second leg settled on the first, less than the 0.05 mm away that a
/// seeded search may miss by, and the walk ran out and back on one leg: main measured
/// 0.00025 mm² at a gap of 0.05 mm. The edges bound gap × 20 mm², 4000 times that.
#[test]
fn these_even_hairpins_are_measured_whole_or_refused() {
    for gap in [1., 0.1, 0.05, 0.02, 0.01] {
        for first in 0..4 {
            let (part, area) = hairpin(gap, first);
            for got in [
                part.face_mass(0).map(|m| m[0]),
                part.face_moments(0).map(|m| m.area),
            ] {
                // Main measures the wider ones.
                assert!(
                    got.map_or(gap < 0.1, |got| (got - area).abs() <= 1e-9 * area),
                    "gap {gap}, first {first}: {got:?}"
                );
            }
        }
    }
    // One bent edge 0.03 mm off the sheet at the tip: its sides are not all its edges, and no
    // whole patch stands in. Main: 0.00025 mm².
    let (part, _) = hairpin(0.05, 0);
    let mut edges = part.edges.clone();
    let points = vec![[0.; 3], [100., 0., 0.025 + 0.06], [0., 0., 0.05]];
    let knots = vec![0., 0., 0., 1., 1., 1.];
    let bulge = haecceity::nurbs::NurbsCurve::new(2, points, vec![1.; 3], knots).unwrap();
    edges[0].curve = geom::Curve::Nurbs(bulge);
    edges[0].samples = (0..=16)
        .map(|j| edges[0].curve.value(j as f64 / 16.))
        .collect();
    let loose = haecceity::Part::new(part.faces.clone(), edges, vec![]);
    assert_eq!(loose.face_mass(0), None);
    assert_eq!(loose.face_moments(0), None);
}

/// Right faces whose area vector misses that of their loose edges widely: `late_turn.step` by
/// 0.0999 of its area, and a sliver of 5.5e-8 mm² (the file states 0.01 mm) by 4 times it.
#[test]
fn a_face_with_loose_edges_keeps_its_area() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/late_turn.step");
    let part = read_step_file(&path).unwrap();
    relative(part.face_mass(0).unwrap()[0], 29.999_997_002_997_006, 1e-12);
    let Some(corpus) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&corpus.join("cadgenbench_inputs/cgb242.step.gz")).unwrap();
    relative(
        part.face_mass(483).unwrap()[0],
        5.462_467_435_501_151_6e-8,
        1e-6,
    );
}

/// A planar face whose one edge has shrunk to a point has no area, and is not refused for it.
#[test]
fn a_face_shrunk_to_a_point_has_no_area() {
    use haecceity::brep::{Edge, Face, Loop};
    let at = [1., 2., 3.];
    let rim = haecceity::nurbs::NurbsCurve::new(
        2,
        vec![at; 3],
        vec![1.; 3],
        vec![0., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let edge = Edge::new(geom::Curve::Nurbs(rim), at, at, (0, 0), true, vec![at; 17]);
    let plane = geom::Surface::Plane {
        frame: geom::Frame::new(at, [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
    };
    let face = Face::new(plane, vec![Loop::new(vec![(0, true)])]);
    let part = haecceity::Part::new(vec![face], vec![edge], vec![]);
    assert_eq!(part.face_mass(0).map(|m| m[0]), Some(0.));
}

/// The legs of a bent sheet of different length: the edges bound `short` × 20 mm² across the
/// mouth, just what a walk out and back on one leg leaves. Main: 40 mm² for 1980 at 2 mm.
/// Asked for the moments first or the mass first, the answer is one.
#[test]
fn these_uneven_hairpins_are_measured_whole_or_refused() {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};
    // By fine integration of the profile's length, times 20 mm.
    for (gap, short, area) in [
        (0.05, 10., 1_905.264_4),
        (0.04, 2., 1_980.202_8),
        (0.04, 0.5, 1_995.013_3),
        (0.02, 20., 1_822.222_5),
    ] {
        let profile = [[0., 0.], [100., gap / 2.], [short, gap]];
        let at = |i: usize, y: f64| [profile[i][0], y, profile[i][1]];
        let knots = || vec![0., 0., 0., 1., 1., 1.];
        let net = (0..3).map(|i| vec![at(i, 0.), at(i, 20.)]).collect();
        let ones = vec![vec![1.; 2]; 3];
        let skin = NurbsSurface::new(2, 1, net, ones, knots(), vec![0., 0., 1., 1.]).unwrap();
        // `off`: the bend at y = 0 leaves the sheet, so that no whole patch stands in.
        let sheet = |first: usize, off: f64| {
            let bend = |y: f64, off: f64| {
                let mut points: Vec<_> = (0..3).map(|i| at(i, y)).collect();
                points[1][1] -= off;
                geom::Curve::Nurbs(NurbsCurve::new(2, points, vec![1.; 3], knots()).unwrap())
            };
            let mut edges = vec![
                (bend(0., off), true),
                unit_line(at(2, 0.), at(2, 20.)),
                (bend(20., 0.), false),
                unit_line(at(0, 20.), at(0, 0.)),
            ];
            edges.rotate_left(first);
            spline_with_edges(skin.clone(), edges)
        };
        for first in 0..4 {
            let whole = sheet(first, 0.);
            let got = whole.face_mass(0).unwrap()[0];
            assert!(
                (got / area - 1.).abs() < 1e-7,
                "{gap} {short} {first}: {got}"
            );
            assert_eq!(whole.face_moments(0).unwrap().area, got);
            for moments_first in [false, true] {
                let part = sheet(first, 1e-3);
                if moments_first {
                    assert_eq!(part.face_moments(0), None, "{gap} {short} {first}");
                }
                assert_eq!(part.face_mass(0), None, "{gap} {short} {first}");
                assert_eq!(part.face_moments(0), None, "{gap} {short} {first}");
            }
        }
    }
}

fn synthetic(name: &str) -> haecceity::Part {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    read_step_file(&fixtures.join(name)).unwrap()
}

/// Faces of solids with one bound written the wrong way round, a hole through a dome and the
/// side of a vase: the neighbours show it, and the area stands.
#[test]
fn a_loop_written_the_wrong_way_round_keeps_its_face() {
    let dome = synthetic("dome_hole_reversed.step.gz");
    relative(dome.face_mass(1).unwrap()[0], 998.938_070_170_247_6, 1e-9);
    relative(dome.solid_mass(0).unwrap().0, 13_631.263_985_883_103, 1e-9);
    let vase = synthetic("vase_side_loop_reversed.step.gz");
    relative(vase.face_mass(1).unwrap()[0], 1_754.566_249_984_079_1, 1e-9);
    relative(vase.solid_mass(0).unwrap().0, 10_305.036_806_324_94, 1e-9);
}

/// A cube with a thin fin, its skin bent like a hairpin and lost by the walk, every face's sense
/// written the wrong way round. The fin's skin is refused, not its raw terms: the repair needs
/// the solid's signed volume to turn the senses back.
#[test]
fn a_refused_face_does_not_stop_its_solid_from_being_turned() {
    let part = synthetic("hairpin_fin_senses_turned.step.gz");
    assert_eq!(part.face_mass(0), None);
    assert_eq!(part.face_moments(0), None);
    assert_eq!(part.solid_mass(0), None);
    assert_eq!(part.solid_inertia(0), None);
    assert_eq!(part.volume_centroid(), None);
    let centre = [-25., 25., 0.];
    for face in 1..part.faces.len() {
        let moments = part.face_moments(face).unwrap();
        let out = geom::sub(moments.centroid, centre);
        assert!(geom::dot(moments.area_vector, out) > 0., "face {face}");
    }
}

/// The same fin as a cavity of a ball, its shell listed plainly. The reader turns such a shell
/// by its signed volume, and refuses the file where there is none.
#[test]
fn a_refused_face_in_a_cavity_does_not_stop_the_read() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let file = std::fs::File::open(fixtures.join("hairpin_fin_senses_turned.step.gz")).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(file), &mut text).unwrap();
    let ball = "#300=CARTESIAN_POINT('',(0.,0.,0.));
#301=DIRECTION('',(0.,0.,1.));
#302=DIRECTION('',(1.,0.,0.));
#303=AXIS2_PLACEMENT_3D('',#300,#301,#302);
#304=SPHERICAL_SURFACE('',#303,150.);
#305=CARTESIAN_POINT('',(0.,0.,-150.));
#306=VERTEX_POINT('',#305);
#307=VERTEX_LOOP('',#306);
#308=FACE_BOUND('',#307,.T.);
#309=ADVANCED_FACE('',(#308),#304,.T.);
#310=CLOSED_SHELL('',(#309));
#221=BREP_WITH_VOIDS('',#310,(#220));";
    let solid = "#221=MANIFOLD_SOLID_BREP('',#220);";
    assert!(text.contains(solid));
    let part = haecceity::step::read_step(text.replace(solid, ball).as_bytes()).unwrap();
    assert_eq!(part.faces.len(), 9);
    assert_eq!(part.face_mass(1), None);
    assert_eq!(part.solid_mass(0), None);
}

/// What each query gives, asked in turn from `first` on: mass, moments, solid mass, centroid and
/// inertia, as text.
fn answers(part: &haecceity::Part, first: usize) -> [String; 5] {
    let mut out = std::array::from_fn(|_| String::new());
    let faces = 0..part.faces.len();
    let solids = 0..part.solids.len();
    for query in (0..5).map(|k| (first + k) % 5) {
        out[query] = match query {
            0 => format!(
                "{:?}",
                faces.clone().map(|f| part.face_mass(f)).collect::<Vec<_>>()
            ),
            1 => format!(
                "{:?}",
                faces
                    .clone()
                    .map(|f| part.face_moments(f))
                    .collect::<Vec<_>>()
            ),
            2 => format!(
                "{:?}",
                solids
                    .clone()
                    .map(|s| part.solid_mass(s))
                    .collect::<Vec<_>>()
            ),
            3 => format!("{:?}", part.volume_centroid()),
            _ => format!(
                "{:?}",
                solids
                    .clone()
                    .map(|s| part.solid_inertia(s))
                    .collect::<Vec<_>>()
            ),
        };
    }
    out
}

/// A thin fin on a trimmed skin, and a quarter turn of a thin fold, their bent edges off the
/// nominal by 1e-3 and 1e-6 mm. With the moments asked first, the walk refined for them stood
/// for the mass's, and the faces were refused; with the mass first they were not.
#[test]
fn a_verdict_does_not_depend_on_what_is_asked_first() {
    for name in [
        "thin_fin_moments_lose_a_strip.step.gz",
        "thin_fold_quarter_turn.step.gz",
        "tube_rims_miss_closing.step.gz",
        "thin_hairpin_far_away.step.gz",
    ] {
        let want = answers(&synthetic(name), 0);
        assert!(want[0].starts_with("[Some"), "{name}: {}", want[0]);
        for first in 1..5 {
            assert_eq!(
                answers(&synthetic(name), first),
                want,
                "{name}, {first} first"
            );
        }
        // Copies read their own faces, or carry them, whichever the source was asked for. (Turned
        // in place: moved aside, the fin's walk for its mass loses the strip as well, by its
        // coordinates' rounding, and is refused; main published 6000.0001.)
        let turn = [[0., -1., 0., 0.], [1., 0., 0., 0.], [0., 0., 1., 0.]];
        let some = |answers: [String; 5]| answers.map(|a| a.matches("None").count());
        for first in 0..5 {
            let source = synthetic(name);
            let before = answers(&source.transformed(&turn).unwrap(), first);
            let _ = answers(&source, first);
            let after = answers(&source.transformed(&turn).unwrap(), 0);
            assert_eq!(
                some(before),
                some(want.clone()),
                "{name}, {first} first, moved"
            );
            assert_eq!(
                some(after),
                some(want.clone()),
                "{name}, {first} first, carried"
            );
        }
    }
}

/// The fin's own area is right, 0.075 mm² over the nominal 6000 for a bent edge 0.001 mm out.
/// The walk refined for its moments loses that strip, and main published the moments without
/// it. Area and volume stay as they were; what comes from that walk is withheld, whatever is
/// asked first (above), and from a moved copy too. Asked for unpublished, it is there; not so
/// where the face's mass is refused.
#[test]
fn moments_of_another_area_than_the_mass_are_withheld() {
    let part = synthetic("thin_fin_moments_lose_a_strip.step.gz");
    assert_eq!(part.face_moments(0), None);
    assert_eq!(part.volume_centroid(), None);
    assert_eq!(part.solid_inertia(0), None);
    relative(part.face_mass(0).unwrap()[0], 6_000.075_088_895_85, 1e-12);
    let faces: Vec<_> = (0..part.faces.len()).collect();
    for (volume, area) in [part.solid_mass(0), part.shell_mass(&faces)].map(Option::unwrap) {
        // The end face, 100 mm long; the skin's stray edge may leave 1e-5 of it.
        relative(volume, 100. * part.face_mass(1).unwrap()[0], 2e-5);
        relative(area, 6_004.799_239_410_089, 1e-12);
    }
    for face in 1..part.faces.len() {
        let moments = part.face_moments(face);
        assert!(moments.is_some(), "face {face}");
        assert_eq!(part.face_moments_unpublished(face), moments, "face {face}");
    }
    // Main's, short of the strip.
    let area = |part: &haecceity::Part| part.face_moments_unpublished(0).unwrap().area;
    relative(area(&part), 6_000.000_088_893_93, 1e-12);
    let turn = [[0., -1., 0., 0.], [1., 0., 0., 0.], [0., 0., 1., 0.]];
    let turned = part.transformed(&turn).unwrap();
    assert_eq!(turned.face_moments(0), None);
    relative(area(&turned), area(&part), 1e-12);

    let lost = synthetic("hairpin_fin_senses_turned.step.gz");
    assert_eq!(lost.face_mass(0), None);
    assert_eq!(lost.face_moments_unpublished(0), None);
}

/// A plate folded to a hairpin 0.03 mm thick, its edges exact, 400 mm from the origin. With the
/// mass known, main walked the skin on one leg for its moments: 77 mm² of 777, and half the
/// volume with a centroid 3 mm away.
#[test]
fn a_hairpin_has_its_centroid_after_its_mass() {
    let part = synthetic("thin_hairpin_far_away.step.gz");
    let (volume, _) = part.solid_mass(0).unwrap();
    relative(volume, 7.813_645_308_555_738, 1e-9);
    relative(part.volume_centroid().unwrap().0, volume, 1e-9);
    relative(part.solid_inertia(0).unwrap().volume, volume, 1e-9);
    let skin = (0..part.faces.len()).map(|f| part.face_mass(f).unwrap()[0]);
    let moments = (0..part.faces.len()).map(|f| part.face_moments(f).unwrap().area);
    skin.zip(moments).for_each(|(a, b)| relative(b, a, 1e-9));
}

/// Rims whose curves miss closing on their one vertex by 1e-8 mm have no parameter interval of
/// their own. Their wire lacks both discs, and says nothing of the tube.
#[test]
fn a_tube_whose_rims_just_miss_closing_keeps_its_area() {
    let part = synthetic("tube_rims_miss_closing.step.gz");
    relative(
        part.face_mass(0).unwrap()[0],
        400. * std::f64::consts::PI,
        1e-9,
    );
}

/// The walk for projected moments is not refined for the plain area, whose density has a root at
/// the bend: it had 2.9e-3 too much of a fold like these. That speaks against no moment.
#[test]
fn a_bend_the_projected_walk_does_not_resolve_keeps_its_projected_moments() {
    for gap in [1., 0.1] {
        let (part, area) = hairpin(gap, 0);
        // The mass first: a walk for both is refined for the area too.
        relative(part.face_mass(0).unwrap()[0], area, 1e-9);
        let (projected, _) = part.face_projected_moments(0, [1., 0., 0.]).unwrap();
        relative(projected.abs(), 20. * gap, 1e-9);
    }
}

/// A hairpin whose edges all lie 0.01 mm below it, the upper ones halfway between its legs: no
/// node finds a point of the sheet on its edge, and only the edges' own area shows one leg
/// walked twice. Main: 0.00002 mm² for 2000.
#[test]
fn a_hairpin_no_point_witnesses_against_is_refused_by_its_edges() {
    let (part, _) = hairpin(0.02, 0);
    let aside = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., -0.01]];
    let edges = part.transformed(&aside).unwrap().edges.clone();
    let part = haecceity::Part::new(part.faces.clone(), edges, vec![]);
    assert_eq!(part.face_mass(0), None);
    assert_eq!(part.face_moments(0), None);
}

/// What a walk's nodes may add amiss before it is not believed: 1e-7 of the area. A sheet bent
/// back 0.05 mm away, one bent edge bowed 1e-6 mm outwards along it: the walk loses the bow, for
/// some of its nodes are on the other leg. That is 8e-8 of a sheet 8 mm wide, which stands, and
/// 2.2e-7 of one 3 mm wide, which does not.
#[test]
fn a_walk_is_believed_up_to_a_ten_millionth_of_the_area() {
    use haecceity::nurbs::{NurbsCurve, NurbsSurface};
    let knots = || vec![0., 0., 0., 1., 1., 1.];
    let at = |i: usize, y: f64| [[0., 100., 0.1][i], y, [0., 0.025, 0.05][i]];
    let area = |width: f64| {
        let net = (0..3)
            .map(|i| vec![at(i, -1.), at(i, width + 1.)])
            .collect();
        let ones = vec![vec![1.; 2]; 3];
        let sheet = NurbsSurface::new(2, 1, net, ones, knots(), vec![0., 0., 1., 1.]);
        let bend = |y: f64, bow: f64| {
            let poles = vec![at(0, y), at(1, y - 2. * bow), at(2, y)];
            geom::Curve::Nurbs(NurbsCurve::new(2, poles, vec![1.; 3], knots()).unwrap())
        };
        let edges = vec![
            unit_line(at(0, 0.), at(0, width)),
            (bend(width, 0.), true),
            (unit_line(at(2, 0.), at(2, width)).0, false),
            (bend(0., 1e-6), false),
        ];
        let part = spline_with_edges(sheet.unwrap(), edges);
        assert_eq!(part.face_moments(0).is_some(), part.face_mass(0).is_some());
        part.face_mass(0).map(|m| m[0])
    };
    // Out to the bend, at x = 100^2 / 199.9, and back to 0.1 mm.
    let length = 2. * 1e4 / 199.9 - 0.1;
    relative(area(8.).unwrap(), 8. * length, 1e-6);
    assert_eq!(area(3.), None);
}

/// A whole patch with its own four boundary curves for edges.
fn whole_patch(s: haecceity::nurbs::NurbsSurface) -> haecceity::Part {
    use haecceity::nurbs::NurbsCurve;
    let curve = |points: Vec<geom::V3>, p: usize, knots: &[f64], forward| {
        let weights = vec![1.; points.len()];
        let c = NurbsCurve::new(p, points, weights, knots.to_vec()).unwrap();
        (geom::Curve::Nurbs(c), forward)
    };
    let net = &s.control_points;
    let along_u = |j: usize| net.iter().map(|r| r[j]).collect::<Vec<_>>();
    let last = net[0].len() - 1;
    let edges = vec![
        curve(along_u(0), s.degree_u, &s.knots_u, true),
        curve(net[net.len() - 1].clone(), s.degree_v, &s.knots_v, true),
        curve(along_u(last), s.degree_u, &s.knots_u, false),
        curve(net[0].clone(), s.degree_v, &s.knots_v, false),
    ];
    spline_with_edges(s, edges)
}

/// #815. A fold along a knot line, or just beside it, leaves every knot cell
/// facing one way. Folded in half, the sheet has sides that end where they start.
/// It is x = u²/2 - a u, y = v: area (a² + (1 - a)²) / 2.
#[test]
fn a_fold_on_a_knot_line_is_measured() {
    use haecceity::nurbs::NurbsSurface;
    let third = 1. / 3.;
    for a in [third, third + 1e-9, third + 1e-4, 0.5] {
        let k = vec![0., 0., 0., third, 2. * third, 1., 1., 1.];
        let x = |i: usize| (k[i + 1] * k[i + 2] - a * (k[i + 1] + k[i + 2])) / 2.;
        let net = (0..5).map(|i| vec![[x(i), 0., 1.], [x(i), 1., 1.]]);
        let line = vec![0., 0., 1., 1.];
        let s = NurbsSurface::new(2, 1, net.collect(), vec![vec![1.; 2]; 5], k, line);
        let got = whole_patch(s.unwrap()).face_mass(0).unwrap();
        relative(got[0], (a * a + (1. - a).powi(2)) / 2., 1e-13);
        assert!((got[1] - (0.5 - a)).abs() < 1e-13);
    }
}

/// #815. The area counts every layer where a sheet runs back over itself.
/// Two planar sheets fold a little way in from one side. In the first
/// x = u²/2 - a (1 + v) u and y = v, so the area is the mean over v of
/// b² / 2 + (1 - b)² / 2 with b = a (1 + v): 1/2 - 3a/2 + 7a²/3. In the
/// second x = u + v and y = u² from u = -a to 1: area 1 + a², and neither
/// partial derivative vanishes anywhere. Both rules used to miss the fold
/// between the side and the first node. The layers' fluxes cancel: with
/// z = 1 what remains is the signed area, 1/2 - 3a/2 and a² - 1.
#[test]
fn a_fold_close_to_a_side_is_measured() {
    use haecceity::nurbs::NurbsSurface;
    let folds = [3, 10, 11, 12, 19].map(|k| 0.5_f64.powi(k));
    // With its knots evenly spaced a patch used to skip the check for folds.
    for (a, middle) in folds.into_iter().flat_map(|a| [(a, 0.25), (a, 0.5)]) {
        let knots = [0., 0., 0., middle, 1., 1., 1.];
        let first = |s: f64, t: f64, v: f64| [s * t / 2. - a * (1. + v) * (s + t) / 2., v, 1.];
        let second = |s: f64, t: f64, v: f64| {
            let (s, t) = ((1. + a) * s - a, (1. + a) * t - a);
            [(s + t) / 2. + v, s * t, 1.]
        };
        let net = |f: &dyn Fn(f64, f64, f64) -> geom::V3| -> Vec<Vec<geom::V3>> {
            (0..4)
                .map(|i| [0., 1.].map(|v| f(knots[i + 1], knots[i + 2], v)).to_vec())
                .collect()
        };
        for (net, area, flux) in [
            (net(&first), 0.5 - 1.5 * a + 7. * a * a / 3., 0.5 - 1.5 * a),
            (net(&second), 1. + a * a, a * a - 1.),
        ] {
            for reversed in [false, true] {
                let (mut net, mut k) = (net.clone(), knots.to_vec());
                if reversed {
                    net.reverse();
                    k = k.iter().rev().map(|x| 1. - x).collect();
                }
                let across = (0..2)
                    .map(|j| net.iter().map(|r| r[j]).collect())
                    .collect::<Vec<Vec<_>>>();
                let line = vec![0., 0., 1., 1.];
                // Each reversal and each exchange of u and v turns the normal.
                let flux = if reversed { -flux } else { flux };
                for (s, flux) in [
                    (
                        NurbsSurface::new(2, 1, net, vec![vec![1.; 2]; 4], k.clone(), line.clone()),
                        flux,
                    ),
                    (
                        NurbsSurface::new(1, 2, across, vec![vec![1.; 4]; 2], line, k),
                        -flux,
                    ),
                ] {
                    let part = whole_patch(s.unwrap());
                    // The first sheet's fold is slanted. At a = 1/8 it is long
                    // too, and the bound on what may be missed is still too
                    // large after all the splits: refused today, never wrong.
                    let may_refuse = a == 0.125;
                    match part.face_mass(0) {
                        Some([got, signed]) => {
                            relative(got, area, 1e-13);
                            relative(signed, flux, 1e-13);
                        }
                        None => assert!(may_refuse, "a = {a}"),
                    }
                    match part.face_moments(0) {
                        Some(got) => relative(got.area, area, 1e-13),
                        None => assert!(may_refuse, "a = {a}"),
                    }
                }
            }
        }
    }
}

/// #815. A straight fold where no difference between rules shows it. On a
/// dyadic line it also bounds the parts that a panel is checked in, and each
/// has normals of a single direction. Just past the first node of the finer
/// rule, the last case, one node sees the layer beyond but hardly counts it. The quadratic is (u + v, u²/2 - au, 1),
/// of area (a² + (1 - a)²) / 2; the bilinear bow-tie is (u, v (1 - u/a), 1),
/// of area a/2 + (1 - a)² / 2a.
#[test]
fn a_straight_fold_that_the_rules_miss_is_measured() {
    use haecceity::nurbs::NurbsSurface;
    let knots_v = [0., 0., 0.25, 1., 1.];
    let sheet = |degree: usize, at: &dyn Fn(usize, f64) -> geom::V3| {
        let net = (0..=degree).map(|i| [0., 0.25, 1.].map(|v| at(i, v)).to_vec());
        let knots_u = [vec![0.; degree + 1], vec![1.; degree + 1]].concat();
        let weights = vec![vec![1.; 3]; degree + 1];
        whole_patch(
            NurbsSurface::new(degree, 1, net.collect(), weights, knots_u, knots_v.to_vec())
                .unwrap(),
        )
    };
    let dyadic = [32., 64., 128., 256., 2048.].map(|x: f64| x.recip());
    let node = 0.005_442_835_463_485_75 + 1e-12;
    for a in dyadic.into_iter().chain([node]) {
        let quadratic = sheet(2, &|i, v| {
            let y = [0., -a / 2., 0.5 - a][i];
            [i as f64 / 2. + v, y, 1.]
        });
        let bow_tie = sheet(1, &|i, v| [i as f64, v * (1. - i as f64 / a), 1.]);
        for (part, area, flux) in [
            (quadratic, (a * a + (1. - a) * (1. - a)) / 2., a - 0.5),
            (
                bow_tie,
                a / 2. + (1. - a) * (1. - a) / (2. * a),
                1. - 1. / (2. * a),
            ),
        ] {
            let [got, signed] = part.face_mass(0).unwrap();
            // A fold has a budget of 1e-9. The bow-tie at the node takes 2e-12.
            relative(got, area, if a == node { 1e-9 } else { 1e-12 });
            relative(signed, flux, 1e-12);
        }
    }
}

/// The nose's surface runs back over itself by about 1e-10 mm along two
/// sides, where its normal swings round without passing through zero. The
/// kink's error, spread over thousands of panels, used to refuse it.
#[test]
fn a_bull_nose_with_a_minute_fold_along_two_sides() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/nb-bull-nose.step.gz");
    let part = read_step_file(&path).unwrap();
    // De Boor in double precision on lines of constant v, each split where
    // the normal reverses, with 16 Gauss nodes a piece; the same to all
    // digits with every knot span cut in three. The flux is from there too.
    let [area, flux] = part.face_mass(13).unwrap();
    relative(area, 191.991165447593, 1e-13);
    relative(flux, 403.262180480669, 1e-13);
    // Within 6e-10 of the reference in brep-bench 53325bee.
    relative(part.solid_mass(0).unwrap().0, 10507.586414, 1e-9);
}
