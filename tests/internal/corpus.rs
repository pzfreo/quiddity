//! The corpus change alarm (one small summary per part) with its corpus-wide rules, and
//! corpus-wide plate checks.

use super::common;

use quiddity::read_step_file;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The parts the summary covers: the corpus, then the golden fixtures, the two NIST fixtures the
/// old inventory floor carried, and the named parts under `tests/fixtures/parts`.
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
    parts.extend(
        common::named_fixtures()
            .into_iter()
            .filter(|(name, _)| name.starts_with("parts/")),
    );
    parts
}

/// Each family's record count (only families with records), the fillets counted by torus patch
/// as the old inventory floor counted them.
fn family_counts(part: &quiddity::Part, features: &quiddity::features::Features) -> Value {
    let mut counts: BTreeMap<String, usize> = serde_json::to_value(features)
        .unwrap()
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(k, v)| v.as_array().map(|v| (k.clone(), v.len())))
        .collect();
    counts.insert(
        "section_recess_patterns".into(),
        features.section_recess_patterns.len(),
    );
    if let Some(defining) = features.defining.get("fillets") {
        counts.insert(
            "fillets".into(),
            super::inventory_floor::fillet_patch_count(part, defining),
        );
    }
    counts.retain(|_, n| *n > 0);
    json!(counts)
}

/// The raw (before reconciliation, derived patterns recomputed over the raw members) and the
/// accepted inventories' family counts.
fn inventory_counts(part: &quiddity::Part) -> (Value, Value) {
    use quiddity::features;
    let inventory = features::inventory(part).unwrap();
    let mut raw = inventory.physical.clone();
    raw.hole_patterns = features::hole_patterns::per_solid(&raw.holes, &inventory.face_solids);
    raw.gusset_rib_patterns = features::gussets::recognise_gusset_rib_patterns(&raw.gusset_ribs);
    raw.slot_patterns = features::recess_patterns::recognise_slot_patterns(&raw.slots);
    raw.pocket_patterns = features::recess_patterns::recognise_pocket_patterns(&raw.pockets);
    raw.oriented_slot_patterns =
        features::oriented_slots::recognise_oriented_slot_patterns(&raw.oriented_slots);
    let mut accepted = inventory.accepted();
    // The public aggregate's unified recess projection, not just its sources.
    if let Ok(projection) = features::section_recess_family::section_recess_projection(part) {
        accepted.section_recesses = projection.section_recesses;
        accepted.section_recess_patterns = projection.patterns;
    }
    (family_counts(part, &raw), family_counts(part, &accepted))
}

/// The face count of each surface type.
fn surface_types(part: &quiddity::Part) -> Value {
    tally_owned(
        part.faces
            .iter()
            .map(|f| format!("{:?}", f.surface.kind()).to_lowercase()),
    )
}

fn tally_owned(keys: impl Iterator<Item = String>) -> Value {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for key in keys {
        *counts.entry(key).or_default() += 1;
    }
    json!(counts)
}

/// Counts by key, as a JSON object.
fn tally<'a>(keys: impl Iterator<Item = &'a str>) -> Value {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for key in keys {
        *counts.entry(key).or_default() += 1;
    }
    json!(counts)
}

/// The change alarm: per part its face count by surface type, edge and solid counts, how many
/// records each published family has (refusal families included), the raw and accepted
/// inventories' family counts, how many records are unproved, and how many faces each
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
        if !recognised.features.section_recesses.is_empty()
            && !file.starts_with("fixture/")
            && !file.starts_with("parts/")
        {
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
        summary.insert("surfaces".into(), surface_types(&part));
        summary.insert("edges".into(), json!(part.edges.len()));
        summary.insert("solids".into(), json!(part.solids.len()));
        summary.insert(
            "families".into(),
            tally(records.iter().map(|r| r["family"].as_str().unwrap())),
        );
        let (raw, accepted) = inventory_counts(&part);
        summary.insert("raw".into(), raw);
        summary.insert("accepted".into(), accepted);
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

/// Kernel invariants on every corpus part, with no pinned value: each valid solid has a finite
/// positive volume and an area that is the sum of its faces' areas, and each face's centroid lies
/// within its bounding box (the centroid is in the face's convex hull).
#[test]
fn corpus_kernel_invariants() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let parts = common::corpus_parts(&dir);
    let problems: Vec<String> = common::parallel::map(&parts, |(file, path)| {
        let part = read_step_file(path).unwrap();
        let mut problems = Vec::new();
        for s in 0..part.solids.len() {
            if !part.solid_is_geometrically_valid(s) {
                continue;
            }
            let Some((volume, area)) = part.solid_mass(s) else {
                continue;
            };
            if !(volume.is_finite() && volume > 0.0) {
                problems.push(format!("{file} solid {s}: volume {volume}"));
            }
            let faces: Option<f64> = part.solids[s]
                .faces
                .iter()
                .map(|&f| part.face_mass(f).map(|m| m[0]))
                .sum();
            if let Some(faces) = faces
                && (faces - area).abs() > 1e-9 * area.abs().max(1.0)
            {
                problems.push(format!(
                    "{file} solid {s}: area {area}, faces sum to {faces}"
                ));
            }
        }
        for f in 0..part.faces.len() {
            let Some(m) = part.face_moments(f) else {
                continue;
            };
            let b = part.face_bounds(f);
            let slack = 5e-3 + 1e-6 * b.diagonal();
            if (0..3).any(|i| m.centroid[i] < b.min[i] - slack || m.centroid[i] > b.max[i] + slack)
            {
                problems.push(format!(
                    "{file} face {f}: centroid {:?} outside {b:?}",
                    m.centroid
                ));
            }
        }
        problems
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
