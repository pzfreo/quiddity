//! Input fixtures and independent reference helpers shared by public and private tests.
#![allow(dead_code)]
#[path = "parallel.rs"]
pub mod parallel;
#[path = "snapshot.rs"]
pub mod snapshot;

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Structural equality with -0.0 == 0.0, measured values agreeing to
/// one part in a million: below that, the two kernels' parameter-range arithmetic differs in its
/// last digits (sub-micron at part scale). Rounded fields still compare exactly at their grid.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            // Zero's sign is not compared: a record coordinate of ±0.0 is ~1e-17 of kernel
            // round-off rounded away, and its sign is not reproducible across kernels. Where a
            // sign could decide something (atan2 in patterns), the recogniser uses exact
            // arithmetic.
            (x - y).abs() <= 1e-6 * x.abs().max(y.abs()).max(1.0)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

pub fn load(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixtures().join(name)).unwrap()).unwrap()
}

/// The shared corpus: `QUIDDITY_CORPUS`; none where it is unset, not a directory, or `off` (a
/// quick local run: the corpus tests skip, as when it is missing).
pub fn corpus_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("QUIDDITY_CORPUS")?);
    (dir.as_os_str() != "off" && dir.is_dir()).then_some(dir)
}

/// The corpus manifest's parts (`tests/fixtures/corpus.json`), as paths under the corpus.
pub fn corpus_parts(dir: &Path) -> Vec<(String, PathBuf)> {
    load("corpus.json")["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let file = e["file"].as_str().unwrap().to_string();
            let path = dir.join(&file);
            (file, path)
        })
        .collect()
}

/// The corpus parts (when the corpus is present) followed by the named fixtures.
pub fn corpus_and_named_fixtures() -> Vec<(String, PathBuf)> {
    let mut parts = corpus_dir().map_or_else(Vec::new, |dir| corpus_parts(&dir));
    parts.extend(named_fixtures());
    parts
}

/// The fixtures the named set leaves out because they do not read as a part (the reader's own
/// refusal cases), sorted.
pub const UNREADABLE_FIXTURES: [&str; 1] = ["occt_trimmed_parabola.step"];

/// The named fixture set: every STEP file directly in `tests/fixtures` and under
/// `tests/fixtures/parts` that reads as a part (the unreadable ones are the reader's own
/// cases), sorted, each with its name relative to `tests/fixtures`.
pub fn named_fixtures() -> Vec<(String, PathBuf)> {
    static NAMED: std::sync::OnceLock<Vec<(String, PathBuf)>> = std::sync::OnceLock::new();
    NAMED
        .get_or_init(|| {
            fn step(p: &Path) -> bool {
                p.to_str().is_some_and(|p| {
                    [".step", ".stp", ".step.gz", ".stp.gz"]
                        .iter()
                        .any(|s| p.ends_with(s))
                })
            }
            fn walk(dir: &Path, deep: bool, out: &mut Vec<PathBuf>) {
                for entry in std::fs::read_dir(dir).unwrap() {
                    let p = entry.unwrap().path();
                    if p.is_dir() {
                        if deep {
                            walk(&p, deep, out);
                        }
                    } else if step(&p) {
                        out.push(p);
                    }
                }
            }
            let root = fixtures();
            let mut paths = Vec::new();
            walk(&root, false, &mut paths);
            walk(&root.join("parts"), true, &mut paths);
            paths.sort();
            let readable = parallel::map(&paths, |p| quiddity::read_step_file(p).is_ok());
            let named: Vec<(String, PathBuf, bool)> = paths
                .into_iter()
                .zip(readable)
                .map(|(p, ok)| {
                    let name = p.strip_prefix(&root).unwrap().to_str().unwrap().to_string();
                    (name, p, ok)
                })
                .collect();
            let unreadable: Vec<&str> = named
                .iter()
                .filter(|(_, _, ok)| !ok)
                .map(|(name, _, _)| name.as_str())
                .collect();
            assert_eq!(
                unreadable, UNREADABLE_FIXTURES,
                "the unreadable fixtures changed: update UNREADABLE_FIXTURES"
            );
            named
                .into_iter()
                .filter(|(_, _, ok)| *ok)
                .map(|(name, p, _)| (name, p))
                .collect()
        })
        .clone()
}

/// What a listed difference says about the recogniser: `rust-correct` (it has the true geometry;
/// the reason gives the evidence), `rust-wrong` (a limitation), `equivalent` (one geometry,
/// two representations), `undetermined` (neither shown right) or `not-applicable` (the case
/// does not test the part).
pub const VERDICTS: [&str; 5] = [
    "rust-correct",
    "rust-wrong",
    "equivalent",
    "undetermined",
    "not-applicable",
];

/// Every listed difference must carry a verdict and a reason.
pub fn check_verdicts(list: &str, entries: &[Value]) {
    for e in entries {
        assert!(
            e["verdict"].as_str().is_some_and(|v| VERDICTS.contains(&v)),
            "{list}: entry without a verdict ({VERDICTS:?}): {e}"
        );
        assert!(
            e["reason"].is_string(),
            "{list}: entry without a reason: {e}"
        );
    }
}
