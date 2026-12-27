//! Proof that two solids share nothing, though they may touch: a plane between them, or a round
//! wall with one inside and the other outside. It rests on whole faces, never on samples: two
//! rods can cross with every edge far from the other's.
//!
//! Only flat and cylindrical faces are covered. On both, a coordinate and the distance from an
//! axis are greatest on an edge. The distance from an axis is least on an edge too, or at one of
//! a few points a formula gives. Along an edge each is a polynomial over its weights, bounded by
//! its Bernstein coefficients.
use super::*;
use crate::nurbs::Bezier;
use geom::{add, cross, dot, norm, scale, sub, unit};

/// Pieces of edges one question may look at.
const MAX_PIECES: usize = 20_000;
/// Directions one question may try.
const MAX_DIRECTIONS: usize = 64;

/// A whole closed solid of flat and cylindrical faces, its edges as rational Bézier pieces.
struct Body<'a> {
    rays: &'a RayCaster<'a>,
    pieces: Vec<Bezier>,
}

impl<'a> Body<'a> {
    fn of(rays: &'a RayCaster<'a>) -> Option<Self> {
        let part = rays.part;
        let id = part.faces[*rays.faces.first()?].solid?;
        let known = |&f: &usize| {
            matches!(
                part.faces[f].surface,
                Surface::Plane { .. } | Surface::Cylinder { .. }
            ) && part
                .edge_deviation(f)
                .iter()
                .all(|&(_, d)| d <= COORD_FLOOR)
        };
        if rays.faces != part.solids.get(id)?.faces
            || !rays.faces.iter().all(known)
            || !part.solid_is_valid(id)
        {
            return None;
        }
        let mut edges: Vec<usize> = rays
            .faces
            .iter()
            .flat_map(|&f| part.face_edges(f))
            .collect();
        edges.sort_unstable();
        edges.dedup();
        // An edge ends where its corners are, or a corner could reach further than the edge.
        let ends = |&e: &usize| {
            let e = &part.edges[e];
            let near = |p: V3| geom::dist(e.curve.value(e.curve.parameter(p)), p) <= COORD_FLOOR;
            near(e.start) && near(e.end)
        };
        if !edges.iter().all(ends) {
            return None;
        }
        let pieces = edges
            .into_iter()
            .flat_map(|e| {
                let e = &part.edges[e];
                let span = crate::sampling::edge_interval(
                    &e.curve,
                    e.start,
                    e.end,
                    e.same_sense,
                    e.is_closed(),
                );
                crate::sampling::rational_pieces(&e.curve, span)
            })
            .collect();
        Some(Self { rays, pieces })
    }

    fn cylinders(&self) -> impl Iterator<Item = (Frame, f64)> + '_ {
        self.rays
            .faces
            .iter()
            .filter_map(|&f| match self.rays.part.faces[f].surface {
                Surface::Cylinder { frame, radius } => Some((frame, radius)),
                _ => None,
            })
    }

    /// Whether every edge point satisfies *sign* · f <= 0, where `f` gives the Bernstein
    /// coefficients of a polynomial along a piece.
    fn every_edge(&self, f: &dyn Fn(&Bezier) -> Vec<f64>) -> bool {
        let mut todo = self.pieces.clone();
        let mut looked = 0;
        while let Some(piece) = todo.pop() {
            looked += 1;
            let c = f(&piece);
            // The outer coefficients are the values at the ends.
            if looked > MAX_PIECES || c[0] > 0. || c[c.len() - 1] > 0. {
                return false;
            }
            if c.iter().any(|&x| x > 0.) {
                let (a, b) = piece.halves();
                todo.extend([a, b]);
            }
        }
        true
    }

    /// Whether the solid lies at or below *top* along *n*.
    fn below(&self, n: V3, top: f64) -> bool {
        self.every_edge(&|b| {
            b.iter()
                .map(|h| dot([h[0], h[1], h[2]], n) - top * h[3])
                .collect()
        })
    }

    /// Whether the solid lies within *radius* of an axis: the distance is convex, so greatest on
    /// an edge, of a flat face and along a cylinder's generators alike.
    fn within(&self, axis: Frame, radius: f64) -> bool {
        self.every_edge(&|b| off_axis(b, axis, radius))
    }

    /// Whether the solid lies no nearer than *radius* to an axis. The round bar of that radius is
    /// endless and in one piece, and the solid is not, so no face in the bar means no material.
    fn clear_of(&self, axis: Frame, radius: f64) -> bool {
        self.every_edge(&|b| off_axis(b, axis, radius).into_iter().map(|x| -x).collect())
            && self.rays.faces.iter().all(|&f| {
                nearest_points(&self.rays.part.faces[f].surface, axis).is_some_and(|points| {
                    points
                        .into_iter()
                        .all(|p| distance(p, axis) >= radius || !self.rays.claims(f, p))
                })
            })
    }
}

fn distance(p: V3, axis: Frame) -> f64 {
    let [x, y, _] = axis.to_local(p);
    x.hypot(y)
}

/// |P|² - radius² w² across an axis, as Bernstein coefficients along a piece.
fn off_axis(b: &Bezier, axis: Frame, radius: f64) -> Vec<f64> {
    let q: Vec<[f64; 3]> = b
        .iter()
        .map(|h| {
            let w = h[3];
            let v = [0, 1, 2].map(|k| h[k] - axis.origin[k] * w);
            [dot(v, axis.x), dot(v, axis.y), radius * w]
        })
        .collect();
    let p = q.len() - 1;
    let choose = |n: usize, k: usize| (0..k).fold(1., |c, i| c * (n - i) as f64 / (i + 1) as f64);
    (0..=2 * p)
        .map(|k| {
            (k.saturating_sub(p)..=k.min(p))
                .map(|i| {
                    let (a, b) = (q[i], q[k - i]);
                    choose(p, i) * choose(p, k - i) * (a[0] * b[0] + a[1] * b[1] - a[2] * b[2])
                })
                .sum::<f64>()
                / choose(2 * p, k)
        })
        .collect()
}

/// Points of an endless plane or cylinder, one at least in every piece of it that comes nearer
/// to an axis than its surroundings. A piece that runs on for ever has none: a face, which ends,
/// cannot hold it without an edge in it. `None` when they cannot be told.
fn nearest_points(surface: &Surface, axis: Frame) -> Option<Vec<V3>> {
    match *surface {
        Surface::Plane { frame } => {
            let slope = dot(frame.z, axis.z);
            if slope.abs() <= 1e-12 {
                return Some(Vec::new());
            }
            let t = dot(sub(frame.origin, axis.origin), frame.z) / slope;
            (slope.abs() > 1e-9).then(|| vec![add(axis.origin, scale(axis.z, t))])
        }
        Surface::Cylinder { frame, radius } => {
            let across = cross(frame.z, axis.z);
            let sine = norm(across);
            if sine <= 1e-12 {
                return Some(Vec::new());
            }
            if sine <= 1e-9 {
                return None;
            }
            let n = unit(across)?;
            let between = sub(axis.origin, frame.origin);
            // The height on the cylinder's axis nearest the other axis.
            let at = |v: V3| dot(cross(v, axis.z), across) / (sine * sine);
            let foot = add(frame.origin, scale(frame.z, at(between)));
            let mut points = vec![add(foot, scale(n, radius)), add(foot, scale(n, -radius))];
            // Where the other axis itself goes through the wall.
            let gap = dot(between, n);
            if gap.abs() <= radius {
                let half = ((radius - gap) * (radius + gap)).sqrt() / sine;
                let near = {
                    let back = sub(frame.origin, axis.origin);
                    let t = dot(cross(back, frame.z), cross(axis.z, frame.z)) / (sine * sine);
                    add(axis.origin, scale(axis.z, t))
                };
                points.extend([-half, half].map(|t| add(near, scale(axis.z, t))));
            }
            Some(points)
        }
        _ => None,
    }
}

/// Whether a solid and a solid probe are proved to share nothing deeper than a few times
/// [`COORD_FLOOR`]: the allowance here, and what edges and corners may stray from their faces.
pub(super) fn apart(solid: &Classifier<'_>, probe: &Probe<'_>) -> bool {
    let (Probe::Solid(tool), Some([])) = (probe, solid.members.as_deref()) else {
        return false;
    };
    let (Some(a), Some(b)) = (Body::of(solid.rays()), Body::of(tool)) else {
        return false;
    };
    // A plane between them: one of their own flat faces, or across two round axes.
    let mut tried: Vec<V3> = Vec::new();
    for (one, other) in [(&a, &b), (&b, &a)] {
        for &f in &one.rays.faces {
            let face = &one.rays.part.faces[f];
            let Surface::Plane { frame } = face.surface else {
                continue;
            };
            let n = scale(frame.z, if face.reversed { -1. } else { 1. });
            let top = dot(n, frame.origin);
            let half = 0.5 * COORD_FLOOR;
            if one.below(n, top + half) && other.below(scale(n, -1.), half - top) {
                return true;
            }
        }
    }
    for (p, _) in a.cylinders() {
        for (q, _) in b.cylinders() {
            let Some(n) = unit(cross(p.z, q.z)).filter(|_| askew(p.z, q.z)) else {
                continue;
            };
            if tried.len() >= MAX_DIRECTIONS || tried.iter().any(|&t| !askew(t, n)) {
                continue;
            }
            tried.push(n);
            // The higher axis' solid above, from the lower wall of either.
            let up = dot(sub(q.origin, p.origin), n) > 0.;
            let n = scale(n, if up { 1. } else { -1. });
            for (at, r) in a.cylinders() {
                let top = dot(at.origin, n) + r;
                if dot(at.z, n).abs() < 1e-9
                    && a.below(n, top + 0.5 * COORD_FLOOR)
                    && b.below(scale(n, -1.), 0.5 * COORD_FLOOR - top)
                {
                    return true;
                }
            }
        }
    }
    // A round wall between them.
    let half = 0.5 * COORD_FLOOR;
    [(&a, &b), (&b, &a)].into_iter().any(|(one, other)| {
        one.cylinders().any(|(axis, r)| {
            r > half && one.within(axis, r + half) && other.clear_of(axis, r - half)
        }) || other.cylinders().any(|(axis, r)| {
            // The outer solid's bore.
            r > half && one.within(axis, r + half) && other.clear_of(axis, r - half)
        })
    })
}
