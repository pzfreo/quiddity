//! Oriented-chamfer recognition (`quiddity.oriented_chamfers`): an external planar bevel on a
//! straight convex edge oblique to the principal frame. Its two planar supports meet at a
//! virtual edge; the legs are measured along the supports.

use serde::{Deserialize, Serialize};
use std::cell::LazyCell;
use std::collections::BTreeSet;

use super::Context;
use super::body::BodyKey;
use super::evidence::{self, EvidenceError, Occurrence};
use super::placed::{Grid, Placed};
use super::planes::{coordinates, linear_quad, normalized, unit_plane_normal};
use super::policy::{INTERIOR_PROBE_FRAC, smooth_arc_chord};
use crate::kernel::brep::{Arc, Part};
use crate::kernel::classify::{Classifier, material_at};
use crate::kernel::geom::{
    Bounds, COORD_FLOOR, Curve, SMOOTH_ARC_GAP, Surface, V3, add, cross, dominant_axis, dot, norm,
    scale, sub,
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

/// One support can meet a bevel in several straight pieces separated by slots.
struct Support {
    face: usize,
    edge: usize,
    normal: V3,
    split: Option<Box<Split>>,
}

struct Split {
    ends: [V3; 2],
    // The boundary from the first contact to the last, including the slot walls.
    boundary: Vec<usize>,
    pieces: Vec<(usize, usize)>,
}

impl Support {
    fn covers(&self, edge: usize) -> bool {
        self.edge == edge
            || self
                .split
                .as_ref()
                .is_some_and(|s| s.boundary.contains(&edge))
    }

    fn contacts(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        std::iter::once((self.face, self.edge))
            .chain(self.split.iter().flat_map(|s| s.pieces.iter().copied()))
    }
}

/// Walk in the bevel's boundary direction. A slot departs into the stock,
/// then returns to the very same support plane and contact line. Only the
/// path *between* proved contacts can be exempt from the strip test (#673).
fn interrupted_side(
    part: &Part,
    bevel: usize,
    first: &Support,
    supports: &[Support],
) -> Option<Split> {
    let wire = &part.faces[bevel].loops[0].edges;
    let start = wire.iter().position(|&(e, _)| e == first.edge)?;
    let walk = |(e, forward): (usize, bool)| {
        let edge = &part.edges[e];
        if forward {
            [edge.start, edge.end]
        } else {
            [edge.end, edge.start]
        }
    };
    let [origin, end] = walk(wire[start]);
    if norm(sub(end, origin)) <= COORD_FLOOR {
        return None;
    }
    let axis = normalized(sub(end, origin))?;
    let Surface::Plane { frame } = &part.faces[first.face].surface else {
        return None;
    };
    let mut last = 0;
    let mut pieces = vec![];
    for step in 1..wire.len() {
        let entry = wire[(start + step) % wire.len()];
        let [a, b] = walk(entry);
        let edge = &part.edges[entry.0];
        // Do not walk round the end, bridge a protrusion, or swallow a
        // second strip whose boundary turns back along the run.
        let along = dot(sub(b, a), axis);
        if along < -COORD_FLOOR
            || [a, b].iter().chain(&edge.samples).any(|&p| {
                dot(sub(p, origin), first.normal) > COORD_FLOOR
                    || dot(sub(p, a), axis) < -COORD_FLOOR
                    || dot(sub(p, b), axis) > COORD_FLOOR
            })
        {
            break;
        }
        if [a, b]
            .iter()
            .any(|&p| norm(cross(sub(p, origin), axis)) > COORD_FLOOR)
        {
            continue;
        }
        let Some(next) = supports.iter().find(|s| s.edge == entry.0) else {
            break;
        };
        let Surface::Plane { frame: other } = &part.faces[next.face].surface else {
            break;
        };
        let delta = sub(other.origin, frame.origin);
        if along <= COORD_FLOOR
            || dot(axis, normalized(sub(b, a))?) < 1. - SMOOTH_ARC_GAP
            || dot(first.normal, next.normal) < 1. - SMOOTH_ARC_GAP
            || dot(delta, first.normal)
                .abs()
                .max(dot(delta, next.normal).abs())
                > COORD_FLOOR
        {
            break;
        }
        pieces.push((next.face, next.edge));
        last = step;
    }
    if last == 0 {
        return None;
    }
    Some(Split {
        ends: [origin, walk(wire[(start + last) % wire.len()])[1]],
        boundary: (0..=last)
            .map(|i| wire[(start + i) % wire.len()].0)
            .collect(),
        pieces,
    })
}

fn join_supports(part: &Part, bevel: usize, supports: &mut Vec<Support>) {
    // Build all spans before removing their interiors, including any
    // shorter readings on the slot floors. The loop start cannot choose a span.
    let mut covered = BTreeSet::new();
    for i in 0..supports.len() {
        if let Some(split) = interrupted_side(part, bevel, &supports[i], supports) {
            covered.extend(split.boundary[1..].iter().copied());
            supports[i].split = Some(Box::new(split));
        }
    }
    supports.retain(|s| !covered.contains(&s.edge));
}

/// The one straight edge a convex planar neighbour shares with the bevel, and the neighbour's
/// normal (`_edge_info`).
fn edge_info(part: &Part, bevel: usize, neighbour: usize) -> Option<Support> {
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
    Some(Support {
        face: neighbour,
        edge,
        normal: unit_plane_normal(part, neighbour)?,
        split: None,
    })
}

/// Sine of the angle between a unit run and the closest principal axis.
fn principal_sine(mut run: V3) -> f64 {
    run[dominant_axis(run.map(f64::abs))] = 0.;
    norm(run)
}

/// Parallel to a principal axis to the tolerance used by `chamfers` (#664).
fn principal_run(run: V3) -> bool {
    principal_sine(run) <= 1e-6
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
    mut supports: [&Support; 2],
) -> Option<(OrientedChamfer, bool)> {
    // Sorting only fixes the rounding order of the projections and corner calculation.
    supports.sort_by(|a, b| py::tuple_order(&a.normal, &b.normal));
    let [normal1, normal2] = supports.map(|s| s.normal);
    let d = dot(normal1, normal2);
    // The leg-square check below also implies this angle: each leg is
    // perpendicular to its support normal in the same cross section.
    // Reject here first so a degenerate pair never defines a run.
    if d.abs() > smooth_arc_chord() {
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
    let ends = |support: &Support| {
        let edge = &part.edges[support.edge];
        let points = support
            .split
            .as_ref()
            .map_or([edge.start, edge.end], |s| s.ends);
        let span = sub(points[1], points[0]);
        if edge.is_closed() || norm(span) <= COORD_FLOOR {
            return None;
        }
        let direction = normalized(span)?;
        if dot(run, direction).abs() < 1.0 - SMOOTH_ARC_GAP {
            return None;
        }
        Some((points, direction))
    };
    let ((ends1, dir1), (ends2, dir2)) = (ends(supports[0])?, ends(supports[1])?);
    // Near an axis require one edge to prove the tilt on both planes (#834).
    // Widening that test can turn the walls of an upright post into bevels.
    // A joined support has no single edge proving the whole span.
    let split = supports.iter().any(|s| s.split.is_some());
    let strict_any = !split
        && d.abs() <= SMOOTH_ARC_GAP
        && [dir1, dir2].iter().any(|&dir| {
            !principal_run(dir)
                && dot(normal1, dir).abs() <= SMOOTH_ARC_GAP
                && dot(normal2, dir).abs() <= SMOOTH_ARC_GAP
        });
    let near_axis = principal_sine(run) <= smooth_arc_chord();
    if near_axis && !strict_any {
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
            .filter(|&e| !supports.iter().any(|s| s.covers(e)))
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
    // The support angle normally implies this. Guard against numerical error in the corner.
    let leg_gap = dot(normalized(leg_vec1)?, normalized(leg_vec2)?).abs();
    if leg_gap > smooth_arc_chord() || (near_axis && leg_gap > SMOOTH_ARC_GAP) {
        return None;
    }
    // The common midpoint can lie in a slot. Probe the longest intact
    // section, but publish the corner and spans at the whole strip's midpoint.
    let (probe_corner, probe) = if split {
        let spans = supports.map(|s| {
            s.contacts()
                .map(|(_, e)| {
                    let edge = &part.edges[e];
                    project([edge.start, edge.end])
                })
                .collect::<Vec<_>>()
        });
        let (mut length, mut centre) = (0., 0.);
        for a in &spans[0] {
            for b in &spans[1] {
                let lo = a[0].max(b[0]);
                let hi = a[1].min(b[1]);
                if hi - lo > length {
                    length = hi - lo;
                    centre = (lo + hi) * 0.5;
                }
            }
        }
        if length <= COORD_FLOOR {
            return None;
        }
        let shift = scale(run, centre - station);
        (add(corner, shift), add(scale(add(mid1, mid2), 0.5), shift))
    } else {
        (corner, cross)
    };
    // The corner-to-face side is removed material, and so must the far side of the virtual
    // edge be (a concave gusset or web fails); just inside the bevel is material, just
    // outside is not.
    let material = |p: V3| material_at(body.classifier, p);
    let toward = scale(sub(probe, probe_corner), INTERIOR_PROBE_FRAC);
    if material(add(probe_corner, toward)) || material(sub(probe_corner, toward)) {
        return None;
    }
    let offset = leg1.min(leg2) * INTERIOR_PROBE_FRAC;
    if !material(sub(probe, scale(surface_normal, offset)))
        || material(add(probe, scale(surface_normal, offset)))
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
        angle: leg_angle(&legs[0], &legs[1]),
        body_key: None, // filled in by `discover`
    };
    Some((record, strict_any && leg_gap <= SMOOTH_ARC_GAP))
}

type Leg = (f64, V3, [f64; 2]);

/// Angle at the end of the first leg, measured on the actual supports.
/// Even a small departure from square can change the rounded angle.
fn leg_angle(a: &Leg, b: &Leg) -> f64 {
    if dot(a.1, b.1).abs() <= SMOOTH_ARC_GAP {
        return py::round_to(b.0.atan2(a.0).to_degrees(), 2);
    }
    let opposite = b.0 * norm(cross(a.1, b.1));
    let adjacent = a.0 - b.0 * dot(a.1, b.1);
    py::round_to(opposite.atan2(adjacent).to_degrees(), 2)
}

/// Coordinate order is only a presentation tie when every published measurement is equal.
/// The six-decimal comparison bucket must not swap unequal millimetre legs or angles.
fn leg_order(a: &Leg, b: &Leg) -> std::cmp::Ordering {
    let primary = py::order(-py::round_to(a.0, 6), -py::round_to(b.0, 6));
    if primary.is_ne() {
        return primary;
    }
    if py::round_to3(a.0) != py::round_to3(b.0) || leg_angle(a, b) != leg_angle(b, a) {
        return py::order(b.0, a.0);
    }
    py::tuple_order(&coordinates(a.1, 6), &coordinates(b.1, 6))
}

struct Candidate {
    solid: usize,
    record: OrientedChamfer,
    face: usize,
    supports: [Vec<usize>; 2],
    quad: bool,
    strict: bool,
}

/// Classify all unambiguous strips before any land can be discarded.
fn candidates(ctx: &Context<'_>, opts: &OrientedChamferOptions) -> Vec<Candidate> {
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
            let mut infos: Vec<_> = neighbours
                .iter()
                .filter_map(|&n| edge_info(part, bevel, n))
                .collect();
            if !quad {
                join_supports(part, bevel, &mut infos);
            }
            let n = infos.len();
            let mut records = (0..n)
                .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
                .filter_map(|(i, j)| {
                    let supports = [&infos[i], &infos[j]];
                    pair(part, &body, bevel, quad, supports).map(|(record, strict)| Candidate {
                        solid: s,
                        record,
                        face: bevel,
                        supports: supports.map(|s| s.contacts().map(|(f, _)| f).collect()),
                        quad,
                        strict,
                    })
                });
            if let Some(candidate) = records.next()
                && records.next().is_none()
            {
                found.push(candidate);
            }
        }
    }
    found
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
    let mut found = candidates(ctx, opts);
    // Area alone cannot distinguish a real bevel beside a smaller one
    // from a post's side wall between two corner bevels (#672).
    // Decide from the complete set, before dropping any of its members.
    // Keep the existing non-quad proof (#673) for strict readings. Only
    // newly admitted readings also have to rule out equal polygon flats
    // and lands between axis-letter chamfers, even for plain quads.
    let bevels: BTreeSet<_> = found.iter().map(|c| c.face).collect();
    // An adjacent strip may be reported only by the axis-letter detector.
    let planar = LazyCell::new(|| {
        super::chamfers::planar_records(ctx, &Default::default())
            .into_iter()
            .map(|o| o.defining[0])
            .collect::<BTreeSet<_>>()
    });
    let area = |f: usize| part.face_mass(f).map_or(f64::NAN, |m| m[0]);
    found.retain(|c| {
        !c.supports.iter().any(|support| {
            if c.strict {
                let support = support[0];
                !c.quad && bevels.contains(&support) && area(support) < area(c.face)
            } else {
                support
                    .iter()
                    .any(|&face| bevels.contains(&face) || planar.contains(&face))
                    && support.iter().copied().map(area).sum::<f64>() <= area(c.face) * (1. + 1e-3)
            }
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
        .map(|c| Occurrence {
            record: OrientedChamfer {
                body_key: keys[c.solid].clone(),
                ..c.record
            },
            defining: vec![c.face],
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

    /// Both errors defeat the strict proof (#834). Away from the axes
    /// the wider proof still recovers the whole strip (#829).
    #[test]
    fn two_noisy_support_edges_require_the_wider_chamfer_test_from_every_start() {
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
                let opts = OrientedChamferOptions::default();
                let strict = candidates(&Context::new(&part), &opts)
                    .into_iter()
                    .filter(|c| c.strict)
                    .count();
                assert_eq!(strict, count, "slope {slope}, start {start}");
                let found = recognise_oriented_chamfers(&part, &opts);
                assert_eq!(found.len(), 1, "slope {slope}, start {start}");
                let record = &found[0];
                assert_eq!(record.run, [0., 0.6, 0.8]);
                assert_eq!(
                    (record.length, record.leg1, record.leg2, record.angle),
                    (3., 1., 1., 45.)
                );
                assert_eq!(record.support_spans, [[-1.5, 1.5]; 2]);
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

    #[test]
    fn a_bevel_with_a_split_support_has_its_full_length_from_every_start() {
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
                assert_eq!(found.len(), 1, "slope {slope}, start {start}: {found:?}");
                let record = &found[0];
                assert_eq!(record.run, [0., 0.6, 0.8]);
                assert_eq!(
                    (record.length, record.leg1, record.leg2, record.angle),
                    (4., 1., 1., 45.)
                );
                assert_eq!(record.support_spans, [[-2., 2.]; 2]);
            }
        }
    }

    fn tilted_bevel(error: f64, start: usize) -> Vec<OrientedChamfer> {
        // The angle between the two legs is pi/2 + error. Use unequal legs
        // near an angle rounding boundary to check the actual support angle.
        let (s, c) = error.sin_cos();
        let section = |t: f64| {
            [(1., 0.), (6., 0.), (6., 6.), (0., 6.), (0., 0.57747)]
                .map(|(x, y)| [x - s * y, 0.8 * c * y + 0.6 * t, -0.6 * c * y + 0.8 * t])
        };
        let prism = ruled_prism(&section(-1.5), &section(1.5)).unwrap();
        let mut faces = prism.faces;
        faces.last_mut().unwrap().loops[0].edges.rotate_left(start);
        let part = Part::new(faces, prism.edges, prism.solids);
        assert!(part.solid_is_valid(0));
        recognise_oriented_chamfers(&part, &OrientedChamferOptions::default())
    }

    #[test]
    fn tilted_chamfer_support_angles() {
        for (error, angle) in [(3e-9, 30.01), (3e-5, 30.)] {
            let found = [0, 1, 2, 3].map(|start| tilted_bevel(error, start));
            assert_eq!(found.each_ref().map(Vec::len), [1; 4], "error {error}");
            for records in &found {
                assert_eq!(records, &found[0]);
                let r = &records[0];
                assert_eq!((r.leg1, r.leg2, r.angle), (1., 0.577, angle));
                assert_eq!(*r.at, [0.5, 0.231, -0.173]);
                assert_eq!(*r.corner, [0.; 3]);
                assert_eq!(r.run, [0., 0.6, 0.8]);
                assert_eq!(r.length, 3.);
            }
        }
    }

    #[test]
    fn tilted_chamfer_rejects_non_square_supports() {
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_6};
        for error in [6e-5, FRAC_PI_6, FRAC_PI_2 - 1e-7] {
            for start in 0..4 {
                assert!(
                    tilted_bevel(error, start).is_empty(),
                    "error {error}, start {start}"
                );
            }
        }
    }

    #[test]
    fn tilted_chamfer_edge_angle_limit() {
        for leg in 0..2 {
            for start in 0..4 {
                assert_eq!(chamfers(leg, 3e-5, start, 1.5).len(), 1);
                assert!(chamfers(leg, 6e-5, start, 1.5).is_empty());
            }
        }
    }

    // The y=6 wall stays upright. Give the two bevel edges independent
    // endpoint errors in their own supports, leaving the supplied planes fixed.
    fn near_axis_bevel(tilt: f64, noise: [f64; 2]) -> Part {
        let section = |z: f64, [dx, dy]: [f64; 2]| {
            let y = z * tilt;
            [
                [1. + dx * z, y, z],
                [6., y, z],
                [6., 6., z],
                [0., 6., z],
                [0., 1. + y + dy * z, z],
            ]
        };
        let prism = |n| ruled_prism(&section(-1.5, n), &section(1.5, n)).unwrap();
        let measured = prism(noise);
        Part::new(prism([0.; 2]).faces, measured.edges, measured.solids)
    }

    fn published_chamfers(prism: &Part) -> [serde_json::Value; 4] {
        [0, 1, 2, 3].map(|start| {
            let mut faces = prism.faces.clone();
            faces.last_mut().unwrap().loops[0].edges.rotate_left(start);
            let part = Part::new(faces, prism.edges.clone(), prism.solids.clone());
            assert!(part.solid_is_valid(0));
            let (_, mut records) = crate::correspondence::recognise(&part)
                .features
                .families()
                .into_iter()
                .find(|(family, _)| family == "chamfers")
                .unwrap();
            assert_eq!(records.len(), 1, "start={start}");
            records.pop().unwrap()
        })
    }

    fn check_axis(prism: &Part, axis: serde_json::Value) {
        let records = published_chamfers(prism);
        for record in &records {
            assert_eq!(record["axis"], axis);
            assert_eq!(record, &records[0]);
        }
    }

    #[test]
    fn a_tilt_in_one_support_plane_keeps_the_chamfer_axis_letter() {
        for tilt in [5e-7, 3e-6, 3e-5, 6e-5] {
            let mut prism = near_axis_bevel(0., [0.; 2]);
            // Tilt the y=0 support only. Both edges still run along Z.
            let Surface::Plane { frame } = &mut prism.faces[5].surface else {
                unreachable!()
            };
            frame.z = normalized([0., -1., tilt]).unwrap();
            frame.y = cross(frame.z, frame.x);
            check_axis(&prism, "z".into());
        }
    }

    #[test]
    fn consistent_near_axis_chamfer_keeps_its_vector() {
        use crate::kernel::geom::unit;
        // The inferred frames map the two runs back with opposite signs.
        for (tilt, sign) in [(3e-6, -1.), (3e-5, 1.)] {
            let axis = unit([0., sign * tilt, sign]).unwrap();
            for noise in [0., -8e-10] {
                check_axis(&near_axis_bevel(tilt, [0., noise]), serde_json::json!(axis));
            }
        }
    }

    #[test]
    fn outside_the_near_axis_band_a_noisy_chamfer_keeps_its_vector() {
        let axis = crate::kernel::geom::unit([0., 6e-5, 1.]).unwrap();
        check_axis(&near_axis_bevel(6e-5, [0., 3e-9]), serde_json::json!(axis));
    }

    #[test]
    fn one_edge_proves_the_near_axis_chamfer_vector_from_every_start() {
        for tilt in [3e-6, 3e-5] {
            for noise in [[3e-9, 0.], [0., 3e-9]] {
                let axis = published_chamfers(&near_axis_bevel(tilt, [0.; 2]))[0]["axis"].clone();
                assert!(axis.is_array());
                check_axis(&near_axis_bevel(tilt, noise), axis);
            }
        }
        // The directions agree within 1e-9 but one edge is principal.
        let records = published_chamfers(&near_axis_bevel(1.0004e-6, [0., -8e-10]));
        assert!(records[0]["axis"].is_array());
        assert!(records.iter().all(|r| r == &records[0]));
    }

    #[test]
    fn two_noisy_support_edges_still_refuse_the_near_axis_vector_from_every_start() {
        for tilt in [3e-6, 3e-5] {
            check_axis(&near_axis_bevel(tilt, [3e-9; 2]), "z".into());
        }
    }

    #[test]
    fn near_axis_chamfer_requires_square_supports_even_when_both_edges_agree() {
        let mut prism = near_axis_bevel(3e-5, [0.; 2]);
        let Surface::Plane { frame } = &mut prism.faces[5].surface else {
            unreachable!()
        };
        frame.z = normalized([3e-9, -1., 3e-5]).unwrap();
        frame.x = normalized(cross(frame.y, frame.z)).unwrap();
        check_axis(&prism, "z".into());
    }

    // The stock sides fix the frame. A 20 degree tab projects from its top
    // edge, with a bevel between its right side and the tilted end wall.
    fn rolled_tab(leg: f64, tilt: f64, noise: [f64; 2]) -> Part {
        let (s, c) = 20_f64.to_radians().sin_cos();
        let section = |z: f64, [dx, dy]: [f64; 2]| {
            let end = 18. + tilt * z;
            let p = |x: f64, y: f64| [c * x - s * y, s * x + c * y, z];
            [
                p(6. - leg + z * dx, end),
                p(-6., end),
                [-6. / c, 0., z],
                [-25., 0., z],
                [-25., 35., z],
                [-40., 35., z],
                [-40., -30., z],
                [30., -30., z],
                [30., 0., z],
                [6. / c, 0., z],
                p(6., end - leg + z * dy),
            ]
        };
        let prism = |n| ruled_prism(&section(-10., n), &section(10., n)).unwrap();
        let measured = prism(noise);
        Part::new(prism([0.; 2]).faces, measured.edges, measured.solids)
    }

    #[test]
    fn rolled_tab_keeps_one_vector_when_no_letter_can_describe_the_chamfer() {
        for leg in [1., 3.] {
            for tilt in [3e-6, 3e-5] {
                for noise in [[0., 3e-9], [3e-9, 0.]] {
                    let part = rolled_tab(leg, tilt, noise);
                    let records = published_chamfers(&part);
                    for r in &records {
                        assert_eq!(r, &records[0]);
                        assert!(r["axis"].is_array());
                        assert_eq!(r["leg1"], leg);
                        assert_eq!(r["leg2"], leg);
                        assert_eq!(r["length"], 20.);
                    }
                }
            }
        }
    }

    #[test]
    fn near_axis_chamfer_needs_one_edge_that_is_both_tilted_and_square() {
        // The first edge is principal. The other crosses the principal
        // limit but misses the normal test, so neither proves a vector.
        let part = rolled_tab(2., 9.99e-7, [0., 3e-9]);
        for start in 0..4 {
            let mut faces = part.faces.clone();
            faces.last_mut().unwrap().loops[0].edges.rotate_left(start);
            let p = Part::new(faces, part.edges.clone(), part.solids.clone());
            assert!(p.solid_is_valid(0));
            let families = crate::correspondence::recognise(&p).features.families();
            assert!(
                families
                    .iter()
                    .find(|(name, _)| name == "chamfers")
                    .unwrap()
                    .1
                    .is_empty()
            );
        }
        // A smaller error on a slightly steeper tab still crosses the
        // principal limit and now satisfies both normal tests.
        let part = rolled_tab(2., 9.996e-7, [0., 8e-10]);
        let records = published_chamfers(&part);
        assert!(records[0]["axis"].is_array());
        assert!(records.iter().all(|r| r == &records[0]));
    }

    #[derive(Clone, Copy, Debug)]
    enum Bar {
        Regular(usize),
        FourBreaks(f64),
        OneBreak,
    }

    // The wider plate fixes the principal frame. The bar either stands on the
    // plate or sits 2 mm above it as a second solid. Only the one-break test
    // also clips a corner of the plate, giving it a separate axis-letter claim.
    fn plated_bar(
        shape: Bar,
        roll: f64,
        height: f64,
        tilt: f64,
        noise: f64,
        separate: bool,
    ) -> (Part, std::ops::Range<usize>) {
        use crate::features::support_patches::polygon_part;
        use crate::kernel::brep::Solid;
        let mut plate = vec![[-60., -50.], [60., -50.], [60., 50.], [-60., 50.]];
        let section = match shape {
            Bar::OneBreak => {
                plate[0] = [-58., -50.];
                plate.push([-60., -48.]);
                // The opposite shoulder keeps the virtual corner inside
                // the bar's own bounds even when it is a separate solid.
                vec![
                    [8., 6.],
                    [6., 8.],
                    [-4., 8.],
                    [-4., 14.],
                    [-8., 14.],
                    [-8., -8.],
                    [8., -8.],
                ]
            }
            Bar::FourBreaks(leg) => {
                let a = 8. - leg;
                vec![
                    [8., a],
                    [a, 8.],
                    [-a, 8.],
                    [-8., a],
                    [-8., -a],
                    [-a, -8.],
                    [a, -8.],
                    [8., -a],
                ]
            }
            Bar::Regular(n) => (0..n)
                .map(|i| {
                    let (y, x) = (std::f64::consts::TAU * i as f64 / n as f64).sin_cos();
                    [8. * x, 8. * y]
                })
                .collect(),
        };
        let (s, c) = roll.to_radians().sin_cos();
        let mut points = Vec::new();
        for z in [-12., 0.] {
            points.extend(plate.iter().map(|&[x, y]| [x, y, z]));
        }
        let base = points.len();
        let bottom = if separate { 2. } else { 0. };
        for z in [bottom, bottom + height] {
            points.extend(
                section
                    .iter()
                    .map(|[x, y]| [c * x - s * y + tilt * z, s * x + c * y, z]),
            );
        }
        let (m, n) = (plate.len(), section.len());
        let mut faces = vec![(0..m).rev().collect(), (m..2 * m).collect()];
        for (start, count) in [(0, m), (base, n)] {
            for i in 0..count {
                let (a, b) = (start + i, start + (i + 1) % count);
                faces.push(vec![a, b, b + count, a + count]);
            }
        }
        let sides = 2 + m..faces.len();
        faces.push((base + n..base + 2 * n).collect());
        faces.push((base..base + n).rev().collect());
        let mut part = polygon_part(&points, &faces, true).unwrap();
        if separate {
            let second = part.solids[0].faces.split_off(sides.start);
            for &f in &second {
                part.faces[f].solid = Some(1);
            }
            part.solids.push(Solid::new(second));
        } else {
            // The bottom loop of the bar is the inner loop of the plate's top face.
            let cap = part.faces.pop().unwrap();
            part.faces[1].loops.extend(cap.loops);
            part.solids[0].faces.pop();
        }
        // Perturb the high end of one longitudinal edge, keeping the planes.
        points[base + n][1] += height * noise;
        for edge in &mut part.edges {
            edge.start = points[edge.vertices.0];
            edge.end = points[edge.vertices.1];
            edge.samples = vec![edge.start, edge.end];
            edge.curve = Curve::Line {
                origin: edge.start,
                dir: sub(edge.end, edge.start),
            };
        }
        (Part::new(part.faces, part.edges, part.solids), sides)
    }

    #[test]
    fn chamfer_evidence_distinguishes_two_bevels_on_one_or_two_solids() {
        use crate::features::chamfers;
        for separate in [false, true] {
            let (p, sides) = plated_bar(Bar::OneBreak, 20., 20., 3e-5, 3e-9, separate);
            let (letter, vector) = (sides.start - 1, sides.start);
            for a in 0..4 {
                for b in 0..4 {
                    let mut faces = p.faces.clone();
                    faces[letter].loops[0].edges.rotate_left(a);
                    faces[vector].loops[0].edges.rotate_left(b);
                    let part = Part::new(faces, p.edges.clone(), p.solids.clone());
                    let ctx = Context::new(&part);
                    assert_eq!(evidence::common_valid_solid(&part, &[letter]), Some(0));
                    assert_eq!(
                        evidence::common_valid_solid(&part, &[vector]),
                        Some(usize::from(separate))
                    );
                    let letters = chamfers::discover_verified(&ctx, &Default::default()).unwrap();
                    let vectors = discover_verified(&ctx, &Default::default()).unwrap();
                    assert_eq!(letters.len(), 1);
                    assert_eq!(letters[0].defining, [letter]);
                    assert_eq!(vectors.len(), 1, "separate={separate} starts={a},{b}");
                    assert_eq!(vectors[0].defining, [vector]);
                    let joint = crate::correspondence::recognise_with_evidence(&part);
                    let (_, records) = joint
                        .recognition
                        .features
                        .families()
                        .into_iter()
                        .find(|(name, _)| name == "chamfers")
                        .unwrap();
                    assert_eq!(records.len(), 2);
                    assert_eq!(records.iter().filter(|r| r["axis"] == "z").count(), 1);
                    assert_eq!(records.iter().filter(|r| r["axis"].is_array()).count(), 1);
                    let doc = joint.evidence.unwrap();
                    for (name, face) in [("chamfers", letter), ("oriented_chamfers", vector)] {
                        let claims: Vec<_> = doc
                            .features
                            .iter()
                            .filter(|r| r.family == name)
                            .map(|r| r.defining_faces.as_slice())
                            .collect();
                        assert_eq!(claims, [&[face][..]]);
                    }
                }
            }
        }
    }

    // Each character identifies the reading on the corresponding side in the
    // constructed ring. A dash means absent, z a letter and V a vector.
    fn check_bar(p: &Part, sides: std::ops::Range<usize>, expected: &str) {
        let mut first = None;
        for start in 0..4 {
            let mut faces = p.faces.clone();
            for f in &mut faces[sides.clone()] {
                f.loops[0].edges.rotate_left(start);
            }
            let part = Part::new(faces, p.edges.clone(), p.solids.clone());
            assert!(part.solid_is_valid(0));
            let joint = crate::correspondence::recognise_with_evidence(&part);
            let (_, records) = joint
                .recognition
                .features
                .families()
                .into_iter()
                .find(|(name, _)| name == "chamfers")
                .unwrap();
            let mut readings = vec!['-'; sides.len()];
            for claim in joint.evidence.unwrap().features {
                let code = match claim.family {
                    "chamfers" => 'z',
                    "oriented_chamfers" => 'V',
                    _ => continue,
                };
                let [face] = claim.defining_faces[..] else {
                    panic!("one face per bevel")
                };
                assert!(sides.contains(&face));
                let slot = &mut readings[face - sides.start];
                assert_eq!(*slot, '-', "duplicate claim on face {face}");
                *slot = code;
            }
            assert_eq!(
                readings.into_iter().collect::<String>(),
                expected,
                "start {start}"
            );
            assert_eq!(
                records.iter().filter(|r| r["axis"] == "z").count(),
                expected.matches('z').count()
            );
            assert_eq!(
                records.iter().filter(|r| r["axis"].is_array()).count(),
                expected.matches('V').count()
            );
            assert_eq!(
                records.len(),
                expected.chars().filter(|&c| c != '-').count()
            );
            assert_eq!(&records, first.get_or_insert_with(|| records.clone()));
        }
    }

    #[test]
    fn upright_posts_keep_only_the_existing_chamfers_with_edge_or_plane_error() {
        for shape in [
            Bar::FourBreaks(1.),
            Bar::FourBreaks(4.),
            Bar::Regular(8),
            Bar::Regular(12),
        ] {
            for roll in [0., 20.] {
                for height in [2., 20., 200.] {
                    for error in [0., 8e-10, 3e-9, 9e-7, 1.1e-6, 3e-6, 4e-5] {
                        let (p, sides) = plated_bar(shape, roll, height, 0., error, false);
                        let expected = match shape {
                            Bar::Regular(12) => "------------",
                            Bar::Regular(8) if roll == 0. && error > 1e-6 => "z-------",
                            Bar::Regular(8) if roll == 0. => "--------",
                            _ => "z-z-z-z-",
                        };
                        check_bar(&p, sides.clone(), expected);
                        if error == 0. {
                            continue;
                        }
                        // Tilt a corner plane and a wall in turn. The measured
                        // vertices stay fixed, independent of the plane frames.
                        for side in [0, 1] {
                            let (mut p, sides) = plated_bar(shape, roll, height, 0., 0., false);
                            let Surface::Plane { frame } = &mut p.faces[sides.start + side].surface
                            else {
                                unreachable!()
                            };
                            frame.z = normalized(add(frame.z, [0., 0., error])).unwrap();
                            frame.y = normalized(cross(frame.z, frame.x)).unwrap();
                            frame.x = cross(frame.y, frame.z);
                            let p = Part::new(p.faces, p.edges, p.solids);
                            let rolled_wall = roll != 0. && side == 1 && error > SMOOTH_ARC_GAP;
                            let expected = match shape {
                                Bar::Regular(12) => "------------",
                                Bar::Regular(8) if roll == 0. => "--------",
                                Bar::FourBreaks(1.) if rolled_wall => "----z-z-",
                                Bar::FourBreaks(_) if rolled_wall => "--------",
                                _ => "z-z-z-z-",
                            };
                            check_bar(&p, sides, expected);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tilted_bars_keep_strict_readings_but_new_lands_are_not_chamfers() {
        // Compatibility counts, not ground truth. Main calls all eight
        // near-axis flats bevels, including the square post's four walls.
        // The regular octagon has no real breaks at any tilt, even where
        // main already publishes alternating flats as letters or vectors.
        for shape in [
            Bar::Regular(8),
            Bar::Regular(12),
            Bar::FourBreaks(1.),
            Bar::FourBreaks(4.),
        ] {
            for roll in [0., 20.] {
                for tilt in [3e-6, 3e-5, 6e-5, 1e-3, 5e-3] {
                    let (p, sides) = plated_bar(shape, roll, 20., tilt, 0., false);
                    let expected = match shape {
                        Bar::Regular(12) => "------------",
                        _ if tilt < 5e-5 => "VVVVVVVV",
                        Bar::Regular(8) if roll == 0. => "--------",
                        Bar::Regular(8) if tilt >= 1e-3 => "z-z-z-z-",
                        _ => "V-V-V-V-",
                    };
                    check_bar(&p, sides, expected);
                    if tilt < 5e-5 {
                        let (p, sides) = plated_bar(shape, roll, 20., tilt, 3e-9, false);
                        check_bar(&p, sides, expected);
                    }
                }
            }
        }
    }

    #[test]
    fn new_chamfer_supports_must_exceed_the_relative_area_tie() {
        // A wall is 16 - 2*leg wide. Make it just longer than the bevel
        // strip (sqrt(2)*leg) on either side of the relative tie.
        for (excess, expected) in [(0.0005, "--------"), (0.002, "V-V-V-V-")] {
            let leg = 16. / (2. + std::f64::consts::SQRT_2 * (1. + excess));
            let (p, sides) = plated_bar(Bar::FourBreaks(leg), 20., 20., 1e-3, 0., false);
            check_bar(&p, sides, expected);
        }
    }

    #[test]
    fn chamfer_run_and_unequal_spans_ignore_edge_noise_and_roundoff() {
        // The sloping end gives the 2 mm leg a longer support. Its end is
        // just below a rounding boundary so either noisy run shifts the span.
        let section = |high: bool, noise: f64| {
            [(2., 0.), (6., 0.), (6., 6.), (0., 6.), (0., 1.)].map(|(x, y)| {
                let t = if high { 3. + 0.5002495 * x } else { 0. };
                let x = if x == 2. { x + t * noise } else { x };
                let y = if y == 1. { y - t * noise } else { y };
                [x, 0.8 * y + 0.6 * t, -0.6 * y + 0.8 * t]
            })
        };
        let low = section(false, 0.);
        let nominal = ruled_prism(&low, &section(true, 0.)).unwrap();
        let noisy = ruled_prism(&low, &section(true, 3e-6)).unwrap();
        for eps in [-1e-16, 1e-16] {
            for start in 0..4 {
                let mut faces = nominal.faces.clone();
                // Tip the x=0 plane so the run is (eps, 0.6, 0.8).
                let Surface::Plane { frame } = &mut faces[2].surface else {
                    unreachable!()
                };
                frame.z = [-1., 0.6 * eps, 0.8 * eps];
                frame.y = cross(frame.z, frame.x);
                faces.last_mut().unwrap().loops[0].edges.rotate_left(start);
                let part = Part::new(faces, noisy.edges.clone(), noisy.solids.clone());
                assert!(part.solid_is_valid(0));
                let found = recognise_oriented_chamfers(&part, &Default::default());
                assert_eq!(found.len(), 1, "eps={eps}, start={start}");
                let r = &found[0];
                assert_eq!(r.run, [0., 0.6, 0.8]);
                assert_eq!(r.length, 3.);
                assert_eq!(r.support_spans, [[-1.5, 2.5], [-1.5, 1.5]]);
            }
        }
    }
}
