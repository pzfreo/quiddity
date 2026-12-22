//! Original polyhedron controls, assembled with the repository's planar-solid generator.
use quiddity::features::{self, Context, oblique_through_steps, polygonal_oblique_through_steps};
use quiddity::kernel::brep::Part;
use quiddity::kernel::geom::{norm, sub};

/// A slanted corner cut in a block, with a secondary cut taking the lower half of
/// its exterior lip. The principal wall has six corners; its oblique neighbour is
/// intact, ending at a local convex lip (y=30) inside the stock envelope (y=50).
/// No external dataset coordinates or files are used.
pub(crate) fn polygonal_corner(skew_lip: bool) -> Part {
    corner(skew_lip, false)
}

fn corner(skew_lip: bool, tapered: bool) -> Part {
    corner_with_shift(skew_lip, tapered, 2.0)
}

fn corner_with_shift(skew_lip: bool, tapered: bool, seam_shift: f64) -> Part {
    corner_with_treatment(skew_lip, tapered, seam_shift, false)
}

fn corner_with_treatment(skew_lip: bool, tapered: bool, seam_shift: f64, chamfer: bool) -> Part {
    let k = if skew_lip { 3.0 } else { 2.0 };
    let polygons = vec![
        vec![
            [2., 10., 0.],
            [5., 10., 0.],
            [5., 30., 0.],
            [15., 30., 0.],
            [15., 50., 0.],
            [20., 50., 0.],
            [20., 0., 0.],
            [2., 0., 0.],
        ],
        vec![
            [0., 0., 40.],
            [20., 0., 40.],
            [20., 50., 40.],
            [15., 50., 40.],
            [15., 30., 40.],
            [7., 30., 40.],
            [7., 10., 40.],
            [0., 10., 40.],
        ],
        vec![
            [2., 0., 0.],
            [20., 0., 0.],
            [20., 0., 40.],
            [0., 0., 40.],
            [0., 0., 20.],
            [2., 0., 20.],
        ],
        vec![
            [20., 0., 0.],
            [20., 50., 0.],
            [20., 50., 40.],
            [20., 0., 40.],
        ],
        vec![
            [15., 30., 0.],
            [5., 30., 0.],
            [7., 30., 40.],
            [15., 30., 40.],
        ],
        vec![[5., 30., 0.], [5., 10., 0.], [7., 10., 40.], [7., 30., 40.]],
        vec![
            [5., 10., 0.],
            [k, 10., 0.],
            [2., 10., 20.],
            [0., 10., 20.],
            [0., 10., 40.],
            [7., 10., 40.],
        ],
        vec![[2., 0., 0.], [2., 0., 20.], [2., 10., 20.], [k, 10., 0.]],
        vec![[0., 0., 20.], [0., 0., 40.], [0., 10., 40.], [0., 10., 20.]],
        vec![[0., 0., 20.], [0., 10., 20.], [2., 10., 20.], [2., 0., 20.]],
        vec![
            [20., 50., 0.],
            [15., 50., 0.],
            [15., 50., 40.],
            [20., 50., 40.],
        ],
        vec![
            [15., 50., 0.],
            [15., 30., 0.],
            [15., 30., 40.],
            [15., 50., 40.],
        ],
    ];
    let mut polygons = polygons;
    if chamfer {
        // Remove a 1 x 1 right triangle at the convex exterior corner (x=0,z=20),
        // extruded across y=0..10. Both the floor and its exterior support gain
        // a real diagonal edge; the rectangular slanted wall is untouched.
        polygons[2].splice(4..5, [[0., 0., 21.], [1., 0., 20.]]);
        polygons[6].splice(3..4, [[1., 10., 20.], [0., 10., 21.]]);
        for point in &mut polygons[8] {
            if point[2] == 20. {
                point[2] = 21.;
            }
        }
        for point in &mut polygons[9] {
            if point[0] == 0. {
                point[0] = 1.;
            }
        }
        polygons.push(vec![
            [1., 0., 20.],
            [0., 0., 21.],
            [0., 10., 21.],
            [1., 10., 20.],
        ]);
    }
    // The negative uses a sloped outside edge; maintain a closed planar solid.
    let wall_end = 5.0 + seam_shift;
    let right = 20.0_f64.max(wall_end + 10.0);
    for ring in &mut polygons {
        for point in ring {
            point[0] = match point[0] {
                7.0 => wall_end,
                15.0 => right - 5.0,
                20.0 => right,
                x => x,
            };
        }
    }
    if skew_lip {
        polygons[0][0] = [k, 10., 0.];
        polygons[0][7] = [k, 0., 0.];
        polygons[2][0] = [k, 0., 0.];
        polygons[7][0] = [k, 0., 0.];
    }
    if tapered {
        for ring in &mut polygons {
            for p in ring {
                if p[1] == 30.0 {
                    p[1] += 0.1 * p[2];
                }
            }
        }
    }
    let mut points = Vec::new();
    let faces: Vec<Vec<usize>> = polygons
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&p| {
                    if let Some(i) = points.iter().position(|q| *q == p) {
                        i
                    } else {
                        points.push(p);
                        points.len() - 1
                    }
                })
                .collect()
        })
        .collect();
    features::support_patches::polygon_part(&points, &faces, true).expect("original polygon solid")
}

#[test]
fn six_corner_step_preserves_outline_and_measures_the_complete_walls() {
    let part = polygonal_corner(false);
    assert!(part.solid_is_geometrically_valid(0));
    assert!((part.solid_mass(0).unwrap().0 - 22800.0).abs() < 1e-6);
    assert_eq!(part.solid_bounds(0).max[1], 50.0);
    let found = polygonal_oblique_through_steps::discover_verified(&Context::new(&part)).unwrap();
    assert_eq!(found.len(), 1);
    let step = &found[0];
    assert_eq!(step.defining, vec![6, 5]);
    assert_eq!(step.context, vec![0, 1, 4, 7, 8, 9]);
    assert_eq!(step.record.floor_outline.len(), 6);
    assert_eq!(step.record.length, 40.05);
    assert_eq!(step.record.depth, 20.);
    assert_eq!(step.record.through_axis, [0., 0., 1.]);
    assert_eq!(*step.record.at, [6., 10., 20.]);
    assert!((step.record.slant_degrees - 0.05_f64.atan().to_degrees()).abs() < 1e-6);
    assert!(norm(sub(step.record.run, [0.049938, 0., 0.998752])) < 1e-6);
    assert!(oblique_through_steps::discover(&Context::new(&part)).is_empty());
    let all = features::recognise(&part);
    assert_eq!(
        all.polygonal_oblique_through_steps,
        vec![step.record.clone()]
    );
    assert_eq!(
        all.defining["polygonal_oblique_through_steps"],
        vec![vec![6, 5]]
    );
    // Six published corners reconstruct the actual six-sided boundary, not its hull.
    let r = &step.record;
    let start =
        quiddity::kernel::geom::sub(*r.at, quiddity::kernel::geom::scale(r.run, r.length / 2.0));
    let expected = [
        [5., 10., 0.],
        [2., 10., 0.],
        [2., 10., 20.],
        [0., 10., 20.],
        [0., 10., 40.],
        [7., 10., 40.],
    ];
    for corner in &r.floor_outline {
        let point = quiddity::kernel::geom::add(
            start,
            quiddity::kernel::geom::add(
                quiddity::kernel::geom::scale(r.run, corner[0]),
                quiddity::kernel::geom::scale(r.across_direction, corner[1]),
            ),
        );
        assert!(expected.iter().any(|&v| norm(sub(v, point)) < 0.002));
    }
}

#[test]
fn skew_polygon_boundary_is_refused() {
    let part = polygonal_corner(true);
    assert!(part.solid_is_valid(0));
    assert!(polygonal_oblique_through_steps::discover(&Context::new(&part)).is_empty());
}

#[test]
fn four_corner_step_stays_exclusively_in_the_existing_family() {
    let part = quiddity::read_step_file(
        &super::common::fixtures().join("golden_oblique_through_step.step"),
    )
    .unwrap();
    let evidence = quiddity::evidence_view::build_recognition_evidence(&part).unwrap();
    assert!(
        !evidence
            .features
            .iter()
            .any(|f| f.family == "polygonal_oblique_through_steps")
    );
    let old = oblique_through_steps::discover_verified(&Context::new(&part)).unwrap();
    assert_eq!(old.len(), 1);
    assert!(polygonal_oblique_through_steps::discover(&Context::new(&part)).is_empty());
    let all = features::recognise(&part);
    assert_eq!(all.oblique_through_steps, vec![old[0].record.clone()]);
    assert!(all.polygonal_oblique_through_steps.is_empty());
}

#[test]
fn polygonal_record_and_evidence_follow_rigid_motion() {
    use quiddity::framed_records::{Rigid, map_features};
    let part = polygonal_corner(false);
    let features = features::recognise(&part);
    let source = &features.polygonal_oblique_through_steps[0];
    let (s, c) = 0.37_f64.sin_cos();
    let matrix = [[c, 0., s, 123.456], [0., 1., 0., -78.9], [-s, 0., c, 41.3]];
    let motion = Rigid::from_placement(&matrix);
    let mapped = map_features(features.clone(), &motion).features;
    let step = &mapped.polygonal_oblique_through_steps[0];
    assert!(norm(sub(*step.at, motion.point(*source.at))) < 0.001);
    for (a, b) in [
        (step.run, motion.direction(source.run)),
        (step.through_axis, motion.direction(source.through_axis)),
        (
            step.depth_direction,
            motion.direction(source.depth_direction),
        ),
        (
            step.across_direction,
            motion.direction(source.across_direction),
        ),
    ] {
        assert!(norm(sub(a, b)) < 1e-6);
    }
    assert_eq!(step.floor_outline, source.floor_outline);
    assert_eq!(
        (step.length, step.depth, step.slant_degrees),
        (source.length, source.depth, source.slant_degrees)
    );
    let before = quiddity::correspondence::fingerprint::fingerprint(&part, &features);
    let after = quiddity::correspondence::fingerprint::published_fingerprint(&part, &mapped);
    let first = before
        .features
        .iter()
        .find(|f| f.family == "polygonal_oblique_through_steps")
        .unwrap();
    let next = after
        .features
        .iter()
        .find(|f| f.family == first.family)
        .unwrap();
    assert_eq!(first.sizes, next.sizes);
    assert_eq!(first.faces, next.faces);
    let evidence = quiddity::evidence_view::build_recognition_evidence(&part).unwrap();
    let proof = evidence
        .features
        .iter()
        .find(|f| f.family == first.family)
        .unwrap();
    assert_eq!(proof.defining, vec![5, 6]);
    assert_eq!(proof.constituent, proof.defining);
    // The framed recognition entry point must retain the same defining walls.
    let moved = part.transformed(&matrix).unwrap();
    for shape in [&part, &moved] {
        let recognized = quiddity::correspondence::recognise(shape);
        let doc = quiddity::recognition::document(&recognized, shape.faces.len());
        let records: Vec<_> = doc
            .records
            .iter()
            .filter(|r| r.family == first.family)
            .collect();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].faces, vec![5, 6]);
        assert_eq!(records[0].parameters["length"], 40.05);
        assert_eq!(records[0].parameters["depth"], 20.);
        assert!(records[0].parameters.get("floor_outline").is_some());
        assert!(records[0].parameters.get("wall_outline").is_none());
        assert!(records[0].parameters.get("through_axis").is_some());
    }
}

#[test]
fn tapered_oblique_wall_does_not_supply_one_step_height() {
    let part = corner(false, true);
    assert!(part.solid_is_geometrically_valid(0));
    assert!(polygonal_oblique_through_steps::discover(&Context::new(&part)).is_empty());
}

#[test]
fn sixty_degree_seam_is_measured_against_the_x_through_axis() {
    // Expand the stock to keep both seam endpoints inside its transverse bounds.
    // Then rotate the original z-through control into an x-through step.
    let part = corner_with_shift(false, false, 40.0 * 3.0_f64.sqrt())
        .transformed(&[[0., 0., 1., 0.], [0., 1., 0., 0.], [-1., 0., 0., 0.]])
        .unwrap();
    assert!(part.solid_is_geometrically_valid(0));
    let found = polygonal_oblique_through_steps::discover_verified(&Context::new(&part)).unwrap();
    assert_eq!(found.len(), 1);
    let step = &found[0];
    assert_eq!(step.defining, vec![6, 5]);
    assert_eq!(step.record.through_axis, [1., 0., 0.]);
    assert_eq!(step.record.slant_degrees, 60.0);
    assert_eq!(step.record.length, 80.0);
    assert_eq!(step.record.depth, 20.0);
    assert_eq!(step.record.floor_outline.len(), 6);
    assert!(norm(sub(step.record.run, [0.5, 0., -3.0_f64.sqrt() / 2.0])) < 1e-6);
    let payload = serde_json::to_value(&step.record).unwrap();
    assert!(payload.get("wall_outline").is_none());
    assert_eq!(payload["floor_outline"].as_array().unwrap().len(), 6);
    assert_eq!(payload["through_axis"], serde_json::json!([1., 0., 0.]));
}

#[test]
fn a_proved_corner_chamfer_preserves_the_seven_corner_step_floor() {
    let original = corner_with_treatment(false, false, 2., true);
    assert!(original.solid_is_geometrically_valid(0));
    assert!((original.solid_mass(0).unwrap().0 - 22795.).abs() < 1e-6);
    for axes in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        let mut matrix = [[0.; 4]; 3];
        for i in 0..3 {
            matrix[axes[i]][i] = 1.;
            matrix[i][3] = [123.456, -78.9, 41.3][i];
        }
        let part = original.transformed(&matrix).unwrap();
        let found =
            polygonal_oblique_through_steps::discover_verified(&Context::new(&part)).unwrap();
        assert_eq!(found.len(), 1);
        let step = &found[0];
        assert_eq!(step.defining, vec![6, 5]);
        assert!(step.context.contains(&12));
        assert_eq!(step.record.floor_outline.len(), 7);
        assert_eq!(step.record.depth, 20.);
        assert_eq!(step.record.length, 40.05);
        let all = features::recognise(&part);
        assert_eq!(
            all.defining["polygonal_oblique_through_steps"],
            vec![vec![6, 5]]
        );
        assert!(all.defining["chamfers"].iter().any(|faces| faces == &[12]));
    }
}

/// A 3-4-5 slanted seam across a block. A second cut in the stock edge
/// gives the floor six corners instead of four, with the same oblique wall.
/// As in STEP the plane frames and edge coordinates are supplied separately.
fn noisy_step(polygonal: bool, size: f64, tilt: f64, dx: f64, dy: f64) -> Part {
    use quiddity::kernel::geom::{Surface, cross, unit};
    let build = |x, y| step_prism(polygonal, size, x, y);
    let mut planes = build(6., 3.).faces;
    let Surface::Plane { frame } = &mut planes[4].surface else {
        unreachable!()
    };
    frame.z = unit([-0.8, tilt, 0.6]).unwrap();
    frame.x = unit(cross(frame.y, frame.z)).unwrap();
    frame.y = cross(frame.z, frame.x);
    // The seam is five units long. X projects onto the wall normal with factor 0.8.
    let edges = build(6. + 5. * dx / 0.8, 3. + 5. * dy);
    let part = Part::new(planes, edges.edges, edges.solids);
    assert!(part.solid_is_geometrically_valid(0));
    part
}

fn step_prism(polygonal: bool, size: f64, x: f64, y: f64) -> Part {
    use quiddity::kernel::geom::scale;
    let left = if polygonal { 1. } else { 0. };
    let mut faces = vec![
        vec![5, 4, 3, 2, 1, 0],
        vec![6, 7, 8, 9, 10, 11],
        vec![1, 2, 8, 7],
        vec![2, 3, 9, 8],
        vec![3, 4, 10, 9],
    ];
    if polygonal {
        faces.extend([
            vec![4, 5, 14, 13, 11, 10],
            vec![0, 1, 7, 6, 12, 15],
            vec![5, 0, 15, 14],
            vec![13, 12, 6, 11],
            vec![14, 15, 12, 13],
        ]);
    } else {
        faces.extend([vec![4, 5, 11, 10], vec![0, 1, 7, 6], vec![5, 0, 6, 11]]);
    }
    let points = [
        [left, 0., 0.],
        [9., 0., 0.],
        [9., 5., 0.],
        [3., 5., 0.],
        [3., 3., 0.],
        [left, 3., 0.],
        [0., 0., 4.],
        [9., 0., 4.],
        [9., 5., 4.],
        [x, 5., 4.],
        [x, y, 4.],
        [0., 3., 4.],
        [0., 0., 2.],
        [0., 3., 2.],
        [1., 3., 2.],
        [1., 0., 2.],
    ]
    .map(|p| scale(p, size));
    features::support_patches::polygon_part(&points, &faces, true).unwrap()
}

fn shallow_corner(polygonal: bool, shift: f64, wall: f64, floor: f64) -> Part {
    use quiddity::kernel::geom::{Surface, cross, unit};
    let mut part = step_prism(polygonal, 1., 3. + shift, 3.);
    for (face, normal) in [(4, [-1., 0., wall]), (5, [floor, 1., 0.])] {
        let Surface::Plane { frame } = &mut part.faces[face].surface else {
            unreachable!()
        };
        frame.z = unit(normal).unwrap();
        frame.y = unit(cross(frame.z, frame.x)).unwrap();
        frame.x = cross(frame.y, frame.z);
    }
    let p = Part::new(part.faces, part.edges, part.solids);
    assert!(p.solid_is_geometrically_valid(0));
    p
}

/// The wall is tilted only in its supplied normal. The seam is still strictly
/// principal, so the existing through step owns both defining faces. Moving
/// the seam as well removes that claim and proves the oblique candidate.
#[test]
fn polygonal_oblique_step_defers_to_a_proved_principal_step() {
    for (shift, principal) in [(0., true), (1.2e-8, false)] {
        let p = shallow_corner(true, shift, 3e-9, 0.);
        let ctx = Context::new(&p);
        let straight = features::through_steps::discover(&ctx);
        let oblique = polygonal_oblique_through_steps::discover(&ctx);
        assert_eq!(straight.len(), usize::from(principal));
        assert_eq!(oblique.len(), usize::from(!principal));
        let faces = if principal {
            &straight[0].defining
        } else {
            &oblique[0].defining
        };
        assert!(faces.contains(&4) && faces.contains(&5));
    }
}

/// Both noisy planes can be the floor. Swapping the relative tilts must
/// change the winning proof even when face indices stay in the same order.
#[test]
fn oblique_step_prefers_the_less_tilted_floor_in_either_order() {
    for (wall, floor, winner, depth) in [(3e-9, 4e-9, 4, 3.), (4e-9, 3e-9, 5, 2.)] {
        let p = shallow_corner(false, wall * 4., wall, floor);
        let steps = oblique_through_steps::discover(&Context::new(&p));
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].defining[0], winner);
        assert_eq!(steps[0].record.depth, depth);
    }
}

#[test]
fn oblique_step_angular_limits() {
    for polygonal in [false, true] {
        // With the short seam even the outside angles displace a vertex
        // by less than COORD_FLOOR. This isolates angle from distance.
        for (size, error, count) in [
            (1., 0., 1),
            (1., 3e-9, 1),
            (0.002, 3e-5, 1),
            (0.002, 6e-5, 0),
        ] {
            for [tilt, dx, dy] in [[error, 0., 0.], [0., error, 0.], [0., 0., error]] {
                let part = noisy_step(polygonal, size, tilt, dx, dy);
                let ctx = Context::new(&part);
                let found: Vec<_> = if polygonal {
                    polygonal_oblique_through_steps::discover(&ctx)
                        .into_iter()
                        .map(|o| {
                            let r = o.record;
                            (r.length, r.depth, r.run, r.across_direction)
                        })
                        .collect()
                } else {
                    oblique_through_steps::discover(&ctx)
                        .into_iter()
                        .map(|o| {
                            let r = o.record;
                            (r.length, r.depth, r.run, r.across_direction)
                        })
                        .collect()
                };
                assert_eq!(
                    found.len(),
                    count,
                    "polygonal={polygonal}, tilt={tilt}, dx={dx}, dy={dy}"
                );
                if count == 1 {
                    let (length, depth, run, across) = found[0];
                    assert_eq!((length, depth), (5. * size, 2. * size));
                    assert_eq!(across[1], 0.);
                    assert!(quiddity::kernel::geom::dot(run, across).abs() < 1e-6);
                }
            }
        }
    }
}

#[test]
fn oblique_step_angle_does_not_override_the_wall_distance_limit() {
    // Even well inside the angular tolerance, 1.5e-6 mm of drift over
    // a 5 mm seam puts the endpoint beyond the wall or off the floor.
    for (dx, dy) in [(3e-7, 0.), (0., 3e-7)] {
        let quad = noisy_step(false, 1., 0., dx, dy);
        let polygon = noisy_step(true, 1., 0., dx, dy);
        assert!(oblique_through_steps::discover(&Context::new(&quad)).is_empty());
        assert!(polygonal_oblique_through_steps::discover(&Context::new(&polygon)).is_empty());
    }
}

#[test]
fn oblique_step_support_plane_limits() {
    use quiddity::kernel::geom::{Surface, add, cross, scale, unit};

    // Rectangular floor, then polygonal floor, opposite lip and both ends.
    let supports = [(false, 5), (true, 5), (true, 3), (true, 0), (true, 1)];
    for (size, tilt, expected) in [(1., 3e-9, 1), (0.002, 3e-5, 1), (0.002, 6e-5, 0)] {
        let counts = supports.map(|(polygonal, face)| {
            let part = noisy_step(polygonal, size, 0., 0., 0.);
            let mut faces = part.faces;
            let Surface::Plane { frame } = &mut faces[face].surface else {
                unreachable!()
            };
            frame.z = unit(add(frame.z, [tilt, 0., 0.])).unwrap();
            frame.y = unit(cross(frame.z, [1., 0., 0.])).unwrap();
            frame.x = cross(frame.y, frame.z);
            // A plane's origin may lie far beyond the trimmed face.
            frame.origin = add(frame.origin, scale(frame.x, 1000.));
            let part = Part::new(faces, part.edges, part.solids);
            assert!(part.solid_is_geometrically_valid(0));
            let ctx = Context::new(&part);
            let dimensions: Vec<_> = if polygonal {
                polygonal_oblique_through_steps::discover(&ctx)
                    .into_iter()
                    .map(|o| (o.record.length, o.record.depth))
                    .collect()
            } else {
                oblique_through_steps::discover(&ctx)
                    .into_iter()
                    .map(|o| (o.record.length, o.record.depth))
                    .collect()
            };
            for dims in &dimensions {
                assert_eq!(*dims, (5. * size, 2. * size));
            }
            dimensions.len()
        });
        assert_eq!(counts, [expected; 5], "tilt={tilt}");
    }
}
