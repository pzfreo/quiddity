//! Cylindrical boss recognition (`quiddity.bosses`): each external full-cylinder segment, its
//! free end found from the faces beyond its two axial ends.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::Context;
use super::cylinders::{
    Segment, axis_point_at, coaxial_axis_lines, full_cylinders, segments, z_then_cross,
};
use super::evidence::{self, EvidenceError, Occurrence};
use super::stacks::{End, classify_end};
use crate::kernel::brep::Part;
use crate::kernel::geom::{self, COORD_FLOOR, Surface, V3};
use crate::kernel::py;

/// A boss: `axis` points from its base to its free end, `location` is the axis point at the free
/// end, `height` the axial length including convex end chamfers and rounds, and `location`
/// includes the free end's treatment too. When geometry leaves the two ends interchangeable,
/// axis/location represent an end gauge, not an asserted material base/free direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BossRecord {
    /// Optional additive reference to the identical/superseding published feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    pub axis: V3,
    pub location: V3,
    pub diameter: f64,
    pub height: f64,
}

internal_entry! {
/// `recognise_bosses`.
pub fn recognise_bosses(part: &Part) -> Vec<BossRecord> {
    super::records(discover(&Context::new(part)))
}
}

internal_entry! {
/// The evidence path: each boss with its cylinder faces and the face at its free end.
pub fn discover_verified(ctx: &Context<'_>) -> Result<Vec<Occurrence<BossRecord>>, EvidenceError> {
    evidence::verified(ctx.part, discover(ctx))
}
}

/// An intrinsic body-relative origin, using the boundary-area distribution already cached by
/// the kernel. Missing surface measurements cannot establish a direction.
fn body_origin(ctx: &Context<'_>, solid: usize) -> Option<V3> {
    let part = ctx.part;
    let faces = part
        .solids
        .get(solid)
        .map_or_else(|| (0..part.faces.len()).collect(), |s| s.faces.clone());
    let weighted = faces
        .into_iter()
        .map(|f| {
            let moments = ctx.surface_moments(f)?;
            Some((moments.area, moments.centroid))
        })
        .collect::<Option<Vec<_>>>()?;
    let area = py::fsum(weighted.iter().map(|(a, _)| *a));
    if !area.is_finite() || area <= 0. {
        return None;
    }
    let origin = [0, 1, 2].map(|i| py::fsum(weighted.iter().map(|(a, c)| a * c[i])) / area);
    origin.iter().all(|x| x.is_finite()).then_some(origin)
}

fn free_end(lo: End, hi: End, relative_body_origin: Option<f64>) -> (bool, bool) {
    match (lo == End::Open, hi == End::Open) {
        (true, false) => (false, false),
        (false, true) => (true, false),
        _ => {
            // When end states tie, the free end points away from the body's boundary-area
            // centre. With no established direction, retain the OD as a presentation gauge
            // (`analyse` picks its end by face order). Both ends are presentation-equivalent.
            match relative_body_origin.filter(|offset| offset.abs() > COORD_FLOOR) {
                Some(offset) => (offset < 0., false),
                None => (true, true),
            }
        }
    }
}

/// Internal measurements are cached with recognition, including the unrounded midpoint.
pub(super) struct Analysis {
    found: Vec<Occurrence<BossRecord>>,
    midpoints: Vec<V3>,
    /// Each boss's consulted free-end cap faces, by its defining faces. Not the treatment faces.
    caps: BTreeMap<Vec<usize>, Vec<usize>>,
}

struct Treatment {
    face: usize,
    lo: f64,
    hi: f64,
    context: Vec<usize>,
}

/// Cone legs may not exceed the boss radius or half its straight length: a long taper
/// is not an end break. A tangent torus instead bounds each leg by its own minor radius
/// and the boss radius, independently of shaft length. Convexity still needs material-side
/// evidence; tangency alone does not distinguish a top round from a root round.
fn end_treatments(ctx: &Context<'_>, seg: &Segment) -> Vec<Treatment> {
    use crate::kernel::brep::Arc;
    let part = ctx.part;
    let taper_limit = (seg.diameter / 2.).min((seg.s_hi - seg.s_lo) / 2.);
    let neighbours: std::collections::BTreeSet<_> =
        seg.faces.iter().flat_map(|&f| part.neighbours(f)).collect();
    let mut out = Vec::new();
    for face in neighbours {
        let surface = &part.faces[face].surface;
        let limit = if let Surface::Torus { minor, .. } = *surface {
            minor.min(seg.diameter / 2.)
        } else {
            taper_limit
        };
        let smooth_convex = match *surface {
            Surface::Cone { frame, .. } | Surface::Torus { frame, .. } => {
                if !coaxial_axis_lines(
                    frame.origin,
                    frame.z,
                    seg.axis_point,
                    seg.direction,
                    super::policy::length_tol(seg.diameter, 1e-4),
                ) {
                    continue;
                }
                if let Surface::Torus { minor, .. } = *surface {
                    let Some((_, _, v0, v1)) = part.uv_bounds(face) else {
                        continue;
                    };
                    let mut radii = vec![minor * v0.cos(), minor * v1.cos()];
                    for k in (v0 / std::f64::consts::PI).ceil() as i32
                        ..=(v1 / std::f64::consts::PI).floor() as i32
                    {
                        radii.push(minor * (f64::from(k) * std::f64::consts::PI).cos());
                    }
                    let leg = radii.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                        - radii.iter().copied().fold(f64::INFINITY, f64::min);
                    // Imported trims can overshoot a quarter circle slightly (cgb242).
                    // Use the same geometric tolerance as the coaxial proof above.
                    if leg > limit + super::policy::length_tol(seg.diameter, 1e-4)
                        || super::fillets::torus_side(part, face) != Some("convex")
                    {
                        continue;
                    }
                    true
                } else {
                    false
                }
            }
            Surface::Sphere { frame, radius } => {
                let s = geom::dot(frame.origin, seg.direction);
                if (2. * radius - seg.diameter).abs() > COORD_FLOOR
                    || geom::dist(frame.origin, axis_point_at(seg, s)) > COORD_FLOOR
                    || part.frame_points_outward(face) != Some(true)
                {
                    continue;
                }
                true
            }
            _ => continue,
        };
        let junctions: Vec<_> = seg
            .faces
            .iter()
            .filter(|&&f| part.neighbours(f).contains(&face))
            .map(|&f| part.arc(f, face))
            .collect();
        if junctions.is_empty()
            || !junctions.iter().all(|a| {
                if matches!(surface, Surface::Torus { .. }) {
                    *a == Some(Arc::Smooth)
                } else {
                    *a == Some(Arc::Convex) || (smooth_convex && *a == Some(Arc::Smooth))
                }
            })
        {
            continue;
        }
        let (lo, hi) = part.extent_along(&[face], seg.direction);
        let extension = if lo >= seg.s_hi - COORD_FLOOR {
            hi - seg.s_hi
        } else if hi <= seg.s_lo + COORD_FLOOR {
            seg.s_lo - lo
        } else {
            continue;
        };
        if extension <= COORD_FLOOR || extension > limit + COORD_FLOOR {
            continue;
        }
        let mut context = vec![face];
        if !matches!(surface, Surface::Sphere { .. }) {
            let Some(treatment) = ctx
                .edge_treatments()
                .iter()
                .find(|o| o.defining.contains(&face))
            else {
                continue;
            };
            if matches!(surface, Surface::Cone { .. }) {
                let Some(((r0, _), (r1, _), _)) = super::turned::cone_rims(part, face) else {
                    continue;
                };
                if r1 - r0 > limit + COORD_FLOOR {
                    continue;
                }
            }
            context.extend(&treatment.defining);
            context.extend(&treatment.context);
        }
        out.push(Treatment {
            face,
            lo,
            hi,
            context,
        });
    }
    out
}

/// Fingerprints reuse the unrounded midpoint from the same recognition analysis.
pub(crate) fn midpoint(ctx: &Context<'_>, boss: &BossRecord, faces: &[usize]) -> V3 {
    let analysis = ctx.boss_analysis();
    // Fingerprints canonicalise face order; segment discovery preserves patch order.
    if let Some(i) = analysis.found.iter().position(|o| {
        o.defining.len() == faces.len() && o.defining.iter().all(|f| faces.contains(f))
    }) {
        return analysis.midpoints[i];
    }
    // Caller-supplied feature records can lack a corresponding recognised segment.
    let (lo, hi) = ctx.part.extent_along(faces, boss.axis);
    geom::add(
        boss.location,
        geom::scale(
            boss.axis,
            (lo + hi) / 2. - geom::dot(boss.location, boss.axis),
        ),
    )
}

/// The faces each boss consults as its free-end cap, keyed by the boss's defining faces.
pub(super) fn caps(ctx: &Context<'_>) -> BTreeMap<Vec<usize>, Vec<usize>> {
    ctx.boss_analysis().caps.clone()
}

internal_entry! {
pub fn discover(ctx: &Context<'_>) -> Vec<Occurrence<BossRecord>> {
    ctx.boss_analysis().found.clone()
}
}

pub(super) fn analyse(ctx: &Context<'_>) -> Analysis {
    let part = ctx.part;
    let (z, cross) = z_then_cross(ctx.cylinders());
    let external: Vec<_> = full_cylinders(&z)
        .into_iter()
        .chain(full_cylinders(&cross))
        .filter(|c| c.external)
        .collect();
    let mut out = Vec::new();
    let mut origins = BTreeMap::new();
    let segments = segments(&external);
    let candidates: Vec<_> = segments
        .iter()
        .map(|seg| end_treatments(ctx, seg))
        .collect();
    let mut owners = BTreeMap::<usize, usize>::new();
    for end in &candidates {
        for treatment in end {
            *owners.entry(treatment.face).or_default() += 1;
        }
    }
    let mut midpoints = Vec::new();
    let mut caps = BTreeMap::new();
    for (seg, treatments) in segments.iter().zip(candidates) {
        let (lo_state, lo_faces) = classify_end(part, seg, seg.s_lo, false);
        let (hi_state, hi_faces) = classify_end(part, seg, seg.s_hi, true);
        let relative_origin = if (lo_state == End::Open) == (hi_state == End::Open) {
            origins
                .entry(seg.solid)
                .or_insert_with(|| body_origin(ctx, seg.solid))
                .map(|origin| {
                    let middle = axis_point_at(seg, (seg.s_lo + seg.s_hi) / 2.);
                    geom::dot(geom::sub(origin, middle), seg.direction)
                })
        } else {
            None
        };
        let (mut from_hi, presentation) = free_end(lo_state, hi_state, relative_origin);
        if presentation {
            // Interchangeable ends leave the direction a gauge. Its representative follows the
            // part's own face order, not the axis sign the file's axes give (#504): the end
            // whose least-numbered face (end partner or end treatment) is lower is the free end.
            let least = |faces: &[usize], at_hi: bool| {
                let treated = treatments.iter().filter(|t| {
                    if at_hi {
                        t.lo >= seg.s_hi - COORD_FLOOR
                    } else {
                        t.hi <= seg.s_lo + COORD_FLOOR
                    }
                });
                faces.iter().copied().chain(treated.map(|t| t.face)).min()
            };
            match (least(&lo_faces, false), least(&hi_faces, true)) {
                (Some(lo), Some(hi)) if lo != hi => from_hi = hi < lo,
                (Some(_), None) => from_hi = false,
                _ => {}
            }
        }
        let gauge_faces = if presentation {
            let mut faces: Vec<_> = lo_faces.iter().chain(&hi_faces).copied().collect();
            faces.sort_unstable();
            faces.dedup();
            faces
        } else {
            vec![]
        };
        let (free_state, free_faces) = if from_hi {
            (hi_state, hi_faces)
        } else {
            (lo_state, lo_faces)
        };
        let d = seg.direction;
        let (mut lo, mut hi) = (seg.s_lo, seg.s_hi);
        let mut treatment_faces = Vec::new();
        // The plane a free-end round or chamfer meets is that end's cap.
        let mut treated_caps = Vec::new();
        for treatment in treatments {
            // Ambiguity cannot make one physical span lengthen two bosses.
            if owners[&treatment.face] != 1 {
                continue;
            }
            lo = lo.min(treatment.lo);
            hi = hi.max(treatment.hi);
            let at_free_end = if from_hi {
                treatment.lo >= seg.s_hi - COORD_FLOOR
            } else {
                treatment.hi <= seg.s_lo + COORD_FLOOR
            };
            if at_free_end {
                treated_caps.extend(treatment.context.iter().copied().filter(|&f| {
                    !seg.faces.contains(&f)
                        && matches!(part.faces[f].surface, Surface::Plane { .. })
                        && super::graph::normal(part, f).is_some_and(|n| {
                            geom::dot(n, d).abs() >= super::policy::AXIS_ALIGNED_COS
                        })
                }));
            }
            treatment_faces.extend(treatment.context);
        }
        midpoints.push(axis_point_at(seg, (lo + hi) / 2.));
        let cap = if presentation && free_state == End::Open {
            gauge_faces
        } else if free_state == End::Open {
            free_faces
        } else {
            vec![]
        };
        let mut cap = cap;
        cap.extend(treated_caps);
        cap.sort_unstable();
        cap.dedup();
        if !cap.is_empty() {
            caps.insert(seg.faces.clone(), cap.clone());
        }
        treatment_faces.extend(cap);
        treatment_faces.sort_unstable();
        treatment_faces.dedup();
        out.push(Occurrence {
            record: BossRecord {
                superseded_by: None,
                axis: if from_hi { d } else { geom::scale(d, -1.0) }.map(py::without_negative_zero),
                location: axis_point_at(seg, if from_hi { hi } else { lo }),
                diameter: seg.diameter,
                // Round-off from the placement must not decide a half-way height: the length is
                // read on the fingerprint grid first, then published (#563).
                height: py::round_to(py::round_to(hi - lo, 8), 2),
            },
            defining: seg.faces.clone(),
            context: treatment_faces,
        });
    }
    Analysis {
        found: out,
        midpoints,
        caps,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_half_way_height_rounds_the_same_wherever_the_part_sits() {
        // stc_06's 31.75 bosses are exactly 12.065 long: placement round-off put the axial
        // extent's difference either side of the half-way point, 12.07 unmoved and 12.06 under
        // `rot_zx_moved` (#563).
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz");
        let heights = |at: crate::kernel::step::Placement| {
            let part = crate::kernel::step::read_step_file_placed(&path, &at).unwrap();
            let found = crate::features::recognise(&part);
            let mut out: Vec<_> = found.defining["bosses"]
                .iter()
                .zip(&found.bosses)
                .map(|(faces, boss)| (faces.clone(), boss.height))
                .collect();
            out.sort_by(|a, b| a.0.cmp(&b.0));
            out
        };
        let unmoved = heights(crate::kernel::step::IDENTITY);
        assert!(unmoved.iter().any(|(_, h)| (h - 12.065).abs() < 0.01));
        let moved = heights([
            [0., 0., 1., 123.456],
            [1., 0., 0., -78.9],
            [0., 1., 0., 41.3],
        ]);
        assert_eq!(unmoved, moved);
    }
}
