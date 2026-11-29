//! How the parts of an assembly meet: cylinders that share an axis and meet along it, and flat
//! faces that face each other in one plane and overlap. Quiddity finds and reports them; what a
//! mate means (tapped, clearance, a fit) and which contact locates a part are the caller's.
//!
//! Ported from specify-core 9963b6df `src/mates.rs`: `cylinders` and `mated` (cylinder mates),
//! `touching` and `contacts_with_refusals` (planar contacts). Whether a cylinder is a bore or a
//! shaft is quiddity's cylinder evidence (`external`); the common area of two flat faces is
//! haecceity's [`crate::kernel::overlap::common_area_placed`].
//!
//! Each part is given with the placements of its instances (rows of `[R | t]`, as
//! [`crate::kernel::step::PartPlacement`] gives them). Every pair of instances is compared once,
//! a part's instances with each other too; `a` is always the earlier instance (by part, then
//! instance).

use serde::Serialize;

use crate::kernel::brep::Part;
use crate::kernel::geom::{self, V3};
use crate::kernel::measure;
use crate::kernel::overlap::common_area_placed;
use crate::kernel::step::Placement;

/// How far apart, mm, two axes, or the ends of two faces along them, may be and mate; also how
/// far apart two facing planes may be and touch.
pub const REACH: f64 = 0.01;
/// The least common area, mm², that counts as a contact.
pub const LEAST_AREA: f64 = 1e-3;

/// One face of one placed instance of one part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[non_exhaustive]
pub struct FaceRef {
    /// The part's index in the slice given.
    pub part: usize,
    /// The instance: the index of its placement.
    pub instance: usize,
    /// The face's index in its part.
    pub face: usize,
}

/// Two cylindrical faces of different instances on one axis, meeting along it (their spans
/// along the axis overlap or touch within [`REACH`]).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct CylinderMate {
    pub a: FaceRef,
    pub b: FaceRef,
    /// Whether `a` is a bore (its material outside it), not a shaft.
    pub bore_a: bool,
    /// Whether `b` is a bore.
    pub bore_b: bool,
    /// The diameters of `a` and `b`, mm.
    pub diameters: [f64; 2],
}

/// Two flat faces of different instances facing each other in one plane (within [`REACH`]),
/// overlapping by `area` mm² (more than [`LEAST_AREA`]).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Contact {
    pub a: FaceRef,
    pub b: FaceRef,
    pub area: f64,
}

/// A pair of facing, coplanar flat faces whose boxes meet but whose common area could not be
/// measured (a loop that does not close, or runs along an edge whose curve did not resolve).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Refusal {
    pub a: FaceRef,
    pub b: FaceRef,
    pub reason: String,
}

/// A part and the placements of its instances.
pub type Placed<'a> = (&'a Part, &'a [Placement]);

/// An instance: (part, instance, placement).
type Instance<'a> = (usize, usize, &'a Placement);

/// Every pair of instances, the earlier first.
fn instance_pairs<'a>(parts: &'a [Placed<'a>]) -> Vec<(Instance<'a>, Instance<'a>)> {
    let all: Vec<Instance<'a>> = parts
        .iter()
        .enumerate()
        .flat_map(|(p, (_, placements))| {
            placements.iter().enumerate().map(move |(i, at)| (p, i, at))
        })
        .collect();
    let mut out = Vec::new();
    for (x, &first) in all.iter().enumerate() {
        for &second in &all[x + 1..] {
            out.push((first, second));
        }
    }
    out
}

/// A cylinder in its part's frame: the axis through `origin` along `direction`, the face
/// spanning `span` along it from `origin`.
#[derive(Clone, Copy)]
struct Cylinder {
    face: usize,
    bore: bool,
    diameter: f64,
    origin: V3,
    direction: V3,
    span: (f64, f64),
}

impl Cylinder {
    fn placed(&self, at: &Placement) -> Cylinder {
        Cylinder {
            origin: place_point(at, self.origin),
            direction: place_direction(at, self.direction),
            ..*self
        }
    }
}

/// The part's cylinders from quiddity's cylinder evidence (analytic cylinders, and freeform
/// faces recovered as cylinders whose material side is proved), the diameter exact where the
/// surface is analytic. Faces whose surface did not resolve take no part.
fn cylinders(part: &Part) -> Vec<Cylinder> {
    crate::features::cylinders::analyse_cylinders(part)
        .into_iter()
        .filter(|c| !part.unresolved_faces().contains(&c.face))
        .map(|c| {
            let at = geom::dot(c.axis_point, c.direction);
            Cylinder {
                face: c.face,
                bore: !c.external,
                diameter: measure::axis(part, c.face).map_or(c.diameter, |a| 2.0 * a.radius),
                origin: c.axis_point,
                direction: c.direction,
                span: (c.s_lo - at, c.s_hi - at),
            }
        })
        .collect()
}

/// Whether `a` and `b` share an axis and meet along it.
fn mated(a: &Cylinder, b: &Cylinder) -> bool {
    let along = geom::dot(a.direction, b.direction);
    if along.abs() < 1.0 - 1e-6 {
        return false;
    }
    let w = geom::sub(b.origin, a.origin);
    let t = geom::dot(w, a.direction);
    let off = geom::sub(w, geom::scale(a.direction, t));
    if geom::norm(off) > REACH {
        return false;
    }
    let (p, q) = (t + along * b.span.0, t + along * b.span.1);
    let (lo, hi) = if p <= q { (p, q) } else { (q, p) };
    (lo - a.span.1).max(a.span.0 - hi) <= REACH
}

/// Every pair of cylindrical faces of different instances that share an axis and meet along
/// it, whatever their diameters: a screw's shaft in a tap drill, a tap drill under a clearance
/// hole, a pin in its bore.
pub fn cylinder_mates(parts: &[Placed<'_>]) -> Vec<CylinderMate> {
    let shapes: Vec<Vec<Cylinder>> = parts.iter().map(|(part, _)| cylinders(part)).collect();
    let mut out = Vec::new();
    for ((p, i, at_a), (q, j, at_b)) in instance_pairs(parts) {
        let mine: Vec<Cylinder> = shapes[p].iter().map(|c| c.placed(at_a)).collect();
        let theirs: Vec<Cylinder> = shapes[q].iter().map(|c| c.placed(at_b)).collect();
        for a in &mine {
            for b in &theirs {
                if mated(a, b) {
                    out.push(CylinderMate {
                        a: FaceRef {
                            part: p,
                            instance: i,
                            face: a.face,
                        },
                        b: FaceRef {
                            part: q,
                            instance: j,
                            face: b.face,
                        },
                        bore_a: a.bore,
                        bore_b: b.bore,
                        diameters: [a.diameter, b.diameter],
                    });
                }
            }
        }
    }
    out
}

/// A flat face in its part's frame, with its box.
struct Flat {
    face: usize,
    plane: measure::Plane,
    min: V3,
    max: V3,
}

/// A [`Flat`] placed, its box enlarged by [`REACH`].
struct PlacedFlat<'a> {
    flat: &'a Flat,
    normal: V3,
    point: V3,
    min: V3,
    max: V3,
}

fn flats(part: &Part) -> Vec<Flat> {
    (0..part.faces.len())
        .filter_map(|face| {
            let plane = measure::plane(part, face)?;
            let b = part.face_bounds(face);
            Some(Flat {
                face,
                plane,
                min: b.min,
                max: b.max,
            })
        })
        .collect()
}

impl Flat {
    fn placed(&self, at: &Placement) -> PlacedFlat<'_> {
        // The placed box of the box's eight corners holds the placed face.
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for corner in 0..8 {
            let c = [0, 1, 2].map(|k| {
                if corner >> k & 1 == 0 {
                    self.min[k]
                } else {
                    self.max[k]
                }
            });
            let p = place_point(at, c);
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        PlacedFlat {
            flat: self,
            normal: place_direction(at, self.plane.normal),
            point: place_point(at, self.plane.point),
            min: min.map(|v| v - REACH),
            max: max.map(|v| v + REACH),
        }
    }
}

/// Every pair of flat faces of different instances that face each other in one plane (within
/// [`REACH`]) and overlap by more than [`LEAST_AREA`], with the common area; and the facing,
/// coplanar pairs whose boxes meet but whose common area could not be measured, with why.
pub fn planar_contacts(parts: &[Placed<'_>]) -> (Vec<Contact>, Vec<Refusal>) {
    let shapes: Vec<Vec<Flat>> = parts.iter().map(|(part, _)| flats(part)).collect();
    let mut contacts = Vec::new();
    let mut refusals = Vec::new();
    for ((p, i, at_a), (q, j, at_b)) in instance_pairs(parts) {
        let mine: Vec<PlacedFlat> = shapes[p].iter().map(|f| f.placed(at_a)).collect();
        let theirs: Vec<PlacedFlat> = shapes[q].iter().map(|f| f.placed(at_b)).collect();
        for a in &mine {
            for b in &theirs {
                if geom::dot(a.normal, b.normal) > -1.0 + 1e-6
                    || geom::dot(geom::sub(b.point, a.point), a.normal).abs() > REACH
                    || (0..3).any(|k| a.min[k] > b.max[k] || b.min[k] > a.max[k])
                {
                    continue;
                }
                let refs = (
                    FaceRef {
                        part: p,
                        instance: i,
                        face: a.flat.face,
                    },
                    FaceRef {
                        part: q,
                        instance: j,
                        face: b.flat.face,
                    },
                );
                match common_area_placed(
                    (parts[p].0, a.flat.face, at_a),
                    (parts[q].0, b.flat.face, at_b),
                ) {
                    Ok(area) if area > LEAST_AREA => contacts.push(Contact {
                        a: refs.0,
                        b: refs.1,
                        area,
                    }),
                    Ok(_) => {}
                    Err(why) => refusals.push(Refusal {
                        a: refs.0,
                        b: refs.1,
                        reason: why.reason,
                    }),
                }
            }
        }
    }
    (contacts, refusals)
}

/// `p` placed: `R p + t`.
fn place_point(at: &Placement, p: V3) -> V3 {
    geom::add(place_direction(at, p), at.map(|row| row[3]))
}

/// `d` turned: `R d`.
fn place_direction(at: &Placement, d: V3) -> V3 {
    at.map(|row| row[0] * d[0] + row[1] * d[1] + row[2] * d[2])
}
