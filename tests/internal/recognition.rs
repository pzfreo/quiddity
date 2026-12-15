//! The versioned recognition document (`quiddity::recognition`, review finding M5): every
//! `Features` family has its record type, records are in `Features`' family order with
//! ascending faces within the part, and the document round-trips through JSON and is the same
//! from run to run.
//!
//! The document is the default recognition: the part recognised in its own frame and reported
//! in the file's coordinates (review M8). Over the corpus it must not depend on the part's
//! placement; see [`document_problems`].

use super::common;
use super::slices;
#[path = "../support/published_geometry.rs"]
mod published_geometry;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use quiddity::correspondence::{self, Recognition};
use quiddity::features::section_recess_family::recognise_section_recesses;
use quiddity::features::{self, reconcile};
use quiddity::framed_records::{self, Rigid, map_features};
use quiddity::frames::{self, PartFrame, RecordFrame};
use quiddity::kernel::step::{IDENTITY, Placement, read_step_file_placed};
use quiddity::published_records::PublishedFeatures;
use quiddity::recognition::{
    self, DISCOVERY_REFUSAL_TYPES, RECORD_TYPES, RecognitionDocument, Record, record_types,
};
use quiddity::serve;
use serde_json::Value;

fn fixture(name: &str) -> PathBuf {
    common::fixtures().join(name)
}

/// The default recognition of the STEP file at *path* under *placement*, with its document.
fn default(path: &Path, placement: &Placement) -> (Recognition, RecognitionDocument) {
    let (part, recognition, _) = serve::recognise_step(&path.to_string_lossy(), placement).unwrap();
    let document = recognition::document(&recognition, part.faces.len());
    (recognition, document)
}

/// The document of the STEP file at *path*.
fn document(path: &Path) -> RecognitionDocument {
    default(path, &IDENTITY).1
}

#[test]
fn every_family_has_a_record_type() {
    let part = quiddity::read_step_file(&fixture("filleted_plate_with_holes.step")).unwrap();
    let mut found = features::recognise(&part);
    // This registry test needs an actual positive for the optional sibling. Keep the
    // legacy fixture's families, and exercise the new typed field with independently
    // generated geometry instead of filtering it out of the exact order assertion.
    let internal = features::recognise(&super::internal_bevels::pocket(2., 2., 0.));
    assert_eq!(internal.internal_bevels.len(), 1);
    found.internal_bevels = internal.internal_bevels;
    assert_eq!(
        record_types("internal_bevels"),
        Some(&["InternalBevel"][..])
    );
    let (cut, _, _) = super::prismatic_through_cuts::control(6, false);
    let cuts = features::recognise(&cut).prismatic_through_cuts;
    assert_eq!(cuts.len(), 1);
    found.prismatic_through_cuts = cuts;
    let keys: Vec<String> = PublishedFeatures::from(found)
        .families()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    let missing: Vec<String> = keys
        .iter()
        .filter(|key| record_types(key).is_none())
        .map(|key| {
            format!(
                "family {key} has no record type: add (\"{key}\", &[\"<record type>\"]) \
                 to RECORD_TYPES in src/recognition.rs, at its place in Features' order (one \
                 class per variant for an untagged family, picked in record_type)"
            )
        })
        .collect();
    assert!(missing.is_empty(), "{}", missing.join("\n"));
    let table: Vec<&str> = RECORD_TYPES
        .iter()
        .map(|(f, _)| *f)
        .filter(|f| {
            ![
                "cylindrical_profiles", // Optional residual family, for #127.
                "turned_bodies",        // Optional whole-solid classification, for #123.
                "modelled_threads",
                "helical_springs",
                "annular_grooves",
                "face_grooves",  // Optional intrinsic face-recess family, for #123.
                "round_grooves", // Optional round-bottomed groove family, for #307.
                "tapers",        // Optional turned-profile families, for #307.
                "v_grooves",
                "v_channels",
                "semicircular_blind_slots",
                "rectangular_through_notches",
                "local_steps",
                "polygonal_oblique_through_steps",
            ]
            .contains(f)
        })
        .collect();
    assert_eq!(
        table, keys,
        "RECORD_TYPES must list exactly Features' families, in its order"
    );
}

/// Strip comments, string/char literal contents, and `#[cfg(test)]` items from Rust source so a
/// static check sees only production tokens.
fn strip_non_production_rust(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut cleaned = String::with_capacity(src.len());
    let mut i = 0;
    while i < bytes.len() {
        // Line comment.
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment.
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        cleaned.push('\n');
                    }
                    i += 1;
                }
            }
            cleaned.push(' ');
            continue;
        }
        // Raw string literal: r"..." or r#"..."# (optionally preceded by b).
        if bytes[i] == b'r'
            && (i == 0
                || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')
                || (bytes[i - 1] == b'b'
                    && (i == 1 || !(bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_'))))
        {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] == b'#' {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'"' {
                let hashes = j - (i + 1);
                i = j + 1;
                while i < bytes.len() {
                    if bytes[i] == b'"'
                        && i + 1 + hashes <= bytes.len()
                        && bytes[i + 1..i + 1 + hashes].iter().all(|&b| b == b'#')
                    {
                        i += 1 + hashes;
                        break;
                    }
                    if bytes[i] == b'\n' {
                        cleaned.push('\n');
                    }
                    i += 1;
                }
                cleaned.push_str("\"\"");
                continue;
            }
        }
        // Normal string literal.
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    cleaned.push('\n');
                }
                i += 1;
            }
            cleaned.push_str("\"\"");
            continue;
        }
        // Char literal (distinguished from lifetimes like `'static`).
        if bytes[i] == b'\'' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                i += 2;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'\'' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                cleaned.push_str("''");
                continue;
            }
            if i + 2 < bytes.len() && bytes[i + 2] == b'\'' {
                i += 3;
                cleaned.push_str("''");
                continue;
            }
        }
        cleaned.push(src[i..].chars().next().unwrap());
        i += src[i..].chars().next().unwrap().len_utf8();
    }
    // Remove every `#[cfg(test)]` item.
    let mut out = String::with_capacity(cleaned.len());
    let cb = cleaned.as_bytes();
    let mut pos = 0;
    while pos < cb.len() {
        if cb[pos] == b'#' {
            let mut j = pos + 1;
            let skip_ws = |k: &mut usize| {
                while *k < cb.len() && cb[*k].is_ascii_whitespace() {
                    *k += 1;
                }
            };
            let expect = |k: &mut usize, lit: &[u8]| -> bool {
                skip_ws(k);
                if cb[*k..].starts_with(lit) {
                    *k += lit.len();
                    true
                } else {
                    false
                }
            };
            if expect(&mut j, b"[")
                && expect(&mut j, b"cfg")
                && expect(&mut j, b"(")
                && expect(&mut j, b"test")
                && expect(&mut j, b")")
                && expect(&mut j, b"]")
            {
                // Skip stacked attributes and the guarded statement/item.
                let mut bracket_depth = 0usize;
                while j < cb.len() {
                    match cb[j] {
                        b'[' => {
                            bracket_depth += 1;
                            j += 1;
                        }
                        b']' => {
                            bracket_depth = bracket_depth.saturating_sub(1);
                            j += 1;
                        }
                        b';' if bracket_depth == 0 => {
                            j += 1;
                            break;
                        }
                        b'{' if bracket_depth == 0 => {
                            let mut brace_depth = 1usize;
                            j += 1;
                            while j < cb.len() && brace_depth > 0 {
                                match cb[j] {
                                    b'{' => brace_depth += 1,
                                    b'}' => brace_depth -= 1,
                                    _ => {}
                                }
                                j += 1;
                            }
                            break;
                        }
                        _ => j += 1,
                    }
                }
                pos = j;
                continue;
            }
        }
        let ch = cleaned[pos..].chars().next().unwrap();
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Whether one production occurrence of `discovery_refusals` at `code[start..end]` cannot insert
/// an untyped family key into `Features::discovery_refusals`.
fn is_allowed_discovery_refusals_use(code: &str, start: usize, end: usize) -> bool {
    let before = code[..start].trim_end();
    let after = code[end..].trim_start();
    // Struct field declaration.
    if before.ends_with("pub") && after.starts_with(": BTreeMap<") {
        return true;
    }
    // Empty local map initialization.
    if before.ends_with("let mut") && after.starts_with("= BTreeMap::new();") {
        return true;
    }
    // Typed insertion via `discovery::record_refusals(&mut ...discovery_refusals, ...)`.
    if after.starts_with(',')
        && let Some(open) = before.rfind('(')
        && before[..open].trim_end().ends_with("record_refusals")
        && let Some(arg) = before[open + 1..].trim().strip_prefix("&mut")
        && arg
            .trim()
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return true;
    }
    // Read-only / removal method calls (none of these can insert a key).
    if let Some(rest) = after.strip_prefix('.') {
        let method: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if matches!(
            method.as_str(),
            "iter"
                | "values"
                | "keys"
                | "get"
                | "contains_key"
                | "is_empty"
                | "len"
                | "remove"
                | "clear"
                | "retain"
        ) {
            return true;
        }
    }
    // Struct field shorthand or destructuring pattern binding (moves an existing map).
    if (after.starts_with(',') || after.starts_with('}'))
        && (before.ends_with('{') || before.ends_with(','))
    {
        return true;
    }
    false
}

#[test]
fn discovery_refusal_types_cover_every_published_family() {
    use quiddity::features::discovery::DiscoveryRefusalFamily;

    // 1. Every production write to `discovery_refusals` in `src/` must go through
    //    `discovery::record_refusals`, which requires a `DiscoveryRefusalFamily` variant.
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    assert!(!files.is_empty());
    let mut raw_writes = Vec::new();
    let ident = "discovery_refusals";
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        let code = strip_non_production_rust(&text);
        let bytes = code.as_bytes();
        let mut offset = 0;
        while let Some(rel) = code[offset..].find(ident) {
            let start = offset + rel;
            let end = start + ident.len();
            let left_ok = start == 0
                || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
            let right_ok =
                end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
            if left_ok && right_ok && !is_allowed_discovery_refusals_use(&code, start, end) {
                let lo = start.saturating_sub(40);
                let hi = (end + 40).min(code.len());
                raw_writes.push(format!(
                    "{}: `{}`",
                    path.display(),
                    code[lo..hi].replace('\n', " ")
                ));
            }
            offset = end;
        }
    }
    assert!(
        raw_writes.is_empty(),
        "production code must insert into Features::discovery_refusals via \
         discovery::record_refusals and DiscoveryRefusalFamily:\n{}",
        raw_writes.join("\n")
    );

    // 2. `DISCOVERY_REFUSAL_TYPES` must list every `DiscoveryRefusalFamily` (and no others),
    //    with no duplicate entries in either list.
    let published: BTreeSet<&str> = DiscoveryRefusalFamily::ALL
        .iter()
        .map(|f| f.as_str())
        .collect();
    assert_eq!(
        published.len(),
        DiscoveryRefusalFamily::ALL.len(),
        "duplicate family name in DiscoveryRefusalFamily"
    );
    let mut refusal_families = BTreeSet::new();
    for &(family, _) in DISCOVERY_REFUSAL_TYPES {
        assert!(
            refusal_families.insert(family),
            "duplicate family {family} in DISCOVERY_REFUSAL_TYPES"
        );
    }
    let missing: Vec<&str> = published.difference(&refusal_families).copied().collect();
    let extra: Vec<&str> = refusal_families.difference(&published).copied().collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "DISCOVERY_REFUSAL_TYPES must match every family published via \
         Features::discovery_refusals (missing: {missing:?}, extra: {extra:?})"
    );

    // 3. No family may appear in both `RECORD_TYPES` and `DISCOVERY_REFUSAL_TYPES`, and
    //    `record_types(family)` must answer for every family in both lists.
    let mut ordinary_families = BTreeSet::new();
    for &(family, types) in RECORD_TYPES {
        assert!(
            ordinary_families.insert(family),
            "duplicate family {family} in RECORD_TYPES"
        );
        assert!(
            !types.is_empty(),
            "RECORD_TYPES entry for {family} is empty"
        );
        assert_eq!(
            record_types(family),
            Some(types),
            "record_types({family:?}) did not match RECORD_TYPES"
        );
    }
    let overlap: Vec<&str> = ordinary_families
        .intersection(&refusal_families)
        .copied()
        .collect();
    assert!(
        overlap.is_empty(),
        "families listed in both RECORD_TYPES and DISCOVERY_REFUSAL_TYPES: {overlap:?}"
    );
    let empty = features::Features::default();
    for &(family, types) in DISCOVERY_REFUSAL_TYPES {
        assert!(
            !types.is_empty(),
            "DISCOVERY_REFUSAL_TYPES entry for {family} is empty"
        );
        assert_eq!(
            record_types(family),
            Some(types),
            "record_types({family:?}) did not match DISCOVERY_REFUSAL_TYPES"
        );
        assert_eq!(
            recognition::record_type(&empty, family, 0),
            types[0],
            "record_type did not resolve discovery-refusal family {family}"
        );
        for &ty in types {
            let record = Record::new(
                format!("{family}/0"),
                family.to_owned(),
                ty.to_owned(),
                vec![0],
                serde_json::Map::new(),
            );
            assert!(
                record.is_refusal(),
                "{family} record type {ty} is not recognised by Record::is_refusal()"
            );
        }
    }
}

#[test]
fn records_are_ordered_typed_and_on_the_parts_faces() {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(common::fixtures())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "step"))
        .collect();
    paths.sort();
    let problems: Vec<String> = common::parallel::map(&paths, |path| {
        let mut out = Vec::new();
        let name = path.file_name().unwrap().to_string_lossy();
        if let Ok((part, recognition, _)) =
            serve::recognise_step(&path.to_string_lossy(), &IDENTITY)
        {
            let doc = recognition::document(&recognition, part.faces.len());
            check(&name, &doc, part.faces.len(), &mut out);
            check_labels(&name, &doc, &mut out);
        }
        out
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// What is wrong with *doc*, the document of a part of *face_count* faces.
fn check(name: &str, doc: &RecognitionDocument, face_count: usize, out: &mut Vec<String>) {
    // Schema 5 makes complete face accounting mandatory for every new document.
    let version = recognition::SCHEMA_VERSION;
    if doc.schema_version != version || doc.face_count != face_count {
        out.push(format!("{name}: version or face count wrong"));
    }
    // Discovery refusals follow every ordinary family, by family name.
    let rank = |family: &str| {
        RECORD_TYPES
            .iter()
            .position(|(f, _)| *f == family)
            .map(|position| (position, String::new()))
            .or_else(|| record_types(family).map(|_| (RECORD_TYPES.len(), family.to_owned())))
    };
    let mut last = ((0, String::new()), 0);
    for r in &doc.records {
        let Some(family) = rank(&r.family) else {
            out.push(format!("{name}: {} is in no family", r.id));
            continue;
        };
        let n: usize = r.id.rsplit('/').next().unwrap().parse().unwrap();
        if r.id != format!("{}/{n}", r.family) || (family.clone(), n) < last {
            out.push(format!("{name}: {} is out of order", r.id));
        }
        last = (family, n + 1);
        if !record_types(&r.family)
            .unwrap()
            .contains(&r.record_type.as_str())
        {
            out.push(format!("{name}: {} is a {}", r.id, r.record_type));
        }
        if r.faces.is_empty()
            || !r.faces.windows(2).all(|w| w[0] < w[1])
            || r.faces.last().is_some_and(|&f| f >= face_count)
        {
            out.push(format!("{name}: {} has faces {:?}", r.id, r.faces));
        }
    }
}

#[test]
fn the_document_round_trips_and_is_deterministic() {
    for (name, types) in [
        (
            "filleted_plate_with_holes.step",
            &["Fillet", "HoleRecord"][..],
        ),
        (
            "golden_bolt_circle_and_rectangular_grid.step",
            &["BoltCircle", "RectGrid"][..],
        ),
        ("golden_gusset_rib_patterns.step", &["GussetRib"][..]),
    ] {
        let path = fixture(name);
        let doc = document(&path);
        for t in types {
            assert!(
                doc.records.iter().any(|r| r.record_type == *t),
                "{name}: no {t}"
            );
        }
        let text = serde_json::to_string_pretty(&doc).unwrap();
        let back: RecognitionDocument = serde_json::from_str(&text).unwrap();
        assert_eq!(back, doc, "{name}: the document does not round-trip");
        let again = serde_json::to_string_pretty(&document(&path)).unwrap();
        assert_eq!(again, text, "{name}: two runs differ");
    }
}

/// A part whose frame is the file's axes up to order and sign is reported wholly in file
/// coordinates; one turned 37° off them (`nonprincipal_37.step`, an orthogonal-gauge box) keeps
/// its axis letters in the frame, labelled, while its points and directions are the file's.
#[test]
fn fields_without_a_file_axis_publish_vectors() {
    let (_, aligned) = default(&fixture("filleted_plate_with_holes.step"), &IDENTITY);
    assert!(matches!(aligned.frame, RecordFrame::Inferred(_)));
    assert!(
        aligned
            .records
            .iter()
            .filter(|r| r.family == "fillets")
            .all(|r| r.parameters["axis"].is_string())
    );
    let (recognition, turned) = default(&fixture("nonprincipal_37.step"), &IDENTITY);
    let RecordFrame::Inferred(frame) = turned.frame else {
        panic!("no frame: {:?}", turned.frame);
    };
    let fillets: Vec<_> = turned
        .records
        .iter()
        .filter(|r| r.family == "fillets")
        .collect();
    assert!(!fillets.is_empty());
    for r in &fillets {
        assert!(r.parameters["axis"].is_array(), "{}", r.id);
    }
    // A blend along a fillet runs along the fillet's frame axis, in file coordinates.
    // Reconciliation rejects each blend for its fillet, so they are the working part's
    // candidates, carried into the file's coordinates as the default carries its records.
    let axis: [f64; 3] = serde_json::from_value(fillets[0].parameters["axis"].clone()).unwrap();
    let path = fixture("nonprincipal_37.step");
    let read = |p: &Placement| read_step_file_placed(&path, p);
    let part = read(&IDENTITY).unwrap();
    let working = frames::working_part(&read, &IDENTITY, &part, &frame).unwrap();
    let physical = features::inventory(&working).unwrap().physical;
    assert!(recognition.features.blends.is_empty());
    let blends = framed_records::to_file(physical, &frame, &working)
        .features
        .blends
        .clone();
    assert!(blends.iter().any(|b| match &b.path {
        quiddity::BlendPath::Straight(s) =>
            (0..3).all(|i| (s.direction[i].abs() - axis[i].abs()).abs() < 1e-6),
        _ => false,
    }));
    // The fingerprints read the letter as that frame axis.
    let print = recognition
        .fingerprints
        .features
        .iter()
        .find(|f| f.id == fillets[0].id)
        .unwrap();
    assert_eq!(print.axis, Some(axis));
}

/// What is wrong with the frame and labels of *doc*: a label only where a frame was inferred,
/// and each naming a parameter the record has.
fn check_labels(name: &str, doc: &RecognitionDocument, out: &mut Vec<String>) {
    fn scan(v: &Value, path: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(fields) => {
                for (key, value) in fields {
                    if key == "local" {
                        out.push(format!("{path}: published local key"));
                    }
                    scan(value, &format!("{path}.{key}"), out);
                }
            }
            Value::Array(items) => {
                for value in items {
                    scan(value, path, out);
                }
            }
            _ => {}
        }
    }
    scan(&serde_json::to_value(doc).unwrap(), name, out);
}

/// The motions of `tests/invariance.rs`: a non-round translation and right-angle rotations with
/// exact ±1/0 entries (so the placement adds no round-off).
const T: [f64; 3] = [123.456, -78.9, 41.3];
type Motion = (&'static str, [[f64; 3]; 3], [f64; 3]);

const MOTIONS: [Motion; 6] = [
    (
        "translate",
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        T,
    ),
    (
        "rot_z90",
        [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        [0.0; 3],
    ),
    (
        "rot_x90",
        [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        [0.0; 3],
    ),
    (
        "rot_y180",
        [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
        [0.0; 3],
    ),
    (
        "cycle_xyz",
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [0.0; 3],
    ),
    (
        "rot_zx_moved",
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        T,
    ),
];

/// Review M8's generic rotation, as `tests/invariance.rs`'s `generic_framed`: 37° about
/// (1, 2, 3), then the translation `T`.
const GENERIC: &str = "generic_framed";

/// The rotation by *degrees* about *axis* (Rodrigues), then *translation*.
fn rotation(axis: [f64; 3], degrees: f64, translation: [f64; 3]) -> Placement {
    let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let [x, y, z] = axis.map(|c| c / n);
    let (s, c) = degrees.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        [
            t * x * x + c,
            t * x * y - s * z,
            t * x * z + s * y,
            translation[0],
        ],
        [
            t * x * y + s * z,
            t * y * y + c,
            t * y * z - s * x,
            translation[1],
        ],
        [
            t * x * z - s * y,
            t * y * z + s * x,
            t * z * z + c,
            translation[2],
        ],
    ]
}

/// A record as compared: its family, faces, parameters (as some mapping left them) and the
/// paths left in the frame.
struct Compared {
    family: String,
    faces: Vec<usize>,
    parameters: Value,
}

/// *doc*'s records with the parameters *features* gives them (the document's records carried
/// through some motion), reconstructed using their published measuring bases.
fn compared(doc: &RecognitionDocument, features: &PublishedFeatures) -> Vec<Compared> {
    let by_family: BTreeMap<String, Vec<Value>> = features.families().into_iter().collect();
    doc.records
        .iter()
        .map(|r| {
            let n: usize = r.id.rsplit('/').next().unwrap().parse().unwrap();
            Compared {
                family: r.family.clone(),
                faces: r.faces.clone(),
                parameters: {
                    let mut record = by_family[&r.family][n].clone();
                    if r.family == "paired_ramp_steps"
                        && !record["half_widths"].is_null()
                        && record.get("width_axis").is_none()
                    {
                        record["width_axis"] =
                            serde_json::json!(features.paired_ramp_steps[n].half_width_axis);
                    }
                    // A free frame gauge can reorder legacy fillet records. Resolve
                    // the new indices to their actual face sets in both documents.
                    if matches!(r.family.as_str(), "fillets" | "fillet_chains" | "fillet_groups") {
                        for (key, family) in [("chains", "fillet_chains"), ("fillets", "fillets")] {
                            if let Some(indices) = record.get_mut(key) {
                                let mut faces: Vec<Vec<usize>> = indices.as_array().unwrap().iter()
                                    .map(|i| {
                                        serde_json::from_value(by_family[family][i.as_u64().unwrap() as usize]["faces"].clone()).unwrap()
                                    }).collect();
                                faces.sort_unstable();
                                *indices = serde_json::json!(faces);
                            }
                        }
                    }
                    published_geometry::canonical(&record, &r.family)
                },
            }
        })
        .collect()
}

/// Numbers agree within one part in a million (of the larger, or of 1), as the parity tests
/// compare; a number that differs by no more than [`GRID`] is round-off at a published grid,
/// counted in *grid*. Anything else must be equal.
fn agree(a: &Value, b: &Value, grid: &mut usize) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            let d = (x - y).abs();
            if d <= 1e-6 * x.abs().max(y.abs()).max(1.0) {
                true
            } else if d <= GRID {
                *grid += 1;
                true
            } else {
                false
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| agree(p, q, grid))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| agree(v, w, grid)))
        }
        _ => a == b,
    }
}

/// The circular arc endpoints and a polygon's cyclic start/walk are representation choices.
/// Compare every coordinate and all other fields under the existing numerical policy.
fn agree_record(family: &str, a: &Value, b: &Value, grid: &mut usize) -> bool {
    let field = match family {
        "circular_blind_steps" => "section",
        "oblique_through_steps" => "wall_outline",
        "polygonal_oblique_through_steps" => "floor_outline",
        _ => return agree(a, b, grid),
    };
    let Some(points) = b.get(field).and_then(Value::as_array) else {
        return agree(a, b, grid);
    };
    let mut candidates = Vec::new();
    if family == "circular_blind_steps" && points.len() == 3 {
        candidates.push(points.clone());
        candidates.push(vec![
            points[2].clone(),
            points[1].clone(),
            points[0].clone(),
        ]);
    } else if (family == "oblique_through_steps" && points.len() == 4)
        || (family == "polygonal_oblique_through_steps" && points.len() > 4)
    {
        for reversed in [false, true] {
            let path: Vec<_> = if reversed {
                points.iter().rev().cloned().collect()
            } else {
                points.clone()
            };
            for start in 0..points.len() {
                candidates.push(
                    (0..points.len())
                        .map(|i| path[(start + i) % points.len()].clone())
                        .collect(),
                );
            }
        }
    } else {
        return agree(a, b, grid);
    }
    for points in candidates {
        let mut candidate = b.clone();
        candidate[field] = Value::Array(points);
        for reversed_run in [false, true] {
            if reversed_run {
                if !matches!(
                    family,
                    "oblique_through_steps" | "polygonal_oblique_through_steps"
                ) {
                    break;
                }
                if let Some(run) = candidate.get_mut("run").and_then(Value::as_array_mut) {
                    for component in run {
                        *component = serde_json::json!(-component.as_f64().unwrap());
                    }
                }
            }
            let mut count = *grid;
            if agree(a, &candidate, &mut count) {
                *grid = count;
                return true;
            }
        }
    }
    false
}

/// The leaves of *a* and *b* that do not [`agree`], as `path: a | b`.
fn disagreeing(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                disagreeing(p, q, &format!("{path}[{i}]"), out);
            }
        }
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) => disagreeing(v, w, &format!("{path}.{k}"), out),
                    None => out.push(format!("{path}.{k}: {v} | (none)")),
                }
            }
        }
        _ => {
            if !agree(a, b, &mut 0) {
                out.push(format!("{path}: {a} | {b}"));
            }
        }
    }
}

fn disagreement(a: &Value, b: &Value) -> String {
    let mut out = Vec::new();
    disagreeing(a, b, "", &mut out);
    out.join(", ")
}

/// One step of the coarsest grid a record publishes on (two decimals: a pattern's pitches and
/// angles, a channel's ends), plus round-off: a value rounded in one placement can land one step
/// from the other's.
const GRID: f64 = 0.01 + 1e-9;

/// A family whose records differ: how many, and how.
struct Difference {
    family: String,
    count: usize,
    text: String,
}

/// The families whose records differ between *expected* and *got*, matched by their faces
/// (records on equal faces paired in order), with every published measurement compared geometrically.
fn differences(expected: &[Compared], got: &[Compared], grid: &mut usize) -> Vec<Difference> {
    let mut families: Vec<&str> = expected
        .iter()
        .chain(got)
        .map(|r| r.family.as_str())
        .collect();
    families.dedup();
    families.sort_unstable();
    families.dedup();
    let mut out = Vec::new();
    for family in families {
        let indices = |list: &[Compared]| -> Vec<usize> {
            (0..list.len())
                .filter(|&i| list[i].family == family)
                .collect()
        };
        let (mut left, right) = (indices(expected), indices(got));
        let mut notes = Vec::new();
        let mut unmatched = Vec::new();
        for j in right {
            let Some(k) = left.iter().position(|&i| expected[i].faces == got[j].faces) else {
                unmatched.push(format!("+{:?}", got[j].faces));
                continue;
            };
            let i = left.remove(k);
            let (a, b) = (&expected[i], &got[j]);
            if !agree_record(family, &a.parameters, &b.parameters, grid) {
                notes.push(format!(
                    "{:?}: {}",
                    a.faces,
                    disagreement(&a.parameters, &b.parameters)
                ));
            }
        }
        unmatched.extend(left.iter().map(|&i| format!("-{:?}", expected[i].faces)));
        let count = unmatched.len() + notes.len();
        if count > 0 {
            unmatched.extend(notes);
            out.push(Difference {
                family: family.to_string(),
                count,
                text: unmatched.join("; "),
            });
        }
    }
    out
}

/// *frame* carried by *motion*.
fn moved_frame(frame: &PartFrame, motion: &Rigid) -> PartFrame {
    PartFrame {
        origin: motion.point(frame.origin),
        x: motion.direction(frame.x),
        y: motion.direction(frame.y),
        z: motion.direction(frame.z),
        gauge: frame.gauge,
    }
}

fn frames_agree(a: &PartFrame, b: &PartFrame) -> bool {
    let close = |p: [f64; 3], q: [f64; 3], tol: f64| (0..3).all(|i| (p[i] - q[i]).abs() <= tol);
    let scale = a.origin.iter().fold(1.0f64, |m, c| m.max(c.abs()));
    a.gauge == b.gauge
        && close(a.origin, b.origin, 1e-6 * scale)
        && close(a.x, b.x, 1e-9)
        && close(a.y, b.y, 1e-9)
        && close(a.z, b.z, 1e-9)
}

/// How the default recognition of a part placed by *motion* differs from its unmoved one, once
/// carried back by the motion's inverse.
fn under_motion(
    unmoved: &(Recognition, RecognitionDocument),
    moved: &(Recognition, RecognitionDocument),
    motion: &Rigid,
    grid: &mut usize,
) -> Vec<Difference> {
    let ((r0, d0), (r1, d1)) = (unmoved, moved);
    let back = map_features(r1.features.clone(), &motion.inverse());
    let expected = compared(d0, &r0.features);
    let got = compared(d1, &back.features);
    match (&r0.frame, &r1.frame) {
        (RecordFrame::Inferred(f0), RecordFrame::Inferred(f1)) => {
            // Where the gauge leaves the frame free (a sign, an interchange, a roll about the
            // axis), the moved part's frame can be another representative: its records are then
            // compared all the same, and fields the freedom moves differ.
            let mut found = differences(&expected, &got, grid);
            if !frames_agree(&moved_frame(f0, motion), f1) {
                for d in &mut found {
                    d.text = format!("(frames differ: {:?} gauge) {}", f0.gauge, d.text);
                }
            }
            found
        }
        (RecordFrame::Refused { reason: a }, RecordFrame::Refused { reason: b }) if a == b => {
            differences(&expected, &got, grid)
        }
        (a, b) => vec![Difference {
            family: "frame".into(),
            count: 1,
            text: format!("unmoved {a:?}, moved {b:?}"),
        }],
    }
}

/// `references/framed_document.json`'s entries, keyed by (file, check, family), with the most
/// records each may differ by.
fn known_entries() -> Vec<((String, String, String), usize)> {
    let known = common::load("references/framed_document.json");
    let known = known.as_array().unwrap();
    common::check_verdicts("references/framed_document.json", known);
    known
        .iter()
        .map(|k| {
            let s = |f: &str| k[f].as_str().unwrap().to_string();
            let most = k["max_differing"]
                .as_u64()
                .unwrap_or_else(|| panic!("an entry gives max_differing: {k}"));
            ((s("file"), s("check"), s("family")), most as usize)
        })
        .collect()
}

/// The differences not explained by a listed entry of these *checks*, a listed entry exceeded,
/// and every listed entry of them whose file is *owned* (the slice's, `tests/support/slices.rs`)
/// no longer seen.
fn unexplained(
    checks: &[&str],
    owned: impl Fn(&str) -> bool,
    found: impl Iterator<Item = (String, String, Vec<Difference>)>,
) -> Vec<String> {
    let known: Vec<_> = known_entries()
        .into_iter()
        .filter(|((file, check, _), _)| checks.contains(&check.as_str()) && owned(file))
        .collect();
    let mut problems = Vec::new();
    let mut seen = Vec::new();
    for (file, check, differences) in found {
        for d in differences {
            let key = (file.clone(), check.clone(), d.family.clone());
            match known.iter().find(|k| k.0 == key) {
                Some((_, most)) => {
                    if d.count > *most {
                        problems.push(format!(
                            "{file} {check} {} is listed with at most {most} differing, now {}: {}",
                            d.family, d.count, d.text
                        ));
                    }
                    seen.push(key);
                }
                None => problems.push(format!(
                    "{file} {check} {}: {} differing, {}",
                    d.family, d.count, d.text
                )),
            }
        }
    }
    for (key, most) in &known {
        // Zero is an absence ratchet for a resolved historical discrepancy. Any return is
        // still rejected above; retaining the entry does not permit a difference.
        if *most != 0 && !seen.contains(key) {
            problems.push(format!(
                "{key:?} is listed but no longer differs: remove it"
            ));
        }
    }
    problems
}

/// The motions the default document is read under: `tests/invariance.rs`'s motions (with the
/// axis cycle that file dropped) and the generic rotation.
pub(super) fn document_motions() -> Vec<(&'static str, Placement)> {
    let mut motions: Vec<(&str, Placement)> = MOTIONS
        .iter()
        .map(|(name, r, t)| (*name, [0, 1, 2].map(|i| [r[i][0], r[i][1], r[i][2], t[i]])))
        .collect();
    motions.push((GENERIC, rotation([1.0, 2.0, 3.0], 37.0, T)));
    motions
}

/// *part*'s default recognition (`correspondence::recognise`, which `serve::recognise_step`
/// runs on the part it reads), its published boxes validated, and its document.
pub(super) fn default_document(part: &quiddity::Part) -> (Recognition, RecognitionDocument) {
    let recognition = correspondence::recognise(part);
    super::vector_publication::validate_boxes(
        &serde_json::to_value(&recognition.features).unwrap(),
        part.recognition_part(),
    );
    let document = recognition::document(&recognition, part.faces.len());
    (recognition, document)
}

/// Every corpus part's default document, read unmoved, under [`document_motions`], and carried
/// back by the motion's inverse, must find the same features on the same faces, with every
/// parameter in the file's coordinates agreeing (to one part in a million, or within one step of
/// a two-decimal grid, which is round-off rounded in one placement and not the other). A
/// parameter left in the frame (a letter, a coordinate along a frame axis) is compared in the
/// frame: the moved part's frame must be the unmoved one moved, and the records carried into it
/// must agree. Differences are listed in `tests/fixtures/references/framed_document.json` under
/// the motion's name.
///
/// Checked over slice *k* of *n* of the corpus (`tests/support/slices.rs`) by
/// `tests/invariance.rs`'s motion pass, which reads each part once per placement for this and
/// its own check: `documents[i]` is *files*[i]'s unmoved document and its documents under each
/// of [`document_motions`], `None` where the unmoved part was not read (the corpus test reports
/// read failures). The grid count printed is the slice's.
pub(super) fn document_problems(
    all: &[String],
    k: usize,
    n: usize,
    files: &[String],
    documents: Vec<Option<DocumentReadings>>,
) -> Vec<String> {
    let motions = document_motions();
    let mut grid = 0;
    let mut found: Vec<(String, String, Vec<Difference>)> = Vec::new();
    for (name, readings) in files.iter().zip(documents) {
        let Some((unmoved, moved)) = readings else {
            continue;
        };
        assert_eq!(moved.len(), motions.len());
        for ((motion, placement), moved) in motions.iter().zip(moved) {
            let d = under_motion(
                &unmoved,
                &moved,
                &Rigid::from_placement(placement),
                &mut grid,
            );
            found.push((name.clone(), motion.to_string(), d));
        }
    }
    eprintln!("values agreeing only to the two-decimal grid: {grid}");
    let checks: Vec<&str> = motions.iter().map(|m| m.0).collect();
    let owned = |file: &str| slices::owns(all, k, n, file);
    unexplained(&checks, owned, found.into_iter())
}

/// A part's default document unmoved, and under each of [`document_motions`].
pub(super) type DocumentReadings = (
    (Recognition, RecognitionDocument),
    Vec<(Recognition, RecognitionDocument)>,
);

/// Corpus parts on which reconciliation rejects candidates, between them by every rule that
/// rejects a carried family and that the corpus reaches.
const RECONCILED: [&str; 9] = [
    "cadgenbench/flanged_spool_132.step",
    "cadgenbench_inputs/cgb207.step",
    "mfcadpp/1000.step",
    "mfcadpp/10000.step",
    "mfcadpp/10190.step",
    "mfcadpp/10245.step",
    "mfcadpp_holdout/467.step",
    "nist/nist_ctc_03_asme1_rc.stp",
    "nist/nist_ftc_08_asme1_rc.stp",
];

/// Whether *needle* is *v* or inside it.
fn contains(v: &Value, needle: &Value) -> bool {
    v == needle
        || match v {
            Value::Array(items) => items.iter().any(|x| contains(x, needle)),
            Value::Object(fields) => fields.values().any(|x| contains(x, needle)),
            _ => false,
        }
}

fn sorted(faces: &[usize]) -> Vec<usize> {
    let mut faces = faces.to_vec();
    faces.sort_unstable();
    faces
}

/// The `Features` field of a family a rule reads.
fn family_field(family: reconcile::Family) -> Option<&'static str> {
    match family {
        reconcile::Family::Passages => Some("section_passages"),
        other => Some(
            RECORD_TYPES
                .iter()
                .map(|(f, _)| *f)
                .find(|f| *f == other.value())
                .expect("a carried family"),
        ),
    }
}

/// Each rejected candidate of a carried family: its field, its defining faces (ascending) and
/// how many of the family's candidates have those faces.
fn rejected(inventory: &features::Inventory) -> Vec<(&'static str, Vec<usize>, usize)> {
    inventory
        .dispositions
        .iter()
        .filter(|d| d.outcome == reconcile::Outcome::Rejected)
        .filter_map(|d| {
            let field = family_field(d.candidate.family)?;
            let faces = d.candidate.defining.clone();
            let same = inventory.physical.defining[field]
                .iter()
                .filter(|f| sorted(f) == faces)
                .count();
            Some((field, faces, same))
        })
        .collect()
}

/// A candidate reconciliation rejects is in neither `features::recognise`'s records nor the
/// recognition document: on parts where each rejecting rule the corpus reaches fires, each
/// rejected candidate's defining faces are held by as many fewer records of its family as were
/// rejected with them (by none, unless an accepted candidate has the same faces), in both, and
/// each family has exactly as many fewer records as it had rejected candidates.
#[test]
fn rejected_candidates_are_absent_from_recognition_and_the_document() {
    fn published_family(family: &str) -> &str {
        match family {
            "oriented_slots" => "slots",
            "oriented_chamfers" => "chamfers",
            "oriented_slot_patterns" => "slot_patterns",
            _ => family,
        }
    }
    let Some(dir) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
        return;
    };
    let found = common::parallel::map(&RECONCILED, |file| {
        let part = quiddity::read_step_file(&dir.join(file)).unwrap();
        let inventory = features::inventory(&part).unwrap();
        let rejected = rejected(&inventory);
        let recognition = correspondence::caller_space_recognise(&part);
        let document = recognition::document(&recognition, part.faces.len());
        if *file == "mfcadpp/10000.step" {
            // #89: this inward-facing round used to reach reconciliation as a false
            // convex fillet. Reject it at discovery, retaining its circular-step reading.
            assert_eq!(part.frame_points_outward(10), Some(false));
            assert!(!inventory.physical.defining["fillets"].contains(&vec![10]));
            assert!(
                document
                    .records
                    .iter()
                    .any(|r| { r.family == "circular_blind_steps" && r.faces == vec![9, 10] })
            );
        }
        let reasons: Vec<&str> = inventory
            .dispositions
            .iter()
            .filter(|d| d.outcome == reconcile::Outcome::Rejected)
            .map(|d| d.reason.value())
            .collect();
        let mut problems = Vec::new();
        for (field, faces, same) in &rejected {
            let lost = rejected
                .iter()
                .filter(|(f, g, _)| f == field && g == faces)
                .count();
            let kept = recognition.features.defining[field]
                .iter()
                .filter(|f| sorted(f) == *faces)
                .count();
            let in_document = document
                .records
                .iter()
                .filter(|r| r.family == published_family(field) && r.faces == *faces)
                .count();
            // Another accepted proof in the merged family may have the same faces. Keep
            // the source recogniser's rejection floor, and require the exact published sum.
            let published_expected = recognition
                .features
                .defining
                .iter()
                .filter(|(f, _)| published_family(f) == published_family(field))
                .flat_map(|(_, defining)| defining)
                .filter(|f| sorted(f) == *faces)
                .count();
            if kept != same - lost || in_document != published_expected {
                problems.push(format!(
                    "{file}: rejected {field} {faces:?} is kept {kept} times and in the document \
                     {in_document} times ({same} candidates, {lost} rejected)"
                ));
            }
        }
        let mut expected_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (field, candidates) in &inventory.physical.defining {
            let lost = rejected.iter().filter(|(f, ..)| f == field).count();
            *expected_counts.entry(published_family(field)).or_default() += candidates.len() - lost;
        }
        for (family, expected) in expected_counts {
            // Levels and risers along the frame's x or y (#307 item 10) are read after
            // reconciliation, on faces no source occurrence claims: they carry `height_axis`.
            let records = document
                .records
                .iter()
                .filter(|r| r.family == family)
                .filter(|r| {
                    !matches!(family, "step_levels" | "risers")
                        || r.parameters.get("height_axis").is_none()
                })
                .count();
            if records != expected {
                problems.push(format!(
                    "{file}: published {family} has {records} records, expected the exact {expected} accepted source occurrences"
                ));
            }
        }
        (problems, reasons, rejected.len())
    });
    let mut problems = Vec::new();
    let mut reasons: Vec<&str> = Vec::new();
    for (file, (p, r, n)) in RECONCILED.iter().zip(found) {
        assert!(n > 0, "{file}: reconciliation rejects nothing");
        problems.extend(p);
        reasons.extend(r);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    reasons.sort_unstable();
    reasons.dedup();
    // Every rejecting rule but those only the synthetic scenarios reach
    // (`tests/fixtures/reconcile_scenarios.json`).
    let unreached = [
        // #89 removes the concave false candidates that formerly reached this rule.
        // reconcile::reconcile_scenarios_give_their_decisions still exercises it explicitly.
        "blend.fillet_superseded_by_circular_blind_step",
        // Floor blend chains are exercised by the analytic face-group scenarios;
        // the corpus floor treatments currently enter as fillets, not blend chains.
        "blend.chain_superseded_by_pocket",
        "bore.hole_superseded_by_double_d_bore",
        "recess.pocket_superseded_by_edge_open_circular_pocket",
        "recess.pocket_superseded_by_prismatic",
        "recess.slot_superseded_by_prismatic",
    ];
    let mut want: Vec<&str> = reconcile::ReasonCode::ALL
        .iter()
        .filter(|r| r.spec().0 == reconcile::Outcome::Rejected)
        .map(|r| r.value())
        .filter(|r| !unreached.contains(r))
        .collect();
    want.sort_unstable();
    assert_eq!(reasons, want);
}

/// Patterns are derived from accepted members only (`_derive_patterns`): rejecting a pocket of
/// a pocket pattern, or a hole of a hole pattern, takes it out of every pattern. No corpus part
/// has a pattern with a member reconciliation rejects, so a rejection is added to a real run's
/// decisions.
#[test]
fn a_pattern_never_includes_a_rejected_member() {
    for (name, field, patterns, family, reason, winner) in [
        (
            "golden_blind_pockets_and_pocket_patterns.step",
            "pockets",
            "pocket_patterns",
            reconcile::Family::Pockets,
            reconcile::ReasonCode::PocketSupersededByPassage,
            reconcile::Family::Passages,
        ),
        (
            "golden_bolt_circle_and_rectangular_grid.step",
            "holes",
            "hole_patterns",
            reconcile::Family::Holes,
            reconcile::ReasonCode::HoleSupersededByDoubleDBore,
            reconcile::Family::DoubleDBores,
        ),
    ] {
        let part = quiddity::read_step_file(&fixture(name)).unwrap();
        let mut inventory = features::inventory(&part).unwrap();
        let before = serde_json::to_value(inventory.clone().accepted()).unwrap();
        let members = before[field].as_array().unwrap().clone();
        // The first record that is a pattern's member, and one record.
        let at = members
            .iter()
            .position(|m| contains(&before[patterns], m))
            .unwrap_or_else(|| panic!("{name}: no {field} pattern"));
        let member = members[at].clone();
        assert_eq!(members.iter().filter(|m| **m == member).count(), 1);
        inventory.dispositions.push(reconcile::Disposition {
            candidate: reconcile::Candidate {
                family,
                index: at,
                defining: sorted(&inventory.physical.defining[field][at]),
            },
            outcome: reconcile::Outcome::Rejected,
            reason,
            related: vec![reconcile::Candidate {
                family: winner,
                index: 0,
                defining: Vec::new(),
            }],
        });
        let after = inventory.accepted();
        let json = serde_json::to_value(&after).unwrap();
        assert_eq!(json[field].as_array().unwrap().len(), members.len() - 1);
        assert_eq!(after.defining[field].len(), members.len() - 1);
        assert!(
            !contains(&json[patterns], &member),
            "{name}: a {patterns} record still has the rejected member"
        );
    }
}

/// Caller-space carrying and framed publication on every recorded section-recess part,
/// plus named empty/refusal controls. The corpus document snapshot guards the other parts.
#[test]
fn recognition_carries_section_recesses() {
    let Some(dir) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
        return;
    };
    let files: Vec<&str> = include_str!("../support/section_recess_parts.txt")
        .lines()
        .collect();
    let problems = common::parallel::map(&files, |file| {
        let part = quiddity::read_step_file(&dir.join(file)).unwrap();
        let recognition = correspondence::caller_space_recognise(&part);
        let features = &recognition.features;
        let mut out = Vec::new();
        match recognise_section_recesses(&part) {
            Ok(mut records) => {
                // Internal projections have no global family roster. Require absent
                // references there, then independently derive schema-6 references for
                // the full comparison below; all existing record fields still compare.
                let source_families = [
                    "channels",
                    "edge_open_circular_pockets",
                    "edge_open_prismatic_recesses",
                    "pockets",
                    "prismatic_pockets",
                    "rectangular_blind_slots",
                    "round_bottom_blind_slots",
                    "section_passages",
                ];
                for record in &mut records {
                    assert!(
                        record.source.is_none(),
                        "{file}: internal recess has a source"
                    );
                    let faces: BTreeSet<_> =
                        record.evidence().defining_faces().iter().copied().collect();
                    record.source = source_families.iter().find_map(|&family| {
                        features
                            .defining
                            .get(family)?
                            .iter()
                            .position(|source| {
                                !source.is_empty()
                                    && source.iter().copied().collect::<BTreeSet<_>>() == faces
                            })
                            .map(|index| format!("{family}/{index}"))
                    });
                }
                if features.section_recesses != records || features.section_recess_refusal.is_some()
                {
                    out.push(format!("{file}: recognise's section recesses differ"));
                }
            }
            Err(e) => {
                if features.section_recess_refusal.as_ref() != Some(&e)
                    || !features.section_recesses.is_empty()
                {
                    out.push(format!("{file}: recognise does not carry the refusal {e}"));
                }
            }
        }
        let defining = &features.defining["section_recesses"];
        if defining.len() != features.section_recesses.len() {
            out.push(format!(
                "{file}: not one defining-face list per section recess"
            ));
        }
        for (i, r) in features.section_recesses.iter().enumerate() {
            let id = format!("section_recesses/{i}");
            if defining
                .get(i)
                .is_none_or(|d| d != r.evidence().defining_faces() || d.is_empty())
            {
                out.push(format!(
                    "{file}: {id}'s defining faces are not its record's"
                ));
            }
            let print = recognition
                .fingerprints
                .features
                .iter()
                .find(|f| f.id == id);
            if !print.is_some_and(|f| !f.faces.is_empty() && !f.sizes.is_empty()) {
                out.push(format!(
                    "{file}: {id} has no fingerprint with faces and sizes"
                ));
            }
        }
        let (framed, doc) = default(&dir.join(file), &IDENTITY);
        let printed = framed
            .fingerprints
            .features
            .iter()
            .filter(|f| f.family == "section_recesses" && !f.faces.is_empty())
            .count();
        if printed != framed.features.section_recesses.len() {
            out.push(format!(
                "{file}: the framed section recesses are not all fingerprinted"
            ));
        }
        let published: Vec<_> = doc
            .records
            .iter()
            .filter(|r| r.family == "section_recesses" && r.record_type == "SectionRecess")
            .collect();
        if published.len() != framed.features.section_recesses.len() {
            out.push(format!("{file}: the document loses section recesses"));
        }
        for (i, (record, recess)) in published
            .iter()
            .zip(&framed.features.section_recesses)
            .enumerate()
        {
            let id = format!("section_recesses/{i}");
            if record.id != id
                || record.record_type != "SectionRecess"
                || record.faces != recess.evidence().defining_faces()
                || Value::Object(record.parameters.clone()) != serde_json::to_value(recess).unwrap()
            {
                out.push(format!("{file}: {id} is not published faithfully"));
            }
        }
        let refusals: Vec<_> = doc
            .records
            .iter()
            .filter(|r| r.family == "section_recesses" && r.record_type == "SectionRecessRefusal")
            .collect();
        if refusals.len() != framed.features.section_recess_refusals.len() {
            out.push(format!(
                "{file}: the document loses section recess refusals"
            ));
        }
        for (i, (record, refusal)) in refusals
            .iter()
            .zip(&framed.features.section_recess_refusals)
            .enumerate()
        {
            let id = format!(
                "section_recesses/{}",
                framed.features.section_recesses.len() + i
            );
            if record.id != id
                || record.faces != refusal.evidence().defining_faces()
                || Value::Object(record.parameters.clone())
                    != serde_json::to_value(refusal).unwrap()
            {
                out.push(format!("{file}: {id} refusal is not published faithfully"));
            }
        }
        out
    });
    let problems: Vec<String> = problems.into_iter().flatten().collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A sampling refusal retains the cavity's source anatomy and volume estimate in the public
/// document, without turning an unproved widening into a fingerprinted feature.
#[test]
fn a_void_without_a_proved_throat_retains_its_measurements() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = quiddity::read_step_file(&dir.join("mfcadpp_regressions/11512.step")).unwrap();
    let rec = correspondence::caller_space_recognise(&part);
    let refused = rec
        .features
        .interior_void_refusals
        .iter()
        .find(|r| r.candidate.void_faces == [33, 34])
        .expect("retained bounded-air candidate");
    assert_eq!(refused.reason, "widening_behind_throat_unproved");
    assert!(refused.candidate.estimated_volume > 0.0);
    assert!(refused.candidate.enclosed_samples > 0);
    assert!(!refused.candidate.openings.is_empty());
    let doc = recognition::document(&rec, part.faces.len());
    let record = doc
        .records
        .iter()
        .find(|r| r.record_type == "InteriorVoidRefusal" && r.faces == [33, 34])
        .unwrap();
    assert_eq!(
        record.evidence_status,
        quiddity::features::evidence::EvidenceStatus::Unproved
    );
    assert_eq!(
        serde_json::json!(record.parameters),
        serde_json::to_value(refused).unwrap()
    );
    assert!(!rec.fingerprints.features.iter().any(|f| f.id == record.id));
    assert_eq!(doc.schema_version, recognition::SCHEMA_VERSION);
    // A refusal explains a candidate that was not published; it is not an unproved feature.
    assert!(record.is_refusal());
    let path = dir.join("mfcadpp_regressions/11512.step");
    let (output, warnings) = serve::recognise_file(path.to_str().unwrap()).unwrap();
    let refusals: Vec<_> = output
        .document
        .records
        .iter()
        .filter(|r| r.record_type == "InteriorVoidRefusal")
        .map(|r| r.id.clone())
        .collect();
    assert!(!refusals.is_empty());
    assert!(
        warnings
            .iter()
            .all(|w| refusals.iter().all(|id| !w.contains(&format!("\"{id}\"")))),
        "{warnings:?}"
    );
}

/// Issue #76: on NIST CTC-04 each R5 pocket corner's 5x45° rim chamfer turns the corner on a
/// quarter-cone (or a narrower patch) that meets the corner-radius cylinder. Neither runs round
/// its axis, so it is no countersink; the corner faces stay accounted for. True countersinks,
/// whole cones over a bore, are kept.
#[test]
fn pocket_rim_chamfer_corners_are_not_countersinks() {
    use quiddity::kernel::geom::Surface;
    use quiddity::recognition::FaceAccounting;
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let path = dir.join("nist/nist_ctc_04_asme1_rd.stp");
    let part = quiddity::read_step_file(&path).unwrap();
    // The twelve corner cones: apex 10 above the pocket rim at each R5 corner.
    let xs = [
        -149.0, -128.4137, -104.5863, -84.0, 84.0, 104.5863, 128.4137, 149.0,
    ];
    let ys = [278.0, 337.1768, 398.0];
    let corners: Vec<usize> = (0..part.faces.len())
        .filter(|&f| {
            matches!(part.faces[f].surface, Surface::Cone { .. })
                && part.faces[f].surface.cone_apex().is_some_and(|a| {
                    (a[2] + 30.0).abs() < 1e-3
                        && xs.iter().any(|x| (a[0] - x).abs() < 1e-3)
                        && ys.iter().any(|y| (a[1] - y).abs() < 1e-3)
                })
        })
        .collect();
    assert_eq!(corners.len(), 12, "{corners:?}");
    let doc = document(&path);
    let count = |family: &str| doc.records.iter().filter(|r| r.family == family).count();
    assert_eq!(count("countersinks"), 0);
    // The straight runs of the rim chamfer are still recognised either side of each corner.
    // Schema 6 publishes the eight plain and four oriented proofs together.
    assert_eq!(count("chamfers"), 12);
    assert_eq!(count("oriented_chamfers"), 0);
    let accounting = doc.face_accounting.as_ref().unwrap();
    for &f in &corners {
        // No record spans the rim round its corners, so these faces are left for review.
        assert_eq!(accounting[f], FaceAccounting::Unexplained, "face {f}");
    }
    // Control: whole cones seated on bores remain countersinks.
    let seated = document(&fixture("parts/83644e6c09150015.step.gz"));
    assert_eq!(
        seated
            .records
            .iter()
            .filter(|r| r.family == "countersinks")
            .count(),
        3
    );
}

/// Issue #76's sweep rule keeps a seat that a neighbouring cut has trimmed. Fixture (build123d):
/// a 40x30x10 plate with a countersunk through hole (drill r 3, seat r 6, 90°) at its centre,
/// crossed by a 3 wide, 5 deep slot that splits the seat into two faces of about 151° each.
/// Together they run about 302° round the axis, over the 270° the rule asks.
#[test]
fn a_seat_split_by_a_slot_stays_a_countersink() {
    use quiddity::kernel::geom::Surface;
    use quiddity::recognition::FaceAccounting;
    let path = fixture("countersink_split_by_slot.step");
    let part = quiddity::read_step_file(&path).unwrap();
    let cones: Vec<usize> = (0..part.faces.len())
        .filter(|&f| matches!(part.faces[f].surface, Surface::Cone { .. }))
        .collect();
    assert_eq!(cones.len(), 2, "{cones:?}");
    let doc = document(&path);
    let accounting = doc.face_accounting.as_ref().unwrap();
    for &f in &cones {
        let FaceAccounting::Feature { record_ids } = &accounting[f] else {
            panic!("face {f}: {:?}", accounting[f]);
        };
        assert!(
            record_ids.iter().all(|id| id.starts_with("countersinks/")),
            "face {f}: {record_ids:?}"
        );
    }
}

/// For #120, all sixteen tangent convex R1 rounds are fillets in caller and inferred
/// coordinates, including runs oblique to the query axes. Cross-drilled through
/// holes must also survive when the chamber sampler refuses its old coarse-grid claim.
#[test]
fn changed_query_axes_retain_physical_rounds_and_bores() {
    use quiddity::kernel::geom::{self, Surface};
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    let part = quiddity::read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    let framed = correspondence::recognise(&part);
    let caller = correspondence::caller_space_recognise(&part);
    for face in [
        177, 182, 205, 210, 233, 238, 261, 266, 191, 196, 219, 224, 247, 252, 296, 301,
    ] {
        let Surface::Cylinder { frame, radius } = part.faces[face].surface else {
            panic!("{face}")
        };
        assert_eq!(radius, 1.);
        assert_eq!(part.frame_points_outward(face), Some(true), "{face}");
        let planes: Vec<_> = part
            .neighbours(face)
            .into_iter()
            .filter_map(|f| {
                let Surface::Plane { frame: plane } = part.faces[f].surface else {
                    return None;
                };
                Some(plane)
            })
            .collect();
        assert_eq!(planes.len(), 2, "{face}");
        assert!(geom::dot(planes[0].z, planes[1].z).abs() < 1e-9, "{face}");
        for plane in planes {
            assert!(geom::dot(plane.z, frame.z).abs() < 1e-9, "{face}");
            assert!(
                (geom::dot(geom::sub(frame.origin, plane.origin), plane.z).abs() - radius).abs()
                    < 1e-6,
                "{face}"
            );
        }
        for reading in [&framed, &caller] {
            assert!(!reading.features.defining["blends"].contains(&vec![face]));
            let index = reading.features.defining["fillets"]
                .iter()
                .position(|f| *f == vec![face])
                .unwrap();
            let fillet = &reading.features.fillets[index];
            assert_eq!(fillet.radius, radius);
            assert_eq!(fillet.side, "convex");
            assert!(!fillet.turned);
            let direction = match fillet.axis {
                quiddity::FilletAxis::Direction(direction) => direction,
                quiddity::FilletAxis::Principal(axis) => {
                    let mut direction = [0.; 3];
                    direction[match axis {
                        'x' => 0,
                        'y' => 1,
                        'z' => 2,
                        _ => panic!("{axis}"),
                    }] = 1.;
                    direction
                }
            };
            assert!(
                geom::dot(geom::unit(direction).unwrap(), frame.z).abs() > 1. - 1e-9,
                "{face}"
            );
        }
    }
    let mut bores = Vec::new();
    for (face, radius) in [(26, 4.25), (28, 4.25), (41, 5.1)] {
        let Surface::Cylinder {
            frame,
            radius: measured,
        } = part.faces[face].surface
        else {
            panic!("{face}")
        };
        assert!((measured - radius).abs() < 1e-9);
        assert_eq!(part.frame_points_outward(face), Some(false));
        bores.push(frame.z);
        for reading in [&framed, &caller] {
            let index = reading.features.defining["holes"]
                .iter()
                .position(|f| *f == vec![face])
                .unwrap();
            assert!((reading.features.holes[index].diameter - 2. * radius).abs() < 1e-9);
            assert_eq!(
                reading.features.holes[index].bottom,
                features::holes::Bottom::Through
            );
        }
    }
    assert!(geom::dot(bores[0], bores[1]).abs() > 1. - 1e-9);
    assert!(geom::dot(bores[0], bores[2]).abs() < 1e-9);
    // Neither cross-bore junction establishes 1.5x widening relative to the continuous
    // R5.1 exit. The old caller grid accepted an incomplete two-wall sampled component.
    assert!((4.25_f64.powi(2) + 5.1_f64.powi(2)).sqrt() < 1.5 * 5.1);
    assert_eq!(framed.features.interior_voids.len(), 1);
    assert_eq!(
        framed.features.interior_voids[0].void_faces,
        [361, 362, 363]
    );
    assert!(framed.features.interior_voids[0].openings.is_empty());
    // #91: in the 13.07-degree frame both cross bores run along frame axes, so the six-axis
    // grid finds no enclosed component to refuse; under the former 45-degree frame it refused
    // [26, 28, 41]. Neither grid may claim the through holes as a chamber. The
    // disconnected closed shell [361, 362, 363] is independently a sealed interior void.
    let document = recognition::document(&framed, part.faces.len());
    let void_records: Vec<_> = document
        .records
        .iter()
        .filter(|r| r.family == "interior_voids" || r.record_type.starts_with("InteriorVoid"))
        .collect();
    assert_eq!(void_records.len(), 1);
    assert_eq!(void_records[0].faces, [361, 362, 363]);

    let part = quiddity::read_step_file(&dir.join("cadgenbench_inputs/cgb241.step")).unwrap();
    let framed = correspondence::recognise(&part);
    let caller = correspondence::caller_space_recognise(&part);
    for (face, radius, outward, side) in [(27, 20., false, "concave"), (47, 23., true, "convex")] {
        let Surface::Cylinder {
            radius: measured, ..
        } = part.faces[face].surface
        else {
            panic!("{face}")
        };
        assert_eq!(measured, radius);
        assert_eq!(part.frame_points_outward(face), Some(outward));
        // For #120, the proved R23 convex edge is a fillet in both query frames;
        // the R20 inner bend keeps its concave blend classification.
        for reading in [&framed, &caller] {
            let f = &reading.features;
            let (family, other) = if outward {
                ("fillets", "blends")
            } else {
                ("blends", "fillets")
            };
            let index = f.defining[family]
                .iter()
                .position(|f| *f == vec![face])
                .unwrap();
            let measured = if outward {
                (f.fillets[index].radius, f.fillets[index].side)
            } else {
                (f.blends[index].radius, f.blends[index].side.as_str())
            };
            assert_eq!(measured, (radius, side));
            assert!(!f.defining[other].contains(&vec![face]));
        }
    }
    let normal = |f: usize| {
        let Surface::Plane { frame } = part.faces[f].surface else {
            panic!()
        };
        frame.z
    };
    assert!((geom::dot(normal(26), normal(28)) + 0.03589128343024717).abs() < 1e-12);
}

/// For #82: alpha.8 chose one of two overlapping, equal-support 49.5 mm rows by
/// input order. Under ADR 0011 neither is published: neither row owns the two central holes
/// uniquely. No refusal record is emitted; the holes themselves are still recognised.
#[test]
fn ctc02_refuses_the_ambiguous_49_5_hole_arrays() {
    use features::hole_patterns::HolePattern;
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let (recognised, _) = default(&dir.join("nist/nist_ctc_02_asme1_rc.stp"), &IDENTITY);
    let patterns = &recognised.features.hole_patterns;
    assert_eq!(patterns.len(), 13);
    let mut pitches: Vec<_> = patterns
        .iter()
        .filter_map(|p| match p {
            HolePattern::LinearArray { pitch, .. } => Some(*pitch),
            _ => None,
        })
        .collect();
    pitches.sort_by(f64::total_cmp);
    pitches.dedup();
    assert_eq!(pitches, [48., 49.76, 75.]);
    assert!(!patterns.iter().any(|p| matches!(p,
        HolePattern::LinearArray { pitch, holes, .. } if *pitch == 49.5 && holes.len() >= 3
    )));
    let mut stations: Vec<_> = recognised
        .features
        .holes
        .iter()
        .filter(|h| h.diameter == 8.38 && h.location[1] == 128. && h.location[2] == -360.)
        .map(|h| h.location[0])
        .collect();
    stations.sort_by(f64::total_cmp);
    assert_eq!(stations, [-122., -74., -25., 25., 74., 122.]);
    // Reflection exchanges these span-99 readings; both claim x = -25 and +25.
    assert_eq!((stations[3] - stations[1]) / 2., 49.5);
    assert_eq!((stations[4] - stations[2]) / 2., 49.5);
}

/// For #83: draftwright-rust's identical seats at opposite mouths remain attached.
#[test]
fn a_two_face_countersink_is_attached_to_its_bore() {
    let path = fixture("countersink_two_face.step.gz");
    let (recognised, _) = default(&path, &IDENTITY);
    let features = &recognised.features;
    assert_eq!(features.countersinks.len(), 2);
    let hole = features.holes.iter().find(|h| h.diameter == 6.).unwrap();
    let seat = hole.csink.as_ref().expect("the 6 mm bore has a seat");
    // The nested seat is the standalone record plus the cone faces it was recognised on.
    let mut bare = seat.clone();
    assert!(!bare.faces.is_empty());
    bare.faces.clear();
    assert!(features.countersinks.contains(&bare));
    assert_eq!(
        (
            seat.drill_diameter,
            seat.major_diameter,
            seat.included_angle
        ),
        (6., 14., 90.)
    );
}

#[test]
fn step_representation_symmetries_keep_geometry_and_terminal_roles() {
    let circular = serde_json::json!({"axis":"z", "radius":4.0, "length":10.0,
        "centreline":[[0.0,0.0,0.0],[0.0,0.0,10.0]],
        "section":[[-4.0,0.0],[0.0,0.0],[0.0,4.0]]});
    let oblique = serde_json::json!({"run":[1.0,0.0,0.0], "length":10.0, "at":[5.0,0.0,0.0],
        "depth_direction":[0.0,0.0,1.0], "depth":2.0, "across_direction":[0.0,1.0,0.0],
        "wall_outline":[[0.0,0.0],[10.0,0.0],[10.0,3.0],[0.0,4.0]]});
    for (family, base) in [
        ("circular_blind_steps", circular),
        ("oblique_through_steps", oblique),
    ] {
        let mut equivalent = base.clone();
        if family == "circular_blind_steps" {
            equivalent["section"].as_array_mut().unwrap().swap(0, 2);
        } else {
            equivalent["run"] = serde_json::json!([-1.0, 0.0, 0.0]);
            equivalent["wall_outline"] =
                serde_json::json!([[10.0, 0.0], [0.0, 0.0], [0.0, 3.0], [10.0, 4.0]]);
            equivalent["wall_outline"]
                .as_array_mut()
                .unwrap()
                .rotate_left(1);
        }
        let expected = published_geometry::canonical(&base, family);
        assert!(agree_record(
            family,
            &expected,
            &published_geometry::canonical(&equivalent, family),
            &mut 0
        ));
        let mut wrong_point = equivalent.clone();
        let field = if family == "circular_blind_steps" {
            "section"
        } else {
            "wall_outline"
        };
        let coordinate = wrong_point[field][0][0].as_f64().unwrap();
        wrong_point[field][0][0] = serde_json::json!(coordinate + 2.0 * GRID);
        assert!(!agree_record(
            family,
            &expected,
            &published_geometry::canonical(&wrong_point, family),
            &mut 0
        ));
        if family == "oblique_through_steps" {
            let mut crossed = expected.clone();
            crossed["wall_outline"].as_array_mut().unwrap().swap(1, 2);
            assert!(!agree_record(family, &expected, &crossed, &mut 0));
        }
        let mut wrong_role = equivalent;
        if family == "circular_blind_steps" {
            wrong_role["centreline"].as_array_mut().unwrap().reverse();
        } else {
            wrong_role["depth_direction"] = serde_json::json!([0.0, 0.0, -1.0]);
        }
        assert!(!agree_record(
            family,
            &expected,
            &published_geometry::canonical(&wrong_role, family),
            &mut 0
        ));
    }
}

/// #160: published corners must reconstruct the record and its entire removed
/// wedge must be empty.
#[test]
fn mfcadpp_bevel_corners_are_reconstructible_or_absent() {
    use quiddity::kernel::{
        classify::material_at,
        geom,
        rays::RayCaster,
        volume::{Probe, common_volume, probe_volume},
    };
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    // Independent issue check: these 32 original corners passed. Keep the exact
    // published points, including small legs whose angle error is dominated by rounding.
    let good = [
        ("mfcadpp/10000.step", "angled_steps/0", [5.325, 0.0, 0.0]),
        ("mfcadpp/10007.step", "angled_steps/0", [31.864, 0.0, 8.887]),
        ("mfcadpp/10033.step", "chamfers/0", [0.0, 17.182, 0.0]),
        ("mfcadpp/10033.step", "chamfers/1", [43.577, 0.0, 19.718]),
        ("mfcadpp/10049.step", "angled_steps/0", [11.535, 3.628, 0.0]),
        ("mfcadpp/1007.step", "chamfers/0", [6.926, 11.197, 16.274]),
        ("mfcadpp/10077.step", "chamfers/0", [23.623, 34.653, 11.577]),
        ("mfcadpp/10077.step", "chamfers/1", [19.313, 0.0, 13.526]),
        ("mfcadpp/1008.step", "chamfers/0", [24.831, 28.5, 0.0]),
        (
            "mfcadpp/10101.step",
            "angled_steps/0",
            [13.154, 10.355, 9.404],
        ),
        (
            "mfcadpp/10119.step",
            "angled_steps/0",
            [12.57, 18.004, 6.257],
        ),
        ("mfcadpp/10127.step", "chamfers/0", [8.031, 11.513, 21.202]),
        ("mfcadpp/1013.step", "chamfers/0", [37.616, 19.842, 0.0]),
        ("mfcadpp/10131.step", "chamfers/0", [0.0, 10.091, 23.226]),
        ("mfcadpp/10138.step", "angled_steps/0", [27.505, 1.401, 0.0]),
        ("mfcadpp/10146.step", "chamfers/0", [5.003, 24.223, 0.0]),
        ("mfcadpp/10146.step", "chamfers/1", [0.0, 12.111, 10.427]),
        ("mfcadpp/10163.step", "chamfers/0", [0.0, 0.0, 8.327]),
        ("mfcadpp/1017.step", "chamfers/0", [37.299, 0.0, 8.309]),
        ("mfcadpp/1017.step", "chamfers/1", [0.0, 17.116, 29.361]),
        ("mfcadpp/10170.step", "chamfers/0", [14.615, 0.0, 7.738]),
        ("mfcadpp/10245.step", "angled_steps/0", [0.0, 39.198, 3.426]),
        ("mfcadpp/10247.step", "angled_steps/0", [17.981, 0.0, 0.0]),
        ("mfcadpp/10252.step", "chamfers/0", [31.254, 12.205, 0.0]),
        (
            "mfcadpp_holdout/163.step",
            "angled_steps/0",
            [3.641, 0.0, 0.0],
        ),
        (
            "mfcadpp_holdout/16943.step",
            "angled_steps/0",
            [38.012, 0.0, 20.643],
        ),
        (
            "mfcadpp_holdout/181.step",
            "angled_steps/0",
            [35.505, 21.059, 17.718],
        ),
        (
            "mfcadpp_holdout/340.step",
            "angled_steps/0",
            [32.35, 21.996, 0.0],
        ),
        (
            "mfcadpp_holdout/408.step",
            "chamfers/0",
            [9.922, 19.29, 0.0],
        ),
        (
            "mfcadpp_holdout/408.step",
            "angled_steps/0",
            [17.626, 42.134, 10.456],
        ),
        (
            "mfcadpp_holdout/483.step",
            "angled_steps/0",
            [6.606, 0.0, 24.738],
        ),
        (
            "mfcadpp_holdout/483.step",
            "angled_steps/1",
            [0.0, 29.381, 23.528],
        ),
        (
            "mfcadpp_holdout/483.step",
            "angled_steps/2",
            [10.137, 29.381, 13.064],
        ),
    ];
    let mut count = 0;
    let mut retained = 0;
    for entry in common::load("corpus.json")["files"].as_array().unwrap() {
        let file = entry["file"].as_str().unwrap();
        if !(file.starts_with("mfcadpp/") || file.starts_with("mfcadpp_holdout/")) {
            continue;
        }
        let (part, reading, _) =
            serve::recognise_step(&dir.join(file).to_string_lossy(), &IDENTITY).unwrap();
        let doc = recognition::document(&reading, part.faces.len());
        let ctx = features::Context::new(&part);
        for record in doc
            .records
            .iter()
            .filter(|r| matches!(r.family.as_str(), "chamfers" | "angled_steps"))
        {
            count += 1;
            let p = &record.parameters;
            if let Some((_, _, expected)) = good
                .iter()
                .find(|(f, id, _)| *f == file && *id == record.id)
            {
                assert_eq!(
                    p["corner"],
                    serde_json::json!(expected),
                    "{file} {}",
                    record.id
                );
            } else {
                assert!(
                    p["corner"].is_null(),
                    "unproved bad corner: {file} {}",
                    record.id
                );
            }
            if p["corner"].is_null() {
                continue;
            }
            retained += 1;
            let point =
                |key: &str| -> [f64; 3] { std::array::from_fn(|i| p[key][i].as_f64().unwrap()) };
            let (at, corner) = (point("at"), point("corner"));
            let d = geom::sub(at, corner);
            let mut legs = [p["leg1"].as_f64().unwrap(), p["leg2"].as_f64().unwrap()];
            legs.sort_by(|a, b| b.total_cmp(a));
            if let Some(axis) = p["axis"].as_str() {
                let axis = match axis {
                    "x" => 0,
                    "y" => 1,
                    _ => 2,
                };
                let t: Vec<_> = (0..3).filter(|&i| i != axis).collect();
                let mut implied = [2. * d[t[0]].abs(), 2. * d[t[1]].abs()];
                implied.sort_by(|a, b| b.total_cmp(a));
                assert!(
                    implied.iter().zip(legs).all(|(a, b)| (a - b).abs() < 0.05),
                    "{file} {}",
                    record.id
                );
                assert!(
                    (implied[1].atan2(implied[0]).to_degrees() - p["angle"].as_f64().unwrap())
                        .abs()
                        < 0.2
                );
                let mut run = [0.; 3];
                run[axis] = 1.;
                let (lo, hi) = part.extent_along(&record.faces, run);
                let mut a = corner;
                a[axis] = lo;
                let mut b = a;
                b[t[0]] += 2. * d[t[0]];
                let mut c = a;
                c[t[1]] += 2. * d[t[1]];
                let low = [a, b, c];
                let high = low.map(|mut q| {
                    q[axis] = hi;
                    q
                });
                let wedge = features::support_patches::ruled_prism(&low, &high).unwrap();
                let probe = Probe::Solid(RayCaster::for_solid(&wedge, 0));
                let share = common_volume(ctx.classifier(), &probe).unwrap()
                    / probe_volume(&probe).unwrap();
                assert!(share < 0.01, "{file} {}: {share}", record.id);
            } else {
                let run: [f64; 3] = std::array::from_fn(|i| p["axis"][i].as_f64().unwrap());
                let transverse = geom::sub(d, geom::scale(run, geom::dot(d, run)));
                assert!((2. * geom::norm(transverse) - legs[0].hypot(legs[1])).abs() < 0.01);
            }
            assert!(
                !material_at(ctx.classifier(), geom::add(corner, geom::scale(d, 2. / 3.))),
                "{file} {}",
                record.id
            );
        }
    }
    assert_eq!(
        count, 42,
        "keep every feature even when its optional corner cannot be proved"
    );
    assert_eq!(
        retained, 33,
        "retain every originally correct corner unchanged"
    );
}

/// #160: boundary contact, curved terminals and grid rounding must not erase good data.
#[test]
fn bevel_corner_proof_keeps_good_wider_and_named_part_points() {
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    // The full spring-edge run is distinguished from its terminal box.
    let expected = [
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/2",
            [-15.632, 48.868, -22.427],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/3",
            [-10.632, 48.868, -22.427],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/14",
            [-13.132, 33.868, -50.001],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/15",
            [-13.132, -36.132, -50.001],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/32",
            [-58.272, -1.132, -50.001],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/33",
            [-35.132, 33.948, -50.001],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/34",
            [-35.132, -36.211, -50.001],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/35",
            [8.868, 33.948, -50.001],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/36",
            [8.868, -36.211, -50.001],
        ),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            "chamfers/37",
            [32.009, -1.132, -50.001],
        ),
        (
            "nist/nist_ctc_03_asme1_rc.stp",
            "chamfers/2",
            [-241.3, 485.445, 0.954],
        ),
        (
            "nist/nist_ctc_03_asme1_rc.stp",
            "chamfers/5",
            [-248.607, 425.455, 128.908],
        ),
        (
            "nist/nist_ftc_06_asme1_rd.stp",
            "chamfers/2",
            [88.9, 97.79, -15.875],
        ),
        (
            "nist/nist_ftc_06_asme1_rd.stp",
            "chamfers/3",
            [76.2, 97.79, -15.875],
        ),
        (
            "nist/nist_ftc_06_asme1_rd.stp",
            "chamfers/4",
            [-76.2, 97.79, -15.875],
        ),
        (
            "nist/nist_ftc_06_asme1_rd.stp",
            "chamfers/5",
            [-88.9, 97.79, -15.875],
        ),
        (
            "nist/nist_ftc_09_asme1_rd.stp",
            "chamfers/0",
            [95.25, 1.519, -117.475],
        ),
        (
            "nist/nist_ftc_09_asme1_rd.stp",
            "chamfers/2",
            [74.612, 1.519, -139.7],
        ),
        (
            "nist/nist_ftc_09_asme1_rd.stp",
            "chamfers/4",
            [-74.612, 1.519, -139.7],
        ),
        (
            "nist/nist_ftc_09_asme1_rd.stp",
            "chamfers/6",
            [-95.25, 1.519, -117.475],
        ),
    ];
    let mut last = String::new();
    let mut records = Vec::new();
    for (file, id, corner) in expected {
        if file != last {
            let (part, reading, _) =
                serve::recognise_step(&dir.join(file).to_string_lossy(), &IDENTITY).unwrap();
            records = recognition::document(&reading, part.faces.len()).records;
            last = file.to_owned();
        }
        let found = records.iter().find(|r| r.id == id).unwrap();
        assert_eq!(
            found.parameters["corner"],
            serde_json::json!(corner),
            "{file} {id}"
        );
    }
    // Six named parts account for all 17 formerly erased corner occurrences.
    // Two inputs really are inconsistent: e458's 1/1 legs imply .996/1.004 and 44.77°;
    // f71f's 4/4 legs imply 3.966/4.034 and 44.51°, rather than the reported 45°.
    // Their biased face centroids cannot define a consistent corner on the true supports.
    let parts = [
        (
            "ad6bc5f05b2a7de7.step.gz",
            "recognise_chamfers",
            &[
                [0.0, -100.0, -30.0],
                [0.0, 100.0, -30.0],
                [-100.0, 0.0, -30.0],
                [100.0, 0.0, -30.0],
            ][..],
        ),
        (
            "e458fbb5794a4f78.step.gz",
            "recognise_chamfers",
            &[
                [0.0, -40.0, -30.0],
                [0.0, 40.0, -30.0],
                [-40.0, 0.0, -30.0],
                [40.0, 0.0, -30.0],
            ][..],
        ),
        (
            "2db994ba714cc27f.step.gz",
            "recognise_chamfers",
            &[[0.0, -20.0, 6.0]][..],
        ),
        (
            "d088eacbf676741d.step.gz",
            "recognise_chamfers",
            &[[-3000.0, 0.0, 600.0]][..],
        ),
        (
            "27d20eebb46b631d.step.gz",
            "recognise_chamfers",
            &[[-1.5, 0.0, 0.3]][..],
        ),
        (
            "f71fc920508b4dc9.step.gz",
            "recognise_angled_steps",
            &[[-17.5, 20.0, 6.0]][..],
        ),
    ];
    for (file, function, expected) in parts {
        let part = quiddity::read_step_file(&common::fixtures().join("parts").join(file)).unwrap();
        let result = match function {
            "recognise_chamfers" => serde_json::to_value(
                quiddity::features::chamfers::recognise_chamfers(&part, &Default::default()),
            ),
            _ => serde_json::to_value(quiddity::recognise_angled_steps(&part)),
        }
        .unwrap();
        let corners: Vec<_> = result
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["corner"].clone())
            .collect();
        assert_eq!(
            corners,
            expected
                .iter()
                .map(|p| {
                    if matches!(
                        file,
                        "e458fbb5794a4f78.step.gz" | "f71fc920508b4dc9.step.gz"
                    ) {
                        serde_json::Value::Null
                    } else {
                        serde_json::json!(p)
                    }
                })
                .collect::<Vec<_>>(),
            "{file}"
        );
    }
}
