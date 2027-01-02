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
use std::collections::{BTreeMap, BTreeSet};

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
    /// The annotation plane holding it.
    pub plane: Option<u64>,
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
    /// Feature notes partly stated by a block: the text left for their own callout.
    pub remaining: BTreeMap<Source, String>,
    /// Each note a block takes and that block (index into the blocks), structural ones first.
    pub links: Vec<(Source, usize)>,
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
        let contents: Vec<u64> = attr_refs(doc, callout, "draughting_callout", "contents")
            .into_iter()
            .filter(|c| !removed.contains(c))
            .collect();
        let mut unknown = BTreeSet::new();
        // Its notes: its items', and those an earlier write added, each occurrence of which is
        // named by its text ([`merge`]).
        let mut units: Vec<Unit> = items
            .iter()
            .flat_map(|a| units(text_lines(a), &mut unknown))
            .collect();
        for &c in &contents {
            if let Some(A::String(name)) = attr(doc, c, "representation_item", "name") {
                let name = crate::p21::decode(name).unwrap_or_else(|_| name.clone());
                units.extend(
                    self::units(name.split('\n'), &mut BTreeSet::new())
                        .into_iter()
                        .filter(|u| u.number.is_some()),
                );
            }
        }
        for code in unknown {
            warnings.push(format!(
                "notes block #{callout}: unknown text code {code:?} left out of note comparison"
            ));
        }
        let plane = doc.referrers(callout).iter().copied().find(|&p| {
            !removed.contains(&p)
                && is_a(doc, p, "annotation_plane")
                && attr_refs(doc, p, "annotation_plane", "elements").contains(&callout)
        });
        let frame = plane
            .and_then(|p| attr_ref(doc, p, "styled_item", "item"))
            .and_then(|plane| attr_ref(doc, plane, "elementary_surface", "position"))
            .and_then(|position| placement_frame(doc, position));
        out.push(Block {
            callout,
            last: units.iter().filter_map(|u| u.number).max(),
            keys: units.into_iter().map(|u| u.key).collect(),
            items,
            ink: kept_callout_ink(doc, removed, callout, true),
            plane,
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

/// The notes of `pmi` the blocks take. A note a block states is dropped; a general notes row
/// it does not state is added to the first block; a feature note only partly stated keeps the
/// rest as its feature note. `placed`: notes the caller placed.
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
    // The sources with notes added to the block.
    let mut adding: Vec<Source> = Vec::new();
    let mut next = blocks[0].last.map(|n| n + 1);
    let mut unknown = BTreeSet::new();
    // Links of notes stated only by text, and of added ones, after the structural ones.
    let mut later = Vec::new();
    for (source, text, general) in sources {
        if placed.contains(&source) {
            continue;
        }
        let item = match source {
            Source::Attribute(i) => pmi.attributes.get(i),
            _ => None,
        };
        // Structurally: the item is one a block presents.
        if let Some(b) = item.and_then(|a| {
            blocks
                .iter()
                .position(|b| b.items.iter().any(|x| same_item(a, x)))
        }) {
            m.merged.insert(source);
            m.links.push((source, b));
            continue;
        }
        let units = units(text.iter().flat_map(|t| t.split('\n')), &mut unknown);
        let stated: Vec<Option<usize>> = units
            .iter()
            .map(|u| blocks.iter().position(|b| b.keys.contains(&u.key)))
            .collect();
        let first = stated.iter().flatten().next().copied();
        if units.is_empty() || (!general && first.is_none()) {
            // A feature note no block states stays a feature note.
            continue;
        }
        let rest: Vec<&Unit> = units
            .iter()
            .zip(&stated)
            .filter(|(_, s)| s.is_none())
            .map(|(u, _)| u)
            .collect();
        if !general {
            // Partly stated: the rest stays its feature note, as written.
            if !rest.is_empty() {
                let text = rest
                    .iter()
                    .flat_map(|u| {
                        u.lines
                            .iter()
                            .enumerate()
                            .map(|(k, line)| match (k, u.number) {
                                (0, Some(n)) => format!("{n}. {line}"),
                                _ => line.clone(),
                            })
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                m.remaining.insert(source, text);
            } else if let Some(b) = first {
                m.merged.insert(source);
                later.push((source, b));
            }
            continue;
        }
        m.merged.insert(source);
        if rest.is_empty() {
            later.push((source, first.unwrap_or(0)));
            continue;
        }
        adding.push(source);
        for u in rest {
            for (k, line) in u.lines.iter().enumerate() {
                added.push(match (k, next) {
                    (0, Some(n)) => format!("{n}. {line}"),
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
                later.extend(adding.into_iter().map(|s| (s, 0)));
            }
            Err(why) => {
                // Generated as without a block.
                for s in &adding {
                    m.merged.remove(s);
                }
                m.warnings.push(format!(
                    "notes block #{}: notes it does not state not added ({why}); they are drawn as a generated notes callout",
                    blocks[0].callout
                ));
            }
        }
    }
    m.links.extend(later);
    m
}

/// How a block's text lies in its plane: its text direction `u` and up direction `v` (plane
/// coordinates), and along them its left edge, lowest and highest ink, capital height, the
/// gap between its lines and its mean depth off the plane.
#[derive(Debug)]
struct Layout {
    u: [f64; 2],
    v: [f64; 2],
    left: f64,
    bottom: f64,
    height: f64,
    gap: f64,
    depth: f64,
}

/// The text direction is the one, within 15° of the plane's x axis in 0.1° steps, along
/// which the strokes' extents across it cover the least (lines of text separate cleanly).
/// Strokes overlapping across it form one line of text; the capital height is the median
/// line height, the line gap the median gap between lines.
fn text_layout(ink: &[Vec<[f64; 3]>], frame: [[f64; 3]; 4]) -> Option<Layout> {
    let [o, x, y, n] = frame;
    let mut depth = (0., 0.);
    let strokes: Vec<Vec<[f64; 2]>> = ink
        .iter()
        .map(|s| {
            s.iter()
                .map(|&p| {
                    let d = geom::sub(p, o);
                    depth = (depth.0 + geom::dot(d, n), depth.1 + 1.);
                    [geom::dot(d, x), geom::dot(d, y)]
                })
                .collect()
        })
        .filter(|s: &Vec<[f64; 2]>| !s.is_empty())
        .collect();
    if strokes.is_empty() {
        return None;
    }
    let bands = |v: [f64; 2]| {
        let mut spans: Vec<[f64; 2]> = strokes
            .iter()
            .map(|s| {
                s.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |b, p| {
                    let t = p[0] * v[0] + p[1] * v[1];
                    [b[0].min(t), b[1].max(t)]
                })
            })
            .collect();
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut merged: Vec<[f64; 2]> = Vec::new();
        for b in spans {
            match merged.last_mut() {
                Some(m) if b[0] <= m[1] => m[1] = m[1].max(b[1]),
                _ => merged.push(b),
            }
        }
        merged
    };
    let up = |deg: f64| {
        let (sin, cos) = libm::sincos(deg.to_radians());
        ([cos, sin], [-sin, cos])
    };
    let cover = |deg: f64| bands(up(deg).1).iter().map(|b| b[1] - b[0]).sum::<f64>();
    let mut best = (0., cover(0.));
    for step in -150..=150 {
        let deg = f64::from(step) / 10.;
        let c = cover(deg);
        if c < best.1 - 1e-12 {
            best = (deg, c);
        }
    }
    let (u, v) = up(best.0);
    let lines = bands(v);
    let median = |mut x: Vec<f64>| {
        x.sort_by(f64::total_cmp);
        x.get(x.len() / 2).copied()
    };
    let height = median(lines.iter().map(|b| b[1] - b[0]).collect())?;
    let gap = median(lines.windows(2).map(|w| w[1][0] - w[0][1]).collect()).unwrap_or(0.6 * height);
    let left = strokes
        .iter()
        .flatten()
        .map(|p| p[0] * u[0] + p[1] * u[1])
        .fold(f64::INFINITY, f64::min);
    (height.is_finite() && height > 0.).then_some(Layout {
        u,
        v,
        left,
        bottom: lines.first()?[0],
        height,
        gap,
        depth: depth.0 / depth.1,
    })
}

/// The added lines' ink, in the stroke font at the block's capital height: left-aligned with
/// the block's text, along its text direction, its first line one line gap under the
/// block's lowest ink ([`text_layout`]).
fn place(block: &Block, lines: &[String]) -> Result<Vec<Vec<[f64; 3]>>, String> {
    let frame = block.frame.ok_or("no annotation plane")?;
    let [o, x, y, n] = frame;
    let l = text_layout(&block.ink, frame).ok_or("no text ink")?;
    let text = lines.join("\n");
    if let Some((line, c)) = lines.iter().find_map(|line| {
        line.chars()
            .find(|&c| !crate::presentation::font().supports(c))
            .map(|c| (line, c))
    }) {
        return Err(format!(
            "the letter \"{c}\" in the note \"{line}\" can't be drawn"
        ));
    }
    let laid = crate::presentation::font().text(&text, l.height);
    let (left, top) = (l.left, l.bottom - l.gap);
    Ok(laid
        .lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|q| {
                    let a = left + q[0] - laid.min[0];
                    let b = top + q[1] - laid.max[1];
                    let p = [a * l.u[0] + b * l.v[0], a * l.u[1] + b * l.v[1]];
                    geom::add(
                        o,
                        geom::add(
                            geom::scale(x, p[0]),
                            geom::add(geom::scale(y, p[1]), geom::scale(n, l.depth)),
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
    use crate::p21::RawEntity;
    use crate::pmi::model::{Note, PartId};
    use crate::removal::PresentationPolicy;

    /// Notes compare whole, after the NX markup is stripped; a note the block does not
    /// state is added, numbered on; a feature note it states only in part keeps the rest.
    #[test]
    fn notes_compare_whole_and_unstated_ones_are_numbered_on() {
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

        let stroke = |x: f64, y: f64| vec![[x, y, 0.], [x, y + 3., 0.]];
        let block = Block {
            callout: 1,
            items: Vec::new(),
            keys: ["DEBURR".to_owned()].into(),
            last: Some(7),
            ink: vec![stroke(0., 10.), stroke(9., 10.), stroke(0., 5.)],
            plane: None,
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
        let m = merge(std::slice::from_ref(&block), &pmi, &BTreeSet::new());
        assert_eq!(
            m.merged,
            [Source::Note(0), Source::Note(1)].into_iter().collect()
        );
        let (_, added) = m.added.expect("added notes");
        assert_eq!(added, ["8. BREAK SHARP", "    EDGES"]);

        let mut on = Note::new("general note".into(), "DEBURR\n9. KEEP CLEAN".into());
        on.on = Some(crate::pmi::model::NoteOwner::Feature(
            crate::pmi::model::FeatureId(0),
        ));
        let pmi = PartPmi {
            notes: vec![on],
            ..PartPmi::default()
        };
        let m = merge(&[block], &pmi, &BTreeSet::new());
        assert!(m.merged.is_empty() && m.added.is_none());
        assert_eq!(m.remaining[&Source::Note(0)], "9. KEEP CLEAN");
    }

    fn written(doc: &Document, pmi: PartPmi) -> (Document, Vec<crate::step::PartDefinition>) {
        let parts = crate::step::read_part_definitions(doc.bytes()).unwrap();
        let (edit, _) = crate::pmi::write(
            doc,
            &parts,
            &[(PartId(0), pmi)],
            crate::pmi::write::Mode::Replace,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        let bytes = doc.apply(&edit).unwrap().bytes;
        let parts = crate::step::read_part_definitions(&bytes).unwrap();
        (Document::parse(bytes).unwrap(), parts)
    }

    fn contents(doc: &Document) -> Vec<u64> {
        let Some(RawEntity::Simple { attributes, .. }) = doc.get(1238) else {
            panic!("FTC-08's notes block #1238 is gone");
        };
        let A::List(c) = &attributes[1] else {
            panic!("{attributes:?}")
        };
        c.iter()
            .map(|a| match a {
                A::EntityRef(id) => *id,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// FTC-08 replace with a note its notes block does not state: the note is added to the
    /// block's callout, under its lowest ink along its text direction,
    /// left-aligned and at its text height; a second replace of the written file adds nothing.
    #[test]
    fn ftc08_unstated_note_is_added_under_the_notes_block() {
        use std::io::Read as _;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ap242/nist/nist_ftc_08_asme1_ap242-e2.stp.gz");
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
            .read_to_end(&mut bytes)
            .unwrap();
        let doc = Document::parse(bytes).unwrap();
        let parts = crate::step::read_part_definitions(doc.bytes()).unwrap();
        let mut pmi = crate::pmi::read(&doc, &parts).unwrap().parts[0].clone();
        pmi.notes
            .push(Note::new("general note".into(), "BREAK SHARP EDGES".into()));
        let (w, parts) = written(&doc, pmi);
        let c = contents(&w);
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(c[0], 1290);
        assert!(c[1] > doc.max_id());
        let frame = attr_ref(&w, 1134, "styled_item", "item")
            .and_then(|plane| attr_ref(&w, plane, "elementary_surface", "position"))
            .and_then(|p| placement_frame(&w, p))
            .unwrap();
        let none = BTreeSet::new();
        let block = text_layout(&kept_callout_ink(&w, &none, 1290, true), frame).unwrap();
        let ink = kept_callout_ink(&w, &none, c[1], true);
        let added = text_layout(&ink, frame).unwrap();
        // The added line runs along the block's text direction.
        assert!((added.u[0] * block.u[0] + added.u[1] * block.u[1]) > 0.9999);
        let [o, x, y, _] = frame;
        let along = |p: [f64; 3], d: [f64; 2]| {
            let q = geom::sub(p, o);
            geom::dot(q, x) * d[0] + geom::dot(q, y) * d[1]
        };
        let top = ink
            .iter()
            .flatten()
            .map(|&p| along(p, block.v))
            .fold(f64::MIN, f64::max);
        assert!(top < block.bottom, "{top} {block:?}");
        assert!(block.bottom - top < 2. * block.height, "{top} {block:?}");
        let left = ink
            .iter()
            .flatten()
            .map(|&p| along(p, block.u))
            .fold(f64::MAX, f64::min);
        assert!(
            (left - block.left).abs() < 0.25 * block.height,
            "{left} {block:?}"
        );
        assert!(
            (added.height / block.height - 1.).abs() < 0.2,
            "{added:?} {block:?}"
        );

        let pmi = crate::pmi::read(&w, &parts).unwrap().parts[0].clone();
        let (again, _) = written(&w, pmi);
        assert_eq!(contents(&again), c);
    }
}
