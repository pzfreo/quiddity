//! Where each recognised feature sits on its part: the axis line it lies on, the part's extremes
//! it reaches along that line, the bosses it is cut into, the features sharing its axis, and the
//! bosses a round runs round. Quiddity finds and reports them; how a feature's place is worded
//! (`on the −Z side`, `in the Ø70 boss around the Ø45 hole`, `round the Ø10 boss`) and what it
//! is measured from are the caller's.
//!
//! Replaces the position heuristics of specify-core `src/revision.rs` (`along`, `locate`: an axis
//! snapped at 0.999, a record's ends within 1 mm of the part's box, a feature within 0.01 mm of a
//! boss's circle, a round within its radius + 0.5 mm of a boss's) with the faces' exact geometry
//! and topology: the record's cylinders' axis line, the extremes of its faces along it, shared
//! edges and coaxial axes, at haecceity's tolerances ([`LEVEL`], [`measure::parallel`]).

use serde::Serialize;

use crate::correspondence::Recognition;
use crate::kernel::brep::Part;
use crate::kernel::geom::{self, V3};
use crate::kernel::measure::{self, Axis, LEVEL};
use crate::recognition::Record;

/// Where one record sits.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Placement {
    /// The record's ID in the recognition document (`holes/3`).
    pub record: String,
    /// The axis line every cylindrical face of the record lies on (of whatever diameters), when
    /// it has such faces and they share one line: a hole's, boss's or turned step's axis, and
    /// also a straight fillet's or blend's (its cylinder's), so those get `part_axis`,
    /// `opens_on` and `coaxial_with` too. `None` for a record with no cylinder or with
    /// cylinders on several lines (a pattern). A record that is not a pattern and has no
    /// cylinder face (a notch, channel, slot, groove, step, rib) takes the axis it publishes
    /// instead (its `axis`, else `long_axis`,
    /// `axis_direction` or `direction`), as a line where it also publishes a point on it
    /// (`axis_point`, `axis_origin`); `opens_on`, `hosts` and `coaxial_with` still come from
    /// cylinders only. The direction is exactly ±X, Y or Z when parallel to one.
    pub axis: Option<Line>,
    /// The part axis (`0` X, `1` Y, `2` Z) the record's axis runs along, when it is parallel to
    /// one within [`measure::parallel`]: its cylinder line's, else the direction it publishes
    /// (as for `axis`, with or without a point).
    pub part_axis: Option<usize>,
    /// The ways along its axis, as unit vectors pointing out of the part (exactly ±X, Y or Z
    /// when parallel to one), in which the record's faces (with the faces its proof consulted:
    /// a hole's mouth chamfer, a boss's free end) reach its own solid's extreme (all that
    /// solid's faces' extent along that way) within [`LEVEL`]: the sides of the solid's box it
    /// opens on or stands out to. In an assembly each solid is its own part. Positive way
    /// first.
    pub opens_on: Vec<V3>,
    /// Whether it reaches its solid's extremes both ways along its axis: it runs through the
    /// whole solid. A hole through a web thinner than the part is not (its record's `bottom`
    /// says it is through).
    pub through: bool,
    /// The bosses the record lies in, smallest diameter first: boss records of the same solid on
    /// a parallel axis whose cylinder holds the record's (its largest cylinder smaller than the
    /// boss's and within it, by [`LEVEL`]) and whose span along that axis overlaps the record's (by more than
    /// [`LEVEL`]; both spans include the faces the records' proofs consulted, such as a boss's
    /// free end). A coaxial feature beyond the boss's end is not in it. A boss is not its own
    /// host.
    pub hosts: Vec<String>,
    /// The other records of the same solid whose axis is the same line (any diameters), in
    /// document order: the bore through a boss, a counterbore's hole, a boss's turned steps.
    pub coaxial_with: Vec<String>,
    /// For a fillet or blend: the bosses whose cylindrical faces its faces share an edge with
    /// (a face of its own excepted: a blend recognised on a boss's own cylinder rounds nothing),
    /// the bosses it rounds, smallest diameter first. Empty for every other record.
    pub rounds: Vec<String>,
}

/// An axis line: its point nearest the origin and its direction, largest component positive.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Line {
    pub origin: V3,
    pub direction: V3,
}

/// Where every record of `part`'s `recognition` sits, in document order (refusals left out).
pub fn placements(part: &Part, recognition: &Recognition) -> Vec<Placement> {
    // A face of several regions reaches further than the one that is the record's: measure on the
    // copy with them apart, recognised a second time. No face number is given out.
    if recognition.features.owners.is_some()
        && let Some((copy, _)) = crate::regions::Regions::of(part).cut
    {
        return placements(&copy, &crate::correspondence::recognise(&copy));
    }
    let records: Vec<Record> = crate::recognition::document(recognition, part.faces.len())
        .records
        .into_iter()
        .filter(|r| !r.is_refusal())
        .collect();
    let axes: Vec<Option<Axis>> = records.iter().map(|r| axis_of(part, &r.faces)).collect();
    let all: Vec<usize> = (0..part.faces.len()).collect();
    // The extreme of a solid (every face, for faces of no solid) along a way, measured once.
    let mut extremes: Vec<(Option<usize>, V3, f64)> = Vec::new();
    let mut extreme = |solid: Option<usize>, d: V3| -> f64 {
        if let Some(&(_, _, x)) = extremes
            .iter()
            .find(|(s, e, _)| *s == solid && geom::dot(*e, d) > 1.0 - measure::PARALLEL)
        {
            return x;
        }
        let faces = solid
            .and_then(|s| part.solids.get(s))
            .map_or(&all, |s| &s.faces);
        let x = part.extent_along(faces, d).1;
        extremes.push((solid, d, x));
        x
    };
    let bosses: Vec<usize> = (0..records.len())
        .filter(|&i| records[i].family == "bosses" && axes[i].is_some())
        .collect();
    let by_diameter = |mut ids: Vec<usize>| -> Vec<String> {
        ids.sort_by(|&a, &b| {
            let r = |i: usize| axes[i].map_or(0.0, |a| a.radius);
            r(a).total_cmp(&r(b))
        });
        ids.into_iter().map(|i| records[i].id.clone()).collect()
    };
    // A record's faces with the ones its proof consulted (a hole's mouth chamfer and the face
    // it opens from, a boss's free end).
    let body: Vec<Vec<usize>> = records
        .iter()
        .map(|r| {
            let mut faces = r.faces.clone();
            faces.extend(r.constituent_faces.iter().copied());
            faces.sort_unstable();
            faces.dedup();
            faces
        })
        .collect();
    // The largest radius of a record's cylinders.
    let radius = |faces: &[usize]| {
        faces
            .iter()
            .filter_map(|&f| measure::axis(part, f))
            .map(|a| a.radius)
            .fold(0.0, f64::max)
    };
    let solid = |faces: &[usize]| faces.first().and_then(|&f| part.faces[f].solid);
    let solids: Vec<Option<usize>> = records.iter().map(|r| solid(&r.faces)).collect();
    let mut out = Vec::with_capacity(records.len());
    for (i, r) in records.iter().enumerate() {
        let axis = axes[i];
        // Without a cylinder face: the direction (and the axis point) the record publishes. Not
        // a pattern's: its direction is a pitch or a pattern axis, not a feature's own.
        let pattern = !r.members.is_empty() || r.family.ends_with("_patterns");
        let cylindrical = r.faces.iter().any(|&f| measure::axis(part, f).is_some());
        let published = if axis.is_none() && !pattern && !cylindrical {
            published_axis(&r.parameters)
        } else {
            None
        };
        let mut opens_on = Vec::new();
        if let Some(a) = axis {
            let d = canonical(a.direction);
            for way in [d, unsigned(geom::scale(d, -1.0))] {
                if (part.extent_along(&body[i], way).1 - extreme(solids[i], way)).abs() <= LEVEL {
                    opens_on.push(way);
                }
            }
        }
        let hosts = match axis {
            Some(a) => {
                let reach = radius(&r.faces);
                by_diameter(
                    bosses
                        .iter()
                        .copied()
                        .filter(|&b| b != i)
                        .filter(|&b| {
                            let Some(x) = axes[b] else { return false };
                            if !measure::parallel(x.direction, a.direction) {
                                return false;
                            }
                            // Its axis's distance from the boss's, square to them.
                            let off = geom::sub(a.point, x.point);
                            let across = geom::norm(geom::cross(off, x.direction));
                            let (lo, hi) = part.extent_along(&body[i], x.direction);
                            let (blo, bhi) = part.extent_along(&body[b], x.direction);
                            let held = radius(&records[b].faces);
                            solids[i] == solids[b]
                                && held - reach > LEVEL
                                && across + reach <= held + LEVEL
                                && hi.min(bhi) - lo.max(blo) > LEVEL
                        })
                        .collect(),
                )
            }
            None => Vec::new(),
        };
        let rounds = if matches!(r.family.as_str(), "fillets" | "blends") {
            by_diameter(
                bosses
                    .iter()
                    .copied()
                    .filter(|&b| {
                        let cylinders: Vec<usize> = records[b]
                            .faces
                            .iter()
                            .copied()
                            .filter(|&f| measure::axis(part, f).is_some())
                            .collect();
                        r.faces.iter().any(|&f| {
                            cylinders
                                .iter()
                                .any(|&g| g != f && !part.shared_edges(f, g).is_empty())
                        })
                    })
                    .collect(),
            )
        } else {
            Vec::new()
        };
        let coaxial_with = match axis {
            Some(a) => (0..records.len())
                .filter(|&j| {
                    j != i
                        && solids[j] == solids[i]
                        && axes[j].is_some_and(|b| measure::same_axis(&a, &b))
                })
                .map(|j| records[j].id.clone())
                .collect(),
            None => Vec::new(),
        };
        out.push(Placement {
            record: r.id.clone(),
            axis: match axis {
                Some(a) => Some(Line {
                    origin: a.foot(),
                    direction: canonical(a.direction),
                }),
                None => published.and_then(|(d, point)| {
                    let point = point?;
                    let t = geom::dot(point, d);
                    Some(Line {
                        origin: unsigned(geom::sub(point, geom::scale(d, t))),
                        direction: canonical(d),
                    })
                }),
            },
            part_axis: axis
                .map(|a| a.direction)
                .or(published.map(|(d, _)| d))
                .and_then(|d| {
                    (0..3).find(|&k| {
                        let mut unit = [0.0; 3];
                        unit[k] = 1.0;
                        measure::parallel(d, unit)
                    })
                }),
            through: opens_on.len() == 2,
            opens_on,
            hosts,
            coaxial_with,
            rounds,
        });
    }
    out
}

/// The axis a record publishes, as a unit direction with the axis point when it gives one: its
/// `axis` (a letter or three numbers), else its `long_axis`, `axis_direction` or `direction`;
/// the point is its `axis_point` or `axis_origin`.
fn published_axis(p: &serde_json::Map<String, serde_json::Value>) -> Option<(V3, Option<V3>)> {
    let vector = |key: &str| -> Option<V3> {
        match p.get(key)? {
            serde_json::Value::String(s) => match s.as_str() {
                "x" => Some([1.0, 0.0, 0.0]),
                "y" => Some([0.0, 1.0, 0.0]),
                "z" => Some([0.0, 0.0, 1.0]),
                _ => None,
            },
            serde_json::Value::Array(items) if items.len() == 3 => {
                let mut out = [0.0; 3];
                for (slot, item) in out.iter_mut().zip(items) {
                    *slot = item.as_f64().filter(|x| x.is_finite())?;
                }
                Some(out)
            }
            _ => None,
        }
    };
    let direction = ["axis", "long_axis", "axis_direction", "direction"]
        .into_iter()
        .find_map(|k| vector(k).and_then(geom::unit))?;
    let point = vector("axis_point").or_else(|| vector("axis_origin"));
    Some((direction, point))
}

/// The one axis line of `faces`' analytic cylinders (the first one's radius), or `None` when
/// they have none or lie on several lines.
fn axis_of(part: &Part, faces: &[usize]) -> Option<Axis> {
    let mut cylinders = faces.iter().filter_map(|&f| measure::axis(part, f));
    let first = cylinders.next()?;
    cylinders
        .all(|c| measure::same_axis(&first, &c))
        .then_some(first)
}

/// The direction with its largest component positive: exactly the unit X, Y or Z when it is
/// parallel to one ([`measure::parallel`]), with no negative zeros.
fn canonical(d: V3) -> V3 {
    let k = (0..3)
        .max_by(|&a, &b| d[a].abs().total_cmp(&d[b].abs()))
        .unwrap_or(2);
    let mut unit = [0.0; 3];
    unit[k] = 1.0;
    if measure::parallel(d, unit) {
        return unit;
    }
    unsigned(if d[k] < 0.0 { geom::scale(d, -1.0) } else { d })
}

/// `d` with its negative zeros made positive.
fn unsigned(d: V3) -> V3 {
    d.map(|x| x + 0.0)
}
