//! Oriented-chamfer recognition (`quiddity.oriented_chamfers`): an external planar bevel on a
//! straight convex edge oblique to the principal frame. Its two planar supports meet at a
//! virtual edge; the legs are measured along the supports.

use serde::{Deserialize, Serialize};

use super::Context;
use super::body::BodyKey;
use super::evidence::{self, EvidenceError, Occurrence};
use super::placed::{Grid, Placed};
use super::planes::{coordinates, linear_quad, normalized, unit_plane_normal};
use super::policy::{AXIS_ALIGNED_COS, INTERIOR_PROBE_FRAC};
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

/// The run the probes and limits of one solid share.
struct Body<'c, 'a> {
    classifier: &'c Classifier<'a>,
    stock_size: f64,
    bounds: Bounds,
    max_leg_frac: f64,
}

/// The record for a bevel between two support faces, given each one's `edge_info`, or `None`
/// (`_pair`).
fn pair(
    part: &Part,
    body: &Body<'_, '_>,
    bevel: usize,
    quad: bool,
    mut supports: [(usize, V3); 2],
) -> Option<OrientedChamfer> {
    // Keep the projection origin and the order of the corner calculation fixed too.
    supports.sort_by(|a, b| py::tuple_order(&a.1, &b.1));
    let [(edge1, normal1), (edge2, normal2)] = supports;
    if dot(normal1, normal2).abs() > SMOOTH_ARC_GAP {
        return None;
    }
    // The planes define the run. Either edge can carry endpoint noise (#829).
    let mut run = normalized(cross(normal1, normal2))?;
    if run
        .iter()
        .find(|c| c.abs() > COORD_FLOOR)
        .is_some_and(|&c| c < 0.)
    {
        run = scale(run, -1.);
    }
    let ends = |e: usize| {
        let edge = &part.edges[e];
        let span = sub(edge.end, edge.start);
        if edge.is_closed()
            || norm(span) <= COORD_FLOOR
            || dot(run, normalized(span)?).abs() < 1.0 - SMOOTH_ARC_GAP
        {
            return None;
        }
        Some(([edge.start, edge.end], normalized(span)?))
    };
    let ((ends1, dir1), (ends2, dir2)) = (ends(edge1)?, ends(edge2)?);
    // One support edge along both planes is enough: the other may carry endpoint noise, and
    // which of them the loop reaches first must not matter (#829). Only a principal run is left
    // to the axis-letter `chamfers` records: their box legs are right for no other, and their
    // bevel test gives out near 4 degrees, so the former 8-degree gate here left tilts between
    // unfound (#664).
    if ![dir1, dir2].iter().any(|&d| {
        !principal_run(d)
            && dot(normal1, d).abs() <= SMOOTH_ARC_GAP
            && dot(normal2, d).abs() <= SMOOTH_ARC_GAP
    }) {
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
    let project = |ends: [V3; 2]| {
        let mut span = ends.map(|p| dot(sub(p, origin), run));
        span.sort_by(|a, b| py::order(*a, *b));
        span
    };
    let (first_span, second_span) = (project(ends1), project(ends2));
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
    // edge lies outside the solid's box, where a real edge break cannot.
    let envelope_tol = COORD_FLOOR.max(body.stock_size * 1e-6);
    if (0..3).any(|i| {
        corner[i] < body.bounds.min[i] - envelope_tol
            || corner[i] > body.bounds.max[i] + envelope_tol
    }) {
        return None;
    }
    if dot(normalized(leg_vec1)?, normalized(leg_vec2)?).abs() > SMOOTH_ARC_GAP {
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
    Some(OrientedChamfer {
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
    })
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

/// A reading before its body key is known: solid, record, bevel, whether that is a plain
/// quadrilateral, and its two supports.
type Found = (usize, OrientedChamfer, usize, bool, [usize; 2]);

/// The cut corner of a plate whose rims are broken lies between its two side walls along the
/// plate's axis, which is for `chamfers`, and between the two edge breaks across it. Those breaks
/// are chamfers of the cut itself and square to each other, so they read as its supports, with
/// legs of the cut's height instead of its width. Where `chamfers` has the reading the other way,
/// between walls on principal planes, that one stands. Off those planes its box legs are wrong
/// too, and nothing changes.
fn drop_readings_across_cut_corners(ctx: &Context<'_>, found: &mut Vec<Found>) {
    let part = ctx.part;
    // The face's width across the reading's run.
    let widths: Vec<f64> = found
        .iter()
        .map(|(_, record, bevel, ..)| {
            unit_plane_normal(part, *bevel).map_or(f64::NAN, |normal| {
                let (lo, hi) = part.extent_along(&[*bevel], cross(record.run, normal));
                hi - lo
            })
        })
        .collect();
    // A support that is a narrower chamfer resting on this very face.
    let edge_break = |support: usize, bevel: usize, width: f64| {
        found
            .iter()
            .zip(&widths)
            .any(|(f, &w)| f.2 == support && f.4.contains(&bevel) && w < width - COORD_FLOOR)
    };
    let across: Vec<bool> = found
        .iter()
        .zip(&widths)
        .map(|(f, &width)| f.4.iter().all(|&s| edge_break(s, f.2, width)))
        .collect();
    if !across.contains(&true) {
        return;
    }
    let plain = super::chamfers::exact_planar_runs(ctx);
    let mut across = across.into_iter();
    found.retain(|(_, record, bevel, ..)| {
        // The two runs are square to each other, to the angle an axis letter allows.
        let square = (1. - AXIS_ALIGNED_COS * AXIS_ALIGNED_COS).sqrt();
        !(across.next() == Some(true)
            && plain
                .iter()
                .any(|&(face, axis)| face == *bevel && record.run[axis].abs() <= square))
    });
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
            // Once per neighbour, not per pair: a many-sided end face has N(N-1)/2 pairs (#706).
            let infos: Vec<_> = neighbours
                .iter()
                .map(|&n| edge_info(part, bevel, n))
                .collect();
            let n = neighbours.len();
            let records: Vec<_> = (0..n)
                .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
                .filter_map(|(i, j)| {
                    let (Some(left), Some(right)) = (infos[i], infos[j]) else {
                        return None;
                    };
                    let supports = [neighbours[i], neighbours[j]];
                    pair(part, &body, bevel, quad, [left, right]).map(|record| (record, supports))
                })
                .collect();
            if let [(record, supports)] = &records[..] {
                found.push((s, record.clone(), bevel, quad, *supports));
            }
        }
    }
    // A face between two chamfer strips (a narrow land bevelled on both sides) reads as a bevel
    // of the strips; inside the part its virtual edge is no longer outside the box. A smaller
    // strip is no support, so such a reading is dropped (#673; plain quadrilaterals are
    // unchanged).
    let bevels: Vec<usize> = found.iter().map(|f| f.2).collect();
    let area = |f: usize| part.face_mass(f).map_or(f64::NAN, |m| m[0]);
    found.retain(|&(_, _, bevel, quad, supports)| {
        quad || !supports
            .iter()
            .any(|&f| bevels.contains(&f) && area(f) < area(bevel))
    });
    drop_readings_across_cut_corners(ctx, &mut found);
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

#[cfg(test)]
mod loop_start_tests {
    use super::*;
    use crate::features::support_patches::ruled_prism;

    // Extrude a square with a 1 mm corner clipped off along (0, 0.6, 0.8).
    // Move one spring edge's ends oppositely within its support plane. On the
    // x leg this also makes lexicographic endpoint order oppose the run.
    fn chamfers(leg: usize, slope: f64, start: usize, end: f64) -> Vec<OrientedChamfer> {
        let section = |t: f64, slope: f64| {
            let mut legs = [1., 1.];
            legs[leg] -= t * slope;
            [(legs[0], 0.), (6., 0.), (6., 6.), (0., 6.), (0., legs[1])]
                .map(|(x, y)| [x, 0.8 * y + 0.6 * t, -0.6 * y + 0.8 * t])
        };
        // STEP supplies the planes separately. Keep the exact 45° plane instead
        // of fitting a different bevel to each set of noisy vertices.
        let prism = |s| ruled_prism(&section(-end, s), &section(end, s)).unwrap();
        let mut faces = prism(0.).faces;
        let noisy = prism(slope);
        // The last side joins the last and first vertices of the section.
        faces.last_mut().unwrap().loops[0].edges.rotate_left(start);
        let part = Part::new(faces, noisy.edges, noisy.solids);
        assert!(part.solid_is_valid(0));
        recognise_oriented_chamfers(&part, &OrientedChamferOptions::default())
    }

    #[test]
    fn noisy_support_keeps_the_same_tilted_chamfer_from_every_start() {
        let mut expected = None;
        for leg in 0..2 {
            for start in 0..4 {
                for end in [-1.5, 1.5] {
                    let found = chamfers(leg, 3e-9, start, end);
                    assert_eq!(found.len(), 1, "leg {leg}, start {start}, end {end}");
                    let record = &found[0];
                    assert_eq!(record.run, [0., 0.6, 0.8]);
                    assert_eq!((record.length, record.angle), (3., 45.));
                    assert_eq!(record.support_spans, [[-1.5, 1.5]; 2]);
                    assert_eq!(
                        record,
                        expected.get_or_insert_with(|| record.clone()),
                        "leg {leg}, start {start}, end {end}"
                    );
                }
            }
        }
    }

    /// An edge 3e-5 rad off would show in the published direction if the edge supplied it.
    #[test]
    fn the_direction_comes_from_the_support_planes_not_from_an_edge() {
        for leg in 0..2 {
            for start in 0..4 {
                for end in [-1.5, 1.5] {
                    let found = chamfers(leg, 3e-5, start, end);
                    assert_eq!(found.len(), 1, "leg {leg}, start {start}, end {end}");
                    assert_eq!(found[0].run, [0., 0.6, 0.8], "leg {leg}, start {start}");
                }
            }
        }
    }

    #[test]
    fn skew_support_refuses_the_tilted_chamfer_from_every_start() {
        for leg in 0..2 {
            for start in 0..4 {
                for end in [-1.5, 1.5] {
                    assert!(
                        chamfers(leg, 1e-3, start, end).is_empty(),
                        "leg {leg}, start {start}, end {end}"
                    );
                }
            }
        }
    }

    /// Either edge may prove the run; with both off by more than the limit, nothing does.
    #[test]
    fn two_noisy_support_edges_still_refuse_the_chamfer_from_every_start() {
        let section = |t: f64, slope: f64| {
            [
                (1. - t * slope, 0.),
                (6., 0.),
                (6., 6.),
                (0., 6.),
                (0., 1. - t * slope),
            ]
            .map(|(x, y)| [x, 0.8 * y + 0.6 * t, -0.6 * y + 0.8 * t])
        };
        let prism = |s| ruled_prism(&section(-1.5, s), &section(1.5, s)).unwrap();
        for (slope, count) in [(0., 1), (3e-9, 0)] {
            for start in 0..4 {
                let noisy = prism(slope);
                let mut faces = prism(0.).faces;
                faces.last_mut().unwrap().loops[0].edges.rotate_left(start);
                let part = Part::new(faces, noisy.edges, noisy.solids);
                let found = recognise_oriented_chamfers(&part, &OrientedChamferOptions::default());
                assert_eq!(found.len(), count, "slope {slope}, start {start}");
            }
        }
    }

    /// The run's sign must not hang on a first component that is only round-off.
    #[test]
    fn a_roundoff_component_does_not_choose_the_direction() {
        for mirror in [1., -1.] {
            let section = |t: f64, slope: f64| {
                [(1., 0.), (6., 0.), (6., 6.), (0., 6.), (0., 1. - t * slope)]
                    .map(|(x, y)| [x, 0.8 * y + 0.6 * t, mirror * (0.8 * t - 0.6 * y)])
            };
            let prism = |s| ruled_prism(&section(-1.5, s), &section(1.5, s)).unwrap();
            let (exact, noisy) = (prism(0.), prism(3e-9));
            for eps in [-1e-16, 0., 1e-16] {
                for start in 0..4 {
                    let mut faces = exact.faces.clone();
                    // Tip the x = 0 plane so the run's first component is eps.
                    let wall = faces
                        .iter_mut()
                        .find(
                            |f| matches!(f.surface, Surface::Plane { frame } if frame.z[0] < -0.9),
                        )
                        .unwrap();
                    let Surface::Plane { frame } = &mut wall.surface else {
                        unreachable!()
                    };
                    frame.z = [-1., 0.6 * eps, mirror * 0.8 * eps];
                    frame.y = cross(frame.z, frame.x);
                    let bevel = faces
                        .iter_mut()
                        .find(|f| {
                            matches!(f.surface, Surface::Plane { frame }
                                if frame.z[0] < -0.5 && frame.z[0] > -0.9)
                        })
                        .unwrap();
                    bevel.loops[0].edges.rotate_left(start);
                    let part = Part::new(faces, noisy.edges.clone(), noisy.solids.clone());
                    let found =
                        recognise_oriented_chamfers(&part, &OrientedChamferOptions::default());
                    assert_eq!(found.len(), 1, "mirror {mirror}, eps {eps}, start {start}");
                    assert_eq!(found[0].run, [0., 0.6, mirror * 0.8], "eps {eps}");
                }
            }
        }
    }

    /// One support split into two coplanar faces gives the bevel two support pairs. That is
    /// refused without noise, so noise on an edge must not let some starts report it.
    #[test]
    fn a_bevel_with_a_split_support_is_refused_from_every_start() {
        use crate::features::support_patches::polygon_part;
        let build = |slope: f64| {
            let at = |x: f64, y: f64, t: f64| [x, 0.8 * y + 0.6 * t, 0.8 * t - 0.6 * y];
            let mut points = Vec::new();
            for t in [0., 4.] {
                let y = 1. - t * slope;
                points.extend(
                    [(1., 0.), (6., 0.), (6., 6.), (0., 6.), (0., y)].map(|(x, y)| at(x, y, t)),
                );
            }
            // The y = 0 support is split halfway along the run.
            points.extend([at(1., 0., 2.), at(6., 0., 2.)]);
            let faces = [
                vec![4, 3, 2, 1, 0],
                vec![5, 6, 7, 8, 9],
                vec![0, 1, 11, 10],
                vec![10, 11, 6, 5],
                vec![1, 2, 7, 6, 11],
                vec![2, 3, 8, 7],
                vec![3, 4, 9, 8],
                vec![4, 0, 10, 5, 9],
            ];
            polygon_part(&points, &faces, true).unwrap()
        };
        for slope in [0., 3e-9] {
            let noisy = build(slope);
            for start in 0..5 {
                let mut faces = build(0.).faces;
                faces.last_mut().unwrap().loops[0].edges.rotate_left(start);
                let part = Part::new(faces, noisy.edges.clone(), noisy.solids.clone());
                assert!(part.solid_is_valid(0));
                let found = recognise_oriented_chamfers(&part, &OrientedChamferOptions::default());
                assert!(found.is_empty(), "slope {slope}, start {start}: {found:?}");
            }
        }
    }
}
