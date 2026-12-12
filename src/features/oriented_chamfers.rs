//! Oriented-chamfer recognition (`quiddity.oriented_chamfers`): an external planar bevel on a
//! straight convex edge oblique to the principal frame. Its two planar supports meet at a
//! virtual edge; the legs are measured along the supports.

use serde::{Deserialize, Serialize};

use super::Context;
use super::body::BodyKey;
use super::chamfers::POLYGON_SIDE_SHARE;
use super::evidence::{self, EvidenceError, Occurrence};
use super::placed::{Grid, Placed};
use super::planes::{
    coordinates, linear_quad, normalized, run_parallel_neighbours, unit_plane_normal,
};
use super::policy::INTERIOR_PROBE_FRAC;
use crate::kernel::brep::{Arc, Part};
use crate::kernel::classify::{Classifier, material_at};
use crate::kernel::geom::{
    Bounds, COORD_FLOOR, Curve, SMOOTH_ARC_GAP, Surface, V3, add, cross, dot, norm, scale, sub,
};
use crate::kernel::py;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct OrientedChamfer {
    pub run: V3,
    pub length: f64,
    pub at: Placed<V3>,
    pub corner: Placed<V3>,
    pub leg1: f64,
    pub leg2: f64,
    pub leg1_direction: V3,
    pub leg2_direction: V3,
    pub support_spans: [[f64; 2]; 2],
    pub angle: f64,
    pub body_key: Option<BodyKey>,
}

impl OrientedChamfer {
    /// The fields in the order the records are compared by.
    fn sort_key(&self) -> Vec<f64> {
        let mut key: Vec<f64> = self.run.to_vec();
        key.push(self.length);
        key.extend(*self.at);
        key.extend(*self.corner);
        key.extend([self.leg1, self.leg2]);
        key.extend(self.leg1_direction);
        key.extend(self.leg2_direction);
        key.extend(self.support_spans.iter().flatten());
        key.push(self.angle);
        key.push(if self.body_key.is_some() { 1.0 } else { 0.0 });
        key.extend(self.body_key.iter().flat_map(|k| k.iter()));
        key
    }
}

/// Options named as `recognise_oriented_chamfers`' keyword arguments.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct OrientedChamferOptions {
    /// The largest leg, as a fraction of the owning solid's largest box extent.
    pub max_leg_frac: f64,
}

impl Default for OrientedChamferOptions {
    fn default() -> Self {
        OrientedChamferOptions { max_leg_frac: 0.45 }
    }
}

internal_entry! {
/// `recognise_oriented_chamfers`.
pub fn recognise_oriented_chamfers(
    part: &Part,
    opts: &OrientedChamferOptions,
) -> Vec<OrientedChamfer> {
    super::records(discover(&Context::new(part), opts))
}
}

internal_entry! {
/// The evidence path: each chamfer with its bevel face.
pub fn discover_verified(
    ctx: &Context<'_>,
    opts: &OrientedChamferOptions,
) -> Result<Vec<Occurrence<OrientedChamfer>>, EvidenceError> {
    evidence::verified(ctx.part, discover(ctx, opts))
}
}

/// The one straight edge a convex planar neighbour shares with the bevel, and the neighbour's
/// normal (`_edge_info`).
fn edge_info(part: &Part, bevel: usize, neighbour: usize) -> Option<(usize, V3)> {
    if part.arc(bevel, neighbour) != Some(Arc::Convex) {
        return None;
    }
    let Surface::Plane { .. } = part.faces[neighbour].surface else {
        return None;
    };
    let edges = part.shared_edges(bevel, neighbour);
    let [edge] = edges[..] else { return None };
    let Curve::Line { .. } = part.edges[edge].curve else {
        return None;
    };
    Some((edge, unit_plane_normal(part, neighbour)?))
}

/// Whether a unit run is parallel to a principal axis, to the 1e-6 (sine) `chamfers` uses for a
/// parallel run.
fn principal_run(run: V3) -> bool {
    (0..3).any(|i| {
        let mut axis = [0.0; 3];
        axis[i] = 1.0;
        norm(cross(run, axis)) <= 1e-6
    })
}

/// The largest cosine between the two supports' normals: a chamfer may join faces up to 30
/// degrees off square, as when one of them is rolled about the run (#672). The bound only limits
/// the search; the square anchor in `discover` tells such a chamfer from a polygon's flat.
const MAX_SUPPORT_SKEW: f64 = 0.5;

/// The cosine below which two plane normals are square, as the #301 perpendicular-wall test
/// in `chamfers` takes it.
const SQUARE_COS: f64 = 1e-6;

/// The run the probes and limits of one solid share.
struct Body<'c, 'a> {
    classifier: &'c Classifier<'a>,
    stock_size: f64,
    bounds: Bounds,
    max_leg_frac: f64,
}

/// What `pair` makes of a bevel between two support faces.
enum Pair {
    /// The record, and whether the supports are off square.
    Measured(Box<OrientedChamfer>, bool),
    /// A principal run between square supports, left to the axis-letter `chamfers`.
    Letters,
}

/// The reading of a bevel between two support faces, or `None` (`_pair`).
fn pair(
    part: &Part,
    body: &Body<'_, '_>,
    bevel: usize,
    quad: bool,
    left: usize,
    right: usize,
) -> Option<Pair> {
    let (edge1, normal1) = edge_info(part, bevel, left)?;
    let (edge2, normal2) = edge_info(part, bevel, right)?;
    let skew = dot(normal1, normal2).abs();
    if skew > MAX_SUPPORT_SKEW + SMOOTH_ARC_GAP {
        return None;
    }
    let skewed = skew > SMOOTH_ARC_GAP;
    let ends = |e: usize| {
        let mut p = part.edges[e].vertex_points();
        p.sort_by(|a, b| py::tuple_order(a, b));
        p
    };
    let (ends1, ends2) = (ends(edge1), ends(edge2));
    if ends1.len() != 2 || ends2.len() != 2 {
        return None;
    }
    let (span1, span2) = (sub(ends1[1], ends1[0]), sub(ends2[1], ends2[0]));
    if norm(span1).min(norm(span2)) <= COORD_FLOOR {
        return None;
    }
    let run = normalized(span1)?;
    let parallel = dot(run, normalized(span2)?);
    // Lexicographic sorts can oppose parallel runs after round-off under a rigid motion.
    // All endpoint uses below are order-symmetric, so only the direction line matters.
    if parallel.abs() < 1.0 - SMOOTH_ARC_GAP {
        return None;
    }
    // Only a principal run between square supports is left to the axis-letter `chamfers`
    // records: their box legs are right for no other, and their bevel test gives out near 4
    // degrees, so the former 8-degree gate here left tilts between unfound (#664). A principal
    // run between supports off square is measured here, and `chamfers` drops its record of the
    // same bevel (#676).
    if principal_run(run) && !skewed {
        return Some(Pair::Letters);
    }
    if dot(normal1, run).abs() > SMOOTH_ARC_GAP || dot(normal2, run).abs() > SMOOTH_ARC_GAP {
        return None;
    }
    // The two support edges must be opposite, not two sides of one triangular end.
    let closest = ends1
        .iter()
        .flat_map(|a| ends2.iter().map(move |b| norm(sub(*a, *b))))
        .fold(f64::INFINITY, f64::min);
    if closest <= COORD_FLOOR {
        return None;
    }
    let origin = ends1[0];
    let first_span = [0.0, norm(span1)];
    let mut second_span = [
        dot(sub(ends2[0], origin), run),
        dot(sub(ends2[1], origin), run),
    ];
    second_span.sort_by(|a, b| py::order(*a, *b));
    let (common_start, common_end) = (
        first_span[0].max(second_span[0]),
        first_span[1].min(second_span[1]),
    );
    let run_length = common_end - common_start;
    if run_length <= COORD_FLOOR {
        return None;
    }
    // A bevel that is no plain quadrilateral (its ends meet fillets, say) is a strip between
    // its supports only if every other edge lies beyond their common span (#673).
    if !quad {
        let tol = COORD_FLOOR.max(body.stock_size * 1e-6);
        let within = |p: &V3| {
            let t = dot(sub(*p, origin), run);
            t > common_start + tol && t < common_end - tol
        };
        if part
            .face_edges(bevel)
            .into_iter()
            .filter(|&e| e != edge1 && e != edge2)
            .any(|e| {
                let edge = &part.edges[e];
                within(&edge.start) || within(&edge.end) || edge.samples.iter().any(within)
            })
        {
            return None;
        }
    }
    let station = (common_start + common_end) * 0.5;
    let surface_normal = unit_plane_normal(part, bevel)?;
    if dot(surface_normal, normal1).min(dot(surface_normal, normal2)) <= SMOOTH_ARC_GAP {
        // A replacement bevel faces out between its two support normals; an ordinary side
        // wall meeting a top and an end face is not such a bevel.
        return None;
    }
    let at = part.face_centre(bevel)?;
    let cross = add(at, scale(run, station - dot(sub(at, origin), run)));
    let mid = |e: &[V3]| {
        let m = scale(add(e[0], e[1]), 0.5);
        add(m, scale(run, station - dot(sub(m, origin), run)))
    };
    let (mid1, mid2) = (mid(&ends1), mid(&ends2));
    let d = dot(normal1, normal2);
    let denominator = 1.0 - d * d;
    let offset1 = dot(sub(mid1, cross), normal1);
    let offset2 = dot(sub(mid2, cross), normal2);
    let corner = add(
        add(cross, scale(normal1, (offset1 - d * offset2) / denominator)),
        scale(normal2, (offset2 - d * offset1) / denominator),
    );
    let (leg_vec1, leg_vec2) = (sub(mid1, corner), sub(mid2, corner));
    let (leg1, leg2) = (norm(leg_vec1), norm(leg_vec2));
    if leg1.min(leg2) <= COORD_FLOOR || leg1.max(leg2) > body.max_leg_frac * body.stock_size {
        return None;
    }
    // A broad terminal face between two real bevel strips can imitate a bevel; its virtual
    // edge lies outside the solid's box, where a real edge break between square supports
    // cannot. Off square, a real virtual edge stands out by up to its longer leg times the
    // skew (the top edge of a side that leans in, #672).
    let envelope_tol =
        COORD_FLOOR.max(body.stock_size * 1e-6) + if skewed { leg1.max(leg2) * skew } else { 0.0 };
    if (0..3).any(|i| {
        corner[i] < body.bounds.min[i] - envelope_tol
            || corner[i] > body.bounds.max[i] + envelope_tol
    }) {
        return None;
    }
    if dot(normalized(leg_vec1)?, normalized(leg_vec2)?).abs() > MAX_SUPPORT_SKEW + SMOOTH_ARC_GAP {
        return None;
    }
    // The corner-to-face side is removed material, and so must the far side of the virtual
    // edge be (a concave gusset or web fails); just inside the bevel is material, just
    // outside is not.
    let material = |p: V3| material_at(body.classifier, p);
    let toward = scale(sub(cross, corner), INTERIOR_PROBE_FRAC);
    if material(add(corner, toward)) || material(sub(corner, toward)) {
        return None;
    }
    let offset = leg1.min(leg2) * INTERIOR_PROBE_FRAC;
    if !material(sub(cross, scale(surface_normal, offset)))
        || material(add(cross, scale(surface_normal, offset)))
    {
        return None;
    }
    let mut legs = [
        (leg1, normalized(leg_vec1)?, first_span),
        (leg2, normalized(leg_vec2)?, second_span),
    ];
    legs.sort_by(leg_order);
    let span = |s: [f64; 2]| [py::round_to3(s[0] - station), py::round_to3(s[1] - station)];
    let record = OrientedChamfer {
        run: coordinates(run, 6),
        length: py::round_to3(run_length),
        at: Placed::new(at, Grid::CleanDecimals(3)),
        corner: Placed::new(corner, Grid::CleanDecimals(3)),
        leg1: py::round_to3(legs[0].0),
        leg2: py::round_to3(legs[1].0),
        leg1_direction: coordinates(legs[0].1, 6),
        leg2_direction: coordinates(legs[1].1, 6),
        support_spans: [span(legs[0].2), span(legs[1].2)],
        angle: py::round_to(legs[1].0.atan2(legs[0].0).to_degrees(), 2),
        body_key: None, // filled in by `discover`
    };
    Some(Pair::Measured(Box::new(record), skewed))
}

/// Coordinate order is only a presentation tie when every published measurement is equal.
/// The six-decimal comparison bucket must not swap unequal millimetre legs or angles.
fn leg_order(a: &(f64, V3, [f64; 2]), b: &(f64, V3, [f64; 2])) -> std::cmp::Ordering {
    let primary = py::order(-py::round_to(a.0, 6), -py::round_to(b.0, 6));
    if primary.is_ne() {
        return primary;
    }
    let angle = |x: f64, y: f64| py::round_to(y.atan2(x).to_degrees(), 2);
    if py::round_to3(a.0) != py::round_to3(b.0) || angle(a.0, b.0) != angle(b.0, a.0) {
        return py::order(b.0, a.0);
    }
    py::tuple_order(&coordinates(a.1, 6), &coordinates(b.1, 6))
}

internal_entry! {
/// Panics unless `0 < max_leg_frac < 1`.
pub fn discover(
    ctx: &Context<'_>,
    opts: &OrientedChamferOptions,
) -> Vec<Occurrence<OrientedChamfer>> {
    assert!(
        0.0 < opts.max_leg_frac && opts.max_leg_frac < 1.0,
        "max_leg_frac must be between zero and one"
    );
    let part = ctx.part;
    let mut found = Vec::new();
    for (s, solid) in part.solids.iter().enumerate() {
        // A one-body part is probed whole, a compound's body alone.
        let classifier = if part.solids.len() == 1 {
            ctx.classifier()
        } else {
            ctx.solid_classifier(s)
        };
        let bounds = part.solid_bounds(s);
        let body = Body {
            classifier,
            stock_size: bounds.max_extent(),
            bounds,
            max_leg_frac: opts.max_leg_frac,
        };
        let mut faces = solid.faces.clone();
        faces.sort_unstable();
        for bevel in faces {
            // A plain quadrilateral strip, or a planar strip whose ends meet fillets or other
            // faces (`pair` proves those ends lie beyond the supports' common span, #673).
            let quad = linear_quad(part, bevel);
            if !quad
                && !(matches!(part.faces[bevel].surface, Surface::Plane { .. })
                    && part.faces[bevel].loops.len() == 1)
            {
                continue;
            }
            let neighbours: Vec<usize> = part
                .neighbours(bevel)
                .into_iter()
                .filter(|n| solid.faces.contains(n))
                .collect();
            if if quad {
                neighbours.len() != 4
            } else {
                neighbours.len() < 4
            } {
                continue;
            }
            // A triangular blind terminal makes the slant an angled step.
            if neighbours.iter().any(|&n| {
                matches!(part.faces[n].surface, Surface::Plane { .. })
                    && part.outer_edges(n).len() == 3
            }) {
                continue;
            }
            let n = neighbours.len();
            let mut letters = false;
            let mut records = Vec::new();
            for (i, j) in (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))) {
                let supports = [neighbours[i], neighbours[j]];
                match pair(part, &body, bevel, quad, supports[0], supports[1]) {
                    Some(Pair::Measured(record, skewed)) => records.push((record, skewed, supports)),
                    Some(Pair::Letters) => letters = true,
                    None => {}
                }
            }
            // A bevel that also bridges two square supports on a principal run is the
            // axis-letter chamfer of that corner; a support off square beside it (a step cut
            // into one wall) does not take it over.
            if let [(record, skewed, supports)] = &records[..]
                && !(letters && *skewed)
            {
                found.push((s, (**record).clone(), bevel, *skewed, *supports));
            }
        }
    }
    // Off square, a bevel whose run ends in a concave wall is a blind step, not an edge break.
    found.retain(|&(_, _, bevel, skewed, supports)| {
        !skewed
            || part
                .neighbours(bevel)
                .into_iter()
                .filter(|n| !supports.contains(n))
                .all(|n| part.arc(bevel, n) == Some(Arc::Convex))
    });
    keep_square_anchored(part, &mut found);
    // A face between two chamfer strips (a narrow land bevelled on both sides, or the broad
    // side of a box whose edges are all chamfered) reads as a bevel of the strips; inside the
    // part its virtual edge is no longer outside the box. A smaller strip is no support, so
    // such a reading is dropped (#673, #676). Off square, a support no larger is no proof
    // either: two equal facets cutting one corner (a faceted round) each read as a chamfer
    // resting on the other, and neither is.
    let bevels: Vec<usize> = found.iter().map(|f| f.2).collect();
    let area = |f: usize| part.face_mass(f).map_or(f64::NAN, |m| m[0]);
    found.retain(|&(_, _, bevel, skewed, supports)| {
        !supports.iter().any(|&f| {
            bevels.contains(&f)
                && (area(f) < area(bevel) || (skewed && area(f) <= area(bevel) * (1.0 + 1e-9)))
        })
    });
    // Body keys need every solid's exact mass, so they are only computed for parts with records.
    let keys = if found.is_empty() {
        vec![]
    } else {
        ctx.body_keys(true)
    };
    let mut out: Vec<_> = found
        .into_iter()
        .map(|(s, record, bevel, _, _)| Occurrence {
            record: OrientedChamfer {
                body_key: keys[s].clone(),
                ..record
            },
            defining: vec![bevel],
            context: vec![],
        })
        .collect();
    out.sort_by(|a, b| py::tuple_order(&a.record.sort_key(), &b.record.sort_key()));
    out
}
}

/// One reading: its solid, record, bevel, whether its supports are off square, and the supports.
type Reading = (usize, OrientedChamfer, usize, bool, [usize; 2]);

/// A bevel between supports off square is a chamfer only of otherwise rectilinear stock: at
/// least one support's far corner must be square, as #301 asks of large chamfers in `chamfers`.
/// Every corner of a polygonal section is like the one its flat sits at, so a flat fails. The
/// far corner may be a square plane, a blend, an accepted chamfer, or a narrow strip breaking a
/// square corner (#672). Square readings are the seeds; repeat until nothing changes, so a chain
/// of readings off square never anchors itself.
fn keep_square_anchored(part: &Part, found: &mut Vec<Reading>) {
    let square = |a: usize, b: usize| match (unit_plane_normal(part, a), unit_plane_normal(part, b))
    {
        (Some(a), Some(b)) => dot(a, b).abs() <= SQUARE_COS,
        _ => false,
    };
    let plane = |f: usize| matches!(part.faces[f].surface, Surface::Plane { .. });
    let convex = |a: usize, b: usize| part.arc(a, b) == Some(Arc::Convex);
    let far = |face: usize, near: usize, run: V3| {
        let mut out = run_parallel_neighbours(part, face, run);
        out.retain(|&f| f != near);
        out
    };
    let width = |f: usize, run: V3| {
        unit_plane_normal(part, f).map(|n| {
            let (lo, hi) = part.extent_along(&[f], cross(run, n));
            hi - lo
        })
    };
    let mut anchored: Vec<bool> = found.iter().map(|f| !f.3).collect();
    loop {
        let accepted: Vec<usize> = found
            .iter()
            .zip(&anchored)
            .filter(|(_, a)| **a)
            .map(|(f, _)| f.2)
            .collect();
        let mut changed = false;
        for (i, (_, record, bevel, _, supports)) in found.iter().enumerate() {
            if anchored[i] {
                continue;
            }
            let run = record.run;
            anchored[i] = supports.iter().any(|&w| {
                far(w, *bevel, run).into_iter().any(|f| {
                    (plane(f) && convex(w, f) && square(w, f))
                        || (!plane(f) && part.arc(w, f) == Some(Arc::Smooth))
                        || accepted.contains(&f)
                        // A narrow strip breaking a square corner beyond the support.
                        || (plane(f)
                            && convex(w, f)
                            && matches!((width(f, run), width(w, run)),
                                (Some(a), Some(b)) if a <= POLYGON_SIDE_SHARE * b)
                            && far(f, w, run)
                                .into_iter()
                                .any(|g| plane(g) && convex(f, g) && square(w, g)))
                })
            });
            changed |= anchored[i];
        }
        if !changed {
            break;
        }
    }
    let mut keep = anchored.into_iter();
    found.retain(|_| keep.next().unwrap_or(false));
}

#[cfg(test)]
mod leg_tie_tests {
    use super::*;
    #[test]
    fn serialized_direction_ties_cannot_swap_unequal_published_legs_under_motion() {
        for angle in [0_f64, 30., 90., 180.] {
            let (s, c) = angle.to_radians().sin_cos();
            let mut legs = [
                (0.7474998, [c, s, 0.], [0., 3.]),
                (0.7475002, [-s, c, 0.], [0., 3.]),
            ];
            assert_eq!(py::round_to(legs[0].0, 6), py::round_to(legs[1].0, 6));
            legs.sort_by(leg_order);
            assert_eq!(
                (py::round_to3(legs[0].0), py::round_to3(legs[1].0)),
                (0.748, 0.747)
            );
            legs.reverse();
            legs.sort_by(leg_order);
            assert_eq!(legs[0].0, 0.7475002);
        }
    }
}
