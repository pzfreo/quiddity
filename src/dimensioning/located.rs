//! Where a file's own PMI already locates the part's holes, direction by direction (Specify's
//! feature_table.rs `Located`, D8). The measuring direction comes from each dimension's
//! semantic geometry (haecceity's `presentation::linear::measurements_for_part`), never from
//! snapping a normal to a principal axis or matching a hole-to-hole offset to the nominal.
use super::{FeatureId, Point};
use crate::kernel::geom::{Surface, dot};
use crate::kernel::pmi::{self, PartPmi};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What locates a hole: a location dimension or a datum on the hole (indices into
/// `PartPmi::dimensions` / `PartPmi::datums`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LocatedBy {
    Dimension(usize),
    Datum(usize),
}

/// A hole (`hole:<faces>`, the planner's id) the file locates along `direction` (a unit vector in
/// file coordinates, pointing to a positive first non-zero component), or across its axis in
/// every direction (`None`: an angular location, a direction its geometry cannot resolve, or a
/// datum hole no other datum plane measures across), and the PMI items that do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Located {
    pub feature: FeatureId,
    pub direction: Option<Point>,
    pub by: Vec<LocatedBy>,
}

/// A hole and a direction's exact bits (none: every direction across it).
type Key = (usize, Option<[u64; 3]>);

struct Hole {
    id: FeatureId,
    /// Those that PMI is matched on.
    faces: Vec<usize>,
    point: Point,
    axis: Point,
}

fn unit(v: Point) -> Option<Point> {
    let n = dot(v, v).sqrt();
    (n.is_finite() && n > 0.).then(|| v.map(|x| x / n))
}
fn canonical(v: Point) -> Point {
    if v.iter().find(|x| x.abs() > 1e-9).is_some_and(|x| *x < 0.) {
        v.map(|x| -x)
    } else {
        v
    }
}

/// The faces a PMI feature is made of (members and derivations included).
fn faces(p: &PartPmi, id: pmi::FeatureId, out: &mut BTreeSet<usize>, depth: usize) {
    if depth > 16 {
        return;
    }
    match p.features.get(id.0) {
        Some(pmi::Feature::Items(items)) => {
            out.extend(items.iter().filter_map(|a| match a {
                pmi::Anchor::Face(f) => Some(f.0),
                _ => None,
            }));
        }
        Some(pmi::Feature::Group { members, .. }) => {
            for m in members {
                faces(p, *m, out, depth + 1);
            }
        }
        Some(pmi::Feature::Derived { from, .. }) => {
            for m in from {
                faces(p, *m, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// The holes `recognition` found, each with its axis from its own surfaces.
fn holes(part: &crate::Part, recognition: &crate::correspondence::Recognition) -> Vec<Hole> {
    let working = recognition.features.working();
    working
        .defining
        .get("holes")
        .into_iter()
        .flatten()
        .filter_map(|faces| {
            let mut listed = faces.clone();
            let mut faces = faces.clone();
            if let Some(owners) = &recognition.features.owners {
                owners.put_back(&mut listed);
                // PMI on a face of several regions need not be on the hole's own: only the faces
                // the hole has whole are matched.
                faces = owners
                    .whole(&faces.into_iter().collect())
                    .into_iter()
                    .collect();
            }
            let (point, axis) = faces
                .iter()
                .find_map(|&f| match &part.faces.get(f)?.surface {
                    Surface::Cylinder { frame, .. } | Surface::Cone { frame, .. } => {
                        Some((frame.origin, unit(frame.z)?))
                    }
                    _ => None,
                })?;
            Some(Hole {
                id: crate::regions::face_id("hole", &listed),
                faces,
                point,
                axis,
            })
        })
        .collect()
}

/// Where the file's location dimensions and hole datums locate `part`'s recognised holes.
/// A location dimension locates, along its measured direction, every hole on its located side
/// (its `to`; its `from` when only that side has holes) and every other hole whose axis lies on
/// the same line across that direction; its reference side locates nothing. A datum on a hole
/// locates it across its axis in the directions no other datum plane measures. Sorted by
/// feature, then direction.
pub fn located(
    part: &crate::Part,
    recognition: &crate::correspondence::Recognition,
    p: &PartPmi,
) -> Vec<Located> {
    let holes = holes(part, recognition);
    let measured = crate::kernel::presentation::linear::measurements_for_part(part, p);
    let mut by: BTreeMap<Key, (Option<Point>, BTreeSet<LocatedBy>)> = BTreeMap::new();
    let mut cover = |h: usize, d: Option<Point>, item: LocatedBy| {
        by.entry((h, d.map(|d| d.map(f64::to_bits))))
            .or_insert_with(|| (d, BTreeSet::new()))
            .1
            .insert(item);
    };
    let on = |faces: &BTreeSet<usize>| -> Vec<usize> {
        (0..holes.len())
            .filter(|&h| holes[h].faces.iter().any(|f| faces.contains(f)))
            .collect()
    };
    for (i, d) in p.dimensions.iter().enumerate() {
        let pmi::DimensionKind::Location { from, to, .. } = d.kind else {
            continue;
        };
        let (mut a, mut b) = (BTreeSet::new(), BTreeSet::new());
        faces(p, from, &mut a, 0);
        faces(p, to, &mut b, 0);
        let (from_holes, to_holes) = (on(&a), on(&b));
        let (reference, located, located_end) = if to_holes.is_empty() && !from_holes.is_empty() {
            (to_holes, from_holes, 0)
        } else {
            (from_holes, to_holes, 1)
        };
        let item = LocatedBy::Dimension(i);
        let Some(m) = measured.get(i).cloned().flatten() else {
            // An angle or an unresolved direction locates what it is on in every direction.
            for &h in &located {
                cover(h, None, item);
            }
            continue;
        };
        let direction = canonical(m.direction);
        for &h in &located {
            cover(h, Some(direction), item);
        }
        // Every other hole on the same line across the direction.
        let across =
            |h: &Hole| (dot(h.axis, direction).abs() < 1e-6).then(|| dot(h.point, direction));
        let lines: Vec<f64> = located.iter().filter_map(|&h| across(&holes[h])).collect();
        let foot = dot(m.feet[located_end], direction);
        let measured_lines: Vec<f64> = lines
            .iter()
            .copied()
            .filter(|l| (l - foot).abs() < 1e-4)
            .collect();
        let lines = if measured_lines.is_empty() {
            lines
        } else {
            measured_lines
        };
        for (h, hole) in holes.iter().enumerate() {
            if located.contains(&h) || reference.contains(&h) {
                continue;
            }
            if across(hole).is_some_and(|c| lines.iter().any(|l| (c - l).abs() < 1e-4)) {
                cover(h, Some(direction), item);
            }
        }
    }
    // A datum on a hole: the origin across its axis where no other datum plane measures.
    let datum_faces: Vec<BTreeSet<usize>> = p
        .datums
        .iter()
        .map(|d| {
            let mut out = BTreeSet::new();
            if let Some(f) = d.feature() {
                faces(p, f, &mut out, 0);
            }
            out
        })
        .collect();
    for (i, mine) in datum_faces.iter().enumerate() {
        for h in on(mine) {
            let axis = holes[h].axis;
            let normals: Vec<Point> = datum_faces
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .flat_map(|(_, fs)| fs.iter().copied())
                .filter_map(|f| match &part.faces.get(f)?.surface {
                    Surface::Plane { frame } => unit(frame.z),
                    _ => None,
                })
                .filter(|n| dot(*n, axis).abs() < 1e-6)
                .collect();
            let mut free: Vec<Point> = Vec::new();
            for n in &normals {
                if !free.iter().any(|f| dot(*f, *n).abs() > 1. - 1e-9) {
                    free.push(*n);
                }
            }
            match free.as_slice() {
                [] => cover(h, None, LocatedBy::Datum(i)),
                [n] => {
                    let c = crate::kernel::geom::cross(axis, *n);
                    if let Some(c) = unit(c) {
                        cover(h, Some(canonical(c)), LocatedBy::Datum(i));
                    }
                }
                _ => {}
            }
        }
    }
    let mut out: Vec<Located> = by
        .into_iter()
        .map(|((h, _), (direction, items))| Located {
            feature: holes[h].id.clone(),
            direction,
            by: items.into_iter().collect(),
        })
        .collect();
    out.sort_by(|a, b| {
        a.feature
            .cmp(&b.feature)
            .then_with(|| format!("{:?}", a.direction).cmp(&format!("{:?}", b.direction)))
    });
    out
}
