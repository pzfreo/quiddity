//! A face beside a pole or apex of its surface, seen along the axis.
//!
//! In (u, v) the point is a whole line, and beside it the angle swings from one boundary sample
//! to the next: a polyline there strays from its edge by any amount, and the outline is led
//! straight into the point (`route_singular_points`). Seen along the axis there is nothing special
//! about it. The boundary's samples are chords as true as anywhere, and a point is on the face as a
//! reference point well away from the pole is, but for the edges crossed on the way there (#982).

use super::brep::Part;
use super::geom::{self, Frame, Surface, V3};

/// How far round a pole its view is used, and how far out its reference points lie, as shares of
/// the surface's size there. The samples of an edge lie at most 0.1 rad apart
/// ([`crate::sampling`]), so an outline led into the pole has left the edge well inside the first.
const ZONE: f64 = 0.12;
const REFERENCE: f64 = 0.3;
/// Edges further out than this cross no way between a point in the zone and a reference point.
const VIEW: f64 = 0.6;

/// An edge's stretch between two neighbouring points of it, seen along the axis.
struct Segment {
    edge: usize,
    ends: ([f64; 2], [f64; 2]),
}

pub(crate) struct PoleView {
    frame: Frame,
    /// The pole's own v, and how far from it the view is used.
    v: f64,
    zone: f64,
    /// The boundary near the pole, seen along the axis, without seams: those have the face on
    /// both sides.
    segments: Vec<Segment>,
    /// A point well away from the pole and from every edge, and whether it is on the face.
    reference: ([f64; 2], bool),
}

impl std::fmt::Debug for PoleView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PoleView(v {})", self.v)
    }
}

impl PoleView {
    fn see(&self, p: V3) -> [f64; 2] {
        let [x, y, _] = self.frame.to_local(p);
        [x, y]
    }

    /// Whether the edges put *p*, a point of the surface in the zone, on the face.
    pub(crate) fn holds(&self, p: V3) -> bool {
        let (at, on) = self.reference;
        on != crosses_oddly(self.segments.iter(), self.see(p), at)
    }

    /// Whether *edge*'s polyline puts *q* on the other side of the edge from where its curve does,
    /// whose nearest point is *c*: the way from *q* a little past *c* crosses the curve once.
    /// *reach* is how far a chord may lie from its curve; the points taken near the pole lie
    /// closer the nearer they are to it, and so does the next bend of the curve.
    pub(crate) fn misplaces(&self, edge: usize, q: V3, c: V3, reach: f64) -> bool {
        let (from, near) = (self.see(q), self.see(c));
        let d = (near[0] - from[0]).hypot(near[1] - from[1]);
        // On the curve to within rounding there is no side to read.
        if geom::dist(q, c) <= 1e-10 || d <= 1e-10 {
            return false;
        }
        let past = 1.0 + reach.min(0.2 * near[0].hypot(near[1])) / d;
        let to = [0, 1].map(|k| from[k] + past * (near[k] - from[k]));
        let own = self.segments.iter().filter(|s| s.edge == edge);
        !crosses_oddly(own, from, to)
    }
}

fn crosses_oddly<'a>(
    segments: impl Iterator<Item = &'a Segment>,
    p: [f64; 2],
    q: [f64; 2],
) -> bool {
    let side = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0.0
    };
    let crossed = segments.filter(|s| {
        let (a, b) = s.ends;
        side(p, q, a) != side(p, q, b) && side(a, b, p) != side(a, b, q)
    });
    crossed.count() % 2 == 1
}

/// How far *p* lies from the segment from *a* to *b*.
fn away(p: [f64; 2], (a, b): ([f64; 2], [f64; 2])) -> f64 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let length = d[0] * d[0] + d[1] * d[1];
    let t = if length > 0.0 {
        ((d[0] * e[0] + d[1] * e[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (e[0] - t * d[0]).hypot(e[1] - t * d[1])
}

impl Part {
    /// Whether *face* holds *p*, a point of its surface at parameters (u, v), by its boundary's
    /// polylines, and the view along the axis it was read in beside a pole or apex.
    pub(crate) fn face_holds(
        &self,
        face: usize,
        (u, v): (f64, f64),
        p: V3,
    ) -> (bool, Option<&PoleView>) {
        let views = self.cache[face]
            .pole_views
            .get_or_init(|| self.compute_pole_views(face));
        let turned = self.faces[face].surface.periodic().1;
        let near = |view: &&PoleView| {
            let own = if turned {
                geom::nearest_turn(v, view.v)
            } else {
                v
            };
            (own - view.v).abs() < view.zone
        };
        match views.iter().find(near) {
            Some(view) => (view.holds(p), Some(view)),
            None => (
                self.classification_domain(face)
                    .is_some_and(|d| d.contains(u, v)),
                None,
            ),
        }
    }

    /// The views of *face* along its axis, at each pole or apex near which they can be trusted:
    /// the reference points round it must agree on which edges lie between them.
    fn compute_pole_views(&self, face: usize) -> Vec<PoleView> {
        let f = &self.faces[face];
        let samples = || {
            let edges = f.loops.iter().flat_map(|lp| &lp.edges);
            edges.flat_map(|&(e, _)| &self.edges[e].samples)
        };
        // Per pole: its v, the way into the surface from it, and the size of the surface there, in
        // v and in space.
        let (frame, poles) = match f.surface {
            Surface::Sphere { frame, radius } => {
                let half = std::f64::consts::FRAC_PI_2;
                (
                    frame,
                    vec![(half, -1.0, 1.0, radius), (-half, 1.0, 1.0, radius)],
                )
            }
            Surface::Cone {
                frame,
                radius,
                semi_angle,
            } => {
                let v = -radius / semi_angle.sin();
                let tip = f.surface.value(0.0, v);
                let size = samples().map(|&p| geom::dist(p, tip)).fold(0.0, f64::max);
                (frame, vec![(v, semi_angle.signum(), size, size)])
            }
            Surface::Torus {
                frame,
                major,
                minor,
            } if minor > major.abs() => {
                // The outer sheet runs from one apex through v = 0 to the other.
                let v = (-major / minor).acos();
                let size = v.min(1.0);
                (
                    frame,
                    vec![(v, -1.0, size, size * minor), (-v, 1.0, size, size * minor)],
                )
            }
            _ => return Vec::new(),
        };
        let Some(domain) = self.classification_domain(face) else {
            return Vec::new();
        };
        let see = |p: V3| {
            let [x, y, _] = frame.to_local(p);
            [x, y]
        };
        poles
            .into_iter()
            .filter_map(|(v, into, span, size)| {
                let pole = f.surface.value(0.0, v);
                if !size.is_finite() || size <= 0.0 {
                    return None;
                }
                // What lies on the pole's side of the surface; the rest is hidden behind it.
                let side = |p: V3| geom::dist(p, pole) < 1.2 * size;
                let mut segments = Vec::new();
                for &(e, _) in f.loops.iter().flat_map(|lp| &lp.edges) {
                    let uses = f.loops.iter().flat_map(|lp| &lp.edges);
                    if uses.filter(|&&(other, _)| other == e).count() > 1 {
                        continue;
                    }
                    let own = &self.edges[e].samples;
                    for (i, w) in own.windows(2).enumerate() {
                        let ends = (see(w[0]), see(w[1]));
                        if !(side(w[0]) || side(w[1])) || away([0.0; 2], ends) >= VIEW * size {
                            continue;
                        }
                        // Chords cut the bend an edge makes close beside the pole.
                        let mut from = ends.0;
                        let (between, _) = self.between_samples(face, e, i, i + 1);
                        for p in between.into_iter().map(see).chain([ends.1]) {
                            segments.push(Segment {
                                edge: e,
                                ends: (from, p),
                            });
                            from = p;
                        }
                    }
                }
                let references: Vec<([f64; 2], bool)> = (0..24)
                    .map(|k| {
                        let u = std::f64::consts::TAU * (f64::from(k) + 0.37) / 24.0;
                        let v = v + into * REFERENCE * span;
                        (see(f.surface.value(u, v)), domain.contains(u, v))
                    })
                    .filter(|&(p, _)| segments.iter().all(|s| away(p, s.ends) > 0.01 * size))
                    .collect();
                let &reference = references.first()?;
                let agree = references.iter().all(|&(p, on)| {
                    (on != reference.1) == crosses_oddly(segments.iter(), p, reference.0)
                });
                agree.then_some(PoleView {
                    frame,
                    v,
                    zone: ZONE * span,
                    segments,
                    reference,
                })
            })
            .collect()
    }
}
