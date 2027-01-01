//! What recognition gives out of a part whose faces were cut into regions ([`crate::regions`])
//! has the file's face numbers, everywhere. These tests read the whole output and compare what
//! they meet with short lists, so a field, an id or a family added later fails them until
//! somebody has said what its numbers are.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::correspondence::{RecognitionWithEvidence, correspond, recognise_with_evidence};
use crate::kernel::brep::Part;
use crate::kernel::geom::{Surface, dot};
use crate::regions::{MARK, Owners, Regions, holds_faces, split_face_id};
use crate::serve::RecognitionOutput;

/// Far above every number the fixtures have. A face's number is its place in the part, so the
/// copy's faces can't be numbered from here; they are put back to here instead, all of them.
const OFFSET: usize = 1_000_000;

/// Fields whose whole numbers are no faces.
const NOT_FACES: &[&str] = &[
    "air_samples",
    "axis",
    "base_flange",
    "bend",
    "body",
    "body_index",
    "chain_count",
    "chains",
    "cols",
    "count",
    "depth_sign",
    "direction",
    "directions",
    "edge_count",
    "edges",
    "enclosed_samples",
    "entity",
    "face_count",
    "fillet_count",
    "fillets",
    "first_flange",
    "first_index",
    "flange",
    "index",
    "instance",
    "intervals",
    "members",
    "open_sign",
    "rejected_candidates",
    "related",
    "repeat_count",
    "rows",
    "second_flange",
    "second_index",
    "seed_index",
    "side_count",
    "sides",
    "solids",
    "tree_bends",
    "triangles",
    "turned_body",
    "u_degree",
    "u_multiplicities",
    "v_degree",
    "v_multiplicities",
    "void_shells",
];
/// Face numbers made from the part as read, not from the copy.
const OF_THE_FILE: &[&str] = &["neighbours", "solid_faces"];
/// The ids with numbers after a colon. `F` stands for faces, `#` for any other number.
const IDS: &[&str] = &[
    "deferred:*:F",
    "deferred:envelope:#",
    "end:F:axis:#:max",
    "end:F:axis:#:min",
    "envelope:#:min",
    "envelope:#:overall",
    "envelope:F",
    "hole:F",
    "origin:F",
    "plane:F",
    "section:F",
    "shoulder:F:axis:#:station:#",
    "step:F",
    "thickness:F",
    "turned_steps:F",
];
/// Families that no fixture here gives.
const UNSEEN: &[&str] = &[
    "internal_bevels",
    "polygonal_oblique_through_steps",
    "face_grooves",
    "modelled_threads",
    "pad_refusals",
    "slot_refusals",
    "oriented_slot_refusals",
    "reconciliation_refusals",
    "polygonal_boss_refusals",
    "integration_budget_refusals",
];
/// Families that no fixture here gives after its coplanar faces were joined.
const UNSEEN_JOINED: &[&str] = &[
    "helical_springs",
    "cylindrical_profiles",
    "internal_bevels",
    "paired_ramp_steps",
    "oblique_through_steps",
    "polygonal_oblique_through_steps",
    "circular_blind_steps",
    "grooves",
    "face_grooves",
    "tapers",
    "v_grooves",
    "round_bottom_blind_slots",
    "rectangular_blind_slots",
    "double_d_bores",
    "edge_open_circular_pockets",
    "modelled_threads",
    "polygonal_bosses",
    "polygonal_stock",
    "modelled_thread_refusals",
    "pad_refusals",
    "pocket_refusals",
    "section_recess_source_refusals",
    "slot_refusals",
    "oriented_slot_refusals",
    "reconciliation_refusals",
    "polygonal_boss_refusals",
    "unmeasured_face_refusals",
    "integration_budget_refusals",
];

/// The STEP fixtures of both crates, the small ones, by name.
fn fixtures() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.to_string_lossy().to_lowercase();
            // Seventeen seconds for a moon that has nothing the others lack.
            let slow = name.contains("thin_moon_near_feet");
            if path.is_dir() {
                walk(&path, out);
            } else if !slow
                && [".step", ".stp", ".step.gz", ".stp.gz"]
                    .iter()
                    .any(|e| name.ends_with(e))
                && path.metadata().unwrap().len()
                    <= if name.ends_with(".gz") {
                        60_000
                    } else {
                        400_000
                    }
            {
                out.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    walk(&root.join("tests/fixtures"), &mut out);
    walk(&root.join("crates/haecceity/tests/fixtures"), &mut out);
    out.sort();
    out
}

fn text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).unwrap();
    String::from_utf8(crate::kernel::step::decode_step_file_bytes(path, bytes).ok()?).ok()
}

fn json_of(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

fn plan(input: &crate::dimensioning::Input) -> Value {
    let (required, conveyed) = crate::dimensioning::plan(input);
    json!({"required": required, "conveyed": conveyed})
}

/// Everything recognition gives out of *part*: the output with its document and fingerprints,
/// the evidence, the records mapped once more, and the plan with its input. The evidence on its
/// own has the same fields but its own way out, and costs one more recognition: *alone* asks it.
fn outputs(part: &Part, alone: bool) -> Value {
    let RecognitionWithEvidence {
        recognition,
        evidence,
        ..
    } = recognise_with_evidence(part);
    let document = crate::recognition::document(&recognition, part.faces.len());
    let still = crate::framed_records::Rigid {
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [0.0; 3],
    };
    let mapped = crate::framed_records::map_features(recognition.features.clone(), &still);
    let input = crate::dimensioning::Input::from_recognition(part, vec![], Default::default());
    json!({
        "mapped": mapped.features,
        "plan": input.as_ref().ok().map(plan),
        "input": input.ok(),
        "evidence": evidence.ok(),
        "evidence_alone": alone.then(|| crate::evidence_view::document(part, false).ok()),
        "output": RecognitionOutput::new(recognition, document),
    })
}

fn families(output: &Value) -> impl Iterator<Item = String> + '_ {
    let records = output["output"]["document"]["records"].as_array().unwrap();
    records
        .iter()
        .map(|r| r["family"].as_str().unwrap().to_owned())
}

/// Every family a document can have that is not in *seen*.
fn unseen(seen: &BTreeSet<String>) -> Vec<&'static str> {
    crate::recognition::RECORD_TYPES
        .iter()
        .chain(crate::recognition::DISCOVERY_REFUSAL_TYPES)
        .map(|(family, _)| *family)
        .filter(|family| !seen.contains(*family))
        .collect()
}

/// The numbers met: under which field a marked and an unmarked one, and the ids' forms.
#[derive(Default)]
struct Met {
    marked: BTreeMap<String, String>,
    unmarked: BTreeMap<String, String>,
    ids: BTreeMap<String, String>,
}

impl Met {
    fn read(&mut self, key: &str, value: &Value, from: &str) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    self.read(key, value, from);
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.read(key, item, from);
                }
            }
            Value::Number(n) => {
                if let Some(n) = n.as_i64() {
                    let met = if n >= OFFSET as i64 {
                        &mut self.marked
                    } else {
                        &mut self.unmarked
                    };
                    met.entry(key.into()).or_insert_with(|| from.into());
                }
            }
            Value::String(s) => {
                for form in forms(s) {
                    let seen = || format!("{s} in {from}");
                    self.ids.entry(form).or_insert_with(seen);
                }
            }
            _ => {}
        }
    }
}

/// The form of each feature id in *s*, a plan's own id or text: lists of faces as `F`, other
/// numbers as `#`, and any family as `*`. An id has a number right after a colon.
fn forms(s: &str) -> impl Iterator<Item = String> + '_ {
    let number = |n: &str| -> &str {
        match n.strip_prefix('-').unwrap_or(n).parse::<usize>() {
            Ok(n) if n >= OFFSET => "F",
            Ok(_) => "#",
            Err(_) => "",
        }
    };
    s.split([' ', ',', '/', '[', ']', '(', ')'])
        .filter_map(move |id| {
            let mut numbered = false;
            let parts: Vec<String> = id
                .split(':')
                .enumerate()
                .map(|(i, part)| {
                    let listed: BTreeSet<&str> = part.split('.').map(number).collect();
                    if i == 0 || listed.contains("") {
                        return part.to_owned();
                    }
                    numbered = true;
                    listed.into_iter().collect::<Vec<_>>().join(".")
                })
                .collect();
            numbered.then(|| match &parts[..] {
                [deferred, _, faces] if deferred == "deferred" && faces == "F" => {
                    "deferred:*:F".into()
                }
                [dim, rest @ ..] if dim == "dim" => rest.join(":"),
                _ => parts.join(":"),
            })
        })
}

/// What was met and not listed, or listed and not met.
fn unlisted<'a>(
    met: &BTreeMap<String, String>,
    listed: impl Iterator<Item = &'a &'a str>,
) -> Vec<String> {
    let listed: BTreeSet<&str> = listed.copied().collect();
    let new = met.iter().filter(|(k, _)| !listed.contains(k.as_str()));
    let gone = listed.iter().filter(|k| !met.contains_key(**k));
    new.map(|(k, from)| format!("new: {k} ({from})"))
        .chain(gone.map(|k| format!("not met: {k}")))
        .collect()
}

/// Each face is put back far away from its number in the copy. What stays small was not put
/// back, so its field must be listed as holding no faces; an id must have a listed form.
#[test]
fn every_face_number_given_out_is_put_back() {
    let (mut met, mut seen, mut read) = (Met::default(), BTreeSet::new(), 0);
    for path in fixtures() {
        let Some(part) = text(&path).and_then(|t| crate::read_step(t.as_bytes()).ok()) else {
            continue;
        };
        MARK.set(Some(OFFSET));
        let given = outputs(&part, read % 10 == 0);
        MARK.set(None);
        seen.extend(families(&given));
        met.read("", &given, &path.file_name().unwrap().to_string_lossy());
        read += 1;
    }
    println!("{read} fixtures, {} fields of faces", met.marked.len());
    println!("families not seen: {:?}", unseen(&seen));
    let both: Vec<_> = met
        .marked
        .keys()
        .filter(|k| met.unmarked.contains_key(*k))
        .collect();
    let fields = unlisted(&met.unmarked, NOT_FACES.iter().chain(OF_THE_FILE));
    let ids = unlisted(&met.ids, IDS.iter());
    assert!(
        both.is_empty() && fields.is_empty() && ids.is_empty(),
        "put back in one place and not in another: {both:?}\nnumbers not put back: {fields:#?}\n\
         forms of ids: {ids:#?}"
    );
    assert_eq!(unseen(&seen), UNSEEN);
}

/// A file's statements by their number, in its order.
fn statements(text: &str) -> Vec<(u64, String)> {
    let data = text.split_once("DATA;").map_or("", |(_, d)| d);
    data.split(";\n")
        .filter_map(|s| {
            let (id, body) = s.trim().strip_prefix('#')?.split_once('=')?;
            Some((
                id.trim().parse().ok()?,
                body.trim().replace(['\n', '\r'], ""),
            ))
        })
        .collect()
}

/// *text* with the flat faces of *part* that share a plane, but no vertex, written as one face,
/// and the same with them written as separate faces after all others. With
/// the entity each of these is joined to.
fn joined(text: &str, part: &Part) -> Option<([String; 2], BTreeMap<u64, u64>)> {
    let mut planes: Vec<(Vec<usize>, BTreeSet<usize>)> = Vec::new();
    for (f, face) in part.faces.iter().enumerate() {
        let Surface::Plane { frame } = face.surface else {
            continue;
        };
        let corners: BTreeSet<usize> = part
            .face_edges(f)
            .iter()
            .flat_map(|&e| [part.edges[e].vertices.0, part.edges[e].vertices.1])
            .collect();
        let lies_in = |g: usize| {
            let Surface::Plane { frame: own } = part.faces[g].surface else {
                return false;
            };
            let sense = if part.faces[g].reversed == face.reversed {
                1.0
            } else {
                -1.0
            };
            sense * dot(own.z, frame.z) > 1.0 - 1e-14
                && (dot(own.origin, own.z) - dot(frame.origin, own.z)).abs() < 1e-7
        };
        match planes
            .iter_mut()
            .find(|(faces, met)| lies_in(faces[0]) && met.is_disjoint(&corners))
        {
            Some((faces, met)) => {
                faces.push(f);
                met.extend(corners);
            }
            None => planes.push((vec![f], corners)),
        }
    }
    planes.retain(|(faces, _)| faces.len() > 1);
    let mut lines = statements(text);
    let shells: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].1.starts_with("CLOSED_SHELL"))
        .collect();
    let [shell] = shells[..] else { return None };
    // Not where another shell names the same faces, nor where faces were joined already.
    if planes.is_empty()
        || part.solids.len() != 1
        || part.faces.iter().any(|f| f.solid.is_none())
        || Regions::of(part).cut.is_some()
    {
        return None;
    }
    let at: BTreeMap<u64, usize> = lines.iter().enumerate().map(|(i, l)| (l.0, i)).collect();
    let entity = |f: usize| part.face_source(f).map(|s| s.entity);
    let bounds = |line: &str| -> Option<(usize, usize)> {
        let open = line
            .find('(')
            .and_then(|i| Some(i + 1 + line[i + 1..].find('(')?))?;
        Some((open + 1, open + line[open..].find(')')?))
    };
    let mut one = lines.clone();
    let mut moved = Vec::new();
    let mut joined_to = BTreeMap::new();
    for (faces, _) in &planes {
        let mut all = Vec::new();
        for &f in faces {
            let line = &lines[*at.get(&entity(f)?)?].1;
            let (from, to) = bounds(line)?;
            all.push(line[from..to].to_owned());
        }
        let first = at[&entity(faces[0])?];
        let (from, to) = bounds(&lines[first].1)?;
        one[first].1.replace_range(from..to, &all.join(","));
        for bound in all[1..].iter().flat_map(|b| b.split(',')) {
            let bound = at[&bound.trim().trim_start_matches('#').parse::<u64>().ok()?];
            one[bound].1 = one[bound].1.replace("FACE_OUTER_BOUND", "FACE_BOUND");
        }
        for &f in &faces[1..] {
            moved.push(format!("#{}", entity(f)?));
            joined_to.insert(entity(f)?, entity(faces[0])?);
            // A plane's stored origin is the joined face's; so it is for the separate ones.
            let tail = lines[first].1[to..].to_owned();
            let own = *at.get(&entity(f)?)?;
            let (_, end) = bounds(&lines[own].1)?;
            lines[own].1.replace_range(end.., &tail);
        }
    }
    let (from, to) = bounds(&format!("({}", lines[shell].1)).map(|(a, b)| (a - 1, b - 1))?;
    let listed: Vec<String> = lines[shell].1[from..to]
        .split(',')
        .map(|f| f.trim().to_owned())
        .filter(|f| !moved.contains(f))
        .collect();
    one[shell].1.replace_range(from..to, &listed.join(","));
    let last: Vec<String> = listed.into_iter().chain(moved.iter().cloned()).collect();
    lines[shell].1.replace_range(from..to, &last.join(","));
    let head = text.split_once("DATA;")?.0;
    let write = |lines: &[(u64, String)]| {
        let body: String = lines
            .iter()
            .map(|(id, l)| format!("#{id}={l};\n"))
            .collect();
        format!("{head}DATA;\n{body}ENDSEC;\nEND-ISO-10303-21;\n")
    };
    Some(([write(&one), write(&lines)], joined_to))
}

/// The largest face number in what is given out, wherever a face is named.
fn last_face(key: &str, value: &Value) -> usize {
    match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(k, v)| last_face(k, v))
            .max()
            .unwrap_or(0),
        Value::Array(items) => items.iter().map(|v| last_face(key, v)).max().unwrap_or(0),
        Value::Number(n) if holds_faces(key) || OF_THE_FILE.contains(&key) => {
            n.as_u64().unwrap_or(0) as usize
        }
        Value::String(s) => split_face_id(s)
            .and_then(|(_, faces, _)| faces.into_iter().max())
            .unwrap_or(0),
        _ => 0,
    }
}

/// Where *a* and *b* differ by more than their last digits. Edges are numbered along the faces, so
/// their numbers differ.
fn differences(a: &Value, b: &Value, at: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for key in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
                if !matches!(key.as_str(), "edges" | "face_sources" | "edge_sources") {
                    let [v, w] = [x, y].map(|m| m.get(key).unwrap_or(&Value::Null));
                    differences(v, w, &format!("{at}/{key}"), out);
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            let mut own = Vec::new();
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                differences(v, w, &format!("{at}[{i}]"), &mut own);
            }
            // Which of two equal faces is a wall's partner is decided by last digits, and with it
            // where the other one comes in a list.
            let equal = |v: &Value, w: &Value| {
                let mut own = Vec::new();
                differences(v, w, "", &mut own);
                own.is_empty()
            };
            let mut left: Vec<&Value> = y.iter().collect();
            if own.is_empty()
                || !x.iter().all(|v| {
                    let at = left.iter().position(|w| equal(v, w));
                    at.map(|at| left.remove(at)).is_some()
                })
            {
                out.extend(own);
            }
        }
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if (x - y).abs() > 1e-6 * (1.0 + y.abs()) {
                out.push(format!("{at}: {x} for {y}"));
            }
        }
        _ if a != b => {
            let [a, b] = [a, b].map(|v| v.to_string().chars().take(200).collect::<String>());
            out.push(format!("{at}: {a} for {b}"));
        }
        _ => {}
    }
}

/// What else is read from the records and the part together: where each record sits, and which
/// planes a datum is better not put on. *many* is *one* with its regions as separate faces.
fn beside(
    one: &Part,
    many: (&Part, &crate::correspondence::Recognition),
    owners: &Owners,
) -> [(&'static str, Value, Value); 2] {
    let a = crate::correspondence::recognise(one);
    let (many, b) = many;
    let planes = |part: &Part, found: &crate::correspondence::Recognition| {
        crate::datums::candidates(part, found).planes
    };
    let ours: Vec<Value> = (planes(one, &a).into_iter())
        .map(|g| json!([g.faces, g.area, g.recess_faces, g.at_open_end]))
        .collect();
    let theirs = planes(many, b);
    // A joined face is a recess, or not one, as a whole.
    let recess = owners.whole(&theirs.iter().flat_map(|g| g.recess_faces.clone()).collect());
    let theirs: Vec<Value> = (theirs.into_iter())
        .map(|mut g| {
            owners.put_back(&mut g.faces);
            owners.put_back(&mut g.recess_faces);
            owners.put_back(&mut g.at_open_end);
            g.recess_faces.retain(|f| recess.contains(f));
            g.at_open_end.retain(|f| !recess.contains(f));
            json!([g.faces, g.area, g.recess_faces, g.at_open_end])
        })
        .collect();
    [
        (
            "placements",
            json_of(crate::placement::placements(one, &a)),
            json_of(crate::placement::placements(many, b)),
        ),
        ("planes for datums", json!(ours), json!(theirs)),
    ]
}

/// Faces that share a plane, joined, give what they give as separate faces.
#[test]
fn joined_coplanar_faces_give_what_separate_ones_give() {
    let (mut seen, mut pairs, mut unclear, mut wrong) = (BTreeSet::new(), 0, 0, Vec::new());
    let mut estimated = 0;
    for path in fixtures() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let Some(text) = text(&path) else { continue };
        let Ok(part) = crate::read_step(text.as_bytes()) else {
            continue;
        };
        let Some((files, joined_to)) = joined(&text, &part) else {
            continue;
        };
        let [one, many] = files.map(|f| crate::read_step(f.as_bytes()).unwrap());
        let count = one.faces.len();
        let regions = Regions::of(&one);
        let Some((copy, _)) = regions.cut else {
            // Faces that touch without sharing a vertex.
            assert!(!regions.notes.is_empty(), "{name}");
            unclear += 1;
            continue;
        };
        assert_eq!(copy.faces.len(), many.faces.len(), "{name}");
        pairs += 1;
        let entities = |p: &Part| -> Vec<u64> {
            let faces = 0..p.faces.len();
            faces.map(|f| p.face_source(f).unwrap().entity).collect()
        };
        let files = entities(&one);
        let owners = || {
            let own = entities(&many).into_iter().map(|e| {
                let e = joined_to.get(&e).copied().unwrap_or(e);
                files.iter().position(|&f| f == e).unwrap()
            });
            Owners::from(own.collect::<Vec<_>>())
        };
        let ours = outputs(&one, false);
        seen.extend(families(&ours));

        let RecognitionWithEvidence {
            recognition,
            evidence,
            ..
        } = recognise_with_evidence(&many);
        let apart = recognition.clone();
        let recognition = {
            let order: Vec<usize> = (0..many.faces.len()).collect();
            let copy = many.with_faces_in_order(&order).unwrap();
            owners().recognition(&one, copy, recognition)
        };
        let document = crate::recognition::document(&recognition, count);
        let input = crate::dimensioning::Input::from_recognition_with(
            &many,
            &apart,
            vec![],
            Default::default(),
        );
        let input = input.ok().map(|input| {
            let mut value = json_of(input);
            owners().put_back_in(&mut value);
            value
        });
        let theirs = json!({
            "plan": input.clone().map(|i| plan(&serde_json::from_value(i).unwrap())),
            "input": input,
            "evidence": evidence.ok().map(|e| owners().evidence(&one, e)),
            "output": RecognitionOutput::new(recognition, document),
        });
        let mut found = Vec::new();
        for (key, value) in theirs.as_object().unwrap() {
            differences(&ours[key], value, key, &mut found);
        }
        // Marks of a mesh, on every other face: each region has its face's.
        let marks: Vec<bool> = (0..count).map(|f| f % 2 == 0).collect();
        let status = |found: &crate::correspondence::Recognition, faces: usize| -> Vec<Value> {
            let document = crate::recognition::document(found, faces);
            assert!(document.mesh_estimated);
            let records = document.records.into_iter();
            records.map(|r| json!([r.id, r.evidence_status])).collect()
        };
        let mut marked = crate::correspondence::recognise(&one);
        marked.estimated_faces.clone_from(&marks);
        let mut separate = apart.clone();
        separate.estimated_faces = (0..many.faces.len())
            .map(|f| marks[owners().of(f)])
            .collect();
        let (a, b) = (status(&marked, count), status(&separate, many.faces.len()));
        estimated += a.iter().filter(|r| r[1] == "estimated_from_mesh").count();
        differences(&json!(a), &json!(b), "marks", &mut found);
        for (key, a, b) in beside(&one, (&many, &apart), &owners()) {
            differences(&a, &b, key, &mut found);
        }
        let prints: crate::correspondence::Fingerprints =
            serde_json::from_value(ours["output"]["fingerprints"].clone()).unwrap();
        // The regions' own numbers, of which this is the only place: with them the prints are those
        // of separate faces again.
        let mut named = ours.clone();
        named["output"]["fingerprints"]["regions"].take();
        let rebuilt = json_of(prints.apart().unwrap().unwrap());
        let separate = json_of(&apart.fingerprints);
        differences(&rebuilt, &separate, "apart", &mut found);
        let last = last_face("", &named);
        if last >= count {
            found.push(format!("a face {last} of {count}"));
        }
        let own = correspond(&prints, &prints).unwrap();
        if own.faces.len() != count || own.faces.iter().any(|e| e.new.is_none_or(|f| f >= count)) {
            found.push("does not correspond to itself".into());
        }
        if !found.is_empty() {
            wrong.push(format!(
                "{name}: {} {:?}",
                found.len(),
                &found[..found.len().min(4)]
            ));
        }
    }
    println!(
        "{pairs} pairs, {unclear} not cut; families not seen: {:?}",
        unseen(&seen)
    );
    assert!(wrong.is_empty(), "{} of {pairs}: {wrong:#?}", wrong.len());
    assert!(pairs > 90 && estimated > 90, "{pairs}, {estimated}");
    assert_eq!(unseen(&seen), UNSEEN_JOINED);
}
