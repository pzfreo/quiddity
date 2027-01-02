//! Closed prismatic rings of planar walls (`quiddity._rings`): finding them, measuring them, and
//! asking what caps them.
//!
//! A ring is a cycle of planar faces whose spans along one principal axis all agree, each
//! meeting exactly two others: the walls of a constant-cross-section void running along that
//! axis. What caps its ends decides the feature: neither end is a passage, one a pocket with a
//! floor, both an enclosed cavity. Nothing here decides what a ring is; a recogniser reads the
//! shape, span and caps.

use std::collections::BTreeSet;

use super::Context;
use super::edge_open::SPAN_EPS;
use super::graph::{is_planar, normal, span};
use super::policy::AXIS_ZERO_COS;
use super::section_passages::{cut_walls, goes_on, round_cuts};
use super::sections::{LocalFrame, V2};
use crate::kernel::classify::{Classifier, State};
use crate::kernel::geom::{Bounds, COORD_FLOOR, Curve};
use crate::kernel::py;
use crate::kernel::volume::{common_volume_despite_unread_faces as common_volume, probe_volume};

/// One closed ring (`Ring`): its walls, its cross-section corners in the two axes other than
/// `axis` (canonical: anticlockwise from the least corner), its span along `axis`, and the
/// neighbouring faces that fill each end.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Ring {
    /// The walls, ascending.
    pub nodes: Vec<usize>,
    pub section: Vec<V2>,
    pub axis: usize,
    pub low: f64,
    pub high: f64,
    /// The faces closing the low and the high end.
    pub cap_nodes: (BTreeSet<usize>, BTreeSet<usize>),
}

impl Ring {
    /// Whether each end is capped (`Ring.caps`).
    pub fn caps(&self) -> (bool, bool) {
        (!self.cap_nodes.0.is_empty(), !self.cap_nodes.1.is_empty())
    }
}

/// The two axes other than *axis*, in order.
fn others(axis: usize) -> [usize; 2] {
    match axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    }
}

internal_entry! {
/// Every closed prismatic ring bounding a void, on any principal axis (`rings`), whatever caps
/// it: axis by axis, each axis's rings by their least wall. Rings bounding material (a prism
/// seen from outside) are not returned.
pub fn rings(ctx: &Context<'_>) -> Vec<Ring> {
    let part = ctx.part;
    let planar: Vec<(usize, Option<[f64; 3]>)> = (0..part.faces.len())
        .filter(|&f| is_planar(part, f))
        .map(|f| (f, normal(part, f)))
        .collect();
    let cuts = round_cuts(part);
    let mut out = Vec::new();
    for axis in 0..3 {
        // Strips of a wall that only a round cut parts (#714): none in most parts.
        let mut run = [0.0; 3];
        run[axis] = 1.0;
        let parted: BTreeSet<(usize, usize)> = match LocalFrame::canonical(run, [0.0; 3]) {
            Ok(frame) if !cuts.is_empty() => {
                let pairs = cut_walls(part, &cuts, &frame).into_iter();
                pairs.map(|(pair, _)| pair).collect()
            }
            _ => BTreeSet::new(),
        };
        let walls: Vec<usize> = planar
            .iter()
            .filter(|(_, n)| n.is_some_and(|n| n[axis].abs() <= AXIS_ZERO_COS))
            .map(|&(f, _)| f)
            .collect();
        let mut adjacent: Vec<BTreeSet<usize>> = walls
            .iter()
            .map(|&w| part.neighbours(w).into_iter().collect())
            .collect();
        for &(a, b) in &parted {
            // A strip that meets a wall on both sides is in a ring of its own.
            let open = |i: usize| {
                let own = span(part, walls[i], axis);
                let beside = adjacent[i].iter().filter(|n| walls.binary_search(n).is_ok());
                let level = beside.filter(|&&n| {
                    let other = span(part, n, axis);
                    (own.0 - other.0).abs() <= SPAN_EPS && (own.1 - other.1).abs() <= SPAN_EPS
                });
                level.count() < 2
            };
            if let (Ok(i), Ok(j)) = (walls.binary_search(&a), walls.binary_search(&b))
                && open(i)
                && open(j)
            {
                adjacent[i].insert(b);
                adjacent[j].insert(a);
            }
        }
        let at = |node: usize| walls.binary_search(&node).expect("a wall");
        let shares_a_span = |a: usize, b: usize| {
            #[cfg(test)]
            tests::PAIR_TESTS.set(tests::PAIR_TESTS.get() + 1);
            if !adjacent[at(a)].contains(&b) {
                return false;
            }
            let (sa, sb) = (span(part, a, axis), span(part, b, axis));
            (sa.0 - sb.0).abs() <= SPAN_EPS && (sa.1 - sb.1).abs() <= SPAN_EPS
        };
        for ring in components(&walls, &adjacent, shares_a_span) {
            let members: BTreeSet<usize> = ring.iter().copied().collect();
            if ring.len() < 3
                || ring
                    .iter()
                    .any(|&n| adjacent[at(n)].intersection(&members).count() != 2)
            {
                continue; // a ring closes; a chain of walls does not
            }
            let Some(section) = cut_section(ctx, &ring, &members, axis, &parted) else {
                continue; // the walls do not meet in a simple prismatic polygon
            };
            let spans: Vec<(f64, f64)> = ring.iter().map(|&n| span(part, n, axis)).collect();
            let low = spans.iter().map(|s| s.0).fold(f64::INFINITY, f64::min);
            let high = spans.iter().map(|s| s.1).fold(f64::NEG_INFINITY, f64::max);
            if !is_void(ctx.classifier(), &section, axis, low, high) {
                continue;
            }
            // Over a cut the walls don't meet: nothing may stand in the whole ring, not only midway.
            let over_a_cut =
                (parted.iter()).any(|(a, b)| members.contains(a) && members.contains(b));
            if over_a_cut
                && !is_empty(ctx, part.faces[ring[0]].solid, &section, axis, (low, high))
            {
                continue;
            }
            // Asked of the walls' own solid: another one may lie against them. Walls of no solid
            // tell nothing, and their ring stays.
            let own = part.faces[ring[0]].solid.map(|s| ctx.solid_classifier(s));
            if own.is_some_and(|own| is_outside(own, &section, axis, low, high)) {
                continue; // of a rim or a tube, whatever is cut into it (#977)
            }
            let mut cap_nodes = capped_ends(ctx, &ring, &members, axis, low, high);
            if over_a_cut {
                // Another strip of a wall that goes on from the ring is no cap of it.
                let along = |f: &usize| {
                    is_planar(part, *f)
                        && normal(part, *f).is_some_and(|n| n[axis].abs() <= AXIS_ZERO_COS)
                };
                cap_nodes.0.retain(|f| !along(f));
                cap_nodes.1.retain(|f| !along(f));
                if goes_on(part, &members)
                    || !is_open_or_floored(ctx, &ring, &section, axis, (low, high), &cap_nodes)
                {
                    continue;
                }
            }
            out.push(Ring {
                nodes: ring,
                section,
                axis,
                low,
                high,
                cap_nodes,
            });
        }
    }
    out
}
}

/// The components of *items* under the symmetric relation *joined* (`connected_components`),
/// each ascending, by their least member, so both orders are deterministic.
fn components(
    items: &[usize],
    adjacent: &[BTreeSet<usize>],
    joined: impl Fn(usize, usize) -> bool,
) -> Vec<Vec<usize>> {
    let mut unseen: BTreeSet<usize> = items.iter().copied().collect();
    let mut out = Vec::new();
    while let Some(start) = unseen.pop_first() {
        let mut component = vec![start];
        let mut frontier = vec![start];
        while let Some(current) = frontier.pop() {
            let Ok(i) = items.binary_search(&current) else {
                continue;
            };
            let attached: Vec<usize> = adjacent[i]
                .intersection(&unseen)
                .copied()
                .filter(|&o| joined(current, o))
                .collect();
            for o in attached {
                unseen.remove(&o);
                component.push(o);
                frontier.push(o);
            }
        }
        component.sort_unstable();
        out.push(component);
    }
    out
}

/// The ring's corners walked around it, canonical, or `None` when they are not a simple
/// polygon (`_cross_section`). Each corner is the middle, across the run, of the box of the
/// edges two consecutive walls share.
pub(crate) fn cross_section(
    ctx: &Context<'_>,
    ring: &[usize],
    members: &BTreeSet<usize>,
    axis: usize,
) -> Option<Vec<V2>> {
    cut_section(ctx, ring, members, axis, &BTreeSet::new())
}

/// [`cross_section`] where the walls of each pair in *parted* go on from one another over a cut,
/// without a corner.
fn cut_section(
    ctx: &Context<'_>,
    ring: &[usize],
    members: &BTreeSet<usize>,
    axis: usize,
    parted: &BTreeSet<(usize, usize)>,
) -> Option<Vec<V2>> {
    let over_a_cut = |a: usize, b: usize| parted.contains(&(a.min(b), a.max(b)));
    let part = ctx.part;
    let first = *ring.first()?;
    if ring.len() < 3 || members.len() != ring.len() || !members.contains(&first) {
        return None;
    }
    let mut order = vec![first];
    let mut seen: BTreeSet<usize> = [first].into();
    while order.len() < ring.len() {
        // Degree two alone also admits several disconnected cycles. A recovery region can
        // join those cycles through its floor, without joining their wall graphs.
        let last = *order.last()?;
        let beside = part.neighbours(last).into_iter();
        let step = beside
            .chain(members.iter().copied().filter(|&n| over_a_cut(last, n)))
            .find(|n| members.contains(n) && !seen.contains(n))?;
        seen.insert(step);
        order.push(step);
    }
    let last = *order.last()?;
    if !part.neighbours(last).contains(&first) && !over_a_cut(last, first) {
        return None;
    }
    let [a0, a1] = others(axis);
    let corners: Vec<V2> = (0..order.len())
        .filter(|&at| !over_a_cut(order[at], order[(at + 1) % order.len()]))
        .map(|at| {
            let mut b = Bounds::empty();
            for e in part.shared_edges(order[at], order[(at + 1) % order.len()]) {
                // A line is boxed as OpenCascade boxes it, by the line's own points at its two
                // ends: the file's vertices can sit off it by round-off (808.step: 6e-17 across
                // the run), which moves the corner and with it the void probe's point.
                let edge = &part.edges[e];
                match edge.curve {
                    Curve::Line { .. } => [edge.start, edge.end]
                        .iter()
                        .for_each(|&p| b.add(edge.curve.value(edge.curve.parameter(p)))),
                    _ => edge.samples.iter().for_each(|p| b.add(*p)),
                }
            }
            [0.5 * (b.min[a0] + b.max[a0]), 0.5 * (b.min[a1] + b.max[a1])]
        })
        .collect();
    canonical(corners)
}

/// One walk per shape (`_canonical`): anticlockwise from the lexicographically least corner;
/// `None` for a repeated corner or collinear corners.
pub(crate) fn canonical(mut corners: Vec<V2>) -> Option<Vec<V2>> {
    let count = corners.len();
    if (0..count).any(|i| corners[..i].contains(&corners[i])) {
        return None; // two walls meeting at one point is not a simple polygon
    }
    let twice_area = py::sum((0..count).map(|at| {
        let next = corners[(at + 1) % count];
        corners[at][0] * next[1] - next[0] * corners[at][1]
    }));
    if twice_area.abs() <= SPAN_EPS {
        return None; // degenerate: the corners are collinear
    }
    if twice_area < 0.0 {
        corners.reverse();
    }
    // Least first along u, then v, with u equal within the coordinate floor: corners that share
    // a u exactly in one placement differ there by round-off in another, and an exact order
    // would then start the walk at the other one (#503).
    let start = (1..count).fold(0, |best, at| {
        let ([u, v], [bu, bv]) = (corners[at], corners[best]);
        if u < bu - COORD_FLOOR || ((u - bu).abs() <= COORD_FLOOR && v < bv) {
            at
        } else {
            best
        }
    });
    corners.rotate_left(start);
    Some(corners)
}

internal_entry! {
/// The polygon's area centroid (`_centroid`).
pub fn centroid(section: &[V2]) -> V2 {
    let count = section.len();
    let (mut twice_area, mut across, mut along) = (0.0, 0.0, 0.0);
    for at in 0..count {
        let [u0, v0] = section[at];
        let [u1, v1] = section[(at + 1) % count];
        let cross = u0 * v1 - u1 * v0;
        twice_area += cross;
        across += (u0 + u1) * cross;
        along += (v0 + v1) * cross;
    }
    [across / (3.0 * twice_area), along / (3.0 * twice_area)]
}
}

internal_entry! {
/// A point proved inside the cross-section (`_interior_point`): the centroid of the ear at the
/// lowest corner when no other corner intrudes into it, else the midpoint of the diagonal to
/// the intruder farthest from the ear's chord. The centroid will not do: a concave section's
/// can lie in the material.
pub fn interior_point(section: &[V2]) -> V2 {
    let count = section.len();
    let at = (1..count).fold(0, |best, k| {
        let key = |i: usize| [section[i][1], section[i][0]];
        if py::tuple_order(&key(k), &key(best)).is_lt() {
            k
        } else {
            best
        }
    });
    let ear = [(at + count - 1) % count, at, (at + 1) % count];
    let (before, corner, after) = (section[ear[0]], section[ear[1]], section[ear[2]]);
    let intruders: Vec<V2> = (0..count)
        .filter(|k| !ear.contains(k) && within(section[*k], before, corner, after))
        .map(|k| section[k])
        .collect();
    if intruders.is_empty() {
        return [
            (before[0] + corner[0] + after[0]) / 3.0,
            (before[1] + corner[1] + after[1]) / 3.0,
        ];
    }
    let deepest = intruders[py::first_max(&intruders, |p| turn(before, after, *p).abs())];
    [
        0.5 * (corner[0] + deepest[0]),
        0.5 * (corner[1] + deepest[1]),
    ]
}
}

fn turn(a: V2, b: V2, c: V2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Is *point* inside or on triangle *a*, *b*, *c*? (`_within`)
fn within(point: V2, a: V2, b: V2, c: V2) -> bool {
    let turns = [turn(a, b, point), turn(b, c, point), turn(c, a, point)];
    turns.iter().all(|&t| t >= 0.0) || turns.iter().all(|&t| t <= 0.0)
}

/// Do a ring's walls have their material within the cross-section and air around it, as the outside
/// of a rim has? A point inside that ring can still be empty, where it lies in an opening (#977).
/// Some place beside the walls must say so, and none the opposite: a real pocket weighs more. Which
/// way the faces look isn't asked, for a solid can be stored inside out.
fn is_outside(
    classifier: &Classifier<'_>,
    section: &[V2],
    axis: usize,
    low: f64,
    high: f64,
) -> bool {
    let [a0, a1] = others(axis);
    let mut told = false;
    for at in 0..section.len() {
        let (a, b) = (section[at], section[(at + 1) % section.len()]);
        let (d, long) = ([b[0] - a[0], b[1] - a[1]], (b[0] - a[0]).hypot(b[1] - a[1]));
        if long <= SPAN_EPS {
            continue;
        }
        let step = (0.01 / long).min(1e-3);
        for t in [0.5, 0.23, 0.81] {
            // Anticlockwise, so the section lies on a side's left.
            let beside = |off: f64| {
                let mut point = [0.0; 3];
                point[axis] = 0.5 * (low + high);
                point[a0] = a[0] + t * d[0] - off * d[1];
                point[a1] = a[1] + t * d[1] + off * d[0];
                classifier.classify(point)
            };
            match (beside(step), beside(-step)) {
                (State::Out, State::In) => return false,
                (State::In, State::Out) => told = true,
                _ => {}
            }
        }
    }
    told
}

/// Is the ring's interior empty rather than a prism of material (`_is_void`)? Only a clean
/// `OUT` at a point proved inside the section, halfway along the span, counts: `ON` and
/// `UNKNOWN` fail closed. *classifier* is the whole part's, or one solid's where the caller
/// asks of that solid alone (prismatic pockets).
pub(crate) fn is_void(
    classifier: &Classifier<'_>,
    section: &[V2],
    axis: usize,
    low: f64,
    high: f64,
) -> bool {
    let [a0, a1] = others(axis);
    let inside = interior_point(section);
    let mut point = [0.0; 3];
    point[axis] = 0.5 * (low + high);
    point[a0] = inside[0];
    point[a1] = inside[1];
    classifier.classify(point) == State::Out
}

/// Whether each end of a ring over a cut is open over the whole section, or has a flat floor: then the
/// ring is as deep as the recess. One that ends at a round or a chamfer, or has only a ledge there,
/// isn't.
fn is_open_or_floored(
    ctx: &Context<'_>,
    ring: &[usize],
    section: &[V2],
    axis: usize,
    (low, high): (f64, f64),
    caps: &(BTreeSet<usize>, BTreeSet<usize>),
) -> bool {
    const BEYOND: f64 = 0.01;
    let part = ctx.part;
    let solid = part.faces[ring[0]].solid;
    let level = |f: usize| {
        is_planar(part, f) && normal(part, f).is_some_and(|n| n[axis].abs() >= 1.0 - AXIS_ZERO_COS)
    };
    let ends = [
        (&caps.0, (low - BEYOND, low)),
        (&caps.1, (high, high + BEYOND)),
    ];
    ends.into_iter().all(|(caps, beyond)| {
        if caps.is_empty() {
            return is_empty(ctx, solid, section, axis, beyond);
        }
        let beside = |&n: &usize| part.neighbours(n).into_iter().any(|f| caps.contains(&f));
        caps.iter().all(|&f| level(f)) && ring.iter().all(beside)
    })
}

/// Whether the whole ring holds no material of its solid.
fn is_empty(
    ctx: &Context<'_>,
    solid: Option<usize>,
    section: &[V2],
    axis: usize,
    (low, high): (f64, f64),
) -> bool {
    let (Some(solid), Some(prism)) = (
        solid,
        super::prismatic_pockets::section_prism(section, axis, low, high),
    ) else {
        return false;
    };
    common_volume(ctx.solid_classifier(solid), &prism)
        .zip(probe_volume(&prism))
        .is_some_and(|(filled, whole)| filled <= 1e-9 * whole)
}

/// The neighbouring faces that close each end of the ring (`_capped_ends`): any face, of any
/// surface type, reaching an end of the span and lying within the ring's cross-section box. An
/// end face the ring is punched through extends past it and does not cap it.
pub(crate) fn capped_ends(
    ctx: &Context<'_>,
    ring: &[usize],
    members: &BTreeSet<usize>,
    axis: usize,
    low: f64,
    high: f64,
) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let part = ctx.part;
    let others = others(axis);
    let ring_low = others.map(|a| {
        ring.iter()
            .map(|&n| span(part, n, a).0)
            .fold(f64::INFINITY, f64::min)
    });
    let ring_high = others.map(|a| {
        ring.iter()
            .map(|&n| span(part, n, a).1)
            .fold(f64::NEG_INFINITY, f64::max)
    });
    let mut caps = (BTreeSet::new(), BTreeSet::new());
    for &node in ring {
        for other in part.neighbours(node) {
            if members.contains(&other) {
                continue;
            }
            let end = span(part, other, axis);
            let near_low = (end.0 - low).abs() <= SPAN_EPS || (end.1 - low).abs() <= SPAN_EPS;
            let near_high = (end.0 - high).abs() <= SPAN_EPS || (end.1 - high).abs() <= SPAN_EPS;
            if !(near_low || near_high) {
                continue;
            }
            if others.iter().enumerate().all(|(k, &a)| {
                let s = span(part, other, a);
                s.0 >= ring_low[k] - SPAN_EPS && s.1 <= ring_high[k] + SPAN_EPS
            }) {
                if near_low {
                    caps.0.insert(other);
                }
                if near_high {
                    caps.1.insert(other);
                }
            }
        }
    }
    caps
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::features::support_patches::ruled_prism;
    use crate::kernel::brep::{Part, Solid};

    thread_local! {
        pub(super) static PAIR_TESTS: Cell<usize> = const { Cell::new(0) };
    }

    fn separate_cubes(count: usize) -> Part {
        let (mut faces, mut edges, mut solids) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..count {
            let x = 3.0 * k as f64;
            let low = [
                [x, 0.0, 0.0],
                [x + 1.0, 0.0, 0.0],
                [x + 1.0, 1.0, 0.0],
                [x, 1.0, 0.0],
            ];
            let high = low.map(|[px, py, _]| [px, py, 1.0]);
            let cube = ruled_prism(&low, &high).unwrap();
            let (face_base, edge_base, vertex_base) = (faces.len(), edges.len(), 8 * k);
            for mut edge in cube.edges {
                edge.vertices = (edge.vertices.0 + vertex_base, edge.vertices.1 + vertex_base);
                edges.push(edge);
            }
            for mut face in cube.faces {
                face.solid = Some(k);
                for lp in &mut face.loops {
                    for (e, _) in &mut lp.edges {
                        *e += edge_base;
                    }
                }
                faces.push(face);
            }
            solids.push(Solid::new((face_base..faces.len()).collect()));
        }
        Part::new(faces, edges, solids)
    }

    #[test]
    fn ring_components_test_only_neighbouring_walls_and_keep_order() {
        let count_tests = |n: usize| {
            let part = separate_cubes(n);
            PAIR_TESTS.set(0);
            assert!(rings(&Context::new(&part)).is_empty());
            PAIR_TESTS.get()
        };
        // Each cube's four walls per axis walk three undirected edges: nine pair tests per cube.
        assert_eq!(count_tests(16), 16 * 9);
        assert_eq!(count_tests(64), 64 * 9);

        // Disconnected cycles, non-wall neighbours and adjacent walls whose spans disagree keep
        // the exact order and content an all-pairs scan gives.
        let items = [2, 5, 7, 11, 13, 19, 23];
        let adjacent: Vec<BTreeSet<usize>> = vec![
            [1, 7, 13, 99].into(),
            [11, 19].into(),
            [2, 13, 23].into(),
            [5, 19].into(),
            [2, 7].into(),
            [5, 11].into(),
            [7, 40].into(),
        ];
        let span_group = |n: usize| usize::from(n == 23);
        let joined = |a: usize, b: usize| {
            let i = items.binary_search(&a).unwrap();
            adjacent[i].contains(&b) && span_group(a) == span_group(b)
        };
        assert_eq!(
            components(&items, &adjacent, joined),
            vec![vec![2, 7, 13], vec![5, 11, 19], vec![23]],
        );

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/golden_triangular_and_hex_pockets.step");
        let part = crate::read_step_file(&path)
            .unwrap()
            .into_recognition_part();
        let found = rings(&Context::new(&part));
        assert_eq!(found.len(), 3);
        for ring in &found {
            assert!(ring.nodes.windows(2).all(|w| w[0] < w[1]));
        }
        assert!(
            found
                .windows(2)
                .all(|w| (w[0].axis, w[0].nodes[0]) < (w[1].axis, w[1].nodes[0]))
        );
    }

    #[test]
    fn canonical_refuses_repeated_and_collinear_corners() {
        assert_eq!(canonical(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 0.0]]), None);
        assert_eq!(canonical(vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]), None);
        assert_eq!(
            canonical(vec![[1.0, 1.0], [0.0, 0.0], [1.0, 0.0]]),
            Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]])
        );
    }

    fn winds_around(polygon: &[V2], point: V2) -> bool {
        let mut inside = false;
        for at in 0..polygon.len() {
            let ([ux, uy], [vx, vy]) = (polygon[at], polygon[(at + 1) % polygon.len()]);
            if (uy > point[1]) != (vy > point[1]) {
                let crossing = ux + (point[1] - uy) * (vx - ux) / (vy - uy);
                if point[0] < crossing {
                    inside = !inside;
                }
            }
        }
        inside
    }

    #[test]
    fn interior_point_is_inside_convex_and_concave_sections() {
        let triangle = [[-8.0, -6.0], [8.0, -6.0], [0.0, 8.0]];
        let u_shape = [
            [-15.0, -15.0],
            [15.0, -15.0],
            [15.0, 15.0],
            [9.0, 15.0],
            [9.0, -9.0],
            [-9.0, -9.0],
            [-9.0, 15.0],
            [-15.0, 15.0],
        ];
        assert!(winds_around(&triangle, interior_point(&triangle)));
        assert!(winds_around(&u_shape, interior_point(&u_shape)));
        assert!(!winds_around(&u_shape, centroid(&u_shape)));
    }
}
