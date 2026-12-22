//! A large plate fixes the frame while the edge breaks run obliquely.
use quiddity::features::support_patches::polygon_part;
use quiddity::kernel::brep::Part;
use quiddity::kernel::geom::{Curve, Surface, V3, add, cross, norm, scale, sub, unit};

// A post on a large plate fixes the recognition frame. The post's local
// longitudinal direction is (0, 0.6, 0.8). Its foot is mitred at world Z=0.
fn on_plate(mut points: Vec<V3>, mut faces: Vec<Vec<usize>>, foot: Vec<usize>) -> Part {
    let b = points.len();
    for z in [-12., 0.] {
        for [x, y] in [[-60., -50.], [60., -50.], [60., 50.], [-60., 50.]] {
            points.push([x, y, z]);
        }
    }
    for i in 0..4 {
        let j = (i + 1) % 4;
        faces.push(vec![b + i, b + j, b + 4 + j, b + 4 + i]);
    }
    faces.push((b..b + 4).rev().collect());
    faces.push((b + 4..b + 8).collect());
    faces.push(foot.into_iter().rev().collect());
    let mut p = polygon_part(&points, &faces, true).unwrap();
    let hole = p.faces.pop().unwrap();
    p.faces.last_mut().unwrap().loops.extend(hole.loops);
    p.solids[0].faces.pop();
    let p = Part::new(p.faces, p.edges, p.solids);
    assert!(p.solid_is_geometrically_valid(0));
    p
}

fn tilted(x: f64, y: f64, t: f64) -> V3 {
    [x, 0.8 * y + 0.6 * t, 0.8 * t - 0.6 * y]
}

// Change the traversal order and the actual face indices. Otherwise the
// recogniser's index sort could undo every permutation before the proof.
fn all_orders(p: &Part, bevels: &[usize], expected: &[usize]) -> Vec<serde_json::Value> {
    let n = p.faces.len();
    let mut first = None;
    for order in 0..=n {
        let mut indices: Vec<_> = (0..n).collect();
        if order == n {
            indices.reverse();
        } else {
            indices.rotate_left(order);
        }
        for start in 0..p.faces[bevels[0]].loops[0].edges.len() {
            let mut faces = p.faces.clone();
            for &f in bevels {
                faces[f].loops[0].edges.rotate_left(start);
            }
            let mut solids = p.solids.clone();
            solids[0].faces = indices.clone();
            let part = Part::new(
                indices.iter().map(|&i| faces[i].clone()).collect(),
                p.edges.clone(),
                solids,
            );
            assert!(part.solid_is_valid(0));
            let result = quiddity::correspondence::recognise_with_evidence(&part);
            let mut found = vec![];
            for claim in result.evidence.unwrap().features {
                if matches!(claim.family, "chamfers" | "oriented_chamfers") {
                    let [face] = claim.defining_faces[..] else {
                        panic!("one bevel per chamfer")
                    };
                    found.push(indices[face]);
                }
            }
            found.sort_unstable();
            assert_eq!(found, expected, "order {order}, start {start}");
            let (_, records) = result
                .recognition
                .features
                .families()
                .into_iter()
                .find(|(name, _)| name == "chamfers")
                .unwrap();
            assert_eq!(records.len(), expected.len());
            assert_eq!(
                &records,
                first.get_or_insert_with(|| records.clone()),
                "order {order}, start {start}"
            );
        }
    }
    first.unwrap()
}

fn post(ring: &[[f64; 2]]) -> Part {
    let n = ring.len();
    let mut pts = vec![];
    for high in [false, true] {
        for &[x, y] in ring {
            pts.push(tilted(x, y, if high { 24. } else { 0.75 * y }));
        }
    }
    let mut faces = vec![];
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(vec![i, j, j + n, i + n]);
    }
    faces.push((n..2 * n).collect());
    on_plate(pts, faces, (0..n).collect())
}

// Two adjacent edges of the post's top have a 2 mm break. The mitre
// shared by the bevels runs from (8,8,18) to (6,6,20) before the roll.
fn meeting() -> Part {
    let (s, c) = 20_f64.to_radians().sin_cos();
    let pts = [
        [-8., -8., 0.],
        [8., -8., 0.],
        [8., 8., 0.],
        [-8., 8., 0.],
        [-8., -8., 20.],
        [8., -8., 18.],
        [8., 8., 18.],
        [-8., 8., 18.],
        [6., -8., 20.],
        [6., 6., 20.],
        [-8., 6., 20.],
    ]
    .map(|[x, y, z]| [x * c - y * s, x * s + y * c, z]);
    on_plate(
        pts.to_vec(),
        vec![
            vec![0, 1, 5, 8, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 10, 7],
            vec![4, 8, 9, 10],
            vec![5, 6, 9, 8],
            vec![6, 7, 10, 9],
        ],
        vec![0, 1, 2, 3],
    )
}

fn perturb(p: &Part, [f, a, b]: [usize; 3], edges_only: bool, e: f64) -> Part {
    let mut faces = p.faces.clone();
    let mut edges = p.edges.clone();
    let normal = |i: usize| p.face_normal(i, 0., 0.).unwrap();
    if edges_only {
        for (i, j) in [(a, b), (b, a)] {
            let edge = &p.edges[p.shared_edges(f, i)[0]];
            let v = edge.vertices.1;
            let shift = scale(normal(j), norm(sub(edge.end, edge.start)) * e);
            for line in &mut edges {
                if line.vertices.0 == v {
                    line.start = add(line.start, shift);
                }
                if line.vertices.1 == v {
                    line.end = add(line.end, shift);
                }
                line.samples = vec![line.start, line.end];
                line.curve = Curve::Line {
                    origin: line.start,
                    dir: sub(line.end, line.start),
                };
            }
        }
    } else {
        let Surface::Plane { frame } = &mut faces[a].surface else {
            unreachable!()
        };
        frame.z = unit(add(frame.z, scale(normal(b), e))).unwrap();
        frame.y = unit(cross(frame.z, frame.x)).unwrap();
        frame.x = cross(frame.y, frame.z);
    }
    Part::new(faces, edges, p.solids.clone())
}

#[test]
fn new_chamfers_survive_beside_larger_bevels_in_every_face_order() {
    // Clip the apex between two 5 mm bevels by one more millimetre.
    let between = post(&[
        [10., -12.],
        [10., 0.],
        [5., 5.],
        [3., 5.],
        [-2., 0.],
        [-2., -12.],
    ]);
    // Two facets on one corner. Each facet has perpendicular neighbours.
    let series = post(&[[10., -12.], [10., 0.], [7., 3.], [3., 3.], [-12., -12.]]);
    // Main also reads the long land (face 2) as a bevel. This is a
    // compatibility check. The breaks are faces 1 and 3 only.
    let wall = post(&[
        [10., -12.],
        [10., 4.],
        [9., 5.],
        [-3., 5.],
        [-8., 0.],
        [-8., -12.],
    ]);
    for (p, target, expected) in [
        (between, [2, 1, 3], &[1, 2, 3][..]),
        (series, [2, 1, 3], &[1, 2]),
        (wall, [1, 0, 2], &[1, 2, 3]),
        (meeting(), [5, 1, 4], &[5, 6]),
    ] {
        for edges in [false, true] {
            let noisy = perturb(&p, target, edges, 3e-9);
            all_orders(&noisy, expected, expected);
        }
    }
}

// The corner is clipped at x+y=2. Moving a support inwards cuts a slot
// across that wall and notches one side of the otherwise continuous bevel.
fn slotted(x_slots: &[(f64, f64)], y_slots: &[(f64, f64)]) -> Part {
    let mut points = vec![];
    let mut faces = vec![];
    let mut path: [Vec<usize>; 5] = Default::default();
    // At a slot shoulder we need both the rim and the floor at station t.
    for (i, j, slots) in [(0, 1, y_slots), (3, 4, x_slots)] {
        let mut section = vec![(0., 0.)];
        let mut depth = 0.;
        for &(t, next) in slots {
            section.extend([(t, depth), (t, next)]);
            depth = next;
        }
        section.push((20., depth));
        for (t, d) in section {
            let side = if i == 0 {
                [[2. - d, d], [12., d]]
            } else {
                [[d, 12.], [d, 2. - d]]
            };
            for (k, [u, v]) in [i, j].into_iter().zip(side) {
                path[k].push(points.len());
                points.push(tilted(u, v, if t == 0. { 0.75 * v } else { t }));
            }
        }
        for (a, b) in path[i].windows(2).zip(path[j].windows(2)) {
            faces.push(vec![a[0], b[0], b[1], a[1]]);
        }
    }
    for t in [9., 20.] {
        path[2].push(points.len());
        points.push(tilted(12., 12., t));
    }
    for (i, j) in [(1, 2), (2, 3), (4, 0)] {
        faces.push(path[i].iter().rev().chain(&path[j]).copied().collect());
    }
    faces.push(path.iter().map(|p| *p.last().unwrap()).collect());
    on_plate(points, faces, path.iter().map(|p| p[0]).collect())
}

#[test]
fn slotted_chamfer_uses_the_full_supports_in_every_face_order() {
    let one = [(10., 0.4), (12., 0.)];
    let two = [(10., 0.4), (11., 0.), (14., 0.4), (15., 0.)];
    let later = [(14., 0.4), (15., 0.)];
    // The nominal midpoint of the chamfer lies in the removed volume.
    let deep = [(10., 1.4), (12., 0.)];
    for (x, y) in [
        (&[][..], &one[..]),
        (&one, &[]),
        (&one, &one),
        (&one, &later),
        (&deep, &[]),
        (&two, &[]),
        (&[], &two),
    ] {
        let p = slotted(x, y);
        let bevel = p.faces.len() - 8;
        let records = all_orders(&p, &[bevel], &[bevel]);
        let c = &records[0];
        // The mitre starts one support 1.5 mm later than the other.
        assert_eq!(c["leg1"], 2.);
        assert_eq!(c["leg2"], 2.);
        assert_eq!(c["angle"], 45.);
        assert_eq!(c["length"], 18.5);
        assert_eq!(c["corner"], serde_json::json!([0., 6.45, 8.6]));
        assert_eq!(
            c["support_spans"],
            serde_json::json!([[-9.25, 10.75], [-9.25, 9.25]])
        );
    }
}

#[test]
fn chamfer_with_two_distinct_support_pairs_is_ambiguous() {
    // A shoulder to the end never returns to the original plane. Both
    // sections have plausible, different legs. Neither is a whole bevel.
    let p = slotted(&[], &[(10., 0.4)]);
    all_orders(&p, &[p.faces.len() - 8], &[]);
}

#[test]
fn chamfer_contact_line_alone_does_not_prove_a_common_plane() {
    // Keep every endpoint on the same line. The two supplied planes
    // straddle the coordinate tolerance, independently of those endpoints.
    for (offset, joined) in [(0.5e-6, true), (2e-6, false)] {
        let mut p = slotted(&[], &[(10., 0.4), (12., 0.)]);
        let Surface::Plane { frame } = &mut p.faces[4].surface else {
            unreachable!()
        };
        frame.origin = add(frame.origin, scale(frame.z, offset));
        let p = Part::new(p.faces, p.edges, p.solids);
        let bevel = [p.faces.len() - 8];
        all_orders(&p, &bevel, if joined { &bevel } else { &[] });
    }
}
