//! Native against wasm32 parity check (#413): the same build of this example dumps, for a
//! fixed list of parts, every face's `Part::mesh` and `Part::triangulate` result and the
//! `json::presentation::generated` layout; run once natively and once as wasm32-wasip1 under
//! node, the two dumps are then compared natively against a committed list of known cases.
//! `tools/wasm_parity.sh` runs the whole check, as CI does.
//!
//! ```text
//! wasm_parity dump PARTS ROOT CORPUS > out.txt
//! wasm_parity compare NATIVE WASM KNOWN
//! ```
//!
//! PARTS lists one STEP file per line, relative to ROOT, or to CORPUS when it starts with
//! `corpus/`; an optional second field is the chordal deflection (default 0.001 of the
//! bounding-box diagonal). The angular deflection is 0.3 rad.
//!
//! Compared: mesh topology (triangles in order, point count, boundary labels, converged,
//! folded-triangle count, or the refusal) exactly; mesh points within 1e-9 mm; the layout's
//! text exactly apart from its numbers, and its numbers within one micrometre rounding step
//! (1e-6 mm, accepted up to 1.5e-6 for the binary representation of the rounded values).
//! KNOWN lists `part mode face kind difference native-triangles wasm-triangles`; any
//! difference not on it fails, and so does a listed case that no longer differs.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use haecceity::mesh::{BoundaryPoint, FaceMesh, MeshRefusal};
use haecceity::p21::Document;
use haecceity::{json, pmi, read_step_file, step};

const ANGULAR: f64 = 0.3;
const POINT_TOLERANCE: f64 = 1e-9;
const LAYOUT_TOLERANCE: f64 = 1.5e-6;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = match args.get(1).map(String::as_str) {
        Some("dump") if args.len() == 5 => dump(&args[2], &args[3], &args[4]),
        Some("compare") if args.len() == 5 => compare(&args[2], &args[3], &args[4]),
        _ => {
            eprintln!("usage: wasm_parity dump PARTS ROOT CORPUS | compare NATIVE WASM KNOWN");
            2
        }
    };
    std::process::exit(code);
}

fn raw(path: &str) -> std::io::Result<Vec<u8>> {
    let bytes = std::fs::read(path)?;
    if !path.ends_with(".gz") {
        return Ok(bytes);
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes.as_slice()).read_to_end(&mut out)?;
    Ok(out)
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\t'], " ")
}

fn dump(list: &str, root: &str, corpus: &str) -> i32 {
    let list = std::fs::read_to_string(list).expect("read the part list");
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    for line in list.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let name = fields.next().unwrap();
        let deflection: Option<f64> = fields.next().map(|d| d.parse().expect("deflection"));
        let path = match name.strip_prefix("corpus/") {
            Some(rest) => format!("{corpus}/{rest}"),
            None => format!("{root}/{name}"),
        };
        dump_part(&mut out, name, &path, deflection);
    }
    out.flush().unwrap();
    0
}

fn dump_part(out: &mut impl Write, name: &str, path: &str, deflection: Option<f64>) {
    let part = match read_step_file(std::path::Path::new(path)) {
        Ok(part) => part,
        Err(e) => {
            writeln!(out, "PART\t{name}\tunread {}", one_line(&e.to_string())).unwrap();
            return;
        }
    };
    let deflection = deflection.unwrap_or_else(|| {
        let d = part.bounds().diagonal();
        0.001 * if d > 0.0 && d.is_finite() { d } else { 1.0 }
    });
    writeln!(
        out,
        "PART\t{name}\tdeflection {:016x}",
        deflection.to_bits()
    )
    .unwrap();
    for (face, mesh) in part.mesh(deflection, ANGULAR).iter().enumerate() {
        let kind = format!("{:?}", part.faces[face].surface.kind());
        write_face(out, name, "M", face, &kind, mesh);
    }
    for face in 0..part.faces.len() {
        let kind = format!("{:?}", part.faces[face].surface.kind());
        let mesh = part.triangulate(face, deflection, ANGULAR);
        write_face(out, name, "T", face, &kind, &mesh);
    }
    writeln!(out, "LAYOUT\t{name}\t{}", one_line(&layout(path))).unwrap();
}

fn write_face(
    out: &mut impl Write,
    name: &str,
    mode: &str,
    face: usize,
    kind: &str,
    mesh: &Result<FaceMesh, MeshRefusal>,
) {
    let (topology, points) = match mesh {
        Err(refusal) => (
            format!("refused {}", one_line(&refusal.reason)),
            String::new(),
        ),
        Ok(m) => {
            let triangles: Vec<String> = m
                .triangles
                .iter()
                .map(|[a, b, c]| format!("{a},{b},{c}"))
                .collect();
            let boundary: Vec<String> = m
                .boundary
                .iter()
                .map(|b| match b {
                    None => "-".to_string(),
                    Some(BoundaryPoint::Vertex(v)) => format!("v{v}"),
                    Some(BoundaryPoint::Edge { edge, index }) => format!("e{edge}.{index}"),
                    Some(other) => format!("{other:?}").replace(' ', ""),
                })
                .collect();
            let topology = format!(
                "points {} triangles {} converged {} folded {} tri {} boundary {}",
                m.points.len(),
                m.triangles.len(),
                m.converged,
                m.folded_dropped.0,
                triangles.join(";"),
                boundary.join(","),
            );
            let points: Vec<String> = m
                .points
                .iter()
                .flatten()
                .map(|x| format!("{x:?}"))
                .collect();
            (topology, points.join(","))
        }
    };
    writeln!(
        out,
        "FACE\t{name}\t{mode}\t{face}\t{kind}\t{topology}\t{points}"
    )
    .unwrap();
}

/// The generated layout of the part's own PMI, as Rust's debug text, or the error.
fn layout(path: &str) -> String {
    let run = || -> Result<String, Box<dyn std::error::Error>> {
        let doc = Document::parse(raw(path)?)?;
        let defs = step::read_part_definitions(doc.bytes())?;
        let def = defs.first().ok_or("no part definition")?;
        let read = pmi::read(&doc, &defs)?;
        let semantic = json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0]))?;
        let part = step::read_part(doc.bytes(), def)?;
        Ok(format!(
            "{:?}",
            json::presentation::generated(&semantic, &part)?
        ))
    };
    run().unwrap_or_else(|e| format!("error {e}"))
}

type Key = (String, String, String, String);

struct Dump {
    parts: BTreeMap<String, String>,
    faces: BTreeMap<(String, String, usize), (String, String, String)>,
    layouts: BTreeMap<String, String>,
}

fn load(path: &str) -> Dump {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut dump = Dump {
        parts: BTreeMap::new(),
        faces: BTreeMap::new(),
        layouts: BTreeMap::new(),
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[0] {
            "PART" => drop(dump.parts.insert(f[1].into(), f[2].into())),
            "LAYOUT" => drop(dump.layouts.insert(f[1].into(), f[2].into())),
            "FACE" => {
                let key = (f[1].into(), f[2].into(), f[3].parse().unwrap());
                dump.faces
                    .insert(key, (f[4].into(), f[5].into(), f[6].into()));
            }
            _ => panic!("{path}: unexpected line {line:.80}"),
        }
    }
    dump
}

fn triangle_count(topology: &str) -> String {
    let mut words = topology.split(' ');
    while let Some(w) = words.next() {
        if w == "triangles" {
            return words.next().unwrap_or("?").into();
        }
    }
    "refused".into()
}

/// Splits text into numbers and the text between them, so `a 1.5e-3, b` becomes
/// `["a ", 1.5e-3, ", b"]`.
fn tokens(s: &str) -> Vec<Result<f64, &str>> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut text) = (0, 0);
    while i < bytes.len() {
        let starts = bytes[i].is_ascii_digit()
            || (bytes[i] == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit));
        let inside_word = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if !starts || inside_word {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len()
            && (bytes[j].is_ascii_digit()
                || bytes[j] == b'.'
                || ((bytes[j] == b'e' || bytes[j] == b'E')
                    && bytes
                        .get(j + 1)
                        .is_some_and(|c| c.is_ascii_digit() || *c == b'-'))
                || (bytes[j] == b'-' && matches!(bytes[j - 1], b'e' | b'E')))
        {
            j += 1;
        }
        let ends_word = bytes
            .get(j)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_');
        match s[i..j].parse::<f64>() {
            Ok(x) if !ends_word => {
                out.push(Err(&s[text..i]));
                out.push(Ok(x));
                text = j;
            }
            _ => {}
        }
        i = j;
    }
    out.push(Err(&s[text..]));
    out
}

/// None when the layouts agree; otherwise the difference.
fn layout_difference(a: &str, b: &str) -> Option<String> {
    if a == b {
        return None;
    }
    let (ta, tb) = (tokens(a), tokens(b));
    if ta.len() != tb.len() {
        return Some("structure".into());
    }
    let mut worst: f64 = 0.0;
    for (x, y) in ta.iter().zip(&tb) {
        match (x, y) {
            (Ok(x), Ok(y)) => worst = worst.max((x - y).abs()),
            (Err(x), Err(y)) if x == y => {}
            _ => return Some("structure".into()),
        }
    }
    (worst > LAYOUT_TOLERANCE).then(|| format!("values max {worst:e}"))
}

fn compare(native: &str, wasm: &str, known: &str) -> i32 {
    let (a, b) = (load(native), load(wasm));
    let known_text = std::fs::read_to_string(known).unwrap_or_else(|e| panic!("{known}: {e}"));
    // (part, mode, face, difference) -> the listed line.
    let mut listed: BTreeMap<Key, String> = BTreeMap::new();
    for line in known_text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        assert!(f.len() >= 5, "{known}: short line {line}");
        let key = (f[0].into(), f[1].into(), f[2].into(), f[4].into());
        listed.insert(key, line.into());
    }
    // The same key, with the kind and the difference as the known list writes them.
    let mut found: BTreeMap<Key, String> = BTreeMap::new();
    let mut note = |key: (&str, &str, String), what: String| {
        let difference = what.split(' ').nth(1).unwrap_or("").to_string();
        found.insert((key.0.into(), key.1.into(), key.2, difference), what);
    };

    let names: std::collections::BTreeSet<&String> = a.parts.keys().chain(b.parts.keys()).collect();
    let (mut layouts_identical, mut layouts_within) = (0, 0);
    for name in &names {
        if a.parts.get(*name) != b.parts.get(*name) {
            note((name, "PART", "-".into()), "- header".into());
        }
        // A part that cannot be read (on either side) is a failure, never a pass with no faces:
        // a renamed or deleted fixture must not drop out of the comparison silently.
        if [&a, &b]
            .iter()
            .any(|d| d.parts.get(*name).is_some_and(|h| h.contains("unread")))
        {
            note((name, "PART", "-".into()), "- unread".into());
        }
        match (a.layouts.get(*name), b.layouts.get(*name)) {
            (Some(x), Some(y)) if x == y => layouts_identical += 1,
            (Some(x), Some(y)) => match layout_difference(x, y) {
                Some(d) => note((name, "LAYOUT", "-".into()), format!("- layout {d}")),
                None => layouts_within += 1,
            },
            (None, None) => {}
            _ => note((name, "LAYOUT", "-".into()), "- layout missing".into()),
        }
    }
    let (mut faces, mut identical, mut within) = (0, 0, 0);
    let keys: std::collections::BTreeSet<_> = a.faces.keys().chain(b.faces.keys()).collect();
    for key in keys {
        faces += 1;
        let face = key.2.to_string();
        let (Some(x), Some(y)) = (a.faces.get(key), b.faces.get(key)) else {
            note((&key.0, &key.1, face), "- missing".into());
            continue;
        };
        if x == y {
            identical += 1;
            continue;
        }
        if x.0 != y.0 || x.1 != y.1 {
            let what = format!(
                "{} topology {} {}",
                x.0,
                triangle_count(&x.1),
                triangle_count(&y.1)
            );
            note((&key.0, &key.1, face), what);
            continue;
        }
        let worst =
            x.2.split(',')
                .zip(y.2.split(','))
                .map(|(p, q)| (p.parse::<f64>().unwrap() - q.parse::<f64>().unwrap()).abs())
                .fold(0.0, f64::max);
        if worst > POINT_TOLERANCE {
            let n = triangle_count(&x.1);
            note(
                (&key.0, &key.1, face),
                format!("{} coordinates {n} {n} max {worst:e}", x.0),
            );
        } else {
            within += 1;
        }
    }
    println!(
        "{} parts, {faces} face meshes: {identical} identical, {within} within {POINT_TOLERANCE:e} mm, {} differ",
        names.len(),
        faces - identical - within,
    );
    println!(
        "layouts: {layouts_identical} identical, {layouts_within} within {LAYOUT_TOLERANCE:e} mm, {} differ",
        names.len() - layouts_identical - layouts_within,
    );
    let mut failed = false;
    for (key, what) in &found {
        let line = format!("{} {} {} {what}", key.0, key.1, key.2);
        if !listed.contains_key(key) {
            println!("NEW      {line}");
            failed = true;
        }
    }
    for (key, line) in &listed {
        if !found.contains_key(key) {
            println!("RESOLVED {line}  (no longer differs: remove it from {known})");
            failed = true;
        }
    }
    println!(
        "{} known cases listed, {} differences found: {}",
        listed.len(),
        found.len(),
        if failed { "FAIL" } else { "ok" }
    );
    i32::from(failed)
}
