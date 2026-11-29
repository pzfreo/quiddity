//! The corpus change alarm (one small summary per part) with its corpus-wide rules, and
//! corpus-wide plate checks.

use super::common;

use quiddity::read_step_file;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The parts the summary covers: the corpus, then the golden fixtures and the two NIST fixtures
/// the old inventory floor carried.
fn summary_parts(dir: &std::path::Path) -> Vec<(String, std::path::PathBuf)> {
    let mut parts = common::corpus_parts(dir);
    let root = common::fixtures();
    let mut golden: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|f| f.starts_with("golden_") && f.ends_with(".step"))
        .collect();
    golden.sort();
    golden.extend([
        "nist_ctc_02_asme1_ap242-e2.stp.gz".to_string(),
        "nist_ftc_07_asme1_ap242-e2.stp.gz".to_string(),
    ]);
    parts.extend(golden.into_iter().map(|f| {
        let path = root.join(&f);
        (format!("fixture/{f}"), path)
    }));
    parts
}

/// Counts by key, as a JSON object.
fn tally<'a>(keys: impl Iterator<Item = &'a str>) -> Value {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for key in keys {
        *counts.entry(key).or_default() += 1;
    }
    json!(counts)
}

/// The change alarm: per part its face and body counts, how many records each published family
/// has (refusal families included), how many records are unproved, and how many faces each
/// accounting group claims. Small enough to read in a diff; a change names the part and family.
/// Beside it, each part's corpus rules: the package version and producer name this build, a
/// section-recess part is in the carrying subset, and no old (oriented) family is published,
/// each merged into its plain family.
#[test]
fn rust_snapshot_corpus_summary() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let parts = summary_parts(&dir);
    let actual = common::parallel::map(&parts, |(file, path)| {
        let part = read_step_file(path).unwrap_or_else(|e| panic!("{file}: {e}"));
        let recognised = quiddity::correspondence::recognise(&part);
        if !recognised.features.section_recesses.is_empty() && !file.starts_with("fixture/") {
            assert!(
                include_str!("../support/section_recess_parts.txt")
                    .lines()
                    .any(|name| name == file),
                "{file}: add this section-recess part to the carrying/publication subset"
            );
        }
        let working: &quiddity::features::Features = &recognised.features;
        let working = serde_json::to_value(working).unwrap();
        let published: BTreeMap<_, _> = recognised.features.families().into_iter().collect();
        for (old, plain) in [
            ("oriented_slots", "slots"),
            ("oriented_chamfers", "chamfers"),
            ("oriented_slot_patterns", "slot_patterns"),
        ] {
            assert!(!published.contains_key(old), "{file}: old published family");
            let n = |family: &str| working[family].as_array().map_or(0, Vec::len);
            assert_eq!(
                published[plain].len(),
                n(plain) + n(old),
                "{file}: merged {plain} inventory"
            );
        }
        let document = quiddity::recognition::document(&recognised, part.faces.len());
        assert_eq!(
            document.package.version,
            env!("CARGO_PKG_VERSION"),
            "{file}"
        );
        assert_eq!(
            recognised.fingerprints.producer.as_deref(),
            Some(quiddity::correspondence::PRODUCER),
            "{file}"
        );
        let document = serde_json::to_value(&document).unwrap();
        let records = document["records"].as_array().unwrap();
        let accounting = document["face_accounting"].as_array().unwrap();
        let mut summary = Map::new();
        summary.insert("file".into(), json!(file));
        summary.insert("faces".into(), document["face_count"].clone());
        summary.insert("bodies".into(), document["bodies"].clone());
        summary.insert(
            "families".into(),
            tally(records.iter().map(|r| r["family"].as_str().unwrap())),
        );
        summary.insert(
            "unproved".into(),
            json!(
                records
                    .iter()
                    .filter(|r| r["evidence_status"] == "unproved")
                    .count()
            ),
        );
        summary.insert(
            "accounting".into(),
            tally(accounting.iter().map(|a| a["group"].as_str().unwrap())),
        );
        Value::Object(summary)
    });
    common::snapshot::check(&common::fixtures(), "corpus_summary", &json!(actual));
}

/// A plate's `lo` and `hi` are real supporting planes (#71): `lo` the outermost (lowest) of its
/// outward −axis faces' planes and `hi` the outermost (highest) of its +axis faces' planes, so
/// its thickness is a distance between faces of the part, whatever coordinate chose the band.
#[test]
fn plate_bounds_are_outermost_supporting_face_planes() {
    use quiddity::features::{Context, plates};
    use quiddity::kernel::geom::Surface;
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let corpus = common::corpus_parts(&dir);
    let found =
        common::parallel::map(&corpus, |(file, path)| {
            let part = read_step_file(path).unwrap();
            let mut problems = Vec::new();
            let mut count = 0;
            for o in plates::discover(&Context::new(&part), &Default::default()) {
                count += 1;
                let p = &o.record;
                let i = match p.axis {
                    'x' => 0,
                    'y' => 1,
                    _ => 2,
                };
                let mut sides = [Vec::new(), Vec::new()];
                for &f in &o.defining {
                    let Surface::Plane { frame } = part.faces[f].surface else {
                        panic!("{file}: plate face {f} is not planar");
                    };
                    let n = quiddity::features::planes::unit_plane_normal(&part, f).unwrap();
                    sides[usize::from(n[i] > 0.0)].push(frame.origin[i]);
                }
                let lo = sides[0].iter().copied().fold(f64::INFINITY, f64::min);
                let hi = sides[1].iter().copied().fold(f64::NEG_INFINITY, f64::max);
                if *p.lo != lo || *p.hi != hi {
                    let on = sides[0].contains(&*p.lo) && sides[1].contains(&*p.hi);
                    problems.push(format!(
                    "{file}: {} plate {} lo {} hi {} (faces {:?}), supporting planes −{:?} +{:?}",
                    if on { "inner-plane" } else { "off-plane" },
                    p.axis,
                    *p.lo,
                    *p.hi,
                    o.defining, sides[0], sides[1]
                ));
                }
            }
            (count, problems)
        });
    let plates: usize = found.iter().map(|f| f.0).sum();
    let problems: Vec<String> = found.into_iter().flat_map(|f| f.1).collect();
    let off = problems.iter().filter(|p| p.contains("off-plane")).count();
    eprintln!(
        "{plates} corpus plates: {off} off a face plane, {} not outermost",
        problems.len()
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(plates > 0);
}
