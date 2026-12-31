//! Datum candidates: the faces a datum could be made of, with the facts a caller needs to choose
//! one. Quiddity finds and reports; which group becomes datum A, B or C is the caller's choice.
//!
//! Ported from specify-core 9963b6df `src/rules/datums.rs`: `primary_cylinder` and `turned_axis`
//! (the axis order and the turned-part dominance test), `recess_planes` (the `recess` flag),
//! `planes_by_area`/`sort_by_area` (the area order) and `coplanar_ids` (the plane groups and
//! [`coplanar_faces`]). Planes and axes are read from the faces' exact surfaces through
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
/// Groups are per body: coplanar faces of two solids of one file are two groups (Specify's
/// `coplanar_ids` did not look at bodies).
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
    /// NaN (null in JSON): not measured, because the face's holes overlap.
    pub area: f64,
    /// Each face's area, mm², in the order of `faces`: a caller that chooses by the largest
    /// single face (Specify's default datum A and turned B) reads it here.
    /// NaN (null in JSON): not measured, because the face's holes overlap.
    pub face_areas: Vec<f64>,
    /// Every face is a recess face ([`PlaneGroup::recess_faces`]).
    pub recess: bool,
    /// The faces that are a recess's: a floor or wall of a slot, channel, pocket or section
    /// recess, a closed end wall of a slot or channel (on its end plane, facing back into it),
    /// or the flat bottom of a blind hole.
    pub recess_faces: Vec<usize>,
    /// The faces on the end plane of a slot or channel that face away from it: the faces the
    /// slot or channel opens through (a through channel's ends are the block's outer faces).
    /// Not recess faces; reported so a caller that treats a slot's end plane as a poor axial
    /// stop can.
    pub at_open_end: Vec<usize>,
}

impl PlaneGroup {
    /// Whether every member has a measured area.
    pub fn area_is_measured(&self) -> bool {
        self.area.is_finite()
    }
}

/// The principal axis of a turned part.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Turned {
    /// The point of the axis nearest the origin.
    pub origin: V3,
    /// The axis direction, its largest component positive.
    pub direction: V3,
    /// The recognised turned seats on it, as indexes into [`DatumCandidates::axes`] (so
    /// largest total area first): every axis group holding a recognised turned (or boss)
    /// cylinder. Which seat is the datum (Specify skips threads and knurls) is the caller's.
    pub seats: Vec<usize>,
}

/// What [`candidates`] found.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
pub struct DatumCandidates {
    /// Present when the part is turned: the recognised turned steps (else a turned body's
    /// external cylinders, else bosses) share one axis, and their area exceeds that of the
    /// planes not square to it (Specify's dominance test).
    pub turned: Option<Turned>,
    /// Every axis group, largest total area first. Areas within max(1e-6 mm², 1e-6 of the
    /// larger) of each other are equal; equal areas put the larger diameter, then the lower
    /// first face, first.
    pub axes: Vec<AxisGroup>,
    /// Every plane group, largest total area first; areas equal as for `axes`, then the group
    /// whose largest face comes first in face-area order first.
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

/// The datum candidates of `part`, with its `recognition`: every axis group and plane group,
/// the recess facts on the plane groups, and the turned axis when the part is turned. Nothing
/// is left out; the caller chooses.
pub fn candidates(part: &Part, recognition: &Recognition) -> DatumCandidates {
    // A face of several regions is measured, and its recesses are read, on the copy with them apart.
    let cut = (recognition.features.owners.is_some())
        .then(|| crate::regions::Regions::of(part).cut)
        .flatten();
    let mut flats = flats(part);
    if let Some((copy, owners)) = &cut {
        flats.retain(|f| owners.regions(f.face).is_empty());
        flats.extend((0..part.faces.len()).filter_map(|face| {
            let regions = owners.regions(face);
            let areas = regions.iter().map(|&r| Some(copy.face_mass(r)?[0]));
            Some(Flat {
                face,
                solid: part.faces[face].solid,
                plane: measure::plane(copy, *regions.first()?)?,
                area: areas.sum::<Option<f64>>()?,
            })
        }));
        flats.sort_by_key(|f| f.face);
    }
    let rounds = rounds(part);
    let records: Vec<crate::recognition::Record> =
        crate::recognition::document(recognition, part.faces.len())
            .records
            .into_iter()
            .filter(|r| !r.is_refusal())
            .collect();
    let ends = match &cut {
        None => Recesses::of(part, &records, &flats, &rounds),
        Some((copy, owners)) => Recesses::of_regions(copy, owners),
    };
    let axes = axis_groups(&rounds, |_| true);
    let turned = turned(&records, &flats, &rounds).map(|(axis, ids)| Turned {
        origin: axis.foot(),
        direction: canonical(axis.direction),
        seats: (0..axes.len())
            .filter(|&k| axes[k].faces.iter().any(|f| ids.contains(f)))
            .collect(),
    });
    let all: Vec<&Flat> = flats.iter().collect();
    // Finish grouping, ranking and the turned-axis test with the internal areas.
    let mut planes = plane_groups(&all, &ends);
    for group in &mut planes {
        for (&face, area) in group.faces.iter().zip(&mut group.face_areas) {
            let whole = (cut.as_ref()).is_none_or(|(_, owners)| owners.regions(face).is_empty());
            if whole && part.face_has_hole_overlap(face) {
                *area = f64::NAN;
                group.area = f64::NAN;
            }
        }
    }
    DatumCandidates {
        turned,
        axes,
        planes,
    }
}

/// Every flat face of the same body as `face` that faces the same way at its level, connected
/// to it or not, ascending (`face` included): what a coplanar pick selects. A face that is not
/// an analytic plane is alone; an index the part does not have gives nothing.
pub fn coplanar_faces(part: &Part, face: usize) -> Vec<usize> {
    if face >= part.faces.len() {
        return Vec::new();
    }
    let Some(plane) = measure::plane(part, face) else {
        return vec![face];
    };
    let solid = part.faces[face].solid;
    (0..part.faces.len())
        .filter(|&g| {
            g == face
                || (part.faces[g].solid == solid
                    && measure::plane(part, g).is_some_and(|p| measure::coplanar(&plane, &p)))
        })
        .collect()
}

/// Analytic planes in face order. Only a proven overlap permits substituting
/// the recognition gauge for a refused public area.
fn flats(part: &Part) -> Vec<Flat> {
    (0..part.faces.len())
        .filter_map(|face| {
            Some(Flat {
                face,
                solid: part.faces[face].solid,
                plane: measure::plane(part, face)?,
                area: part.face_mass(face).or_else(|| {
                    part.face_has_hole_overlap(face)
                        .then(|| part.recognition_part().face_mass(face))?
                })?[0],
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

/// The coplanar groups of `flats` (per body), largest area first, with their recess facts.
fn plane_groups(flats: &[&Flat], recesses: &Recesses) -> Vec<PlaneGroup> {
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
                .filter(|f| recesses.recess.contains(f))
                .collect();
            let at_open_end: Vec<usize> = faces
                .iter()
                .copied()
                .filter(|f| recesses.open_ends.contains(f))
                .collect();
            PlaneGroup {
                at_open_end,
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

/// The recess facts of a part's flat faces.
#[derive(Default)]
struct Recesses {
    /// Floors, walls, closed end walls and flat hole bottoms.
    recess: BTreeSet<usize>,
    /// Faces on a slot's or channel's end plane facing away from it.
    open_ends: BTreeSet<usize>,
}

impl Recesses {
    /// [`Recesses::of`] where a face bounds several regions: read on the copy that was
    /// recognised, by its own numbers, since only one of them may be the recess's. The face is a
    /// recess face when all of its regions are. Such a part is recognised a second time.
    fn of_regions(copy: &Part, owners: &crate::regions::Owners) -> Self {
        let recognition = crate::correspondence::recognise(copy);
        let mut records = crate::recognition::document(&recognition, copy.faces.len()).records;
        records.retain(|r| !r.is_refusal());
        let read = Recesses::of(copy, &records, &flats(copy), &rounds(copy));
        let recess = owners.whole(&read.recess);
        let mut open_ends: Vec<usize> = read.open_ends.into_iter().collect();
        owners.put_back(&mut open_ends);
        open_ends.retain(|f| !recess.contains(f));
        Recesses {
            recess,
            open_ends: open_ends.into_iter().collect(),
        }
    }

    /// Specify's `recess_planes`, from exact geometry: the planes of slots, channels, pockets,
    /// section recesses (with their constituent faces) and holes; the planes on a slot's or
    /// channel's end planes; and a flat blind hole's bottom. An end plane is where the record's
    /// own faces end along its long axis, and a hole's bottom where its cylinders end, both
    /// read along the candidate plane's exact normal (within [`LEVEL`]), never from the
    /// record's published (rounded) levels. A face on an end plane facing back into the slot
    /// is a closed end wall; one facing away is at an open end.
    fn of(
        part: &Part,
        records: &[crate::recognition::Record],
        flats: &[Flat],
        rounds: &[Round],
    ) -> Self {
        let planar: BTreeSet<usize> = flats.iter().map(|f| f.face).collect();
        let ids = |values: &Value| -> Vec<usize> {
            values
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .filter_map(|f| usize::try_from(f).ok())
                .filter(|f| planar.contains(f))
                .collect()
        };
        let mut out = Recesses::default();
        for r in records {
            let family = r.family.as_str();
            let p = &r.parameters;
            if matches!(
                family,
                "slots" | "channels" | "pockets" | "section_recesses" | "holes"
            ) {
                out.recess
                    .extend(r.faces.iter().filter(|f| planar.contains(f)));
            }
            if family == "section_recesses"
                && let Some(constituents) =
                    p.get("evidence").and_then(|e| e.get("constituent_faces"))
            {
                out.recess.extend(ids(constituents));
            }
            if matches!(family, "slots" | "channels") {
                if let Some(walls) = p.get("end_walls") {
                    out.recess.extend(ids(walls));
                }
                if let Some(long) = vector(p, "long_axis") {
                    for f in flats
                        .iter()
                        .filter(|f| measure::parallel(f.plane.normal, long))
                    {
                        let n = f.plane.normal;
                        let (lo, hi) = part.extent_along(&r.faces, n);
                        let level = f.plane.level_along(n);
                        if (level - lo).abs() <= LEVEL {
                            // The slot lies on the side the face looks to: a closed end.
                            out.recess.insert(f.face);
                        } else if (level - hi).abs() <= LEVEL {
                            out.open_ends.insert(f.face);
                        }
                    }
                }
            }
            if family == "holes"
                && p.get("bottom").and_then(Value::as_str) == Some("flat")
                && let Some(axis) = vector(p, "axis")
            {
                let bores: Vec<usize> = r
                    .faces
                    .iter()
                    .copied()
                    .filter(|f| rounds.iter().any(|c| c.face == *f))
                    .collect();
                if bores.is_empty() {
                    continue;
                }
                for f in flats
                    .iter()
                    .filter(|f| measure::parallel(f.plane.normal, axis))
                {
                    // The bottom looks back up the bore: the bore ends at its level.
                    let n = f.plane.normal;
                    let (lo, _) = part.extent_along(&bores, n);
                    if (f.plane.level_along(n) - lo).abs() <= LEVEL {
                        out.recess.insert(f.face);
                    }
                }
            }
        }
        out.open_ends.retain(|f| !out.recess.contains(f));
        out
    }
}

/// Specify's `turned_axis` test: the axis and the recognised turned cylinders on it, when the
/// recognised turned steps (else a turned body's external cylinders, else bosses) share one
/// axis and their area exceeds the area of the planes not square to it; `None` otherwise.
fn turned(
    records: &[crate::recognition::Record],
    flats: &[Flat],
    rounds: &[Round],
) -> Option<(Axis, Vec<usize>)> {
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
    (turned_area > lateral_area).then_some((axis, ids))
}
