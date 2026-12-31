//! Enclosed through-slots (`quiddity._recess_features.recognise_slots` and `_discover_slots`):
//! two facing walls with no floor at either depth end, or a stubby obround's two end caps,
//! recognised per solid.

use super::Context;
use super::discovery::Analysis;
use super::evidence::{EvidenceError, Occurrence, common_valid_solid};
use super::recess_core::slot_proposals;
use super::recess_reduce::{Proposal, body_scoped};
use super::records;
use crate::kernel::brep::Part;

pub use super::recess_records::Slot;

internal_entry! {
/// `recognise_slots`.
pub fn recognise_slots(part: &Part) -> Vec<Slot> {
    records(discover(&Context::new(part)))
}
}

fn occurrence(proposal: Proposal<Slot>) -> Occurrence<Slot> {
    Occurrence {
        defining: proposal.defining().into_iter().collect(),
        context: Vec::new(),
        record: proposal.record.published(),
    }
}

/// Complete an already recognised rectangular slot's face claim. This does not
/// propose, measure, reduce or accept a slot: both end walls must fit its raw
/// bounds and meet its defining walls through the proved-radius corner cylinders.
pub(crate) fn claim_rectangular_end_walls(part: &Part, slot: &Slot, defining: &mut Vec<usize>) {
    use super::recess_records::{axis_index, third_axis};
    use crate::kernel::geom::{Curve, Surface};
    let Some(radius) = slot.corner_radius.filter(|r| *r > 0.) else {
        return;
    };
    if slot.end_radius.is_some() {
        return;
    }
    let (w, l) = (axis_index(slot.width_axis), axis_index(slot.long_axis));
    let d = third_axis(w, l);
    let Some(solid) = defining.first().and_then(|&f| part.faces[f].solid) else {
        return;
    };
    if !part.solid_is_geometrically_valid(solid) {
        return;
    }
    let tol = 1e-7 * part.solid_bounds(solid).max_extent().max(1.);
    let walls: Vec<_> = defining
        .iter()
        .copied()
        .filter(|&f| {
            matches!(part.faces[f].surface, Surface::Plane { .. })
                && part
                    .face_normal(f, 0., 0.)
                    .is_some_and(|n| n[w].abs() >= 1. - 1e-9)
        })
        .collect();
    let wlo = walls
        .iter()
        .map(|&f| part.face_bounds(f).min[w])
        .fold(f64::INFINITY, f64::min);
    let whi = walls
        .iter()
        .map(|&f| part.face_bounds(f).max[w])
        .fold(f64::NEG_INFINITY, f64::max);
    if (super::policy::round_measurement(whi - wlo, 2) - slot.width).abs() > tol
        || ((wlo + whi) / 2. - slot.w_center.raw()).abs() > tol
    {
        return;
    }
    let mut ends = Vec::new();
    for (at, sign) in [(*slot.lo.raw(), 1.), (*slot.hi.raw(), -1.)] {
        let candidates: Vec<_> = part.solids[solid]
            .faces
            .iter()
            .copied()
            .filter(|&f| {
                if !matches!(part.faces[f].surface, Surface::Plane { .. }) {
                    return false;
                }
                let Some(n) = part.face_normal(f, 0., 0.) else {
                    return false;
                };
                let b = part.face_bounds(f);
                if (n[l] - sign).abs() > 1e-9
                    || (b.min[l] - at).abs() > tol
                    || (b.max[l] - at).abs() > tol
                    || (b.min[d] - slot.d_lo.raw()).abs() > tol
                    || (b.max[d] - slot.d_hi.raw()).abs() > tol
                {
                    return false;
                }
                // A matching plane elsewhere in the solid is not an end wall.
                let mut radii = Vec::new();
                for (side, low) in [(wlo, true), (whi, false)] {
                    let corner = part.neighbours(f).iter().copied().find_map(|g| {
                        let Surface::Cylinder { frame, radius: r } = part.faces[g].surface else {
                            return None;
                        };
                        let inset = if low { side + r } else { side - r };
                        (r > 0.
                            && (super::policy::round_measurement(r, 2) - radius).abs() <= tol
                            && frame.z[d].abs() >= 1. - 1e-9
                            && (frame.origin[w] - inset).abs() <= tol
                            && (frame.origin[l] - (at + sign * r)).abs() <= tol
                            && ((if low { b.min[w] } else { b.max[w] }) - inset).abs() <= tol
                            && part.frame_points_outward(g) == Some(false)
                            && part
                                .shared_edges(f, g)
                                .iter()
                                .any(|&e| matches!(part.edges[e].curve, Curve::Line { .. }))
                            && part.neighbours(g).iter().any(|h| {
                                walls.contains(h) && {
                                    let hb = part.face_bounds(*h);
                                    (hb.min[w] - side).abs() <= tol
                                        && (hb.max[w] - side).abs() <= tol
                                }
                            }))
                        .then_some(r)
                    });
                    let Some(r) = corner else {
                        return false;
                    };
                    radii.push(r);
                }
                (radii[0] - radii[1]).abs() <= tol
            })
            .collect();
        if candidates.len() != 1 {
            return;
        }
        ends.push(candidates[0]);
    }
    defining.extend(ends);
    defining.sort_unstable();
    defining.dedup();
}

internal_entry! {
/// Every slot with its faces, in (width, centre) order. Competing cap clusters skip the
/// ambiguous occurrence on this record path; the evidence path returns `CompetingCaps`.
pub fn discover(ctx: &Context<'_>) -> Vec<Occurrence<Slot>> {
    analyse(ctx).accepted
}
}

/// [`discover`], with a refusal for each group of readings not proved one occurrence.
pub(crate) fn analyse(ctx: &Context<'_>) -> Analysis<Slot> {
    let mut refusals = Vec::new();
    let accepted = body_scoped(ctx, |ctx, solid| {
        slot_proposals(ctx, solid, false, &mut refusals)
    })
    .unwrap_or_else(|_| unreachable!("only a strict scan refuses"))
    .into_iter()
    .map(occurrence)
    .collect();
    Analysis { accepted, refusals }
}

internal_entry! {
/// The evidence path (`_discover_slots` with a writer): competing cap clusters refuse, as do
/// faces without one valid solid and one record given two face sets on one solid; a record
/// found twice from the same faces is published once.
pub fn discover_verified(ctx: &Context<'_>) -> Result<Vec<Occurrence<Slot>>, EvidenceError> {
    let proposals = body_scoped(ctx, |ctx, solid| {
        slot_proposals(ctx, solid, true, &mut Vec::new())
    })
        .map_err(|_| EvidenceError::CompetingCaps)?;
    let mut pending: Vec<(Occurrence<Slot>, usize)> = Vec::new();
    for proposal in proposals {
        let found = occurrence(proposal);
        if found.defining.is_empty() {
            return Err(EvidenceError::NoValidSolid);
        }
        let solid =
            common_valid_solid(ctx.part, &found.defining).ok_or(EvidenceError::NoValidSolid)?;
        let mut duplicate = false;
        for (other, other_solid) in &pending {
            if found.record == other.record && solid == *other_solid {
                if found.defining != other.defining {
                    return Err(EvidenceError::SharedEvidence);
                }
                duplicate = true;
                break;
            }
            if solid != *other_solid && found.defining.iter().any(|f| other.defining.contains(f)) {
                return Err(EvidenceError::SharedEvidence);
            }
        }
        if !duplicate {
            pending.push((found, solid));
        }
    }
    Ok(pending.into_iter().map(|(o, _)| o).collect())
}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_end_claim_requires_radius_footprint_and_both_wall_connections() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
        let part = crate::read_step_file(&path).unwrap();
        let found = discover(&Context::new(&part));
        let slot = found
            .iter()
            .find(|s| s.record.corner_radius.is_some())
            .unwrap();
        let mut faces = slot.defining.clone();
        claim_rectangular_end_walls(&part, &slot.record, &mut faces);
        assert_eq!(faces, [82, 84, 86, 88]);
        for kind in 0..4 {
            let mut record = slot.record.clone();
            match kind {
                0 => record.corner_radius = None,
                1 => record.end_radius = Some(10.),
                2 => record.corner_radius = Some(9.),
                _ => record.width += 1.,
            }
            let mut faces = slot.defining.clone();
            claim_rectangular_end_walls(&part, &record, &mut faces);
            assert_eq!(faces, slot.defining);
        }
        let mut foreign = found
            .iter()
            .find(|s| s.record.end_radius.is_some())
            .unwrap()
            .defining
            .clone();
        let before = foreign.clone();
        claim_rectangular_end_walls(&part, &slot.record, &mut foreign);
        assert_eq!(foreign, before);
        let mut inward = Part::new(part.faces.clone(), part.edges.clone(), part.solids.clone());
        inward.faces[82].reversed = !inward.faces[82].reversed;
        let mut faces = slot.defining.clone();
        claim_rectangular_end_walls(&inward, &slot.record, &mut faces);
        assert_eq!(faces, slot.defining);
    }

    /// #700: openings at a pitch under the absolute merge tolerance are separate slots,
    /// not one chained group dropped without a reason.
    #[test]
    fn fine_pitch_comb_openings_are_each_a_slot() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fine_pitch_comb.step.gz");
        let part = crate::read_step_file(&path).unwrap();
        let found = analyse(&Context::new(&part));
        assert!(found.refusals.is_empty(), "{:?}", found.refusals);
        let mut centres: Vec<f64> = found
            .accepted
            .iter()
            .map(|s| *s.record.w_center.raw())
            .collect();
        centres.sort_by(f64::total_cmp);
        assert_eq!(centres.len(), 8);
        // Openings 0.2 wide on a 0.4 pitch, the first centred 0.3 from the x = 0 edge.
        for (k, c) in centres.iter().enumerate() {
            assert!(
                (c - (0.3 + 0.4 * k as f64)).abs() < 1e-6,
                "opening {k} at {c}"
            );
        }
        for s in &found.accepted {
            assert!((s.record.width - 0.2).abs() < 1e-6 && (s.record.length - 17.).abs() < 1e-6);
            assert_eq!(s.defining.len(), 2);
        }
    }

    /// #708: obround slots on a pitch under the absolute merge tolerance keep their own caps,
    /// not their neighbours' as competitors, so each is a slot of its full length.
    #[test]
    fn fine_pitch_obround_slots_are_each_a_slot() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fine_pitch_obround.step.gz");
        let part = crate::read_step_file(&path).unwrap();
        let found = analyse(&Context::new(&part));
        assert!(found.refusals.is_empty(), "{:?}", found.refusals);
        let mut centres: Vec<f64> = found
            .accepted
            .iter()
            .map(|s| *s.record.w_center.raw())
            .collect();
        centres.sort_by(f64::total_cmp);
        assert_eq!(centres.len(), 4);
        // Slots 0.3 wide on a 0.45 pitch, the first centred 1.225 from the x = 0 edge.
        for (k, c) in centres.iter().enumerate() {
            assert!(
                (c - (1.225 + 0.45 * k as f64)).abs() < 1e-6,
                "slot {k} at {c}"
            );
        }
        for s in &found.accepted {
            assert!((s.record.width - 0.3).abs() < 1e-6, "{:?}", s.record);
            assert!((s.record.length - 10.3).abs() < 1e-6, "{:?}", s.record);
            assert_eq!(s.record.end_radius, Some(0.15));
        }
    }

    /// #709: an opening whose long walls are each split into two coplanar faces, at a
    /// different point on each side, is one slot of its full length, not half-length slots or
    /// half-wall channels.
    #[test]
    fn split_wall_openings_are_each_one_slot() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/split_wall_slots.step.gz");
        let part = crate::read_step_file(&path).unwrap();
        let found = crate::features::inventory(&part).unwrap().accepted();
        assert!(found.channels.is_empty(), "{:?}", found.channels);
        let mut centres: Vec<f64> = found.slots.iter().map(|s| *s.w_center.raw()).collect();
        centres.sort_by(f64::total_cmp);
        assert_eq!(centres.len(), 4);
        // Openings 2 wide between 1 mm teeth, the first centred 2 from the x = 0 edge.
        for (k, c) in centres.iter().enumerate() {
            assert!(
                (c - (2. + 3. * k as f64)).abs() < 1e-6,
                "opening {k} at {c}"
            );
        }
        for (s, faces) in found.slots.iter().zip(&found.defining["slots"]) {
            assert!((s.width - 2.).abs() < 1e-6, "{s:?}");
            assert!(
                (*s.lo - 3.).abs() < 1e-6 && (*s.hi - 13.).abs() < 1e-6,
                "{s:?}"
            );
            assert!((s.length - 10.).abs() < 1e-6, "{s:?}");
            // Both pieces of each long wall: on each side, the wall faces cover the full run.
            for side in [*s.w_center - 1., *s.w_center + 1.] {
                let covered: f64 = faces
                    .iter()
                    .map(|&f| part.face_bounds(f))
                    .filter(|b| (b.min[0] - side).abs() < 1e-6 && (b.max[0] - side).abs() < 1e-6)
                    .map(|b| b.max[1] - b.min[1])
                    .sum();
                assert!((covered - 10.).abs() < 1e-6, "side {side}: {faces:?}");
            }
        }
    }

    /// #714: a flat wall is one wall however it is divided, but only over its own rectangle: slots
    /// (width, length) and pockets (width, length, depth).
    #[test]
    fn walls_however_divided_are_one() {
        let four = vec![[2., 10.]; 4];
        for (name, slots, pockets) in [
            ("diagonal", four.clone(), vec![]),
            ("diagonal_turned_6_decimals", four.clone(), vec![]),
            ("curved_spline", four, vec![]),
            ("grid_slot", vec![[2., 10.]], vec![]),
            ("split_pocket", vec![], vec![[4., 10., 3.]]),
            ("step", vec![], vec![]),
            ("gap", vec![[2., 6.], [2., 7.]], vec![]),
            (
                "groove_between_same_width",
                vec![[2., 8.], [2., 8.]],
                vec![[2., 4., 2.]],
            ),
            ("two_depths", vec![[2., 9.]], vec![]),
            ("stepped_pocket", vec![], vec![[6., 10., 3.]]),
            ("pocket_in_pocket", vec![], vec![[10., 12., 3.]]),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/divided_walls/{name}.step.gz"));
            let mut part = crate::read_step_file(&path).unwrap();
            let turned = name.contains("turned");
            if turned {
                let frame = crate::frames::infer_part_frame(&part).unwrap();
                part = part.transformed(&frame.normalisation()).unwrap();
            }
            let found = crate::features::inventory(&part).unwrap().accepted();
            let off = if turned { 1e-5 } else { 1e-6 };
            let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < off);
            let mut read: Vec<_> = found.slots.iter().map(|s| [s.width, s.length]).collect();
            read.sort_by(|a, b| a[1].total_cmp(&b[1]));
            assert!(
                read.len() == slots.len() && read.iter().zip(&slots).all(|(a, b)| near(a, b)),
                "{name}: {read:?}"
            );
            let read: Vec<_> = (found.pockets.iter())
                .map(|p| [p.width, p.length, p.depth])
                .collect();
            assert!(
                read.len() == pockets.len() && read.iter().zip(&pockets).all(|(a, b)| near(a, b)),
                "{name}: {read:?}"
            );
            // Only the stepped wall leaves half walls, and no piece of a divided wall is read as
            // the ring of a pocket of its own. The upper pockets of the last two are rings, with a
            // floor of their own; no pocket read from a piece of a wall takes their place.
            assert!(name == "step" || found.channels.is_empty(), "{name}");
            let rings: Vec<_> = (found.prismatic_pockets.iter())
                .map(|p| (p.sides, p.depth))
                .collect();
            let upper = match name {
                "stepped_pocket" => vec![(5, 4.)],
                "pocket_in_pocket" => vec![(4, 4.)],
                _ => vec![],
            };
            assert_eq!(rings, upper, "{name}");
        }
    }

    /// #998: arms are joined where nothing at all is left in the gap, and not over a floor of
    /// 0.01 mm, wherever the part stands: slots (width, length).
    #[test]
    fn slot_arms_are_one_slot_only_over_an_empty_gap() {
        let (s, c) = (0.5, 0.75_f64.sqrt());
        for (name, slots) in [
            ("thin_floor", [[2., 8.], [2., 8.]]),
            ("crossed", [[4., 40.], [10., 40.]]),
            ("crossed_three_decimals", [[0.; 2]; 2]),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/slot_arms/{name}.step.gz"));
            let part = crate::read_step_file(&path).unwrap();
            for (place, motion) in [
                (
                    "as made",
                    [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
                ),
                (
                    "32 mm up",
                    [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 32.]],
                ),
                (
                    "turned by 90 degrees and far off",
                    [
                        [0., -1., 0., 1000.3],
                        [1., 0., 0., -517.1],
                        [0., 0., 1., 88.8],
                    ],
                ),
                (
                    "turned by 30 degrees",
                    [[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]],
                ),
            ] {
                let mut part = part.transformed(&motion).unwrap();
                if place.ends_with("30 degrees") {
                    let frame = crate::frames::infer_part_frame(&part).unwrap();
                    part = part.transformed(&frame.normalisation()).unwrap();
                }
                if name == "crossed_three_decimals" {
                    // Turned, the rounding hides its walls from other checks, before this one.
                    let long = recognise_slots(&part).iter().any(|s| s.length > 59.9);
                    assert!(long || place.starts_with("turned"), "{name}, {place}");
                    continue;
                }
                let mut read: Vec<_> = (recognise_slots(&part).iter())
                    .map(|s| [s.width, s.length])
                    .collect();
                read.sort_by(|a, b| a[0].total_cmp(&b[0]));
                let near =
                    |a: &[f64; 2], b: &[f64; 2]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
                assert!(
                    read.len() == 2 && read.iter().zip(&slots).all(|(a, b)| near(a, b)),
                    "{name}, {place}: {read:?}"
                );
            }
        }
    }
}
