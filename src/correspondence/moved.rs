//! Whether matched faces and features moved (`Entry::moved`), from exact surface data: a face's
//! surface placement (a plane's normal and offset, an axis line, an apex or centre), never how
//! far its centroid travelled.

use crate::kernel::geom::{self, V3};

use super::align::Motion;
use super::fingerprint::{FaceFingerprint, Fingerprints};
use super::{Change, Class, Entry, same_value};

/// The tolerances the comparisons use: `Thresholds::position_tol` of the scale, `angle_tol`,
/// and the relative tolerance an area agrees within.
#[derive(Clone, Copy)]
pub(crate) struct Tolerances {
    pub position: f64,
    pub angle: f64,
    pub area_rel: f64,
}

/// The motion taken, and on an axisymmetric alignment the line (a point and a unit direction,
/// in the new revision) about which its turn is free: placements are then compared relative to
/// the line, by distance along and from it, and directions by their angle to it, as the feature
/// and face matching compares them.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub m: Motion,
    pub axis: Option<(V3, V3)>,
}

impl Frame {
    /// A new-frame point's distance along the free line from its point, and from the line.
    fn split(o: V3, a: V3, x: V3) -> (f64, f64) {
        let v = geom::sub(x, o);
        let along = geom::dot(v, a);
        (along, geom::norm(geom::sub(v, geom::scale(a, along))))
    }

    /// How far new-frame points *p* (an old point already moved) and *q* are apart: about the
    /// free line, in distance along and from it only.
    pub fn gap(&self, p: V3, q: V3) -> f64 {
        match self.axis {
            Some((o, a)) => {
                let ((a1, r1), (a2, r2)) = (Self::split(o, a, p), Self::split(o, a, q));
                (a1 - a2).hypot(r1 - r2)
            }
            None => geom::dist(p, q),
        }
    }

    /// The cosine between new-frame directions *x* (an old one already turned) and *y*, as lines
    /// when *line*; about the free line, how alike their angles to it are.
    pub fn agreement(&self, x: V3, y: V3, line: bool) -> f64 {
        let fold = |c: f64| if line { c.abs() } else { c };
        match self.axis {
            Some((_, d)) => {
                let (a, b) = (fold(geom::dot(x, d)), fold(geom::dot(y, d)));
                (a * b + ((1.0 - a * a).max(0.0) * (1.0 - b * b).max(0.0)).sqrt()).min(1.0)
            }
            None => fold(geom::dot(x, y)).min(1.0),
        }
    }

    /// How far apart two new-frame lines of agreeing direction are, through *p* along *u* (an
    /// old one already moved) and *q* along *v*: the distance of *p* from the second line; about
    /// the free line, the difference of their distances from it when parallel to it, and else
    /// the gap between their points nearest it.
    pub fn line_gap(&self, p: V3, u: V3, q: V3, v: V3, cos: f64) -> f64 {
        match self.axis {
            None => {
                let gap = geom::sub(q, p);
                geom::norm(geom::sub(gap, geom::scale(v, geom::dot(gap, v))))
            }
            Some((o, a)) => {
                let (c0, c1) = (nearest_to(p, u, o, a), nearest_to(q, v, o, a));
                if geom::dot(v, a).abs() >= cos {
                    (Self::split(o, a, c0).1 - Self::split(o, a, c1).1).abs()
                } else {
                    self.gap(c0, c1)
                }
            }
        }
    }

    /// The new-frame displacement that takes old point *p*, moved, to new point *q*: about the
    /// free line only its part along the line, and `None` when their distances from the line
    /// differ (no translation along it takes one to the other).
    fn shift(&self, p: V3, q: V3, tol: f64) -> Option<V3> {
        let p = self.m.point(p);
        match self.axis {
            Some((o, a)) => {
                let ((a1, r1), (a2, r2)) = (Self::split(o, a, p), Self::split(o, a, q));
                ((r1 - r2).abs() <= tol).then(|| geom::scale(a, a2 - a1))
            }
            None => Some(geom::sub(q, p)),
        }
    }
}

/// The point of the line through *p* along *u* nearest the line through *o* along *a* (*p* when
/// they are parallel).
fn nearest_to(p: V3, u: V3, o: V3, a: V3) -> V3 {
    let w = geom::sub(p, o);
    let (b, d, e) = (geom::dot(u, a), geom::dot(u, w), geom::dot(a, w));
    let den = 1.0 - b * b;
    if den < 1e-12 {
        return p;
    }
    geom::add(p, geom::scale(u, (b * e - d) / den))
}

/// Whether old face *was*, moved by the frame's motion and then translated by *d*, lies on the
/// surface of new face *now*: the same kind of surface, its axis (a plane's outward normal,
/// signed) turned onto the new one, and its placing point (a plane's offset along its normal, a
/// cylinder's axis line, a cone's apex, a sphere's or torus's centre) on the new one's. About an
/// axisymmetric alignment's free line, each is compared relative to the line: the axis's angle
/// to it, a plane's offset from the line's point, a cylinder's axis line's distance from it (and,
/// across it, where it passes), a point's distance along and from it. Surface parameters (a
/// radius) are not compared: a resized hole has not moved. `None` for a surface with no exact
/// placement (a freeform face), whose position the fingerprints hold only as a centroid.
pub(crate) fn on_surface(
    was: &FaceFingerprint,
    now: &FaceFingerprint,
    frame: &Frame,
    d: V3,
    tol: Tolerances,
) -> Option<bool> {
    if !matches!(
        was.surface.as_str(),
        "plane" | "cylinder" | "cone" | "sphere" | "torus"
    ) {
        return None;
    }
    if was.surface != now.surface {
        return Some(false);
    }
    let m = &frame.m;
    let cos = tol.angle.cos();
    if was.surface != "sphere"
        && frame.agreement(m.dir(was.axis?), now.axis?, was.surface != "plane") < cos
    {
        return Some(false);
    }
    let p0 = geom::add(m.point(was.support?), d);
    let p1 = now.support?;
    let off = match (frame.axis, was.surface.as_str()) {
        // A plane's support is a point of it (its centroid): only the offset along the normal
        // places the plane.
        (None, "plane") => geom::dot(geom::sub(p1, p0), now.axis?).abs(),
        (Some((o, _)), "plane") => {
            let (n0, n1) = (m.dir(was.axis?), now.axis?);
            (geom::dot(geom::sub(p0, o), n0) - geom::dot(geom::sub(p1, o), n1)).abs()
        }
        // Any point of the axis places a cylinder.
        (_, "cylinder") => frame.line_gap(p0, m.dir(was.axis?), p1, now.axis?, cos),
        _ => frame.gap(p0, p1),
    };
    Some(off <= tol.position)
}

/// Whether each old face moved, under the frame, onto its match in *face_map* (`None` for a face with
/// no match, or none told by exact data). A face moved when its surface did (see
/// [`on_surface`]), or when it slid within its unmoved surface with its whole boundary: its area
/// is unchanged, its neighbours are the same faces, and every neighbour's surface is where the
/// old one is after the translation that takes the face's centroid to its new centroid, which
/// moved some of them. A face trimmed or extended by its neighbours (a hole cut into it, a
/// neighbour resized) changes area or keeps its neighbours in place, so it has not moved.
pub(crate) fn faces_moved(
    old: &Fingerprints,
    new: &Fingerprints,
    frame: &Frame,
    face_map: &[Option<usize>],
    tol: Tolerances,
) -> Vec<Option<bool>> {
    let zero = [0.0; 3];
    (0..old.faces.len())
        .map(|a| {
            let b = face_map[a]?;
            let (was, now) = (&old.faces[a], &new.faces[b]);
            if !on_surface(was, now, frame, zero, tol)? {
                return Some(true);
            }
            Some(slid(old, new, frame, face_map, a, b, tol))
        })
        .collect()
}

/// See [`faces_moved`]: face *a* slid onto *b* within its unmoved surface.
fn slid(
    old: &Fingerprints,
    new: &Fingerprints,
    frame: &Frame,
    face_map: &[Option<usize>],
    a: usize,
    b: usize,
    tol: Tolerances,
) -> bool {
    let (was, now) = (&old.faces[a], &new.faces[b]);
    let (Some(x), Some(y)) = (was.area, now.area) else {
        return false;
    };
    if !same_value(x, y, tol.area_rel) {
        return false;
    }
    // About a free line, only a slide along it is told.
    let Some(d) = frame.shift(was.centroid, now.centroid, tol.position) else {
        return false;
    };
    if geom::norm(d) <= tol.position {
        return false;
    }
    // The same neighbours, every one placed as the translation places it.
    let mapped: Option<Vec<usize>> = was.neighbours.iter().map(|(g, _)| face_map[*g]).collect();
    let Some(mut mapped) = mapped else {
        return false;
    };
    let mut theirs: Vec<usize> = now.neighbours.iter().map(|(h, _)| *h).collect();
    mapped.sort_unstable();
    theirs.sort_unstable();
    if mapped != theirs {
        return false;
    }
    let mut carried = false;
    for (g, _) in &was.neighbours {
        let h = face_map[*g].expect("mapped above");
        let (g, h) = (&old.faces[*g], &new.faces[h]);
        if on_surface(g, h, frame, d, tol) != Some(true) {
            return false;
        }
        carried |= on_surface(g, h, frame, [0.0; 3], tol) == Some(false);
    }
    carried
}

/// Set `moved` on every carried or adapted face and feature entry: a face's from
/// [`faces_moved`]; a feature's `true` when any of its matched faces moved, `false` when
/// some are matched and told and none moved, `None` when none are. Set `trimmed` on the faces
/// that kept their surface (see [`Entry::trimmed`]) and, unaligned, `unaligned_position` on the
/// features that moved.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mark(
    old: &Fingerprints,
    new: &Fingerprints,
    moved: &[Option<bool>],
    frame: &Frame,
    tol: Tolerances,
    aligned: bool,
    same_rel: f64,
    features: &mut [Entry<String>],
    faces: &mut [Entry<usize>],
) {
    for e in faces.iter_mut() {
        if !matches!(e.class, Class::Carried | Class::Adapted) {
            continue;
        }
        e.moved = moved[e.old];
        if let Some(b) = e.new
            && (e.class == Class::Adapted || !aligned)
        {
            let (was, now) = (&old.faces[e.old], &new.faces[b]);
            e.trimmed = on_surface(was, now, frame, [0.0; 3], tol) == Some(true)
                && was.parameters.len() == now.parameters.len()
                && was.parameters.iter().all(|(k, x)| {
                    now.parameters
                        .get(k)
                        .is_some_and(|y| same_value(*x, *y, same_rel))
                });
            surface_move(was, now, frame, tol, e);
        }
    }
    for (e, f) in features.iter_mut().zip(&old.features) {
        if !matches!(e.class, Class::Carried | Class::Adapted) {
            continue;
        }
        let told: Vec<bool> = f.faces.iter().filter_map(|&i| moved[i]).collect();
        e.moved = (!told.is_empty()).then(|| told.iter().any(|&x| x));
        if !aligned
            && e.moved == Some(true)
            && let Some(g) = e
                .new
                .as_ref()
                .and_then(|n| new.features.iter().find(|g| &g.id == n))
            && let (Some(p0), Some(p1)) = (f.position, g.position)
        {
            e.unaligned_position = Some(Change {
                old: super::rounded(p0),
                new: super::rounded(p1),
            });
        }
    }
}

/// Set a face entry's `offset`, `tilt` and `axis_move` (see [`Entry::offset`]): *was* and *now*
/// are its old and new faces, of the same exactly placed kind with an axis.
fn surface_move<T>(
    was: &FaceFingerprint,
    now: &FaceFingerprint,
    frame: &Frame,
    tol: Tolerances,
    e: &mut Entry<T>,
) {
    let plane = was.surface == "plane";
    if was.surface != now.surface
        || !(plane || matches!(was.surface.as_str(), "cylinder" | "cone" | "torus"))
    {
        return;
    }
    let (Some(a0), Some(a1), Some(p0), Some(p1)) = (was.axis, now.axis, was.support, now.support)
    else {
        return;
    };
    let m = &frame.m;
    let (a0, p0) = (m.dir(a0), m.point(p0));
    // As `on_surface` compares them: about a free line, directions by their angles to it.
    let tilt = frame.agreement(a0, a1, !plane).clamp(-1.0, 1.0).acos();
    e.tilt = (tilt > tol.angle).then(|| super::round(tilt.to_degrees()));
    if plane {
        let along = match frame.axis {
            // About a free line, a plane's offset from the line's point, whatever the turn.
            Some((o, _)) => geom::dot(geom::sub(p1, o), a1) - geom::dot(geom::sub(p0, o), a0),
            None => geom::dot(geom::sub(p1, p0), a1),
        };
        e.offset = (along.abs() > tol.position).then(|| super::round(along));
        return;
    }
    // About a free line the turn taken is arbitrary: the old placing point is turned about the
    // line into the new one's half-plane, so only its distances along and from the line count.
    let p0 = match frame.axis {
        Some((o, l)) => {
            let radial = |p: V3| {
                let v = geom::sub(p, o);
                geom::sub(v, geom::scale(l, geom::dot(v, l)))
            };
            let (u, w) = (radial(p0), radial(p1));
            let (nu, nw) = (geom::norm(u), geom::norm(w));
            if nu > tol.position && nw > tol.position {
                let (u, w) = (geom::scale(u, 1.0 / nu), geom::scale(w, 1.0 / nw));
                let (c, s) = (geom::dot(u, w), geom::dot(l, geom::cross(u, w)));
                let v = geom::sub(p0, o);
                let turned = geom::add(
                    geom::add(geom::scale(v, c), geom::scale(geom::cross(l, v), s)),
                    geom::scale(l, geom::dot(l, v) * (1.0 - c)),
                );
                geom::add(o, turned)
            } else {
                p0
            }
        }
        None => p0,
    };
    let d = geom::sub(p1, p0);
    let side = geom::sub(d, geom::scale(a1, geom::dot(d, a1)));
    e.axis_move = (geom::norm(side) > tol.position).then(|| side.map(super::round));
}

/// Whether the frame's motion takes the part of *prints* onto itself (`Correspondence::self_fit`),
/// about an axisymmetric alignment's free line whatever its turn about it.
pub(crate) fn self_fit(prints: &Fingerprints, frame: &Frame, tol: Tolerances) -> bool {
    let m = &frame.m;
    let identity = (0..3).all(|i| {
        (0..3).all(|j| (m.r[i][j] - f64::from(u8::from(i == j))).abs() <= tol.angle)
            && m.t[i].abs() <= tol.position
    });
    if identity {
        return true;
    }
    let same = |x: f64, y: f64| same_value(x, y, tol.area_rel);
    prints.faces.iter().all(|f| {
        prints.faces.iter().any(|g| {
            g.surface == f.surface
                && g.adjacency == f.adjacency
                && g.parameters.len() == f.parameters.len()
                && f.parameters
                    .iter()
                    .all(|(k, x)| g.parameters.get(k).is_some_and(|y| same(*x, *y)))
                && match (f.area, g.area) {
                    (Some(x), Some(y)) => same(x, y),
                    (x, y) => x.is_none() && y.is_none(),
                }
                && on_surface(f, g, frame, [0.0; 3], tol) == Some(true)
        })
    })
}
