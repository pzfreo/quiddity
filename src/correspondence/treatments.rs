//! Edge treatments across a revision: a chamfer that now runs round new fillets
//! (`Correspondence::continuations`, from the fingerprints), and the faces a new turned end
//! chamfer only trimmed ([`end_chamfer_trims`], proved on the two parts' edges).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::kernel::brep::{Edge, Face, Part};
use crate::kernel::geom::{self, Bounds, Curve, Surface, V3};
use crate::kernel::sampling::{edge_interval, extremes_along};

use super::fingerprint::Fingerprints;
use super::{Class, Correspondence, Entry, same_value};

/// An old chamfer that carries on round new fillets: its own faces, mapped, lie on `anchor`, a new
/// chamfer of the same sizes, and the new chamfers in `extensions` (nothing was paired with them)
/// continue it across smooth edges round the fillets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Continuation {
    /// The old chamfer's id.
    pub old: String,
    /// The new chamfer holding the old one's faces.
    pub anchor: String,
    /// The new chamfers continuing it, ascending by id.
    pub extensions: Vec<String>,
}

/// What a feature borders, not the feature: changes of these alone leave a chamfer as it was.
const CONTEXT: [&str; 2] = ["adjacency", "neighbourhood"];

/// The continuations (see `Correspondence::continuations`). An old chamfer qualifies when it is
/// carried, or adapted only in what it borders, and every one of its faces is matched. Its anchor
/// is a new chamfer of the same sizes (`leg1`, `leg2`, `angle` and any other, within *rel*) holding
/// all of its mapped faces. From them, smooth edges reach across the faces of new chamfers of
/// those sizes; an extension is a new, unpaired one of those whose every face is reached and
/// either meets a new fillet or bridges two reached faces that each meet one. Nothing is found
/// unless the new revision adds fillets.
pub(super) fn continuations(
    old: &Fingerprints,
    new: &Fingerprints,
    features: &[Entry<String>],
    new_features: &[String],
    face_map: &[Option<usize>],
    rel: f64,
) -> Vec<Continuation> {
    let added = |id: &String| new_features.contains(id);
    let fillets: BTreeSet<usize> = new
        .features
        .iter()
        .filter(|f| f.family == "fillets" && added(&f.id))
        .flat_map(|f| f.faces.iter().copied())
        .collect();
    if fillets.is_empty() {
        return Vec::new();
    }
    let touches_fillet = |i: usize| {
        new.faces[i]
            .neighbours
            .iter()
            .any(|(j, _)| fillets.contains(j))
    };
    let mut out = Vec::new();
    for (e, was) in features.iter().zip(&old.features) {
        if was.family != "chamfers"
            || !(e.class == Class::Carried
                || (e.class == Class::Adapted
                    && e.changes.keys().all(|k| CONTEXT.contains(&k.as_str()))))
        {
            continue;
        }
        let mapped: Option<Vec<usize>> = was.faces.iter().map(|&i| face_map[i]).collect();
        let Some(mapped) = mapped.filter(|fs| !fs.is_empty()) else {
            continue;
        };
        let same_sizes = |sizes: &BTreeMap<String, f64>| {
            sizes.len() == was.sizes.len()
                && was
                    .sizes
                    .iter()
                    .all(|(k, a)| sizes.get(k).is_some_and(|b| same_value(*a, *b, rel)))
        };
        let bevels: Vec<_> = new
            .features
            .iter()
            .filter(|f| f.family == "chamfers" && same_sizes(&f.sizes))
            .collect();
        let Some(anchor) = bevels
            .iter()
            .find(|f| mapped.iter().all(|i| f.faces.contains(i)))
        else {
            continue;
        };
        let allowed: BTreeSet<usize> = bevels
            .iter()
            .flat_map(|f| f.faces.iter().copied())
            .collect();
        let mut reached: BTreeSet<usize> = mapped.iter().copied().collect();
        let mut pending: Vec<usize> = reached.iter().copied().collect();
        while let Some(i) = pending.pop() {
            for (j, arc) in &new.faces[i].neighbours {
                if arc == "smooth" && allowed.contains(j) && reached.insert(*j) {
                    pending.push(*j);
                }
            }
        }
        let mut extensions: Vec<String> = bevels
            .iter()
            .filter(|f| {
                added(&f.id)
                    && !f.faces.is_empty()
                    && f.faces.iter().all(|&i| {
                        // Two flat chamfers can be regions of one face: sharing it proves nothing.
                        !mapped.contains(&i)
                            && reached.contains(&i)
                            && (touches_fillet(i)
                                || new.faces[i]
                                    .neighbours
                                    .iter()
                                    .filter(|(j, arc)| {
                                        arc == "smooth" && reached.contains(j) && touches_fillet(*j)
                                    })
                                    .count()
                                    >= 2)
                    })
            })
            .map(|f| f.id.clone())
            .collect();
        if extensions.is_empty() {
            continue;
        }
        extensions.sort();
        out.push(Continuation {
            old: was.id.clone(),
            anchor: anchor.id.clone(),
            extensions,
        });
    }
    out
}

/// The faces a new turned end chamfer only trimmed (see [`end_chamfer_trims`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChamferTrim {
    /// The new chamfer's feature id.
    pub chamfer: String,
    /// Its conical face in the new revision.
    pub cone: usize,
    /// Each old face (first) whose new face (second) lies on the very same surface and keeps the
    /// old boundary but where the chamfer cut it: every new boundary edge off the chamfer is a
    /// retained part of an old one, shortened only to end on the chamfer, and an old edge lost
    /// whole joined two of the chamfer's neighbours inside its box. Ascending by old face.
    pub trimmed: Vec<[usize; 2]>,
}

/// Which faces each new turned end chamfer of *corr* only trimmed, proved on the parts' edges:
/// the revisions *old* and *new* that the fingerprints of *corr* were made from (`new_prints` the
/// new one's), the old part placed by the alignment first. A chamfer qualifies when it is new
/// (in `new_features`), turned, one conical face, and every face it meets is paired with an old
/// face on the same surface (by the correspondence, or as the only unpaired old face there), at
/// least one a cylinder and one a plane: any other neighbour leaves the proof incomplete. A
/// carried face needs no proof and is not listed. A feature all of whose faces are trimmed or
/// carried is where it was, whatever its faces' centroids did.
pub fn end_chamfer_trims(
    old: &Part,
    new: &Part,
    new_prints: &Fingerprints,
    corr: &Correspondence,
) -> Vec<ChamferTrim> {
    let (old, new) = (old.recognition_part(), new.recognition_part());
    let chamfers: Vec<_> = new_prints
        .features
        .iter()
        .filter(|f| {
            f.family == "chamfers"
                && f.traits.get("turned").map(String::as_str) == Some("true")
                && f.faces.len() == 1
                && corr.new_features.contains(&f.id)
        })
        .collect();
    if chamfers.is_empty() {
        return Vec::new();
    }
    // Every geometric test is in the new frame, also when the part moved.
    let a = &corr.alignment;
    let placement = std::array::from_fn(|i| {
        [
            a.rotation[i][0],
            a.rotation[i][1],
            a.rotation[i][2],
            a.translation[i],
        ]
    });
    let Ok(old) = old.transformed(&placement) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for chamfer in chamfers {
        let cone = chamfer.faces[0];
        if !new
            .faces
            .get(cone)
            .is_some_and(|f| matches!(f.surface, Surface::Cone { .. }))
        {
            continue;
        }
        let neighbours = new.neighbours(cone);
        let mut mapped = BTreeMap::new();
        for &j in &neighbours {
            let paired = corr.faces.iter().find(|e| {
                e.new == Some(j)
                    && matches!(e.class, Class::Carried | Class::Adapted)
                    && same_support(&old.faces[e.old], &new.faces[j])
            });
            if let Some(e) = paired {
                mapped.insert(e.old, j);
                continue;
            }
            let candidates: Vec<usize> = (0..old.faces.len())
                .filter(|&i| {
                    same_support(&old.faces[i], &new.faces[j])
                        && !corr.faces.iter().any(|e| e.old == i && e.new.is_some())
                })
                .collect();
            if let [i] = candidates.as_slice() {
                mapped.insert(*i, j);
            }
        }
        if mapped.len() != neighbours.len()
            || !neighbours
                .iter()
                .any(|&j| matches!(new.faces[j].surface, Surface::Cylinder { .. }))
            || !neighbours
                .iter()
                .any(|&j| matches!(new.faces[j].surface, Surface::Plane { .. }))
        {
            continue;
        }
        let supporters: BTreeSet<usize> = mapped.keys().copied().collect();
        let trimmed: Vec<[usize; 2]> = mapped
            .iter()
            .filter(|&(&i, &j)| trimmed_face(&old, new, i, j, cone, &supporters))
            .filter(|&(&i, _)| {
                !corr
                    .faces
                    .iter()
                    .any(|e| e.old == i && e.class == Class::Carried)
            })
            .map(|(&i, &j)| [i, j])
            .collect();
        out.push(ChamferTrim {
            chamfer: chamfer.id.clone(),
            cone,
            trimmed,
        });
    }
    out
}

/// The kernel's precision for the proofs, mm.
const TOL: f64 = 1e-5;
const DIRECTIONS: [V3; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

fn parallel(a: V3, b: V3) -> bool {
    geom::norm(geom::cross(a, b)) < TOL
}

/// The same plane (normal and offset) or cylinder (radius and axis line), the same way out.
fn same_support(a: &Face, b: &Face) -> bool {
    if a.reversed != b.reversed {
        return false;
    }
    match (&a.surface, &b.surface) {
        (Surface::Plane { frame: a }, Surface::Plane { frame: b }) => {
            geom::dist(a.z, b.z) < TOL && geom::dot(geom::sub(a.origin, b.origin), a.z).abs() < TOL
        }
        (
            Surface::Cylinder {
                frame: a,
                radius: r,
            },
            Surface::Cylinder {
                frame: b,
                radius: s,
            },
        ) => {
            (r - s).abs() < TOL
                && parallel(a.z, b.z)
                && geom::norm(geom::cross(geom::sub(a.origin, b.origin), a.z)) < TOL
        }
        _ => false,
    }
}

/// The same line or circle; any other curve is refused rather than taken as only trimmed.
fn same_curve(a: &Curve, b: &Curve) -> bool {
    match (a, b) {
        (Curve::Line { origin: a, dir: u }, Curve::Line { origin: b, dir: v }) => {
            parallel(*u, *v) && geom::norm(geom::cross(geom::sub(*a, *b), *u)) < TOL
        }
        (
            Curve::Circle {
                frame: a,
                radius: r,
            },
            Curve::Circle {
                frame: b,
                radius: s,
            },
        ) => (r - s).abs() < TOL && geom::dist(a.origin, b.origin) < TOL && parallel(a.z, b.z),
        _ => false,
    }
}

fn interval(e: &Edge) -> (f64, f64) {
    let (a, b) = edge_interval(&e.curve, e.start, e.end, e.same_sense, e.is_closed());
    (a.min(b), a.max(b))
}

/// Whether new edge *new* is a retained part of old edge *old*: on the same curve, within its
/// interval, and each end either the old one or a shortened one that now meets the chamfer, the
/// old end inside the chamfer's box.
fn retained_edge(
    old: &Edge,
    new: &Edge,
    on_chamfer: &impl Fn(V3) -> bool,
    region: &Bounds,
) -> bool {
    if !same_curve(&old.curve, &new.curve) {
        return false;
    }
    let (lo, hi) = interval(old);
    let (a, b) = interval(new);
    let mid = new.curve.value((a + b) / 2.);
    let unwrap = |p| {
        let t = old.curve.parameter(p);
        old.curve.period().map_or(t, |period| {
            t + (((lo + hi) / 2. - t) / period).round() * period
        })
    };
    let middle = unwrap(mid);
    let around_middle = |p| {
        let t = old.curve.parameter(p);
        old.curve
            .period()
            .map_or(t, |period| t + ((middle - t) / period).round() * period)
    };
    let (x, y) = (around_middle(new.start), around_middle(new.end));
    let (x, y) = (x.min(y), x.max(y));
    if x < lo - TOL || y > hi + TOL {
        return false;
    }
    // A full circle's ends coincide: only the whole interval is retained.
    if new.is_closed() {
        return old.is_closed() && ((b - a) - (hi - lo)).abs() < TOL;
    }
    if ((y - x) - (b - a)).abs() > TOL {
        return false;
    }
    [(lo, x), (hi, y)].iter().all(|&(was, now)| {
        (was - now).abs() < TOL
            || (region.contains(old.curve.value(was), TOL) && on_chamfer(old.curve.value(now)))
    })
}

/// Whether old face *i* became new face *j* only by the chamfer on new face *cone* cutting it.
fn trimmed_face(
    old: &Part,
    new: &Part,
    i: usize,
    j: usize,
    cone: usize,
    supporters: &BTreeSet<usize>,
) -> bool {
    if !same_support(&old.faces[i], &new.faces[j]) {
        return false;
    }
    let region = new.face_bounds(cone);
    let cone_edges = new.face_edges(cone);
    let vertices: Vec<V3> = cone_edges
        .iter()
        .flat_map(|&e| [new.edges[e].start, new.edges[e].end])
        .collect();
    let on_chamfer = |p| vertices.iter().any(|&q| geom::dist(p, q) < TOL);
    let old_edges = old.face_edges(i);
    let mut retained = BTreeSet::new();
    for e in new.face_edges(j) {
        if cone_edges.contains(&e) {
            continue;
        }
        let Some(was) = old_edges
            .iter()
            .find(|&&o| retained_edge(&old.edges[o], &new.edges[e], &on_chamfer, &region))
        else {
            return false;
        };
        retained.insert(*was);
    }
    old_edges.iter().all(|&e| {
        if retained.contains(&e) {
            return true;
        }
        // A sharp edge may vanish whole only between two of the chamfer's neighbours, inside
        // its box: not a lost slot, hole or far corner.
        let owners = &old.edge_faces()[e];
        owners.len() == 2 && owners.iter().all(|f| supporters.contains(f)) && {
            let edge = &old.edges[e];
            if !matches!(edge.curve, Curve::Line { .. } | Curve::Circle { .. }) {
                return false;
            }
            let (a, b) = interval(edge);
            [edge.start, edge.end]
                .into_iter()
                .chain(extremes_along(&edge.curve, (a, b), &DIRECTIONS))
                .all(|p| region.contains(p, TOL))
        }
    })
}
