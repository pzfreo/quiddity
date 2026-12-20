//! Point-in-solid classification by ray parity — the stand-in for
//! `BRepClass3d_SolidClassifier`.
//!
//! A ray is cast from the point; each crossing of a face (the untrimmed surface hit, kept when
//! the hit lies inside the face's trimming loops) flips inside/outside. A ray that passes too
//! close to an edge or grazes a surface is discarded and another direction tried, so the answer
//! never rests on a knife-edge hit.

use super::brep::Part;
use super::geom::{self, Bounds, V3};
use super::rays::{RayCaster, polyline_distance};

/// Fixed, deliberately irrational-looking directions: none is parallel to a principal axis or a
/// principal diagonal, which is where modelled geometry concentrates.
// 0.7071 is a ray component, not an approximation of 1/√2; changing it would move the rays.
#[allow(clippy::approx_constant)]
const DIRECTIONS: [V3; 7] = [
    [0.5773, 0.6123, 0.5401],
    [-0.4364, 0.8018, 0.4082],
    [0.7071, -0.3015, 0.6396],
    [-0.6247, -0.5217, -0.5812],
    [0.2673, 0.5345, -0.8018],
    [0.9012, 0.1234, -0.4153],
    [-0.1111, -0.9333, 0.3412],
];

/// A point this close to a face is on the boundary.
pub const ON_TOLERANCE: f64 = 1e-6;

/// Point classification against one part or solid, casting through its [`RayCaster`].
pub struct Classifier<'a> {
    rays: RayCaster<'a>,
    /// The edges of the faces classified against, and the boundary box indices.
    edges: (Vec<usize>, BoxIndex, BoxIndex),
    reach: f64,
    /// One classifier per solid when faces have different owners. Empty for a single
    /// parity domain (including any void shells), absent for ambiguous ownership.
    pub(super) members: Option<Box<[Self]>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum State {
    In,
    Out,
    /// Within [`ON_TOLERANCE`] of a face (`TopAbs_ON`).
    On,
    /// Every ray was ambiguous, the clean rays disagreed with no majority of two, or the part
    /// has a surface this classifier cannot intersect.
    Unknown,
}

impl<'a> Classifier<'a> {
    /// Classifies against the whole part: the faces of its solids. A surface model's faces
    /// (construction surfaces carried beside the solid, as nist_ctc_02's AP242 `Fill.1` and
    /// `Split.1`) bound no material, and a ray crossing one would flip parity; they count only
    /// in a part with no solid.
    pub fn new(part: &'a Part) -> Self {
        let mut faces: Vec<usize> = (0..part.faces.len())
            .filter(|&f| part.faces[f].solid.is_some())
            .collect();
        if faces.is_empty() {
            faces = (0..part.faces.len()).collect();
        }
        Self::for_faces(part, faces)
    }

    /// Classifies against one solid alone, for probing one solid of a compound rather than
    /// the part.
    pub fn for_solid(part: &'a Part, solid: usize) -> Self {
        Self::from_rays(RayCaster::for_solid(part, solid))
    }

    /// Classifies against the given faces (closed shells between them).
    pub fn for_faces(part: &'a Part, faces: Vec<usize>) -> Self {
        let mut classifier = Self::from_rays(RayCaster::for_faces(part, faces));
        if part.solids.len() > 1 {
            let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
            for &f in &classifier.rays.faces {
                groups.entry(part.faces[f].solid).or_default().push(f);
            }
            if groups.contains_key(&None) {
                classifier.members = None;
            } else if groups.len() > 1 {
                classifier.members = Some(
                    groups
                        .into_values()
                        .map(|fs| Self::from_rays(RayCaster::for_faces(part, fs)))
                        .collect(),
                );
            }
        }
        classifier
    }

    /// Classifies against *faces*, pruning by *face_boxes* (one per entry of faces, each certainly
    /// containing its face) in place of the faces' own sampled boxes.
    pub(crate) fn with_face_boxes(
        part: &'a Part,
        faces: Vec<usize>,
        face_boxes: Vec<crate::geom::Bounds>,
    ) -> Self {
        Self::from_rays(RayCaster::with_face_boxes(part, faces, face_boxes))
    }

    fn from_rays(rays: RayCaster<'a>) -> Self {
        let mut edges: Vec<usize> = rays
            .faces
            .iter()
            .flat_map(|&f| rays.part.face_edges(f))
            .collect();
        edges.sort_unstable();
        edges.dedup();
        let eb = BoxIndex::new(&edges, rays.edge_tol, |e| rays.edge_boxes[e]);
        let fb = BoxIndex::new(&rays.faces, ON_TOLERANCE, |f| rays.face_boxes[f]);
        let edges = (edges, eb, fb);
        let reach = rays.root_box.diagonal() * 2.0 + 1.0;
        Classifier {
            rays,
            edges,
            reach,
            members: Some(Box::default()),
        }
    }

    /// The rays this classifier casts, for callers that need the hits themselves.
    pub fn rays(&self) -> &RayCaster<'a> {
        &self.rays
    }

    pub(super) fn edge_ids(&self) -> &[usize] {
        &self.edges.0
    }

    pub fn classify(&self, p: V3) -> State {
        let Some(members) = self.members.as_deref() else {
            return State::Unknown;
        };
        if !members.is_empty() {
            // A face buried in another solid is interior to the union.
            let mut state = State::Out;
            for member in members {
                if !member.rays.bounds().contains(p, ON_TOLERANCE) {
                    continue;
                }
                match member.classify(p) {
                    State::In => return State::In,
                    State::Unknown => state = State::Unknown,
                    State::On if state == State::Out => state = State::On,
                    _ => {}
                }
            }
            return state;
        }
        if self.on_boundary(p) {
            return State::On;
        }
        self.vote(p)
    }

    /// Whether the segment from *a* to *b* cleanly crosses no face, so that *b* lies on the
    /// same side as *a* (a one-ray test, where [`Classifier::classify`] casts two or more).
    pub(crate) fn joined(&self, a: V3, b: V3) -> bool {
        let d = geom::sub(b, a);
        let length = geom::norm(d);
        length == 0.0
            || self
                .rays
                .crossing_count(a, geom::scale(d, 1.0 / length), length)
                == Some(0)
    }

    /// The rays' verdict on *p*, a point off the boundary.
    fn vote(&self, p: V3) -> State {
        let mut votes = (0usize, 0usize);
        for dir in DIRECTIONS {
            let Some(dir) = geom::unit(dir) else { continue };
            match self.rays.crossing_count(p, dir, self.reach) {
                Some(n) if n % 2 == 1 => votes.0 += 1,
                Some(_) => votes.1 += 1,
                None => continue,
            }
            // Two agreeing clean rays settle it, while no clean ray has disagreed.
            if votes.0 >= 2 && votes.1 == 0 {
                return State::In;
            }
            if votes.1 >= 2 && votes.0 == 0 {
                return State::Out;
            }
        }
        // Once clean rays disagree, one side has missed or invented a crossing: every ray has
        // been cast, and only a majority of two or more settles it.
        match votes {
            (i, o) if i >= o + 2 || (i > 0 && o == 0) => State::In,
            (i, o) if o >= i + 2 || (o > 0 && i == 0) => State::Out,
            _ => State::Unknown,
        }
    }

    /// Whether *p* lies on a face, within [`ON_TOLERANCE`] (the on-face tolerance, as handed to
    /// `BRepClass3d_SolidClassifier::Perform`).
    fn on_boundary(&self, p: V3) -> bool {
        let ((part, rays), (es, eb, fb)) = ((self.rays.part, &self.rays), &self.edges);
        // On an edge, a face's own containment test is at its boundary and may say no.
        let on_edge = eb.any(es, p, &|e| rays.edge_boxes[e], |e| {
            let edge = &part.edges[e];
            polyline_distance(p, &edge.samples) <= rays.edge_tol
                && geom::dist(edge.curve.value(edge.curve.parameter(p)), p) <= ON_TOLERANCE
        });
        on_edge
            || fb.any(&rays.faces, p, &|i| rays.face_boxes[i], |i| {
                let face = &part.faces[i];
                let Some((u, v)) = face.surface.parameters(p, None) else {
                    return false;
                };
                geom::dist(face.surface.value(u, v), p) <= ON_TOLERANCE
                    && part
                        .classification_domain(i)
                        .is_some_and(|d| d.contains(u, v))
            })
    }

    /// Each probe ray's crossing count (`None` when ambiguous), for diagnosing a classification.
    /// These count all faces. For a compound, classification votes on each solid separately.
    pub fn explain(&self, p: V3) -> Vec<Option<usize>> {
        DIRECTIONS
            .iter()
            .filter_map(|d| geom::unit(*d))
            .map(|d| self.rays.crossing_count(p, d, self.reach))
            .collect()
    }
}

type Padded = (usize, usize, V3, V3);
type BoxFn<'a> = &'a dyn Fn(usize) -> Bounds;
enum BoxIndex {
    Plain(f64),
    Leaf(Bounds, Vec<Padded>),
    Split(Bounds, Box<[Self; 2]>),
}
fn in_box(p: V3, lo: V3, hi: V3) -> bool {
    #[cfg(test)]
    tests::BOX_TESTS.set(tests::BOX_TESTS.get() + 1);
    (0..3).all(|k| p[k] >= lo[k] && p[k] <= hi[k])
}
impl BoxIndex {
    fn new(ids: &[usize], pad: f64, bx: impl Fn(usize) -> Bounds) -> Self {
        if ids.len() <= 64 {
            return Self::Plain(pad);
        }
        let mut xs = Vec::new();
        for (r, &id) in ids.iter().enumerate() {
            let b = bx(id);
            let (lo, hi) = (b.min.map(|v| v - pad), b.max.map(|v| v + pad));
            if (0..3).all(|k| lo[k] <= hi[k]) {
                xs.push((r, id, lo, hi));
            }
        }
        Self::build(xs)
    }
    fn build(mut xs: Vec<Padded>) -> Self {
        let mut b = Bounds::empty();
        for x in &xs {
            b.merge(&Bounds { min: x.2, max: x.3 });
        }
        if xs.len() <= 8 {
            return Self::Leaf(b, xs);
        }
        let mid = |x: &Padded| [0, 1, 2].map(|k| 0.5 * x.2[k] + 0.5 * x.3[k]);
        let m0 = mid(&xs[xs.len() / 2]).map(|v| if v.is_finite() { v } else { 0.0 });
        let mut sp = [0.0; 3];
        for c in xs.iter().map(mid) {
            if c.iter().all(|v| v.is_finite()) {
                sp = [0, 1, 2].map(|k| sp[k] + (c[k] - m0[k]).abs());
            }
        }
        let a = (0..3).max_by(|&i, &j| sp[i].total_cmp(&sp[j])).unwrap_or(0);
        xs.sort_by(|x, y| mid(x)[a].total_cmp(&mid(y)[a]).then(x.0.cmp(&y.0)));
        let right = xs.split_off(xs.len() / 2);
        Self::Split(b, Box::new([Self::build(xs), Self::build(right)]))
    }
    fn query(&self, p: V3, out: &mut Vec<(usize, usize)>) {
        match self {
            Self::Leaf(b, xs) if in_box(p, b.min, b.max) => {
                let hit = |x: &&Padded| in_box(p, x.2, x.3);
                out.extend(xs.iter().filter(hit).map(|x| (x.0, x.1)));
            }
            Self::Split(b, ch) if in_box(p, b.min, b.max) => {
                ch.iter().for_each(|c| c.query(p, out));
            }
            _ => {}
        }
    }
    fn any(&self, ids: &[usize], p: V3, bx: BoxFn<'_>, mut f: impl FnMut(usize) -> bool) -> bool {
        if let Self::Plain(pad) = *self {
            let hit = |i| in_box(p, bx(i).min.map(|v| v - pad), bx(i).max.map(|v| v + pad));
            return ids.iter().any(|&id| hit(id) && f(id));
        }
        let mut hits = Vec::new();
        self.query(p, &mut hits);
        hits.sort_unstable_by_key(|&(r, _)| r);
        hits.into_iter().any(|(_, id)| f(id))
    }
}

/// Is *p* inside the material of *part*? (`_bevel._material_at`: only a clean `IN` counts.)
pub fn material_at(classifier: &Classifier<'_>, p: V3) -> bool {
    classifier.classify(p) == State::In
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brep::{Loop, Part, Solid};
    use crate::rays::RAY_BOX_TESTS;
    use crate::volume::tests::{extruded_sheet, line_edge, polygon_ring, tiered_polygons};

    thread_local! {
        pub(super) static BOX_TESTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn indexed_classifier_prunes_prism_boxes_and_preserves_order_and_special_bounds() {
        use BoxIndex::Plain;
        let small = tiered_polygons(3);
        let s_clf = Classifier::for_solid(&small, 0);
        assert!(matches!(&s_clf.edges, (_, Plain(_), Plain(_))));
        let p = polygon_ring(512, [0.0; 2], 10.0, 0.0);
        let e = (0..512)
            .map(|i| line_edge(p[i], p[(i + 1) % 512], (i, (i + 1) % 512)))
            .collect();
        let lp = Loop::new((0..512).map(|i| (i, true)).collect());
        let ax = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let raw = extruded_sheet(ax, e, vec![lp], [0., 0., 40.]);
        let m = raw.faces.len();
        let faces = (0..m).map(|i| raw.faces[(i * 197) % m].clone()).collect();
        let part = Part::new(faces, raw.edges, vec![Solid::new((0..m).collect())]);
        let mut plain = Classifier::for_solid(&part, 0);
        (plain.edges.1, plain.edges.2) = (Plain(plain.rays.edge_tol), Plain(ON_TOLERANCE));
        let clf = Classifier::for_solid(&part, 0);
        BOX_TESTS.set(0);
        RAY_BOX_TESTS.set(0);
        for k in 0..50 {
            assert_eq!(clf.classify([0.3, -0.2, 1.0 + 0.75 * k as f64]), State::In);
        }
        assert!(BOX_TESTS.get() < 5_000 && RAY_BOX_TESTS.get() < 10_000);
        let pad = ON_TOLERANCE;
        for q in [[0.2, 0., 7.], [10., 0., 20.], [10. + pad, 0., 0.]] {
            assert_eq!(clf.classify(q), plain.classify(q));
            assert_eq!(clf.explain(q), plain.explain(q));
        }
        let bx = |min, max| Bounds { min, max };
        let mut bxs: Vec<_> = (0..70)
            .map(|i| bx([i as f64; 3], [i as f64 + 2.0; 3]))
            .collect();
        let inf = f64::INFINITY;
        (bxs[3], bxs[7]) = (Bounds::empty(), bx([f64::NAN, 0., 0.], [9.; 3]));
        (bxs[11], bxs[19]) = (bx([-inf; 3], [1.; 3]), bx([1.; 3], [inf; 3]));
        let ids: Vec<_> = (0..75).map(|k| (k * 37 + 11) % 70).collect();
        let (idx, raw_idx) = (BoxIndex::new(&ids, pad, |i| bxs[i]), Plain(pad));
        let seen = |ix: &BoxIndex, q| {
            let mut v = Vec::new();
            ix.any(&ids, q, &|i| bxs[i], |id| (v.push(id), false).1);
            v
        };
        for q in [[1. - pad; 3], [3. + pad; 3], [-inf; 3], [inf; 3]] {
            assert_eq!(seen(&idx, q), seen(&raw_idx, q));
        }
        assert_eq!(seen(&idx, [f64::NAN; 3]), seen(&raw_idx, [f64::NAN; 3]));
    }
}
