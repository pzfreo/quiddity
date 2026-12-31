//! Many recess candidates into the features they describe (`quiddity._recess_reduce`): a scan
//! proposes one void more than once (through its other wall pair, split into arms by a channel
//! crossing it, or again from its end caps). `merge_proposals` folds co-located ones,
//! `collapse_collinear_proposals` rejoins the arms a crossing split, and each proposal carries
//! the faces it was built from through both.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use super::Context;
use super::policy::round_measurement;
use super::recess_faces::MERGE_TOL;
use super::recess_records::{Recess, Slot};
use super::volume_probe::{Spans, prism_is_empty, prism_is_measured};
use crate::kernel::geom::COORD_FLOOR;
use crate::kernel::py;

/// One recess occurrence and the faces carried through reduction (`_RecessProposal`): planar
/// walls, cylindrical cap groups and floors apart, since each family decides which roles define
/// it; `constituent` is a pocket's complete inner region where one is proved.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Proposal<R> {
    pub record: R,
    pub planar: BTreeSet<usize>,
    pub caps: Vec<BTreeSet<usize>>,
    pub floors: BTreeSet<usize>,
    pub constituent: BTreeSet<usize>,
}

impl<R> Proposal<R> {
    pub fn new(record: R) -> Self {
        Proposal {
            record,
            planar: BTreeSet::new(),
            caps: Vec::new(),
            floors: BTreeSet::new(),
            constituent: BTreeSet::new(),
        }
    }

    /// The same faces under another record (`_replace_proposal`).
    pub fn replaced(self, record: R) -> Self {
        Proposal { record, ..self }
    }

    /// The faces that define the occurrence: planar walls and every cap group.
    pub fn defining(&self) -> BTreeSet<usize> {
        self.planar
            .iter()
            .chain(self.caps.iter().flatten())
            .copied()
            .collect()
    }
}

/// *record* with the faces of every member (`_combine_proposals`): cap groups in first-seen
/// order, each once.
fn combine<R: Clone>(record: R, members: &[&Proposal<R>]) -> Proposal<R> {
    let mut out = Proposal::new(record);
    for m in members {
        out.planar.extend(&m.planar);
        out.floors.extend(&m.floors);
        out.constituent.extend(&m.constituent);
        for group in &m.caps {
            if !out.caps.contains(group) {
                out.caps.push(group.clone());
            }
        }
    }
    out
}

internal_entry! {
/// The order recess records are reduced and published in: width, then region centre.
pub fn width_then_centre<R: Recess>(a: &R, b: &R) -> Ordering {
    // Raw positions must survive reduction, but sub-coordinate-floor noise must not decide
    // which equal-width record comes first (and hence its section-recess index). Quantise
    // only this ordering key; measured spans and the records themselves remain untouched.
    let centre_key = |r: &R| r.region_center().map(|c| py::round_to(c, 6));
    py::order(a.width(), b.width()).then_with(|| py::tuple_order(&centre_key(a), &centre_key(b)))
}
}

internal_entry! {
/// Co-located readings share one occurrence only when the minimum-width interpretation is
/// unique. A directional square record needs a unique body-relative run, too (ADR 0011).
/// Evidence is combined only after this decision; a face number cannot choose the record.
pub fn merge_proposals<R: Recess>(proposals: Vec<Proposal<R>>) -> Vec<Proposal<R>> {
    merge_proposals_in(proposals, None).merged
}
}

/// The share of the narrower reading's width within which two readings' centres are one
/// occurrence. Two disjoint recesses side by side have centres at least the narrower width
/// apart, so half of it never joins neighbours, however fine their pitch (#700).
const MERGE_WIDTH_FRACTION: f64 = 0.5;

/// What "the same place" means for a recess of *width*: `MERGE_TOL`, or
/// `MERGE_WIDTH_FRACTION` of the width where that is smaller, so a neighbour at any pitch is
/// never within it (#700, #708).
pub(crate) fn width_merge_tol(width: f64) -> f64 {
    (MERGE_WIDTH_FRACTION * width).clamp(crate::kernel::geom::COORD_FLOOR, MERGE_TOL)
}

/// Whether two readings are co-located: centres within the narrower width's merge tolerance.
fn co_located<R: Recess>(a: &R, b: &R) -> bool {
    py::dist(&a.region_center(), &b.region_center()) <= width_merge_tol(a.width().min(b.width()))
}

/// What `merge_proposals_in` keeps, and the faces of each group it could not resolve into
/// one occurrence because its readings chain beyond the merge tolerance.
pub(crate) struct Merged<R> {
    pub merged: Vec<Proposal<R>>,
    pub chained: Vec<BTreeSet<usize>>,
}

pub(crate) fn merge_proposals_in<R: Recess>(
    proposals: Vec<Proposal<R>>,
    extents: Option<[f64; 3]>,
) -> Merged<R> {
    let mut remaining: BTreeSet<usize> = (0..proposals.len()).collect();
    let mut out = Vec::new();
    let mut chained = Vec::new();
    while let Some(first) = remaining.pop_first() {
        let mut members = vec![first];
        let mut pending = vec![first];
        while let Some(i) = pending.pop() {
            let adjacent: Vec<_> = remaining
                .iter()
                .copied()
                .filter(|&j| co_located(&proposals[i].record, &proposals[j].record))
                .collect();
            for j in adjacent {
                remaining.remove(&j);
                members.push(j);
                pending.push(j);
            }
        }
        // A tolerance chain does not prove one co-located occurrence: the caller reports it.
        if members.iter().any(|&i| {
            members
                .iter()
                .any(|&j| !co_located(&proposals[i].record, &proposals[j].record))
        }) {
            chained.push(
                members
                    .iter()
                    .flat_map(|&i| proposals[i].defining())
                    .collect(),
            );
            continue;
        }
        let width = members
            .iter()
            .map(|&i| proposals[i].record.width())
            .fold(f64::INFINITY, f64::min);
        let tied: Vec<_> = members
            .iter()
            .copied()
            .filter(|&i| (proposals[i].record.width() - width).abs() <= COORD_FLOOR)
            .collect();
        // When width alone ties, the uniquely shallowest removed-box interpretation is
        // established by geometry (the same criterion as corner-notch recognition).
        let depth = tied
            .iter()
            .map(|&i| proposals[i].record.d_hi() - proposals[i].record.d_lo())
            .fold(f64::INFINITY, f64::min);
        let tied: Vec<_> = tied
            .into_iter()
            .filter(|&i| {
                (proposals[i].record.d_hi() - proposals[i].record.d_lo() - depth).abs()
                    <= COORD_FLOOR
            })
            .collect();
        let best = &proposals[tied[0]];
        if tied
            .iter()
            .any(|&i| !equivalent_roles(&best.record, &proposals[i].record))
        {
            continue;
        }
        // long_axis is consumed as a semantic axis by fingerprints and pattern grouping.
        // A square cannot silently give it a frame/face-order gauge: the part must establish
        // a unique transverse long direction, or this directional record refuses.
        let best = if tied
            .iter()
            .any(|&i| !best.record.same_roles(&proposals[i].record))
        {
            let Some(extents) = extents else {
                continue;
            };
            let reach = tied
                .iter()
                .map(|&i| extents[proposals[i].record.long_axis()])
                .fold(f64::NEG_INFINITY, f64::max);
            let supported: Vec<_> = tied
                .iter()
                .copied()
                .filter(|&i| {
                    (extents[proposals[i].record.long_axis()] - reach).abs() <= COORD_FLOOR
                })
                .collect();
            let selected = &proposals[supported[0]];
            if supported
                .iter()
                .any(|&i| !selected.record.same_roles(&proposals[i].record))
            {
                continue;
            }
            selected
        } else {
            best
        };
        let refs: Vec<_> = members.iter().map(|&i| &proposals[i]).collect();
        out.push(combine(best.record.clone(), &refs));
    }
    out.sort_by(|a, b| width_then_centre(&a.record, &b.record));
    Merged {
        merged: out,
        chained,
    }
}

/// Two square readings may describe one box, but their directional role still needs a
/// geometric body-relative proof before either can be published.
fn equivalent_roles<R: Recess>(a: &R, b: &R) -> bool {
    if a.same_roles(b) {
        return true;
    }
    let close = |a: f64, b: f64| (a - b).abs() <= COORD_FLOOR;
    a.depth_axis() == b.depth_axis()
        && a.same_opening(b)
        && close(a.width(), a.hi() - a.lo())
        && close(b.width(), b.hi() - b.lo())
        && close(a.d_lo(), b.d_lo())
        && close(a.d_hi(), b.d_hi())
        && py::dist(&a.region_center(), &b.region_center()) <= COORD_FLOOR
}

/// The gap between two collinear arms of one channel (same width axis, centreline, width and
/// depth, disjoint along the run), or `None` (`_same_channel_line`).
fn same_channel_line(a: &Slot, b: &Slot) -> Option<(f64, f64)> {
    if a.width_axis != b.width_axis || a.long_axis != b.long_axis {
        return None;
    }
    if (*a.w_center - *b.w_center).abs() > MERGE_TOL || (a.width - b.width).abs() > MERGE_TOL {
        return None;
    }
    if (*a.d_lo - *b.d_lo).abs() > MERGE_TOL || (*a.d_hi - *b.d_hi).abs() > MERGE_TOL {
        return None;
    }
    let gap = if *a.hi <= *b.lo {
        (*a.hi, *b.lo)
    } else if *b.hi <= *a.lo {
        (*b.hi, *a.lo)
    } else {
        return None;
    };
    (gap.1 - gap.0 > 0.0).then_some(gap)
}

/// How far the gap's box is drawn in from the side walls (at most a quarter of the width): an arm's
/// width is rounded, so a box of just that width could reach into them.
const WALL_INSET: f64 = 0.1;

/// How far it is drawn in at the floor, the mouth and the ends. In a file with few decimals the walls
/// of one slot lean and miss each other by about as much: nearer than this no floor can be told from
/// rounding.
const END_INSET: f64 = 1e-3;

/// How far it is drawn in at the floor and the mouth where so close to them there is no answer at all:
/// beside rounded floor edges and a leaning cut a file's rounding can leave none.
const UNMEASURED_INSET: f64 = 0.1;

/// Whether the gap between collinear arms is empty, as a crossing channel leaves it
/// (`_gap_is_void`): no material at all between the side walls, over the whole depth of both arms,
/// also no thin floor or skin. No share is allowed: at its limit the last digits would
/// decide. A probe that cannot answer is asked once more, further off the floor and the mouth; if it
/// still cannot, that proves nothing, and the arms stay apart.
fn gap_is_void(ctx: &Context<'_>, solid: usize, gap: (f64, f64), a: &Slot, b: &Slot) -> bool {
    let side = |arm: &Slot, sign: f64| *arm.w_center + sign * arm.width / 2.0;
    let (low, high) = (
        side(a, -1.0).max(side(b, -1.0)),
        side(a, 1.0).min(side(b, 1.0)),
    );
    let inset = WALL_INSET.min((high - low) / 4.0);
    let mut spans: Spans = [(0.0, 0.0); 3];
    spans[a.long_axis()] = gap;
    spans[a.width_axis()] = (low + inset, high - inset);
    spans[a.depth_axis()] = (a.d_lo.min(*b.d_lo), a.d_hi.max(*b.d_hi));
    if prism_is_empty(ctx, solid, &spans, END_INSET) {
        return true;
    }
    if prism_is_measured(ctx, solid, &spans, END_INSET) {
        return false;
    }
    let (low, high) = spans[a.depth_axis()];
    let inset = UNMEASURED_INSET.min((high - low) / 4.0);
    spans[a.depth_axis()] = (low + inset, high - inset);
    prism_is_empty(ctx, solid, &spans, END_INSET)
}

internal_entry! {
/// Slot arms split by a crossing channel, rejoined into whole channels where the gap between
/// them is void; arms parted by material stay separate (`_collapse_collinear_proposals`).
pub fn collapse_collinear_proposals(
    ctx: &Context<'_>,
    solid: usize,
    proposals: Vec<Proposal<Slot>>,
) -> Vec<Proposal<Slot>> {
    let n = proposals.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for left in 0..n {
        for right in left + 1..n {
            let (a, b) = (&proposals[left].record, &proposals[right].record);
            if let Some(gap) = same_channel_line(a, b)
                && gap_is_void(ctx, solid, gap, a, b)
            {
                let (l, r) = (find(&mut parent, left), find(&mut parent, right));
                parent[l] = r;
            }
        }
    }
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in 0..n {
        let root = find(&mut parent, i);
        match groups.iter_mut().find(|(r, _)| *r == root) {
            Some((_, members)) => members.push(i),
            None => groups.push((root, vec![i])),
        }
    }
    let mut out: Vec<Proposal<Slot>> = groups
        .into_iter()
        .map(|(_, members)| {
            if let [only] = members[..] {
                return proposals[only].clone();
            }
            let base = &proposals[members[0]].record;
            let lo = members
                .iter()
                .map(|&m| *proposals[m].record.lo)
                .fold(f64::INFINITY, f64::min);
            let hi = members
                .iter()
                .map(|&m| *proposals[m].record.hi)
                .fold(f64::NEG_INFINITY, f64::max);
            let spanned = Slot {
                width_axis: base.width_axis,
                long_axis: base.long_axis,
                width: base.width,
                length: round_measurement(hi - lo, 2),
                w_center: base.w_center,
                lo: lo.into(),
                hi: hi.into(),
                d_lo: base.d_lo,
                d_hi: base.d_hi,
                body_key: Some(Vec::new().into()),
                end_radius: None,
                corner_radius: None,
                walls: Default::default(),
            };
            let members: Vec<&Proposal<Slot>> = members.iter().map(|&m| &proposals[m]).collect();
            combine(spanned, &members)
        })
        .collect();
    out.sort_by(|a, b| width_then_centre(&a.record, &b.record));
    out
}
}

internal_entry! {
/// Every solid's proposals, each record given its solid's body key (ambiguous keys `None`),
/// in (width, centre) order (`_body_scoped_proposals` and the sort its callers apply). A
/// compound is scanned per solid, so faces of separate bodies never combine into one recess.
pub fn body_scoped<R: Recess, E>(
    ctx: &Context<'_>,
    mut scan: impl FnMut(&Context<'_>, usize) -> Result<Vec<Proposal<R>>, E>,
) -> Result<Vec<Proposal<R>>, E> {
    let keys = ctx.body_keys(false);
    let mut out = Vec::new();
    for (solid, key) in keys.into_iter().enumerate() {
        for mut proposal in scan(ctx, solid)? {
            proposal.record.set_body_key(key.clone());
            out.push(proposal);
        }
    }
    out.sort_by(|a, b| width_then_centre(&a.record, &b.record));
    Ok(out)
}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(x: f64, y: f64) -> Slot {
        Slot {
            width_axis: 'x',
            long_axis: 'y',
            width: 2.0,
            length: 4.0,
            w_center: x.into(),
            lo: (y - 2.0).into(),
            hi: (y + 2.0).into(),
            d_lo: 0.0.into(),
            d_hi: 1.0.into(),
            body_key: None,
            end_radius: None,
            corner_radius: None,
            walls: Default::default(),
        }
    }

    #[test]
    fn only_join_collinear_arms_when_the_gap_clears_the_wall() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/rejected_bored_box.step");
        let part = crate::kernel::read_step_file(&path).unwrap();
        let ctx = Context::new(&part);
        let count = |y: f64| {
            let arms = vec![Proposal::new(slot(0., -y)), Proposal::new(slot(0., y))];
            collapse_collinear_proposals(&ctx, 0, arms).len()
        };
        // A gap from -2 to 2 lies inside the bore. From -8 to 8 it crosses the wall.
        assert_eq!(count(4.0), 1);
        assert_eq!(count(10.0), 2);
    }

    #[test]
    fn equal_width_recess_order_ignores_roundoff_in_a_tied_coordinate() {
        for noise in [-1e-12, 0.0, 1e-12] {
            let a = slot(noise, 10.0);
            let b = slot(-noise, 20.0);
            assert_eq!(width_then_centre(&a, &b), Ordering::Less);
            assert_eq!(width_then_centre(&b, &a), Ordering::Greater);
        }
    }
}

#[cfg(test)]
mod role_motion_tests {
    use super::*;
    #[test]
    fn equal_width_crossing_boxes_refuse_after_motion_and_proposal_permutation() {
        for [x, y, z] in [
            [0, 1, 2],
            [1, 0, 2],
            [2, 1, 0],
            [0, 2, 1],
            [1, 2, 0],
            [2, 0, 1],
        ] {
            for shift in [0., 123.456] {
                let slot = |w, l| Slot {
                    width_axis: ['x', 'y', 'z'][w],
                    long_axis: ['x', 'y', 'z'][l],
                    width: 2.,
                    length: 6.,
                    w_center: shift.into(),
                    lo: (shift - 3.).into(),
                    hi: (shift + 3.).into(),
                    d_lo: (shift - 1.).into(),
                    d_hi: (shift + 1.).into(),
                    body_key: None,
                    end_radius: None,
                    corner_radius: None,
                    walls: Default::default(),
                };
                let mut proposals = vec![Proposal::new(slot(x, y)), Proposal::new(slot(y, x))];
                // Two equal 2x6 arms of a plus-shaped void have no unique single-box record.
                proposals[0].planar = BTreeSet::from([9, 10]);
                proposals[1].planar = BTreeSet::from([1, 2]);
                assert!(merge_proposals(proposals.clone()).is_empty(), "depth {z}");
                proposals.reverse();
                assert!(merge_proposals(proposals).is_empty());
            }
        }
    }
}

#[cfg(test)]
mod depth_tie_tests {
    use super::*;
    #[test]
    fn equal_width_roles_choose_the_unique_shallow_depth_after_motion_and_permutation() {
        for [x, y, z] in [
            [0, 1, 2],
            [1, 0, 2],
            [2, 1, 0],
            [0, 2, 1],
            [1, 2, 0],
            [2, 0, 1],
        ] {
            for shift in [0., 123.456] {
                let slot = |w: usize, l: usize, run: f64, depth: f64| Slot {
                    width_axis: ['x', 'y', 'z'][w],
                    long_axis: ['x', 'y', 'z'][l],
                    width: 2.,
                    length: run,
                    w_center: shift.into(),
                    lo: (shift - run / 2.).into(),
                    hi: (shift + run / 2.).into(),
                    d_lo: (shift - depth / 2.).into(),
                    d_hi: (shift + depth / 2.).into(),
                    body_key: None,
                    end_radius: None,
                    corner_radius: None,
                    walls: Default::default(),
                };
                let mut proposals = vec![
                    Proposal::new(slot(x, y, 2., 6.)),
                    Proposal::new(slot(y, z, 6., 1.)),
                ];
                for _ in 0..2 {
                    let result = merge_proposals(proposals.clone());
                    assert_eq!(result.len(), 1);
                    assert_eq!(result[0].record.depth_axis(), x);
                    assert_eq!(*result[0].record.d_hi - *result[0].record.d_lo, 1.);
                    proposals.reverse();
                }
            }
        }
    }
}
