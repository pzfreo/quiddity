//! Plain walls between two edge breaks, on a post or bar standing on a large plate (#676). The
//! plate fixes the frame and puts the wall's virtual edge inside the part's box, without which
//! such a wall is never read as a chamfer.
use quiddity::features::support_patches::polygon_part;
use quiddity::kernel::brep::Part;
use quiddity::kernel::geom::{Curve, Surface, V3, add, cross, norm, scale, sub, unit};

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

/// A prism of section `ring` (counter-clockwise) on the plate, upright or with its run along
/// (0, 0.6, 0.8). Face `i` runs from vertex `i` to the next.
fn standing(ring: &[[f64; 2]], tilted: bool) -> Part {
    let n = ring.len();
    let mut pts = vec![];
    for high in [false, true] {
        for &[x, y] in ring {
            pts.push(match (tilted, high) {
                (false, _) => [x, y, if high { 24. } else { 0. }],
                (true, true) => [x, 0.8 * y + 14.4, 19.2 - 0.6 * y],
                // The foot is mitred to the plate.
                (true, false) => [x, 1.25 * y, 0.],
            });
        }
    }
    let mut faces: Vec<Vec<usize>> = (0..n)
        .map(|i| vec![i, (i + 1) % n, (i + 1) % n + n, i + n])
        .collect();
    faces.push((n..2 * n).collect());
    on_plate(pts, faces, (0..n).collect())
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

/// The faces reported as chamfers and the published smaller legs, the same for every cyclic and
/// reversed face order.
fn chamfers(p: &Part) -> (Vec<usize>, Vec<f64>) {
    let n = p.faces.len();
    let mut first = None;
    for turn in 0..n {
        for reversed in [false, true] {
            let mut order: Vec<usize> = (0..n).map(|i| (i + turn) % n).collect();
            if reversed {
                order.reverse();
            }
            let mut solids = p.solids.clone();
            solids[0].faces = (0..n).collect();
            let faces = order.iter().map(|&i| p.faces[i].clone()).collect();
            let part = Part::new(faces, p.edges.clone(), solids);
            assert!(part.solid_is_valid(0));
            let result = quiddity::correspondence::recognise_with_evidence(&part);
            let mut claimed: Vec<usize> = result
                .evidence
                .unwrap()
                .features
                .iter()
                .filter(|c| matches!(c.family, "chamfers" | "oriented_chamfers"))
                .map(|c| order[c.defining_faces[0]])
                .collect();
            claimed.sort_unstable();
            let families = result.recognition.features.families();
            let mut legs: Vec<f64> = families
                .iter()
                .filter(|(family, _)| family == "chamfers")
                .flat_map(|(_, records)| records.iter())
                .map(|r| r["leg2"].as_f64().unwrap())
                .collect();
            legs.sort_by(f64::total_cmp);
            let found = (claimed, legs);
            let first = first.get_or_insert_with(|| found.clone());
            assert_eq!(&found, first, "turn {turn}, reversed {reversed}");
        }
    }
    first.unwrap()
}

/// A square post, 16 mm across, with its corners broken: walls 0, 2, 4, 6 and breaks 1, 3, 5, 7.
fn post(leg: f64) -> [[f64; 2]; 8] {
    let (a, b) = (8., 8. - leg);
    [
        [-b, -a],
        [b, -a],
        [a, -b],
        [a, b],
        [b, a],
        [-b, a],
        [-a, b],
        [-a, -b],
    ]
}

/// A bar whose top wall (face 3) lies between breaks 2 and 4.
fn bar(right: f64, wall: f64, left: f64) -> [[f64; 2]; 6] {
    let w = wall / 2.;
    [
        [-w - left, -17.],
        [w + right, -17.],
        [w + right, 8. - right],
        [w, 8.],
        [-w, 8.],
        [-w - left, 8. - left],
    ]
}

#[test]
fn small_breaks_do_not_make_the_wall_between_them_a_chamfer() {
    for tilted in [false, true] {
        assert_eq!(
            chamfers(&standing(&post(1.), tilted)),
            (vec![1, 3, 5, 7], vec![1.; 4]),
            "tilted {tilted}"
        );
        assert_eq!(
            chamfers(&standing(&bar(1., 8., 1.), tilted)),
            (vec![2, 4], vec![1.; 2]),
            "tilted {tilted}"
        );
    }
}

/// Nearer in size, the faces alone do not say which are the breaks, so every reading stays: the
/// wall is a known limit (#676), and the real chamfer beside it is never the one dropped.
#[test]
fn a_wall_nearer_its_breaks_in_size_leaves_every_chamfer_reported() {
    assert_eq!(
        chamfers(&standing(&bar(5., 3., 1.), true)),
        (vec![2, 3, 4], vec![1., 2.121, 5.])
    );
    assert_eq!(
        chamfers(&standing(&bar(3., 2., 3.), true)),
        (vec![2, 3, 4], vec![1.414, 3., 3.])
    );
    // Walls narrower than the breaks.
    let p = standing(&post(6.), true);
    assert_eq!(chamfers(&p).0, [0, 1, 2, 3, 4, 5, 6, 7]);
}

/// Two opposite breaks are not read, because of an edge error. The other two then stand between
/// two smaller readings, exactly as a wall does between its breaks.
#[test]
fn real_breaks_between_two_narrower_walls_stay_when_other_breaks_are_not_read() {
    let mut p = standing(&post(6.), true);
    for f in [3, 7] {
        p = perturb(&p, [f, f - 1, (f + 1) % 8], true, 1e-6);
    }
    let found = chamfers(&p).0;
    assert!(!found.contains(&3) && !found.contains(&7), "{found:?}");
    assert!(found.contains(&1) && found.contains(&5), "{found:?}");
    assert!([0, 2, 4, 6].iter().all(|f| found.contains(f)), "{found:?}");
}
