//! Keep foreign presentation by rebinding unchanged semantic identities after replacement.
use super::*;
use crate::p21::{Edit, RawEntity};
use presentation::{attr, is, reference};

pub(super) struct Kept {
    part: pmi::PartId,
    collection: String,
    index: usize,
    definition: u64,
    record: RawEntity,
    source_id: u64,
    model: u64,
    item: u64,
    context: u64,
    /// #418: the "As Drawn" model a previous write made for this link alone, which the new
    /// link replaces.
    own_model: bool,
}
fn as_drawn(name: &str) -> bool {
    name == "As Drawn"
        || name
            .strip_prefix("As Drawn (")
            .is_some_and(|n| n.ends_with(')'))
}
pub(super) fn detach(
    doc: &Document,
    parts: &[PartDefinition],
    requested: &[(pmi::PartId, Semantic)],
) -> Result<(Document, Vec<Kept>, BTreeSet<u64>, Unchanged)> {
    let read = match pmi::read(doc, parts) {
        Ok(read) => read,
        Err(pmi::ReadError::Transport(_)) => {
            pmi::read_native(doc, parts).map_err(|e| Error(e.to_string()))?
        }
        Err(e) => return Err(Error(e.to_string())),
    };
    let mut kept = vec![];
    let mut edit = Edit::new();
    let mut detached = BTreeSet::new();
    for id in doc
        .ids()
        .filter(|&id| is(doc, id, "draughting_model_item_association"))
    {
        if matches!(attr(doc,id,"item_identified_representation_usage","description"),Some(Attribute::String(s)) if s=="haecceity.generated/1")
        {
            continue;
        }
        let Some(definition) = reference(attr(
            doc,
            id,
            "item_identified_representation_usage",
            "definition",
        )) else {
            continue;
        };
        for ((part, c, index), _) in read
            .json_carriers
            .iter()
            .filter(|(_, carrier)| **carrier == definition)
        {
            let Some((_, new)) = requested.iter().find(|(p, _)| p == part) else {
                continue;
            };
            let before = identify(
                read.parts[part.0].clone(),
                Some(&read.identifiers.parts[part.0]),
            )?;
            let Some(old_id) = before.ids.get(c).and_then(|ids| ids.get(*index)) else {
                continue;
            };
            let Some(new_index) = new
                .ids
                .get(c)
                .and_then(|ids| ids.iter().position(|id| id == old_id))
            else {
                continue;
            };
            let old_raw = serde_json::to_value(&before.pmi)?;
            let new_raw = serde_json::to_value(&new.pmi)?;
            // A note-only support association presents the note's text, rather than
            // an independent support annotation. Do not keep obsolete note text merely
            // because its geometric support survives.
            if c == "features" {
                let annotation = reference(attr(
                    doc,
                    id,
                    "item_identified_representation_usage",
                    "identified_item",
                ));
                let notes: Vec<_> = read.provenance.parts[part.0]
                    .note_callouts
                    .iter()
                    .enumerate()
                    .filter(|(_, roots)| annotation.is_some_and(|a| roots.contains(&a)))
                    .map(|(i, _)| i)
                    .collect();
                let mut unchanged_note = false;
                for &note in &notes {
                    if let Some(index) = before.ids["notes"].get(note).and_then(|id| {
                        new.ids["notes"]
                            .iter()
                            .position(|candidate| candidate == id)
                    }) && identity::content(
                        &old_raw,
                        "notes",
                        note,
                        &Anchors::default(),
                        &mut BTreeSet::new(),
                    )? == identity::content(
                        &new_raw,
                        "notes",
                        index,
                        &Anchors::default(),
                        &mut BTreeSet::new(),
                    )? {
                        unchanged_note = true;
                        break;
                    }
                }
                if !notes.is_empty() && !unchanged_note {
                    continue;
                }
            }
            if identity::content(
                &old_raw,
                c,
                *index,
                &Anchors::default(),
                &mut BTreeSet::new(),
            )? != identity::content(
                &new_raw,
                c,
                new_index,
                &Anchors::default(),
                &mut BTreeSet::new(),
            )? {
                continue;
            }
            let record = doc
                .get(id)
                .cloned()
                .ok_or_else(|| Error(format!("missing association #{id}")))?;
            let model = reference(attr(
                doc,
                id,
                "item_identified_representation_usage",
                "used_representation",
            ))
            .ok_or_else(|| Error(format!("#{id}: presentation has no representation")))?;
            let item = reference(attr(
                doc,
                id,
                "item_identified_representation_usage",
                "identified_item",
            ))
            .ok_or_else(|| Error(format!("#{id}: presentation has no item")))?;
            let context = reference(attr(doc, model, "representation", "context_of_items"))
                .ok_or_else(|| Error(format!("#{model}: presentation has no context")))?;
            let own_model = matches!(attr(doc, model, "representation", "name"), Some(Attribute::String(n)) if as_drawn(n))
                && doc.referrers(model) == [id]
                && matches!(attr(doc, model, "representation", "items"), Some(Attribute::List(items)) if items == &[Attribute::EntityRef(item)]);
            kept.push(Kept {
                part: *part,
                collection: c.clone(),
                index: new_index,
                definition,
                record,
                source_id: id,
                model,
                item,
                context,
                own_model,
            });
        }
    }
    // A general-notes block is drawn whole (#418): when only some of its rows keep their
    // foreign graphics, the block is drawn again and those graphics go with the old PMI.
    #[cfg(feature = "presentation")]
    for (part, new) in requested {
        let rows: BTreeSet<(String, usize)> = crate::presentation::notes::general_notes(&new.pmi)
            .iter()
            .map(|row| block_row(row.source))
            .collect();
        let held: BTreeSet<(String, usize)> = kept
            .iter()
            .filter(|k| k.part == *part && rows.contains(&(k.collection.clone(), k.index)))
            .map(|k| (k.collection.clone(), k.index))
            .collect();
        if !held.is_empty() && held != rows {
            kept.retain(|k| k.part != *part || !held.contains(&(k.collection.clone(), k.index)));
        }
    }
    // A datum symbol or datum target shows its datum's letter (#418): their foreign graphics
    // are kept only with the datum's, so a relabelled datum is drawn again.
    let mut unchanged = BTreeSet::new();
    for (part, new) in requested {
        let before = identify(
            read.parts[part.0].clone(),
            Some(&read.identifiers.parts[part.0]),
        )?;
        let old_raw = serde_json::to_value(&before.pmi)?;
        let new_raw = serde_json::to_value(&new.pmi)?;
        let mut lettered = BTreeSet::new();
        let mut same_old = BTreeSet::new();
        for (d, datum) in new.pmi.datums.iter().enumerate() {
            let old = new
                .ids
                .get("datums")
                .and_then(|ids| ids.get(d))
                .and_then(|id| before.ids.get("datums")?.iter().position(|o| o == id));
            let same = match old {
                Some(old) => {
                    identity::content(
                        &old_raw,
                        "datums",
                        old,
                        &Anchors::default(),
                        &mut BTreeSet::new(),
                    )? == identity::content(
                        &new_raw,
                        "datums",
                        d,
                        &Anchors::default(),
                        &mut BTreeSet::new(),
                    )?
                }
                None => false,
            };
            if same {
                unchanged.insert((*part, "datums".to_string(), d));
                same_old.extend(old);
            } else {
                lettered.extend(datum.feature().map(|f| ("features", f.0)));
                lettered.extend(datum.targets().iter().map(|t| ("datum_targets", t.0)));
            }
        }
        kept.retain(|k| k.part != *part || !lettered.contains(&(k.collection.as_str(), k.index)));
        // A datum symbol of a changed datum shows the old letter, whatever else it is linked to
        // (its feature, further features, a plain shape aspect): none of its links is kept.
        let changed: BTreeSet<_> = (0..before.pmi.datums.len())
            .filter(|o| !same_old.contains(o))
            .map(|o| pmi::PresentedItem::Datum(pmi::DatumId(o)))
            .collect();
        let shows_old_letter: BTreeSet<u64> = read
            .callouts
            .iter()
            .filter(|c| {
                c.links.iter().any(|l| {
                    lettered_link(&l.entity)
                        && l.targets
                            .iter()
                            .any(|t| t.part == *part && changed.contains(&t.item))
                }) && !c.links.iter().any(|l| {
                    // A dimension or tolerance graphic on the datum feature is that item's:
                    // its own content decides (a frame citing the letter has changed).
                    l.targets.iter().any(|t| {
                        matches!(
                            t.item,
                            pmi::PresentedItem::Dimension(_) | pmi::PresentedItem::Tolerance(_)
                        )
                    })
                })
            })
            .flat_map(|c| c.links.iter().map(|l| l.association))
            .collect();
        kept.retain(|k| !shows_old_letter.contains(&k.source_id));
    }
    for k in &kept {
        if detached.insert(k.source_id) {
            edit.remove(k.source_id);
        }
    }
    let mut protected = BTreeSet::new();
    let semantic_carriers: BTreeSet<_> = read.json_carriers.values().copied().collect();
    for k in &kept {
        let mut stack = vec![k.item];
        while let Some(id) = stack.pop() {
            if (id != k.item && semantic_carriers.contains(&id)) || !protected.insert(id) {
                continue;
            }
            if let Some(record) = doc.get(id) {
                crate::p21::visit_attributes(record, &mut |a| {
                    if let Attribute::EntityRef(child) = a {
                        stack.push(*child)
                    }
                });
            }
        }
    }
    let bytes = doc.apply(&edit).map_err(|e| Error(e.to_string()))?.bytes;
    Ok((
        Document::parse(bytes).map_err(|e| Error(e.to_string()))?,
        kept,
        protected,
        unchanged,
    ))
}
/// Items with no kept graphics of their own whose content is unchanged: the datums, whose
/// letters their symbols and targets show.
pub(super) type Unchanged = BTreeSet<(pmi::PartId, String, usize)>;
/// A link to a datum, datum feature or datum target: its graphic shows the datum's letter (a
/// tolerance on a datum feature does not).
fn lettered_link(entity: &str) -> bool {
    entity.split('+').any(|leaf| {
        matches!(
            leaf,
            "datum" | "datum_target" | "placed_datum_target_feature"
        ) || leaf.ends_with("datum_feature")
    })
}
/// The item a general-notes block row presents, as the reader's carriers name it.
#[cfg(feature = "presentation")]
fn block_row(source: crate::presentation::notes::Source) -> (String, usize) {
    use crate::presentation::notes::Source;
    match source {
        Source::Material => ("material".into(), 0),
        Source::General(i) => ("general".into(), i),
        Source::Texture(i) => ("surface_textures".into(), i),
        Source::Attribute(i) => ("attributes".into(), i),
        Source::Note(i) => ("notes".into(), i),
    }
}
impl Kept {
    /// The written item whose foreign graphics this keeps.
    pub(super) fn key(&self) -> (pmi::PartId, String, usize) {
        (self.part, self.collection.clone(), self.index)
    }
}
fn replace(a: &mut Attribute, old: u64, new: &Attribute) {
    match a {
        Attribute::EntityRef(id) if *id == old => *a = new.clone(),
        Attribute::List(a) => {
            for x in a {
                replace(x, old, new)
            }
        }
        Attribute::Typed { value, .. } => replace(value, old, new),
        _ => {}
    }
}
pub(super) fn attach(
    doc: &Document,
    read: &pmi::PmiRead,
    kept: Vec<Kept>,
) -> Result<(Vec<u8>, usize, Vec<u64>)> {
    let mut edit = Edit::new();
    let mut attached = BTreeSet::new();
    let mut added = 0;
    // #418: a model a previous write made for one kept link goes with that link, and its new
    // model takes its name, so rewriting the same annotations leaves the views as they were.
    let mut removed = BTreeSet::new();
    let mut reuse = BTreeMap::new();
    for k in &kept {
        if k.own_model
            && doc.referrers(k.model).is_empty()
            && let Some(Attribute::String(name)) = attr(doc, k.model, "representation", "name")
            && removed.insert(k.model)
        {
            edit.remove(k.model);
            reuse.insert(k.source_id, name.clone());
        }
    }
    let mut names: BTreeSet<_> = doc
        .ids()
        .filter(|id| is(doc, *id, "draughting_model"))
        .filter_map(|id| match attr(doc, id, "representation", "name") {
            Some(Attribute::String(name)) => Some(name.clone()),
            _ => None,
        })
        .collect();
    let mut serial = 1;
    for mut k in kept {
        let new = *read
            .json_carriers
            .get(&(k.part, k.collection.clone(), k.index))
            .ok_or_else(|| {
                Error(format!(
                    "surviving presentation lost {} item {}",
                    k.collection, k.index
                ))
            })?;
        if !attached.insert((k.source_id, new)) {
            continue;
        }
        // A source can attach several definitions/placeholders to one callout, and
        // support aliases can split during typed emission. Separate linking models
        // keep UR1/UR2 valid while reusing all original drawn graphics and placements.
        // The old names stay in `names`, so no other link takes them.
        let name = if let Some(name) = reuse.remove(&k.source_id) {
            name
        } else {
            loop {
                let candidate = if serial == 1 {
                    "As Drawn".into()
                } else {
                    format!("As Drawn ({serial})")
                };
                serial += 1;
                if names.insert(candidate.clone()) {
                    break candidate;
                }
            }
        };
        let model = edit.add(crate::p21::simple(
            "DRAUGHTING_MODEL",
            vec![
                Attribute::String(name),
                Attribute::List(vec![Attribute::EntityRef(k.item)]),
                Attribute::EntityRef(k.context),
            ],
        ));
        match &mut k.record {
            RawEntity::Simple { attributes, .. } => {
                for a in attributes {
                    replace(a, k.definition, &Attribute::EntityRef(new));
                    replace(a, k.model, &model.to_ref());
                }
            }
            RawEntity::Complex { parts, .. } => {
                for part in parts {
                    for a in &mut part.attributes {
                        replace(a, k.definition, &Attribute::EntityRef(new));
                        replace(a, k.model, &model.to_ref());
                    }
                }
            }
        }
        edit.add(k.record);
        added += 2;
    }
    Ok((
        doc.apply(&edit).map_err(|e| Error(e.to_string()))?.bytes,
        added,
        removed.into_iter().collect(),
    ))
}
