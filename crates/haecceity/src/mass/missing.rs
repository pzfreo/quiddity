//! A face missing from a shell. The shell's openness does not show it where the area vectors of
//! what is lost cancel, as a bore's wall or two opposite sides do. Its edges do: they are left
//! with one face.
use super::ribbon::few;
use super::*;
use crate::brep::Edge;
use crate::geom::Bounds;
use crate::rays::{FaceBoxes, Node, build, nearest_on_edge};

/// What lies between edges drawn anew for each face may be this share of the shell's area, and
/// worth this share of its volume: a face whose plane runs through the middle moves no volume.
pub(super) const CRACKS: f64 = 1e-5;
/// It is no crack where it is wider than this share of its edge's length, however little it is
/// worth, but for edges that agree within the next share of the shell's size.
const CRACK_WIDTH: f64 = 0.1;
const DRAWN_ANEW: f64 = 1e-6;
/// An edge is looked at in the middle of as many equal stretches.
const STRETCHES: usize = 8;

/// The edges with one face, their boxes in a tree, and how close two are the same.
struct Lone<'a> {
    edges: Vec<&'a Edge>,
    boxes: Vec<Bounds>,
    root: Node,
    agree: f64,
}

impl Lone<'_> {
    /// How far the nearest edge but `own` is from `p`, if closer than `within`.
    fn nearest(&self, own: usize, p: V3, within: f64) -> Option<f64> {
        let (mut gap, mut found) = (within, false);
        // The nearest box is opened first, and of several about the point the smallest, until an
        // edge is found that is the same.
        let mut open = vec![(0.0f64, 0.0, &self.root)];
        while gap > self.agree
            && let Some(next) = (0..open.len()).min_by(|&a, &b| open[a].0.total_cmp(&open[b].0))
        {
            let (_, least, node) = open.swap_remove(next);
            if least >= gap {
                continue;
            }
            match node {
                Node::Split(lb, l, rb, r) => {
                    open.extend([(lb, l), (rb, r)].map(|(b, node)| {
                        let (off, slack) = reach(b, p);
                        (off + slack, off - slack, &**node)
                    }));
                }
                Node::Leaf(edges) => {
                    for &i in edges.iter().filter(|&&i| i != own) {
                        let (off, slack) = reach(&self.boxes[i], p);
                        if off - slack < gap {
                            let far = geom::dist(p, nearest_on_edge(self.edges[i], p).0);
                            if far < gap {
                                (gap, found) = (far, true);
                            }
                        }
                    }
                }
            }
        }
        found.then_some(gap)
    }
}

impl Part {
    /// Whether a face is missing beside the edges that `faces` use once, in words. Faces that draw
    /// their own edges leave each used once as well, but with another such edge beside it all
    /// along. An edge with two faces is no such neighbour. Strips that were `rejected`, by the
    /// nearest points of their faces or not, are worth something too.
    ///
    /// A known miss: in such a file, very narrow faces along all rims of what is lost pass for its
    /// neighbours, if its area vectors cancel. A chamfer of 0.02 on a bore of 60 in a plate 500
    /// square costs 0.76% of the volume; two opposite sides can cost far more.
    pub(super) fn lacks_a_face(
        &self,
        faces: &[usize],
        rejected: impl Fn(bool) -> f64,
    ) -> Option<String> {
        let mut uses = std::collections::BTreeMap::new();
        let loops = faces.iter().flat_map(|&f| &self.faces[f].loops);
        for &(edge, _) in loops.flat_map(|lp| &lp.edges) {
            *uses.entry(edge).or_insert(0) += 1;
        }
        uses.retain(|_, uses| *uses == 1);
        if uses.is_empty() {
            return None;
        }
        let names: Vec<_> = uses.into_keys().collect();
        let edges: Vec<_> = names.iter().map(|&edge| &self.edges[edge]).collect();
        let boxes = edges.iter().map(|edge| {
            let mut own = Bounds::empty();
            edge.samples.iter().for_each(|&p| own.add(p));
            own
        });
        let boxes: Vec<_> = boxes.collect();
        let mut whole = Bounds::empty();
        boxes.iter().for_each(|own| whole.merge(own));
        let root = build((0..edges.len()).collect(), &FaceBoxes::Part(&boxes));
        let size = whole.diagonal();
        let (drawn_anew, agree) = (DRAWN_ANEW * size, 1e-9 * size);
        let lone = Lone {
            edges,
            boxes,
            root,
            agree,
        };
        let centre = self.vertex_use_mean(faces);
        let (mut bare, mut areas, mut worth) = (Vec::new(), Vec::new(), 0.0);
        for (i, edge) in lone.edges.iter().enumerate() {
            let steps = edge.samples.windows(2);
            let length: f64 = steps.map(|w| geom::dist(w[0], w[1])).sum();
            let (from, to) = self.edge_interval(names[i]);
            let mut area = 0.0;
            for k in 0..STRETCHES {
                let t = from + (to - from) * (k as f64 + 0.5) / STRETCHES as f64;
                let p = edge.curve.value(t);
                match lone.nearest(i, p, drawn_anew.max(CRACK_WIDTH * length)) {
                    Some(gap) => {
                        // Half of what lies between: the other edge is walked as well.
                        let half = 0.5 * gap * length / STRETCHES as f64;
                        area += half;
                        worth += half * geom::dist(p, centre) / 3.0;
                    }
                    // (A shorter edge bounds nothing.)
                    None if length > drawn_anew => {
                        bare.push(names[i]);
                        break;
                    }
                    None => {}
                }
            }
            areas.push(area);
        }
        if bare.is_empty() {
            let (volume, whole) = self.shell_gauge(faces).unwrap_or_default();
            let between: f64 = areas.iter().sum();
            let much = |rejected| worth + rejected > CRACKS * volume.abs();
            if between > CRACKS * whole || much(rejected(false)) && much(rejected(true)) {
                let most = 0.5 * between / names.len() as f64;
                let own = names.iter().zip(&areas).filter(|(_, own)| **own >= most);
                bare.extend(own.map(|(edge, _)| edge));
            }
        }
        let have = if bare.len() == 1 { "has" } else { "have" };
        (!bare.is_empty()).then(|| format!("{} {have} only one face", few("edge", &bare)))
    }
}

/// How far `p` is from an edge's box, which its samples span, and by how much the curve between
/// them may leave that.
fn reach(b: &Bounds, p: V3) -> (f64, f64) {
    let off = [0, 1, 2].map(|i| (b.min[i] - p[i]).max(p[i] - b.max[i]).max(0.0));
    (geom::norm(off), 0.01 * b.diagonal())
}

#[cfg(test)]
mod tests;
