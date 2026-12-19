//! The records slots, pockets and channels publish (`quiddity._recess_records`), and what the
//! recess reductions read of a slot or pocket through [`Recess`].

use serde::{Deserialize, Serialize};

use super::body::BodyKey;
use super::placed::{Grid, Placed};
use crate::kernel::brep::Part;
use crate::kernel::geom::{self, Surface, V3};

pub const AXES: [char; 3] = ['x', 'y', 'z'];

internal_entry! {
/// The index of an axis letter.
pub fn axis_index(axis: char) -> usize {
    AXES.iter()
        .position(|&a| a == axis)
        .expect("an axis letter")
}
}

internal_entry! {
/// The axis that is neither of two others.
pub fn third_axis(a: usize, b: usize) -> usize {
    3 - a - b
}
}

/// A milled through-slot: two opposed parallel walls facing each other. `width` is the wall
/// separation along `width_axis`, `lo`/`hi` the ends along `long_axis`, `d_lo`/`d_hi` the
/// extent on the third (depth) axis. `body_key` is the source solid's key (`None` when it is
/// ambiguous); `end_radius` and `corner_radius` are `None` when unproved, never "square".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Slot {
    pub width_axis: char,
    pub long_axis: char,
    pub width: f64,
    pub length: f64,
    pub w_center: Placed<f64>,
    pub lo: Placed<f64>,
    pub hi: Placed<f64>,
    pub d_lo: Placed<f64>,
    pub d_hi: Placed<f64>,
    pub body_key: Option<BodyKey>,
    pub end_radius: Option<f64>,
    pub corner_radius: Option<f64>,
    /// The faces bounding the slot, once recognition has finished ([`RecessWalls`]).
    #[serde(flatten)]
    pub walls: RecessWalls,
}

/// What a recognised slot's or channel's own faces bound it with, read after reconciliation
/// from its defining faces (including end walls claimed then). Absent from records of the
/// single-family recognisers and from older records.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RecessWalls {
    /// The planar side walls, square to `width_axis`, ascending.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wall_faces: Vec<usize>,
    /// The planar wall closing each end (`lo`, then `hi`) along `long_axis`: the one defining
    /// plane square to it at that end. `None` where the end is open, rounded, or not one plane.
    #[serde(default, skip_serializing_if = "no_end_walls")]
    pub end_walls: [Option<usize>; 2],
    /// The centre line's end points at `lo` and `hi`, in file coordinates, unrounded (the
    /// record's scalar positions are published on a 0.01 mm grid).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_lo: Option<Placed<V3>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_hi: Option<Placed<V3>>,
}

fn no_end_walls(walls: &[Option<usize>; 2]) -> bool {
    walls.iter().all(Option::is_none)
}

impl RecessWalls {
    /// Read from *defining* faces of a recess whose width and length run along axes *w* and
    /// *l*, centred at *centre* and spanning `lo..hi` along *l* (raw, unpublished values).
    pub(crate) fn read(
        part: &Part,
        defining: &[usize],
        (w, l): (usize, usize),
        centre: V3,
        (lo, hi): (f64, f64),
    ) -> Self {
        let axis = |i: usize| {
            let mut a = [0.; 3];
            a[i] = 1.;
            a
        };
        let tol = |at: f64| super::policy::length_tol(at.abs(), 1e-9);
        let mut walls = Self::faces(part, defining, (axis(w), axis(l)), (lo, hi), tol);
        let point = |at: f64| {
            let mut p = centre;
            p[l] = at;
            Some(Placed::new(p, Grid::Figures(11)))
        };
        walls.end_lo = point(lo);
        walls.end_hi = point(hi);
        walls
    }

    /// The side walls among *defining* square to *w*, and the one end wall square to *l* at
    /// each of the levels `lo` and `hi` along *l* (within `tol(level)`); no end points.
    fn faces(
        part: &Part,
        defining: &[usize],
        (w, l): (V3, V3),
        (lo, hi): (f64, f64),
        tol: impl Fn(f64) -> f64,
    ) -> Self {
        let square_to = |d: V3| {
            move |&f: &usize| match &part.faces[f].surface {
                Surface::Plane { frame } if geom::dot(frame.z, d).abs() >= 1. - 1e-9 => {
                    Some((f, geom::dot(frame.origin, d)))
                }
                _ => None,
            }
        };
        let mut wall_faces: Vec<usize> = defining
            .iter()
            .filter_map(square_to(w))
            .map(|(f, _)| f)
            .collect();
        wall_faces.sort_unstable();
        wall_faces.dedup();
        let end = |at: f64| {
            let tol = tol(at);
            let mut found: Vec<usize> = defining
                .iter()
                .filter_map(square_to(l))
                .filter(|&(_, level)| (level - at).abs() <= tol)
                .map(|(f, _)| f)
                .collect();
            found.sort_unstable();
            found.dedup();
            match found.as_slice() {
                [one] => Some(*one),
                _ => None,
            }
        };
        Self {
            wall_faces,
            end_walls: [end(lo), end(hi)],
            end_lo: None,
            end_hi: None,
        }
    }

    /// An oriented slot's walls, read as a principal slot's are, along its own width and long
    /// directions. Its section is published to 0.0001 and its in-plane directions to six decimals, so
    /// an end wall is matched within the serialization quantum; the end points are where the
    /// centre line meets each end wall's own plane (else the published section's end), and
    /// the centre line lies midway between the side wall planes when both sides have one.
    pub(crate) fn read_oriented(
        part: &Part,
        defining: &[usize],
        slot: &super::oriented_slots::OrientedSlot,
    ) -> Self {
        let frame = &slot.source.frame;
        let (Some(w), Some(l)) = (
            geom::unit(slot.width_direction),
            geom::unit(slot.long_direction),
        ) else {
            return Self::default();
        };
        let origin = *frame.origin.raw();
        let project = |d: V3| {
            slot.source
                .section
                .boundary
                .iter()
                .map(|vertex| {
                    let [a, b] = vertex.point;
                    geom::dot(
                        geom::add(geom::scale(frame.u, a), geom::scale(frame.v, b)),
                        d,
                    )
                })
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                    (lo.min(x), hi.max(x))
                })
        };
        let (w_lo, w_hi) = project(w);
        let (lo, hi) = project(l);
        if !(w_lo.is_finite() && w_hi.is_finite() && lo.is_finite() && hi.is_finite()) {
            return Self::default();
        }
        let base = geom::dot(origin, l);
        let mut walls = Self::faces(part, defining, (w, l), (base + lo, base + hi), |_| {
            super::oriented_slots::SERIALIZATION_QUANTUM
        });
        let plane = |f: usize| match &part.faces[f].surface {
            Surface::Plane { frame } => Some((frame.origin, frame.z)),
            _ => None,
        };
        // Midway between the side walls when each side has one, measured from the frame origin.
        let w_base = geom::dot(origin, w);
        let sides: Vec<f64> = walls
            .wall_faces
            .iter()
            .filter_map(|&f| plane(f))
            .map(|(o, _)| geom::dot(o, w) - w_base)
            .collect();
        let middle = (w_lo + w_hi) / 2.;
        let below = sides
            .iter()
            .copied()
            .filter(|&x| x < middle)
            .reduce(f64::max);
        let above = sides
            .iter()
            .copied()
            .filter(|&x| x > middle)
            .reduce(f64::min);
        let w_mid = match (below, above) {
            (Some(a), Some(b)) => (a + b) / 2.,
            _ => middle,
        };
        let (d_lo, d_hi) = *slot.source.run_interval.raw();
        let centre = geom::add(
            geom::add(origin, geom::scale(w, w_mid)),
            geom::scale(frame.run, (d_lo + d_hi) / 2.),
        );
        let point = |at: f64, wall: Option<usize>| {
            let along = match wall.and_then(plane) {
                Some((o, n)) => geom::dot(geom::sub(o, centre), n) / geom::dot(l, n),
                None => at,
            };
            Some(Placed::new(
                geom::add(centre, geom::scale(l, along)),
                Grid::Figures(11),
            ))
        };
        walls.end_lo = point(lo, walls.end_walls[0]);
        walls.end_hi = point(hi, walls.end_walls[1]);
        // Projecting a distant plane onto a rounded long direction can lose the
        // wall altogether. Check the result against the two measured corners at
        // each end, halfway through the depth. Keep an already accurate reading.
        if let Some(check) = &frame.check
            && let super::run_precision::Domain::Polygon(corners) = &check.domain
            && let [a, b, c, d] = corners.as_slice()
        {
            let mid = |a, b| geom::scale(geom::add(a, b), 0.5);
            let mut points = [a, b, c, d].map(|c| mid(c.source[0], c.source[1]));
            points.sort_by(|a, b| geom::dot(*a, l).total_cmp(&geom::dot(*b, l)));
            let ends = [mid(points[0], points[1]), mid(points[2], points[3])];
            for (i, endpoint) in [&mut walls.end_lo, &mut walls.end_hi]
                .into_iter()
                .enumerate()
            {
                if walls.end_walls[i].is_some()
                    && endpoint.is_some_and(|p| geom::dist(*p, ends[i]) <= 0.002)
                {
                    continue;
                }
                let mut matching = defining.iter().copied().filter(|&face| {
                    plane(face).is_some_and(|(o, n)| {
                        geom::dot(n, l).abs() >= 1. - 1e-9
                            && geom::dot(geom::sub(ends[i], o), n).abs()
                                <= super::oriented_slots::SERIALIZATION_QUANTUM
                    })
                });
                if let Some(face) = matching.next()
                    && matching.next().is_none()
                {
                    walls.end_walls[i] = Some(face);
                    *endpoint = Some(Placed::new(ends[i], Grid::Figures(11)));
                }
            }
        }
        walls
    }

    /// A slot whose side walls are not among its defining faces (one found from its end caps
    /// alone): the planar faces of its solid on the two wall planes `w_center ± width/2`
    /// (within the width's publication half-step), facing into the slot and lying within its
    /// run and depth. Ascending; empty unless both sides have one.
    fn side_walls(part: &Part, defining: &[usize], slot: &Slot) -> Vec<usize> {
        let (w, l) = (axis_index(slot.width_axis), axis_index(slot.long_axis));
        let d = third_axis(w, l);
        let Some(solid) = defining.first().and_then(|&f| part.faces[f].solid) else {
            return Vec::new();
        };
        let unmeasured = super::unmeasured_faces(part);
        let centre = *slot.w_center.raw();
        let half_step = 0.005;
        let tol = |at: f64| half_step + super::policy::length_tol(at.abs(), 1e-9);
        let within = |lo: f64, hi: f64, a: f64, b: f64| a >= lo - tol(lo) && b <= hi + tol(hi);
        let mut sides = [false; 2];
        let mut found: Vec<usize> = part.solids[solid]
            .faces
            .iter()
            .copied()
            .filter(|f| !unmeasured.contains(f))
            .filter(|&f| {
                let Surface::Plane { frame } = &part.faces[f].surface else {
                    return false;
                };
                let Some(n) = part.face_normal(f, 0., 0.) else {
                    return false;
                };
                let level = frame.origin[w];
                let side = usize::from(level > centre);
                let wanted = centre + if side == 1 { 1. } else { -1. } * slot.width / 2.;
                let b = part.face_bounds(f);
                let ok = frame.z[w].abs() >= 1. - 1e-9
                    && (level - wanted).abs() <= tol(wanted)
                    && n[w] * (centre - level) > 0.
                    && within(*slot.lo.raw(), *slot.hi.raw(), b.min[l], b.max[l])
                    && within(*slot.d_lo.raw(), *slot.d_hi.raw(), b.min[d], b.max[d]);
                if ok {
                    sides[side] = true;
                }
                ok
            })
            .collect();
        if sides != [true, true] {
            return Vec::new();
        }
        found.sort_unstable();
        found
    }
}

/// Read every recognised slot's and channel's [`RecessWalls`] from its final defining faces.
/// A slot pattern's members are copies of its slots: each takes the walls of the slot it
/// equals (the first not yet taken), found before the slots change.
pub(crate) fn read_walls(part: &Part, features: &mut super::Features) {
    use super::recess_patterns::SlotPattern;
    let slots = &features.slots;
    let members: Vec<Vec<Option<usize>>> = features
        .slot_patterns
        .iter()
        .map(|pattern| {
            let (SlotPattern::SlotGrid { slots: copies, .. }
            | SlotPattern::SlotArray { slots: copies, .. }) = pattern;
            let mut taken = vec![false; slots.len()];
            copies
                .iter()
                .map(|copy| {
                    let k = (0..slots.len()).find(|&k| !taken[k] && slots[k] == *copy)?;
                    taken[k] = true;
                    Some(k)
                })
                .collect()
        })
        .collect();
    if let Some(defining) = features
        .defining
        .get("slots")
        .filter(|d| d.len() == features.slots.len())
    {
        for (slot, faces) in features.slots.iter_mut().zip(defining) {
            let (w, l) = (axis_index(slot.width_axis), axis_index(slot.long_axis));
            slot.walls = RecessWalls::read(
                part,
                faces,
                (w, l),
                slot.raw_center(),
                (*slot.lo.raw(), *slot.hi.raw()),
            );
            if slot.walls.wall_faces.is_empty() {
                slot.walls.wall_faces = RecessWalls::side_walls(part, faces, slot);
            }
        }
    }
    for (pattern, members) in features.slot_patterns.iter_mut().zip(members) {
        let (SlotPattern::SlotGrid { slots: copies, .. }
        | SlotPattern::SlotArray { slots: copies, .. }) = pattern;
        for (copy, k) in copies.iter_mut().zip(members) {
            if let Some(slot) = k.and_then(|k| features.slots.get(k)) {
                copy.walls = slot.walls.clone();
            }
        }
    }
    read_oriented_walls(part, features);
    if let Some(defining) = features
        .defining
        .get("channels")
        .filter(|d| d.len() == features.channels.len())
    {
        for (channel, faces) in features.channels.iter_mut().zip(defining) {
            let (w, l) = (
                axis_index(channel.width_axis),
                axis_index(channel.long_axis),
            );
            let mut centre = [0.; 3];
            centre[w] = *channel.w_center.raw();
            centre[third_axis(w, l)] = (channel.d_lo.raw() + channel.d_hi.raw()) / 2.;
            channel.walls = RecessWalls::read(
                part,
                faces,
                (w, l),
                centre,
                (*channel.lo.raw(), *channel.hi.raw()),
            );
        }
    }
}

/// Every oriented slot's [`RecessWalls`], and its pattern members', as [`read_walls`] reads a
/// slot's.
fn read_oriented_walls(part: &Part, features: &mut super::Features) {
    use super::oriented_slots::OrientedSlotPattern;
    let slots = &features.oriented_slots;
    let members: Vec<Vec<Option<usize>>> = features
        .oriented_slot_patterns
        .iter()
        .map(|pattern| {
            let (OrientedSlotPattern::OrientedSlotGrid { slots: copies, .. }
            | OrientedSlotPattern::OrientedSlotArray { slots: copies, .. }) = pattern;
            let mut taken = vec![false; slots.len()];
            copies
                .iter()
                .map(|copy| {
                    let k = (0..slots.len()).find(|&k| !taken[k] && slots[k] == *copy)?;
                    taken[k] = true;
                    Some(k)
                })
                .collect()
        })
        .collect();
    let Some(defining) = features
        .defining
        .get("oriented_slots")
        .filter(|d| d.len() == features.oriented_slots.len())
    else {
        return;
    };
    for (slot, faces) in features.oriented_slots.iter_mut().zip(defining) {
        slot.walls = RecessWalls::read_oriented(part, faces, slot);
    }
    for (pattern, members) in features.oriented_slot_patterns.iter_mut().zip(members) {
        let (OrientedSlotPattern::OrientedSlotGrid { slots: copies, .. }
        | OrientedSlotPattern::OrientedSlotArray { slots: copies, .. }) = pattern;
        for (copy, k) in copies.iter_mut().zip(members) {
            if let Some(slot) = k.and_then(|k| features.oriented_slots.get(k)) {
                copy.walls = slot.walls.clone();
            }
        }
    }
}

impl Slot {
    /// The measured centre, before the legacy record's two-decimal publication.
    pub(crate) fn raw_center(&self) -> V3 {
        let mut c = [0.; 3];
        let (w, l) = (axis_index(self.width_axis), axis_index(self.long_axis));
        c[w] = *self.w_center.raw();
        c[l] = (self.lo.raw() + self.hi.raw()) / 2.;
        c[third_axis(w, l)] = (self.d_lo.raw() + self.d_hi.raw()) / 2.;
        c
    }
}

/// A bounded blind recess: a slot capped by a floor, so with a `depth` (`d_hi - d_lo`) and the
/// side it opens to along the depth axis (`open_sign`). `edge_anchored` marks a corner notch,
/// located by the two envelope edges it touches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Pocket {
    pub width_axis: char,
    pub long_axis: char,
    pub width: f64,
    pub length: f64,
    pub depth: f64,
    pub w_center: Placed<f64>,
    pub lo: Placed<f64>,
    pub hi: Placed<f64>,
    pub d_lo: Placed<f64>,
    pub d_hi: Placed<f64>,
    pub open_sign: i32,
    pub edge_anchored: bool,
    /// A complete straight rectangular floor and four full-height inward planar walls
    /// prove a closed rectangular boundary. False leaves the boundary unclassified;
    /// absence of a proved end radius alone never establishes this property.
    #[serde(default)]
    pub rectangular_boundary: bool,
    /// Uniform radius only when every floor boundary is filleted with this radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_radius: Option<f64>,
    /// Individual floor transitions; omitted on legacy sharp-floor records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub floor_fillets: Vec<FloorFillet>,
    pub body_key: Option<BodyKey>,
    pub end_radius: Option<f64>,
    pub corner_radius: Option<f64>,
}

/// An analytic floor transition, identified by file face indices. The wall may be
/// planar or a depth-axis corner cylinder; `face` is the transverse cylinder, torus or spherical floor corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FloorFillet {
    pub face: usize,
    pub wall_face: usize,
    pub radius: f64,
}

/// A floored rectangular channel open at both longitudinal ends of its solid: its one defining
/// measurement is `width`; the rest is kept for identity.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Channel {
    pub width_axis: char,
    pub long_axis: char,
    pub width: f64,
    pub w_center: Placed<f64>,
    pub lo: Placed<f64>,
    pub hi: Placed<f64>,
    pub d_lo: Placed<f64>,
    pub d_hi: Placed<f64>,
    pub open_sign: i32,
    pub body_key: Option<BodyKey>,
    /// The faces bounding the channel, once recognition has finished ([`RecessWalls`]).
    #[serde(flatten)]
    pub walls: RecessWalls,
}

/// What the shared reductions read and rewrite of a slot or pocket.
pub trait Recess: Clone + PartialEq {
    /// Whether two readings share their directed opening (slots have no directed opening).
    fn same_opening(&self, _other: &Self) -> bool {
        true
    }
    /// Whether two equal-width readings assign the same physical width, run and opening.
    fn same_roles(&self, other: &Self) -> bool {
        self.width_axis() == other.width_axis() && self.long_axis() == other.long_axis()
    }
    fn width_axis(&self) -> usize;
    fn long_axis(&self) -> usize;
    fn width(&self) -> f64;
    fn w_center(&self) -> f64;
    fn lo(&self) -> f64;
    fn hi(&self) -> f64;
    fn d_lo(&self) -> f64;
    fn d_hi(&self) -> f64;
    fn edge_anchored(&self) -> bool {
        false
    }
    /// The record with new ends and length (`replace(record, lo=, hi=, length=)`).
    fn spanned(&self, lo: f64, hi: f64, length: f64) -> Self;
    fn set_end_radius(&mut self, radius: f64);
    fn set_corner_radius(&mut self, radius: f64);
    fn set_body_key(&mut self, key: Option<BodyKey>);

    fn depth_axis(&self) -> usize {
        third_axis(self.width_axis(), self.long_axis())
    }

    /// The mid-point in part coordinates (`_region_center`).
    fn region_center(&self) -> V3 {
        let mut c = [0.0; 3];
        c[self.width_axis()] = self.w_center();
        c[self.long_axis()] = (self.lo() + self.hi()) / 2.0;
        c[self.depth_axis()] = (self.d_lo() + self.d_hi()) / 2.0;
        c
    }
}

macro_rules! recess {
    ($record:ty, $anchored:expr, $sign:expr) => {
        impl $record {
            /// Publish positions only after reductions have measured the raw spans.
            pub(crate) fn published(mut self) -> Self {
                let publish = |v: Placed<f64>| Placed::new(*v.raw(), Grid::Decimals(2));
                self.w_center = publish(self.w_center);
                self.lo = publish(self.lo);
                self.hi = publish(self.hi);
                self.d_lo = publish(self.d_lo);
                self.d_hi = publish(self.d_hi);
                self
            }
        }
        impl Recess for $record {
            fn same_opening(&self, other: &Self) -> bool {
                ($sign)(self) == ($sign)(other)
            }
            fn same_roles(&self, other: &Self) -> bool {
                self.width_axis == other.width_axis
                    && self.long_axis == other.long_axis
                    && ($sign)(self) == ($sign)(other)
            }
            fn width_axis(&self) -> usize {
                axis_index(self.width_axis)
            }
            fn long_axis(&self) -> usize {
                axis_index(self.long_axis)
            }
            fn width(&self) -> f64 {
                self.width
            }
            fn w_center(&self) -> f64 {
                *self.w_center
            }
            fn lo(&self) -> f64 {
                *self.lo
            }
            fn hi(&self) -> f64 {
                *self.hi
            }
            fn d_lo(&self) -> f64 {
                *self.d_lo
            }
            fn d_hi(&self) -> f64 {
                *self.d_hi
            }
            fn spanned(&self, lo: f64, hi: f64, length: f64) -> Self {
                Self {
                    lo: lo.into(),
                    hi: hi.into(),
                    length,
                    ..self.clone()
                }
            }
            fn set_end_radius(&mut self, radius: f64) {
                self.end_radius = Some(radius);
            }
            fn set_corner_radius(&mut self, radius: f64) {
                self.corner_radius = Some(radius);
            }
            fn set_body_key(&mut self, key: Option<BodyKey>) {
                self.body_key = key;
            }
            fn edge_anchored(&self) -> bool {
                ($anchored)(self)
            }
        }
    };
}

recess!(Slot, |_: &Slot| false, |_: &Slot| 0);
recess!(Pocket, |p: &Pocket| p.edge_anchored, |p: &Pocket| p
    .open_sign);
