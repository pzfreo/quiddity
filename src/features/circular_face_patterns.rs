//! Circular face patterns (`quiddity.circular_face_patterns`): connected groups of a solid's
//! faces that repeat under rotation about an axis, proven by comparing the groups' sampled
//! surfaces rather than their face counts (STEP can split one blade differently at a seam).
//!
//! The exact surfaces are sampled (`kernel::cloud`), not meshes, so `fit_error` — a
//! sampling-dependent bound, not a measurement — follows that sampling.

use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};

use serde::Serialize;

use super::Context;
use super::evidence::{self, EvidenceError, Occurrence};
use super::placed::{Grid, Placed};
use crate::kernel::brep::Part;
use crate::kernel::cloud::{FaceProbe, fit_distance, quantile99};
use crate::kernel::geom::{COORD_FLOOR, Surface, V3, add, cross, scale, sub};
use crate::kernel::py;

const MIN_COUNT: usize = 3;
const MAX_COUNT: usize = 16;
const MAX_FACES: usize = 300;
const MAX_CLOUD_POINTS: usize = 1_000_000;
const MESH_DEFLECTION_FRAC: f64 = 0.0025;
const MATCH_DEFLECTIONS: f64 = 2.5;
const GROUP_AREA_FRAC: f64 = 0.005;
const CENTRAL_CENTRE_FRAC: f64 = 0.01;
const AXIS_LINE_FRAC: f64 = 0.0001;
/// Face angles this close, in radians, are one angle but for rounding: no cut between them.
const SAME_ANGLE: f64 = 1e-7;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct CircularFacePattern {
    /// Reference position on the fitted axis. A planar trial may use unmeasured areas.
    pub axis_origin: Placed<V3>,
    pub axis_direction: V3,
    pub count: usize,
    pub pitch_degrees: f64,
    pub seed_index: usize,
    pub fit_error: f64,
}

impl CircularFacePattern {
    /// The fields in the order the records are compared by.
    fn sort_key(&self) -> Vec<f64> {
        let mut key = self.axis_origin.to_vec();
        key.extend(self.axis_direction);
        key.extend([
            self.count as f64,
            self.pitch_degrees,
            self.seed_index as f64,
            self.fit_error,
        ]);
        key
    }
}

internal_entry! {
/// `recognise_circular_face_patterns`.
pub fn recognise_circular_face_patterns(part: &Part) -> Vec<CircularFacePattern> {
    super::records(discover(&Context::new(part)))
}
}

internal_entry! {
/// The evidence path: each pattern with all its groups' faces.
pub fn discover_verified(
    ctx: &Context<'_>,
) -> Result<Vec<Occurrence<CircularFacePattern>>, EvidenceError> {
    evidence::verified(ctx.part, discover(ctx))
}
}

#[derive(Clone, Copy)]
struct Axis {
    origin: V3,
    direction: V3,
    score: f64,
}

struct FaceFact {
    face: usize,
    centre: V3,
    area: f64,
    kind: &'static str,
    axis: Option<Axis>,
}

/// `_face_axis`: a cylinder's or torus's axis, pointing along its dominant component.
fn face_axis(part: &Part, face: usize, area: f64) -> Option<Axis> {
    let frame = match &part.faces[face].surface {
        Surface::Cylinder { frame, .. } | Surface::Torus { frame, .. } => frame,
        _ => return None,
    };
    let mut direction = py::unit(frame.z)?;
    let dominant = py::first_max(&direction, |c| c.abs());
    if direction[dominant] < 0.0 {
        direction = scale(direction, -1.0);
    }
    Some(Axis {
        origin: frame.origin,
        direction,
        score: area,
    })
}

fn same_axis(a: &Axis, b: &Axis, part_scale: f64) -> bool {
    py::dot(&a.direction, &b.direction).abs() > 1.0 - 1e-8
        && length(cross(sub(a.origin, b.origin), a.direction))
            <= COORD_FLOOR.max(part_scale * AXIS_LINE_FRAC)
}

/// `_length`: a plain square root of the exactly rounded dot product.
fn length(v: V3) -> f64 {
    py::dot(&v, &v).sqrt()
}

/// `_axes`: the face axes merged by line and ranked by the area on them (at most four), or the
/// world axes through the centre when no face has one; each moved to pass nearest the centre.
fn axes(facts: &[FaceFact], centre: V3, part_scale: f64) -> Vec<Axis> {
    let mut merged: Vec<Axis> = Vec::new();
    for axis in facts.iter().filter_map(|f| f.axis) {
        match merged.iter_mut().find(|m| same_axis(m, &axis, part_scale)) {
            Some(m) => m.score += axis.score,
            None => merged.push(axis),
        }
    }
    // A stable sort on the negated score.
    merged.sort_by(|a, b| (-a.score).total_cmp(&-b.score));
    // A four-axis budget may not select the first of equally scored physical axes.
    if merged.len() > 4 && merged[3].score == merged[4].score {
        // Only the cutoff group is ambiguous. Higher-supported axes remain valid trials;
        // refusing the entire list would lose a uniquely supported principal pattern.
        let cutoff = merged[3].score;
        merged.retain(|a| a.score > cutoff);
    } else {
        merged.truncate(4);
    }
    if merged.is_empty() {
        // Trial directions must come from the part, rather than three caller-space axes.
        return Vec::new();
    }
    merged
        .into_iter()
        .map(|a| Axis {
            origin: add(
                a.origin,
                scale(a.direction, py::dot(&sub(centre, a.origin), &a.direction)),
            ),
            ..a
        })
        .collect()
}

/// A reading's face groups, each sorted.
type Groups = Vec<Vec<usize>>;

/// `_basis`: two directions completing the axis to a right-handed frame.
fn basis(direction: V3) -> Option<(V3, V3)> {
    let smallest = py::first_min(&direction, |c| c.abs());
    let mut reference = [0.0; 3];
    reference[smallest] = 1.0;
    let first = py::unit(cross(direction, reference))?;
    Some((first, cross(direction, first)))
}

fn angle(centre: V3, axis: &Axis, (b0, b1): (V3, V3)) -> f64 {
    let offset = sub(centre, axis.origin);
    py::modulo(py::dot(&offset, &b1).atan2(py::dot(&offset, &b0)), TAU)
}

fn connected(part: &Part, group: &BTreeSet<usize>) -> bool {
    let Some(&first) = group.iter().next() else {
        return false;
    };
    let mut reached = BTreeSet::from([first]);
    let mut pending = vec![first];
    while let Some(f) = pending.pop() {
        for n in part.neighbours(f) {
            if group.contains(&n) && reached.insert(n) {
                pending.push(n);
            }
        }
    }
    reached.len() == group.len()
}

/// `_groups`: each way of splitting the moving faces into *count* sectors (phases midway
/// between the faces' distinct angular residues) whose groups have matching areas, per surface kind
/// too, and are each connected.
fn groups(
    part: &Part,
    facts: &[FaceFact],
    angles: &[f64],
    count: usize,
    excluded: &BTreeSet<usize>,
) -> Vec<Vec<BTreeSet<usize>>> {
    let moving: Vec<_> = facts
        .iter()
        .zip(angles.iter().copied())
        .filter(|(f, _)| !excluded.contains(&f.face))
        .collect();
    if moving.len() < count * 2 {
        return Vec::new();
    }
    let pitch = TAU / count as f64;
    let mut residues: Vec<f64> = moving.iter().map(|&(_, a)| py::modulo(a, pitch)).collect();
    residues.sort_by(f64::total_cmp);
    let phases = (0..residues.len()).filter_map(|i| {
        let next = residues.get(i + 1).copied().unwrap_or(residues[0] + pitch);
        (next - residues[i] > SAME_ANGLE).then_some((residues[i] + next) / 2.0)
    });
    let mut seen: BTreeSet<Vec<Vec<usize>>> = BTreeSet::new();
    let mut out = Vec::new();
    // Each solid is collected in increasing face order. Appending keeps
    // exactly the same summation order as iterating over the face sets.
    let mut sectors: Vec<Vec<&FaceFact>> = vec![Vec::new(); count];
    for phase in phases {
        for s in &mut sectors {
            s.clear();
        }
        for &(f, a) in &moving {
            // A hair below the phase rounds to a full turn, which is the first sector again.
            let index = (py::modulo(a - phase, TAU) / pitch) as usize % count;
            sectors[index].push(f);
        }
        if sectors.iter().any(|s| s.len() < 2) {
            continue;
        }
        let mut areas = [0.0; MAX_COUNT];
        for (area, sector) in areas.iter_mut().zip(&sectors) {
            *area = py::sum(sector.iter().map(|f| f.area));
        }
        let areas = &areas[..count];
        let mean = py::sum(areas.iter().copied()) / count as f64;
        if areas
            .iter()
            .any(|a| (a - mean).abs() > mean * GROUP_AREA_FRAC)
        {
            continue;
        }
        let identity: Groups = sectors
            .iter()
            .map(|s| s.iter().map(|f| f.face).collect())
            .collect();
        if !seen.insert(identity) {
            continue;
        }
        let kinds =
            |s: &[&FaceFact]| -> BTreeSet<&'static str> { s.iter().map(|f| f.kind).collect() };
        let area_of = |s: &[&FaceFact], kind: &str| {
            py::sum(s.iter().filter(|f| f.kind == kind).map(|f| f.area))
        };
        let first = &sectors[0];
        let first_kinds = kinds(first);
        let mismatched = sectors[1..].iter().any(|other| {
            first_kinds
                .union(&kinds(other))
                .any(|&k| (area_of(first, k) - area_of(other, k)).abs() > mean * GROUP_AREA_FRAC)
        });
        if mismatched {
            continue;
        }
        let groups: Vec<BTreeSet<_>> = sectors
            .iter()
            .map(|s| s.iter().map(|f| f.face).collect())
            .collect();
        if groups.iter().all(|g| connected(part, g)) {
            out.push(groups);
        }
    }
    out
}

/// Whether the 99th percentile of the points' distances is within *tolerance*. Points are
/// measured in a spread-out order, stopping once more than the top 1% are beyond it.
fn within_quantile(points: &[V3], tolerance: f64, distance: impl Fn(V3) -> f64) -> bool {
    let n = points.len();
    let beyond_allowed = n - ((n - 1) as f64 * 0.99).floor() as usize;
    // A stride coprime with n visits every point once.
    let stride = (1..)
        .map(|k| 7919 * k + 1)
        .find(|s| gcd(*s, n) == 1)
        .unwrap_or(1);
    let mut d = Vec::with_capacity(n);
    let mut beyond = 0;
    for i in 0..n {
        let x = distance(points[i * stride % n]);
        beyond += usize::from(x > tolerance);
        if beyond >= beyond_allowed {
            return false;
        }
        d.push(x);
    }
    quantile99(d) <= tolerance
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// `_rotated`: the points turned by *angle* about the axis.
fn rotated(points: &[V3], axis: &Axis, angle: f64) -> Vec<V3> {
    let (c, s) = (angle.cos(), angle.sin());
    let d = axis.direction;
    points
        .iter()
        .map(|&p| {
            let offset = sub(p, axis.origin);
            let parallel = scale(d, crate::kernel::geom::dot(offset, d));
            let transverse = sub(offset, parallel);
            add(
                add(add(axis.origin, parallel), scale(transverse, c)),
                scale(cross(d, transverse), s),
            )
        })
        .collect()
}

/// Face clouds sampled on first use, refusing past a total budget.
struct Clouds<'a> {
    part: &'a Part,
    deflection: f64,
    by_face: std::collections::HashMap<usize, Vec<V3>>,
    total: usize,
}

impl Clouds<'_> {
    fn get(&mut self, face: usize) -> Option<&[V3]> {
        if !self.by_face.contains_key(&face) {
            let cloud = self.part.face_cloud(face, self.deflection);
            self.total += cloud.len();
            if self.total > MAX_CLOUD_POINTS {
                return None;
            }
            self.by_face.insert(face, cloud);
        }
        self.by_face.get(&face).map(Vec::as_slice)
    }
}

/// Build the shared-edge graph for this solid alone. Avoid populating the
/// part-wide edge-to-face table just to reject a trial. Deduplicating (edge,
/// face) makes a seam count once. Multiple uses still connect every pair of
/// distinct incident faces, as in `Part::neighbours`.
fn adjacency(part: &Part, faces: &[usize]) -> Vec<Vec<usize>> {
    let mut uses = Vec::new();
    for (i, &face) in faces.iter().enumerate() {
        for lp in &part.faces[face].loops {
            uses.extend(lp.edges.iter().map(|&(edge, _)| (edge, i)));
        }
    }
    uses.sort_unstable();
    uses.dedup();
    let mut adjacent = vec![Vec::new(); faces.len()];
    for edge in uses.chunk_by(|a, b| a.0 == b.0) {
        for &(_, i) in edge {
            adjacent[i].extend(edge.iter().filter_map(|&(_, j)| (j != i).then_some(j)));
        }
    }
    for ns in &mut adjacent {
        ns.sort_unstable();
        ns.dedup();
    }
    adjacent
}

/// Each accepted sector contains both ends of some edge of the face graph.
/// Orient each edge towards the higher-degree face, breaking ties by index.
/// Its heads cover all edges. Disjoint sectors must use distinct heads, even
/// after some of the faces are removed as hubs. No minimum cover is needed.
fn sector_limit(adjacent: &[Vec<usize>]) -> usize {
    let heads = adjacent
        .iter()
        .enumerate()
        .filter(|&(i, ns)| ns.iter().any(|&j| (ns.len(), i) > (adjacent[j].len(), j)))
        .count();
    MAX_COUNT.min(adjacent.len() / 2).min(heads)
}

/// A bit for every sector that may contain a face as the phase sweeps
/// `[start, end]`. On either side of zero the actual sector calculation is
/// monotone. Split a wrap, keeping both endpoints. The extra bit at `count`
/// represents an index out of bounds due to rounding up at the seam.
fn possible_sectors(a: f64, start: f64, end: f64, pitch: f64, count: usize) -> u32 {
    let index = |x| (py::modulo(x, TAU) / pitch) as usize;
    let span = |lo, hi| (2u32 << hi) - (1u32 << lo);
    let (lo, hi) = (a - end, a - start);
    if lo < 0.0 && hi >= 0.0 {
        span(index(lo), count) | span(0, index(hi))
    } else {
        span(index(lo), index(hi))
    }
}

/// Try the necessary connectivity conditions before any surface distance
/// queries. A retained interval is only a possibility, never an acceptance.
/// Residue midpoints lie in `[0, pitch]`, except the wrap midpoint, bounded
/// above by (pitch + (pitch + pitch)) / 2. Use closed subintervals: making
/// them wider can miss a rejection but cannot rule out an actual partition.
fn can_connect(adjacent: &[Vec<usize>], angles: &[f64], central: &[bool], count: usize) -> bool {
    if angles.iter().any(|&a| !(0.0..TAU).contains(&a)) {
        return true;
    }
    let pitch = TAU / count as f64;
    let required = (1_u32 << count) - 1;
    let mut masks = [0_u32; MAX_FACES];
    let ends = [
        0.0,
        pitch * 0.25,
        pitch * 0.5,
        pitch * 0.75,
        pitch,
        pitch * 1.25,
        (pitch + (pitch + pitch)) / 2.0,
    ];
    ends.windows(2).any(|pair| {
        for (m, &a) in masks.iter_mut().zip(angles) {
            *m = possible_sectors(a, pair[0], pair[1], pitch, count);
        }
        let mut covered = 0;
        for (i, ns) in adjacent.iter().enumerate() {
            let shared = masks[i] & ns.iter().fold(0, |set, &j| set | masks[j]);
            // A non-central face must have a partner unless it can fall
            // outside the sector array. A central face might be fixed.
            if shared == 0 && !central[i] && masks[i] & !required == 0 {
                return false;
            }
            covered |= shared;
        }
        covered & required == required
    })
}

/// `_recognise_solid`: the first axis and count (most first) whose groups match after one
/// pitch, with the faces that turn onto themselves (hubs, bores) left out.
fn recognise_solid(
    part: &Part,
    solid: usize,
    faces: &[usize],
) -> Option<(CircularFacePattern, Vec<Vec<usize>>)> {
    if faces.len() < MIN_COUNT * 2 || faces.len() > MAX_FACES {
        return None;
    }
    let adjacent = adjacency(part, faces);
    let limit = sector_limit(&adjacent);
    if limit < MIN_COUNT {
        return None;
    }
    let bounds = part.solid_bounds(solid);
    let part_scale = bounds.max_extent();
    if part_scale <= COORD_FLOOR {
        return None;
    }
    let deflection = part_scale * MESH_DEFLECTION_FRAC;
    let tolerance = deflection * MATCH_DEFLECTIONS;
    // A face whose area cannot be integrated leaves the solid unread (not read as area 0).
    let mut facts: Vec<FaceFact> = faces
        .iter()
        .map(|&face| {
            let area = part.face_mass(face)?[0];
            Some(FaceFact {
                face,
                centre: part.face_centre(face).unwrap_or([f64::NAN; 3]),
                area,
                kind: kind_name(&part.faces[face].surface),
                axis: face_axis(part, face, area),
            })
        })
        .collect::<Option<_>>()?;
    if facts.iter().all(|f| f.axis.is_none()) {
        // Planar fallback trials pass through the surface-area centroid, which moves with
        // this solid. A plane's STEP parameter origin need not sit on a symmetry axis.
        let area = py::fsum(facts.iter().map(|f| f.area));
        if area <= 0.0 {
            return None;
        }
        let centre = [0, 1, 2].map(|i| py::fsum(facts.iter().map(|f| f.area * f.centre[i])) / area);
        for fact in &mut facts {
            if let Surface::Plane { frame } = part.faces[fact.face].surface {
                fact.axis = Some(Axis {
                    origin: centre,
                    direction: frame.z,
                    score: fact.area,
                });
            }
        }
    }
    let mut clouds = Clouds {
        part,
        deflection,
        by_face: Default::default(),
        total: 0,
    };
    let mut probes = std::collections::HashMap::new();
    let mut winner = None;
    let mut winner_score = None;
    // A central face may turn onto itself. Keep it in the graph until
    // the exact probe decides. The centre and azimuth are pitch-independent.
    let mut trials = Vec::new();
    for axis in axes(&facts, bounds.centre(), part_scale) {
        let central: Vec<bool> = facts
            .iter()
            .map(|fact| {
                length(cross(sub(fact.centre, axis.origin), axis.direction))
                    <= part_scale * CENTRAL_CENTRE_FRAC
                    || fact.axis.is_some_and(|a| same_axis(&a, &axis, part_scale))
            })
            .collect();
        let angles: Vec<f64> = basis(axis.direction)
            .map(|frame| {
                facts
                    .iter()
                    .map(|f| angle(f.centre, &axis, frame))
                    .collect()
            })
            .unwrap_or_default();
        let counts: Vec<_> = (MIN_COUNT..=limit)
            .rev()
            .filter(|&count| !angles.is_empty() && can_connect(&adjacent, &angles, &central, count))
            .collect();
        trials.push((axis, central, angles, counts));
    }
    let last = trials
        .iter()
        .rposition(|(_, _, _, counts)| !counts.is_empty())?;
    'axis: for (axis, central, angles, counts) in trials.into_iter().take(last + 1) {
        if winner_score.is_some_and(|score| axis.score < score) {
            break;
        }
        // The cloud budget spans axes. Even a rejected earlier axis must
        // request its central clouds in face order, stopping at the first
        // empty or over-budget cloud as every pitch on that axis would.
        let centres: Vec<_> = facts
            .iter()
            .zip(&central)
            .filter_map(|(fact, &is_central)| is_central.then_some(fact.face))
            .collect();
        for &face in &centres {
            if clouds.get(face).is_none_or(|cloud| cloud.is_empty()) {
                continue 'axis;
            }
        }
        'count: for count in counts {
            #[cfg(test)]
            PITCH_TRIALS.set(PITCH_TRIALS.get() + 1);
            let pitch = TAU / count as f64;
            let mut excluded = BTreeSet::new();
            for &face in &centres {
                let cloud = &clouds.by_face[&face];
                // Whether the face turns onto itself, measured exactly (a mesh test would answer
                // by how its point counts happen to divide).
                let probe = probes
                    .entry(face)
                    .or_insert_with(|| FaceProbe::new(part, face));
                let onto_itself = [pitch, -pitch].into_iter().all(|turn| {
                    within_quantile(&rotated(cloud, &axis, turn), tolerance, |q| {
                        probe.distance(q)
                    })
                });
                if onto_itself {
                    excluded.insert(face);
                }
            }
            // Every sector phase that fits is a reading of the same pattern; which one a
            // first-found rule keeps depends on where the file's axes put the angular origin
            // (#504). Keep the one whose groups' faces are least in the part's own face order.
            let mut fitted: Option<(Groups, Groups, f64)> = None;
            for groups in groups(part, &facts, &angles, count, &excluded) {
                let mut group_clouds = Vec::new();
                for g in &groups {
                    let mut cloud = Vec::new();
                    for &f in g {
                        let Some(c) = clouds.get(f) else {
                            continue 'count;
                        };
                        cloud.extend_from_slice(c);
                    }
                    group_clouds.push(cloud);
                }
                let mut fit_error: f64 = 0.0;
                for i in 0..count {
                    let turned = rotated(&group_clouds[i], &axis, pitch);
                    let Some(d) = fit_distance(&turned, &group_clouds[(i + 1) % count]) else {
                        continue 'count;
                    };
                    fit_error = fit_error.max(d);
                }
                if fit_error <= tolerance {
                    let groups: Groups = groups
                        .into_iter()
                        .map(|g| g.into_iter().collect())
                        .collect();
                    let mut identity = groups.clone();
                    identity.sort();
                    if fitted.as_ref().is_none_or(|(kept, _, _)| identity < *kept) {
                        fitted = Some((identity, groups, fit_error));
                    }
                }
            }
            if let Some((_, groups, fit_error)) = fitted {
                let record = CircularFacePattern {
                    axis_origin: Placed::new(axis.origin, Grid::Decimals(6)),
                    axis_direction: axis.direction.map(|c| py::round_to(c, 9)),
                    count,
                    pitch_degrees: py::round_to(pitch * (180.0 / PI), 9),
                    seed_index: 0,
                    fit_error: py::round_to(fit_error, 6),
                };
                // Equal-ranked distinct physical axes prove no unique circular reading.
                if winner.is_some() {
                    return None;
                }
                winner_score = Some(axis.score);
                winner = Some((record, groups));
                continue 'axis;
            }
        }
    }
    winner
}

/// The surface's `geom_type` name, as the area-per-kind comparison keys it.
fn kind_name(surface: &Surface) -> &'static str {
    match surface {
        Surface::Plane { .. } => "PLANE",
        Surface::Cylinder { .. } => "CYLINDER",
        Surface::Cone { .. } => "CONE",
        Surface::Sphere { .. } => "SPHERE",
        Surface::Torus { .. } => "TORUS",
        Surface::Freeform { kind, .. } | Surface::Other { kind } => kind,
        _ => "OTHER",
    }
}

internal_entry! {
pub fn discover(ctx: &Context<'_>) -> Vec<Occurrence<CircularFacePattern>> {
    discover_with_groups(ctx)
        .into_iter()
        .map(|(o, _)| o)
        .collect()
}
}

#[cfg(test)]
thread_local! {
    pub(crate) static DISCOVERY_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Pitches tried against the solid's geometry.
    static PITCH_TRIALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

internal_entry! {
/// `discover`, each pattern with its repeated face groups in order, face indices sorted per group
/// (`Evidence.groups`; the occurrence's defining faces are their union).
pub fn discover_with_groups(
    ctx: &Context<'_>,
) -> Vec<(Occurrence<CircularFacePattern>, Vec<Vec<usize>>)> {
    #[cfg(test)]
    DISCOVERY_CALLS.set(DISCOVERY_CALLS.get() + 1);
    let part = ctx.part;
    // Solids in order of their first face, each with its faces, when it is valid.
    let mut solids: Vec<(usize, Vec<usize>)> = Vec::new();
    for face in 0..part.faces.len() {
        let Some(s) = part.faces[face].solid.filter(|&s| part.solid_is_valid(s)) else {
            continue;
        };
        match solids.iter_mut().find(|(owner, _)| *owner == s) {
            Some((_, faces)) => faces.push(face),
            None => solids.push((s, vec![face])),
        }
    }
    let mut out: Vec<(Occurrence<CircularFacePattern>, Vec<Vec<usize>>)> = solids
        .iter()
        .filter_map(|(s, faces)| recognise_solid(part, *s, faces))
        .map(|(record, groups)| {
            let occurrence = Occurrence {
                record,
                defining: groups.iter().flatten().copied().collect(),
                context: Vec::new(),
            };
            (occurrence, groups)
        })
        .collect();
    out.sort_by(|a, b| py::tuple_order(&a.0.record.sort_key(), &b.0.record.sort_key()));
    out
}
}

#[cfg(test)]
mod connected_sector_tests {
    use super::*;

    /// #704: a solid whose faces cannot form connected sectors tries no pitch at all. The
    /// second file does hold a pattern, so the count is known to be taken.
    #[test]
    fn a_solid_without_connected_sectors_tries_no_pitch() {
        let trials = |file: &str| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(file);
            let part = crate::kernel::step::read_step_file(&path)
                .unwrap()
                .into_recognition_part();
            PITCH_TRIALS.set(0);
            let found = discover(&Context::new(&part)).len();
            (found, PITCH_TRIALS.get())
        };
        assert_eq!(trials("revisions/symplate.old.step.gz"), (0, 0));
        let (found, tried) = trials("golden_polygonal_stock.step");
        assert_eq!(found, 1);
        assert!(tried > 0);
    }

    #[test]
    fn drilled_discs_cannot_form_three_disjoint_connected_sectors() {
        // Every cylindrical wall, including the rim, meets only the two caps.
        for holes in [5, 8, 16, 100, 297] {
            let mut neighbours = vec![vec![0, 1]; holes + 3];
            neighbours[0] = (2..holes + 3).collect();
            neighbours[1] = neighbours[0].clone();
            assert_eq!(sector_limit(&neighbours), 2);
        }
    }

    #[test]
    fn every_connected_pair_survives_wrap_and_optional_hubs() {
        for count in MIN_COUNT..=MAX_COUNT {
            let pitch = TAU / count as f64;
            let mut adjacent: Vec<_> = (0..count * 2).map(|i| vec![i ^ 1]).collect();
            let mut central = vec![false; count * 2];
            adjacent.push(Vec::new());
            central.push(true);
            assert_eq!(sector_limit(&adjacent), count);
            for shift in [0.0, 0.5, 0.75, 1.0_f64.next_down()] {
                let mut angles = Vec::new();
                for i in 0..count {
                    let a = (i as f64 + shift) * pitch;
                    angles.extend([a.next_down().max(0.0), a]);
                }
                angles.push(0.0);
                assert!(can_connect(&adjacent, &angles, &central, count));
            }
            let mut clustered = vec![0.0; central.len()];
            assert!(!can_connect(&adjacent, &clustered, &central, count));
            clustered[0] = f64::NAN;
            assert!(can_connect(&adjacent, &clustered, &central, count));
        }
    }

    #[test]
    fn sector_masks_contain_exact_indices_on_phase_boundaries() {
        for count in MIN_COUNT..=MAX_COUNT {
            let pitch = TAU / count as f64;
            for i in 0..=count {
                let a = i as f64 * pitch;
                for x in [a.next_down(), a, a.next_up()] {
                    if !(0.0..TAU).contains(&x) {
                        continue;
                    }
                    for j in 0..6 {
                        let start = j as f64 * pitch / 4.0;
                        let end = (j + 1) as f64 * pitch / 4.0;
                        let mask = possible_sectors(x, start, end, pitch, count);
                        for phase in [
                            start,
                            start.next_up(),
                            (start + end) / 2.0,
                            end.next_down(),
                            end,
                        ] {
                            let sector = (py::modulo(x - phase, TAU) / pitch) as usize;
                            assert_ne!(mask & (1 << sector), 0);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod axis_tie_tests {
    use super::*;
    #[test]
    fn axis_budget_refuses_equal_support_after_motion_and_input_reversal() {
        for angle in [0_f64, 30., 90.] {
            let (s, c) = angle.to_radians().sin_cos();
            let rotate = |v: V3| [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]];
            let mut facts: Vec<_> = [
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [1., 1., 0.],
                [1., 0., 1.],
            ]
            .into_iter()
            .enumerate()
            .map(|(face, d)| FaceFact {
                face,
                centre: [123.456, -78.9, 41.3],
                area: 1.,
                kind: "CYLINDER",
                axis: Some(Axis {
                    origin: [123.456, -78.9, 41.3],
                    direction: py::unit(rotate(d)).unwrap(),
                    score: 1.,
                }),
            })
            .collect();
            assert!(axes(&facts, [123.456, -78.9, 41.3], 10.).is_empty());
            facts.reverse();
            assert!(axes(&facts, [123.456, -78.9, 41.3], 10.).is_empty());
            // An ambiguous budget cutoff cannot discard a stronger, independent axis.
            facts[0].axis.as_mut().unwrap().score = 2.;
            let expected = facts[0].axis.unwrap().direction;
            let kept = axes(&facts, [123.456, -78.9, 41.3], 10.);
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0].direction, expected);
            facts.reverse();
            assert_eq!(axes(&facts, [123.456, -78.9, 41.3], 10.).len(), 1);
        }
    }
}

#[cfg(test)]
mod cut_tests {
    use super::*;
    use crate::kernel::brep::{Edge, Face, Loop};
    use crate::kernel::geom::{Curve, Frame};

    /// Three pairs of adjoining faces a third of a turn apart, and two small faces that adjoin
    /// nothing and do not repeat, all at *angles*: the pairs first, sector by sector.
    fn split(angles: [f64; 8]) -> usize {
        let frame = Frame::new([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let edges: Vec<_> = (0..5)
            .map(|i| {
                let (a, b) = ([i as f64, 0., 0.], [i as f64, 1., 0.]);
                let line = Curve::Line {
                    origin: a,
                    dir: [0., 1., 0.],
                };
                Edge::new(line, a, b, (2 * i, 2 * i + 1), true, vec![a, b])
            })
            .collect();
        let faces = [0, 0, 1, 1, 2, 2, 3, 4]
            .map(|e| Face::new(Surface::Plane { frame }, vec![Loop::new(vec![(e, true)])]));
        let part = Part::new(faces.to_vec(), edges, vec![]);
        let facts: Vec<_> = (0..8)
            .map(|face| FaceFact {
                face,
                centre: [0.; 3],
                area: if face < 6 { 10. } else { 0.01 },
                kind: "PLANE",
                axis: None,
            })
            .collect();
        groups(&part, &facts, &angles, 3, &BTreeSet::new()).len()
    }

    #[test]
    fn no_cut_falls_between_angles_equal_but_for_rounding() {
        // The two single faces stand at the first pair's angle, short of it by one last digit.
        // A cut between them used to drop both without a word, and the rest passed as a pattern
        // (#881). Wherever the angles fall, the part has none.
        let pitch = TAU / 3.;
        for at in [0.4_f64, 1.1, 1.9] {
            let pairs = |first: f64| {
                let (second, third) = (at + 1e-9 + pitch, at + 1e-9 + 2. * pitch);
                [first, at + 0.1, second, second + 0.1, third, third + 0.1]
            };
            for single in [at, at.next_down(), at.next_up(), at - 1e-9, at + 1e-9] {
                for first in [at, at.next_up(), at.next_down()] {
                    let [a, b, c, d, e, f] = pairs(first);
                    assert_eq!(
                        split([a, b, c, d, e, f, single, single]),
                        0,
                        "{at} {single}"
                    );
                }
            }
            // Set apart, one in each of two gaps, they still stand in some sector.
            let [a, b, c, d, e, f] = pairs(at);
            assert_eq!(split([a, b, c, d, e, f, at + 0.05, at + 0.5]), 0);
        }
    }
}
