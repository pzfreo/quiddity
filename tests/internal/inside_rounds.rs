//! For #127: procedural analytic rounds and the pinned CTC-05 pocket treatments.
use super::common;
use quiddity::features::{Context, fillets};
use quiddity::kernel::brep::{Edge, Face, Loop, Part, Solid};
use quiddity::kernel::geom::{self, Curve, Frame, Surface, V3};

const XYZ: [V3; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

#[derive(Default)]
struct Builder {
    faces: Vec<Face>,
    edges: Vec<Edge>,
    points: Vec<V3>,
}
impl Builder {
    fn vertex(&mut self, p: V3) -> usize {
        if let Some(i) = self
            .points
            .iter()
            .position(|&q| geom::norm(geom::sub(p, q)) < 1e-9)
        {
            i
        } else {
            self.points.push(p);
            self.points.len() - 1
        }
    }
    // Each boundary segment is straight, or a minor circular arc about its centre.
    fn patch(
        &mut self,
        surface: Surface,
        inward: bool,
        solid: usize,
        points: &[V3],
        centres: &[Option<V3>],
    ) {
        let mut uses = Vec::new();
        let mut walk = Vec::new();
        for i in 0..points.len() {
            let (p, q) = (points[i], points[(i + 1) % points.len()]);
            let (a, b) = (self.vertex(p), self.vertex(q));
            let existing = self
                .edges
                .iter()
                .position(|e| e.vertices == (a, b) || e.vertices == (b, a));
            let e = existing.unwrap_or_else(|| {
                let (curve, samples) = if let Some(c) = centres[i] {
                    let x = geom::unit(geom::sub(p, c)).unwrap();
                    let end = geom::unit(geom::sub(q, c)).unwrap();
                    let z = geom::unit(geom::cross(x, end)).unwrap();
                    let frame = Frame::new(c, x, geom::cross(z, x), z);
                    let radius = geom::norm(geom::sub(p, c));
                    let angle = geom::norm(geom::cross(x, end)).atan2(geom::dot(x, end));
                    let curve = Curve::Circle { frame, radius };
                    let samples = (0..=32)
                        .map(|j| curve.value(angle * j as f64 / 32.))
                        .collect();
                    (curve, samples)
                } else {
                    (
                        Curve::Line {
                            origin: p,
                            dir: geom::sub(q, p),
                        },
                        vec![p, q],
                    )
                };
                self.edges
                    .push(Edge::new(curve, p, q, (a, b), true, samples));
                self.edges.len() - 1
            });
            let forward = self.edges[e].vertices == (a, b);
            let mut samples = self.edges[e].samples.clone();
            if !forward {
                samples.reverse();
            }
            walk.extend(samples);
            uses.push((e, forward));
        }
        let centre = geom::scale(
            walk.iter().copied().fold([0.; 3], geom::add),
            1. / walk.len() as f64,
        );
        let normal = match surface {
            Surface::Plane { frame } => frame.z,
            Surface::Cylinder { frame, .. } => {
                let d = geom::sub(centre, frame.origin);
                geom::sub(d, geom::scale(frame.z, geom::dot(d, frame.z)))
            }
            Surface::Sphere { frame, .. } => geom::sub(centre, frame.origin),
            _ => unreachable!(),
        };
        let area = (0..walk.len())
            .map(|i| {
                geom::cross(
                    geom::sub(walk[i], centre),
                    geom::sub(walk[(i + 1) % walk.len()], centre),
                )
            })
            .fold([0.; 3], geom::add);
        if (geom::dot(area, normal) < 0.) != inward {
            uses.reverse();
            for (_, forward) in &mut uses {
                *forward = !*forward;
            }
        }
        self.faces.push({
            let mut built = Face::new(surface, vec![Loop::new(uses)]);
            built.reversed = inward;
            built.solid = Some(solid);
            built
        });
    }
    fn planes(&mut self, origin: V3, half: f64, radius: f64, inward: bool, solid: usize) {
        for (a, &axis) in XYZ.iter().enumerate() {
            for sign in [-1., 1.] {
                let (b, c) = ((a + 1) % 3, (a + 2) % 3);
                let mut centre = origin;
                centre[a] += sign * (half + radius);
                let points: Vec<_> = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                    .into_iter()
                    .map(|(s, t)| {
                        let mut p = centre;
                        p[b] += s * half;
                        p[c] += t * half;
                        p
                    })
                    .collect();
                self.patch(
                    Surface::Plane {
                        frame: Frame::new(
                            centre,
                            XYZ[b],
                            geom::scale(XYZ[c], sign),
                            geom::scale(axis, sign),
                        ),
                    },
                    inward,
                    solid,
                    &points,
                    &[None; 4],
                );
            }
        }
    }
    fn rounded_box(&mut self, origin: V3, inward: bool, solid: usize) {
        let (h, r) = (2., 1.);
        self.planes(origin, h, r, inward, solid);
        for (a, &axis) in XYZ.iter().enumerate() {
            for sb in [-1., 1.] {
                for sc in [-1., 1.] {
                    let (b, c) = ((a + 1) % 3, (a + 2) % 3);
                    let mut centre = origin;
                    centre[b] += sb * h;
                    centre[c] += sc * h;
                    let x = geom::scale(XYZ[b], sb);
                    let y = geom::scale(XYZ[c], sc);
                    let frame = Frame::new(centre, x, y, geom::cross(x, y));
                    let lo = geom::sub(centre, geom::scale(axis, h));
                    let hi = geom::add(centre, geom::scale(axis, h));
                    self.patch(
                        Surface::Cylinder { frame, radius: r },
                        inward,
                        solid,
                        &[
                            geom::add(lo, x),
                            geom::add(hi, x),
                            geom::add(hi, y),
                            geom::add(lo, y),
                        ],
                        &[None, Some(hi), None, Some(lo)],
                    );
                }
            }
        }
        for sx in [-1., 1.] {
            for sy in [-1., 1.] {
                for sz in [-1., 1.] {
                    let signs = [sx, sy, sz];
                    let centre = geom::add(origin, signs.map(|s| s * h));
                    let points: Vec<_> = (0..3)
                        .map(|a| geom::add(centre, geom::scale(XYZ[a], signs[a] * r)))
                        .collect();
                    self.patch(
                        Surface::Sphere {
                            frame: Frame::new(centre, XYZ[0], XYZ[1], XYZ[2]),
                            radius: r,
                        },
                        inward,
                        solid,
                        &points,
                        &[Some(centre); 3],
                    );
                }
            }
        }
    }
    fn drafted_notch(&mut self, solid: usize) -> usize {
        let theta = 82_f64.to_radians();
        let (s, c) = theta.sin_cos();
        let origin = [60., 0., 0.];
        let vertices = [
            [c, s, 0.],
            [1., 0., 0.],
            [1., -5., 0.],
            [10., -5., 0.],
            [10., 10., 0.],
            [-10., 10., 0.],
            [c - 5. * s, s + 5. * c, 0.],
        ];
        let low: Vec<_> = vertices.into_iter().map(|p| geom::add(origin, p)).collect();
        let high: Vec<_> = low.iter().map(|&p| geom::add(p, [0., 0., 4.])).collect();
        for (points, z) in [(&low, -1.), (&high, 1.)] {
            let mut centres = vec![None; low.len()];
            centres[0] = Some([60., 0., if z < 0. { 0. } else { 4. }]);
            self.patch(
                Surface::Plane {
                    frame: Frame::new(
                        points[0],
                        XYZ[0],
                        geom::scale(XYZ[1], z),
                        geom::scale(XYZ[2], z),
                    ),
                },
                false,
                solid,
                points,
                &centres,
            );
        }
        let round = self.faces.len();
        for i in 0..low.len() {
            let j = (i + 1) % low.len();
            let points = [low[i], low[j], high[j], high[i]];
            if i == 0 {
                self.patch(
                    Surface::Cylinder {
                        frame: Frame::new(origin, XYZ[0], XYZ[1], XYZ[2]),
                        radius: 1.,
                    },
                    true,
                    solid,
                    &points,
                    &[Some(origin), None, Some([60., 0., 4.]), None],
                );
            } else {
                let x = geom::unit(geom::sub(low[j], low[i])).unwrap();
                let z = geom::cross(x, XYZ[2]);
                self.patch(
                    Surface::Plane {
                        frame: Frame::new(low[i], x, XYZ[2], z),
                    },
                    false,
                    solid,
                    &points,
                    &[None; 4],
                );
            }
        }
        round
    }
    fn part(self) -> Part {
        let count = self.faces.iter().map(|f| f.solid.unwrap()).max().unwrap() + 1;
        let solids = (0..count)
            .map(|s| {
                Solid::new(
                    (0..self.faces.len())
                        .filter(|&f| self.faces[f].solid == Some(s))
                        .collect(),
                )
            })
            .collect();
        Part::new(self.faces, self.edges, solids)
    }
}

#[test]
fn procedural_drafted_inside_round_spherical_corners_and_unchanged_convex_rounds() {
    let mut b = Builder::default();
    b.planes([0.; 3], 8., 0., false, 0);
    b.rounded_box([0.; 3], true, 0);
    b.rounded_box([30., 0., 0.], false, 1);
    let drafted = b.drafted_notch(2);
    let part = b.part();
    for s in 0..3 {
        assert!(
            part.solid_is_geometrically_valid(s),
            "solid {s}: {:?}",
            part.bad_faces(s)
        );
    }
    let rounds = fillets::discover_verified(&Context::new(&part), &Default::default()).unwrap();
    let inside: Vec<_> = rounds
        .iter()
        .filter(|o| o.record.side == "concave")
        .collect();
    let outside: Vec<_> = rounds
        .iter()
        .filter(|o| o.record.side == "convex")
        .collect();
    assert_eq!(inside.len(), 13);
    assert_eq!(outside.len(), 12);
    assert!(inside.iter().any(|o| o.defining.contains(&drafted)));
    let caps: Vec<_> = inside
        .iter()
        .flat_map(|o| &o.defining)
        .filter(|&&f| matches!(part.faces[f].surface, Surface::Sphere { .. }))
        .collect();
    assert_eq!(caps.len(), 8);
    // Moving the complete analytic solid must preserve the physical round/cap sets.
    let (sn, cs) = 31_f64.to_radians().sin_cos();
    let moved = part
        .transformed(&[[cs, 0., sn, 13.], [0., 1., 0., -7.], [-sn, 0., cs, 2.]])
        .unwrap();
    let signature = |p: &Part| {
        let mut result: Vec<_> = fillets::discover_verified(&Context::new(p), &Default::default())
            .unwrap()
            .into_iter()
            .map(|o| (o.defining, o.record.side, o.record.radius))
            .collect();
        result.sort_by(|a, b| a.0.cmp(&b.0));
        result
    };
    assert_eq!(signature(&part), signature(&moved));
    // Inexact radius, centre or material side must remove the cap without losing its runs.
    let cap = **caps.first().unwrap();
    for fault in 0..3 {
        let mut faces = part.faces.clone();
        let Surface::Sphere {
            mut frame,
            mut radius,
        } = faces[cap].surface
        else {
            unreachable!()
        };
        match fault {
            0 => radius += 0.01,
            1 => frame.origin[0] += 0.01,
            _ => faces[cap].reversed = !faces[cap].reversed,
        }
        faces[cap].surface = Surface::Sphere { frame, radius };
        let damaged = Part::new(faces, part.edges.clone(), part.solids.clone());
        let candidates = fillets::discover(&Context::new(&damaged), &Default::default());
        assert!(candidates.iter().all(|o| !o.defining.contains(&cap)));
        assert_eq!(candidates.len(), rounds.len());
    }
    let convex = outside.iter().find(|o| o.defining == vec![38]).unwrap();
    assert_eq!(
        serde_json::to_value(&convex.record).unwrap(),
        serde_json::json!({
            "axis":"x", "radius":1., "at":[30.,-2.707,-2.707], "turned":false, "side":"convex", "faces":[38]
        })
    );
    for o in outside {
        assert_eq!(o.defining.len(), 1);
        assert_eq!(o.record.radius, 1.);
        assert!(!o.record.turned);
    }
}

#[test]
fn ctc05_inside_rounds_and_spherical_corners_are_claimed() {
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    let part = quiddity::read_step_file(&dir.join("nist/nist_ctc_05_asme1_rd.stp")).unwrap();
    let rounds = fillets::discover_verified(&Context::new(&part), &Default::default()).unwrap();
    let inside: Vec<_> = rounds
        .iter()
        // For #134, turned root rounds now also report concave. These #127
        // expectations describe the original prismatic proofs and spherical caps.
        .filter(|o| o.record.side == "concave" && !o.record.turned)
        .collect();
    assert_eq!(inside.len(), 16);
    assert!(
        rounds
            .iter()
            .any(|o| o.record.turned && o.record.side == "concave"),
        "#134: CTC-05 turned root rounds have concave material side"
    );
    assert_eq!(
        inside.iter().filter(|o| o.record.radius == 6.35).count(),
        15
    );
    assert!(!inside.iter().any(|o| o.record.radius == 19.05));
    let caps: Vec<_> = inside
        .iter()
        .flat_map(|o| &o.defining)
        .filter(|&&f| matches!(part.faces[f].surface, Surface::Sphere { .. }))
        .collect();
    assert_eq!(caps.len(), 4);
    let claimed: std::collections::BTreeSet<_> = inside
        .iter()
        .flat_map(|o| o.defining.iter().copied())
        .collect();
    for f in [11, 71, 72, 74, 75, 76, 172, 173, 175, 176, 179, 181] {
        assert!(claimed.contains(&f), "unclaimed inside treatment {f}");
    }
    // For #127: the R19.05 ends belong to existing pocket wall pairs and sweep 180°.
    // They remain full-round slot ends, beyond the unchanged 135° edge-round limit.
    for (face, walls) in [(5, [4, 6]), (184, [183, 185])] {
        let (u0, u1, _, _) = part.uv_bounds(face).unwrap();
        assert!((u1 - u0 - std::f64::consts::PI).abs() < 1e-12);
        assert!(!claimed.contains(&face));
        let pockets = quiddity::features::pockets::discover(&Context::new(&part));
        assert!(pockets.iter().any(|p| p.defining == walls));
    }
    // Exact axis/support geometry must still be proved independently of STEP's tilted
    // spring lines. A grossly displaced cylindrical wall is not a tangent support.
    // Preserve the file precision in fresh copies: Part::new would discard it and
    // could reject the already imperfect spring lines before testing the wall fault.
    let copied = part.transformed(&quiddity::kernel::step::IDENTITY).unwrap();
    let control = fillets::discover(&Context::new(&copied), &Default::default());
    for face in [11, 76] {
        assert!(control.iter().any(|o| o.defining.contains(&face)));
    }
    let mut damaged = part.transformed(&quiddity::kernel::step::IDENTITY).unwrap();
    assert_eq!(damaged.file_uncertainty(), part.file_uncertainty());
    let Surface::Cylinder { frame, radius } = damaged.faces[10].surface else {
        unreachable!()
    };
    damaged.faces[10].surface = Surface::Cylinder {
        frame,
        radius: radius + 1.,
    };
    assert!(
        fillets::discover(&Context::new(&damaged), &Default::default())
            .iter()
            .all(|o| !o.defining.contains(&11) && !o.defining.contains(&76))
    );
    // A nearby, distinct parallel support remains competing even when its offset
    // falls inside the file's larger tangency precision (#120, #127).
    let mut competing = part.transformed(&quiddity::kernel::step::IDENTITY).unwrap();
    let Surface::Cylinder { frame: run, radius } = competing.faces[11].surface else {
        unreachable!()
    };
    let at = fillets::fillet_anchor(&competing, 11).unwrap();
    assert!(
        fillets::curved_wall_corner(
            &competing,
            11,
            at,
            run.z,
            run.origin,
            radius,
            geom::SMOOTH_ARC_GAP
        )
        .is_some()
    );
    let mut wall = competing.faces[13].clone();
    let Surface::Plane { mut frame } = wall.surface else {
        unreachable!()
    };
    let offset = 0.01;
    assert!(offset < part.file_uncertainty().unwrap());
    frame.origin = geom::add(frame.origin, geom::scale(frame.z, offset));
    wall.surface = Surface::Plane { frame };
    // Use the terminal neighbour's incidence; query the local support proof directly,
    // so an intentionally inconsistent solid cannot make the negative test vacuous.
    competing.faces[17].surface = wall.surface;
    competing.faces[17].reversed = wall.reversed;
    assert!(
        fillets::curved_wall_corner(
            &competing,
            11,
            at,
            run.z,
            run.origin,
            radius,
            geom::SMOOTH_ARC_GAP
        )
        .is_none()
    );
    // #205 adds closed bore floor 207 to the claim: it was unexplained only in the
    // framed reading. Prove it independently; retain every round/profile assertion.
    let Surface::Plane { frame: floor } = part.faces[207].surface else {
        panic!("the added bore floor must be planar")
    };
    let Surface::Cylinder { frame: wall, .. } = part.faces[205].surface else {
        panic!("the floor must terminate the cylindrical bore")
    };
    assert!(geom::norm(geom::cross(floor.z, wall.z)) < 1e-9);
    assert!(!part.face_edges(207).is_empty());
    for edge in part.face_edges(207) {
        let neighbours = &part.edge_faces()[edge];
        assert_eq!(neighbours.len(), 2);
        assert!(neighbours.iter().all(|f| [205, 206, 207].contains(f)));
    }
    // #307 item 10: interior planes square to the frame's x and y that no record claims are
    // step levels along those axes (unexplained 30 framed, 20 caller-space, before).
    for (reading, unexplained) in [
        (quiddity::correspondence::recognise(&part), 12),
        (quiddity::correspondence::caller_space_recognise(&part), 12),
    ] {
        let d = quiddity::recognition::document(&reading, part.faces.len());
        assert!(d.records.iter().any(|r| {
            r.family == "holes" && r.faces == [205, 206, 207] && r.parameters["bottom"] == "flat"
        }));
        // For #127, a projected pocket's complete claim reserves its treatment 147.
        // The existing convex fillet 151 keeps its established recess co-ownership.
        for (face, round_family) in [(147, "blends"), (151, "fillets")] {
            assert!(
                d.records
                    .iter()
                    .any(|r| r.family == round_family && r.faces.contains(&face))
            );
            assert!(
                d.records
                    .iter()
                    .any(|r| r.family == "section_recesses" && r.faces.contains(&face))
            );
        }
        assert!(
            !d.records
                .iter()
                .any(|r| r.family == "fillets" && r.faces.contains(&147))
        );
        for face in [11, 71, 72, 74, 75, 76, 172, 173, 175, 176, 179, 181] {
            assert!(
                d.records
                    .iter()
                    .any(|r| r.family == "fillets" && r.faces.contains(&face))
            );
        }
        // For #127 after #128, five formerly unexplained convex cylinders are
        // profiles: four non-tangent R203.2 surfaces and the R127 surface 87.
        // Keep every round claim above and pin the exact five-face accounting change.
        let profile_faces: std::collections::BTreeSet<_> = d
            .records
            .iter()
            .filter(|r| r.family == "cylindrical_profiles")
            .flat_map(|r| r.faces.iter().copied())
            .collect();
        assert_eq!(profile_faces, [14, 15, 87, 168, 169].into_iter().collect());
        assert_eq!(
            d.face_accounting
                .unwrap()
                .iter()
                .filter(|f| matches!(f, quiddity::recognition::FaceAccounting::Unexplained))
                .count(),
            unexplained
        );
    }
}

#[test]
fn a_pocket_end_wall_between_two_tighter_corner_rounds_is_no_inside_round() {
    // cgb242 faces 173 and 185 are R55 pocket end walls (about 2.9 mm across) drawn round a
    // hub, each tangent to two R3 corner rounds. They are not R55 rounds springing from them.
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    let part = quiddity::read_step_file(&dir.join("cadgenbench_inputs/cgb242.step.gz")).unwrap();
    let rounds = fillets::discover_verified(&Context::new(&part), &Default::default()).unwrap();
    assert!(
        rounds
            .iter()
            .all(|o| !o.defining.contains(&173) && !o.defining.contains(&185))
    );
}

/// *part* times *size*, with *noise* applied first and the edges of *face* starting anywhere.
fn noisy(part: &Part, size: f64, face: usize, start: usize, noise: impl Fn(&mut Part)) -> Part {
    let mut part = Part::new(part.faces.clone(), part.edges.clone(), part.solids.clone());
    noise(&mut part);
    let point = |p: &mut V3| *p = geom::scale(*p, size);
    for face in &mut part.faces {
        match &mut face.surface {
            Surface::Plane { frame } => point(&mut frame.origin),
            Surface::Cylinder { frame, radius } | Surface::Sphere { frame, radius } => {
                point(&mut frame.origin);
                *radius *= size;
            }
            _ => unreachable!(),
        }
    }
    for edge in &mut part.edges {
        point(&mut edge.start);
        point(&mut edge.end);
        edge.samples.iter_mut().for_each(point);
        match &mut edge.curve {
            Curve::Line { origin, dir } => {
                point(origin);
                point(dir);
            }
            Curve::Circle { frame, radius } => {
                point(&mut frame.origin);
                *radius *= size;
            }
            _ => unreachable!(),
        }
    }
    part.faces[face].loops[0].edges.rotate_left(start);
    let part = Part::new(part.faces, part.edges, part.solids);
    assert!(part.solid_is_geometrically_valid(0));
    part
}

/// Lean a frame's axis by *by* about *pivot*, its origin moved *away* along *along* within
/// the leaned plane or on the leaned axis.
fn lean(frame: &mut Frame, by: V3, pivot: V3, along: V3, away: f64) {
    frame.z = geom::unit(geom::add(frame.z, by)).unwrap();
    frame.y = geom::unit(geom::cross(frame.z, frame.x)).unwrap();
    frame.x = geom::cross(frame.y, frame.z);
    let across = geom::dot(along, frame.z);
    let within = if across.abs() > 0.5 {
        frame.z
    } else {
        geom::sub(along, geom::scale(frame.z, across))
    };
    frame.origin = geom::add(pivot, geom::scale(within, away));
}

fn plane_or_axis(part: &mut Part, face: usize) -> &mut Frame {
    match &mut part.faces[face].surface {
        Surface::Plane { frame } | Surface::Cylinder { frame, .. } => frame,
        _ => unreachable!(),
    }
}

/// The records and defining faces are alike from every start of the round's loop.
fn round_from_every_start(
    part: &Part,
    size: f64,
    round: usize,
    noise: impl Fn(&mut Part),
    case: &str,
) -> bool {
    let n = part.faces[round].loops[0].edges.len();
    let found: Vec<_> = (0..n)
        .map(|start| {
            let part = noisy(part, size, round, start, &noise);
            let mut found = fillets::discover(&Context::new(&part), &Default::default());
            found.retain(|o| o.defining.contains(&round));
            assert!(found.len() <= 1, "{case}, start {start}");
            found.pop().map(|o| (o.defining, o.record))
        })
        .collect();
    for (start, o) in found.iter().enumerate() {
        assert_eq!(*o, found[0], "{case}, start {start}");
    }
    found[0].is_some()
}

/// At the smallest size even the outside angles move nothing by a contact tolerance.
const ROUND_LIMITS: [(f64, f64, bool); 5] = [
    (1., 0., true),
    (1., 3e-9, true),
    (1., -3e-9, true),
    (0.002, 3e-5, true),
    (0.002, 6e-5, false),
];

/// A 10 x 8 x 12 block with an R2 round along z between x=10 and y=8 (face 0), the wall x=10
/// split at z=4 and z=9 (faces 1 to 3), the other wall whole (face 4).
fn split_wall_round() -> Part {
    let mut b = Builder::default();
    let c = |z: f64| Some([8., 6., z]);
    b.patch(
        Surface::Cylinder {
            frame: Frame::new([8., 6., 6.], XYZ[0], XYZ[1], XYZ[2]),
            radius: 2.,
        },
        false,
        0,
        &[
            [10., 6., 0.],
            [10., 6., 4.],
            [10., 6., 9.],
            [10., 6., 12.],
            [8., 8., 12.],
            [8., 8., 0.],
        ],
        &[None, None, None, c(12.), None, c(0.)],
    );
    let mut plane = |points: &[V3], normal: V3, centres: &[Option<V3>]| {
        let x = geom::unit(geom::sub(points[1], points[0])).unwrap();
        let frame = Frame::new(points[0], x, geom::cross(normal, x), normal);
        b.patch(Surface::Plane { frame }, false, 0, points, centres);
    };
    for (lo, hi) in [(0., 4.), (4., 9.), (9., 12.)] {
        let points = [[10., 0., lo], [10., 6., lo], [10., 6., hi], [10., 0., hi]];
        plane(&points, XYZ[0], &[None; 4]);
    }
    let points = [[8., 8., 0.], [0., 8., 0.], [0., 8., 12.], [8., 8., 12.]];
    plane(&points, XYZ[1], &[None; 4]);
    let points = [[0., 0., 0.], [0., 8., 0.], [0., 8., 12.], [0., 0., 12.]];
    plane(&points, [-1., 0., 0.], &[None; 4]);
    let points = [
        [0., 0., 0.],
        [10., 0., 0.],
        [10., 0., 4.],
        [10., 0., 9.],
        [10., 0., 12.],
        [0., 0., 12.],
    ];
    plane(&points, [0., -1., 0.], &[None; 6]);
    for (z, normal) in [(0., [0., 0., -1.]), (12., XYZ[2])] {
        let points = [
            [0., 0., z],
            [10., 0., z],
            [10., 6., z],
            [8., 8., z],
            [0., 8., z],
        ];
        plane(&points, normal, &[None, None, c(z), None, None]);
    }
    let part = b.part();
    assert!(part.solid_is_geometrically_valid(0));
    part
}

#[test]
fn a_round_between_planes_allows_angular_noise() {
    let part = split_wall_round();
    for (size, error, expected) in ROUND_LIMITS {
        // Along the run: the whole wall, every part of the split wall, the round itself.
        for faces in [&[4][..], &[1, 2, 3], &[0]] {
            let noise = |part: &mut Part| {
                for &face in faces {
                    let pivot = [[8., 6., 6.], [10., 6., 6.], [8., 8., 6.]][match face {
                        0 => 0,
                        4 => 2,
                        _ => 1,
                    }];
                    let by = if face == 0 {
                        [error, error, 0.]
                    } else {
                        [0., 0., error]
                    };
                    lean(plane_or_axis(part, face), by, pivot, XYZ[2], 0.);
                }
            };
            let case = format!("size {size}, faces {faces:?}, {error}");
            assert_eq!(
                round_from_every_start(&part, size, 0, noise, &case),
                expected,
                "{case}"
            );
        }
    }
}

#[test]
fn parts_of_a_split_wall_agree_whatever_their_origins() {
    let part = split_wall_round();
    // Lean along the run, then across it, with the origins far off in the same direction.
    // Two planes 3e-9 rad apart are 1.5e-6 mm apart 500 mm away. With only one origin that far
    // off, which part the round's loop met first once decided the answer.
    for along in [XYZ[2], XYZ[1]] {
        for away in [
            [0.; 3],
            [500., 0., 0.],
            [0., 500., 0.],
            [0., 0., -500.],
            [500.; 3],
            [-500.; 3],
        ] {
            for error in [3e-9, 5e-9] {
                for errors in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [1., 0., -1.]] {
                    let noise = |part: &mut Part| {
                        for (i, z) in [2., 6.5, 10.5].into_iter().enumerate() {
                            let by = geom::scale(along, error * errors[i]);
                            lean(plane_or_axis(part, 1 + i), by, [10., 6., z], along, away[i]);
                        }
                    };
                    let case = format!("along {along:?}, away {away:?}, {error} x {errors:?}");
                    assert!(round_from_every_start(&part, 1., 0, noise, &case), "{case}");
                }
            }
        }
    }
}

/// A 16 x 6 bar along z with a trough whose floor (y=0) meets an R5 wall about (0, 3) through
/// an R1 inside round. Returns the round, the floor and the curved wall.
fn curved_wall_round() -> (Part, [usize; 3]) {
    let x = 12_f64.sqrt();
    let points = [
        [-8., -3., 0.],
        [8., -3., 0.],
        [8., 3., 0.],
        [5., 3., 0.],
        [1.25 * x, 0.5, 0.],
        [x, 0., 0.],
        [-5., 0., 0.],
        [-5., 3., 0.],
        [-8., 3., 0.],
    ];
    let mut centres = [None; 9];
    centres[3] = Some([0., 3., 0.]);
    centres[4] = Some([x, 1., 0.]);
    let mut b = Builder::default();
    let frame = Frame::new([0.; 3], XYZ[0], XYZ[1], XYZ[2]);
    b.patch(Surface::Plane { frame }, false, 0, &points, &centres);
    let part = quiddity::kernel::sweep::extrude_face(&b.part(), 0, [0.; 3], [0., 0., 6.]).unwrap();
    assert!(part.solid_is_geometrically_valid(0));
    let find = |test: &dyn Fn(&Surface) -> bool| {
        (0..part.faces.len())
            .find(|&f| test(&part.faces[f].surface))
            .unwrap()
    };
    let faces = [
        find(&|s| matches!(s, Surface::Cylinder { radius, .. } if *radius < 2.)),
        find(
            &|s| matches!(s, Surface::Plane { frame } if frame.z[1].abs() > 0.5 && frame.origin[1] == 0.),
        ),
        find(&|s| matches!(s, Surface::Cylinder { radius, .. } if *radius > 2.)),
    ];
    (part, faces)
}

#[test]
fn a_round_beside_a_curved_wall_allows_angular_noise() {
    let x = 12_f64.sqrt();
    let (part, [round, floor, wall]) = curved_wall_round();
    // The wall's axis leans towards the contact, then across it.
    let towards = [0.5 * 3_f64.sqrt(), -0.5, 0.];
    let across = [0.5, 0.5 * 3_f64.sqrt(), 0.];
    for (size, error, expected) in ROUND_LIMITS {
        for (face, by, pivot) in [
            (floor, XYZ[2], [x, 0., 3.]),
            (wall, towards, [0., 3., 3.]),
            (wall, across, [0., 3., 3.]),
        ] {
            for away in [0., 500.] {
                let noise = |part: &mut Part| {
                    let by = geom::scale(by, error);
                    lean(plane_or_axis(part, face), by, pivot, XYZ[2], away);
                };
                let case = format!("size {size}, face {face}, {by:?} x {error}, away {away}");
                let found = round_from_every_start(&part, size, round, noise, &case);
                assert_eq!(found, expected, "{case}");
            }
        }
    }
}

#[test]
fn a_spherical_corner_allows_angular_noise_in_its_arcs() {
    let mut b = Builder::default();
    b.planes([0.; 3], 8., 0., false, 0);
    b.rounded_box([0.; 3], true, 0);
    let part = b.part();
    let cap = (0..part.faces.len())
        .find(|&f| matches!(part.faces[f].surface, Surface::Sphere { .. }))
        .unwrap();
    for (size, error, expected) in ROUND_LIMITS {
        for arc in part.face_edges(cap) {
            for turned in [false, true] {
                let noise = |part: &mut Part| {
                    let Curve::Circle { frame, .. } = &mut part.edges[arc].curve else {
                        unreachable!()
                    };
                    let by = geom::scale(if turned { frame.x } else { frame.y }, error);
                    lean(frame, by, frame.origin, XYZ[0], 0.);
                };
                let case = format!("size {size}, edge {arc}, turned {turned}, {error}");
                let found = round_from_every_start(&part, size, cap, noise, &case);
                assert_eq!(found, expected, "{case}");
            }
        }
    }
}

/// The middle part's neighbours are the parts beside it, in its own plane, and one square wall.
/// Rolled within the angular tolerance about their middles, the outer parts meet the square wall
/// just over a contact tolerance from the middle one. That is no corner for it to bevel.
#[test]
fn part_of_a_split_wall_is_no_chamfer() {
    use quiddity::features::chamfers::recognise_chamfers;
    let part = split_wall_round();
    for roll in [3e-9, -3e-9, 1e-6, -1e-6, 3e-5, -3e-5] {
        for faces in [&[(1, 2.)][..], &[(3, 10.5)], &[(1, 2.), (3, 10.5)]] {
            let part = noisy(&part, 1., 0, 0, |part| {
                for &(face, z) in faces {
                    let pivot = [10., 3., z];
                    lean(plane_or_axis(part, face), [0., roll, 0.], pivot, XYZ[1], 0.);
                }
            });
            let (s, c) = 30_f64.to_radians().sin_cos();
            let rolled = part
                .transformed(&[[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]])
                .unwrap();
            let found = recognise_chamfers(&rolled, &Default::default());
            assert!(found.is_empty(), "roll {roll} of {faces:?}: {found:?}");
        }
    }
}
