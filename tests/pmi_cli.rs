//! `quiddity parts`, `quiddity pmi read`, `quiddity pmi check` and `quiddity pmi write`, and the
//! JSON form of the PMI model (`quiddity::pmi_json`), over the AP242 fixtures: the committed NIST
//! models, the specify-core-written inputs and the two-part assembly, plus every NIST AP242 file
//! when `HAECCEITY_NIST_PMI` names their directory (required when
//! `HAECCEITY_NIST_PMI_REQUIRED=1`), and a corpus part (`QUIDDITY_CORPUS`).

#[path = "common/public.rs"]
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use quiddity::kernel::p21::Document;
use quiddity::kernel::pmi::write::differences_as_stated;
use quiddity::kernel::pmi::{self, PmiRead};
use quiddity::kernel::step::{PartDefinition, read_part_definitions};
use quiddity::pmi_json::{self, Binding};
use serde_json::{Value as Json, json};

fn quiddity(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quiddity"))
        .args(args)
        .output()
        .expect("quiddity runs")
}

fn ap242() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ap242")
}

fn scratch() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pmi_cli");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The committed AP242 inputs: NIST models, specify-core outputs, the assembly.
fn fixtures() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for (dir, suffix) in [("nist", ".stp.gz"), ("specify", ".step.gz")] {
        let mut names: Vec<PathBuf> = std::fs::read_dir(ap242().join(dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(suffix))
            .collect();
        names.sort();
        out.extend(names);
    }
    out.push(ap242().join("assembly/assembly.step"));
    out
}

/// Every NIST AP242 file with a B-rep part, when `HAECCEITY_NIST_PMI` names their directory.
/// The tessellated-only FTC-08 edition (`-tg`) has no B-rep part to anchor PMI to: `parts` and
/// `pmi read` refuse it (checked here), never report it as a file without PMI.
fn nist_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in all_nist_files() {
        if name(&path).contains("-tg.") {
            let p = path.to_str().unwrap();
            for args in [&["parts", p][..], &["pmi", "read", p]] {
                let err = refused(args);
                assert!(err.contains("no solid or shell with faces"), "{err}");
            }
        } else {
            out.push(path);
        }
    }
    out
}

fn all_nist_files() -> Vec<PathBuf> {
    let Some(dir) = std::env::var_os("HAECCEITY_NIST_PMI").map(PathBuf::from) else {
        assert!(
            std::env::var_os("HAECCEITY_NIST_PMI_REQUIRED").is_none(),
            "HAECCEITY_NIST_PMI_REQUIRED is set but HAECCEITY_NIST_PMI is not"
        );
        return Vec::new();
    };
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            n.contains("ap242") && (n.ends_with(".stp") || n.ends_with(".step"))
        })
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no AP242 files in {}", dir.display());
    names
}

fn bytes(path: &Path) -> Vec<u8> {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    if path.extension().is_some_and(|e| e == "gz") {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(raw.as_slice())
            .read_to_end(&mut out)
            .unwrap();
        out
    } else {
        raw
    }
}

fn read(path: &Path) -> (Vec<u8>, Vec<PartDefinition>, PmiRead) {
    let b = bytes(path);
    let defs = read_part_definitions(&b).expect("part definitions");
    let doc = Document::parse(b.clone()).expect("document");
    let r = pmi::read(&doc, &defs).expect("pmi");
    (b, defs, r)
}

fn name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// Runs a command that must succeed with empty stderr; its stdout as JSON and as bytes.
fn ok(args: &[&str]) -> (Json, Vec<u8>) {
    let out = quiddity(args);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{args:?}: {stderr}");
    assert!(stderr.is_empty(), "{args:?}: {stderr}");
    let json = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    (json, out.stdout)
}

/// Runs a command that must be refused with exit code 1, nothing on stdout; its stderr.
fn refused(args: &[&str]) -> String {
    let out = quiddity(args);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
    assert!(out.stdout.is_empty(), "{args:?} printed a result");
    assert!(stderr.starts_with("quiddity: "), "{stderr}");
    stderr
}

#[test]
fn parts_lists_every_distinct_part_with_its_binding() {
    for path in fixtures() {
        let p = path.to_str().unwrap();
        let (json, _) = ok(&["parts", p]);
        let b = bytes(&path);
        let defs = read_part_definitions(&b).unwrap();
        assert_eq!(json["format"], "quiddity-parts", "{p}");
        assert_eq!(json["version"], pmi_json::VERSION, "{p}");
        assert_eq!(json["binding"]["sha256"], Binding::of(&b).sha256, "{p}");
        assert_eq!(json["binding"]["reader"], pmi_json::READER, "{p}");
        let parts = json["parts"].as_array().unwrap();
        assert_eq!(parts.len(), defs.len(), "{p}");
        for (i, (j, d)) in parts.iter().zip(&defs).enumerate() {
            assert_eq!(j["part"], i, "{p}");
            assert_eq!(j["name"], d.name.as_str(), "{p}");
            assert_eq!(j["faces"], d.faces.len(), "{p}");
            assert_eq!(j["edges"], d.edges.len(), "{p}");
            assert_eq!(
                j["placements"].as_array().unwrap().len(),
                d.placements.len(),
                "{p}"
            );
        }
    }
    // The assembly: a plate and a pin placed twice, one part with two placements. Its sha256
    // as `shasum -a 256` gives it.
    let (json, _) = ok(&[
        "parts",
        ap242().join("assembly/assembly.step").to_str().unwrap(),
    ]);
    assert_eq!(
        json["binding"]["sha256"],
        "ca5711668102f0e8bb9920469a46008e8a51d60e0bea7eb89a03089b0e464291"
    );
    let parts = json["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["name"], "plate");
    assert_eq!(parts[1]["name"], "pin");
    assert_eq!(parts[1]["placements"].as_array().unwrap().len(), 2);
    assert_eq!(parts[1]["placements"][0][0][3], -30.0);
}

#[test]
fn pmi_read_gives_every_part_and_finding_in_the_json_form() {
    for path in fixtures() {
        let p = path.to_str().unwrap();
        let (json, stdout) = ok(&["pmi", "read", p]);
        assert_eq!(json["format"], pmi_json::FORMAT, "{p}");
        assert_eq!(json["version"], pmi_json::VERSION, "{p}");
        let doc = pmi_json::document_from_json(&json).unwrap_or_else(|e| panic!("{p}: {e}"));
        let (b, defs, r) = read(&path);
        assert_eq!(doc.binding, Binding::of(&b), "{p}");
        assert_eq!(doc.parts.len(), r.parts.len(), "{p}");
        for (i, part) in doc.parts.iter().enumerate() {
            assert_eq!(part.part.0, i, "{p}");
            assert_eq!(part.name.as_deref(), Some(defs[i].name.as_str()), "{p}");
            assert_eq!(part.pmi, r.parts[i], "{p}: part {i}");
        }
        assert_eq!(doc.findings, r.findings, "{p}");
        // Deterministic: the same bytes on a second run (fresh hash seeds).
        assert_eq!(quiddity(&["pmi", "read", p]).stdout, stdout, "{p}");
    }
}

#[test]
fn pmi_read_of_one_part() {
    let path = ap242().join("specify/assembly_plate_pin.step.gz");
    let p = path.to_str().unwrap();
    let (all, _) = ok(&["pmi", "read", p]);
    let n = all["parts"].as_array().unwrap().len();
    assert!(n >= 2, "the assembly has two parts");
    for i in 0..n {
        let (one, _) = ok(&["pmi", "read", p, "--part", &i.to_string()]);
        let parts = one["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0], all["parts"][i]);
        for f in one["findings"].as_array().unwrap() {
            assert!(f.get("part").is_none_or(|q| *q == i), "{f}");
        }
    }
    let err = refused(&["pmi", "read", p, "--part", &n.to_string()]);
    assert!(err.contains(&format!("there is no part {n}")), "{err}");
    let out = quiddity(&["pmi", "read", p, "--part", "x"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("quiddity: --part takes a part index, not \"x\""),
        "{err}"
    );
    assert!(err.contains("Usage: quiddity pmi read"), "{err}");
}

/// Reader /21 retains /19's saved-view recognition and material-ID fallback (and reads PMI
/// changed in 0.7.1: #453, #454, #455, #457, and the derived-feature finding's wording, #519). Verify saved-view behavior and the public binding
/// structurally.
#[test]
fn reader_version_covers_saved_view_support() {
    assert_eq!(pmi_json::READER, "haecceity-pmi-read/21");
    for stem in [
        "nist_ftc_08_asme1_ap242-e2",
        "nist_ftc_11_asme1_ap242-e3",
        "nist_stc_06_asme1_ap242-e3",
        "nist_stc_10_asme1_ap242-e2",
    ] {
        let path = ap242().join(format!("nist/{stem}.stp.gz"));
        let (value, _) = ok(&["pmi", "read", path.to_str().unwrap()]);
        assert_eq!(value["binding"]["reader"], pmi_json::READER);
        assert!(read(&path).2.saved_views.iter().any(|v| v.is_default));
        assert!(!value["findings"].as_array().unwrap().iter().any(|f| {
            f["entity"] == "default_model_geometric_view"
                && f["detail"]
                    .as_str()
                    .is_some_and(|s| s.contains("no face or edge"))
        }));
    }
}

#[test]
fn every_read_part_round_trips_through_json() {
    let mut files = fixtures();
    files.extend(nist_files());
    let mut parts = 0;
    for path in files {
        let (_, _, r) = read(&path);
        for (i, p) in r.parts.iter().enumerate() {
            let json = pmi_json::to_json(p);
            let text = serde_json::to_string(&json).unwrap();
            let back = pmi_json::from_json(&json, "pmi")
                .unwrap_or_else(|e| panic!("{}: part {i}: {e}", name(&path)));
            assert_eq!(&back, p, "{}: part {i}", name(&path));
            // The bytes are stable: the same text again, and from the decoded part.
            assert_eq!(serde_json::to_string(&pmi_json::to_json(p)).unwrap(), text);
            let again = serde_json::to_string(&pmi_json::to_json(&back)).unwrap();
            assert_eq!(again, text, "{}: part {i}", name(&path));
            // From the text itself, as another process would read it.
            let reparsed: Json = serde_json::from_str(&text).unwrap();
            assert_eq!(&pmi_json::from_json(&reparsed, "pmi").unwrap(), p);
            parts += 1;
        }
    }
    assert!(parts >= 16, "{parts} parts");
}

/// Every REAL-like token of a STEP text.
fn real_tokens(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'E' | 'e')))
        .filter(|t| t.contains('.'))
        .collect()
}

/// Every `{"value", "unit"}` object of a JSON tree.
fn values<'a>(j: &'a Json, out: &mut Vec<(&'a str, &'a Json)>) {
    match j {
        Json::Object(m) => {
            if let (Some(Json::String(v)), Some(u)) = (m.get("value"), m.get("unit")) {
                out.push((v, u));
            }
            m.values().for_each(|x| values(x, out));
        }
        Json::Array(a) => a.iter().for_each(|x| values(x, out)),
        _ => {}
    }
}

#[test]
fn inch_values_keep_their_text() {
    let mut files: Vec<PathBuf> = fixtures()
        .into_iter()
        .filter(|p| name(p).starts_with("nist_"))
        .collect();
    files.extend(nist_files());
    let mut inch_files = 0;
    for path in files {
        let p = path.to_str().unwrap();
        let (json, _) = ok(&["pmi", "read", p]);
        let b = bytes(&path);
        let text = String::from_utf8_lossy(&b);
        let tokens = real_tokens(&text);
        let mut vs = Vec::new();
        values(&json["parts"], &mut vs);
        let inch: Vec<&str> = vs
            .iter()
            .filter(|(_, u)| *u == "in")
            .map(|(v, _)| *v)
            .collect();
        if inch.is_empty() {
            continue;
        }
        inch_files += 1;
        for v in inch {
            assert!(
                tokens.contains(v),
                "{}: inch value {v:?} is not a REAL token of the file",
                name(&path)
            );
        }
    }
    // ftc_07, stc_06 and stc_09 among the committed files.
    assert!(inch_files >= 3, "{inch_files} inch files");
}

/// `pmi read` of spool_fits (one part: datums, fits, tolerances, material, general tolerance)
/// as JSON, and the STEP path.
fn spool() -> (Json, String) {
    let path = ap242().join("specify/spool_fits.step.gz");
    let p = path.to_str().unwrap().to_string();
    let (json, _) = ok(&["pmi", "read", &p]);
    (json, p)
}

/// `pmi check` of `doc` against `step`.
fn check(step: &str, doc: &str, label: &str) -> Output {
    let file = scratch().join(format!("{label}.json"));
    std::fs::write(&file, doc).unwrap();
    quiddity(&["pmi", "check", step, file.to_str().unwrap()])
}

fn check_refused(step: &str, doc: &Json, label: &str) -> String {
    let out = check(step, &doc.to_string(), label);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(1), "{label}: {stderr}");
    assert!(out.stdout.is_empty(), "{label}");
    stderr
}

#[test]
fn pmi_check_accepts_what_pmi_read_writes_and_prints_it_canonically() {
    for path in fixtures() {
        let p = path.to_str().unwrap();
        let (_, read_out) = ok(&["pmi", "read", p]);
        let out = check(p, &String::from_utf8_lossy(&read_out), &name(&path));
        assert_eq!(
            out.status.code(),
            Some(0),
            "{p}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, read_out, "{p}");
    }
}

#[test]
fn pmi_check_refusals_name_the_json_path() {
    let (json, step) = spool();
    let pmi = &json["parts"][0]["pmi"];
    assert!(pmi["dimensions"].as_array().unwrap().len() >= 4);

    // Not JSON.
    let out = check(&step, "{\"format\": ", "invalid");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not JSON"));

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["tolerances"][0]["kind"] = json!("runout");
    let err = check_refused(&step, &bad, "unknown-kind");
    assert!(
        err.contains("parts[0].pmi.tolerances[0].kind: unknown term \"runout\""),
        "{err}"
    );

    // A misspelt standard term is refused, never kept as a free-text name; a name the practice
    // does not list must be written {"other": …}, and an `other` naming a standard term is refused.
    let size_kind = |kind: Json| {
        let mut d = json.clone();
        d["parts"][0]["pmi"]["dimensions"][0]["kind"]["size"]["kind"] = kind;
        d
    };
    let err = check_refused(&step, &size_kind(json!("Diamter")), "misspelt-size-kind");
    assert!(
        err.contains("parts[0].pmi.dimensions[0].kind.size.kind: unknown term \"Diamter\""),
        "{err}"
    );
    let err = check_refused(
        &step,
        &size_kind(json!({"other": "diameter"})),
        "other-standard-size-kind",
    );
    assert!(
        err.contains(
            "parts[0].pmi.dimensions[0].kind.size.kind.other: \"diameter\" is a standard term"
        ),
        "{err}"
    );
    let out = check(
        &step,
        &size_kind(json!({"other": "chord"})).to_string(),
        "other-size-kind",
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["dimensions"][0]["kind"] =
        json!({"location": {"from": 2, "to": 3, "kind": "linear distanse", "directed": false}});
    let err = check_refused(&step, &bad, "misspelt-location-kind");
    assert!(
        err.contains(
            "parts[0].pmi.dimensions[0].kind.location.kind: unknown term \"linear distanse\""
        ),
        "{err}"
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["tolerances"][0]["zone"]["form"] = json!("within a cylindre");
    let err = check_refused(&step, &bad, "misspelt-zone-form");
    assert!(
        err.contains("parts[0].pmi.tolerances[0].zone.form: unknown term \"within a cylindre\""),
        "{err}"
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["dimensions"][0]["qualifier"] = json!("maximun");
    let err = check_refused(&step, &bad, "misspelt-qualifier");
    assert!(
        err.contains("parts[0].pmi.dimensions[0].qualifier: unknown term \"maximun\""),
        "{err}"
    );

    // A key named twice is refused, not resolved to its last value.
    let text = serde_json::to_string(&json).unwrap();
    let dup = text.replacen("{\"binding\":", "{\"format\":\"x\",\"binding\":", 1);
    assert_ne!(dup, text);
    let out = check(&step, &dup, "duplicate-key");
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("duplicate key \"format\""), "{err}");

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["tolerances"][0]["modifiers"] = json!(["MAXIMUM_MATERIAL_REQUIREMENT"]);
    let err = check_refused(&step, &bad, "upper-case-modifier");
    assert!(
        err.contains("parts[0].pmi.tolerances[0].modifiers[0]: unknown term"),
        "{err}"
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["dimensions"][0]["tolerance"] =
        json!({"fit": {"deviation": "Hx", "grade": "IT7"}});
    let err = check_refused(&step, &bad, "unknown-deviation");
    assert!(
        err.contains("parts[0].pmi.dimensions[0].tolerance.fit.deviation"),
        "{err}"
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["datums"][0]["colour"] = json!("red");
    let err = check_refused(&step, &bad, "unknown-field");
    assert!(
        err.contains("parts[0].pmi.datums[0].colour: unknown field"),
        "{err}"
    );

    let mut bad = json.clone();
    bad["extra"] = json!(1);
    let err = check_refused(&step, &bad, "unknown-top-field");
    assert!(err.contains("extra: unknown field"), "{err}");

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["features"][0] = json!({"items": [{"face": 100000}]});
    let err = check_refused(&step, &bad, "face-out-of-range");
    assert!(
        err.contains("parts[0].pmi.features[0].items[0].face: part 0 has"),
        "{err}"
    );
    assert!(err.contains("there is no face 100000"), "{err}");

    // Invariants: deviations with upper below lower; a datum label twice; a value as a number;
    // a reference to a missing feature; a flatness with datums.
    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["dimensions"][2]["tolerance"] = json!({"deviations": {
        "upper": {"value": "-0.039", "unit": "mm"},
        "lower": {"value": "-0.014", "unit": "mm"}}});
    let err = check_refused(&step, &bad, "upper-below-lower");
    assert!(
        err.contains("parts[0].pmi.dimensions[2].tolerance.deviations: upper bound"),
        "{err}"
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["datums"][1]["label"] = json!("A");
    let err = check_refused(&step, &bad, "label-twice");
    assert!(
        err.contains("parts[0].pmi: ") && err.contains("datum label A is used twice"),
        "{err}"
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["dimensions"][0]["nominal"]["value"] = json!(62.0);
    let err = check_refused(&step, &bad, "float-value");
    assert!(
        err.contains("parts[0].pmi.dimensions[0].nominal.value: expected a string"),
        "{err}"
    );

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["dimensions"][0]["nominal"]["value"] = json!("6,2");
    let err = check_refused(&step, &bad, "not-decimal");
    assert!(err.contains("is not a decimal"), "{err}");

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["datums"][0]["feature"] = json!(999);
    let err = check_refused(&step, &bad, "missing-feature");
    assert!(err.contains("names missing feature 999"), "{err}");

    let mut bad = json.clone();
    let flat = bad["parts"][0]["pmi"]["tolerances"]
        .as_array()
        .unwrap()
        .iter()
        .position(|t| t["kind"] == "flatness")
        .unwrap();
    bad["parts"][0]["pmi"]["tolerances"][flat]["datums"] = json!([{"references": [{"datum": 0}]}]);
    let err = check_refused(&step, &bad, "flatness-datums");
    assert!(err.contains("takes no datums"), "{err}");

    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["tolerances"][0]["datums"] = json!([]);
    let err = check_refused(&step, &bad, "empty-system");
    assert!(
        err.contains("parts[0].pmi.tolerances[0].datums: a datum system has 0"),
        "{err}"
    );

    // A length where an angle belongs, and an angle unit on a tolerance magnitude.
    let mut bad = json.clone();
    bad["parts"][0]["pmi"]["tolerances"][0]["magnitude"]["unit"] = json!("deg");
    let err = check_refused(&step, &bad, "angle-magnitude");
    assert!(
        err.contains("parts[0].pmi.tolerances[0].magnitude.unit: expected a length"),
        "{err}"
    );

    // The binding: another file, another format version. Another reader version is accepted:
    // where it states what this reader reads, nothing is added.
    let mut bad = json.clone();
    bad["binding"]["sha256"] = json!("0".repeat(64));
    let err = check_refused(&step, &bad, "sha256");
    assert!(err.contains("binding.sha256"), "{err}");
    let mut other = json.clone();
    other["binding"]["reader"] = json!("haecceity-pmi-read/0");
    let out = check(&step, &other.to_string(), "reader");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "another reader: {stderr}");
    let checked: Json = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(checked, other, "another reader: the document as it states");
    let mut bad = json.clone();
    bad["version"] = json!(999);
    let err = check_refused(&step, &bad, "version");
    assert!(
        err.contains("version: version 999 is not supported"),
        "{err}"
    );
    let mut bad = json.clone();
    bad.as_object_mut().unwrap().remove("version");
    let err = check_refused(&step, &bad, "no-version");
    assert!(err.contains("version: missing"), "{err}");

    // A part the file does not have, a part listed twice, a wrong name.
    let mut bad = json.clone();
    bad["parts"][0]["part"] = json!(5);
    let err = check_refused(&step, &bad, "no-part");
    assert!(err.contains("parts[0].part: the file has 1 parts"), "{err}");
    let mut bad = json.clone();
    let p0 = bad["parts"][0].clone();
    bad["parts"].as_array_mut().unwrap().push(p0);
    let err = check_refused(&step, &bad, "part-twice");
    assert!(
        err.contains("parts[1].part: part 0 is listed twice"),
        "{err}"
    );
    let mut bad = json.clone();
    bad["parts"][0]["name"] = json!("not the part");
    let err = check_refused(&step, &bad, "name");
    assert!(err.contains("parts[0].name"), "{err}");
}

#[test]
fn hand_written_pmi_is_accepted_in_the_documented_form() {
    // What a consumer such as specify-core writes: datums A and B, Ø62 H7, a g6 shaft with
    // deviations wholly below nominal, a position with Ⓜ to A|B, a flatness, a general
    // tolerance; optional fields left out.
    let (json, step) = spool();
    let doc = json!({
        "format": "quiddity-pmi",
        "version": pmi_json::VERSION,
        "binding": json["binding"],
        "parts": [{"part": 0, "pmi": {
            "features": [
                {"items": [{"face": 69}]},
                {"items": [{"face": 55}]},
                {"items": [{"face": 0}, {"face": 16}]},
            ],
            "datums": [{"label": "A", "feature": 0}, {"label": "B", "feature": 1}],
            "dimensions": [
                {"kind": {"size": {"feature": 1, "kind": "diameter"}},
                 "nominal": {"value": "62", "unit": "mm"},
                 "tolerance": {"fit": {"deviation": "H", "grade": "IT7"}}},
                {"kind": {"size": {"feature": 2, "kind": "diameter"}},
                 "nominal": {"value": "130", "unit": "mm"},
                 "tolerance": {"deviations": {"upper": {"value": "-0.014", "unit": "mm"},
                                              "lower": {"value": "-0.039", "unit": "mm"}}}},
            ],
            "tolerances": [
                {"kind": "position", "target": {"feature": 2},
                 "magnitude": {"value": "0.2", "unit": "mm"},
                 "zone": {"form": "cylindrical or circular"},
                 "modifiers": ["maximum_material_requirement"],
                 "datums": [{"references": [{"datum": 0}]}, {"references": [{"datum": 1}]}]},
                {"kind": "flatness", "target": {"feature": 0},
                 "magnitude": {"value": "0.02", "unit": "mm"}},
            ],
            "general": [{"class": {"text": "ISO 2768-mK"}}],
            "material": {"id": "Aluminium 6082-T6"},
        }}],
    });
    let out = check(&step, &doc.to_string(), "hand-written");
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let back: Json = serde_json::from_slice(&out.stdout).unwrap();
    let p = &back["parts"][0]["pmi"];
    // The text is kept as given; the ISO 2768 classes are recognised from it.
    assert_eq!(p["dimensions"][0]["nominal"]["value"], "62");
    assert_eq!(
        p["general"][0],
        json!({"class": {"text": "ISO 2768-mK", "standard": {"linear": "m", "geometric": "K"}}})
    );
    // A stated standard that disagrees with the text is refused.
    let mut bad = doc.clone();
    bad["parts"][0]["pmi"]["general"][0]["class"]["standard"] = json!({"linear": "f"});
    let err = check_refused(&step, &bad, "standard-disagrees");
    assert!(
        err.contains("parts[0].pmi.general[0].class.standard: does not agree"),
        "{err}"
    );
}

// ---------------------------------------------------------------------------------------------
// pmi write
// ---------------------------------------------------------------------------------------------

/// `pmi write <step> <label.json> -o <label.out.step> <extra>` with `doc` as the JSON; the
/// output's path (removed first) and the process's output.
fn write_cli(step: &str, doc: &Json, label: &str, extra: &[&str]) -> (PathBuf, Output) {
    let json = scratch().join(format!("{label}.json"));
    std::fs::write(&json, doc.to_string()).unwrap();
    let out = scratch().join(format!("{label}.out.step"));
    let _ = std::fs::remove_file(&out);
    let mut args = vec![
        "pmi",
        "write",
        step,
        json.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
    ];
    args.extend(extra);
    let output = quiddity(&args);
    (out, output)
}

/// A write that must be refused (exit 1, nothing on stdout, the output not created and no
/// temporary file left beside it); its stderr.
fn write_refused(out: &Path, output: &Output, label: &str) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{label}: {stderr}");
    assert!(output.stdout.is_empty(), "{label} printed a result");
    assert!(stderr.starts_with("quiddity: "), "{label}: {stderr}");
    assert!(!out.exists(), "{label}: the output was created");
    no_temporary_left(out, label);
    stderr
}

/// No `.<name>.<pid>.tmp` beside `out`.
fn no_temporary_left(out: &Path, label: &str) {
    let name = out.file_name().unwrap().to_string_lossy().into_owned();
    for e in std::fs::read_dir(out.parent().unwrap()).unwrap() {
        let n = e.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !(n.starts_with(&format!(".{name}.")) && n.ends_with(".tmp")),
            "{label}: temporary {n} left"
        );
    }
}

/// A write that must succeed with empty stderr: its report and stdout.
fn write_ok(output: &Output, label: &str) -> (Json, Vec<u8>) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{label}: {stderr}");
    assert!(stderr.is_empty(), "{label}: {stderr}");
    let report: Json = serde_json::from_slice(&output.stdout).expect("the report is JSON");
    assert_eq!(report["format"], pmi_json::WRITE_FORMAT, "{label}");
    (report, output.stdout.clone())
}

/// The refusals a `write refused: not written: part P Item(i): why; part …` message lists:
/// `(part, item kind, index, reason)`.
fn refusals(stderr: &str) -> Vec<(usize, String, Option<usize>, String)> {
    let Some((_, list)) = stderr.split_once("write refused: not written: ") else {
        return Vec::new();
    };
    list.trim_end()
        .split("; part ")
        .map(|seg| {
            let seg = seg.strip_prefix("part ").unwrap_or(seg);
            let (part, rest) = seg.split_once(' ').unwrap();
            let (item, why) = rest.split_once(": ").unwrap();
            let (kind, index) = match item.split_once('(') {
                Some((k, i)) => (k, Some(i.trim_end_matches(')').parse().unwrap())),
                None => (item, None),
            };
            (
                part.parse().unwrap(),
                kind.to_string(),
                index,
                why.to_string(),
            )
        })
        .collect()
}

/// A refusal's pin key, as `references/pmi_write.json` "roundtrip" "refused" writes it (the
/// writer's `pmi_roundtrip.rs`): kind and reason, digits as `N`, a datum's label as `…`.
fn refusal_key(kind: &str, why: &str) -> String {
    let why = match why.strip_prefix("datum ").and_then(|r| r.split_once(' ')) {
        Some((_, rest)) if kind == "Datum" => format!("datum … {rest}"),
        _ => why.to_string(),
    };
    let why: String = why
        .chars()
        .map(|c| if c.is_ascii_digit() { 'N' } else { c })
        .collect();
    format!("{kind}: {why}")
}

/// The items no other item references (notes, tolerance relations, attribute sets, hole
/// definitions), by their refusal kind and JSON list: a document without them keeps every other
/// reference valid.
const LEAF_ITEMS: [(&str, &str); 4] = [
    ("Note", "notes"),
    ("ToleranceRelation", "tolerance_relations"),
    ("Attribute", "attributes"),
    ("Hole", "holes"),
];

/// `doc` without the refused leaf items, or `None` when a refused item is not a leaf.
fn without_refused_leaves(
    doc: &Json,
    refused: &[(usize, String, Option<usize>, String)],
) -> Option<Json> {
    let mut doc = doc.clone();
    let mut gone: BTreeMap<(usize, &str), BTreeSet<usize>> = BTreeMap::new();
    for (part, kind, index, _) in refused {
        let (_, list) = LEAF_ITEMS.iter().find(|(k, _)| k == kind)?;
        gone.entry((*part, list)).or_default().insert((*index)?);
    }
    for ((part, list), indices) in gone {
        let entry = doc["parts"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|p| p["part"] == part)
            .unwrap();
        let pmi = entry["pmi"].as_object_mut().unwrap();
        let kept: Vec<Json> = pmi[list]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(i, _)| !indices.contains(i))
            .map(|(_, x)| x.clone())
            .collect();
        if kept.is_empty() {
            pmi.remove(list);
        } else {
            pmi.insert(list.to_string(), Json::Array(kept));
        }
    }
    Some(doc)
}

/// The stem `references/pmi_write.json` names a file by.
fn stem(path: &Path) -> String {
    name(path)
        .trim_end_matches(".gz")
        .trim_end_matches(".step")
        .trim_end_matches(".stp")
        .to_string()
}

/// Each written part of `doc` against the parts read back (`back`, a `pmi read` document), as
/// stated: values' text and units included. The problems.
fn read_back_differences(doc: &Json, back: &Json, label: &str) -> Vec<String> {
    let written = pmi_json::document_from_json(doc).unwrap();
    let back = pmi_json::document_from_json(back).unwrap();
    let mut out = Vec::new();
    for p in &written.parts {
        let read = &back.parts[p.part.0];
        assert_eq!(read.part, p.part);
        for d in differences_as_stated(&pmi::write::standard_form(&p.pmi), &read.pmi) {
            out.push(format!("{label} part {}: {d}", p.part.0));
        }
    }
    out
}

/// read → write (replace, presentation removed) → read through the command line, for every
/// fixture and NIST file, against the writer's own round trip pins (`references/pmi_write.json`
/// "roundtrip", of the same file by sha256):
///
/// - The JSON `pmi read` printed is written back as it is. Where the writer refuses items, the
///   write is refused (exit 1, nothing created), naming exactly the pinned refusals. Where those
///   are all items no other item references (notes, tolerance relations, attribute sets,
///   holes), they are left out of the JSON and the write repeated.
/// - A write the pin records as refused by the removal plan is refused so.
/// - Otherwise the output reads back as the JSON written (by meaning, every value's text and
///   unit as stated), with the pinned number of presentation instances removed and the pinned
///   edition note; the read-back JSON written again reads back as the same JSON, byte for byte
///   (a fixed point: the first round trip only merges features of equal items); and with
///   `--presentation refuse` the write is refused naming the pinned number of presentation
///   blockers, or written where the pin says so.
#[test]
fn pmi_write_replace_round_trips_through_the_command_line() {
    let pins: Json = serde_json::from_str(
        &std::fs::read_to_string(common::fixtures().join("references/pmi_write.json")).unwrap(),
    )
    .unwrap();
    let mut files = fixtures();
    let nist = nist_files();
    let with_nist = !nist.is_empty();
    // NIST's files that are not among the committed ones (by stem).
    let committed: BTreeSet<String> = files.iter().map(|p| stem(p)).collect();
    files.extend(nist.into_iter().filter(|p| !committed.contains(&stem(p))));
    let results = common::parallel::map(&files, |path| roundtrip_cli(path, &pins["roundtrip"]));
    let mut problems = Vec::new();
    let mut written = 0;
    for (p, w) in results {
        problems.extend(p);
        written += usize::from(w);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // All 21 committed inputs now write: CTC-01/03 keep absent values, FTC-06
    // keeps unread shared support, and anonymous units resolve by entity.
    // The optional archive adds STC-07/08 to those committed inputs.
    assert_eq!(written, if with_nist { 23 } else { 21 }, "files written");
}

/// One file of [`pmi_write_replace_round_trips_through_the_command_line`]: its problems, and
/// whether it was written.
fn roundtrip_cli(path: &Path, pins: &Json) -> (Vec<String>, bool) {
    let mut problems = Vec::new();
    let stem = stem(path);
    let p = path.to_str().unwrap();
    let Some(pin) = pins.get(&stem) else {
        return (vec![format!("{stem}: not pinned")], false);
    };
    let (doc, _) = ok(&["pmi", "read", p]);
    if pin["sha256"] != doc["binding"]["sha256"] {
        return (
            vec![format!("{stem}: the pin is of another file of this name")],
            false,
        );
    }
    let replace = ["--mode", "replace", "--presentation", "remove"];
    let (out, output) = write_cli(p, &doc, &format!("rt-{stem}"), &replace);
    let mut doc = doc;
    let mut output = output;
    if let Some(refused) = pin.get("refused").and_then(|r| r.as_object()) {
        let stderr = write_refused(&out, &output, &stem);
        let listed = refusals(&stderr);
        let mut keys: BTreeMap<String, u64> = BTreeMap::new();
        for (_, kind, _, why) in &listed {
            *keys.entry(refusal_key(kind, why)).or_insert(0) += 1;
        }
        let pinned: BTreeMap<String, u64> = refused
            .iter()
            .map(|(k, v)| (k.clone(), v.as_u64().unwrap()))
            .collect();
        if keys != pinned {
            problems.push(format!(
                "{stem}: refusals {keys:?}, pinned {pinned:?}\n  {stderr}"
            ));
            return (problems, false);
        }
        let Some(stripped) = without_refused_leaves(&doc, &listed) else {
            return (problems, false);
        };
        doc = stripped;
        output = write_cli(p, &doc, &format!("rt-{stem}"), &replace).1;
    }
    if let Some(e) = pin.get("error").and_then(|e| e.as_str()) {
        let stderr = write_refused(&out, &output, &stem);
        if !e.starts_with("removal refused") || !stderr.contains("removal refused") {
            problems.push(format!("{stem}: pinned {e:?}, refused: {stderr}"));
        }
        return (problems, false);
    }
    if output.status.code() != Some(0) {
        problems.push(format!(
            "{stem}: not written: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
        return (problems, false);
    }
    let (report, _) = write_ok(&output, &stem);
    let note_count: usize = doc["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["pmi"]["notes"].as_array().map_or(0, Vec::len))
        .sum();
    assert_eq!(
        report["note_migrations"].as_array().unwrap().len(),
        note_count,
        "{stem}: each legacy note migration is reported"
    );
    if report["presentation_removed"].as_array().unwrap().len() as u64
        != pin["presentation removed"].as_u64().unwrap()
    {
        problems.push(format!(
            "{stem}: {} presentation instances removed, pinned {}",
            report["presentation_removed"].as_array().unwrap().len(),
            pin["presentation removed"]
        ));
    }
    if report.get("edition_undetermined").is_some() != pin.get("edition").is_some() {
        problems.push(format!("{stem}: the edition note is not the pinned one"));
    }
    let o = out.to_str().unwrap();
    let (back, _) = ok(&["pmi", "read", o]);
    if report["binding"] != back["binding"] {
        problems.push(format!("{stem}: the report's binding is not the output's"));
    }
    problems.extend(read_back_differences(&doc, &back, &stem));

    // A fixed point: the read-back JSON written again reads back as itself.
    let (out2, output2) = write_cli(o, &back, &format!("rt2-{stem}"), &replace);
    write_ok(&output2, &format!("{stem} again"));
    let (back2, _) = ok(&["pmi", "read", out2.to_str().unwrap()]);
    // Each written file states its own STEP instance numbers; the rest is a fixed point.
    if pmi_json::without_instances(back2.clone())["parts"]
        != pmi_json::without_instances(back.clone())["parts"]
    {
        problems.push(format!("{stem}: the second round trip changed the JSON"));
    }

    // Policy Refuse: refused naming the presentation, or written, as pinned.
    let refuse = ["--mode", "replace", "--presentation", "refuse"];
    let (out3, output3) = write_cli(p, &doc, &format!("rt3-{stem}"), &refuse);
    match pin["refuse policy"].as_str().unwrap() {
        "written" => {
            write_ok(&output3, &format!("{stem} refuse"));
        }
        pinned => {
            let stderr = write_refused(&out3, &output3, &format!("{stem} refuse"));
            let presentation = stderr
                .split("; #")
                .filter(|b| b.contains(" (presentation) ") || b.contains(" (validation-property) "))
                .count();
            let n: usize = pinned
                .strip_prefix("refused: ")
                .and_then(|r| r.split(' ').next())
                .and_then(|n| n.parse().ok())
                .unwrap();
            if !stderr.contains("removal refused (Refuse)") || presentation != n {
                problems.push(format!(
                    "{stem}: policy refuse: {presentation} presentation blockers named, pinned \
                     {pinned:?}"
                ));
            }
        }
    }
    (problems, true)
}

/// spool_fits' complete reading, including legacy notes to migrate, and the STEP path.
fn spool_writable() -> (Json, String) {
    spool()
}

#[test]
fn shared_carrier_exemptions_use_structural_report_conditions() {
    for (case, condition, count) in [
        ("pmi_gaps", "shared-carrier-controlled-pair", 2),
        (
            "datum_targets_shared_support",
            "shared-carrier-datum-target-support",
            5,
        ),
    ] {
        let source = ap242().join(format!("write-presentation/{case}.step.gz"));
        let step = source.to_str().unwrap();
        let (doc, _) = ok(&["pmi", "read", step]);
        let (_, output) = write_cli(step, &doc, case, &["--mode", "replace"]);
        let (report, _) = write_ok(&output, case);
        let exemptions = report["geometry_carrier_exemptions"].as_array().unwrap();
        assert_eq!(exemptions.len(), count, "{case}");
        for exemption in exemptions {
            assert_eq!(exemption["condition"], condition, "{case}");
            assert_eq!(exemption["part"], 0, "{case}");
            assert_ne!(exemption["aspect"], exemption["feature"], "{case}");
        }
    }
}

/// The same write twice gives the same bytes and the same report; a `.gz` output is the same
/// text gzipped; the inch NIST fixtures' values keep their text through read → replace → read
/// (every inch value read back is a REAL token of the written file and was in the JSON written).
#[test]
fn pmi_write_is_deterministic_and_keeps_inch_values_as_stated() {
    let (doc, step) = spool_writable();
    let args = ["--mode", "replace"];
    let (out, o1) = write_cli(&step, &doc, "det", &args);
    let (_, s1) = write_ok(&o1, "det");
    let b1 = std::fs::read(&out).unwrap();
    let (out, o2) = write_cli(&step, &doc, "det", &args);
    let (_, s2) = write_ok(&o2, "det again");
    assert_eq!(std::fs::read(&out).unwrap(), b1, "the same bytes");
    assert_eq!(s1, s2, "the same report");
    let gz = scratch().join("det.out.step.gz");
    let json = scratch().join("det.json");
    let output = quiddity(&[
        "pmi",
        "write",
        &step,
        json.to_str().unwrap(),
        "-o",
        gz.to_str().unwrap(),
        "--mode",
        "replace",
    ]);
    write_ok(&output, "gz");
    assert_eq!(bytes(&gz), b1, "the gzipped output is the same text");

    let mut inch_files = 0;
    for path in fixtures() {
        let n = name(&path);
        let leaves_only = ["ftc_07", "stc_06", "stc_09"].iter().any(|s| n.contains(s));
        if !leaves_only {
            continue;
        }
        let p = path.to_str().unwrap();
        let (mut doc, _) = ok(&["pmi", "read", p]);
        for part in doc["parts"].as_array_mut().unwrap() {
            let pmi = part["pmi"].as_object_mut().unwrap();
            pmi.remove("attributes");
            // The writer refuses hole definitions (docs/step-ap242.md, Q-holes).
            pmi.remove("holes");
        }
        let (out, output) = write_cli(p, &doc, &format!("inch-{n}"), &args);
        write_ok(&output, &n);
        let (back, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
        let text = String::from_utf8_lossy(&bytes(&out)).into_owned();
        let tokens = real_tokens(&text);
        let (mut was, mut now) = (Vec::new(), Vec::new());
        values(&doc["parts"], &mut was);
        values(&back["parts"], &mut now);
        let inch = |v: &[(&str, &Json)]| -> BTreeSet<String> {
            v.iter()
                .filter(|(_, u)| *u == "in")
                .map(|(v, _)| v.to_string())
                .collect()
        };
        let (was, now) = (inch(&was), inch(&now));
        assert!(!now.is_empty(), "{n}: inch values");
        assert_eq!(was, now, "{n}: the inch values' texts");
        for v in &now {
            assert!(tokens.contains(v.as_str()), "{n}: {v:?} is not in the file");
        }
        inch_files += 1;
    }
    assert_eq!(inch_files, 3);
}

/// Every refusal names its cause on stderr, exits 1, and creates nothing: a document bound to
/// another file, a remove naming PMI to write, presentation in the way under
/// `--presentation refuse` or invalid parameters; an existing file at the destination is left as it was.
#[test]
fn pmi_write_refusals_name_the_cause_and_create_nothing() {
    let (doc, step) = spool_writable();
    let mut other = doc.clone();
    other["binding"]["sha256"] = json!("0".repeat(64));
    let (out, o) = write_cli(&step, &other, "another-file", &[]);
    let err = write_refused(&out, &o, "another file");
    assert!(err.contains("binding.sha256"), "{err}");
    assert!(err.contains("numbered for another file"), "{err}");

    // Not a refusal: a document of another reader version is written as it states.
    let mut other = doc.clone();
    other["binding"]["reader"] = json!("haecceity-pmi-read/0");
    let (out, o) = write_cli(&step, &other, "another-reader", &["--mode", "replace"]);
    let (report, _) = write_ok(&o, "another reader");
    assert!(out.exists(), "another reader: the output was not written");
    assert!(
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["kind"] != "conflict"),
        "another reader stating what this reader reads: {report}"
    );

    let (out, o) = write_cli(&step, &doc, "remove-with-pmi", &["--mode", "remove"]);
    let err = write_refused(&out, &o, "remove with PMI");
    assert!(
        err.contains("remove names part 0 with PMI to write"),
        "{err}"
    );

    let refuse = ["--mode", "replace", "--presentation", "refuse"];
    let (out, o) = write_cli(&step, &doc, "presentation", &refuse);
    let err = write_refused(&out, &o, "presentation");
    assert!(err.contains("removal refused (Refuse)"), "{err}");
    assert!(
        err.contains("draughting_model_item_association (presentation) references removed"),
        "{err}"
    );

    let mut integer = doc.clone();
    integer["parts"][0]["pmi"]["dimensions"][0]["nominal"]["value"] = json!("62");
    let (out, result) = write_cli(&step, &integer, "integer-real", &["--mode", "replace"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let (reread, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
    assert_eq!(
        reread["parts"][0]["pmi"]["dimensions"][0]["nominal"]["value"],
        "62."
    );

    let ctc02 = ap242().join("nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let p = ctc02.to_str().unwrap();
    let (nist, _) = ok(&["pmi", "read", p]);
    let (out, o) = write_cli(p, &nist, "datum-targets", &["--mode", "replace"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let report: Json = serde_json::from_slice(&o.stdout).unwrap();
    let conflicts = report["practice_schema_conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 9);
    assert!(
        conflicts
            .iter()
            .all(|v| v["rule"] == "datum_target.WR5" && v["id"].as_u64().is_some())
    );
    let (read, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
    assert_eq!(
        read["parts"][0]["pmi"]["datum_targets"],
        nist["parts"][0]["pmi"]["datum_targets"]
    );
    no_temporary_left(&out, "datum targets");

    // An existing destination stays as it was.
    let json = scratch().join("keep.json");
    std::fs::write(&json, other.to_string()).unwrap();
    let keep = scratch().join("keep.step");
    std::fs::write(&keep, b"untouched").unwrap();
    let o = quiddity(&[
        "pmi",
        "write",
        &step,
        json.to_str().unwrap(),
        "-o",
        keep.to_str().unwrap(),
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(std::fs::read(&keep).unwrap(), b"untouched");
    no_temporary_left(&keep, "keep");
}

/// A document read by another reader version that differs from this reader's reading in one
/// dimension: `pmi check`, `pmi write` and `brep --pmi` accept it, write it as it states, and
/// warn with a `conflict` naming the dimension as each side has it.
#[test]
fn another_readers_document_is_accepted_with_a_warning_per_differing_item() {
    let (doc, step) = spool_writable();
    let mut old = doc.clone();
    old["binding"]["reader"] = json!("haecceity-pmi-read/19");
    let nominal = &mut old["parts"][0]["pmi"]["dimensions"][0]["nominal"];
    assert_eq!(nominal["value"], "62.");
    nominal["value"] = json!("63.");
    let warned = |findings: &Json, label: &str| {
        let conflicts: Vec<&str> = findings
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["kind"] == "conflict")
            .map(|f| {
                assert_eq!(f["entity"], "dimension", "{label}: {f}");
                assert_eq!(f["part"], 0, "{label}: {f}");
                f["detail"].as_str().unwrap()
            })
            .collect();
        assert_eq!(conflicts.len(), 2, "{label}: {conflicts:?}");
        assert!(
            conflicts[0].starts_with(&format!(
                "the document (haecceity-pmi-read/19) states this dimension, which {} does \
                 not read from the file: size Diameter",
                pmi_json::READER
            )) && conflicts[0].contains("nominal 63.Millimetre"),
            "{label}: {}",
            conflicts[0]
        );
        assert!(
            conflicts[1].starts_with(&format!(
                "{} reads this dimension from the file, which the document \
                 (haecceity-pmi-read/19) does not state: size Diameter",
                pmi_json::READER
            )) && conflicts[1].contains("nominal 62.Millimetre"),
            "{label}: {}",
            conflicts[1]
        );
    };

    let out = check(&step, &old.to_string(), "reader-19");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "check: {stderr}");
    let checked: Json = serde_json::from_slice(&out.stdout).unwrap();
    warned(&checked["findings"], "check");
    assert_eq!(
        checked["parts"], old["parts"],
        "check: the parts as the document states"
    );

    let (out, o) = write_cli(&step, &old, "reader-19", &["--mode", "replace"]);
    let (report, _) = write_ok(&o, "write");
    warned(&report["findings"], "write");
    let (back, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
    assert!(
        back["parts"][0]["pmi"]["dimensions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["nominal"]["value"] == "63."),
        "write: the document's value is written"
    );

    let json = scratch().join("reader-19.json");
    let brep_out = scratch().join("reader-19.brep.step");
    let (report, _) = ok(&[
        "brep",
        &step,
        "-o",
        brep_out.to_str().unwrap(),
        "--pmi",
        json.to_str().unwrap(),
    ]);
    warned(&report["pmi"]["findings"], "brep");
    assert!(brep_out.exists(), "brep: the output was not written");
}

/// Add of a standard the part already states (NIST FTC-07's ASME Y14.41-2003) is that standard:
/// nothing is written, and the output is the input's text. Add of a second material (spool_fits
/// already names one) is accepted by the writer but fails the read-back (the reader finds two
/// material names): refused as not verifying, creating nothing.
#[test]
fn pmi_write_add_of_a_stated_standard_writes_nothing_and_a_second_material_does_not_verify() {
    let ftc07 = ap242().join("nist/nist_ftc_07_asme1_ap242-e2.stp.gz");
    let p = ftc07.to_str().unwrap();
    let (mut doc, _) = ok(&["pmi", "read", p]);
    let standards = doc["parts"][0]["pmi"]["standards"].clone();
    assert!(
        !standards.as_array().unwrap().is_empty(),
        "FTC-07 states a standard"
    );
    doc["parts"][0]["pmi"] = json!({ "standards": standards });
    let (out, o) = write_cli(p, &doc, "stated-standard", &[]);
    let (report, _) = write_ok(&o, "stated standard");
    assert_eq!(report["instances"]["added"], 0, "{report}");
    assert_eq!(bytes(&out), bytes(&ftc07), "the output is the input's text");

    let (mut doc, step) = spool_writable();
    assert!(doc["parts"][0]["pmi"]["material"].is_object());
    doc["parts"][0]["pmi"] = json!({ "material": { "id": "Steel" } });
    let (out, o) = write_cli(&step, &doc, "second-material", &[]);
    let err = write_refused(&out, &o, "second material");
    assert!(
        err.contains("not written: the output does not verify"),
        "{err}"
    );
    assert!(err.contains("material only in the second"), "{err}");
}

/// A destination that exists is replaced in place when the write verifies: through a symbolic
/// link to its target (the link stays a link), keeping the target's permissions.
#[cfg(unix)]
#[test]
fn pmi_write_replaces_an_existing_destination_through_a_link_keeping_its_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let (doc, step) = spool_writable();
    let dir = scratch().join("link");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("real")).unwrap();
    let target = dir.join("real/out.step");
    std::fs::write(&target, b"old").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
    let link = dir.join("out.step");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let json = dir.join("doc.json");
    std::fs::write(&json, doc.to_string()).unwrap();
    let o = quiddity(&[
        "pmi",
        "write",
        &step,
        json.to_str().unwrap(),
        "-o",
        link.to_str().unwrap(),
        "--mode",
        "replace",
    ]);
    write_ok(&o, "through a link");
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let m = std::fs::metadata(&target).unwrap();
    assert_eq!(m.permissions().mode() & 0o777, 0o640);
    assert_ne!(std::fs::read(&target).unwrap(), b"old");
    no_temporary_left(&target, "through a link");
}

/// Add onto a corpus part (AP214, no PMI): written as AP242 (decision 1), every item read back,
/// a datum feature symbol for A; then remove: the part reads back as it did at first.
/// Add refuses AP203 source repairs atomically; Replace reports the closed repairs.
/// Instances outside that repair list remain refused in either mode.
#[test]
fn pmi_write_add_then_remove_returns_a_corpus_part_to_its_pmi() {
    let Some(corpus) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
        eprintln!("corpus not found; set QUIDDITY_CORPUS");
        return;
    };
    let path = corpus.join("cadgenbench/flanged_spool_132.step");
    let p = path.to_str().unwrap();
    let (original, _) = ok(&["pmi", "read", p]);
    let add = json!({
        "format": "quiddity-pmi",
        "version": pmi_json::VERSION,
        "binding": original["binding"],
        "parts": [{"part": 0, "pmi": {
            "features": [{"items": [{"face": 69}]}, {"items": [{"face": 55}]}],
            "datums": [{"label": "A", "feature": 0}],
            "dimensions": [
                {"kind": {"size": {"feature": 1, "kind": "diameter"}},
                 "nominal": {"value": "62.", "unit": "mm"},
                 "tolerance": {"fit": {"deviation": "H", "grade": "IT7"}}},
            ],
            "tolerances": [
                {"kind": "flatness", "target": {"feature": 0},
                 "magnitude": {"value": "0.02", "unit": "mm"}},
                {"kind": "perpendicularity", "target": {"feature": 1},
                 "magnitude": {"value": "0.05", "unit": "mm"},
                 "zone": {"form": "cylindrical or circular"},
                 "datums": [{"references": [{"datum": 0}]}]},
            ],
            "general": [{"class": {"text": "ISO 2768-mK"}}],
            "material": {"id": "Aluminium 6082-T6"},
        }}],
    });
    let (out, o) = write_cli(p, &add, "corpus-add", &[]);
    let (report, _) = write_ok(&o, "add");
    assert_eq!(report["mode"], "add");
    assert_eq!(
        report["file_schema"]["to"],
        "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 7 1 4 }"
    );
    assert_eq!(report["datum_symbols"], json!([{"part": 0, "labels": "A"}]));
    assert_eq!(report["repairs"], json!([]));
    let added = out.to_str().unwrap().to_string();
    let (back, _) = ok(&["pmi", "read", &added]);
    let d = read_back_differences(&add, &back, "add");
    assert!(d.is_empty(), "{}", d.join("\n"));

    let mut remove = back.clone();
    remove["parts"] = json!([{"part": 0, "pmi": {}}]);
    remove.as_object_mut().unwrap().remove("findings");
    let (out, o) = write_cli(&added, &remove, "corpus-remove", &["--mode", "remove"]);
    let (report, _) = write_ok(&o, "remove");
    assert_eq!(report["mode"], "remove");
    assert_eq!(report["instances"]["added"], 0);
    let (after, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
    assert_eq!(after["parts"], original["parts"]);
    assert_eq!(after["findings"], original["findings"]);

    let ap203 = corpus.join("nist/nist_ctc_01_asme1_rd.stp");
    let p = ap203.to_str().unwrap();
    let (read, _) = ok(&["pmi", "read", p]);
    let mut doc = read.clone();
    doc["parts"] = json!([{"part": 0, "pmi": {"general": [{"class": {"text": "ISO 2768-m"}}]}}]);
    let (out, o) = write_cli(p, &doc, "edition-preserved", &[]);
    let error = write_refused(&out, &o, "edition preserved");
    assert!(
        error.contains("Add would change original entities [14, 15]"),
        "{error}"
    );
    let (out, o) = write_cli(p, &doc, "edition-repaired", &["--mode", "replace"]);
    let (report, _) = write_ok(&o, "edition repaired");
    assert_eq!(report["mode"], "replace");
    let repairs = report["repairs"].as_array().unwrap();
    assert_eq!(
        repairs
            .iter()
            .map(|r| (r["id"].as_u64().unwrap(), r["repair"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [(14, "R1"), (15, "R1")]
    );
    let before = haecceity::p21::Document::parse(std::fs::read(p).unwrap()).unwrap();
    let after = haecceity::p21::Document::parse(std::fs::read(&out).unwrap()).unwrap();
    for r in repairs {
        let id = r["id"].as_u64().unwrap();
        assert_eq!(
            r["original_record"].as_str().unwrap().as_bytes(),
            &before.bytes()[before.span(id).unwrap()]
        );
        assert_eq!(
            r["new_record"].as_str().unwrap().as_bytes(),
            &after.bytes()[after.span(id).unwrap()]
        );
    }
    let (back, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
    assert!(read_back_differences(&doc, &back, "add").is_empty());

    // The edition refusal remains for anything outside the closed repair list (an approved
    // item in neither select: edition 4 approval_item takes any representation_item).
    let mut bad_bytes = std::fs::read(p).unwrap();
    let at = bad_bytes.windows(7).rposition(|w| w == b"ENDSEC;").unwrap();
    bad_bytes.splice(
        at..at,
        b"#900000000=DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.);\n#900000001=CC_DESIGN_APPROVAL(#26,(#900000000));\n"
            .iter()
            .copied(),
    );
    let bad = scratch().join("bad-upgrade.step");
    std::fs::write(&bad, bad_bytes).unwrap();
    let p = bad.to_str().unwrap();
    let (read, _) = ok(&["pmi", "read", p]);
    doc["binding"] = read["binding"].clone();
    let (out, o) = write_cli(p, &doc, "edition", &[]);
    let err = write_refused(&out, &o, "edition");
    assert!(
        err.contains("cannot become AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"),
        "{err}"
    );
    assert!(err.contains("instances violate it: #"), "{err}");
    assert!(err.contains("#900000001"), "{err}");
}

/// Before/after audit: pin every semantic field and finding, excluding format/binding
/// versions, over the supplied NIST directory and the committed semantic AP242 models.
#[test]
fn derived_geometry_does_not_regress_any_nist_pmi() {
    use quiddity::kernel::express;
    use quiddity::kernel::p21::RawEntity;
    let baseline: Json =
        serde_json::from_slice(&std::fs::read(ap242().join("derived/nist-baseline.json")).unwrap())
            .unwrap();
    let mut checked = 0;
    for row in baseline.as_array().unwrap() {
        let file = row["file"].as_str().unwrap();
        let path = if file.ends_with(".gz") {
            ap242().join("nist").join(file)
        } else {
            let Some(corpus) = common::corpus_dir() else {
                continue;
            };
            corpus.join("nist").join(file)
        };
        let b = bytes(&path);
        assert_eq!(
            Binding::of(&b).sha256,
            row["source_sha256"].as_str().unwrap(),
            "{file}"
        );
        let (json, _) = ok(&["pmi", "read", path.to_str().unwrap()]);
        // The read-only STEP instance numbers are provenance, not semantic content.
        let json = pmi_json::without_instances(json);
        let semantic = json!({"parts": json["parts"], "findings": json["findings"]});
        let canonical = serde_json::to_vec(&semantic).unwrap();
        assert_eq!(
            Binding::of(&canonical).sha256,
            row["semantic_sha256"].as_str().unwrap(),
            "{file}: resolved PMI or findings changed"
        );
        let doc = Document::parse(b).unwrap();
        let is_a = |id, parent| match doc.get(id).unwrap() {
            RawEntity::Simple { name, .. } => express::is_a(&name.to_ascii_lowercase(), parent),
            RawEntity::Complex { parts, .. } => parts
                .iter()
                .any(|p| express::is_a(&p.name.to_ascii_lowercase(), parent)),
        };
        let dimensions = doc
            .ids()
            .filter(|&id| is_a(id, "dimensional_size") || is_a(id, "dimensional_location"))
            .count();
        let tolerances = doc
            .ids()
            .filter(|&id| is_a(id, "geometric_tolerance"))
            .count();
        let derived = doc
            .ids()
            .filter(|&id| is_a(id, "derived_shape_aspect"))
            .count();
        let parts = json["parts"].as_array().unwrap();
        let read_count = |field| {
            parts
                .iter()
                .map(|p| p["pmi"][field].as_array().map_or(0, Vec::len))
                .sum::<usize>()
        };
        assert_eq!(
            dimensions,
            row["dimensions_stated"].as_u64().unwrap() as usize,
            "{file}"
        );
        assert_eq!(
            tolerances,
            row["tolerances_stated"].as_u64().unwrap() as usize,
            "{file}"
        );
        assert_eq!(
            derived,
            row["derived_aspects"].as_u64().unwrap() as usize,
            "{file}"
        );
        assert_eq!(
            dimensions - read_count("dimensions"),
            row["refused_dimensions"].as_u64().unwrap() as usize,
            "{file}"
        );
        assert_eq!(
            tolerances - read_count("tolerances"),
            row["refused_tolerances"].as_u64().unwrap() as usize,
            "{file}"
        );
        println!(
            "{file}: derived={derived}; dimensions {}/{dimensions}; tolerances {}/{tolerances}; refused {} -> {}",
            read_count("dimensions"),
            read_count("tolerances"),
            row["refused_dimensions"].as_u64().unwrap()
                + row["refused_tolerances"].as_u64().unwrap(),
            dimensions + tolerances - read_count("dimensions") - read_count("tolerances")
        );
        checked += 1;
    }
    assert!(checked >= 7, "the committed AP242 files are always checked");
}

#[test]
fn preserved_normalizations_have_the_documented_json_shape() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/haecceity/tests/fixtures/xcaf/plate-legacy-datum-location.step.gz");
    let step = source.to_str().unwrap();
    let (mut doc, _) = ok(&["pmi", "read", step]);
    doc["parts"] = json!([{"part": 0, "pmi": {"general": [{"class": {"text": "ISO 2768-m"}}]}}]);
    let (_, output) = write_cli(step, &doc, "preserved-normalizations", &[]);
    let (report, _) = write_ok(&output, "preserved normalizations");
    assert_eq!(
        report["preserved_normalizations"],
        json!([
            {"id": 1004, "normalization": "legacy-endpoint-retirement"},
            {"id": 1109, "normalization": "legacy-endpoint-retirement"},
        ])
    );
    assert_eq!(report["instances"]["replaced"], 0);
    assert!(report.get("geometry_carrier_exemptions").is_none());
}

#[test]
fn ap214_product_type_rewrites_are_reported() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/haecceity/tests/fixtures/ap214_product_type.step");
    let step = path.to_str().unwrap();
    let (mut doc, _) = ok(&["pmi", "read", step]);
    doc["parts"] = json!([{"part": 0, "pmi": {
        "features": [{"items": [{"face": 3}]}],
        "tolerances": [{"kind": "flatness", "target": {"feature": 0},
            "magnitude": {"value": "0.05", "unit": "mm"}}],
        "material": {"id": "6061-T6"},
    }}]);
    let (out, output) = write_cli(step, &doc, "product-type-preserved", &[]);
    let error = write_refused(&out, &output, "product type preserved");
    assert!(
        error.contains("Add would change original entities [132]"),
        "{error}"
    );
    let (out, output) = write_cli(step, &doc, "product-type", &["--mode", "replace"]);
    let (report, _) = write_ok(&output, "product-type");
    assert_eq!(report["mode"], "replace");
    assert_eq!(
        report["edition_rewrites"],
        json!([{
            "id": 132, "from": "PRODUCT_TYPE", "to": "PRODUCT_RELATED_PRODUCT_CATEGORY",
        }])
    );
    assert_eq!(report["instances"]["replaced"], 1);
    let (back, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
    assert!(read_back_differences(&doc, &back, "replace").is_empty());
}

#[cfg(all(feature = "json-import", feature = "presentation"))]
#[test]
fn pmi_write_source_presentation_positions_and_atomic_refusal() {
    use quiddity::kernel::json::{self as wire, presentation};
    let step = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ties/cube.step");
    let bytes = std::fs::read(&step).unwrap();
    let model = {
        let mut built = pmi::PartPmi::default();
        built.features = vec![pmi::Feature::Items(vec![pmi::Anchor::Face(
            pmi::FaceIndex(0),
        )])];
        built.datums = vec![
            pmi::Datum::new(
                pmi::DatumLabel::new("A").unwrap(),
                Some(pmi::FeatureId(0)),
                vec![],
            )
            .unwrap(),
        ];
        built
    };
    let semantic = wire::identify(pmi::write::standard_form(&model), None).unwrap();
    let id = &semantic.ids["datums"][0];
    let document = pmi_json::Document::new(
        Binding::of(&bytes),
        vec![pmi_json::DocumentPart::new(pmi::PartId(0), None, model)],
        vec![],
    );
    let path = scratch().join("source-presentation-companion.json");
    let mut source = json!({"schema":"haecceity.presentation/1","length_unit":"millimetre","semantic_ids":[],"items":{
        id.clone(): [{"source":"file","name":"A","polylines":[],"triangles":[],"text":[],"step_ids":[],"unsupported":[],"plane_id":"main","leader":[1.,2.,3.],"text_placements":[{"origin":[80.,90.,70.],"x_axis":[1.,0.,0.],"normal":[0.,0.,1.]}]}]
    },"unlinked":[],"planes":[{"id":"main","name":"main","origin":[0.,0.,70.],"x_axis":[1.,0.,0.],"normal":[0.,0.,1.]}]});
    std::fs::write(&path, source.to_string()).unwrap();
    let (out, output) = write_cli(
        step.to_str().unwrap(),
        &pmi_json::document_to_json(&document),
        "source-presentation",
        &["--source-presentation", path.to_str().unwrap()],
    );
    write_ok(&output, "source presentation");
    let before = std::fs::read(&out).unwrap();
    let defs = read_part_definitions(&before).unwrap();
    let doc = Document::parse(before.clone()).unwrap();
    let read = pmi::read(&doc, &defs).unwrap();
    let semantic = wire::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap();
    let drawn = presentation::read(&doc, &read, pmi::PartId(0), &semantic).unwrap();
    assert_eq!(
        drawn.items[id][0].text_placements[0].origin,
        [80., 90., 70.]
    );
    assert_eq!(drawn.items[id][0].leader, Some([1., 2., 3.]));
    source["planes"][0]["normal"] = json!([0., 0., 0.]);
    std::fs::write(&path, source.to_string()).unwrap();
    let input = scratch().join("source-presentation-companion.json");
    // The helper's semantic input and companion need distinct paths.
    let semantic_path = scratch().join("source-presentation-semantic.json");
    std::fs::write(
        &semantic_path,
        pmi_json::document_to_json(&document).to_string(),
    )
    .unwrap();
    let failure = quiddity(&[
        "pmi",
        "write",
        step.to_str().unwrap(),
        semantic_path.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--source-presentation",
        input.to_str().unwrap(),
    ]);
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains(id));
    assert_eq!(std::fs::read(&out).unwrap(), before);
    no_temporary_left(&out, "bad source presentation");
}

#[cfg(all(feature = "json-import", not(feature = "presentation")))]
#[test]
fn source_presentation_refuses_without_the_drawing_feature() {
    let step = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ties/cube.step");
    let bytes = std::fs::read(&step).unwrap();
    let document = pmi_json::Document {
        binding: Binding::of(&bytes),
        parts: vec![pmi_json::DocumentPart {
            part: pmi::PartId(0),
            name: None,
            pmi: pmi::PartPmi::default(),
        }],
        findings: vec![],
    };
    let source = scratch().join("source-disabled-companion.json");
    std::fs::write(
        &source,
        serde_json::to_vec(&quiddity::kernel::json::presentation::Presentation::default()).unwrap(),
    )
    .unwrap();
    let (out, output) = write_cli(
        step.to_str().unwrap(),
        &pmi_json::document_to_json(&document),
        "source-disabled",
        &["--source-presentation", source.to_str().unwrap()],
    );
    let error = write_refused(&out, &output, "source without drawing");
    assert!(
        error.contains("requires the `presentation` feature"),
        "{error}"
    );
}

#[test]
fn r4_and_keyword_rewrite_report_one_replaced_record() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ties/cube.step");
    let mut text = std::fs::read_to_string(source).unwrap();
    let original = Document::parse(text.as_bytes().to_vec()).unwrap();
    let id = original.max_id() + 1;
    let before = format!("#{id}=PRODUCT_TYPE($,$,(#7));");
    text.insert_str(text.rfind("ENDSEC;").unwrap(), &format!("{before}\n"));
    let input = scratch().join("r4-keyword.step");
    std::fs::write(&input, text).unwrap();
    let step = input.to_str().unwrap();
    let (mut doc, _) = ok(&["pmi", "read", step]);
    doc["parts"] = json!([{"part": 0, "pmi": {"material": {"id": "synthetic material"}}}]);
    let (out, output) = write_cli(step, &doc, "r4-keyword", &["--mode", "replace"]);
    let (report, _) = write_ok(&output, "r4-keyword");
    assert_eq!(
        report["repairs"],
        json!([{
            "id": id, "repair": "R4", "original_record": before,
            "new_record": format!("#{id}=PRODUCT_RELATED_PRODUCT_CATEGORY('',$,(#7));"),
        }])
    );
    assert_eq!(
        report["edition_rewrites"],
        json!([{
            "id": id, "from": "PRODUCT_TYPE", "to": "PRODUCT_RELATED_PRODUCT_CATEGORY",
        }])
    );
    assert_eq!(report["instances"]["replaced"], 1);
    let (back, _) = ok(&["pmi", "read", out.to_str().unwrap()]);
    assert!(read_back_differences(&doc, &back, "replace").is_empty());
}

/// #457: a file with semantic PMI and no solid or shell has its PMI read without geometry: the
/// values, the tolerance and the datum label, every feature naming no item, with a `fact`
/// finding saying so; `pmi check` accepts what is read. A geometry read still refuses it, naming
/// the PMI `pmi read` can read. Its control carries the same PMI on a block with a bore, and it
/// is read on the block's faces.
#[test]
fn pmi_without_a_solid_is_read_without_geometry_and_its_control_reads() {
    use quiddity::kernel::p21::{Attribute, RawEntity};
    use quiddity::kernel::step::{StepError, read_pmi_part_definitions};

    let dir = ap242().join("no-solid");
    let bare = dir.join("pmi_no_solid.stp");
    let refusal = "no solid or shell with faces; the file carries PMI (4 items), which `pmi read` \
                   can read without geometry";
    match read_part_definitions(&bytes(&bare)) {
        Err(StepError::Incomplete(why)) => assert_eq!(why, refusal),
        other => panic!("expected the Incomplete refusal, got {other:?}"),
    }
    let path = bare.to_str().unwrap();
    let stderr = refused(&[path]);
    assert!(
        stderr.contains(&format!("incomplete STEP geometry: {refusal}")),
        "{stderr}"
    );
    let bare_defs = read_pmi_part_definitions(&bytes(&bare)).unwrap();
    assert_eq!(bare_defs.len(), 1);
    let def = &bare_defs[0];
    assert!(!def.has_geometry());
    assert_eq!((def.name.as_str(), def.shape), ("block", 8));
    assert!(def.faces.is_empty() && def.edges.is_empty());

    let (doc, _) = ok(&["pmi", "read", path]);
    assert_eq!(
        doc["findings"],
        json!([
            {
                "kind": "fact", "part": 0, "ids": [8], "entity": "product_definition_shape",
                "detail": "the part has no solid or shell: its PMI is read without geometry, and \
                           no item identifies a face or edge",
            },
            {
                "kind": "unresolved-reference", "part": 0, "ids": [51, 50], "entity": "datum",
                "detail": "datum A feature resolves to no faces",
            },
        ])
    );
    let parsed = pmi_json::document_from_json(&doc).unwrap();
    let p = &parsed.parts[0].pmi;
    assert_eq!(p.features, vec![pmi::Feature::Items(Vec::new()); 4]);
    let json_mm = |v: &Json| -> f64 {
        assert_eq!(v["unit"], "mm", "{v}");
        v["value"].as_str().unwrap().parse().unwrap()
    };
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let pj = &doc["parts"][0]["pmi"];
    let dims = pj["dimensions"].as_array().unwrap();
    assert_eq!(dims.len(), 2);
    assert_eq!(dims[0]["kind"]["size"]["kind"], "diameter");
    assert!(close(json_mm(&dims[0]["nominal"]), 10.0));
    let dev = &dims[0]["tolerance"]["deviations"];
    assert!(close(json_mm(&dev["upper"]), 0.05) && close(json_mm(&dev["lower"]), -0.1));
    assert_eq!(dims[1]["kind"]["location"]["kind"], "linear distance");
    assert!(close(json_mm(&dims[1]["nominal"]), 50.0));
    assert_eq!(pj["datums"], json!([{"feature": 0, "label": "A"}]));
    let tolerances = pj["tolerances"].as_array().unwrap();
    assert_eq!(tolerances.len(), 1);
    assert_eq!(tolerances[0]["kind"], "perpendicularity");
    assert!(close(json_mm(&tolerances[0]["magnitude"]), 0.02));
    assert_eq!(
        tolerances[0]["datums"],
        json!([{"references": [{"datum": 0}]}])
    );
    // On "bore", the diameter's feature (not on the whole part).
    assert_eq!(
        tolerances[0]["target"],
        json!({"feature": dims[0]["kind"]["size"]["feature"]})
    );
    let read_json = scratch().join("pmi_no_solid.read.json");
    std::fs::write(&read_json, doc.to_string()).unwrap();
    let (checked, _) = ok(&["pmi", "check", path, read_json.to_str().unwrap()]);
    assert_eq!(checked, doc);

    let (_, defs, r) = read(&dir.join("pmi_no_solid_control.step.gz"));
    assert!(r.findings.is_empty(), "{:?}", r.findings);
    assert_eq!(r.parts.len(), 1);
    let p = &r.parts[0];
    assert_eq!(p.dimensions.len(), 2, "{:?}", p.dimensions);
    let mm = |v: &pmi::Value| match &v.quantity {
        pmi::Quantity::Length(l) => {
            assert_eq!(l.unit, pmi::LengthUnit::Millimetre);
            l.value.to_f64()
        }
        q => panic!("not a length: {q:?}"),
    };
    let one_face = |f: pmi::FeatureId| match &p.features[f.0] {
        pmi::Feature::Items(items) => match items[..] {
            [pmi::Anchor::Face(face)] => face,
            _ => panic!("expected one face: {items:?}"),
        },
        other => panic!("expected a face feature: {other:?}"),
    };

    // Ø10 +0.05/-0.1 on the bore.
    let size = &p.dimensions[0];
    let pmi::DimensionKind::Size { feature, kind, .. } = &size.kind else {
        panic!("{size:?}");
    };
    assert_eq!(kind, &pmi::SizeKind::Diameter);
    let bore = one_face(*feature);
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(close(mm(size.nominal.as_ref().unwrap()), 10.0));
    let pmi::DimTolerance::Deviations(b) = &size.tolerance else {
        panic!("{:?}", size.tolerance);
    };
    assert!(close(mm(b.upper()), 0.05) && close(mm(b.lower()), -0.1));

    // Perpendicularity 0.02 of the bore to datum A, whose feature is the left end's face.
    assert_eq!(p.datums.len(), 1);
    assert_eq!(p.datums[0].label().to_string(), "A");
    assert_eq!(p.tolerances.len(), 1);
    let perp = &p.tolerances[0];
    assert_eq!(perp.kind, pmi::ToleranceKind::Perpendicularity);
    assert_eq!(perp.target, pmi::ToleranceTarget::Feature(*feature));

    // 50 from the left end (the plane face at x = 0) to the bore's axis (x = 50, along z).
    let loc = &p.dimensions[1];
    let pmi::DimensionKind::Location { from, to, kind, .. } = &loc.kind else {
        panic!("{loc:?}");
    };
    assert_eq!(kind, &pmi::LocationKind::LinearDistance);
    assert!(close(mm(loc.nominal.as_ref().unwrap()), 50.0));
    assert_eq!(loc.tolerance, pmi::DimTolerance::None);
    let pmi::Feature::Derived {
        from: derived_from,
        geometry: Some(g),
        ..
    } = &p.features[to.0]
    else {
        panic!("{:?}", p.features[to.0]);
    };
    assert_eq!(derived_from, &vec![*feature]);
    let axis = &p.derived_geometry[g.0];
    assert_eq!(axis.kind, pmi::DerivedGeometryKind::Axis);
    assert_eq!(axis.deriving_faces, vec![bore]);
    let point: Vec<f64> = axis.point.iter().map(|l| l.value.to_f64()).collect();
    assert!(close(point[0], 50.0) && close(point[1], 20.0), "{point:?}");
    let dir_z: Vec<f64> = axis.direction.0.iter().map(|d| d.to_f64().abs()).collect();
    assert!(
        close(dir_z[0], 0.0) && close(dir_z[1], 0.0) && close(dir_z[2], 1.0),
        "{dir_z:?}"
    );
    assert!(
        axis.radius
            .as_ref()
            .is_some_and(|r| close(r.value.to_f64(), 5.0))
    );

    // The left end is the plane face whose placement is at x = 0 with its normal along x.
    let doc = Document::parse(bytes(&dir.join("pmi_no_solid_control.step.gz"))).unwrap();
    let simple = |id: u64| match doc.get(id).unwrap() {
        RawEntity::Simple {
            name, attributes, ..
        } => (name.to_ascii_uppercase(), attributes.clone()),
        e => panic!("#{id}: {e:?}"),
    };
    let reference = |a: &Attribute| match a {
        Attribute::EntityRef(id) => *id,
        a => panic!("not a reference: {a:?}"),
    };
    let coords = |id: u64| match &simple(id).1[1] {
        Attribute::List(xs) => xs
            .iter()
            .map(|x| match x {
                Attribute::Real(v) => *v,
                x => panic!("{x:?}"),
            })
            .collect::<Vec<_>>(),
        a => panic!("{a:?}"),
    };
    let (_, face) = simple(defs[0].faces[one_face(*from).0]);
    let (surface, plane) = simple(reference(&face[2]));
    assert_eq!(surface, "PLANE");
    let (_, placement) = simple(reference(&plane[1]));
    assert_eq!(coords(reference(&placement[1]))[0], 0.0);
    let normal: Vec<f64> = coords(reference(&placement[2]))
        .iter()
        .map(|c| c.abs())
        .collect();
    assert_eq!(normal, [1.0, 0.0, 0.0]);
    assert_eq!(one_face(p.datums[0].feature().unwrap()), one_face(*from));
}

/// #457: a feature naming no item (as a part with no geometry is read) is refused by `pmi
/// write`: written, every such feature would be one shape aspect.
#[test]
fn pmi_write_refuses_a_feature_with_no_items() {
    let control = ap242().join("no-solid/pmi_no_solid_control.step.gz");
    let step = control.to_str().unwrap();
    let (mut doc, _) = ok(&["pmi", "read", step]);
    doc["parts"][0]["pmi"]["features"][1] = json!({"items": []});
    let (out, output) = write_cli(step, &doc, "no-items", &["--mode", "replace"]);
    let stderr = write_refused(&out, &output, "no-items");
    assert_eq!(
        refusals(&stderr),
        vec![(
            0,
            "Feature".into(),
            Some(1),
            "a feature with no items identifies no face, edge or geometry of the part, and \
             cannot be written"
                .into()
        )],
        "{stderr}"
    );
}

/// #457: a file with neither a solid nor PMI keeps the plain refusal, by a geometry read and by
/// `pmi read`.
#[test]
fn a_file_with_no_solid_and_no_pmi_keeps_the_plain_refusal() {
    use quiddity::kernel::step::{StepError, read_pmi_part_definitions};

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/broken/empty_data.step");
    for result in [
        read_part_definitions(&bytes(&path)),
        read_pmi_part_definitions(&bytes(&path)),
    ] {
        match result {
            Err(StepError::Incomplete(why)) => assert_eq!(why, "no solid or shell with faces"),
            other => panic!("expected the Incomplete refusal, got {other:?}"),
        }
    }
    let p = path.to_str().unwrap();
    for args in [&["pmi", "read", p][..], &[p][..]] {
        let stderr = refused(args);
        assert!(
            stderr.ends_with("incomplete STEP geometry: no solid or shell with faces\n"),
            "{args:?}: {stderr}"
        );
    }
}

/// The corpus file *name*, or none (the test skips) when the corpus is absent and not required.
fn corpus_file(name: &str) -> Option<PathBuf> {
    let Some(corpus) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
        eprintln!("corpus not found; set QUIDDITY_CORPUS");
        return None;
    };
    Some(corpus.join(name))
}

/// A JSON decimal string as a number, compared within 1e-9.
fn close(value: &Json, expected: f64, label: &str) {
    let v: f64 = value.as_str().unwrap().parse().unwrap();
    assert!((v - expected).abs() <= 1e-9, "{label}: {v} != {expected}");
}

/// What a PMI feature's items stand for in the file: `#N` of each face's `ADVANCED_FACE` or
/// edge's `EDGE_CURVE`, or the entity name and first real attributes of a geometry item.
fn anchors(pmi: &Json, def: &PartDefinition, feature: usize) -> Vec<String> {
    pmi["features"][feature]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            if let Some(f) = item["face"].as_u64() {
                format!("face #{}", def.faces[f as usize])
            } else if let Some(e) = item["edge"].as_u64() {
                format!("edge #{}", def.edges[e as usize])
            } else {
                let g = &pmi["geometry"][item["geometry"].as_u64().unwrap() as usize];
                let leaf = &g["item"]["leaves"][0];
                format!(
                    "{} '{}'",
                    leaf["entity"].as_str().unwrap(),
                    leaf["attributes"][0]["text"].as_str().unwrap()
                )
            }
        })
        .collect()
}

/// The last real of a geometry item's top entity (a circle's radius) or its point's coordinates.
fn geometry_reals(pmi: &Json, index: usize) -> Vec<f64> {
    let leaf = &pmi["geometry"][index]["item"]["leaves"][0];
    let attributes = leaf["attributes"].as_array().unwrap();
    let last = attributes.last().unwrap();
    let reals: Vec<&Json> = match last["list"].as_array() {
        Some(list) => list.iter().map(|r| &r["real"]).collect(),
        None => vec![&last["real"]],
    };
    reals
        .iter()
        .map(|r| r.as_str().unwrap().parse().unwrap())
        .collect()
}

/// Part, dimension `#N`, kind, sub-kind, nominal (mm), and each feature's anchors.
type KthDimension = (
    usize,
    u64,
    &'static str,
    &'static str,
    f64,
    &'static [&'static [&'static str]],
);

/// A public KTH model (an assembly of three parts with semantic PMI): the 15 dimensions stated
/// on its parts read with their nominal values and the faces, edges or geometry their shape
/// aspects identify in the file (none has a tolerance in the file); each value's unnamed
/// measure item is a finding. The three dimensions stated on the assembly are not read.
#[test]
fn kth_assembly_part_dimensions_read() {
    let Some(path) = corpus_file("kth/T1_cutting_tool_assembly_100_AP242.stp") else {
        return;
    };
    let p = path.to_str().unwrap();
    let (doc, _) = ok(&["pmi", "read", p]);
    let defs = read_part_definitions(&bytes(&path)).unwrap();
    // (part, dimension #N, kind, sub-kind, nominal mm, anchors of each feature)
    let expected: &[KthDimension] = &[
        (
            0,
            21625,
            "location",
            "linear distance",
            80.9,
            &[&["face #2029"], &["face #2059"]],
        ),
        (
            0,
            21643,
            "location",
            "linear distance",
            100.0,
            &[&["PLANE ''"], &["face #2059"]],
        ),
        (0, 21656, "size", "diameter", 69.85, &[&["CIRCLE 'Arc2'"]]),
        (0, 21663, "size", "diameter", 22.0, &[&["face #2058"]]),
        (0, 21670, "size", "diameter", 48.0, &[&["face #2008"]]),
        (2, 21487, "size", "diameter", 22.0, &[&["face #2172"]]),
        (2, 21499, "size", "diameter", 50.0, &[&["CIRCLE 'Arc2_0'"]]),
        (
            2,
            21516,
            "location",
            "linear distance",
            40.0,
            &[&["PLANE 'INTERFACE CS3'"], &["CIRCLE 'Arc2_0'"]],
        ),
        (
            2,
            21539,
            "location",
            "linear distance",
            12.5,
            &[&["PLANE ''"], &["PLANE ''"]],
        ),
        (2, 21557, "size", "radius", 0.8, &[&["CIRCLE 'Arc1'"]]),
        (
            3,
            21572,
            "location",
            "linear distance",
            13.05,
            &[&["CARTESIAN_POINT ''"], &["CARTESIAN_POINT ''"]],
        ),
        (
            3,
            21588,
            "location",
            "linear distance",
            12.5,
            &[&["CARTESIAN_POINT ''"], &["CARTESIAN_POINT ''"]],
        ),
        (
            3,
            21598,
            "location",
            "linear distance",
            6.65,
            &[&["edge #6014"], &["edge #6044"]],
        ),
        (3, 21608, "size", "radius", 0.8, &[&["edge #5934"]]),
        (
            3,
            21615,
            "location",
            "linear distance",
            13.8,
            &[&["edge #5971"], &["edge #5999"]],
        ),
    ];
    let mut read = Vec::new();
    for part in doc["parts"].as_array().unwrap() {
        let index = part["part"].as_u64().unwrap() as usize;
        let pmi = &part["pmi"];
        let Some(dims) = pmi["dimensions"].as_array() else {
            continue;
        };
        for (i, dim) in dims.iter().enumerate() {
            let id = part["instances"]["dimensions"][i][0].as_u64().unwrap();
            let (kind, body) = dim["kind"].as_object().unwrap().iter().next().unwrap();
            let features: Vec<Vec<String>> = ["from", "to", "feature"]
                .iter()
                .filter_map(|k| body[*k].as_u64())
                .map(|f| anchors(pmi, &defs[index], f as usize))
                .collect();
            read.push((
                index,
                id,
                kind.clone(),
                body["kind"].clone(),
                dim.clone(),
                features,
            ));
        }
    }
    assert_eq!(read.len(), expected.len());
    for ((part, id, kind, sub, dim, features), want) in read.iter().zip(expected) {
        let label = format!("part {part} #{id}");
        assert_eq!(
            (*part, *id, kind.as_str()),
            (want.0, want.1, want.2),
            "{label}"
        );
        assert_eq!(sub, want.3, "{label}");
        assert_eq!(dim["nominal"]["unit"], "mm", "{label}");
        close(&dim["nominal"]["value"], want.4, &label);
        assert_eq!(dim["tolerance"], "none", "{label}");
        assert_eq!(features, want.5, "{label}");
    }
    // The geometry anchors' own values, as the file states them.
    let pmi = |part: usize| &doc["parts"][part]["pmi"];
    let reals: &[(usize, usize, &[f64])] = &[
        (0, 1, &[34.925]),
        (2, 0, &[25.0]),
        (2, 4, &[0.8]),
        (3, 0, &[-6.90722608566284, 0.0, -6.52646827697754]),
        (3, 1, &[-6.90722605938, 0.0, 6.5264683053689]),
        (3, 2, &[5.59277394062, 0.0, -6.52646830523913]),
    ];
    for (part, index, want) in reals {
        let got = geometry_reals(pmi(*part), *index);
        assert_eq!(got.len(), want.len(), "part {part} geometry {index}");
        for (g, w) in got.iter().zip(*want) {
            assert!(
                (g - w).abs() <= 1e-9,
                "part {part} geometry {index}: {g} != {w}"
            );
        }
    }
    // The remaining findings by kind; the unnamed value items name the read dimensions.
    let findings = doc["findings"].as_array().unwrap();
    let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
    for f in findings {
        *by_kind.entry(f["kind"].as_str().unwrap()).or_default() += 1;
    }
    assert_eq!(
        by_kind,
        BTreeMap::from([
            ("assembly-pmi", 23),
            ("nonconformance", 48),
            ("not-modelled", 39),
            ("unconsumed", 2),
        ])
    );
    let unnamed: BTreeSet<u64> = findings
        .iter()
        .filter(|f| {
            f["detail"]
                .as_str()
                .unwrap()
                .starts_with("dimension value item \"\" is none of")
        })
        .map(|f| f["ids"][1].as_u64().unwrap())
        .collect();
    assert_eq!(unnamed, expected.iter().map(|e| e.1).collect());
    let on_assembly: BTreeSet<u64> = findings
        .iter()
        .filter(|f| {
            f["kind"] == "assembly-pmi"
                && f["entity"] == "dimensional_characteristic_representation"
        })
        .map(|f| f["ids"][0].as_u64().unwrap())
        .collect();
    assert_eq!(on_assembly, BTreeSet::from([21441, 21458, 21476]));
}

/// The CAx-IF PDI test model: a ⌀10 ±0.05 hole, a ⌀0.01 position to A|B|C, the three datums on
/// the faces their datum features identify, and the reader's three findings.
#[test]
fn caxif_pdi_plate_with_hole_reads() {
    let Some(path) = corpus_file("caxif/pdi_0_e5-242.stp") else {
        return;
    };
    let p = path.to_str().unwrap();
    let (doc, _) = ok(&["pmi", "read", p]);
    let defs = read_part_definitions(&bytes(&path)).unwrap();
    let parts = doc["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1);
    let pmi = &parts[0]["pmi"];
    let def = &defs[0];

    let datums: Vec<(&str, Vec<String>)> = pmi["datums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let feature = d["feature"].as_u64().unwrap() as usize;
            (d["label"].as_str().unwrap(), anchors(pmi, def, feature))
        })
        .collect();
    assert_eq!(
        datums,
        [
            ("A", vec!["face #298".to_string()]),
            ("B", vec!["face #303".to_string()]),
            ("C", vec!["face #302".to_string()]),
        ]
    );

    let dims = pmi["dimensions"].as_array().unwrap();
    assert_eq!(dims.len(), 1);
    let size = &dims[0]["kind"]["size"];
    assert_eq!(size["kind"], "diameter");
    let hole = size["feature"].as_u64().unwrap() as usize;
    let faces: BTreeSet<String> = anchors(pmi, def, hole).into_iter().collect();
    assert_eq!(
        faces,
        BTreeSet::from(["face #297".to_string(), "face #299".to_string()])
    );
    close(&dims[0]["nominal"]["value"], 10.0, "nominal");
    let deviations = &dims[0]["tolerance"]["deviations"];
    close(&deviations["upper"]["value"], 0.05, "upper");
    close(&deviations["lower"]["value"], -0.05, "lower");

    let tolerances = pmi["tolerances"].as_array().unwrap();
    assert_eq!(tolerances.len(), 1);
    let position = &tolerances[0];
    assert_eq!(position["kind"], "position");
    assert_eq!(position["zone"]["form"], "cylindrical or circular");
    close(&position["magnitude"]["value"], 0.01, "position");
    assert_eq!(position["target"]["feature"].as_u64(), Some(hole as u64));
    let references: Vec<&str> = position["datums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let r = c["references"].as_array().unwrap();
            assert_eq!(r.len(), 1);
            let datum = r[0]["datum"].as_u64().unwrap() as usize;
            pmi["datums"][datum]["label"].as_str().unwrap()
        })
        .collect();
    assert_eq!(references, ["A", "B", "C"]);

    let findings: Vec<(&str, &str, Vec<u64>)> = doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let ids = f["ids"].as_array().unwrap();
            (
                f["kind"].as_str().unwrap(),
                f["entity"].as_str().unwrap(),
                ids.iter().map(|i| i.as_u64().unwrap()).collect(),
            )
        })
        .collect();
    assert_eq!(
        findings,
        [
            ("nonconformance", "shape_aspect", vec![255]),
            ("nonconformance", "property_definition", vec![729, 255]),
            ("not-modelled", "property_definition", vec![729, 255]),
        ]
    );
}
