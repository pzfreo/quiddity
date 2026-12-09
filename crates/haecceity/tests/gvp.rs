//! CAx-IF accuracy bands against independently authored STEP validation properties.
#[path = "../examples/gvp_support/mod.rs"]
mod support;
use serde_json::Value;
use std::path::Path;

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}
fn corpus_dir() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("QUIDDITY_CORPUS")?);
    (dir.as_os_str() != "off" && dir.is_dir()).then_some(dir)
}

const QUANTITIES: [&str; 4] = ["volume", "area", "independent_area", "centroid"];

/// A stored validation property that is wrong, exempted from the band: its file (under the
/// fixtures, or under the corpus), property, target and face count.
struct WrongReference {
    file: &'static str,
    property: u64,
    target: u64,
    faces: usize,
}

/// STC-06: the solid Body is explicitly selected by GISU #5080, but all three stored material
/// properties (volume, area, centroid) are zero. The corpus holds a byte-identical copy.
const WRONG_REFERENCES: [WrongReference; 2] = [
    WrongReference {
        file: "ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz",
        property: 4097,
        target: 4088,
        faces: 144,
    },
    WrongReference {
        file: "nist_ap242/nist_stc_06_asme1_ap242-e3.stp",
        property: 4097,
        target: 4088,
        faces: 144,
    },
];

/// Every committed file with distinct material validation properties, and its number of
/// checks per quantity (volume, area, independent area, centroid). Copies that only
/// differ in PMI (`ap242/write*/`, the fixtures root, `reexport/`, `specify/`) are left out.
const COMMITTED: [(&str, [usize; 4]); 9] = [
    ("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz", [1, 1, 0, 1]),
    ("ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz", [2, 2, 3, 2]),
    ("ap242/nist/nist_ctc_03_asme1_ap242-e2.stp.gz", [2, 2, 0, 2]),
    ("ap242/nist/nist_ctc_04_asme1_ap242.stp.gz", [2, 2, 0, 2]),
    ("ap242/nist/nist_ftc_06_asme1_ap242-e2.stp.gz", [2, 2, 0, 2]),
    ("ap242/nist/nist_ftc_07_asme1_ap242-e2.stp.gz", [2, 2, 0, 2]),
    ("ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz", [1, 1, 0, 1]),
    ("ap242/nist/nist_stc_10_asme1_ap242-e2.stp.gz", [2, 2, 0, 2]),
    ("gvp/nist/nist_stc_08_asme1_ap242-e3.stp.gz", [2, 2, 2, 2]),
];

/// The surface-area scope of every product-level area on a part with independent sheets
/// (file, property, scope). Both scopes are within the band for CTC-04 and FTC-07, so a
/// changed scope rule would otherwise pass unnoticed. The `nist_ap242/` corpus files are
/// byte-identical copies of the committed AP242 fixtures, under the corpus names.
const SCOPES: &[(&str, u64, &str)] = &[
    ("nist_ctc_02_asme1_ap242-e2.stp.gz", 22139, "solids"),
    ("nist_ctc_04_asme1_ap242.stp.gz", 18287, "solids"),
    ("nist_ftc_07_asme1_ap242-e2.stp.gz", 13668, "solids"),
    ("nist_stc_08_asme1_ap242-e3.stp.gz", 2609, "solids"),
    ("nist_ctc_02_asme1_ap242.stp", 22139, "solids"),
    ("nist_ctc_04_asme1_ap242.stp", 18287, "solids"),
    ("nist_ftc_07_asme1_ap242-e2.stp", 13668, "solids"),
    ("nist_stc_08_asme1_ap242-e3.stp", 2609, "solids"),
    ("nist_ctc_02_asme1_rc.stp", 20807, "solids and sheets"),
    ("nist_ctc_05_asme1_rd.stp", 6664, "solids and sheets"),
];

fn check(path: &Path, failures: &mut Vec<String>, checks: &mut [usize; 4], assembly: &mut usize) {
    let raw = support::bytes(path).unwrap();
    if !String::from_utf8_lossy(&raw)
        .to_ascii_lowercase()
        .contains("geometric validation property")
    {
        return;
    }
    let key = path
        .strip_prefix(fixtures())
        .ok()
        .or_else(|| path.strip_prefix(corpus_dir()?).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"));
    let known = WRONG_REFERENCES
        .iter()
        .find(|w| key.as_deref() == Some(w.file));
    let row = support::file(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    if let Some(known) = known {
        assert!(
            row["parts"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|p| p["gvp"].as_array().unwrap())
                .any(|p| p["property"] == known.property),
            "known reference error disappeared: reconsider the exemption"
        );
    }
    for part in row["parts"].as_array().unwrap() {
        for prop in part["gvp"].as_array().unwrap() {
            if let Some(scope) = prop["ours"]["area_scope"].as_str()
                && !prop["reference"]["area"].is_null()
            {
                let file = path.file_name().unwrap().to_string_lossy();
                let property = prop["property"].as_u64().unwrap();
                let expected = SCOPES
                    .iter()
                    .find(|(f, p, _)| *f == file && *p == property)
                    .map(|s| s.2);
                if expected != Some(scope) {
                    failures.push(format!(
                        "{} GVP #{property}: area scope {scope}, expected {expected:?}",
                        path.display()
                    ));
                }
            }
            for (i, quantity) in QUANTITIES.iter().enumerate() {
                if prop["reference"][quantity].is_null() {
                    continue;
                }
                checks[i] += 1;
                let ours = &prop["ours"];
                let Some(diagonal) = part["ours"]["diagonal"].as_f64() else {
                    failures.push(format!(
                        "{} part {}: no bounding-box diagonal",
                        path.display(),
                        part["name"]
                    ));
                    continue;
                };
                let error = support::error(ours, &prop["reference"], quantity, diagonal);
                if let Some(known) = known.filter(|k| prop["property"] == k.property) {
                    assert_eq!(prop["target"], known.target);
                    assert!(
                        prop["reference"][quantity].as_array().map_or_else(
                            || prop["reference"][quantity] == 0.0,
                            |c| c.iter().all(|v| *v == 0.0)
                        ),
                        "stored reference is no longer zero: reconsider the exemption"
                    );
                    assert_eq!(prop["faces"].as_array().unwrap().len(), known.faces);
                    assert!(
                        error.is_some_and(|e| e > support::BAND),
                        "known error no longer disagrees with ours"
                    );
                } else if !error.is_some_and(|e| e <= support::BAND) {
                    failures.push(format!("{} part {} GVP #{} {quantity}: ours={} A={} normalized error={error:?}, faces={}",path.display(),part["name"],prop["property"],ours[quantity],prop["reference"][quantity],prop["faces"]));
                }
            }
        }
    }
    *assembly += row["assembly_gvp"].as_array().unwrap().len();
    for p in row["unattached_gvp"].as_array().unwrap() {
        if QUANTITIES.iter().any(|q| p["reference"][q] != Value::Null) {
            failures.push(format!("{} unattached material GVP {p}", path.display()));
        }
    }
}
#[test]
fn committed_geometric_validation_properties() {
    let mut failures = Vec::new();
    for (name, expected) in COMMITTED {
        let mut checks = [0; 4];
        check(&fixtures().join(name), &mut failures, &mut checks, &mut 0);
        if checks != expected {
            failures.push(format!("{name}: checks {checks:?}, expected {expected:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
/// Checks per quantity (volume, area, independent area, centroid) over the pinned corpus.
const CORPUS_CHECKS: [usize; 4] = [32, 34, 5, 32];
/// Validation properties on an assembly's own product definition, pinned like the checks.
const CORPUS_ASSEMBLY_GVP: usize = 6;

#[test]
fn corpus_geometric_validation_properties() {
    let Some(dir) = corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED but no corpus"
        );
        return;
    };
    let mut paths = Vec::new();
    support::walk(&dir, &mut paths).unwrap();
    paths.sort();
    let (mut failures, mut checks, mut assembly) = (Vec::new(), [0; 4], 0);
    for path in paths {
        check(&path, &mut failures, &mut checks, &mut assembly);
    }
    if assembly != CORPUS_ASSEMBLY_GVP {
        failures.push(format!(
            "corpus assembly-level GVPs {assembly}, expected {CORPUS_ASSEMBLY_GVP}"
        ));
    }
    // The corpus is pinned (tests/corpus_files.rs), so its checks are too.
    if checks != CORPUS_CHECKS {
        failures.push(format!(
            "corpus checks {checks:?}, expected {CORPUS_CHECKS:?}"
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
