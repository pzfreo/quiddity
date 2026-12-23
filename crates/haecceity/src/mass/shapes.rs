//! Solids for the tests of the mass and of what of it is published.
use super::*;
use crate::brep::{Edge, Face, Loop, Solid};
use crate::geom::Frame;
use crate::nurbs::{NurbsCurve, NurbsSurface};
use std::f64::consts::TAU;

pub(super) type Uses = Vec<(usize, bool)>;

/// A solid under construction, face by face, each loop anticlockwise from outside.
#[derive(Default)]
pub(super) struct Shell {
    pub(super) faces: Vec<Face>,
    pub(super) edges: Vec<Edge>,
    pub(super) points: Vec<V3>,
    pub(super) lines: Vec<(usize, usize, usize)>,
}

impl Shell {
    pub(super) fn vertex(&mut self, p: V3) -> usize {
        let at = self.points.iter().position(|&q| q == p);
        at.unwrap_or_else(|| {
            self.points.push(p);
            self.points.len() - 1
        })
    }

    pub(super) fn edge(&mut self, curve: Curve, a: f64, b: f64) -> usize {
        let samples: Vec<_> = (0..=32)
            .map(|i| curve.value(a + (b - a) * i as f64 / 32.))
            .collect();
        let start = samples[0];
        let end = if (b - a - TAU).abs() < 1e-12 {
            start
        } else {
            samples[32]
        };
        let ends = (self.vertex(start), self.vertex(end));
        self.edges
            .push(Edge::new(curve, start, end, ends, true, samples));
        self.edges.len() - 1
    }

    /// The one straight edge between `a` and `b`, its curve stopping `gap` short of both.
    pub(super) fn line(&mut self, a: V3, b: V3, gap: f64) -> (usize, bool) {
        let (p, q) = (self.vertex(a), self.vertex(b));
        for &(from, to, edge) in &self.lines {
            if (from, to) == (p, q) || (from, to) == (q, p) {
                return (edge, from == p);
            }
        }
        let dir = geom::sub(b, a);
        let line = Curve::Line { origin: a, dir };
        let t = gap / geom::norm(dir);
        let ends = vec![line.value(t), line.value(1. - t)];
        let curve = if gap > 0. { spline(1, ends) } else { line };
        let edge = self.edge(curve, 0., 1.);
        (self.edges[edge].start, self.edges[edge].end) = (a, b);
        self.edges[edge].vertices = (p, q);
        self.lines.push((p, q, edge));
        (edge, true)
    }

    pub(super) fn face(&mut self, surface: Surface, loops: Vec<Uses>) {
        let mut face = Face::new(surface, loops.into_iter().map(Loop::new).collect());
        face.solid = Some(0);
        self.faces.push(face);
    }

    /// The plane of `corners`, bounded by `uses`.
    pub(super) fn flat(&mut self, corners: [V3; 3], uses: Uses) {
        let [o, a, b] = corners;
        let x = geom::unit(geom::sub(a, o)).unwrap();
        let z = geom::unit(geom::cross(x, geom::sub(b, o))).unwrap();
        let frame = Frame::new(o, x, geom::cross(z, x), z);
        self.face(Surface::Plane { frame }, vec![uses]);
    }

    pub(super) fn polygon(&mut self, corners: &[V3], gap: f64) {
        let n = corners.len();
        let uses = (0..n)
            .map(|i| self.line(corners[i], corners[(i + 1) % n], gap))
            .collect();
        self.flat([corners[0], corners[1], corners[n - 1]], uses);
    }

    pub(super) fn build(self) -> Part {
        let all = (0..self.faces.len()).collect();
        Part::new(self.faces, self.edges, vec![Solid::new(all)])
    }

    /// [`Shell::build`], every edge used once each way.
    pub(super) fn closed(self) -> Part {
        let mut uses = vec![[0; 2]; self.edges.len()];
        let loops = self.faces.iter().flat_map(|f| &f.loops);
        for &(edge, forward) in loops.flat_map(|lp| &lp.edges) {
            uses[edge][usize::from(forward)] += 1;
        }
        assert!(uses.iter().all(|&u| u == [1, 1]), "{uses:?}");
        self.build()
    }
}

pub(super) fn upright(origin: V3) -> Frame {
    Frame::new(origin, [1., 0., 0.], [0., 1., 0.], [0., 0., 1.])
}

pub(super) fn spline(degree: usize, poles: Vec<V3>) -> Curve {
    let knots = [vec![0.; degree + 1], vec![1.; degree + 1]].concat();
    let weights = vec![1.; poles.len()];
    Curve::Nurbs(NurbsCurve::new(degree, poles, weights, knots).unwrap())
}

/// Planar faces, each edge's curve stopping `gap` short of its vertices.
pub(super) fn polyhedron(faces: &[Vec<V3>], gap: f64) -> Part {
    let mut s = Shell::default();
    faces.iter().for_each(|corners| s.polygon(corners, gap));
    s.build()
}

/// A cube about the origin of half side `c`.
pub(super) fn cube(c: f64) -> Vec<Vec<V3>> {
    let side = |i: usize, v: f64, l: [[f64; 2]; 4]| {
        let corner = |[a, b]: [f64; 2]| {
            let mut p = [v; 3];
            (p[(i + 1) % 3], p[(i + 2) % 3]) = (a, b);
            p
        };
        l.map(corner).to_vec()
    };
    let ccw = [[-c, -c], [c, -c], [c, c], [-c, c]];
    let cw = [[-c, -c], [-c, c], [c, c], [c, -c]];
    (0..3)
        .flat_map(|i| [side(i, c, ccw), side(i, -c, cw)])
        .collect()
}

/// [`cube`] whose first face's plane is `off` beyond the edges it is bounded by.
pub(super) fn shifted_top(c: f64, off: f64) -> Part {
    shifted(&cube(c), off)
}

pub(super) fn shifted(faces: &[Vec<V3>], off: f64) -> Part {
    let mut part = polyhedron(faces, 0.);
    if let Surface::Plane { frame } = &mut part.faces[0].surface {
        frame.origin = geom::add(frame.origin, geom::scale(frame.z, off));
    }
    part.fresh_copy()
}

/// Of volume 1. Its corner faces meet at the origin.
pub(super) fn tetrahedron() -> [Vec<V3>; 4] {
    let [o, a, b, c] = [[0.; 3], [3., 0., 0.], [0., 2., 0.], [0., 0., 1.]];
    [vec![o, b, a], vec![o, a, c], vec![a, b, c], vec![b, o, c]]
}

/// [`tetrahedron`] whose edges stop so far short of its corners that it is open by about `open`
/// of its area, though every edge is still paired.
pub(super) fn open_tetrahedron(open: f64) -> Part {
    polyhedron(&tetrahedron(), (10. * open).sqrt())
}

/// [`tetrahedron`] left open by `open` of its area, 9, because two edges stop short of the corner
/// they meet at, on the side face. The front face keeps whole edges, to show the strips' way.
/// The edge along x bows `bow` into the bottom face, off the front one, and the slanted face's
/// plane is `lift` beyond its rim.
pub(super) fn loose_tetrahedron(open: f64, bow: f64, lift: f64) -> Part {
    let mut s = Shell::default();
    let faces = tetrahedron();
    if bow > 0. {
        // Half its height is how far a parabola's middle pole takes it.
        let (a, b) = (faces[1][0], faces[1][1]);
        let edge = s.edge(spline(2, vec![a, [1.5, 2. * bow, 0.], b]), 0., 1.);
        let ends = (s.vertex(a), s.vertex(b));
        s.lines.push((ends.0, ends.1, edge));
    }
    // The side face loses a corner of sine 1/sqrt(5).
    let gap = (18. * 5f64.sqrt() * open).sqrt();
    let [corner, foot, top] = [faces[3][0], faces[3][1], faces[3][2]];
    s.line(corner, foot, gap);
    s.line(corner, top, gap);
    faces.iter().for_each(|corners| s.polygon(corners, 0.));
    if let Surface::Plane { frame } = &mut s.faces[2].surface {
        frame.origin = geom::add(frame.origin, geom::scale(frame.z, lift));
    }
    s.build()
}

/// A parabola from x = 0 to a bend at about x = `length` / 2 and back to x = `short`, `gap`
/// higher, at `y`: x = 2 length u(1 - u), z = gap u where `short` is 0.
pub(super) fn fold([length, short]: [f64; 2], gap: f64, base: f64, y: f64) -> Vec<V3> {
    vec![
        [0., y, base],
        [length, y, base + 0.5 * gap],
        [short, y, base + gap],
    ]
}

/// The profile swept from `y` = `from` to `to`: its normal is x cross that way at the start.
pub(super) fn skin(legs: [f64; 2], gap: f64, base: f64, [from, to]: [f64; 2]) -> Surface {
    let (near, far) = (fold(legs, gap, base, from), fold(legs, gap, base, to));
    let poles = near.into_iter().zip(far).map(|(a, b)| vec![a, b]).collect();
    let knots = [vec![0., 0., 0., 1., 1., 1.], vec![0., 0., 1., 1.]];
    let [u, v] = knots;
    let surface = NurbsSurface::new(2, 1, poles, vec![vec![1.; 2]; 3], u, v);
    Surface::Freeform {
        kind: "BSPLINE",
        surface: Box::new(surface.unwrap()),
    }
}

/// The [`fold`] at y = 0 as an edge, straying by `stray`, most of it near its first quarter, so
/// that no whole patch can stand in for a face it bounds.
pub(super) fn loose_rim(legs: [f64; 2], gap: f64, base: f64, stray: V3) -> Curve {
    // The fold as two quartics, one pole of the first moved.
    let mid = |a: V3, b: V3| geom::scale(geom::add(a, b), 0.5);
    let half = |q: [V3; 3]| {
        let sum = geom::add(geom::add(q[0], q[2]), geom::scale(q[1], 4.));
        let middle = geom::scale(sum, 1. / 6.);
        [q[0], mid(q[0], q[1]), middle, mid(q[1], q[2]), q[2]]
    };
    let rim = fold(legs, gap, base, 0.);
    let (up, down) = (mid(rim[0], rim[1]), mid(rim[1], rim[2]));
    let tip = mid(up, down);
    let mut first = half([rim[0], up, tip]);
    first[2] = geom::add(first[2], geom::scale(stray, 1. / 0.375));
    let second = half([tip, down, rim[2]]);
    let knots = [vec![0.; 5], vec![0.5; 4], vec![1.; 5]].concat();
    let poles = [&first[..], &second[1..]].concat();
    Curve::Nurbs(NurbsCurve::new(4, poles, vec![1.; 9], knots).unwrap())
}

/// A block 50 x 20 x 50 with a fin 50 long on its front, `gap` thick, whose skin is one folded
/// face, face 0, one of its long edges [loose](loose_rim). Above the fin the front stands `short`
/// forward, so that leg is shorter.
pub(super) fn finned(gap: f64, short: f64, stray: V3) -> Part {
    let (legs, width, high) = ([100., short], 20., 50.);
    let base = 0.5 * (high - gap);
    let mut s = Shell::default();
    let near = s.edge(loose_rim(legs, gap, base, stray), 0., 1.);
    let far = s.edge(spline(2, fold(legs, gap, base, width)), 0., 1.);
    // The block's side from the fin's foot down, round the back and to its top.
    let side = |y: f64| {
        [
            [0., y, base],
            [0., y, 0.],
            [-50., y, 0.],
            [-50., y, high],
            [short, y, high],
            [short, y, base + gap],
        ]
    };
    let (a, b) = (side(0.), side(width));
    let foot = s.line(a[0], b[0], 0.);
    let top = s.line(b[5], a[5], 0.);
    let uses = vec![foot, (far, true), top, (near, false)];
    s.face(skin(legs, gap, base, [width, 0.]), vec![uses]);
    for i in 0..5 {
        s.polygon(&[a[i], a[i + 1], b[i + 1], b[i]], 0.);
    }
    let mut uses: Uses = [(2, 1), (1, 0)]
        .map(|(i, j)| s.line(a[i], a[j], 0.))
        .to_vec();
    uses.push((near, true));
    uses.extend([(5, 4), (4, 3), (3, 2)].map(|(i, j)| s.line(a[i], a[j], 0.)));
    s.flat([a[2], a[1], a[3]], uses);
    let mut uses: Uses = [(2, 3), (3, 4), (4, 5)]
        .map(|(i, j)| s.line(b[i], b[j], 0.))
        .to_vec();
    uses.push((far, false));
    uses.extend([(0, 1), (1, 2)].map(|(i, j)| s.line(b[i], b[j], 0.)));
    s.flat([b[2], b[3], b[1]], uses);
    s.closed()
}

/// `part` with a window, 0.2 mm by 0.08, cut in the lower leg of its face 0, a [`skin`] of
/// `legs` and `gap`, and filled again by a last face of the same surface: face 0 has two loops,
/// the solid is the same.
pub(super) fn windowed(part: Part, legs: [f64; 2], gap: f64) -> Part {
    let Part {
        mut faces, edges, ..
    } = part;
    let points = edges.iter().map(|e| e.vertices.0.max(e.vertices.1)).max();
    let mut s = Shell {
        points: vec![[f64::NAN; 3]; points.unwrap() + 1],
        edges,
        ..Default::default()
    };
    let base = 25. - 0.5 * gap;
    let (from, to) = (0.3, 0.301);
    let mut along = |y: f64| {
        // The parabola between the two parameters: its poles are its blossom's values.
        let q = fold(legs, gap, base, y);
        let mix = |a: V3, b: V3, t: f64| geom::add(geom::scale(a, 1. - t), geom::scale(b, t));
        let pole = |t: f64, u: f64| mix(mix(q[0], q[1], t), mix(q[1], q[2], t), u);
        let poles = vec![pole(from, from), pole(from, to), pole(to, to)];
        let ends = [poles[0], poles[2]];
        (s.edge(spline(2, poles), 0., 1.), ends)
    };
    let ((near, a), (far, b)) = (along(8.), along(8.2));
    let rim: Uses = vec![
        s.line(a[0], b[0], 0.),
        (far, true),
        s.line(b[1], a[1], 0.),
        (near, false),
    ];
    let hole = rim.iter().rev().map(|&(edge, way)| (edge, !way)).collect();
    faces[0].loops.push(Loop::new(hole));
    s.face(faces[0].surface.clone(), vec![rim]);
    faces.append(&mut s.faces);
    s.faces = faces;
    s.closed()
}

/// `outer` with the shell of `inner` declared a void of it, its faces as they are.
pub(super) fn with_void(outer: Part, inner: Part) -> Part {
    let (mut faces, mut edges) = (outer.faces, outer.edges);
    let (count, shift) = (inner.faces.len(), edges.len());
    let used = edges.iter().map(|e| e.vertices.0.max(e.vertices.1)).max();
    let vertices = used.map_or(0, |v| v + 1);
    edges.extend(inner.edges.into_iter().map(|mut edge| {
        edge.vertices.0 += vertices;
        edge.vertices.1 += vertices;
        edge
    }));
    faces.extend(inner.faces.into_iter().map(|mut face| {
        let uses = face.loops.iter_mut().flat_map(|lp| &mut lp.edges);
        uses.for_each(|(edge, _)| *edge += shift);
        face
    }));
    let solid = Solid::new((0..faces.len()).collect());
    Part::new(faces, edges, vec![solid]).with_declared_voids(vec![vec![count]])
}
