//! #517: a source notes block the write keeps takes the part's notes: they are not drawn a
//! second time as a generated notes callout. A note the block already states is dropped; a
//! note it does not state is added to the block's own draughting callout, as one more
//! annotation occurrence under it, numbered on from the block's notes.
//!
//! A kept source callout is a notes block when it presents (by a draughting model item
//! association, kept or removed) a semantic text the reader read whose text holds numbered
//! notes ('1. …'). A note is stated by a block structurally when the written item is the
//! semantic text the block presents, else textually: whole numbered notes are compared after
//! [`normalise`], all of a note's lines or none. The NX markup translator for drawing is
//! #532: added text is drawn as it stands.
use super::{A, Document, attr, attr_ref, attr_refs, is_a, kept_callout_ink};
use crate::geom;
use crate::pmi::model::{AttributeSet, AttributeValue, PartPmi};
use crate::presentation::notes::{self, Source};
use std::collections::BTreeSet;

/// A kept source callout that presents a semantic notes item.
pub(super) struct Block {
    pub callout: u64,
    /// The read semantic text items it presents.
    items: Vec<AttributeSet>,
    /// Its notes, normalised ([`Unit::key`]).
    keys: BTreeSet<String>,
    /// Its highest note number, when its notes are numbered.
    last: Option<u32>,
    /// Its ink, file units.
    ink: Vec<Vec<[f64; 3]>>,
    /// Its annotation plane's origin and x, y and normal axes.
    frame: Option<[[f64; 3]; 4]>,
    /// Whether its graphics are polylines (else tessellated curves).
    pub polyline: bool,
    /// Its first occurrence's styles, for the added occurrence.
    pub styles: Option<A>,
}

/// What the write does with the part's notes given its kept notes blocks.
#[derive(Default)]
pub(super) struct Merge {
    /// Notes not laid out as generated callouts: stated by a block or added to one.
    pub merged: BTreeSet<Source>,
    /// The added notes' text lines, numbered, and the block they are added to.
    pub added: Option<(usize, Vec<String>)>,
    /// The added occurrence's ink, file units.
    pub ink: Vec<Vec<[f64; 3]>>,
    pub warnings: Vec<String>,
}

/// One note: its leading number, its lines (the number taken off the first) and its
/// comparison key.
#[derive(Debug, PartialEq)]
struct Unit {
    number: Option<u32>,
    lines: Vec<String>,
    key: String,
}

/// A note line's leading 'N.' number and the rest.
fn numbered(line: &str) -> Option<(u32, &str)> {
    let t = line.trim_start();
    let digits = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = t[digits..].strip_prefix('.')?;
    if digits == 0 || !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    Some((t[..digits].parse().ok()?, rest.trim_start()))
}

/// Comparison form of a line: NX markup stripped ('<&…>' and '<+>' codes dropped, '<#h>' as
/// '↔', another '<…>' code dropped and returned), whitespace collapsed; case kept.
pub(super) fn normalise(line: &str, unknown: &mut BTreeSet<String>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(end) = tail.find('>') else {
            out.push_str(tail);
            rest = "";
            break;
        };
        let code = &tail[..=end];
        if code == "<#h>" {
            out.push('↔');
        } else if !(code == "<+>" || code.starts_with("<&")) {
            unknown.insert(code.to_owned());
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Notes of text lines ('/n' separators and blank lines skipped): a numbered line starts a
/// note, other lines continue the current one (or an unnumbered first one).
fn units<'s>(
    lines: impl IntoIterator<Item = &'s str>,
    unknown: &mut BTreeSet<String>,
) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for line in lines {
        if line.trim() == "/n" || normalise(line, &mut BTreeSet::new()).is_empty() {
            continue;
        }
        match numbered(line) {
            Some((n, rest)) => out.push(Unit {
                number: Some(n),
                lines: vec![rest.to_owned()],
                key: String::new(),
            }),
            None if out.is_empty() => out.push(Unit {
                number: None,
                lines: vec![line.trim().to_owned()],
                key: String::new(),
            }),
            None => {
                if let Some(u) = out.last_mut() {
                    u.lines.push(line.trim().to_owned());
                }
            }
        }
    }
    for u in &mut out {
        u.key = normalise(&u.lines.join(" "), unknown);
    }
    out
}

fn text_lines(a: &AttributeSet) -> Vec<&str> {
    a.items
        .iter()
        .filter_map(|(_, v)| match v {
            AttributeValue::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .flat_map(|t| t.split('\n'))
        .collect()
}

fn same_item(a: &AttributeSet, b: &AttributeSet) -> bool {
    a.name == b.name && a.on == b.on && a.items == b.items
}

/// The kept source callouts that present a read semantic notes item, in entity order.
/// `source` is the part's read attributes with their source instances.
pub(super) fn blocks(
    doc: &Document,
    removed: &BTreeSet<u64>,
    source: &[(AttributeSet, Vec<u64>)],
    warnings: &mut Vec<String>,
) -> Vec<Block> {
    const LINK: &str = "item_identified_representation_usage";
    let mut out = Vec::new();
    for callout in doc
        .ids()
        .filter(|&id| !removed.contains(&id) && is_a(doc, id, "draughting_callout"))
    {
        let links: Vec<u64> = doc
            .referrers(callout)
            .iter()
            .copied()
            .filter(|&l| {
                is_a(doc, l, "draughting_model_item_association")
                    && attr_ref(doc, l, LINK, "identified_item") == Some(callout)
            })
            .collect();
        let mut items = Vec::new();
        for &l in &links {
            let Some(d) = attr_ref(doc, l, LINK, "definition") else {
                continue;
            };
            for (a, ids) in source {
                if a.name == "semantic text"
                    && ids.contains(&d)
                    && !items.iter().any(|b| same_item(a, b))
                    && units(text_lines(a), &mut BTreeSet::new())
                        .iter()
                        .any(|u| u.number.is_some())
                {
                    items.push(a.clone());
                }
            }
        }
        if items.is_empty() {
            continue;
        }
        let mut unknown = BTreeSet::new();
        let units: Vec<Unit> = items
            .iter()
            .flat_map(|a| units(text_lines(a), &mut unknown))
            .collect();
        for code in unknown {
            warnings.push(format!(
                "notes block #{callout}: unknown text code {code:?} left out of note comparison"
            ));
        }
        let contents: Vec<u64> = attr_refs(doc, callout, "draughting_callout", "contents")
            .into_iter()
            .filter(|c| !removed.contains(c))
            .collect();
        let frame = doc
            .referrers(callout)
            .iter()
            .copied()
            .find(|&p| {
                is_a(doc, p, "annotation_plane")
                    && attr_refs(doc, p, "annotation_plane", "elements").contains(&callout)
            })
            .and_then(|p| attr_ref(doc, p, "styled_item", "item"))
            .and_then(|plane| attr_ref(doc, plane, "elementary_surface", "position"))
            .and_then(|position| placement_frame(doc, position));
        out.push(Block {
            callout,
            last: units.iter().filter_map(|u| u.number).max(),
            keys: units.into_iter().map(|u| u.key).collect(),
            items,
            ink: kept_callout_ink(doc, removed, callout),
            frame,
            polyline: contents
                .iter()
                .any(|&c| is_a(doc, c, "annotation_curve_occurrence")),
            styles: contents
                .first()
                .and_then(|&c| attr(doc, c, "styled_item", "styles"))
                .cloned(),
        });
    }
    out
}

fn placement_frame(doc: &Document, position: u64) -> Option<[[f64; 3]; 4]> {
    let xyz = |a: &A| {
        let A::List(v) = a else { return None };
        let n = |a: &A| match a {
            A::Real(x) => Some(*x),
            A::Integer(x) => Some(*x as f64),
            _ => None,
        };
        Some([n(v.first()?)?, n(v.get(1)?)?, n(v.get(2)?)?])
    };
    let origin = attr_ref(doc, position, "placement", "location")
        .and_then(|p| attr(doc, p, "cartesian_point", "coordinates"))
        .and_then(xyz)?;
    let direction = |field, fallback| {
        attr_ref(doc, position, "axis2_placement_3d", field)
            .and_then(|d| attr(doc, d, "direction", "direction_ratios"))
            .and_then(xyz)
            .and_then(geom::unit)
            .unwrap_or(fallback)
    };
    let n = direction("axis", [0., 0., 1.]);
    let x = direction("ref_direction", [1., 0., 0.]);
    let y = geom::unit(geom::cross(n, x))?;
    let x = geom::cross(y, n);
    Some([origin, x, y, n])
}

/// The notes of `pmi` the blocks take: general notes rows and feature notes stated by a
/// block (dropped), and, when a block exists, general notes rows and partly stated notes
/// items it does not state (added to the first block). `placed`: notes the caller placed.
pub(super) fn merge(blocks: &[Block], pmi: &PartPmi, placed: &BTreeSet<Source>) -> Merge {
    let mut m = Merge::default();
    if blocks.is_empty() {
        return m;
    }
    // Each note source's text, in block order: a general row's rows joined, then feature notes.
    let mut sources: Vec<(Source, Vec<String>, bool)> = Vec::new();
    for row in notes::general_notes(pmi) {
        match sources.iter_mut().find(|(s, _, _)| *s == row.source) {
            Some((_, text, _)) => text.push(row.text),
            None => sources.push((row.source, vec![row.text], true)),
        }
    }
    for (row, _) in notes::feature_notes(pmi) {
        sources.push((row.source, vec![row.text], false));
    }
    let mut added: Vec<String> = Vec::new();
    let mut next = blocks[0].last.map(|n| n + 1);
    let mut unknown = BTreeSet::new();
    for (source, text, general) in sources {
        if placed.contains(&source) {
            continue;
        }
        let item = match source {
            Source::Attribute(i) => pmi.attributes.get(i),
            _ => None,
        };
        // Structurally: the item is one a block presents.
        if item.is_some_and(|a| {
            blocks
                .iter()
                .any(|b| b.items.iter().any(|x| same_item(a, x)))
        }) {
            m.merged.insert(source);
            continue;
        }
        let units = units(text.iter().flat_map(|t| t.split('\n')), &mut unknown);
        let stated: Vec<Option<usize>> = units
            .iter()
            .map(|u| blocks.iter().position(|b| b.keys.contains(&u.key)))
            .collect();
        if !general && stated.iter().all(Option::is_none) {
            // A feature note no block states stays a feature note.
            continue;
        }
        if units.is_empty() {
            continue;
        }
        m.merged.insert(source);
        for (u, s) in units.iter().zip(&stated) {
            if s.is_some() {
                continue;
            }
            for (k, line) in u.lines.iter().enumerate() {
                added.push(match (k, next) {
                    (0, Some(n)) => format!("{n}. {line}"),
                    (0, None) => line.clone(),
                    (_, Some(_)) => format!("    {line}"),
                    (_, None) => line.clone(),
                });
            }
            next = next.map(|n| n + 1);
        }
    }
    for code in unknown {
        m.warnings.push(format!(
            "notes: unknown text code {code:?} left out of note comparison"
        ));
    }
    if !added.is_empty() {
        match place(&blocks[0], &added) {
            Ok(ink) => {
                m.ink = ink;
                m.added = Some((0, added));
            }
            Err(why) => {
                m.warnings.push(format!(
                    "notes block #{}: added notes not drawn ({why}); semantic text retained",
                    blocks[0].callout
                ));
            }
        }
    }
    m
}

/// The added lines' ink: left-aligned with the block, one text height under its lowest ink,
/// in the stroke font at the block's text height, in the block's plane. The text height is
/// the median height of the block's lines of ink (strokes overlapping across the text
/// direction form one line).
fn place(block: &Block, lines: &[String]) -> Result<Vec<Vec<[f64; 3]>>, String> {
    let [o, x, y, n] = block.frame.ok_or("no annotation plane")?;
    let local = |p: [f64; 3]| {
        let d = geom::sub(p, o);
        [geom::dot(d, x), geom::dot(d, y), geom::dot(d, n)]
    };
    let mut bands: Vec<[f64; 2]> = Vec::new();
    let (mut left, mut bottom, mut depth, mut count) = (f64::INFINITY, f64::INFINITY, 0., 0.);
    for stroke in &block.ink {
        let mut band = [f64::INFINITY, f64::NEG_INFINITY];
        for &p in stroke {
            let q = local(p);
            left = left.min(q[0]);
            bottom = bottom.min(q[1]);
            depth += q[2];
            count += 1.;
            band = [band[0].min(q[1]), band[1].max(q[1])];
        }
        if band[0] <= band[1] {
            bands.push(band);
        }
    }
    if bands.is_empty() {
        return Err("no ink".into());
    }
    bands.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut merged: Vec<[f64; 2]> = Vec::new();
    for b in bands {
        match merged.last_mut() {
            Some(m) if b[0] <= m[1] => m[1] = m[1].max(b[1]),
            _ => merged.push(b),
        }
    }
    let mut heights: Vec<f64> = merged.iter().map(|b| b[1] - b[0]).collect();
    heights.sort_by(f64::total_cmp);
    let height = heights[heights.len() / 2];
    if !(height.is_finite() && height > 0.) {
        return Err("no text height".into());
    }
    let text = lines.join("\n");
    if let Some(c) = text
        .chars()
        .find(|&c| !crate::presentation::font().supports(c))
    {
        return Err(format!("no glyph for {c:?}"));
    }
    let laid = crate::presentation::font().text(&text, height);
    let at = [left, bottom - height, depth / count];
    Ok(laid
        .lines
        .iter()
        .map(|l| {
            l.iter()
                .map(|q| {
                    let u = at[0] + q[0] - laid.min[0];
                    let v = at[1] + q[1] - laid.max[1];
                    geom::add(
                        o,
                        geom::add(
                            geom::scale(x, u),
                            geom::add(geom::scale(y, v), geom::scale(n, at[2])),
                        ),
                    )
                })
                .collect()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pmi::model::Note;

    /// Notes compare whole, after the NX markup is stripped; a note the block does not
    /// state is added under it, numbered on, left-aligned at its text height.
    #[test]
    fn unstated_note_is_added_under_the_block_numbered_on() {
        let mut unknown = BTreeSet::new();
        let u = units(
            [
                "NOTES:",
                "/n",
                "4. <&70><+>.06<+>A APPLIES <#h> TO ALL",
                "/n",
                "    UNTOLERANCED  SURFACES.",
                "5. ODD <?x> CODE",
            ],
            &mut unknown,
        );
        let keys: Vec<_> = u.iter().map(|u| (u.number, u.key.as_str())).collect();
        assert_eq!(
            keys,
            [
                (None, "NOTES:"),
                (Some(4), ".06A APPLIES ↔ TO ALL UNTOLERANCED SURFACES."),
                (Some(5), "ODD CODE"),
            ]
        );
        assert_eq!(unknown.into_iter().collect::<Vec<_>>(), ["<?x>"]);
        assert_eq!(numbered("12.5 MM"), None);

        // Two 3-high lines of ink, the lower from y = 5.
        let stroke = |x: f64, y: f64| vec![[x, y, 0.], [x, y + 3., 0.]];
        let block = Block {
            callout: 1,
            items: Vec::new(),
            keys: ["DEBURR".to_owned()].into(),
            last: Some(7),
            ink: vec![stroke(0., 10.), stroke(9., 10.), stroke(0., 5.)],
            frame: Some([[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]),
            polyline: false,
            styles: None,
        };
        let pmi = PartPmi {
            notes: vec![
                Note::new("general note".into(), "7.  DEBURR".into()),
                Note::new("general note".into(), "BREAK SHARP\nEDGES".into()),
            ],
            ..PartPmi::default()
        };
        let m = merge(&[block], &pmi, &BTreeSet::new());
        assert_eq!(
            m.merged,
            [Source::Note(0), Source::Note(1)].into_iter().collect()
        );
        let (_, added) = m.added.expect("added notes");
        assert_eq!(added, ["8. BREAK SHARP", "    EDGES"]);
        let points: Vec<_> = m.ink.iter().flatten().collect();
        let top = points.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
        let left = points.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        // One text height (3) under the block, from its left edge; two lines of 3.
        assert!((top - 2.).abs() < 1e-9 && left.abs() < 1e-9, "{top} {left}");
        let bottom = points.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
        assert!((top - bottom - 7.8).abs() < 0.5, "{}", top - bottom);
    }
}
