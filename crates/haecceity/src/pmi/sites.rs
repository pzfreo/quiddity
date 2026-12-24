//! Shared face-interior sites and the physical annotation height, including legacy datum symbols.
use crate::{
    Part,
    geom::{self, V3},
    pmi::*,
};

/// Capital height in millimetres: a small-part floor plus a fit-view proportion.
pub fn text_height(largest_mm: f64) -> f64 {
    0.5 + 0.018 * largest_mm.max(0.)
}

/// A point strictly within a trimmed face and its outward normal. Centroids may lie in
/// holes, so check the trim and fall back to deterministic interior parameter stations.
pub fn face_site(part: &Part, f: usize) -> Option<(V3, V3)> {
    let face = part.faces.get(f)?;
    let domain = part.domain(f)?;
    let (u0, u1, v0, v1) = part.uv_bounds(f)?;
    let du = (u1 - u0).abs().max(1e-6) * 1e-5;
    let dv = (v1 - v0).abs().max(1e-6) * 1e-5;
    let mut sites = Vec::new();
    if let Some(p) = part.centre_to_try(f)
        && let Some(uv) = face.surface.parameters(p, None)
    {
        sites.push(uv);
    }
    for a in [0.5, 0.25, 0.75, 0.125, 0.875, 0.375, 0.625] {
        for b in [0.5, 0.25, 0.75, 0.125, 0.875, 0.375, 0.625] {
            sites.push((u0 + a * (u1 - u0), v0 + b * (v1 - v0)));
        }
    }
    for (u, v) in sites {
        if interior_uv(domain, (du, dv), (u, v)) {
            let point = face.surface.value(u, v);
            let normal = steady(face.surface.normal(u, v)?)?;
            if point.iter().all(|x| x.is_finite()) {
                return Some((
                    point,
                    geom::scale(normal, if face.reversed { -1. } else { 1. }),
                ));
            }
        }
    }
    None
}

/// A unit direction without the last bits a surface's trigonometry leaves on it: components
/// in steps of 2^-32, then normalised (exact in IEEE arithmetic). The libm of each platform
/// (macOS, Linux, wasm) rounds sin and cos its own way; a callout plane built on the raw
/// normal differed in its last bits between them (#406).
pub(crate) fn steady(d: V3) -> Option<V3> {
    const STEP: f64 = 4294967296.;
    geom::unit(d.map(|x| (x * STEP).round() / STEP))
}

fn interior_uv(domain: &crate::uv::FaceDomain, (du, dv): (f64, f64), (u, v): (f64, f64)) -> bool {
    [(u, v), (u - du, v), (u + du, v), (u, v - dv), (u, v + dv)]
        .iter()
        .all(|&(u, v)| domain.contains(u, v))
}

/// Alternative interior stations for an ISO surface symbol whose tip touches the face.
/// Prefer quarter stations so a finish need not share the datum's centroid anchor.
#[cfg(feature = "presentation")]
pub fn surface_sites(part: &Part, f: usize) -> Vec<(V3, V3)> {
    let Some(face) = part.faces.get(f) else {
        return Vec::new();
    };
    let Some(domain) = part.domain(f) else {
        return Vec::new();
    };
    let Some((u0, u1, v0, v1)) = part.uv_bounds(f) else {
        return Vec::new();
    };
    let margins = (
        (u1 - u0).abs().max(1e-6) * 1e-5,
        (v1 - v0).abs().max(1e-6) * 1e-5,
    );
    let mut sites = Vec::new();
    for a in [0.25, 0.75, 0.5, 0.125, 0.875, 0.375, 0.625] {
        for b in [0.5, 0.25, 0.75, 0.125, 0.875, 0.375, 0.625] {
            let (u, v) = (u0 + a * (u1 - u0), v0 + b * (v1 - v0));
            if !interior_uv(domain, margins, (u, v)) {
                continue;
            }
            let point = face.surface.value(u, v);
            if let Some(normal) = face.surface.normal(u, v)
                && point.iter().all(|x| x.is_finite())
            {
                sites.push((
                    point,
                    geom::scale(normal, if face.reversed { -1. } else { 1. }),
                ));
            }
        }
    }
    if let Some(site) = face_site(part, f) {
        sites.push(site);
    }
    sites
}

/// The faces a feature stands for, through its groups, derivations and datum, ascending.
pub(crate) fn feature_faces(p: &PartPmi, f: FeatureId) -> Vec<usize> {
    fn faces(p: &PartPmi, f: FeatureId, depth: usize, out: &mut Vec<usize>) {
        if depth > p.features.len() || f.0 >= p.features.len() {
            return;
        }
        match &p.features[f.0] {
            Feature::Items(items) => out.extend(items.iter().filter_map(|a| {
                if let Anchor::Face(f) = a {
                    Some(f.0)
                } else {
                    None
                }
            })),
            Feature::Group { members, .. } | Feature::Derived { from: members, .. } => {
                for f in members {
                    faces(p, *f, depth + 1, out);
                }
            }
            Feature::Datum(d) => {
                for f in p.datum_supports(*d) {
                    faces(p, f, depth + 1, out);
                }
            }
        }
    }
    let mut fs = Vec::new();
    faces(p, f, 0, &mut fs);
    fs.sort_unstable();
    fs.dedup();
    fs
}

pub fn feature_site(part: &Part, p: &PartPmi, f: FeatureId) -> Option<(V3, V3, usize)> {
    let mut fs = feature_faces(p, f);
    // Largest face first; faces of one size (a pattern's holes) by index, whatever rounding
    // noise separates their sizes (#406: Linux and macOS chose different holes).
    let step = 1e-6 * part.bounds().max_extent().max(1.);
    fs.sort_by_key(|&a| (-geom::quantized(part.face_bounds(a).diagonal(), step), a));
    fs.into_iter()
        .find_map(|f| face_site(part, f).map(|(p, n)| (p, n, f)))
}

/// A feature's callout site (#403): [`feature_site`], except that a hole (an internal
/// cylinder) is called out at its mouth, end-on, as a drawing does. The site moves along the
/// axis to the end of the face farther from the part's centre (on a tie, the end toward the
/// axis's larger coordinate); the axis there, pointing out of the hole, is returned as the
/// callout plane's normal, and the site's direction is away from the hole across the face.
/// Other features keep their site and no normal.
#[cfg(feature = "presentation")]
pub fn callout_site(part: &Part, p: &PartPmi, f: FeatureId) -> Option<(V3, V3, usize, Option<V3>)> {
    callout_sites(part, p, f).into_iter().next()
}

/// Every site [`callout_site`] could give: a hole's rim points at its mouth, in order of
/// preference; another feature's one site.
#[cfg(feature = "presentation")]
pub fn callout_sites(part: &Part, p: &PartPmi, f: FeatureId) -> Vec<(V3, V3, usize, Option<V3>)> {
    let Some((point, normal, face)) = feature_site(part, p, f) else {
        return Vec::new();
    };
    match mouth(part, face, point, normal) {
        Some((rims, axis)) => rims
            .into_iter()
            .map(|(at, away)| (at, away, face, Some(axis)))
            .collect(),
        None => vec![(point, normal, face, None)],
    }
}

#[cfg(feature = "presentation")]
fn mouth(part: &Part, face: usize, point: V3, normal: V3) -> Option<(Vec<(V3, V3)>, V3)> {
    let surface = &part.faces.get(face)?.surface;
    let geom::Surface::Cylinder { frame, .. } = surface else {
        return None;
    };
    let axis = geom::unit(frame.z)?;
    let from_axis = geom::sub(
        point,
        geom::add(
            frame.origin,
            geom::scale(axis, geom::dot(geom::sub(point, frame.origin), axis)),
        ),
    );
    if geom::dot(from_axis, normal) >= 0. {
        return None;
    }
    let (u, v) = surface.parameters(point, None)?;
    let (_, _, v0, v1) = part.uv_bounds(face)?;
    let domain = part.domain(face)?;
    let centre = part.bounds().centre();
    let up = if axis[geom::dominant_axis_preferring_z(axis)] < 0. {
        geom::scale(axis, -1.)
    } else {
        axis
    };
    let tie = 1e-6 * part.bounds().max_extent().max(1.);
    let margin = (v1 - v0).abs().max(1e-9) * 1e-9;
    let (end, q) = [v0.min(v1), v0.max(v1)]
        .map(|v| (v, surface.value(u, v)))
        .into_iter()
        .filter(|(v, q)| {
            (domain.contains(u, *v)
                || domain.contains(u, v + margin)
                || domain.contains(u, v - margin))
                && q.iter().all(|x| x.is_finite())
        })
        .max_by(|(_, a), (_, b)| {
            let far = |q: V3| geom::dot(geom::sub(q, centre), axis).abs();
            if (far(*a) - far(*b)).abs() > tie {
                far(*a).total_cmp(&far(*b))
            } else {
                geom::dot(*a, up).total_cmp(&geom::dot(*b, up))
            }
        })?;
    let out = if end > v {
        axis
    } else {
        geom::scale(axis, -1.)
    };
    // At the mouth, rim points to call it out from, the callout standing off the rim away
    // from the hole: first above the hole as its text reads (along the part's longest
    // direction across the axis), then below it, then either side; the layout takes the one
    // that places nearest (clear of the opening and of extension lines from its centre).
    let b = part.bounds();
    let mut axes = [0, 1, 2];
    axes.sort_by_key(|&a| (-geom::quantized(b.max[a] - b.min[a], tie), a));
    let mut rims = Vec::new();
    if let Some(along) = axes.iter().find_map(|&k| {
        let mut e = [0.; 3];
        e[k] = 1.;
        // Not the axis's own direction: its remainder there is rounding noise (#406).
        let across = geom::sub(e, geom::scale(axis, geom::dot(e, axis)));
        (geom::norm(across) > 0.1)
            .then(|| geom::unit(across))
            .flatten()
    }) && let Some(up) = geom::unit(geom::cross(out, along))
    {
        let centre = geom::sub(q, from_axis);
        let r = geom::norm(from_axis);
        for dir in [up, geom::scale(up, -1.), along, geom::scale(along, -1.)] {
            let rim = geom::add(centre, geom::scale(dir, r));
            // A rim point on the face's boundary (a hole split in halves along its seam) counts
            // on either side of it: in or out, not by rounding noise (#406).
            if let Some((ru, _)) = surface.parameters(rim, Some((u, end)))
                && [0., 1e-7, -1e-7]
                    .into_iter()
                    .any(|du| domain.contains(ru + du, v))
            {
                rims.push((rim, dir));
            }
        }
    }
    if rims.is_empty() {
        rims.push((q, normal));
    }
    Some((rims, out))
}

/// The direction a shaft's free end faces (#403): for a feature whose site is on an external
/// cylinder, its axis pointing to the end of the face farther from the part's centre. A callout
/// end-on to the shaft reads from that side.
#[cfg(feature = "presentation")]
pub fn shaft_end(part: &Part, p: &PartPmi, f: FeatureId) -> Option<V3> {
    let (point, normal, face) = feature_site(part, p, f)?;
    let surface = &part.faces.get(face)?.surface;
    let geom::Surface::Cylinder { frame, .. } = surface else {
        return None;
    };
    let axis = geom::unit(frame.z)?;
    let along = geom::dot(geom::sub(point, frame.origin), axis);
    let from_axis = geom::sub(point, geom::add(frame.origin, geom::scale(axis, along)));
    if geom::dot(from_axis, normal) <= 0. {
        return None;
    }
    let b = part.face_bounds(face);
    let centre = part.bounds().centre();
    let corners = (0..8).map(|i| {
        [
            if i & 1 == 0 { b.min[0] } else { b.max[0] },
            if i & 2 == 0 { b.min[1] } else { b.max[1] },
            if i & 4 == 0 { b.min[2] } else { b.max[2] },
        ]
    });
    let (lo, hi) = corners.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| {
        let t = geom::dot(geom::sub(q, centre), axis);
        (lo.min(t), hi.max(t))
    });
    Some(if hi.abs() >= lo.abs() {
        axis
    } else {
        geom::scale(axis, -1.)
    })
}
