//! Distances to one edge ([`Part::edge_distance`]) and one face ([`FaceProbe`]), against closed
//! forms and a dense search.

use std::f64::consts::{PI, TAU};
use std::path::Path;

use haecceity::brep::{Edge, Part};
use haecceity::cloud::FaceProbe;
use haecceity::geom::{self, Curve, Frame, Surface};
use haecceity::nurbs::NurbsCurve;
use haecceity::read_step_file;
use haecceity::sampling::sample_edge;

/// A frame at the origin, and one metres away and turned by odd angles.
fn frames() -> [Frame; 2] {
    let z = geom::unit([0.31, -0.52, 0.79]).unwrap();
    let x = geom::unit(geom::cross([0.17, 0.9, 0.4], z)).unwrap();
    let near = Frame::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    [
        near,
        Frame::new([3120.7, -4711.3, 2039.9], x, geom::cross(z, x), z),
    ]
}

/// The part of one edge, on *curve* from *a* to *b*, against the curve's direction if a > b.
fn one_edge(curve: Curve, a: f64, b: f64, closed: bool) -> Part {
    let (start, end) = (curve.value(a), curve.value(b));
    let samples = sample_edge(&curve, start, end, a < b, closed);
    let edge = Edge::new(curve, start, end, (0, usize::from(!closed)), a < b, samples);
    Part::new(vec![], vec![edge], vec![])
}

/// The distance to a circle or an arc from any distance, against its closed form (#875: past
/// about two radii from the centre the search used to swing about the answer).
#[test]
fn circular_edges_are_measured_from_any_distance() {
    let r = 5.0;
    for frame in frames() {
        // Whole, across the circle's own start, and the same arc run the other way.
        for (a, b) in [(0.0, TAU), (5.5, 7.4), (7.4, 5.5)] {
            let closed = b - a == TAU;
            let part = one_edge(Curve::Circle { frame, radius: r }, a, b, closed);
            let (middle, half) = (0.5 * (a + b), 0.5 * f64::abs(b - a));
            for k in [0.0, 0.5, 1.5, 2.0, 2.5, 10.0, 100.0, 1000.0] {
                for z in [0.0, 0.7 * r, -40.0 * r] {
                    for i in 0..24 {
                        let turn = (i as f64 + 0.37) * TAU / 24.0 - PI;
                        // The angle left between the point and the piece, 0 where it faces it.
                        let past = (turn.abs() - half).max(0.0);
                        let (x, y) = (k * r * past.cos() - r, k * r * past.sin());
                        let exact = x.hypot(y).hypot(z);
                        let angle: f64 = middle + turn;
                        let q = frame.to_world([k * r * angle.cos(), k * r * angle.sin(), z]);
                        for start in [a, middle] {
                            let found = part.edge_distance(0, q, start);
                            assert!(
                                (found - exact).abs() < 1e-10 + 1e-11 * exact,
                                "{found}, not {exact}: {k} radii out at {z}, {a} to {b}"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// An elliptic arc, a spline whose two humps are almost equally near, and a closed spline run
/// over its seam both ways, against a dense search, from a start at either end. On the closed one
/// a knot taken a turn on and back rounds to below itself (1.9 - 1 < 0.9).
#[test]
fn the_nearest_of_several_minima_is_found_on_ellipses_and_splines() {
    for frame in frames() {
        let ellipse = Curve::Ellipse {
            frame,
            major: 9.0,
            minor: 4.0,
        };
        let humps = [
            [0.0, 0.0],
            [2.0, 9.0],
            [4.0, -6.0],
            [6.0, -6.0],
            [8.0, 9.01],
            [10.0, 0.0],
        ];
        let poles = humps.map(|[x, y]| frame.to_world([x, y, 0.2 * x])).to_vec();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 0.4, 0.6, 1.0, 1.0, 1.0, 1.0];
        let weights = vec![1.0, 2.0, 1.0, 1.0, 2.0, 1.0];
        let spline = Curve::Nurbs(NurbsCurve::new(3, poles, weights, knots).unwrap());
        let ring = [
            [6.0, 0.0],
            [5.0, 9.0],
            [-3.0, 5.0],
            [-9.0, 4.0],
            [-4.0, -7.0],
            [2.0, -5.0],
            [7.0, -8.0],
            [6.0, 0.0],
        ];
        let poles = ring
            .map(|[x, y]| frame.to_world([x, y, 0.1 * x * y]))
            .to_vec();
        let weights = vec![1.0, 9.0, 0.2, 7.0, 0.3, 8.0, 0.2, 1.0];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 0.1, 0.3, 0.7, 0.9, 1.0, 1.0, 1.0, 1.0];
        let ring = Curve::Nurbs(NurbsCurve::new(3, poles, weights, knots).unwrap());
        for (curve, a, b) in [
            (ellipse, 1.7, 6.1),
            (spline, 0.0, 1.0),
            (ring.clone(), 0.85, 1.83),
            (ring.clone(), 1.83, 0.85),
            (ring.clone(), 0.95, 1.93),
            (ring, 1.93, 0.95),
        ] {
            let part = one_edge(curve.clone(), a, b, false);
            for [x, y, z] in [
                [0.3, 0.2, 0.0],
                [5.0, 8.0, 1.0],
                [5.0, 60.0, 1.0],
                [4.9, 2.0, 1.0],
                [-7.0, 1.0, 3.0],
                [900.0, -4000.0, 200.0],
            ] {
                let q = frame.to_world([x, y, z]);
                let off = |t: f64| geom::dist(q, curve.value(t));
                let n = 20_000;
                let at = |i: usize| a + (b - a) * i as f64 / n as f64;
                let best = (0..=n)
                    .min_by(|&i, &j| off(at(i)).total_cmp(&off(at(j))))
                    .unwrap();
                let (mut lo, mut hi) = (at(best.saturating_sub(1)), at((best + 1).min(n)));
                for _ in 0..60 {
                    let third = (hi - lo) / 3.0;
                    if off(lo + third) < off(hi - third) {
                        hi -= third;
                    } else {
                        lo += third;
                    }
                }
                let exact = off(0.5 * (lo + hi)).min(off(at(best)));
                for start in [a, 0.5 * (a + b), b] {
                    let found = part.edge_distance(0, q, start);
                    assert!(
                        (found - exact).abs() < 1e-10 + 1e-11 * exact,
                        "{found}, not {exact}: {:?} from {x} {y} {z}, start {start}",
                        curve
                    );
                }
            }
        }
    }
}

/// Beside a face's straight edge, near its ends: the edges that meet at the corner share its
/// sample, and the wrong one used to be measured (#875).
#[test]
fn a_face_is_measured_to_its_nearest_edge_beside_a_corner() {
    let part = read_step_file(Path::new("tests/fixtures/domed_box.step")).unwrap();
    let mut probed = 0;
    for (i, face) in part.faces.iter().enumerate() {
        let Surface::Plane { frame } = &face.surface else {
            continue;
        };
        let probe = FaceProbe::new(&part, i);
        for e in part.face_edges(i) {
            let edge = &part.edges[e];
            if !matches!(edge.curve, Curve::Line { .. }) {
                continue;
            }
            let along = geom::sub(edge.end, edge.start);
            let out = geom::unit(geom::cross(along, frame.z)).unwrap();
            let gap = 1e-3 * geom::norm(along);
            for part_way in [0.006, 0.5, 0.994] {
                let foot = geom::add(edge.start, geom::scale(along, part_way));
                // On the face's side of the edge the distance is 0, on the other the gap.
                let mut found =
                    [gap, -gap].map(|g| probe.distance(geom::add(foot, geom::scale(out, g))));
                found.sort_by(f64::total_cmp);
                assert!(
                    found[0].abs() < 1e-12 && (found[1] - gap).abs() < 1e-12,
                    "face {i} edge {e} at {part_way}: {found:?}, not 0 and {gap}"
                );
                probed += 1;
            }
        }
    }
    assert!(probed >= 36, "{probed}");
}

/// Beside the line where a closed surface's parameters end and begin again, a place on the face is
/// 0 from it. The search for the nearest place stopped at that line (#994).
#[test]
fn a_closed_face_is_measured_across_the_end_of_its_parameters() {
    for name in ["closed_tube.step", "turned_bulb.step"] {
        let file = Path::new("tests/fixtures").join(name);
        let part = read_step_file(&file).unwrap();
        let closed =
            |face: &haecceity::brep::Face| matches!(face.surface, Surface::Freeform { .. });
        let face = part.faces.iter().position(closed).unwrap();
        let Surface::Freeform { surface, .. } = &part.faces[face].surface else {
            unreachable!();
        };
        let (u0, u1, v0, v1) = surface.domain();
        assert!(geom::dist(surface.value(u0, v0), surface.value(u1, v0)) < 1e-9);
        let probe = FaceProbe::new(&part, face);
        for k in 0..40 {
            let v = v0 + (v1 - v0) * (f64::from(k) + 0.5) / 40.0;
            for beside in [0.0005, 0.002, 0.004, 0.006, 0.008, 0.02] {
                for u in [beside, 1.0 - beside] {
                    let on = surface.value(u0 + (u1 - u0) * u, v);
                    let found = probe.distance(on);
                    assert!(found < 1e-9, "{name}: {found} at {u}, {v}");
                }
            }
        }
    }
}
