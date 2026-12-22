//! Synthetic overlap pairs. Only the spacing of the two cuts changes.
use crate::Part;
use crate::correspondence::recognise;
use crate::datums::candidates;
use crate::kernel::{
    brep::{Edge, Face, Loop},
    geom::{self, Curve, Frame, Surface},
    sweep::extrude_face,
};
use serde_json::{Value, to_value};

fn measurement(value: &Value, name: &str, overlap: bool, expected: f64) {
    let field = value.get(name).unwrap();
    if overlap {
        assert!(field.is_null(), "{name} = {field}");
    } else {
        assert!(
            (field.as_f64().unwrap() - expected).abs() < 1e-10,
            "{name} = {field}"
        );
    }
}

fn prism(outline: &[[f64; 2]], holes: &[f64], z: f64, height: f64) -> Part {
    let mut edges = Vec::new();
    let mut polygon = |points: &[[f64; 2]]| {
        let start = edges.len();
        Loop::new(
            (0..points.len())
                .map(|i| {
                    let j = (i + 1) % points.len();
                    let [a, b] = [i, j].map(|k| [points[k][0], points[k][1], 0.]);
                    edges.push(Edge::new(
                        Curve::Line {
                            origin: a,
                            dir: geom::unit(geom::sub(b, a)).unwrap(),
                        },
                        a,
                        b,
                        (start + i, start + j),
                        true,
                        vec![a, b],
                    ));
                    (start + i, true)
                })
                .collect(),
        )
    };
    let mut loops = vec![polygon(outline)];
    for &x in holes {
        loops.push(polygon(&[
            [x - 0.08, -0.08],
            [x - 0.08, 0.08],
            [x + 0.08, 0.08],
            [x + 0.08, -0.08],
        ]));
    }
    let frame = Frame::new([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
    let part = Part::new(
        vec![Face::new(Surface::Plane { frame }, loops)],
        edges,
        vec![],
    );
    extrude_face(&part, 0, [0., 0., z], [0., 0., height]).unwrap()
}

// Every surface is planar, so the circular trial has to use its fallback centre.
fn plate(spacing: f64, shift: f64) -> Part {
    prism(
        &[
            [-40., -50.],
            [40., -50.],
            [50., -40.],
            [50., 40.],
            [40., 50.],
            [-40., 50.],
            [-50., 40.],
            [-50., -40.],
        ],
        &[shift - spacing / 2., shift + spacing / 2.],
        0.,
        2.,
    )
}

#[test]
fn datum_candidates_keep_rank_in_either_view() {
    for (spacing, overlap) in [(0.2, false), (0.12, true)] {
        // Two disjoint coplanar patches, and a slightly smaller competing plane.
        let base = plate(spacing, 0.);
        let mut faces = base.faces[..2].to_vec();
        faces[1].loops.truncate(1);
        let mut patch = prism(&[[60., 0.], [65., 0.], [65., 4.], [60., 4.]], &[], 0., 2.);
        for e in &mut patch.edges {
            e.vertices.0 += base.edges.len();
            e.vertices.1 += base.edges.len();
        }
        for (e, _) in &mut patch.faces[0].loops[0].edges {
            *e += base.edges.len();
        }
        faces.push(patch.faces.remove(0));
        for f in &mut faces {
            f.solid = None;
        }
        let part = Part::new(
            faces,
            base.edges.into_iter().chain(patch.edges).collect(),
            vec![],
        );
        let reading = recognise(&part);
        for view in [&part, part.recognition_part()] {
            let datums = candidates(view, &reading);
            assert_eq!(datums.planes[1].faces, [1]);
            assert!(datums.planes[1].area_is_measured());
            let g = &datums.planes[0];
            assert_eq!(g.faces, [0, 2]);
            assert_eq!(g.area_is_measured(), !overlap);
            let json = to_value(g).unwrap();
            let large = 9800. - 2. * 0.16_f64.powi(2);
            measurement(&json, "area", overlap, large + 20.);
            let entries = json["face_areas"].as_array().unwrap();
            assert_eq!(entries.len(), 2);
            if overlap {
                assert!(entries[0].is_null());
            } else {
                assert!((entries[0].as_f64().unwrap() - large).abs() < 1e-10);
            }
            assert!((entries[1].as_f64().unwrap() - 20.).abs() < 1e-10);
        }
    }
}
