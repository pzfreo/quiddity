//! One flat STEP face whose loops bound several separate regions is recognised as those regions.
//!
//! The kernel cuts such a face on a copy of the part ([`Part::face_regions`]), recognition runs
//! on the copy, and everything it gives out is put back to the file's own face numbers here,
//! each once in its list. The part as read is not changed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::Value;

use crate::correspondence::{Fingerprints, Recognition, RegionFingerprint, RegionFingerprints};
use crate::evidence_view::EvidenceDocument;
use crate::kernel::brep::{Part, UnclearLoops};
use crate::recognition::{ContinuityGroup, FaceAccounting, RecognitionDocument};

/// For each face recognition worked on, the file's face it is (a region of).
#[derive(Clone, Debug)]
pub(crate) struct Owners(Arc<[usize]>);

/// What was recognised on the copy of a part with its regions apart, by the copy's numbers.
#[derive(Debug)]
pub(crate) struct Recognised {
    pub part: Part,
    pub recognition: Recognition,
    pub owners: Owners,
}

/// What every line of [`Regions::notes`] about a face that was cut says.
pub(crate) const SPLIT: &str = "separate regions, so it was recognised";
/// What every one about a face left whole ends with.
pub(crate) const WHOLE: &str = "so it was not split into its regions";

/// A part's flat faces read for their regions, before the first recogniser.
pub(crate) struct Regions {
    /// The copy to recognise, where a face was cut.
    pub cut: Option<(Part, Owners)>,
    /// One line for each face that was cut, or could not be.
    pub notes: Vec<String>,
}

#[cfg(test)]
thread_local! {
    /// Give every face out under its number and this much more ([`Regions::marked`]).
    pub(crate) static MARK: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

impl Regions {
    /// *part* as if it had been cut, each face put back to a number *offset* above its own: a
    /// smaller number in what is given out was not put back.
    #[cfg(test)]
    fn marked(part: &Part, offset: usize) -> Self {
        let own: Vec<usize> = (0..part.faces.len()).collect();
        Self {
            cut: part.with_faces_in_order(&own).map(|copy| {
                let owners: Vec<usize> = own.iter().map(|f| f + offset).collect();
                (copy, Owners(owners.into()))
            }),
            notes: Vec::new(),
        }
    }

    pub fn of(part: &Part) -> Self {
        #[cfg(test)]
        if let Some(offset) = MARK.get() {
            return Self::marked(part, offset);
        }
        let read = part.face_regions();
        let cut = read.cut.iter().map(|(face, count)| {
            format!(
                "face {face}: its loops bound {count} {SPLIT} as {count} faces, all given as face \
                 {face}"
            )
        });
        let unclear = read.unclear.iter().map(|(face, why)| {
            let why = match why {
                UnclearLoops::Open => "a loop of it does not close",
                UnclearLoops::Misplaced => "its loops run the wrong way for the regions they bound",
                _ => "its loops cross, touch or lie too close together to tell",
            };
            format!("face {face}: {why}, {WHOLE}")
        });
        Self {
            notes: cut.chain(unclear).collect(),
            cut: read.part.map(|p| (p, Owners(read.owners.into()))),
        }
    }
}

/// Whether *key* holds face numbers in a record, an evidence record or a dimensioning input.
pub(crate) fn holds_faces(key: &str) -> bool {
    key.ends_with("face")
        || key.ends_with("faces")
        || matches!(
            key,
            "carriers"
                | "continuity_group"
                | "continuity_group_id"
                | "offset_partner"
                | "end_walls"
                | "floor"
                | "opening_rims"
                | "openings"
                | "rim_regions"
                | "stage"
                | "start"
        )
}

/// The id of the feature *role* on *faces*: `role:3.36.37`. What an id says beyond that follows
/// after another colon (`end:3.36:axis:1:min`), and `deferred:` may stand before it.
/// [`split_face_id`] reads this form; no other place makes or reads one.
pub(crate) fn face_id(role: &str, faces: &[usize]) -> String {
    let mut faces = faces.to_vec();
    faces.sort_unstable();
    faces.dedup();
    let faces: Vec<String> = faces.iter().map(usize::to_string).collect();
    format!("{role}:{}", faces.join("."))
}

/// A [`face_id`]'s role, its faces and what follows them.
pub(crate) fn split_face_id(id: &str) -> Option<(&str, Vec<usize>, &str)> {
    let start = if id.starts_with("deferred:") { 9 } else { 0 };
    let role = start + id[start..].find(':')?;
    let rest = &id[role + 1..];
    let (faces, more) = rest.split_at(rest.find(':').unwrap_or(rest.len()));
    let faces: Result<_, _> = faces.split('.').map(str::parse).collect();
    Some((&id[..role], faces.ok()?, more))
}

/// Whether *key* holds feature ids of a dimensioning input ([`face_id`]).
fn holds_ids(key: &str) -> bool {
    matches!(key, "feature" | "holes" | "id" | "members")
}

#[cfg(test)]
impl From<Vec<usize>> for Owners {
    fn from(owners: Vec<usize>) -> Self {
        Self(owners.into())
    }
}

impl Owners {
    /// How many faces recognition worked on.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The file's face that *face* is, or is a region of.
    pub fn of(&self, face: usize) -> usize {
        self.0.get(face).copied().unwrap_or(face)
    }

    /// The regions *face* of the file was cut into; none for a face that is whole.
    pub fn regions(&self, face: usize) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.len()).filter(|&f| self.of(f) == face).collect();
        if all.len() < 2 {
            all.clear();
        }
        all
    }

    /// The file's faces whose every region is in *faces*.
    pub fn whole(&self, faces: &BTreeSet<usize>) -> BTreeSet<usize> {
        let mut own: BTreeSet<usize> = faces.iter().map(|&f| self.of(f)).collect();
        for region in (0..self.len()).filter(|f| !faces.contains(f)) {
            own.remove(&self.of(region));
        }
        own
    }

    /// The file's numbers for *faces*, each once; an ascending list stays ascending.
    pub fn put_back(&self, faces: &mut Vec<usize>) {
        let ascending = faces.is_sorted();
        for face in faces.iter_mut() {
            *face = self.of(*face);
        }
        if ascending {
            faces.sort_unstable();
        }
        let mut seen = BTreeSet::new();
        faces.retain(|&f| seen.insert(f));
    }

    /// The file's numbers in every field of *value* that holds faces, or ids made from them.
    pub fn put_back_in(&self, value: &mut Value) {
        self.walk(value, false, false);
    }

    /// Whether anything changed.
    fn walk(&self, value: &mut Value, faces: bool, ids: bool) -> bool {
        match value {
            Value::Object(fields) => fields
                .iter_mut()
                .map(|(key, v)| self.walk(v, holds_faces(key), holds_ids(key)))
                .fold(false, |a, b| a | b),
            Value::Array(items) => {
                let numbers: Option<Vec<u64>> = items.iter().map(Value::as_u64).collect();
                let ascending = numbers.is_some_and(|n| n.is_sorted());
                let mut changed = false;
                for item in items.iter_mut() {
                    changed |= self.walk(item, faces, ids);
                }
                if changed && ascending {
                    items.sort_by_key(Value::as_u64);
                    items.dedup();
                } else if changed && items.iter().all(|i| i["first_face"].is_u64()) {
                    join_pairs(items);
                } else if changed {
                    let mut kept: Vec<Value> = Vec::with_capacity(items.len());
                    for item in std::mem::take(items) {
                        if !kept.contains(&item) {
                            kept.push(item);
                        }
                    }
                    *items = kept;
                }
                changed
            }
            Value::Number(n) if faces => {
                let Some(face) = n.as_u64().and_then(|f| usize::try_from(f).ok()) else {
                    return false;
                };
                let own = self.of(face);
                *value = own.into();
                own != face
            }
            Value::String(id) if ids => {
                // `envelope:0:min` names an axis in the faces' place: 0 to 2, which no copy
                // renumbers, for the numbers of the file's own faces stay.
                let Some((role, faces, more)) = split_face_id(id) else {
                    return false;
                };
                if faces.iter().all(|&f| self.of(f) == f) {
                    return false;
                }
                let own: Vec<usize> = faces.iter().map(|&f| self.of(f)).collect();
                *id = face_id(role, &own) + more;
                true
            }
            _ => false,
        }
    }

    /// *recognition* of the *cut* copy as that of *part*: the features' faces and the faces'
    /// own fingerprints are the file's. What a feature measures stays that of its regions. The
    /// recognition as it was made goes along, for what is read from it and the part together.
    pub fn recognition(self, part: &Part, cut: Part, recognition: Recognition) -> Recognition {
        let mut own = recognition.clone();
        own.fingerprints.regions = self.fingerprints(&recognition.fingerprints);
        for feature in &mut own.fingerprints.features {
            self.put_back(&mut feature.faces);
        }
        own.fingerprints.faces =
            crate::correspondence::fingerprint(part, &Default::default()).faces;
        own.bodies = crate::recognition::Bodies::of(part);
        own.budget = crate::recognition::Budget::of(part);
        own.features.owners = Some(self.clone());
        own.copy = Some(Arc::new(Recognised {
            part: cut,
            recognition,
            owners: self,
        }));
        own
    }

    /// What tells the regions apart in *prints*, the copy's: see [`RegionFingerprints`].
    fn fingerprints(&self, prints: &Fingerprints) -> Option<RegionFingerprints> {
        let region = |f: &usize| !self.regions(self.of(*f)).is_empty();
        let faces = prints.faces.iter().filter(|f| region(&f.index));
        let features = prints.features.iter().filter_map(|f| {
            let own: Vec<usize> = f.faces.iter().copied().filter(|f| region(f)).collect();
            (!own.is_empty()).then(|| (f.id.clone(), own))
        });
        let all = RegionFingerprints {
            faces: faces
                .map(|f| RegionFingerprint {
                    index: f.index,
                    face: self.of(f.index),
                    area: f.area,
                    centroid: f.centroid,
                    neighbours: f.neighbours.clone(),
                })
                .collect(),
            features: features.collect(),
        };
        (!all.faces.is_empty()).then_some(all)
    }

    fn groups(&self, groups: &mut [ContinuityGroup]) {
        for group in groups {
            group.id = self.of(group.id);
            self.put_back(&mut group.faces);
        }
    }

    /// The document made on the cut copy as that of a part of *face_count* faces.
    pub fn document(
        &self,
        mut document: RecognitionDocument,
        face_count: usize,
    ) -> RecognitionDocument {
        for record in &mut document.records {
            self.put_back(&mut record.faces);
            self.put_back(&mut record.constituent_faces);
            let mut parameters = Value::Object(std::mem::take(&mut record.parameters));
            self.put_back_in(&mut parameters);
            if let Value::Object(parameters) = parameters {
                record.parameters = parameters;
            }
        }
        for set in &mut document.hole_sets {
            self.put_back(&mut set.faces);
        }
        if let Some(groups) = &mut document.face_accounting {
            let order: BTreeMap<String, usize> = document
                .records
                .iter()
                .enumerate()
                .map(|(i, r)| (r.id.clone(), i))
                .collect();
            for (region, group) in groups.split_off(face_count).into_iter().enumerate() {
                let own = &mut groups[self.of(face_count + region)];
                join(own, group, &order);
            }
        }
        self.groups(&mut document.continuity_groups);
        document.face_count = face_count;
        document
    }

    /// Evidence projected from the cut copy as that of *part*.
    pub fn evidence(&self, part: &Part, mut document: EvidenceDocument) -> EvidenceDocument {
        for feature in &mut document.features {
            self.put_back_in(&mut feature.record);
            self.put_back(&mut feature.defining_faces);
            self.put_back(&mut feature.constituent_faces);
            self.put_back(&mut feature.host_faces);
            for faces in &mut feature.instance_faces {
                self.put_back(faces);
            }
        }
        for candidate in &mut document.candidates {
            self.put_back(&mut candidate.defining);
            self.put_back(&mut candidate.constituent);
        }
        self.groups(&mut document.continuity_groups);
        document.face_count = part.faces.len();
        document.face_sources.truncate(part.faces.len());
        document.budget = crate::recognition::Budget::of(part);
        document
    }
}

/// Wall pairs of the same two faces as one, where their thicknesses agree as recognition compares
/// them. Each run of thicknesses in which every one agrees with the next is one pair, with the
/// least of them: neither the run nor the least depends on the order the pairs come in.
fn join_pairs(items: &mut Vec<Value>) {
    let mut groups: Vec<([u64; 2], Vec<Value>)> = Vec::new();
    for mut item in std::mem::take(items) {
        let mut faces = ["first_face", "second_face"].map(|k| item[k].as_u64().unwrap_or(0));
        faces.sort_unstable();
        item["first_face"] = faces[0].into();
        item["second_face"] = faces[1].into();
        match groups.iter_mut().find(|(own, _)| *own == faces) {
            Some((_, pairs)) => pairs.push(item),
            None => groups.push((faces, vec![item])),
        }
    }
    let thickness = |v: &Value| v["thickness"].as_f64();
    for (_, mut pairs) in groups {
        pairs.sort_by(|a, b| {
            let [a, b] = [a, b].map(|v| thickness(v).unwrap_or(f64::INFINITY));
            a.total_cmp(&b)
        });
        let mut last: Option<Option<f64>> = None;
        for pair in pairs {
            let own = thickness(&pair);
            let same = last.is_some_and(|last| match (last, own) {
                (Some(a), Some(b)) => crate::features::thin_walls::same_thickness(a, b),
                (a, b) => a == b,
            });
            last = Some(own);
            if !same {
                items.push(pair);
            }
        }
    }
}

/// One face's accounting from two of its regions': the stronger group, both regions' records in
/// the document's order.
fn join(own: &mut FaceAccounting, other: FaceAccounting, order: &BTreeMap<String, usize>) {
    use FaceAccounting::{Body, Feature, Refused, Supporting, Unexplained};
    let rank = |group: &FaceAccounting| match group {
        Feature { .. } => 0,
        Refused { .. } => 1,
        Body { .. } => 2,
        Supporting { .. } => 3,
        Unexplained => 4,
    };
    let merge = |ids: &mut Vec<String>, more: Vec<String>| {
        ids.extend(more);
        ids.sort_by_key(|id| order.get(id));
        ids.dedup();
    };
    let stronger = rank(&other) < rank(own);
    match (&mut *own, other) {
        (Feature { record_ids }, Feature { record_ids: more })
        | (Supporting { record_ids }, Supporting { record_ids: more }) => merge(record_ids, more),
        (Refused { refusals }, Refused { refusals: more }) => {
            refusals.extend(more);
            refusals.sort_by_key(|r| order.get(&r.record_id));
            refusals.dedup();
        }
        (_, other) if stronger => *own = other,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RecognitionOptions;
    use crate::correspondence::{Verdict, correspond, recognise_with_evidence};
    use crate::features::evidence::{EvidenceStatus, RunMode};
    use crate::recognition::document;

    fn step(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let bytes = std::fs::read(&path).unwrap();
        String::from_utf8(crate::kernel::step::decode_step_file_bytes(&path, bytes).unwrap())
            .unwrap()
    }

    fn part(name: &str) -> Part {
        crate::read_step(step(name).as_bytes()).unwrap()
    }

    /// The largest number *value* gives for a face.
    fn last_face(value: &Value, faces: bool) -> u64 {
        match value {
            Value::Object(fields) => fields
                .iter()
                .map(|(key, v)| last_face(v, holds_faces(key)))
                .max()
                .unwrap_or(0),
            Value::Array(items) => items.iter().map(|v| last_face(v, faces)).max().unwrap_or(0),
            Value::Number(n) if faces => n.as_u64().unwrap_or(0),
            _ => 0,
        }
    }

    /// Equal but for the last digits, which the order of the faces decides.
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
            }
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(v, w)| same(v, w))
            }
            (Value::Number(a), Value::Number(b)) => {
                (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-9
            }
            _ => a == b,
        }
    }

    /// The records of *name*, and of *apart*, the same shape with its regions as faces of their
    /// own, under *name*'s face numbers. Everything given out for *name* stays within them.
    fn both(name: &str, apart: &str) -> [RecognitionDocument; 2] {
        let (one, many) = (part(name), part(apart));
        let count = one.faces.len();
        let regions = Regions::of(&one);
        let (cut, owners) = regions.cut.as_ref().unwrap();
        assert_eq!(cut.faces.len(), many.faces.len());
        assert_eq!(regions.notes.len(), 1, "{:?}", regions.notes);

        let found = recognise_with_evidence(&one);
        let ours = document(&found.recognition, count);
        let input = crate::dimensioning::Input::from_recognition(&one, vec![], Default::default());
        // Features mapped a second time stay in the file's numbers too.
        let still = crate::framed_records::Rigid {
            rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            translation: [0.0; 3],
        };
        let mapped =
            crate::framed_records::map_features(found.recognition.features.clone(), &still);
        for given in [
            serde_json::to_value(&mapped.features).unwrap(),
            serde_json::to_value(&ours).unwrap(),
            serde_json::to_value(&found.recognition).unwrap(),
            serde_json::to_value(found.evidence.unwrap()).unwrap(),
            serde_json::to_value(input.unwrap()).unwrap(),
        ] {
            assert!(last_face(&given, false) < count as u64);
        }
        assert_eq!(ours.face_accounting.as_ref().unwrap().len(), count);
        assert_eq!(found.recognition.fingerprints.faces.len(), count);

        // The face of the copy that has the same edges' middles as each face of *apart*.
        let marks = |p: &Part, f: usize| {
            let mut marks: Vec<[i64; 3]> = p
                .face_edges(f)
                .iter()
                .map(|&e| p.edges[e].midpoint().map(|x| (x * 1e6).round() as i64))
                .collect();
            marks.sort_unstable();
            marks
        };
        let numbers: Vec<usize> = (0..many.faces.len())
            .map(|f| {
                let same = |&g: &usize| marks(cut, g) == marks(&many, f);
                owners.of((0..cut.faces.len()).find(same).unwrap())
            })
            .collect();
        let theirs = document(&crate::correspondence::recognise(&many), many.faces.len());
        // Its accounting is by position, so it is not renumbered with the records.
        let theirs = RecognitionDocument {
            face_accounting: None,
            ..theirs
        };
        [ours, Owners(numbers.into()).document(theirs, count)]
    }

    #[test]
    fn regions_of_one_face_give_the_features_of_separate_faces() {
        for (name, apart, families) in [
            (
                "face_regions/open_pocket_with_post.step.gz",
                "face_regions/open_pocket_with_post_apart.step.gz",
                &[
                    ("holes", 1),
                    ("prismatic_pockets", 1),
                    ("section_recesses", 1),
                    ("step_levels", 2),
                ][..],
            ),
            (
                "face_regions/comb_three_teeth_as_one_face.step.gz",
                "fine_pitch_comb.step.gz",
                &[("slots", 8), ("section_recesses", 8)][..],
            ),
        ] {
            let [ours, theirs] = both(name, apart);
            for &(family, count) in families {
                let found: Vec<_> = ours.records.iter().filter(|r| r.family == family).collect();
                assert_eq!(found.len(), count, "{name}: {family}");
                for record in found {
                    assert_eq!(
                        record.evidence_status,
                        EvidenceStatus::Verified,
                        "{}",
                        record.id
                    );
                }
            }
            assert_eq!(ours.run_mode, RunMode::Strict);
            assert_eq!(ours.records.len(), theirs.records.len(), "{name}");
            for (a, b) in ours.records.iter().zip(&theirs.records) {
                assert_eq!((&a.family, &a.faces), (&b.family, &b.faces), "{name}");
                let [x, y] = [a, b].map(|r| Value::Object(r.parameters.clone()));
                assert!(same(&x, &y), "{name}, {}: {x} for {y}", a.id);
            }
        }
    }

    #[test]
    fn a_face_whose_loops_meet_stays_whole_and_is_named() {
        let text = step("face_regions/open_pocket_with_post.step.gz");
        // The post's rim, drawn large enough to cross the pocket's.
        let wide = text.replace(",6.);", ",12.);");
        assert_ne!(wide, text);
        let one = crate::read_step(wide.as_bytes()).unwrap();
        let regions = Regions::of(&one);
        assert!(regions.cut.is_none());
        let (_, warnings) = crate::serve::recognise_bytes_with(
            "wide.step",
            wide.into_bytes(),
            &RecognitionOptions::default(),
        )
        .unwrap();
        let told: Vec<_> = warnings
            .iter()
            .filter(|w| w.contains("so it was not split into its regions"))
            .collect();
        assert!(!told.is_empty(), "{warnings:?}");
        assert_eq!(told.len(), regions.notes.len());

        // The pocket's rim as a figure 8: two of its corners change places. Turned or not, no
        // side of such a loop is the material's.
        let mut one = part("face_regions/open_pocket_with_post.step.gz");
        let [(face, 2)] = one.face_regions().cut[..] else {
            panic!("the fixture has one face of two regions")
        };
        let rim = one.faces[face]
            .loops
            .iter()
            .find(|l| {
                l.edges.len() == 4
                    && one.edges[l.edges[0].0]
                        .start
                        .iter()
                        .any(|x| x.abs() == 16.0)
            })
            .unwrap()
            .edges
            .clone();
        let corner = |i: usize| {
            let (e, forward) = rim[i];
            let edge = &one.edges[e];
            if forward { edge.start } else { edge.end }
        };
        let corners = [corner(0), corner(2), corner(1), corner(3)];
        for (i, &(e, forward)) in rim.iter().enumerate() {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let edge = &mut one.edges[e];
            (edge.start, edge.end) = if forward { (a, b) } else { (b, a) };
        }
        let turned = one
            .transformed(&[
                [0.6, -0.8, 0.0, 3.0],
                [0.8, 0.6, 0.0, 4.0],
                [0.0, 0.0, 1.0, 5.0],
            ])
            .unwrap();
        for part in [&one, &turned] {
            let regions = Regions::of(part);
            assert!(regions.cut.is_none());
            assert_eq!(regions.notes.len(), 1, "{:?}", regions.notes);
        }
    }

    /// The post's rim lies inside the hole that the outer rim leaves for the pocket.
    #[test]
    fn a_region_inside_anothers_hole_takes_only_its_own_loops() {
        let one = part("face_regions/open_pocket_with_post.step.gz");
        let read = one.face_regions();
        let [(face, 2)] = read.cut[..] else {
            panic!("{:?}", read.cut)
        };
        let cut = read.part.unwrap();
        let regions = [face, one.faces.len()];
        assert_eq!(regions.map(|f| read.owners[f]), [face; 2]);
        assert_eq!(regions.map(|f| cut.faces[f].loops.len()), [2, 2]);
        let pi = std::f64::consts::PI;
        let mut areas = regions.map(|f| cut.face_mass(f).unwrap()[0]);
        areas.sort_by(f64::total_cmp);
        // 12 mm across with a 7 mm hole, and 36 x 28 less 32 x 24.
        for (area, exact) in areas.iter().zip([pi * (36.0 - 12.25), 240.0]) {
            assert!((area - exact).abs() < 1e-9, "{area} for {exact}");
        }
        assert!(cut.solid_is_geometrically_valid(0) && !one.solid_is_geometrically_valid(0));
    }

    /// The step and the blind hole's floor are one face, and datum A is on it: that says nothing
    /// of the hole. Datum B on its wall does.
    #[test]
    fn pmi_on_a_face_is_not_on_each_of_its_regions() {
        let located = |name: &str| {
            let text = step(name);
            let part = crate::read_step(text.as_bytes()).unwrap();
            let defs = crate::kernel::step::read_part_definitions(text.as_bytes()).unwrap();
            let doc = crate::kernel::p21::Document::parse(text.into_bytes()).unwrap();
            let pmi = crate::kernel::pmi::read(&doc, &defs)
                .unwrap()
                .parts
                .remove(0);
            assert_eq!(pmi.datums.len(), 2);
            let found = crate::correspondence::recognise(&part);
            assert_eq!(found.features.working().holes.len(), 1);
            let found = crate::dimensioning::located(&part, &found, &pmi);
            found
                .into_iter()
                .map(|l| (l.direction, l.by))
                .collect::<Vec<_>>()
        };
        let one = located("face_regions/blind_hole_level_with_step.step.gz");
        let apart = located("face_regions/blind_hole_level_with_step_apart.step.gz");
        assert_eq!(
            one,
            [(None, vec![crate::dimensioning::LocatedBy::Datum(1)])]
        );
        assert_eq!(one, apart);
    }

    /// Each slot opens at its own end. The walls of both are one face, which reaches both ends.
    #[test]
    fn a_record_reaches_as_far_as_its_regions() {
        let placed = |name: &str| {
            let part = part(name);
            let found = crate::correspondence::recognise(&part);
            let all = crate::placement::placements(&part, &found);
            all.into_iter()
                .filter(|p| p.record.starts_with("semicircular_blind_slots/"))
                .map(|p| (p.opens_on, p.through))
                .collect::<Vec<_>>()
        };
        let one = placed("face_regions/round_slots_in_line.step.gz");
        let ends = [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(one, ends.map(|end| (vec![end], false)));
        assert_eq!(
            one,
            placed("face_regions/round_slots_in_line_apart.step.gz")
        );
    }

    /// The new bevel is in the old ones' face, but nothing leads from them to it.
    #[test]
    fn a_new_bevel_in_the_same_face_continues_no_old_one() {
        for suffix in ["", "_apart"] {
            let [old, new] = ["three", "four"].map(|n| {
                let part = part(&format!("face_regions/{n}_bevels_in_line{suffix}.step.gz"));
                crate::correspondence::recognise(&part).fingerprints
            });
            let found = correspond(&old, &new).unwrap();
            let bevels = |ids: &[String]| ids.iter().filter(|i| i.contains("chamfers/")).count();
            assert_eq!(bevels(&found.new_features), 1, "{suffix}");
            assert!(
                found.continuations.is_empty(),
                "{suffix}: {:?}",
                found.continuations
            );
        }
    }

    /// A mesh of the block has the rims of block and post in one plane, whether they were one face
    /// before or two: 36 x 28 x 14 mm, the post's bore 7 mm across.
    #[test]
    fn a_mesh_of_a_joined_face_reads_like_one_of_separate_faces() {
        let read = |name: &str| {
            let faces = part(name).mesh(0.01, 0.1);
            let triangles: Vec<_> = faces
                .into_iter()
                .map(|f| f.unwrap())
                .flat_map(|f| {
                    let at = f.triangles.iter().map(|t| t.map(|i| f.points[i]));
                    at.collect::<Vec<_>>()
                })
                .collect();
            let read = crate::mesh::recognise_triangles(&triangles);
            assert!(read.conversion.converted, "{name}: {:?}", read.warnings);
            read.document
        };
        let [one, apart] = ["", "_apart"].map(|suffix| {
            read(&format!(
                "face_regions/open_pocket_with_post{suffix}.step.gz"
            ))
        });
        for (family, count) in [("holes", 1), ("prismatic_pockets", 1), ("step_levels", 2)] {
            let found: Vec<_> = one.records.iter().filter(|r| r.family == family).collect();
            assert_eq!(found.len(), count, "{family}");
            let status = EvidenceStatus::EstimatedFromMesh;
            assert!(
                found.iter().all(|r| r.evidence_status == status),
                "{family}"
            );
        }
        let hole = &one
            .records
            .iter()
            .find(|r| r.family == "holes")
            .unwrap()
            .parameters;
        let is = |key: &str, exact: f64| (hole[key].as_f64().unwrap() - exact).abs() < 0.01;
        assert!(is("diameter", 7.0) && is("depth", 14.0), "{hole:?}");
        let families = |d: &RecognitionDocument| -> Vec<_> {
            d.records
                .iter()
                .map(|r| (r.family.clone(), r.evidence_status))
                .collect()
        };
        assert_eq!(families(&one), families(&apart));
    }

    /// Beside a mesh an exact solid keeps its joined face, and the mark that a face was fitted is
    /// that of each of its regions.
    #[test]
    fn a_joined_face_beside_a_mesh_is_split_and_hands_its_mark_on() {
        use crate::mesh::tests::{both, plate_with_two_holes_tris, tris_to_faceted_part};
        let far: Vec<_> = plate_with_two_holes_tris(48)
            .into_iter()
            .map(|t| t.map(|p| [p[0], p[1], p[2] + 100.0]))
            .collect();
        let mesh = tris_to_faceted_part(&far);
        let read = |suffix: &str| {
            let exact = part(&format!(
                "face_regions/blind_hole_level_with_step{suffix}.step.gz"
            ));
            crate::mesh::recognise_faceted_part(&both(&exact, &mesh)).unwrap()
        };
        let [mut one, mut apart] = [read(""), read("_apart")];
        let status = |d: &RecognitionDocument| -> Vec<_> {
            d.records
                .iter()
                .map(|r| (r.id.clone(), r.evidence_status))
                .collect()
        };
        assert_eq!(status(&one.document), status(&apart.document));
        let holes = |status| {
            let mut all = one.document.records.iter().filter(|r| r.family == "holes");
            all.by_ref().filter(|r| r.evidence_status == status).count()
        };
        assert_eq!(holes(EvidenceStatus::Verified), 1);
        assert_eq!(holes(EvidenceStatus::EstimatedFromMesh), 2);
        let told = "bound 2 separate regions";
        assert!(
            one.warnings.iter().any(|w| w.contains(told)),
            "{:?}",
            one.warnings
        );
        let count = one.conversion.part.faces.len();
        assert_eq!(one.document.face_count, count);
        assert!(last_face(&serde_json::to_value(&one.document).unwrap(), false) < count as u64);

        // As if the step and the hole's floor had been fitted, and nothing else.
        let marked = |read: &mut crate::mesh::MeshRecognition| {
            let part = &read.conversion.part;
            read.recognition.estimated_faces = (0..part.faces.len())
                .map(|f| {
                    part.face_edges(f).iter().all(|&e| {
                        let edge = &part.edges[e];
                        [edge.start[2], edge.end[2]] == [12.0; 2]
                    })
                })
                .collect();
            status(&document(&read.recognition, part.faces.len()))
        };
        let (one, apart) = (marked(&mut one), marked(&mut apart));
        let fitted = |(id, s): &(String, EvidenceStatus)| {
            id.starts_with("holes/") && *s == EvidenceStatus::EstimatedFromMesh
        };
        assert_eq!(one.iter().filter(|r| fitted(r)).count(), 1, "{one:?}");
        assert_eq!(one, apart);
    }

    /// Where each old bevel that goes on is, and the bevels that continue it, by their places.
    fn continued(old: &Fingerprints, new: &Fingerprints) -> Vec<String> {
        let at = |prints: &Fingerprints, id: &str| {
            let feature = prints.features.iter().find(|f| f.id == id).unwrap();
            format!("{:.2?}", feature.position.unwrap())
        };
        let found = correspond(old, new).unwrap().continuations;
        let mut all: Vec<String> = found
            .iter()
            .map(|c| {
                let mut on: Vec<_> = c.extensions.iter().map(|e| at(new, e)).collect();
                on.sort();
                format!("{} {} {on:?}", at(old, &c.old), at(new, &c.anchor))
            })
            .collect();
        all.sort();
        all
    }

    fn prints(name: &str) -> Fingerprints {
        let part = part(&format!("face_regions/{name}.step.gz"));
        crate::correspondence::recognise(&part).fingerprints
    }

    /// Of three bevels in one face only the last goes on round its rounded corners. Each revision
    /// with the joined face or separate ones, made here or read from JSON: the same answer.
    #[test]
    fn a_bevel_goes_on_from_its_own_region_only() {
        let all = |name: &str| {
            [name.to_owned(), format!("{name}_apart")].map(|n| {
                let made = prints(&n);
                let read = serde_json::from_str(&serde_json::to_string(&made).unwrap()).unwrap();
                assert_eq!(made, read);
                [made, read]
            })
        };
        let (old, new) = (all("bevels_before_rounding"), all("bevels_round_a_corner"));
        assert!(old[0][0].regions.is_some() && old[1][0].regions.is_none());
        let right = continued(&old[1][0], &new[1][0]);
        assert_eq!(right.len(), 1, "{right:?}");
        assert!(right[0].starts_with("[88.00, "), "{right:?}");
        for a in old.iter().flatten() {
            for b in new.iter().flatten() {
                assert_eq!(continued(a, b), right);
            }
        }
    }

    /// What a correspondence says of moving, in itself: a feature on whole faces has moved if one of
    /// them has, and nothing stayed where it was in a part that was moved.
    fn agrees(old: &Fingerprints, found: &crate::correspondence::Correspondence) {
        let cut: std::collections::BTreeSet<usize> = (old.regions.iter())
            .flat_map(|r| r.faces.iter().map(|f| f.face))
            .collect();
        for (e, f) in found.features.iter().zip(&old.features) {
            let told: Vec<bool> = (f.faces.iter())
                .filter_map(|&i| found.faces[i].moved)
                .collect();
            if let Some(moved) = e.moved
                && !told.is_empty()
                && !f.faces.iter().any(|i| cut.contains(i))
            {
                assert_eq!(
                    moved,
                    told.contains(&true),
                    "{}: {:?}",
                    e.old,
                    found.alignment
                );
            }
        }
    }

    /// The next revision moved and turned: with the joined face as with separate ones the same
    /// motion, and features and faces that agree on it.
    #[test]
    fn a_moved_revision_has_one_motion_for_features_and_faces() {
        let turns: [(f64, f64, [f64; 3]); 4] = [
            (0.0, 0.0, [0.0; 3]),
            (90.0, 0.0, [40.0, -7.0, 3.0]),
            (37.0, 61.0, [-12.5, 80.0, 33.0]),
            (180.0, 90.0, [5.0, 5.0, -90.0]),
        ];
        for (old, new) in [
            ("bevels_before_rounding", "bevels_round_a_corner"),
            ("bevels_round_a_corner", "bevels_before_rounding"),
            ("three_bevels_in_line", "four_bevels_in_line"),
            ("four_bevels_in_line", "three_bevels_in_line"),
            ("bar_before_rounding", "bar_with_rounded_end"),
            ("bar_with_rounded_end", "bar_before_rounding"),
            // Alike end for end, so the motion is one of several.
            ("round_slots_in_line", "round_slots_in_line"),
        ] {
            for (a, b, [x, y, z]) in turns {
                let ((s, c), (t, d)) = (a.to_radians().sin_cos(), b.to_radians().sin_cos());
                let motion = [[c, -s * d, s * t, x], [s, c * d, -c * t, y], [0.0, t, d, z]];
                let found = ["", "_apart"].map(|suffix| {
                    let old = prints(&format!("{old}{suffix}"));
                    let new = part(&format!("face_regions/{new}{suffix}.step.gz"));
                    let new = new.transformed(&motion).unwrap();
                    let new = crate::correspondence::recognise(&new).fingerprints;
                    let found = correspond(&old, &new).unwrap();
                    agrees(&old, &found);
                    let stored = |p: &Fingerprints| -> Fingerprints {
                        serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap()
                    };
                    for (a, b) in [(&stored(&old), &new), (&old, &stored(&new))] {
                        assert_eq!(correspond(a, b).unwrap(), found);
                    }
                    found
                });
                let [one, apart] = &found;
                let what = format!("{old} to {new} turned {a} {b}");
                assert_eq!(one.alignment.found, apart.alignment.found, "{what}");
                assert_eq!(one.self_fit, apart.self_fit, "{what}");
                let moved = |c: &crate::correspondence::Correspondence| {
                    let mut all: Vec<_> = (c.features.iter())
                        .map(|e| {
                            let family = e.old.split('/').next().unwrap().to_owned();
                            (family, e.class, e.moved)
                        })
                        .map(|t| format!("{t:?}"))
                        .collect();
                    all.sort();
                    all
                };
                assert_eq!(moved(one), moved(apart), "{what}");
                assert_eq!(one.verdict, apart.verdict, "{what}");
            }
        }
    }

    /// An old bevel that is gone and a new feature of another family, each on its own region of the
    /// same face, are not one feature, also where an older quiddity measured the old part.
    #[test]
    fn features_on_two_regions_are_not_paired_across_families() {
        for suffix in ["", "_apart"] {
            let mut old = prints(&format!("three_bevels_in_line{suffix}"));
            let mut new = prints(&format!("four_bevels_in_line{suffix}"));
            old.producer = Some("quiddity 0.7.5".into());
            let place = |f: &crate::correspondence::FeatureFingerprint| f.position.unwrap()[0];
            let bevel = |f: &&mut crate::correspondence::FeatureFingerprint| f.family == "chamfers";
            let bevels = old.features.iter_mut().filter(bevel);
            let gone = bevels.min_by(|a, b| place(a).total_cmp(&place(b))).unwrap();
            gone.sizes.values_mut().for_each(|size| *size *= 20.0);
            gone.position.as_mut().unwrap()[0] += 500.0;
            gone.traits.insert("turned".into(), "true".into());
            let gone = gone.id.clone();
            let bevels = new.features.iter_mut().filter(bevel);
            let other = bevels.max_by(|a, b| place(a).total_cmp(&place(b))).unwrap();
            let was = std::mem::replace(&mut other.id, "angled_steps/0".into());
            other.family = "angled_steps".into();
            if let Some(regions) = &mut new.regions {
                let own = regions.features.remove(&was).unwrap();
                regions.features.insert("angled_steps/0".into(), own);
            }
            let found = correspond(&old, &new).unwrap();
            let entry = found.features.iter().find(|e| e.old == gone).unwrap();
            assert_ne!(entry.new.as_deref(), Some("angled_steps/0"), "{suffix}");
            assert!(
                found.new_features.contains(&"angled_steps/0".into()),
                "{suffix}"
            );
        }
    }

    /// What is said of the regions has to fit the faces and features, or the file is refused.
    #[test]
    fn regions_that_contradict_the_faces_are_refused() {
        let good = prints("three_bevels_in_line");
        let n = good.faces.len();
        type Edit = fn(&mut RegionFingerprints, usize);
        let edits: [(&str, Edit); 14] = [
            ("another edge than the face", |r, _| {
                r.faces[0].neighbours[0].1 = "concave".into()
            }),
            ("a negative area", |r, _| r.faces[0].area = Some(-3.0)),
            ("no number", |r, _| r.faces[1].centroid[2] = f64::NAN),
            ("no face", |r, _| {
                r.faces.clear();
                r.features.clear();
            }),
            ("index past the last", |r, n| r.faces[1].index = n + 40),
            ("index of a whole face", |r, n| {
                r.faces[1].index = (r.faces[0].face + 1) % n
            }),
            ("twice", |r, _| r.faces[2].index = r.faces[1].index),
            ("no such face", |r, n| r.faces[1].face = n + 5),
            ("one region only", |r, _| r.faces.truncate(1)),
            ("cut off", |r, _| drop(r.faces.pop())),
            ("no such neighbour", |r, n| {
                r.faces[0].neighbours[0].0 = n + 90
            }),
            ("a neighbour less", |r, _| r.faces[1].neighbours.clear()),
            ("no such feature", |r, _| {
                drop(r.features.insert("holes/77".into(), vec![0]))
            }),
            ("a feature's other region", |r, n| {
                let own = r.features.values_mut().next().unwrap();
                *own = vec![n + 70];
            }),
        ];
        for (what, edit) in edits {
            let mut bad = good.clone();
            edit(bad.regions.as_mut().unwrap(), n);
            for (a, b) in [(&bad, &good), (&good, &bad)] {
                let found = correspond(a, b);
                assert!(
                    matches!(
                        found,
                        Err(crate::correspondence::CorrespondError::Malformed { .. })
                    ),
                    "{what}"
                );
            }
        }
        let mut none = good.clone();
        none.regions.as_mut().unwrap().features.clear();
        assert!(correspond(&none, &good).is_err());
    }

    /// Both sides of the grooved wall give the pair of its faces once, in every position.
    #[test]
    fn two_regions_give_one_wall_pair_in_every_position() {
        let one = part("face_regions/channel_with_a_groove.step.gz");
        let pairs = |part: &Part| {
            let found = crate::correspondence::recognise(part);
            let document = document(&found, part.faces.len());
            let wall = document
                .records
                .iter()
                .find(|r| r.family == "thin_wall_bodies");
            wall.unwrap().parameters["face_pairs"]
                .as_array()
                .unwrap()
                .clone()
        };
        assert_eq!(pairs(&one).len(), 3, "{:?}", pairs(&one));
        for degrees in [7.3_f64, 31.7, 58.9, 101.3, 222.2, 300.1] {
            let (s, c) = degrees.to_radians().sin_cos();
            let (t, d) = (degrees * 0.7).to_radians().sin_cos();
            let turned = one
                .transformed(&[
                    [c, -s * d, s * t, 17.3],
                    [s, c * d, -c * t, -5.1],
                    [0.0, t, d, 211.7],
                ])
                .unwrap();
            assert_eq!(pairs(&turned).len(), 3, "{degrees}");
        }
    }

    #[test]
    fn wall_pairs_join_by_their_thickness_in_any_order() {
        let pair = |a: u64, b: u64, t: Option<f64>| serde_json::json!({"first_face": a, "second_face": b, "thickness": t});
        // 2.0000, 2.0005 and 2.0010 agree one with the next, the ends don't.
        let all = [
            pair(4, 1, Some(2.0005)),
            pair(1, 4, Some(2.001)),
            pair(1, 4, Some(3.0)),
            pair(1, 4, Some(2.0)),
            pair(1, 4, None),
        ];
        for turn in 0..all.len() {
            let mut items = all.to_vec();
            items.rotate_left(turn);
            join_pairs(&mut items);
            let right = [Some(2.0), Some(3.0), None].map(|t| pair(1, 4, t));
            assert_eq!(items, right);
        }
    }

    /// Whatever the recognition was asked for, the placements are those of its records.
    #[test]
    fn placements_are_of_the_records_given() {
        let one = part("face_regions/open_pocket_with_post.step.gz");
        let mut other = RecognitionOptions::default();
        other.set_k_factor(0.33).unwrap();
        let mut all = vec![RecognitionOptions::default(), other];
        for limit in [20, 200, 2000] {
            all.push(RecognitionOptions {
                integration_budget: Some(limit),
                ..Default::default()
            });
        }
        for options in all {
            let found = crate::correspondence::recognise_with(&one, &options);
            let records = document(&found, one.faces.len()).records;
            let records = records.iter().filter(|r| !r.is_refusal()).map(|r| &r.id);
            let placed = crate::placement::placements(&one, &found);
            let placed = placed.iter().map(|p| &p.record);
            assert!(records.eq(placed), "{options:?}");
        }
    }

    #[test]
    fn a_split_face_is_told_wherever_it_is_read() {
        let name = "tests/fixtures/face_regions/open_pocket_with_post.step.gz";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        let (path, options) = (path.to_str().unwrap(), RecognitionOptions::default());
        let bytes = std::fs::read(path).unwrap();
        let (_, both) =
            crate::file_api::recognise_with_evidence_all_warned(path, bytes, &options).unwrap();
        let (_, evidence) =
            crate::file_api::evidence_file_all_warned(path, None, false, &options).unwrap();
        for told in [both, evidence] {
            let [told] = &told[..] else {
                panic!("{told:?}")
            };
            assert!(
                crate::serve::is_region_warning(told) && told.contains("face 2"),
                "{told}"
            );
        }
    }

    #[test]
    fn a_turned_copy_is_split_alike_and_corresponds() {
        let one = part("face_regions/open_pocket_with_post.step.gz");
        // A third of a turn about the diagonal, a quarter about z and a shift.
        let turned = one
            .transformed(&[
                [0.0, -1.0, 0.0, 310.0],
                [0.0, 0.0, 1.0, -45.5],
                [-1.0, 0.0, 0.0, 12.25],
            ])
            .unwrap();
        let [a, b] = [&one, &turned].map(crate::correspondence::recognise);
        assert_eq!(Regions::of(&turned).notes, Regions::of(&one).notes);
        let same = correspond(&a.fingerprints, &b.fingerprints).unwrap();
        assert!(
            matches!(same.verdict, Verdict::Unchanged | Verdict::Symmetric),
            "{:?}",
            same.verdict
        );
        assert_eq!(same.feature_map().len(), a.fingerprints.features.len());
    }
}
