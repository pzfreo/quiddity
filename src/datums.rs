//! Datum candidates: the faces a datum could be made of, with the facts a caller needs to choose
//! one. Quiddity finds and reports; which group becomes datum A, B or C is the caller's choice.
//!
//! Ported from specify-core 9963b6df `src/rules/datums.rs`: `primary_cylinder` and `turned_axis`
//! (the axis order and the turned-part dominance test), `recess_planes` (the `recess` flag),
//! `planes_by_area`/`sort_by_area` (the area order) and `coplanar_ids` (the plane groups and
//! [`coplanar_region`]). Planes and axes are read from the faces' exact surfaces through
//! [`crate::kernel::measure`], with its tolerances, never from centroids.

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::correspondence::Recognition;
use crate::kernel::brep::Part;
use crate::kernel::geom::{self, V3};
use crate::kernel::measure::{self, Axis, LEVEL, Plane};

/// The coaxial cylindrical faces of one diameter: one hole, boss or turned seat, whatever seams
/// or interruptions split it into.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct AxisGroup {
    /// The faces, ascending.
    pub faces: Vec<usize>,
    pub diameter: f64,
    /// The faces' total area, mm².
    pub area: f64,
    /// The point of the axis nearest the origin.
    pub origin: V3,
    /// The axis direction, its largest component positive.
    pub direction: V3,
}

/// Coplanar flat faces of one body: facing the same way at one level, connected or not.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct PlaneGroup {
    /// The faces, ascending.
    pub faces: Vec<usize>,
    /// The faces' outward normal.
    pub normal: V3,
    /// The plane's level along `normal`.
    pub offset: f64,
    /// The faces' total area, mm².
    pub area: f64,
    /// Each face's area, mm², in the order of `faces`: a caller that chooses by the largest
    /// single face (Specify's default datum A and turned B) reads it here.
    pub face_areas: Vec<f64>,
    /// Every face is a recess face ([`PlaneGroup::recess_faces`]).
    pub recess: bool,
    /// The faces that are a recess's: a floor, wall or end wall of a slot, channel, pocket or
    /// section recess, or the flat bottom of a blind hole. A caller that keeps recesses out of
    /// its datums drops these.
    pub recess_faces: Vec<usize>,
}

/// What [`candidates`] found.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
pub struct DatumCandidates {
    /// The principal axis of a turned part: the recognised turned (or boss) cylinders share one
    /// axis and their area exceeds the planar area round it. The group of the largest-area seat
    /// among them that `exclude` leaves (the whole group: every coaxial face of that diameter in
    /// the part). `None` for a part that is not turned, or whose seats are all excluded.
    pub turned_axis: Option<AxisGroup>,
    /// Every axis group, largest total area first (equal areas: larger diameter first, then
    /// lower first face). A group with an excluded face is left out.
    pub axes: Vec<AxisGroup>,
    /// Every plane group, largest total area first (equal areas, within 1e-6 of the larger:
    /// lower first face first). Excluded faces are left out of their groups.
    pub planes: Vec<PlaneGroup>,
}

struct Flat {
    face: usize,
    solid: Option<usize>,
    plane: Plane,
    area: f64,
}

struct Round {
    face: usize,
    axis: Axis,
    area: f64,
}

/// The datum candidates of `part`, with its `recognition`. `exclude` holds faces never to offer
/// as a datum (Specify passes its threads and knurls): the axis groups they belong to are left
/// out, and the plane faces among them left out of their groups. The turned-part test still
/// counts them as evidence.
pub fn candidates(
    part: &Part,
    recognition: &Recognition,
    exclude: &BTreeSet<usize>,
) -> DatumCandidates {
    let flats = flats(part);
    let rounds = rounds(part);
    let records: Vec<crate::recognition::Record> =
        crate::recognition::document(recognition, part.faces.len())
            .records
            .into_iter()
            .filter(|r| !r.is_refusal())
            .collect();
    let recesses = recess_faces(&records, &flats);
    let all_axes = axis_groups(&rounds, |_| true);
    let turned_axis = turned_axis(&records, &flats, &rounds, exclude)
        .and_then(|face| all_axes.iter().find(|g| g.faces.contains(&face)).cloned());
    let axes = all_axes
        .into_iter()
        .filter(|g| !g.faces.iter().any(|f| exclude.contains(f)))
        .collect();
    let kept: Vec<&Flat> = flats
        .iter()
        .filter(|f| !exclude.contains(&f.face))
        .collect();
    DatumCandidates {
        turned_axis,
        axes,
        planes: plane_groups(&kept, &recesses),
    }
}

/// Every flat face of the same body as `face` that faces the same way at its level, connected
/// to it or not, ascending (`face` included): what a coplanar pick selects. A face that is not
/// an analytic plane is alone; an index the part does not have gives nothing.
pub fn coplanar_region(part: &Part, face: usize) -> Vec<usize> {
    if face >= part.faces.len() {
        return Vec::new();
    }
    let Some(plane) = measure::plane(part, face) else {
        return vec![face];
    };
    let solid = part.faces[face].solid;
    flats(part)
        .into_iter()
        .filter(|f| f.solid == solid && measure::coplanar(&plane, &f.plane))
        .map(|f| f.face)
        .collect()
}

/// The part's analytic planes with their areas, in face order. A face whose area the kernel
/// does not give (its integration refused) is left out.
fn flats(part: &Part) -> Vec<Flat> {
    (0..part.faces.len())
        .filter_map(|face| {
            Some(Flat {
                face,
                solid: part.faces[face].solid,
                plane: measure::plane(part, face)?,
                area: part.face_mass(face)?[0],
            })
        })
        .collect()
}

/// The part's analytic cylinders with their areas, in face order.
fn rounds(part: &Part) -> Vec<Round> {
    (0..part.faces.len())
        .filter_map(|face| {
            Some(Round {
                face,
                axis: measure::axis(part, face)?,
                area: part.face_mass(face)?[0],
            })
        })
        .collect()
}

/// Whether area `a` exceeds `b` by more than integration noise (Specify's `sort_by_area`
/// tolerance: 1e-6 mm², or 1e-6 of the larger).
fn larger(a: f64, b: f64) -> bool {
    a - b > 1e-6_f64.max(1e-6 * a.abs().max(b.abs()))
}

/// Stable descending area order: insertion sort, so equal areas keep their order without
/// asking the standard sort to treat an approximate comparison as a total order.
fn sort_by_area<T>(items: &mut [T], area: impl Fn(&T) -> f64) {
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && larger(area(&items[j]), area(&items[j - 1])) {
            items.swap(j - 1, j);
            j -= 1;
        }
    }
}

/// The coaxial groups of one diameter among the cylinders `keep` admits, ordered as
/// [`DatumCandidates::axes`] (Specify's `primary_cylinder` order).
fn axis_groups(rounds: &[Round], keep: impl Fn(&Round) -> bool) -> Vec<AxisGroup> {
    let mut groups: Vec<(Axis, Vec<usize>, f64)> = Vec::new();
    for r in rounds.iter().filter(|r| keep(r)) {
        match groups
            .iter_mut()
            .find(|(axis, _, _)| measure::coaxial(axis, &r.axis))
        {
            Some((_, faces, area)) => {
                faces.push(r.face);
                *area += r.area;
            }
            None => groups.push((r.axis, vec![r.face], r.area)),
        }
    }
    let mut out: Vec<AxisGroup> = groups
        .into_iter()
        .map(|(axis, faces, area)| AxisGroup {
            faces,
            diameter: 2.0 * axis.radius,
            area,
            origin: axis.foot(),
            direction: canonical(axis.direction),
        })
        .collect();
    // The groups are in first-face order; both sorts are stable, so larger diameter breaks
    // area ties and the lower first face breaks the rest.
    out.sort_by(|a, b| b.diameter.total_cmp(&a.diameter));
    sort_by_area(&mut out, |g| g.area);
    out
}

/// The direction with its largest component positive.
fn canonical(d: V3) -> V3 {
    let k = (0..3)
        .max_by(|&a, &b| d[a].abs().total_cmp(&d[b].abs()))
        .unwrap_or(2);
    if d[k] < 0.0 { geom::scale(d, -1.0) } else { d }
}

/// The coplanar groups of `flats` (per body), largest area first, with their recess faces.
fn plane_groups(flats: &[&Flat], recesses: &BTreeSet<usize>) -> Vec<PlaneGroup> {
    let mut ordered: Vec<&Flat> = flats.to_vec();
    sort_by_area(&mut ordered, |f| f.area);
    let mut groups: Vec<(&Flat, Vec<(usize, f64)>)> = Vec::new();
    for f in ordered {
        match groups
            .iter_mut()
            .find(|(first, _)| first.solid == f.solid && measure::coplanar(&first.plane, &f.plane))
        {
            Some((_, members)) => members.push((f.face, f.area)),
            None => groups.push((f, vec![(f.face, f.area)])),
        }
    }
    let mut out: Vec<PlaneGroup> = groups
        .into_iter()
        .map(|(first, mut members)| {
            members.sort_by_key(|&(face, _)| face);
            let area = members.iter().map(|&(_, a)| a).sum();
            let (faces, face_areas): (Vec<usize>, Vec<f64>) = members.into_iter().unzip();
            let recess_faces: Vec<usize> = faces
                .iter()
                .copied()
                .filter(|f| recesses.contains(f))
                .collect();
            PlaneGroup {
                recess: recess_faces.len() == faces.len(),
                recess_faces,
                normal: first.plane.normal,
                offset: first.plane.level_along(first.plane.normal),
                area,
                faces,
                face_areas,
            }
        })
        .collect();
    sort_by_area(&mut out, |g| g.area);
    out
}

/// A record's vector field: a letter axis (`"x"`, `"y"`, `"z"`) or three finite numbers.
fn vector(record: &Map<String, Value>, field: &str) -> Option<V3> {
    match record.get(field)? {
        Value::String(s) => match s.as_str() {
            "x" => Some([1.0, 0.0, 0.0]),
            "y" => Some([0.0, 1.0, 0.0]),
            "z" => Some([0.0, 0.0, 1.0]),
            _ => None,
        },
        Value::Array(items) if items.len() == 3 => {
            let mut out = [0.0; 3];
            for (slot, item) in out.iter_mut().zip(items) {
                *slot = item.as_f64().filter(|x| x.is_finite())?;
            }
            Some(out)
        }
        _ => None,
    }
}

fn number(record: &Map<String, Value>, field: &str) -> Option<f64> {
    record
        .get(field)
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite())
}

/// A slot's or channel's end planes: its long axis and the points of its two ends
/// (Specify's `end_direction`/`end_lo`/`end_hi`, else `end_planes` from `long_axis`, `lo`, `hi`
/// and the record's `origin`).
fn end_frame(record: &Map<String, Value>) -> Option<(V3, [V3; 2])> {
    if let (Some(d), Some(lo), Some(hi)) = (
        vector(record, "end_direction"),
        vector(record, "end_lo"),
        vector(record, "end_hi"),
    ) {
        return Some((d, [lo, hi]));
    }
    let d = vector(record, "long_axis")?;
    let origin = if record.contains_key("origin") {
        vector(record, "origin")?
    } else {
        [0.0; 3]
    };
    let at = |level: f64| geom::add(origin, geom::scale(d, level));
    Some((d, [at(number(record, "lo")?), at(number(record, "hi")?)]))
}

/// The plane faces that belong to a recess (Specify's `recess_planes`): the planes of slots,
/// channels, pockets, section recesses (with their constituent faces) and holes; the planes at a
/// slot's or channel's ends (its end walls, which the record may list or omit); and a flat
/// blind hole's bottom. Read from the exact planes, within [`LEVEL`].
fn recess_faces(records: &[crate::recognition::Record], flats: &[Flat]) -> BTreeSet<usize> {
    let planar: BTreeSet<usize> = flats.iter().map(|f| f.face).collect();
    let mut ids = BTreeSet::new();
    for r in records {
        let family = r.family.as_str();
        let p = &r.parameters;
        if matches!(
            family,
            "slots" | "channels" | "pockets" | "section_recesses" | "holes"
        ) {
            ids.extend(r.faces.iter().filter(|f| planar.contains(f)));
        }
        if family == "section_recesses"
            && let Some(constituents) = p
                .get("evidence")
                .and_then(|e| e.get("constituent_faces"))
                .and_then(Value::as_array)
        {
            ids.extend(
                constituents
                    .iter()
                    .filter_map(Value::as_u64)
                    .filter_map(|f| usize::try_from(f).ok())
                    .filter(|f| planar.contains(f)),
            );
        }
        if matches!(family, "slots" | "channels") {
            if let Some(walls) = p.get("end_walls").and_then(Value::as_array) {
                ids.extend(
                    walls
                        .iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|f| usize::try_from(f).ok())
                        .filter(|f| planar.contains(f)),
                );
            }
            if let Some((direction, ends)) = end_frame(p) {
                for f in flats {
                    if measure::parallel(f.plane.normal, direction)
                        && ends.iter().any(|end| {
                            geom::dot(geom::sub(f.plane.point, *end), direction).abs() <= LEVEL
                        })
                    {
                        ids.insert(f.face);
                    }
                }
            }
        }
        if family == "holes"
            && p.get("bottom").and_then(Value::as_str) == Some("flat")
            && let (Some(depth), Some(location), Some(axis)) =
                (number(p, "depth"), vector(p, "location"), vector(p, "axis"))
        {
            for f in flats {
                if measure::parallel(f.plane.normal, axis)
                    && (geom::dot(geom::sub(f.plane.point, location), axis) - depth).abs() < LEVEL
                {
                    ids.insert(f.face);
                }
            }
        }
    }
    ids
}

/// Specify's `turned_axis`: the face of the turned seat to take the principal axis from, or
/// `None` when the part is not turned. The recognised turned steps (else a turned body's external
/// cylinders, else bosses) must share one axis and their area exceed the area of the planes not
/// square to it; then the largest-area seat (coaxial faces of one diameter) among them that
/// `exclude` leaves.
fn turned_axis(
    records: &[crate::recognition::Record],
    flats: &[Flat],
    rounds: &[Round],
    exclude: &BTreeSet<usize>,
) -> Option<usize> {
    let has = |family: &str| records.iter().any(|r| r.family == family);
    let family = if has("turned_steps") {
        "turned_steps"
    } else if has("turned_bodies") {
        "turned_bodies"
    } else {
        "bosses"
    };
    let mut ids: Vec<usize> = Vec::new();
    for r in records.iter().filter(|r| r.family == family) {
        let external: BTreeSet<usize> = if family == "turned_bodies" {
            r.parameters
                .get("profile")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|s| s["side"] == "external" && s["kind"] == "cylinder")
                .filter_map(|s| s["face"].as_u64())
                .filter_map(|f| usize::try_from(f).ok())
                .collect()
        } else {
            BTreeSet::new()
        };
        for &id in &r.faces {
            if family == "turned_bodies" && !external.contains(&id) {
                continue;
            }
            if rounds.iter().any(|c| c.face == id) && !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let seats: Vec<&Round> = rounds.iter().filter(|c| ids.contains(&c.face)).collect();
    let primary = axis_groups(rounds, |c| ids.contains(&c.face))
        .into_iter()
        .next()?;
    let axis = seats.iter().find(|c| c.face == primary.faces[0])?.axis;
    if !seats.iter().all(|c| measure::same_axis(&c.axis, &axis)) {
        return None;
    }
    let turned_area: f64 = seats.iter().map(|c| c.area).sum();
    let lateral_area: f64 = flats
        .iter()
        .filter(|f| !measure::parallel(f.plane.normal, axis.direction))
        .map(|f| f.area)
        .sum();
    if turned_area <= lateral_area {
        return None;
    }
    // Rough seats (threads, knurls) count as evidence above but are never the datum.
    let rough = |c: &Round| {
        rounds
            .iter()
            .any(|g| exclude.contains(&g.face) && measure::coaxial(&c.axis, &g.axis))
    };
    axis_groups(rounds, |c| ids.contains(&c.face) && !rough(c))
        .into_iter()
        .next()
        .map(|g| g.faces[0])
}
