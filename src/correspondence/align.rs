//! Step 1 of `correspond`: the rigid motion taking the old revision onto the new one, from
//! fingerprints distinctive in both (`docs/correspondence.md`, "Align"). Candidate pairs are
//! anchors whose motion-free fingerprints agree: unchanged features (by their axis line where
//! they have one) and faces (by their centroid and normal), and, where a face changed, what of it
//! survives a local change: a cylinder's, cone's or torus's axis line (its radii and angle the
//! same, its area not compared) and a plane (its neighbours' kinds the same). Hypotheses are
//! solved from two or three pairs at a time (the rotation from the directions and the offsets
//! between the anchors, by Horn's closed form, the quaternion version of Kabsch; then the
//! translation in least squares), and the one most anchors agree with wins (RANSAC, over a
//! deterministic sample).

// Matrix code reads clearest indexed.
#![allow(clippy::needless_range_loop)]

use std::cmp::Ordering;

use crate::kernel::geom::{self, V3};

use super::fingerprint::{FaceFingerprint, FeatureFingerprint, Fingerprints};
use super::{Alignment, Thresholds, multiset_distance, same_value};

/// A proper rigid motion: `p ↦ R p + t`. In JSON, `rotation` (rows of R) and `translation`, as
/// in `Alignment`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct Motion {
    #[serde(rename = "rotation")]
    pub r: [[f64; 3]; 3],
    #[serde(rename = "translation")]
    pub t: V3,
}

impl Motion {
    pub const IDENTITY: Motion = Motion {
        r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    pub fn point(&self, p: V3) -> V3 {
        geom::add(self.dir(p), self.t)
    }

    pub fn dir(&self, d: V3) -> V3 {
        [0, 1, 2].map(|i| geom::dot(self.r[i], d))
    }
}

/// What an anchor pins: a point; a line (an axis); or a plane (through its point, along its
/// outward normal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Point,
    Line,
    Plane,
}

/// An anchor: what it pins, placed by a point, and a direction where it has one: signed for a
/// face's normal and a plane's, unsigned for a feature's axis and a line's.
#[derive(Clone, Copy, Debug)]
struct Anchor {
    point: V3,
    dir: Option<V3>,
    kind: Kind,
    signed: bool,
}

/// A candidate pair: indices into the old and new anchor lists.
type Pair = (usize, usize);

/// A feature's anchor: its faces' centroid, with its axis (unsigned). A pattern's fingerprint
/// holds its members' layout but not their depth, so its centroid moves along their axes when
/// they deepen: where its members' faces are turned about parallel axes (cylinders, cones and
/// tori, any planes among them square to those axes), it anchors by its axis line instead, the
/// line through its centroid along them.
fn feature_anchor(
    f: &FeatureFingerprint,
    faces: &[FaceFingerprint],
    angle_tol: f64,
) -> Option<Anchor> {
    let point = f.position?;
    let pattern = super::fingerprint::family(&f.family).is_some_and(|t| t.members.is_some());
    let parallel = |a: V3, b: V3| geom::norm(geom::cross(a, b)) <= angle_tol;
    let mut axis: Option<V3> = None;
    let mut turned = true;
    for face in f.faces.iter().filter_map(|&i| faces.get(i)) {
        match (face.surface.as_str(), face.axis) {
            ("cylinder" | "cone" | "torus", Some(d)) => match axis {
                None => axis = Some(d),
                Some(a) => turned &= parallel(a, d),
            },
            ("plane", Some(_)) => {}
            _ => turned = false,
        }
    }
    let line = axis.filter(|&a| {
        pattern
            && turned
            && f.faces
                .iter()
                .filter_map(|&i| faces.get(i))
                .all(|face| face.surface != "plane" || face.axis.is_some_and(|n| parallel(a, n)))
    });
    Some(match line {
        Some(d) => Anchor {
            point,
            dir: Some(d),
            kind: Kind::Line,
            signed: false,
        },
        None => Anchor {
            point,
            dir: f.axis,
            kind: Kind::Point,
            signed: false,
        },
    })
}

fn face_anchor(f: &FaceFingerprint) -> Anchor {
    Anchor {
        point: f.centroid,
        dir: f.normal,
        kind: Kind::Point,
        signed: true,
    }
}

/// What of a changed face survives a local change: a cylinder's, cone's or torus's axis line,
/// and a plane (through its centroid, along its outward normal). `None` for other faces.
fn survivor_anchor(f: &FaceFingerprint) -> Option<Anchor> {
    match f.surface.as_str() {
        "cylinder" | "cone" | "torus" => Some(Anchor {
            point: f.support?,
            dir: Some(f.axis?),
            kind: Kind::Line,
            signed: false,
        }),
        "plane" => Some(Anchor {
            point: f.centroid,
            dir: Some(f.normal.or(f.axis)?),
            kind: Kind::Plane,
            signed: true,
        }),
        _ => None,
    }
}

/// Whether two faces could be one face changed locally: an axis surface's intrinsic parameters
/// (radius, half-angle, torus radii) the same, whatever its area; a plane's neighbours of the same
/// kinds, whatever its area.
fn same_survivor(a: &FaceFingerprint, b: &FaceFingerprint, rel: f64) -> bool {
    a.surface == b.surface
        && match a.surface.as_str() {
            "cylinder" | "cone" | "torus" => same_parameters(a, b, rel),
            "plane" => multiset_distance(&a.adjacency, &b.adjacency) == 0.0,
            _ => false,
        }
}

fn same_parameters(a: &FaceFingerprint, b: &FaceFingerprint, rel: f64) -> bool {
    a.parameters.len() == b.parameters.len()
        && a.parameters
            .iter()
            .all(|(k, x)| b.parameters.get(k).is_some_and(|y| same_value(*x, *y, rel)))
}

/// Whether two features could be the same feature unmoved and unchanged: everything but their
/// placement agrees.
fn same_feature(a: &FeatureFingerprint, b: &FeatureFingerprint, rel: f64) -> bool {
    // The source fillet faces already vote for alignment.
    !crate::features::is_fillet_aggregate(&a.family)
        && a.family == b.family
        && a.traits == b.traits
        && a.sizes.len() == b.sizes.len()
        && a.sizes
            .iter()
            .all(|(k, x)| b.sizes.get(k).is_some_and(|y| same_value(*x, *y, rel)))
        && a.neighbourhood == b.neighbourhood
}

fn same_face(a: &FaceFingerprint, b: &FaceFingerprint, rel: f64) -> bool {
    a.surface == b.surface
        && same_parameters(a, b, rel)
        && match (a.area, b.area) {
            (Some(x), Some(y)) => same_value(x, y, rel),
            _ => false,
        }
        && multiset_distance(&a.adjacency, &b.adjacency) == 0.0
}

/// Candidate pairs among items: each old item paired with every new one *same* accepts, keeping
/// only items with at most `max` candidates either way (a repeat seen more often than that
/// cannot anchor anything).
fn candidates<T>(
    old: &[T],
    new: &[T],
    same: impl Fn(&T, &T) -> bool,
    max: usize,
) -> Vec<(usize, usize, usize)> {
    let mut pairs = Vec::new();
    let mut per_new = vec![0usize; new.len()];
    for (i, a) in old.iter().enumerate() {
        let mine: Vec<usize> = (0..new.len()).filter(|&j| same(a, &new[j])).collect();
        for &j in &mine {
            per_new[j] += 1;
        }
        if !mine.is_empty() && mine.len() <= max {
            for &j in &mine {
                pairs.push((i, j, mine.len()));
            }
        }
    }
    pairs.retain(|&(_, j, _)| per_new[j] <= max);
    pairs
        .into_iter()
        .map(|(i, j, n)| (i, j, n.max(per_new[j])))
        .collect()
}

/// Both revisions' anchors (features first, then unchanged faces, then what survives of changed
/// ones) and the candidate pairs between them.
struct Candidates {
    old: Vec<Anchor>,
    new: Vec<Anchor>,
    pairs: Vec<Pair>,
    /// Per old anchor: a riser or step level, read in the frame's axes (`levels`). Such an
    /// anchor fits only a motion that keeps them ([`compare_counts`]).
    framed: Vec<bool>,
    /// Per old and per new anchor: the face it is read from (a face or what survives of one),
    /// `None` for a feature. A motion that pairs a face with the face of the same number keeps
    /// the files' face order ([`Candidates::same_numbers`]).
    old_face: Vec<Option<usize>>,
    new_face: Vec<Option<usize>>,
}

impl Candidates {
    fn of(old: &Fingerprints, new: &Fingerprints, th: &Thresholds) -> Candidates {
        // Anchors: features first, then faces.
        let mut old_anchors = Vec::new();
        let mut new_anchors = Vec::new();
        // (pair, candidates, tier: 0 unchanged, 1 a survivor; area, infinite for a feature).
        let mut pairs: Vec<(Pair, usize, u8, f64)> = Vec::new();
        let mut framed = Vec::new();
        let (mut old_face, mut new_face) = (Vec::new(), Vec::new());
        let feature_pairs = candidates(
            &old.features,
            &new.features,
            |a, b| same_feature(a, b, th.same_rel),
            th.anchor_candidates,
        );
        let mut index_old = vec![usize::MAX; old.features.len()];
        let mut index_new = vec![usize::MAX; new.features.len()];
        for (i, j, n) in feature_pairs {
            let (Some(a), Some(b)) = (
                feature_anchor(&old.features[i], &old.faces, th.angle_tol),
                feature_anchor(&new.features[j], &new.faces, th.angle_tol),
            ) else {
                continue;
            };
            if index_old[i] == usize::MAX {
                index_old[i] = old_anchors.len();
                old_anchors.push(a);
                old_face.push(None);
                framed.push(matches!(
                    old.features[i].family.as_str(),
                    "risers" | "step_levels"
                ));
            }
            if index_new[j] == usize::MAX {
                index_new[j] = new_anchors.len();
                new_anchors.push(b);
                new_face.push(None);
            }
            pairs.push(((index_old[i], index_new[j]), n, 0, f64::INFINITY));
        }
        let face_pairs = candidates(
            &old.faces,
            &new.faces,
            |a, b| same_face(a, b, th.same_rel),
            th.anchor_candidates,
        );
        let mut index_old = vec![usize::MAX; old.faces.len()];
        let mut index_new = vec![usize::MAX; new.faces.len()];
        for (i, j, n) in face_pairs {
            let Some(area) = old.faces[i].area else {
                continue;
            };
            if index_old[i] == usize::MAX {
                index_old[i] = old_anchors.len();
                old_anchors.push(face_anchor(&old.faces[i]));
                old_face.push(Some(i));
            }
            if index_new[j] == usize::MAX {
                index_new[j] = new_anchors.len();
                new_anchors.push(face_anchor(&new.faces[j]));
                new_face.push(Some(j));
            }
            pairs.push(((index_old[i], index_new[j]), n, 0, area));
        }
        // Faces without an unchanged partner: what survives of them.
        let changed = |faces: &[FaceFingerprint], index: &[usize]| -> Vec<(usize, Anchor)> {
            (0..faces.len())
                .filter(|&i| index[i] == usize::MAX)
                .filter_map(|i| Some((i, survivor_anchor(&faces[i])?)))
                .collect()
        };
        let (old_changed, new_changed) = (
            changed(&old.faces, &index_old),
            changed(&new.faces, &index_new),
        );
        let survivor_pairs = candidates(
            &old_changed,
            &new_changed,
            |a, b| same_survivor(&old.faces[a.0], &new.faces[b.0], th.same_rel),
            th.anchor_candidates,
        );
        let mut survivor_old = vec![usize::MAX; old_changed.len()];
        let mut survivor_new = vec![usize::MAX; new_changed.len()];
        for (i, j, n) in survivor_pairs {
            if survivor_old[i] == usize::MAX {
                survivor_old[i] = old_anchors.len();
                old_anchors.push(old_changed[i].1);
                old_face.push(Some(old_changed[i].0));
            }
            if survivor_new[j] == usize::MAX {
                survivor_new[j] = new_anchors.len();
                new_anchors.push(new_changed[j].1);
                new_face.push(Some(new_changed[j].0));
            }
            let area = old.faces[old_changed[i].0].area.unwrap_or(0.0);
            pairs.push(((survivor_old[i], survivor_new[j]), n, 1, area));
        }
        // The most distinctive first (fewest candidates; then features, then the larger faces,
        // then what survives of changed faces), as many as the budget allows.
        pairs.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)).then(b.3.total_cmp(&a.3)));
        pairs.truncate(th.anchor_pairs);
        // Faces and survivors are never framed.
        framed.resize(old_anchors.len(), false);
        Candidates {
            old: old_anchors,
            new: new_anchors,
            pairs: pairs.into_iter().map(|p| p.0).collect(),
            framed,
            old_face,
            new_face,
        }
    }

    /// How many old faces the pairs *kept* (a motion's inliers) take onto the new face of the
    /// same number, each counted once.
    fn same_numbers(&self, kept: &[Pair]) -> usize {
        let mut faces: Vec<usize> = kept
            .iter()
            .filter_map(|&(i, j)| self.old_face[i].filter(|f| self.new_face[j] == Some(*f)))
            .collect();
        faces.sort_unstable();
        faces.dedup();
        faces.len()
    }

    /// How far *m* leaves old anchor *a* from new anchor *b* (a point from a point, from a line
    /// or from a plane), when it turns *a*'s direction onto *b*'s and leaves it within *tol*.
    fn fit(&self, m: &Motion, (i, j): Pair, tol: f64, cos_tol: f64) -> Option<f64> {
        let (a, b) = (&self.old[i], &self.new[j]);
        if let (Some(da), Some(db)) = (a.dir, b.dir) {
            let c = geom::dot(m.dir(da), db);
            if (if a.signed { c } else { c.abs() }) < cos_tol {
                return None;
            }
        }
        let v = geom::sub(m.point(a.point), b.point);
        let d = match (a.kind, b.dir) {
            (Kind::Line, Some(db)) => geom::norm(geom::sub(v, geom::scale(db, geom::dot(v, db)))),
            (Kind::Plane, Some(db)) => geom::dot(v, db).abs(),
            _ => geom::norm(v),
        };
        (d <= tol).then_some(d)
    }

    /// How many pairs *m* takes each anchor onto its partner for (each anchor counted once),
    /// the rms of their distances, and every pair it does.
    fn inliers(&self, m: &Motion, tol: f64, cos_tol: f64) -> (usize, f64, Vec<Pair>) {
        let (count, _, rms, kept) = self.tally(m, tol, cos_tol);
        (count, rms, kept)
    }

    /// [`Candidates::inliers`], with how many of the anchors counted are not framed.
    fn tally(&self, m: &Motion, tol: f64, cos_tol: f64) -> (usize, usize, f64, Vec<Pair>) {
        let mut hit_old = vec![false; self.old.len()];
        let mut hit_new = vec![false; self.new.len()];
        let (mut count, mut unframed, mut sq) = (0, 0, 0.0);
        let mut kept = Vec::new();
        for &(i, j) in &self.pairs {
            let Some(d) = self.fit(m, (i, j), tol, cos_tol) else {
                continue;
            };
            kept.push((i, j));
            if !hit_old[i] && !hit_new[j] {
                hit_old[i] = true;
                hit_new[j] = true;
                count += 1;
                unframed += usize::from(!self.framed[i]);
                sq += d * d;
            }
        }
        (count, unframed, (sq / count.max(1) as f64).sqrt(), kept)
    }

    /// The new revision's points of *pairs*: each anchor's point and, for a signed direction
    /// with a direction, the point *scale* along it.
    fn new_points(&self, pairs: &[Pair], scale: f64) -> Vec<V3> {
        let mut to = Vec::new();
        for &(_, j) in pairs {
            let b = &self.new[j];
            to.push(b.point);
            if let (Some(db), true) = (b.dir, b.signed) {
                to.push(geom::add(b.point, geom::scale(db, scale)));
            }
        }
        to
    }

    /// The motion that best takes the old anchors of *pairs* onto their new ones, a line's
    /// direction onto its partner's reversed where *flip* says so; and, where it leaves a turn
    /// free (every direction it is fixed by is one line's), that line's direction in the new
    /// revision. The rotation is fitted to the
    /// directions and to the offsets between the anchors, which no motion changes (between two
    /// points, from a line to a point, between two lines); the translation then in least
    /// squares to the points, lines and planes. `None` when they do not fix a motion: no offset
    /// or direction to turn by, or a translation they leave free (two parallel lines alone).
    fn solve(
        &self,
        pairs: &[Pair],
        flip: impl Fn(usize) -> bool,
        scale: f64,
        tol: f64,
    ) -> Option<(Motion, Option<V3>)> {
        let mut from: Vec<V3> = Vec::new();
        let mut to: Vec<V3> = Vec::new();
        for (k, &(i, j)) in pairs.iter().enumerate() {
            let (a, b) = (&self.old[i], &self.new[j]);
            if let (Some(da), Some(db)) = (a.dir, b.dir) {
                let sign = if !a.signed && flip(k) { -scale } else { scale };
                from.push(geom::scale(da, scale));
                to.push(geom::scale(db, sign));
            }
            for &(i2, j2) in &pairs[k + 1..] {
                if let (Some(u), Some(v)) = (
                    offset(&self.old[i], &self.old[i2]),
                    offset(&self.new[j], &self.new[j2]),
                ) {
                    from.push(u);
                    to.push(v);
                }
            }
        }
        // A rotation needs one direction to turn by; it is fixed when they span a plane.
        if !from.iter().any(|p| geom::norm(*p) > 10.0 * tol) {
            return None;
        }
        let free = (!spread(&[&[[0.0; 3]][..], &from].concat(), tol))
            .then(|| {
                to.iter()
                    .copied()
                    .max_by(|p, q| geom::norm(*p).total_cmp(&geom::norm(*q)))
                    .and_then(geom::unit)
            })
            .flatten();
        let mut s = [[0.0; 3]; 3];
        for (p, q) in from.iter().zip(&to) {
            for x in 0..3 {
                for y in 0..3 {
                    s[x][y] += p[x] * q[y];
                }
            }
        }
        let r = rotation_of(s)?;
        let turned = Motion { r, t: [0.0; 3] };
        // The translation: each anchor pins its point's offset along the directions it fixes.
        let mut a = [[0.0; 3]; 3];
        let mut rhs = [0.0; 3];
        for &(i, j) in pairs {
            let (o, n) = (&self.old[i], &self.new[j]);
            let fixes: [[f64; 3]; 3] = match (o.kind, n.dir) {
                (Kind::Line, Some(d)) => std::array::from_fn(|x| {
                    std::array::from_fn(|y| f64::from(u8::from(x == y)) - d[x] * d[y])
                }),
                (Kind::Plane, Some(d)) => {
                    std::array::from_fn(|x| std::array::from_fn(|y| d[x] * d[y]))
                }
                _ => std::array::from_fn(|x| std::array::from_fn(|y| f64::from(u8::from(x == y)))),
            };
            let gap = geom::sub(n.point, turned.dir(o.point));
            for x in 0..3 {
                for y in 0..3 {
                    a[x][y] += fixes[x][y];
                    rhs[x] += fixes[x][y] * gap[y];
                }
            }
        }
        let (values, vectors) = jacobi(&mut a);
        // A direction no anchor fixes the translation along (a hundredth: lines eight degrees
        // apart).
        if values.iter().any(|v| *v < 1e-2) {
            return None;
        }
        let mut t = [0.0; 3];
        for k in 0..3 {
            let column = [vectors[0][k], vectors[1][k], vectors[2][k]];
            let along = geom::dot(column, rhs) / values[k];
            t = geom::add(t, geom::scale(column, along));
        }
        Some((Motion { r, t }, free))
    }

    /// *m* refitted to every pair of *kept*, each line's direction paired as *m* pairs it.
    fn refine(&self, m: &Motion, kept: &[Pair], scale: f64, tol: f64) -> Option<Motion> {
        let flip = |k: usize| {
            let (i, j) = kept[k];
            match (self.old[i].dir, self.new[j].dir) {
                (Some(da), Some(db)) => geom::dot(m.dir(da), db) < 0.0,
                _ => false,
            }
        };
        self.solve(kept, flip, scale, tol).map(|s| s.0)
    }
}

/// The offset from anchor *a* to anchor *b* that no motion changes, turning only with it:
/// between two points, from a line's nearest point to a point (or back), and between two lines
/// (across them where they are parallel, along their common perpendicular otherwise). `None`
/// with a plane, which fixes no point.
fn offset(a: &Anchor, b: &Anchor) -> Option<V3> {
    let foot = |line: &Anchor, p: V3| {
        let d = line.dir.unwrap_or([0.0; 3]);
        let v = geom::sub(p, line.point);
        geom::add(line.point, geom::scale(d, geom::dot(v, d)))
    };
    match (a.kind, b.kind) {
        (Kind::Plane, _) | (_, Kind::Plane) => None,
        (Kind::Point, Kind::Point) => Some(geom::sub(b.point, a.point)),
        (Kind::Line, Kind::Point) => Some(geom::sub(b.point, foot(a, b.point))),
        (Kind::Point, Kind::Line) => Some(geom::sub(foot(b, a.point), a.point)),
        (Kind::Line, Kind::Line) => {
            let (da, db) = (a.dir?, b.dir?);
            let n = geom::cross(da, db);
            if geom::norm(n) < 1e-3 {
                return Some(geom::sub(b.point, foot(a, b.point)));
            }
            // The closest points: a.point + s da and b.point + u db.
            let w = geom::sub(a.point, b.point);
            let (aa, ab, bb) = (geom::dot(da, da), geom::dot(da, db), geom::dot(db, db));
            let (aw, bw) = (geom::dot(da, w), geom::dot(db, w));
            let det = aa * bb - ab * ab;
            let s = (ab * bw - bb * aw) / det;
            let u = (aa * bw - ab * aw) / det;
            Some(geom::sub(
                geom::add(b.point, geom::scale(db, u)),
                geom::add(a.point, geom::scale(da, s)),
            ))
        }
    }
}

/// A hypothesis kept as the best so far: its motion, inlier count, how many of those are not
/// framed, rms, and the line it leaves the turn about free, if any.
#[derive(Clone, Copy)]
struct Kept {
    m: Motion,
    count: usize,
    unframed: usize,
    /// Faces taken onto the face of the same number ([`Candidates::same_numbers`]).
    same: usize,
    rms: f64,
    axis: Option<V3>,
}

type Best = Option<Kept>;

/// The alignment of *old* onto *new*.
pub fn align(old: &Fingerprints, new: &Fingerprints, th: &Thresholds) -> (Motion, Alignment) {
    let (motion, alignment, _) = align_all(old, new, th);
    (motion, alignment)
}

/// [`align`], and where the alignment is symmetric, every other distinct motion that fits as
/// well (`Alignment::symmetric`): another symmetric copy of the same anchors, another of the
/// turns about the axis of a turned part, or, where the anchors leave the turn about a line free,
/// the end-for-end flip when the anchors agree with it as well.
pub fn align_all(
    old: &Fingerprints,
    new: &Fingerprints,
    th: &Thresholds,
) -> (Motion, Alignment, Vec<Motion>) {
    let scale = old.scale.max(new.scale);
    let tol = th.position_tol * scale;
    let cos_tol = th.angle_tol.cos();

    let c = Candidates::of(old, new, th);
    let anchors = {
        let mut seen: Vec<usize> = c.pairs.iter().map(|p| p.0).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    };

    let (best, rivals) = search(&c, th, scale, tol, cos_tol);
    let accepted = |b: &Best| {
        b.filter(|k| {
            k.count >= th.min_inliers && k.count as f64 >= th.min_inlier_fraction * anchors as f64
        })
    };
    // `free`: the line a hypothesis fixed only by points on a line leaves the turn about.
    let (m, count, free) = match (accepted(&best[0]), accepted(&best[1])) {
        (Some(k), _) => (k.m, k.count, None),
        (None, Some(k)) => (k.m, k.count, k.axis),
        (None, None) => {
            let most = best.iter().flatten().map(|b| b.count).max().unwrap_or(0);
            let (m, alignment) = unaligned(anchors, most);
            return (m, alignment, Vec::new());
        }
    };
    // The file's own placement explains the change about as well (#514): CAD exports seldom
    // move a part, so its coordinates are evidence. Kept when the identity, by the same inlier
    // test, leaves at least `Thresholds::file_placement` of the best motion's inliers in place.
    let (m, count) = {
        let kept = c.inliers(&Motion::IDENTITY, tol, cos_tol).0;
        if kept < count && kept >= th.min_inliers && kept as f64 >= th.file_placement * count as f64
        {
            (Motion::IDENTITY, kept)
        } else {
            (m, count)
        }
    };
    // Refine on every inlier, then recount.
    let (_, _, kept) = c.inliers(&m, tol, cos_tol);
    let to = c.new_points(&kept, scale);
    let refined = c.refine(&m, &kept, scale, tol).unwrap_or(m);
    let (count2, rms2, _) = c.inliers(&refined, tol, cos_tol);
    let (m, count, rms) = if count2 >= count {
        (refined, count2, rms2)
    } else {
        (m, count, c.inliers(&m, tol, cos_tol).1)
    };
    // The line every anchor lies on, in the new revision: through its two furthest points.
    // Where every point is one (coincident duplicate solids, each anchored at the same centre),
    // they give no line: the solve's own free direction does (#503), not round-off.
    let line = free.and_then(|d| line_through(&to, tol).or(Some([to[0], d])));
    // On a turned part, fix the turn about the axis from the off-axis repeats.
    if let Some([o, d]) = line
        && let Some((turned, support, fold, others)) = resolve_turn(old, new, th, &m, o, d, scale)
    {
        return (
            turned,
            Alignment {
                found: true,
                rotation: turned.r,
                translation: turned.t,
                anchors,
                inliers: count + support,
                symmetric: fold > 1,
                axisymmetric: false,
                axis: None,
                fold: Some(fold),
                rms,
                alternative_motions: others
                    .iter()
                    .take(super::MAX_ALTERNATIVES)
                    .copied()
                    .collect(),
            },
            others,
        );
    }
    // The anchors leave the turn about the line free: take the turn nearest the identity, as
    // for any symmetric part. The line is the part's axis only when both revisions are bodies of
    // revolution about it; otherwise the anchors merely happen to lie on one line, and the part
    // is compared under the turn taken.
    let (m, rms) = match line {
        Some([o, d]) => {
            let m = nearest_turn(&m, o, d, tol, scale, |t| {
                let (n, _, kept) = c.inliers(t, tol, cos_tol);
                (n >= count).then(|| c.same_numbers(&kept))
            });
            (m, c.inliers(&m, tol, cos_tol).1)
        }
        None => (m, rms),
    };
    let axisymmetric = line.is_some_and(|[o, d]| {
        let near = 10.0 * tol;
        revolved_about(old, &m, o, d, near, th.angle_tol)
            && revolved_about(new, &Motion::IDENTITY, o, d, near, th.angle_tol)
    });
    let axis = line.filter(|_| axisymmetric);
    // Symmetric: another motion, distinctly different, that as many anchors agree with.
    let mut others: Vec<Motion> = Vec::new();
    let distinct = |others: &mut Vec<Motion>, r: Motion| {
        if !same_motion(&r, &m, tol, th.angle_tol, scale)
            && !others
                .iter()
                .any(|o| same_motion(o, &r, tol, th.angle_tol, scale))
        {
            others.push(r);
        }
    };
    // Only rivals distinct from the chosen motion and from each other (as `symmetric` always
    // asked) are refined, and at most a bounded number are tried. A rival with the chosen
    // rotation that pairs no anchor otherwise than the chosen motion does is no other
    // alignment: it differs only by a translation along what the anchors leave free (a
    // thickened plate grown up or down, its holes' axes, sides and one of its faces agreeing
    // either way). Any other rival, a turned one fitting other anchors included, is.
    let (_, _, chosen) = c.inliers(&m, tol, cos_tol);
    let conflicts = |kept: &[Pair]| {
        kept.iter()
            .any(|p| !chosen.contains(p) && chosen.iter().any(|q| q.0 == p.0 || q.1 == p.1))
    };
    let mut tried = 0;
    let mut raw: Vec<Motion> = Vec::new();
    let mut alike: Vec<Motion> = Vec::new();
    // On an axisymmetric part, a rival that is the chosen motion turned about the axis is the
    // free turn, which changes no face map and is not listed (the solve's own turn among them).
    let free_turn = |r: &Motion| {
        axis.is_some_and(|[o, d]| {
            let rel = r.r.map(|row| [0, 1, 2].map(|j| geom::dot(row, m.r[j])));
            let rel = Motion {
                r: rel,
                t: geom::sub(
                    r.t,
                    Motion {
                        r: rel,
                        t: [0.0; 3],
                    }
                    .dir(m.t),
                ),
            };
            geom::dot(rel.dir(d), d) >= cos_tol
                && geom::dist(rel.point(o), o) <= tol + scale * th.angle_tol
        })
    };
    for (r, n) in rivals.iter().filter(|(_, n)| *n >= count) {
        if same_motion(r, &m, tol, th.angle_tol, scale)
            || free_turn(r)
            || raw
                .iter()
                .chain(&alike)
                .any(|o| same_motion(o, r, tol, th.angle_tol, scale))
        {
            continue;
        }
        if same_rotation(r, &m, th.angle_tol) && !conflicts(&c.inliers(r, tol, cos_tol).2) {
            alike.push(*r);
            continue;
        }
        raw.push(*r);
        if tried >= super::MAX_ALTERNATIVES * 4 {
            continue;
        }
        tried += 1;
        // The rival as the best fit to its own inliers, like the chosen motion.
        let (_, _, kept) = c.inliers(r, tol, cos_tol);
        let refined = c
            .refine(r, &kept, scale, tol)
            .filter(|h| c.inliers(h, tol, cos_tol).0 >= *n);
        distinct(&mut others, refined.unwrap_or(*r));
    }
    // Symmetric as before: another distinct motion fits as well, or the anchors leave the turn
    // free.
    let symmetric = line.is_some() || !raw.is_empty();
    if let Some([o, d]) = line {
        // The anchors leave the turn about the line free, and the flip end for end about its
        // middle is another alignment when they agree with it as well.
        let along: Vec<f64> = to.iter().map(|p| geom::dot(geom::sub(*p, o), d)).collect();
        let (lo, hi) = along
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| {
                (l.min(*x), h.max(*x))
            });
        let middle = geom::add(o, geom::scale(d, 0.5 * (lo + hi)));
        let side = geom::unit(geom::cross(
            d,
            if d[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            },
        ));
        if let Some(side) = side {
            let flip = rotation_about(side, std::f64::consts::PI);
            let turn = Motion {
                r: flip,
                t: [0.0; 3],
            };
            let mut r = [[0.0; 3]; 3];
            for i in 0..3 {
                for j in 0..3 {
                    r[i][j] = (0..3).map(|k| flip[i][k] * m.r[k][j]).sum();
                }
            }
            let flipped = Motion {
                r,
                t: geom::add(middle, turn.dir(geom::sub(m.t, middle))),
            };
            if c.inliers(&flipped, tol, cos_tol).0 >= count {
                distinct(&mut others, flipped);
            }
        }
    }
    (
        m,
        Alignment {
            found: true,
            rotation: m.r,
            translation: m.t,
            anchors,
            inliers: count,
            symmetric,
            axisymmetric,
            axis,
            fold: None,
            rms,
            alternative_motions: others
                .iter()
                .take(super::MAX_ALTERNATIVES)
                .copied()
                .collect(),
        },
        others,
    )
}

/// No alignment: the identity, with how many *inliers* the best hypothesis had.
fn unaligned(anchors: usize, inliers: usize) -> (Motion, Alignment) {
    (
        Motion::IDENTITY,
        Alignment {
            found: false,
            rotation: Motion::IDENTITY.r,
            translation: [0.0; 3],
            anchors,
            inliers,
            symmetric: false,
            axisymmetric: false,
            axis: None,
            fold: None,
            rms: 0.0,
            alternative_motions: Vec::new(),
        },
    )
}

/// The hypotheses tried: the best motion fixed by points spanning a plane, and the best fixed
/// only by points on a line (an axisymmetric part: its rotation about the line is not
/// determined); and every motion tried with its inlier count.
fn search(
    c: &Candidates,
    th: &Thresholds,
    scale: f64,
    tol: f64,
    cos_tol: f64,
) -> ([Best; 2], Vec<(Motion, usize)>) {
    let mut best: [Best; 2] = [None, None];
    let mut rivals: Vec<(Motion, usize)> = Vec::new();
    for_each_sample(c.pairs.len(), th.hypotheses, |sample| {
        for (m, axis) in hypotheses(c, sample, scale, tol, cos_tol) {
            let best = &mut best[usize::from(axis.is_some())];
            let (count, unframed, rms, pairs) = c.tally(&m, tol, cos_tol);
            rivals.push((m, count));
            let kept = Kept {
                m,
                count,
                unframed,
                same: c.same_numbers(&pairs),
                rms,
                axis,
            };
            if better(&kept, best, tol, scale, cos_tol) {
                *best = Some(kept);
            }
        }
    });
    (best, rivals)
}

/// Each sample of *n* pairs to solve from: pairs of pairs, then triples, each all of them or
/// a deterministic sample of *hypotheses*.
fn for_each_sample(n: usize, hypotheses: usize, mut consider: impl FnMut(&[usize])) {
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |bound: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % bound as u64) as usize
    };
    if n >= 2 {
        if n * (n - 1) / 2 <= hypotheses {
            for a in 0..n {
                for b in a + 1..n {
                    consider(&[a, b]);
                }
            }
        } else {
            for _ in 0..hypotheses {
                let (a, b) = (next(n), next(n));
                if a != b {
                    consider(&[a, b]);
                }
            }
        }
    }
    if n >= 3 {
        if n * (n - 1) * (n - 2) / 6 <= hypotheses {
            for a in 0..n {
                for b in a + 1..n {
                    for c in b + 1..n {
                        consider(&[a, b, c]);
                    }
                }
            }
        } else {
            for _ in 0..hypotheses {
                let (a, b, c) = (next(n), next(n), next(n));
                if a != b && b != c && a != c {
                    consider(&[a, b, c]);
                }
            }
        }
    }
}

/// The motions the pairs of *sample* fix, each with the line it leaves the turn about free, if
/// any: one for each
/// way of pairing its lines' directions (a line's direction is unsigned) that fixes a motion and
/// leaves none of them out of place.
fn hypotheses(
    c: &Candidates,
    sample: &[usize],
    scale: f64,
    tol: f64,
    cos_tol: f64,
) -> Vec<(Motion, Option<V3>)> {
    let pairs: Vec<Pair> = sample.iter().map(|&k| c.pairs[k]).collect();
    let lines: Vec<usize> = (0..pairs.len())
        .filter(|&k| !c.old[pairs[k].0].signed && c.old[pairs[k].0].dir.is_some())
        .collect();
    let mut out = Vec::new();
    for signs in 0..1usize << lines.len() {
        let flip = |k: usize| {
            lines
                .iter()
                .position(|&l| l == k)
                .is_some_and(|bit| signs >> bit & 1 == 1)
        };
        let Some((m, free)) = c.solve(&pairs, flip, scale, tol) else {
            continue;
        };
        if pairs.iter().all(|&p| c.fit(&m, p, tol, cos_tol).is_some()) {
            out.push((m, free));
        }
    }
    out
}

/// Whether hypothesis *h* beats *best*: more inliers ([`compare_counts`]), then a clearly
/// smaller rms, then nearer the identity ([`identity_order`]). A hypothesis that leaves the
/// turn about a line free is as near as its nearest turn ([`turn_free_distance`]): the turn is
/// fixed only afterwards, so the turn the solve happened to give must not decide (the identity
/// turned half way round would otherwise tie with the end-for-end flip).
///
/// Neither [`compare_counts`] (which counts framed anchors only between motions that both keep
/// the frame axes) nor the margin of [`identity_order`] is transitive. Where three hypotheses
/// would each beat the next, the first kept wins: the result then follows the order hypotheses
/// are tried in, which is fixed (`for_each_sample` over the candidate pairs in their sorted
/// order), not the platform's round-off, except where that sort itself meets a tie in area.
fn better(h: &Kept, best: &Best, tol: f64, scale: f64, cos_tol: f64) -> bool {
    let Some(b) = best else {
        return true;
    };
    let more = compare_counts(
        &h.m,
        (h.count, h.unframed),
        &b.m,
        (b.count, b.unframed),
        cos_tol,
    );
    let near = |k: &Kept| match k.axis {
        Some(d) => turn_free_distance(&k.m, d, scale),
        None => distance_from_identity(&k.m, scale),
    };
    more.is_gt()
        || (more.is_eq()
            && (h.rms < b.rms - 0.1 * tol
                || ((h.rms - b.rms).abs() <= 0.1 * tol
                    && identity_order(
                        (&h.m, near(h), h.same),
                        (&b.m, near(b), b.same),
                        tol,
                        scale,
                    ) == Ordering::Less)))
}

/// What of [`distance_from_identity`] no turn of *m* about a line along unit direction *d* (in
/// the new frame) changes, at its least: `3 − max_θ trace(R(θ) M)`, with the maximum
/// `dᵀ M d + √(A² + B²)` in the terms of [`nearest_turn`], and the translation along the line,
/// `|t · d| / scale`, which a turn about it leaves as it is.
fn turn_free_distance(m: &Motion, d: V3, scale: f64) -> f64 {
    let k = [[0.0, -d[2], d[1]], [d[2], 0.0, -d[0]], [-d[1], d[0], 0.0]];
    let along = geom::dot(d, m.dir(d));
    let a = m.r[0][0] + m.r[1][1] + m.r[2][2] - along;
    let b: f64 = (0..3)
        .flat_map(|i| (0..3).map(move |j| (i, j)))
        .map(|(i, j)| k[i][j] * m.r[j][i])
        .sum();
    3.0 - along - a.hypot(b) + geom::dot(m.t, d).abs() / scale
}

/// How motion *a*'s inliers compare with *b*'s, each counted with how many are not framed (a
/// riser or step level). A framed record is read in the part's frame axes: along its height
/// axis, which may be any of x, y and z, with its spans and positions across it. It fits only a
/// motion that takes each frame axis onto itself (up to its sign), so between two such motions
/// every inlier counts; otherwise only those not framed, so that a symmetric part's twin that
/// keeps the axes does not win over the motion that turns them by its risers and levels alone.
fn compare_counts(
    a: &Motion,
    (a_all, a_unframed): (usize, usize),
    b: &Motion,
    (b_all, b_unframed): (usize, usize),
    cos_tol: f64,
) -> Ordering {
    let keeps_axes = |m: &Motion| (0..3).all(|k| m.r[k][k].abs() >= cos_tol);
    if keeps_axes(a) && keeps_axes(b) {
        a_all.cmp(&b_all)
    } else {
        a_unframed.cmp(&b_unframed)
    }
}

/// Which of two motions is preferred as nearer the identity: the smaller
/// [`distance_from_identity`], unless the two are within the position tolerance as a fraction of
/// the scale (*tol* / *scale*) of each other. Such a tie (a symmetric part's twins, a quarter
/// turn either way) is broken by a rule of the motions alone, so neither the order hypotheses
/// are tried in nor round-off decides it: the rotation's entries row by row, then the
/// translation in scales, the first that differ by more than the same margin, the smaller first.
/// `Equal` for motions alike within it. Before that rule, among tied motions the one taking more
/// faces onto the face of the same number comes first: exporters usually keep the face order, so
/// of a symmetric part's twins the one that does is the likelier. Each motion comes with its
/// distance from the identity (or what stands for it) and that count of faces.
fn identity_order(
    (a, da, sa): (&Motion, f64, usize),
    (b, db, sb): (&Motion, f64, usize),
    tol: f64,
    scale: f64,
) -> Ordering {
    let margin = tol / scale;
    if (da - db).abs() > margin {
        return da.total_cmp(&db);
    }
    if sa != sb {
        return sb.cmp(&sa);
    }
    let key = |m: &Motion| {
        m.r.into_iter()
            .flatten()
            .chain(m.t.map(|x| x / scale))
            .collect::<Vec<f64>>()
    };
    key(a)
        .into_iter()
        .zip(key(b))
        .find(|(x, y)| (x - y).abs() > margin)
        .map_or(Ordering::Equal, |(x, y)| x.total_cmp(&y))
}

/// The line through the two furthest apart of *points* (the first is a point on it, the second
/// its direction), from the first point's furthest. `None` when they lie within *tol* of one
/// point, whose round-off would give the direction.
fn line_through(points: &[V3], tol: f64) -> Option<[V3; 2]> {
    let a = points[0];
    let far = points
        .iter()
        .copied()
        .max_by(|p, q| geom::dist(*p, a).total_cmp(&geom::dist(*q, a)))
        .unwrap_or(a);
    let b = points
        .iter()
        .copied()
        .max_by(|p, q| geom::dist(*p, far).total_cmp(&geom::dist(*q, far)))
        .unwrap_or(a);
    if geom::dist(b, far) <= tol {
        return None;
    }
    geom::unit(geom::sub(b, far)).map(|d| [far, d])
}

/// *m* followed by the turn by *angle* about the line through *o* along unit *d*.
fn turned_about(m: &Motion, o: V3, d: V3, angle: f64) -> Motion {
    let rt = rotation_about(d, angle);
    let turn = Motion { r: rt, t: [0.0; 3] };
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| rt[i][k] * m.r[k][j]).sum();
        }
    }
    Motion {
        r,
        t: geom::add(o, turn.dir(geom::sub(m.t, o))),
    }
}

/// *m* turned about the line through *o* along unit *d* (in the new frame) by the turn that
/// leaves it nearest the identity ([`identity_order`], with the faces of the same number
/// *keeps* counts), among those *keeps* accepts (`Some`): no
/// turn, the turn whose rotation is nearest the identity (largest trace) and the one whose
/// translation is shortest, each in closed form. `trace(R(θ) M) = A cos θ + B sin θ + const`
/// with `A = trace M − dᵀ M d` and `B = trace(K M)` (K the cross-product matrix of *d*), largest
/// at `θ = atan2(B, A)`; likewise `|t(θ)|²` is smallest where `o · R(θ) v` is, `v = t − o`.
fn nearest_turn(
    m: &Motion,
    o: V3,
    d: V3,
    tol: f64,
    scale: f64,
    keeps: impl Fn(&Motion) -> Option<usize>,
) -> Motion {
    let k = [[0.0, -d[2], d[1]], [d[2], 0.0, -d[0]], [-d[1], d[0], 0.0]];
    let trace = m.r[0][0] + m.r[1][1] + m.r[2][2];
    let a = trace - geom::dot(d, m.dir(d));
    let b: f64 = (0..3)
        .flat_map(|i| (0..3).map(move |j| (i, j)))
        .map(|(i, j)| k[i][j] * m.r[j][i])
        .sum();
    let v = geom::sub(m.t, o);
    let at = geom::dot(o, v) - geom::dot(o, d) * geom::dot(v, d);
    let bt = geom::dot(o, geom::cross(d, v));
    let scored = |t: Motion, same: usize| (t, distance_from_identity(&t, scale), same);
    let start = scored(*m, keeps(m).unwrap_or(0));
    [b.atan2(a), (-bt).atan2(-at)]
        .into_iter()
        .map(|angle| turned_about(m, o, d, angle))
        .filter_map(|t| Some(scored(t, keeps(&t)?)))
        .fold(start, |best, t| {
            if identity_order((&t.0, t.1, t.2), (&best.0, best.1, best.2), tol, scale)
                == Ordering::Less
            {
                t
            } else {
                best
            }
        })
        .0
}

/// Whether every face of *f*, moved by *m*, is a surface of revolution about the line through
/// *o* along unit *d* (in the new frame), so that a turn about the line changes nothing: a plane
/// square to it, a cylinder, cone or torus whose axis lies along it, a sphere centred on it, each
/// within *near* (mm) and *angle_tol* (radians). A face it cannot tell about (a freeform surface,
/// or one without its axis or support) does not count against it.
fn revolved_about(f: &Fingerprints, m: &Motion, o: V3, d: V3, near: f64, angle_tol: f64) -> bool {
    let along = |a: V3| geom::norm(geom::cross(m.dir(a), d)) <= angle_tol;
    let on = |p: V3| {
        let v = geom::sub(m.point(p), o);
        geom::norm(geom::sub(v, geom::scale(d, geom::dot(v, d)))) <= near
    };
    f.faces.iter().all(
        |face| match (face.surface.as_str(), face.axis, face.support) {
            ("plane", Some(n), _) => along(n),
            ("cylinder" | "cone" | "torus", Some(a), Some(p)) => along(a) && on(p),
            ("sphere", _, Some(p)) => on(p),
            _ => true,
        },
    )
}

/// The rotation by *angle* about unit direction *d*.
fn rotation_about(d: V3, angle: f64) -> [[f64; 3]; 3] {
    let (s, c) = angle.sin_cos();
    let k = [[0.0, -d[2], d[1]], [d[2], 0.0, -d[0]], [-d[1], d[0], 0.0]];
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (1.0 - c) * d[i] * d[j] + s * k[i][j] + if i == j { c } else { 0.0 };
        }
    }
    r
}

/// The turn about an axisymmetric alignment's line (through *o* along *d*, in the new frame)
/// that the off-axis repeats agree on. Every pair of alike features (or faces) off the line votes
/// for the turn taking the old one, moved, onto the new one; the turns most old items vote for
/// win. A part with k-fold symmetry about the line has k winning turns, as alike as each other:
/// the one giving the motion nearest the identity is taken, as for any symmetric part, and k is
/// reported (`fold`). Returns the turned motion, how many old items agree with it, and k; `None`
/// when fewer than two off-axis items agree on any turn.
fn resolve_turn(
    old: &Fingerprints,
    new: &Fingerprints,
    th: &Thresholds,
    m: &Motion,
    o: V3,
    d: V3,
    scale: f64,
) -> Option<(Motion, usize, usize, Vec<Motion>)> {
    let tol = th.position_tol * scale;
    let cos_tol = th.angle_tol.cos();
    // (old key, new key, old anchor, new anchor); keys: features, then faces offset past them.
    let mut items: Vec<(usize, usize, Anchor, Anchor)> = Vec::new();
    let feature_pairs = candidates(
        &old.features,
        &new.features,
        |a, b| same_feature(a, b, th.same_rel),
        th.turn_candidates,
    );
    for (i, j, _) in feature_pairs {
        if let (Some(a), Some(b)) = (
            feature_anchor(&old.features[i], &old.faces, th.angle_tol),
            feature_anchor(&new.features[j], &new.faces, th.angle_tol),
        ) {
            items.push((i, j, a, b));
        }
    }
    let face_pairs = candidates(
        &old.faces,
        &new.faces,
        |a, b| same_face(a, b, th.same_rel),
        th.turn_candidates,
    );
    for (i, j, _) in face_pairs {
        items.push((
            old.features.len() + i,
            new.features.len() + j,
            face_anchor(&old.faces[i]),
            face_anchor(&new.faces[j]),
        ));
    }
    let split = |x: V3| {
        let v = geom::sub(x, o);
        let along = geom::dot(v, d);
        (along, geom::sub(v, geom::scale(d, along)))
    };
    // Votes: (turn, its tolerance, item).
    let mut votes: Vec<(f64, f64, usize)> = Vec::new();
    for (k, (_, _, a, b)) in items.iter().enumerate() {
        let (a1, ra) = split(m.point(a.point));
        let (a2, rb) = split(b.point);
        let r = geom::norm(rb);
        if r <= 10.0 * tol || (a1 - a2).abs() > tol || (geom::norm(ra) - r).abs() > tol {
            continue;
        }
        let angle = geom::dot(d, geom::cross(ra, rb)).atan2(geom::dot(ra, rb));
        votes.push((angle, tol / r + th.angle_tol, k));
    }
    votes.sort_by(|x, y| x.0.total_cmp(&y.0));
    // Clusters of agreeing turns, the one across ±π joined.
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    for v in 0..votes.len() {
        match clusters.last_mut() {
            Some(c) if votes[v].0 - votes[v - 1].0 <= votes[v].1 + votes[v - 1].1 => c.push(v),
            _ => clusters.push(vec![v]),
        }
    }
    if clusters.len() > 1 {
        let (first, last) = (votes[0], votes[votes.len() - 1]);
        if first.0 + 2.0 * std::f64::consts::PI - last.0 <= first.1 + last.1 {
            let mut joined = clusters.pop().unwrap();
            joined.append(&mut clusters[0]);
            clusters[0] = joined;
        }
    }
    // Each cluster's turn (the vote furthest from the line, the most exact) and how many old
    // items agree with it, directions included.
    let turned = |angle: f64| turned_about(m, o, d, angle);
    // (turn, old items agreeing, of them faces taken onto the face of the same number).
    let mut scored: Vec<(Motion, usize, usize)> = Vec::new();
    for c in &clusters {
        let Some(&best) = c
            .iter()
            .min_by(|x, y| votes[**x].1.total_cmp(&votes[**y].1))
        else {
            continue;
        };
        let motion = turned(votes[best].0);
        let agree: Vec<usize> = c
            .iter()
            .map(|&v| votes[v].2)
            .filter(|&k| {
                let (_, _, a, b) = &items[k];
                geom::dist(motion.point(a.point), b.point) <= tol
                    && match (a.dir, b.dir) {
                        (Some(da), Some(db)) => {
                            let c = geom::dot(motion.dir(da), db);
                            (if a.signed { c } else { c.abs() }) >= cos_tol
                        }
                        _ => true,
                    }
            })
            .collect();
        let same = |k: &usize| {
            let (i, j) = (items[*k].0, items[*k].1);
            i >= old.features.len() && i - old.features.len() == j - new.features.len()
        };
        let mut same_faces: Vec<usize> = agree
            .iter()
            .filter(|k| same(k))
            .map(|&k| items[k].0)
            .collect();
        same_faces.sort_unstable();
        same_faces.dedup();
        let mut keys: Vec<usize> = agree.into_iter().map(|k| items[k].0).collect();
        keys.sort_unstable();
        keys.dedup();
        scored.push((motion, keys.len(), same_faces.len()));
    }
    let most = scored.iter().map(|s| s.1).max()?;
    if most < 2 {
        return None;
    }
    let tied: Vec<&(Motion, usize, usize)> = scored.iter().filter(|s| s.1 == most).collect();
    let near = |s: &(Motion, usize, usize)| (s.0, distance_from_identity(&s.0, scale), s.2);
    let chosen = tied.iter().min_by(|x, y| {
        let (x, y) = (near(x), near(y));
        identity_order((&x.0, x.1, x.2), (&y.0, y.1, y.2), tol, scale)
    })?;
    let others = tied
        .iter()
        .filter(|t| !std::ptr::eq(**t, *chosen))
        .map(|t| t.0)
        .collect();
    Some((chosen.0, most, tied.len(), others))
}

fn distance_from_identity(m: &Motion, scale: f64) -> f64 {
    let trace = m.r[0][0] + m.r[1][1] + m.r[2][2];
    (3.0 - trace) + geom::norm(m.t) / scale
}

fn same_rotation(a: &Motion, b: &Motion, angle_tol: f64) -> bool {
    (0..3).all(|i| geom::dot(a.dir(b_axis(i)), b.dir(b_axis(i))) >= angle_tol.cos())
}

pub(super) fn same_motion(a: &Motion, b: &Motion, tol: f64, angle_tol: f64, scale: f64) -> bool {
    let rotation = same_rotation(a, b, angle_tol);
    // Compare where the two motions put points across the part, not their translations alone.
    rotation && geom::dist(a.t, b.t) <= tol + scale * angle_tol
}

fn b_axis(i: usize) -> V3 {
    let mut v = [0.0; 3];
    v[i] = 1.0;
    v
}

/// Whether the points span a plane (not all on one line): a rotation is determined by them.
fn spread(points: &[V3], tol: f64) -> bool {
    if points.len() < 3 {
        return false;
    }
    let a = points[0];
    let Some(far) = points
        .iter()
        .max_by(|p, q| geom::dist(**p, a).total_cmp(&geom::dist(**q, a)))
    else {
        return false;
    };
    let Some(u) = geom::unit(geom::sub(*far, a)) else {
        return false;
    };
    if geom::dist(*far, a) <= 10.0 * tol {
        return false;
    }
    points.iter().any(|p| {
        let d = geom::sub(*p, a);
        geom::norm(geom::sub(d, geom::scale(u, geom::dot(d, u)))) > 10.0 * tol
    })
}

/// The proper rotation and translation that best take *from* onto *to* in least squares
/// (Horn 1987: the largest eigenvector of a 4×4 symmetric matrix is the rotation's quaternion).
pub fn horn(from: &[V3], to: &[V3]) -> Option<Motion> {
    if from.len() != to.len() || from.is_empty() {
        return None;
    }
    let n = from.len() as f64;
    let mean = |ps: &[V3]| geom::scale(ps.iter().fold([0.0; 3], |s, p| geom::add(s, *p)), 1.0 / n);
    let (ca, cb) = (mean(from), mean(to));
    let mut s = [[0.0; 3]; 3];
    for (p, q) in from.iter().zip(to) {
        let (a, b) = (geom::sub(*p, ca), geom::sub(*q, cb));
        for i in 0..3 {
            for j in 0..3 {
                s[i][j] += a[i] * b[j];
            }
        }
    }
    let r = rotation_of(s)?;
    let m = Motion { r, t: [0.0; 3] };
    Some(Motion {
        r,
        t: geom::sub(cb, m.dir(ca)),
    })
}

/// The proper rotation *R* maximising the sum of `(R a)·b` over the pairs whose correlation
/// `Σ a bᵀ` is *s* (Horn 1987: the largest eigenvector of a 4×4 symmetric matrix is the
/// rotation's quaternion).
fn rotation_of(s: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let [[sxx, sxy, sxz], [syx, syy, syz], [szx, szy, szz]] = s;
    let mut nm = [
        [sxx + syy + szz, syz - szy, szx - sxz, sxy - syx],
        [syz - szy, sxx - syy - szz, sxy + syx, szx + sxz],
        [szx - sxz, sxy + syx, -sxx + syy - szz, syz + szy],
        [sxy - syx, szx + sxz, syz + szy, -sxx - syy + szz],
    ];
    let (values, vectors) = jacobi(&mut nm);
    let k = (0..4).max_by(|&a, &b| values[a].total_cmp(&values[b]))?;
    let q = [0, 1, 2, 3].map(|i| vectors[i][k]);
    let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm == 0.0 || norm.is_nan() {
        return None;
    }
    let [w, x, y, z] = q.map(|c| c / norm);
    let r = [
        [
            w * w + x * x - y * y - z * z,
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
        ],
        [
            2.0 * (x * y + w * z),
            w * w - x * x + y * y - z * z,
            2.0 * (y * z - w * x),
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            w * w - x * x - y * y + z * z,
        ],
    ];
    Some(r)
}

/// Eigenvalues and eigenvectors (columns) of a symmetric matrix, by cyclic Jacobi rotations.
fn jacobi<const N: usize>(a: &mut [[f64; N]; N]) -> ([f64; N], [[f64; N]; N]) {
    let mut v = [[0.0; N]; N];
    for (i, row) in v.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for _ in 0..100 {
        let off: f64 = (0..N)
            .flat_map(|i| (0..N).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| a[i][j] * a[i][j])
            .sum();
        let diag: f64 = (0..N).map(|i| a[i][i] * a[i][i]).sum();
        if off <= 1e-30 * diag.max(1e-300) {
            break;
        }
        for p in 0..N {
            for q in p + 1..N {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..N {
                    let (akp, akq) = (a[k][p], a[k][q]);
                    a[k][p] = c * akp - s * akq;
                    a[k][q] = s * akp + c * akq;
                }
                for k in 0..N {
                    let (apk, aqk) = (a[p][k], a[q][k]);
                    a[p][k] = c * apk - s * aqk;
                    a[q][k] = s * apk + c * aqk;
                }
                for row in v.iter_mut() {
                    let (vp, vq) = (row[p], row[q]);
                    row[p] = c * vp - s * vq;
                    row[q] = s * vp + c * vq;
                }
            }
        }
    }
    (std::array::from_fn(|i| a[i][i]), v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horn_recovers_a_rotation_and_translation() {
        let r = [[0.0, -1.0, 0.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]];
        let m = Motion {
            r,
            t: [5.0, -2.0, 7.5],
        };
        let from = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 4.0, 0.0],
            [1.0, 2.0, 3.0],
        ];
        let to: Vec<V3> = from.iter().map(|p| m.point(*p)).collect();
        let got = horn(&from, &to).unwrap();
        for i in 0..3 {
            for j in 0..3 {
                assert!((got.r[i][j] - r[i][j]).abs() < 1e-12, "{got:?}");
            }
            assert!((got.t[i] - m.t[i]).abs() < 1e-12);
        }
    }

    #[test]
    fn coincident_points_give_no_line() {
        // #503: three coincident copies of a part anchor at one centre; round-off between them
        // must not set the line the turn is resolved about.
        let p = [10.0, -5.0, 50.0];
        let points = [p, [p[0] + 1e-14, p[1], p[2] - 1e-14], p];
        assert!(line_through(&points, 1e-6).is_none());
        let [_, d] = line_through(&[p, [p[0], p[1], p[2] + 3.0]], 1e-6).unwrap();
        assert!((d[2].abs() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn collinear_points_do_not_fix_a_rotation() {
        assert!(!spread(&[[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], 1e-6));
        assert!(spread(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], 1e-6));
    }

    #[test]
    fn risers_and_levels_do_not_pick_a_twin_that_keeps_the_axes() {
        // corner-bracket-2020 turned 90 degrees about X: the turn fits 32 anchors; its twin, a
        // half turn about Y, also fits the part's 5 risers and step levels, read in the frame's
        // axes. The nearer turn wins; between motions that both keep the axes they still count.
        let (scale, tol, cos_tol) = (46.0, 46.0 * 1e-5, 1e-5f64.cos());
        let kept = |r, t, count, unframed| Kept {
            m: Motion { r, t },
            count,
            unframed,
            same: 0,
            rms: 0.0,
            axis: None,
        };
        let turn = kept(
            [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
            [0.0; 3],
            32,
            32,
        );
        let twin = kept(
            [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
            [17.0, 0.0, 0.0],
            37,
            32,
        );
        assert!(better(&turn, &Some(twin), tol, scale, cos_tol));
        assert!(!better(&twin, &Some(turn), tol, scale, cos_tol));
        let identity = kept(Motion::IDENTITY.r, [0.0; 3], 13, 12);
        let shifted = kept(Motion::IDENTITY.r, [-2.0, 0.0, 0.0], 14, 10);
        assert!(better(&shifted, &Some(identity), tol, scale, cos_tol));
    }

    #[test]
    fn a_tie_with_the_identity_is_broken_by_the_motions_alone() {
        // A quarter turn either way is as far from the identity; round-off below the margin
        // does not change which is preferred, in either order.
        let (scale, tol) = (50.0, 50.0 * 1e-5);
        let turn = |angle: f64, noise: f64| Motion {
            r: rotation_about([0.0, 0.0, 1.0], angle + noise),
            t: [noise; 3],
        };
        let identity_order = |a: &Motion, b: &Motion, tol, scale| {
            identity_order(
                (a, distance_from_identity(a, scale), 0),
                (b, distance_from_identity(b, scale), 0),
                tol,
                scale,
            )
        };
        let quarter = std::f64::consts::FRAC_PI_2;
        for noise in [0.0, 1e-9, -1e-9] {
            let (plus, minus) = (turn(quarter, noise), turn(-quarter, -noise));
            assert_eq!(identity_order(&plus, &minus, tol, scale), Ordering::Less);
            assert_eq!(identity_order(&minus, &plus, tol, scale), Ordering::Greater);
            assert_eq!(
                identity_order(&plus, &turn(quarter, 0.0), tol, scale),
                Ordering::Equal
            );
        }
        // Clearly nearer still wins.
        assert_eq!(
            identity_order(&turn(quarter, 0.0), &turn(-2.0 * quarter, 0.0), tol, scale),
            Ordering::Less
        );
    }
}
