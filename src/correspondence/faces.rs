//! Step 3 of `correspond`: matching faces (`docs/correspondence.md`, "Match the faces"). Seeds
//! come from faces that coincide after alignment (one surface, overlapping) and from the faces of
//! matched features; matches then propagate across the attributed adjacency graph, a face
//! matching a neighbour of a matched face's partner across an edge of the same kind. What no
//! seed reaches is assigned last, family by family of surface type, under the same margin rule
//! as the features.

// Matrix code reads clearest indexed.
#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeMap, HashMap};

use serde_json::json;

use super::{Change, Class, Ctx, Entry, Outcome, assign, multiset_changes, multiset_distance};
use super::{FaceFingerprint, same_value, sizes_distance};
use crate::kernel::geom;
use crate::kernel::geom::V3;

/// The surfaces the kernel integrates exactly; the rest are freeform.
const ANALYTIC: [&str; 5] = ["plane", "cylinder", "cone", "sphere", "torus"];

/// Remaining faces of one surface type beyond which the last, global assignment is not tried
/// (its cost grows with the cube): they are left unmatched.
const GLOBAL_LIMIT: usize = 400;

impl Ctx<'_> {
    /// The cost of old face *a* being new face *b*; `None` if their surface types differ.
    fn face_cost(&self, a: usize, b: usize) -> Option<f64> {
        let (fa, fb) = (&self.old.faces[a], &self.new.faces[b]);
        if fa.surface != fb.surface {
            return None;
        }
        let (sum, n) = sizes_distance(&fa.parameters, &fb.parameters);
        let parameters = if n == 0 { 0.0 } else { sum / n as f64 };
        let area = match (fa.area, fb.area) {
            (Some(x), Some(y)) => ((x - y).abs() / x.max(y).max(1e-12)).min(1.0),
            _ => 0.5,
        };
        let adjacency = multiset_distance(&fa.adjacency, &fb.adjacency);
        let direction = match ((fa.normal, fb.normal), (fa.axis, fb.axis)) {
            ((Some(x), Some(y)), _) => 0.5 * (1.0 - self.agreement(x, y, false)),
            (_, (Some(x), Some(y))) => 1.0 - self.agreement(x, y, true),
            _ => 0.0,
        };
        let position = self.displacement(self.gap(fa.centroid, fb.centroid));
        let placement = 0.5 * direction + 0.5 * position;
        Some(
            self.th.semantics_weight * (parameters + area)
                + self.th.neighbourhood_weight * adjacency
                + self.placement_weight() * placement,
        )
    }

    /// Whether old face *a* and new face *b* lie on one surface after alignment and overlap
    /// (estimated: areas within the overlap ratio, centroids within the rest of it of the smaller
    /// face's size).
    fn coincide(&self, a: usize, b: usize) -> bool {
        let (fa, fb) = (&self.old.faces[a], &self.new.faces[b]);
        // About an axisymmetric alignment's line nothing off it can be placed exactly.
        if self.axis.is_some() {
            return false;
        }
        let (tol, cos) = (self.tol(), self.th.angle_tol.cos());
        if fa.surface != fb.surface
            || fa.parameters.len() != fb.parameters.len()
            || !fa.parameters.iter().all(|(k, x)| {
                fb.parameters
                    .get(k)
                    .is_some_and(|y| same_value(*x, *y, self.th.same_rel))
            })
        {
            return false;
        }
        let (Some(xa), Some(xb)) = (fa.area, fb.area) else {
            return false;
        };
        if xa.min(xb) < self.th.overlap * xa.max(xb) {
            return false;
        }
        let ca = self.motion.point(fa.centroid);
        if geom::dist(ca, fb.centroid) > (1.0 - self.th.overlap) * xa.min(xb).sqrt() + tol {
            return false;
        }
        let parallel = |line: bool| match (fa.axis, fb.axis) {
            (Some(x), Some(y)) => {
                let c = geom::dot(self.motion.dir(x), y);
                (if line { c.abs() } else { c }) >= cos
            }
            _ => false,
        };
        let support = || match (fa.support, fb.support) {
            (Some(p), Some(q)) => Some((self.motion.point(p), q)),
            _ => None,
        };
        match fa.surface.as_str() {
            "plane" => {
                parallel(false)
                    && fb
                        .axis
                        .is_some_and(|n| geom::dot(geom::sub(ca, fb.centroid), n).abs() <= tol)
            }
            "cylinder" => {
                parallel(true)
                    && support().is_some_and(|(p, q)| {
                        let axis = fb.axis.unwrap_or([0.0; 3]);
                        let d = geom::sub(p, q);
                        geom::norm(geom::sub(d, geom::scale(axis, geom::dot(d, axis)))) <= tol
                    })
            }
            "cone" | "torus" => {
                parallel(true) && support().is_some_and(|(p, q)| geom::dist(p, q) <= tol)
            }
            "sphere" => support().is_some_and(|(p, q)| geom::dist(p, q) <= tol),
            _ => false,
        }
    }

    fn face_changes(&self, a: usize, b: usize) -> BTreeMap<String, Change> {
        let (fa, fb) = (&self.old.faces[a], &self.new.faces[b]);
        let mut out = BTreeMap::new();
        for (k, x) in &fa.parameters {
            let y = fb.parameters.get(k);
            if !y.is_some_and(|y| same_value(*x, *y, self.th.same_rel)) {
                out.insert(
                    format!("parameters.{k}"),
                    Change {
                        old: json!(x),
                        new: json!(y),
                    },
                );
            }
        }
        let freeform = !ANALYTIC.contains(&fa.surface.as_str());
        let rel = self.value_rel(if freeform {
            self.th.freeform_rel
        } else {
            self.th.same_rel
        });
        let same_area = match (fa.area, fb.area) {
            (Some(x), Some(y)) => same_value(x, y, rel),
            (None, None) => true,
            _ => false,
        };
        if !same_area {
            out.insert(
                "area".into(),
                Change {
                    old: json!(fa.area.map(super::round)),
                    new: json!(fb.area.map(super::round)),
                },
            );
        }
        if fa.adjacency != fb.adjacency {
            let (removed, added) = multiset_changes(&fa.adjacency, &fb.adjacency);
            out.insert(
                "adjacency".into(),
                Change {
                    old: json!(removed),
                    new: json!(added),
                },
            );
        }
        if self.aligned {
            let line = fa.normal.is_none() || fb.normal.is_none();
            let dir = |f: &super::FaceFingerprint| if line { f.axis } else { f.normal };
            let mut placed = BTreeMap::new();
            self.placement_changes(
                &mut placed,
                (dir(fa), Some(fa.centroid)),
                (dir(fb), Some(fb.centroid)),
                line,
                if freeform {
                    self.th.freeform_rel
                } else {
                    self.th.angle_tol
                },
                true,
            );
            for (k, v) in placed {
                let k = match k.as_str() {
                    "position" => "centroid".to_string(),
                    _ => k,
                };
                out.insert(k, v);
            }
        }
        out
    }

    /// The faces that are identical in both revisions (every measured value bit for bit) and
    /// whose counterpart is unique in both directions, when the chosen motion leaves the part
    /// where it was: nothing tells such a pair apart, so they are one face however close another
    /// face lies. Without it two faces nearer than the margin are ambiguous even when a part is
    /// compared with itself. Under any other motion (a symmetric part turned) a face that only
    /// landed in an old face's place is not that face, so none are paired.
    fn identical_faces(&self) -> Vec<Option<usize>> {
        let mut matches = vec![None; self.old.faces.len()];
        let identity = super::Motion::IDENTITY;
        let unmoved = (self.motion.r == identity.r && self.motion.t == identity.t)
            || super::align::same_motion(
                &self.motion,
                &identity,
                self.tol(),
                self.th.angle_tol,
                self.scale,
            );
        if !unmoved {
            return matches;
        }
        // `+ 0.0` folds -0.0 into 0.0; NaN keys never repeat across revisions in practice and,
        // if they do, only pair faces that are the same bits.
        let bits = |x: f64| (x + 0.0).to_bits();
        let v3 = |v: V3| v.map(bits);
        let key = |f: &FaceFingerprint| {
            (
                f.surface.clone(),
                f.parameters
                    .iter()
                    .map(|(k, x)| (k.clone(), bits(*x)))
                    .collect::<Vec<_>>(),
                f.axis.map(v3),
                f.support.map(v3),
                f.area.map(bits),
                v3(f.centroid),
                f.normal.map(v3),
                f.adjacency.clone(),
            )
        };
        let mut by_key: HashMap<_, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (a, f) in self.old.faces.iter().enumerate() {
            by_key.entry(key(f)).or_default().0.push(a);
        }
        for (b, f) in self.new.faces.iter().enumerate() {
            by_key.entry(key(f)).or_default().1.push(b);
        }
        for (olds, news) in by_key.values() {
            if let ([a], [b]) = (&olds[..], &news[..]) {
                matches[*a] = Some(*b);
            }
        }
        matches
    }

    /// The identical faces, then the geometrically coincident faces whose counterpart is unique
    /// in both directions.
    pub(super) fn coincident_faces(&self) -> Vec<Option<usize>> {
        let identical = self.identical_faces();
        let mut taken = vec![false; self.new.faces.len()];
        for &b in identical.iter().flatten() {
            taken[b] = true;
        }
        let mut matches = self.geometrically_coincident_faces();
        for (a, m) in matches.iter_mut().enumerate() {
            *m = match identical[a] {
                Some(b) => Some(b),
                None => m.filter(|&b| !taken[b]),
            };
        }
        matches
    }

    /// The geometrically coincident faces whose counterpart is unique in both directions.
    fn geometrically_coincident_faces(&self) -> Vec<Option<usize>> {
        let mut matches = vec![None; self.old.faces.len()];
        if !self.aligned || self.axis.is_some() {
            return matches;
        }
        let mut per_old = vec![0; self.old.faces.len()];
        let mut per_new = vec![0; self.new.faces.len()];
        for (a, candidate) in matches.iter_mut().enumerate() {
            for (b, count) in per_new.iter_mut().enumerate() {
                if self.coincide(a, b) {
                    *candidate = Some(b);
                    per_old[a] += 1;
                    *count += 1;
                }
            }
        }
        for (a, candidate) in matches.iter_mut().enumerate() {
            if per_old[a] != 1 || candidate.is_some_and(|b| per_new[b] != 1) {
                *candidate = None;
            }
        }
        matches
    }

    pub(super) fn match_faces(
        &self,
        features: &[Entry<String>],
        coincident: &[Option<usize>],
        questions: &mut Vec<String>,
    ) -> (Vec<Entry<usize>>, Vec<usize>) {
        let (n, m) = (self.old.faces.len(), self.new.faces.len());
        let mut fwd: Vec<Option<usize>> = vec![None; n];
        let mut back: Vec<Option<usize>> = vec![None; m];
        let link =
            |fwd: &mut Vec<Option<usize>>, back: &mut Vec<Option<usize>>, a: usize, b: usize| {
                if fwd[a].is_none() && back[b].is_none() {
                    fwd[a] = Some(b);
                    back[b] = Some(a);
                }
            };

        for (a, b) in coincident.iter().copied().enumerate() {
            if let Some(b) = b {
                link(&mut fwd, &mut back, a, b);
            }
        }

        // Seeds: the faces of matched features, assigned within each pair.
        let new_index: HashMap<&str, usize> = self
            .new
            .features
            .iter()
            .enumerate()
            .map(|(j, f)| (f.id.as_str(), j))
            .collect();
        for (i, e) in features.iter().enumerate() {
            // The source fillets seed these faces through their own matches.
            if crate::features::is_fillet_aggregate(&self.old.features[i].family) {
                continue;
            }
            let (Class::Carried | Class::Adapted, Some(id)) = (e.class, &e.new) else {
                continue;
            };
            let mut a_faces: Vec<usize> = self.old.features[i]
                .faces
                .iter()
                .copied()
                .filter(|&a| fwd[a].is_none())
                .collect();
            let mut b_faces: Vec<usize> = self.new.features[new_index[id.as_str()]]
                .faces
                .iter()
                .copied()
                .filter(|&b| back[b].is_none())
                .collect();
            // A matched plate establishes its two real supporting skins (#134). An edge
            // treatment may remove most of one skin's area and replace its adjacency, so
            // area-based global coincidence/cost is no longer a sound seed for that skin.
            // Seed only a mutually unique, equally oriented supporting plane within this
            // matched feature; keep the actual area/centroid/adjacency changes below.
            if self.aligned && self.axis.is_none() && self.old.features[i].family == "plates" {
                let same_plane = |a: usize, b: usize| {
                    let (fa, fb) = (&self.old.faces[a], &self.new.faces[b]);
                    fa.surface == "plane"
                        && fb.surface == "plane"
                        && matches!((fa.axis, fb.axis), (Some(x), Some(y))
                            if geom::dot(self.motion.dir(x), y) >= self.th.angle_tol.cos()
                            && geom::dot(geom::sub(self.motion.point(fa.centroid), fb.centroid), y).abs() <= self.tol())
                };
                for &a in &a_faces {
                    let bs: Vec<_> = b_faces
                        .iter()
                        .copied()
                        .filter(|&b| same_plane(a, b))
                        .collect();
                    if let [b] = bs[..]
                        && a_faces.iter().filter(|&&a2| same_plane(a2, b)).count() == 1
                    {
                        link(&mut fwd, &mut back, a, b);
                    }
                }
                a_faces.retain(|&a| fwd[a].is_none());
                b_faces.retain(|&b| back[b].is_none());
            }
            if a_faces.is_empty() || b_faces.is_empty() {
                continue;
            }
            let costs: Vec<Vec<f64>> = a_faces
                .iter()
                .map(|&a| {
                    b_faces
                        .iter()
                        .map(|&b| self.face_cost(a, b).unwrap_or(assign::FORBIDDEN))
                        .collect()
                })
                .collect();
            let outcomes = self.resolve(
                &costs,
                b_faces.len(),
                |r, c| a_faces[r] == b_faces[c],
                |r, c| self.face_changes(a_faces[r], b_faces[c]).is_empty(),
                |a, b| self.coincident_faces_new(b_faces[a], b_faces[b]),
            );
            for (r, outcome) in outcomes.into_iter().enumerate() {
                if let Outcome::Matched(c, _) = outcome {
                    link(&mut fwd, &mut back, a_faces[r], b_faces[c]);
                }
            }
        }

        self.propagate(&mut fwd, &mut back);

        // What the seeds did not reach: assigned by surface type, then propagated again.
        let mut ambiguous: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut kinds: Vec<&String> = self.old.faces.iter().map(|f| &f.surface).collect();
        kinds.sort();
        kinds.dedup();
        for kind in kinds {
            let olds: Vec<usize> = (0..n)
                .filter(|&a| fwd[a].is_none() && &self.old.faces[a].surface == kind)
                .collect();
            let news: Vec<usize> = (0..m)
                .filter(|&b| back[b].is_none() && &self.new.faces[b].surface == kind)
                .collect();
            if olds.is_empty()
                || news.is_empty()
                || olds.len() > GLOBAL_LIMIT
                || news.len() > GLOBAL_LIMIT
            {
                continue;
            }
            let costs: Vec<Vec<f64>> = olds
                .iter()
                .map(|&a| {
                    news.iter()
                        .map(|&b| self.face_cost(a, b).unwrap_or(assign::FORBIDDEN))
                        .collect()
                })
                .collect();
            let outcomes = self.resolve(
                &costs,
                news.len(),
                |r, c| olds[r] == news[c],
                |r, c| self.face_changes(olds[r], news[c]).is_empty(),
                |a, b| self.coincident_faces_new(news[a], news[b]),
            );
            for (r, outcome) in outcomes.into_iter().enumerate() {
                match outcome {
                    Outcome::Matched(c, _) => link(&mut fwd, &mut back, olds[r], news[c]),
                    Outcome::Ambiguous(cs) => {
                        ambiguous.insert(olds[r], cs.into_iter().map(|c| news[c]).collect());
                    }
                    Outcome::Unmatched => {}
                }
            }
        }
        self.propagate(&mut fwd, &mut back);
        if self.pair_trimmed(&mut fwd, &mut back, &ambiguous) {
            self.propagate(&mut fwd, &mut back);
        }
        self.face_entries(&fwd, &ambiguous, questions)
    }

    /// The entry of every old face under the map *fwd*, and the new faces it leaves out. An old
    /// face without a partner is ambiguous while one of its *ambiguous* candidates is free.
    pub(super) fn face_entries(
        &self,
        fwd: &[Option<usize>],
        ambiguous: &BTreeMap<usize, Vec<usize>>,
        questions: &mut Vec<String>,
    ) -> (Vec<Entry<usize>>, Vec<usize>) {
        let (n, m) = (self.old.faces.len(), self.new.faces.len());
        let mut back: Vec<Option<usize>> = vec![None; m];
        for (a, b) in fwd.iter().enumerate() {
            if let Some(b) = b {
                back[*b] = Some(a);
            }
        }
        let mut entries = Vec::with_capacity(n);
        let mut candidate_of = vec![false; m];
        for a in 0..n {
            let entry = match fwd[a] {
                Some(b) => {
                    let changes = self.face_changes(a, b);
                    Entry {
                        old: a,
                        class: if changes.is_empty() {
                            Class::Carried
                        } else {
                            Class::Adapted
                        },
                        new: Some(b),
                        candidates: Vec::new(),
                        changes,
                        cost: self.face_cost(a, b).map(super::round),
                        moved: None,
                        trimmed: false,
                        offset: None,
                        tilt: None,
                        axis_move: None,
                        unaligned_position: None,
                    }
                }
                None => match ambiguous.get(&a) {
                    Some(cs) if cs.iter().any(|&b| back[b].is_none()) => {
                        let cs: Vec<usize> =
                            cs.iter().copied().filter(|&b| back[b].is_none()).collect();
                        for &b in &cs {
                            candidate_of[b] = true;
                        }
                        questions.push(format!(
                            "Which of new faces {cs:?} is old face {a}? They are alike within the margin."
                        ));
                        Entry {
                            old: a,
                            class: Class::Ambiguous,
                            new: None,
                            candidates: cs,
                            changes: BTreeMap::new(),
                            cost: None,
                            moved: None,
                            trimmed: false,
                            offset: None,
                            tilt: None,
                            axis_move: None,
                            unaligned_position: None,
                        }
                    }
                    _ => Entry {
                        old: a,
                        class: Class::Orphaned,
                        new: None,
                        candidates: Vec::new(),
                        changes: BTreeMap::new(),
                        cost: None,
                        moved: None,
                        trimmed: false,
                        offset: None,
                        tilt: None,
                        axis_move: None,
                        unaligned_position: None,
                    },
                },
            };
            entries.push(entry);
        }
        let new_faces = (0..m)
            .filter(|&b| back[b].is_none() && !candidate_of[b])
            .collect();
        (entries, new_faces)
    }

    /// Pairs, last, an aligned old face left unmatched with a new face left unmatched that lies on
    /// its very surface (the same placed surface and parameters, as `trimmed` tells it), is
    /// smaller, and borders a new face with no partner: its trim shrank where a new feature (an
    /// end chamfer) cut its rim (#434). Each must be the other's only such face. Its area and
    /// whole adjacency may have changed past the cost cut-off, so no cost decides it. Whether any
    /// pair was made.
    ///
    /// The fingerprints hold no boundary, so the new face is placed within the old one from what
    /// they do hold: every neighbour of the new face that has a partner is the partner of one of
    /// the old face's neighbours, across an edge of the same kind (it kept those edges, and
    /// gained only new faces), and its centroid is no farther from the old one's than the radius
    /// of a disc of the old face's area (about an axisymmetric alignment's line, by distance along
    /// and from it). So a coplanar face elsewhere that grew is not taken for a removed one.
    fn pair_trimmed(
        &self,
        fwd: &mut [Option<usize>],
        back: &mut [Option<usize>],
        ambiguous: &BTreeMap<usize, Vec<usize>>,
    ) -> bool {
        if !self.aligned {
            return false;
        }
        let candidate: Vec<bool> = {
            let mut c = vec![false; back.len()];
            for &b in ambiguous.values().flatten() {
                c[b] = true;
            }
            c
        };
        let (frame, tol) = (self.frame(), self.tolerances());
        let fits = |a: usize, b: usize| {
            let (was, now) = (&self.old.faces[a], &self.new.faces[b]);
            matches!((was.area, now.area), (Some(x), Some(y))
                if y < x && !same_value(x, y, tol.area_rel))
                && now.neighbours.iter().any(|(h, _)| back[*h].is_none())
                && was.parameters.len() == now.parameters.len()
                && was.parameters.iter().all(|(k, x)| {
                    now.parameters
                        .get(k)
                        .is_some_and(|y| same_value(*x, *y, self.th.same_rel))
                })
                && super::moved::on_surface(was, now, &frame, [0.0; 3], tol) == Some(true)
                && now.neighbours.iter().all(|(h, arc)| {
                    back[*h].is_none_or(|g| was.neighbours.iter().any(|(x, k)| *x == g && k == arc))
                })
                && was.area.is_some_and(|x| {
                    self.gap(was.centroid, now.centroid)
                        <= (x / std::f64::consts::PI).sqrt() + tol.position
                })
        };
        let olds: Vec<usize> = (0..fwd.len())
            .filter(|&a| fwd[a].is_none() && !ambiguous.contains_key(&a))
            .collect();
        let news: Vec<usize> = (0..back.len())
            .filter(|&b| back[b].is_none() && !candidate[b])
            .collect();
        let pairs: Vec<(usize, usize)> = olds
            .iter()
            .flat_map(|&a| news.iter().map(move |&b| (a, b)))
            .filter(|&(a, b)| fits(a, b))
            .collect();
        let mut made = false;
        for &(a, b) in &pairs {
            if pairs.iter().filter(|p| p.0 == a || p.1 == b).count() == 1 {
                fwd[a] = Some(b);
                back[b] = Some(a);
                made = true;
            }
        }
        made
    }

    /// Spreads matches across the adjacency graph until none is clear: an unmatched old face
    /// next to a matched one pairs with an unmatched new face next to its partner, across an
    /// edge of the same kind, when each is the other's cheapest such candidate by the margin.
    fn propagate(&self, fwd: &mut [Option<usize>], back: &mut [Option<usize>]) {
        loop {
            // Each unmatched old face's candidates: the faces next to its matched neighbours'
            // partners, each with how many of those neighbours it is next to (across an edge of
            // the same kind).
            let mut support: BTreeMap<usize, BTreeMap<usize, usize>> = BTreeMap::new();
            let mut matched_neighbours: BTreeMap<usize, usize> = BTreeMap::new();
            for (a, fa) in self.old.faces.iter().enumerate() {
                if fwd[a].is_some() {
                    continue;
                }
                for (x, arc) in &fa.neighbours {
                    let Some(x2) = fwd[*x] else {
                        continue;
                    };
                    *matched_neighbours.entry(a).or_default() += 1;
                    for (b, arc2) in &self.new.faces[x2].neighbours {
                        if back[*b].is_none() && arc2 == arc {
                            *support.entry(a).or_default().entry(*b).or_default() += 1;
                        }
                    }
                }
            }
            // The cost of each: the face cost, plus the fraction of the old face's matched
            // neighbours whose partners the new face is not next to.
            let mut options: BTreeMap<usize, BTreeMap<usize, f64>> = BTreeMap::new();
            for (a, bs) in &support {
                let total = matched_neighbours[a] as f64;
                for (b, n) in bs {
                    if let Some(c) = self.face_cost(*a, *b) {
                        let c = c + (1.0 - *n as f64 / total);
                        options.entry(*a).or_default().insert(*b, c);
                    }
                }
            }
            let mut by_new: BTreeMap<usize, Vec<(f64, usize)>> = BTreeMap::new();
            for (a, opts) in &options {
                for (b, c) in opts {
                    by_new.entry(*b).or_default().push((*c, *a));
                }
            }
            let best = |list: &mut Vec<(f64, usize)>| -> Option<(f64, usize, f64)> {
                list.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
                let (c, k) = *list.first()?;
                let next = list.get(1).map_or(f64::INFINITY, |p| p.0);
                Some((c, k, next))
            };
            let mut accepted: Vec<(usize, usize)> = Vec::new();
            for (a, opts) in &options {
                let mut list: Vec<(f64, usize)> = opts.iter().map(|(b, c)| (*c, *b)).collect();
                let Some((c, b, next)) = best(&mut list) else {
                    continue;
                };
                if c > self.th.cutoff || next < c + self.th.margin {
                    continue;
                }
                let Some((c2, a2, next2)) = best(by_new.get_mut(&b).unwrap()) else {
                    continue;
                };
                if a2 == *a && c2 == c && next2 >= c + self.th.margin {
                    accepted.push((*a, b));
                }
            }
            if accepted.is_empty() {
                return;
            }
            for (a, b) in accepted {
                fwd[a] = Some(b);
                back[b] = Some(a);
            }
        }
    }
}
