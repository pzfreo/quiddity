//! Moving a plane parameter origin must not change which loop bounds its mesh.
use haecceity::{
    brep::{Edge, Face, Loop, Part},
    geom::{self, Curve, Frame, Surface},
};

fn holed_face(chart_offset: f64, hole_first: bool) -> Part {
    let outer = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]];
    let hole = [
        [0.25, 0.25, 0.],
        [0.25, 0.75, 0.],
        [0.75, 0.75, 0.],
        [0.75, 0.25, 0.],
    ];
    let mut edges = vec![];
    let mut loops = vec![];
    for ring in [outer, hole] {
        let uses = (0..4)
            .map(|i| {
                let a = ring[i];
                let b = ring[(i + 1) % 4];
                let e = edges.len();
                let base = e / 4 * 4;
                edges.push(Edge::new(
                    Curve::Line {
                        origin: a,
                        dir: geom::sub(b, a),
                    },
                    a,
                    b,
                    (base + i, base + (i + 1) % 4),
                    true,
                    vec![a, b],
                ));
                (e, true)
            })
            .collect();
        loops.push(Loop::new(uses));
    }
    if hole_first {
        loops.reverse();
    }
    let f = Face::new(
        Surface::Plane {
            frame: Frame::new(
                [-chart_offset, -chart_offset, 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
            ),
        },
        loops,
    );
    Part::new(vec![f], edges, vec![])
}

#[test]
fn planar_mesh_selects_outer_loop_far_in_uv() {
    for (off, hole_first) in [(0., true), (1e8, true), (1e8, false)] {
        let p = holed_face(off, hole_first);
        let m = p.mesh(0.01, 0.1);
        println!(
            "MESH chart shift {off} hole_first {hole_first}, outer {:?}, measured face mass {:?}, mesh {:?}",
            p.outer_loop(0),
            p.face_mass(0),
            m[0].as_ref()
                .map(|f| (f.area(), f.triangles.len(), f.converged))
        );
        assert!((p.face_mass(0).unwrap()[0] - 0.75).abs() < 1e-9);
        assert!((m[0].as_ref().unwrap().area() - 0.75).abs() < 1e-9);
    }
}
