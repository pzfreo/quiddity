//! Whether matched faces and features moved (`Entry::moved`), from exact surface data: a face's
//! surface placement (a plane's normal and offset, an axis line, an apex or centre), never how
//! far its centroid travelled.

use crate::kernel::geom::{self, V3};

use super::align::Motion;
use super::fingerprint::{FaceFingerprint, Fingerprints};
use super::{Class, Entry, same_value};

/// The tolerances the comparisons use: `Thresholds::position_tol` of the scale, `angle_tol`,
/// and the relative tolerance an area agrees within.
#[derive(Clone, Copy)]
pub(crate) struct Tolerances {
    pub position: f64,
    pub angle: f64,
    pub area_rel: f64,
}

/// Whether old face *was*, moved by *m* and then translated by *d*, lies on the surface of new
/// face *now*: the same kind of surface, its axis (a plane's outward normal, signed) turned onto
/// the new one, and its placing point (a plane's offset along its normal, a cylinder's axis line,
/// a cone's apex, a sphere's or torus's centre) on the new one's. Surface parameters (a radius)
/// are not compared: a resized hole has not moved. `None` for a surface with no exact placement
/// (a freeform face), whose position the fingerprints hold only as a centroid.
pub(crate) fn on_surface(
    was: &FaceFingerprint,
    now: &FaceFingerprint,
    m: &Motion,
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
    let cos = tol.angle.cos();
    if was.surface != "sphere" {
        let (a0, a1) = (m.dir(was.axis?), now.axis?);
        let agree = geom::dot(a0, a1);
        let agree = if was.surface == "plane" {
            agree
        } else {
            agree.abs()
        };
        if agree < cos {
            return Some(false);
        }
    }
    let p0 = geom::add(m.point(was.support?), d);
    let gap = geom::sub(now.support?, p0);
    let off = match was.surface.as_str() {
        // A plane's support is a point of it (its centroid): only the offset along the normal
        // places the plane.
        "plane" => geom::dot(gap, now.axis?).abs(),
        // Any point of the axis places a cylinder.
        "cylinder" => {
            let a = now.axis?;
            geom::norm(geom::sub(gap, geom::scale(a, geom::dot(gap, a))))
        }
        _ => geom::norm(gap),
    };
    Some(off <= tol.position)
}

/// Whether each old face moved, under *m*, onto its match in *face_map* (`None` for a face with
/// no match, or none told by exact data). A face moved when its surface did (see
/// [`on_surface`]), or when it slid within its unmoved surface with its whole boundary: its area
/// is unchanged, its neighbours are the same faces, and every neighbour's surface is where the
/// old one is after the translation that takes the face's centroid to its new centroid, which
/// moved some of them. A face trimmed or extended by its neighbours (a hole cut into it, a
/// neighbour resized) changes area or keeps its neighbours in place, so it has not moved.
pub(crate) fn faces_moved(
    old: &Fingerprints,
    new: &Fingerprints,
    m: &Motion,
    face_map: &[Option<usize>],
    tol: Tolerances,
) -> Vec<Option<bool>> {
    let zero = [0.0; 3];
    (0..old.faces.len())
        .map(|a| {
            let b = face_map[a]?;
            let (was, now) = (&old.faces[a], &new.faces[b]);
            if !on_surface(was, now, m, zero, tol)? {
                return Some(true);
            }
            Some(slid(old, new, m, face_map, a, b, tol))
        })
        .collect()
}

/// See [`faces_moved`]: face *a* slid onto *b* within its unmoved surface.
fn slid(
    old: &Fingerprints,
    new: &Fingerprints,
    m: &Motion,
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
    let d = geom::sub(now.centroid, m.point(was.centroid));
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
        if on_surface(g, h, m, d, tol) != Some(true) {
            return false;
        }
        carried |= on_surface(g, h, m, [0.0; 3], tol) == Some(false);
    }
    carried
}

/// Set `moved` on every carried or adapted face and feature entry: a face's from
/// [`faces_moved`]; a feature's `true` when any of its matched faces moved, `false` when
/// some are matched and told and none moved, `None` when none are.
pub(crate) fn mark(
    old: &Fingerprints,
    moved: &[Option<bool>],
    features: &mut [Entry<String>],
    faces: &mut [Entry<usize>],
) {
    for e in faces.iter_mut() {
        if matches!(e.class, Class::Carried | Class::Adapted) {
            e.moved = moved[e.old];
        }
    }
    for (e, f) in features.iter_mut().zip(&old.features) {
        if !matches!(e.class, Class::Carried | Class::Adapted) {
            continue;
        }
        let told: Vec<bool> = f.faces.iter().filter_map(|&i| moved[i]).collect();
        e.moved = (!told.is_empty()).then(|| told.iter().any(|&x| x));
    }
}

/// Whether *m* takes the part of *prints* onto itself (`Correspondence::self_fit`).
pub(crate) fn self_fit(prints: &Fingerprints, m: &Motion, tol: Tolerances) -> bool {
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
                && on_surface(f, g, m, [0.0; 3], tol) == Some(true)
        })
    })
}
