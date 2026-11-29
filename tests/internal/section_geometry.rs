//! Cylindrical pocket and passage proofs: placement invariance on the corpus and named fixtures.

use super::common;

use std::collections::BTreeSet;

use quiddity::Part;
use quiddity::features::Context;
use quiddity::features::cylindrical_passages::cylindrical_passage_proofs;
use quiddity::features::cylindrical_pockets::cylindrical_pocket_proofs;
use quiddity::features::effective_surfaces::EffectiveFaces;
use quiddity::kernel::step::{Placement, read_step_file, read_step_file_placed};
use serde_json::{Value, json};

const KNOWN: &str = "references/cylindrical_proof_motion.json";

fn indices(v: &Value) -> Vec<usize> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_u64().unwrap() as usize)
        .collect()
}

/// Checks *found* differences (identity, description) against the listed entries of *case*, and
/// fails on an unlisted difference or a listed entry that no longer differs (of the files *ran*:
/// without the corpus its entries are not checked).
fn check_known(case: &str, found: Vec<(Value, String)>, ran: &BTreeSet<String>) {
    check_reference(case, found, ran, KNOWN);
}

fn check_reference(
    case: &str,
    found: Vec<(Value, String)>,
    ran: &BTreeSet<String>,
    reference: &str,
) {
    let known = common::load(reference);
    let known = known.as_array().unwrap();
    common::check_verdicts(reference, known);
    let listed: Vec<&Value> = known
        .iter()
        .filter(|k| k["case"] == case)
        .filter(|k| k["file"].as_str().is_some_and(|f| ran.contains(f)))
        .collect();
    let mut problems = Vec::new();
    let mut seen = vec![false; listed.len()];
    for (identity, text) in &found {
        let position = listed.iter().position(|k| {
            identity
                .as_object()
                .unwrap()
                .iter()
                .all(|(key, value)| &k[key] == value)
        });
        match position {
            Some(i) if seen[i] => problems.push(format!("listed twice: {identity}")),
            Some(i) => seen[i] = true,
            None => problems.push(format!("unlisted difference: {text}\n  entry: {identity}")),
        }
    }
    for (i, k) in listed.iter().enumerate() {
        if !seen[i] {
            problems.push(format!("listed entry no longer differs: {k}"));
        }
    }
    assert!(problems.is_empty(), "{case}:\n{}", problems.join("\n"));
}

/// `tests/invariance.rs`'s motions: a non-round translation and right-angle rotations.
const T: [f64; 3] = [123.456, -78.9, 41.3];
/// A named motion: rotation rows and translation.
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

/// What a part proves independent of where it sits: per proof its faces and its placement-free
/// values, sorted.
fn placement_free(part: &Part) -> Value {
    let ctx = Context::new(part);
    let surfaces = EffectiveFaces::new(&ctx);
    let mut pockets: Vec<Value> = cylindrical_pocket_proofs(&ctx, &surfaces)
        .iter()
        .map(|p| {
            json!({
                "floor": p.floor, "walls": p.walls, "stock": p.stock, "owner": p.owner,
                "radius": p.radius, "volume": p.volume,
            })
        })
        .collect();
    pockets.sort_by_key(|p| (p["floor"].as_u64(), p["stock"].as_u64()));
    let mut passages: Vec<Value> = cylindrical_passage_proofs(&ctx, &surfaces)
        .iter()
        .map(|p| {
            json!({
                "walls": p.walls, "cylinder": p.cylinder, "planar_context": p.planar_context,
                "owner": p.owner, "area": p.section.area(),
                "sides": p.section.boundary().len(),
                "length": (p.run_interval.1 - p.run_interval.0).abs(),
                "radius": p.radius, "volume": p.volume,
            })
        })
        .collect();
    passages.sort_by_key(|p| {
        (
            p["planar_context"].as_u64(),
            p["cylinder"].as_u64(),
            indices(&p["walls"]),
        )
    });
    json!({"pockets": pockets, "passages": passages})
}

/// The cylindrical pocket and passage proofs of every corpus part and named part are the same
/// faces and values however the part is placed.
#[test]
fn proofs_do_not_depend_on_placement() {
    // The corpus (names with a directory) and the named parts under `parts/`; the top-level
    // fixtures are left out for time (under six motions they cost about five minutes).
    let parts: Vec<(String, std::path::PathBuf)> = common::corpus_and_named_fixtures()
        .into_iter()
        .filter(|(file, _)| file.contains('/'))
        .collect();
    let found: Vec<(Value, String)> = common::parallel::map(&parts, |(file, path)| {
        let part = read_step_file(path).unwrap_or_else(|e| panic!("{file}: {e}"));
        let want = placement_free(&part);
        let mut out = Vec::new();
        for (name, r, t) in MOTIONS {
            let placement: Placement = [0, 1, 2].map(|i| [r[i][0], r[i][1], r[i][2], t[i]]);
            let moved =
                read_step_file_placed(path, &placement).unwrap_or_else(|e| panic!("{file}: {e}"));
            let got = placement_free(&moved);
            if !common::same(&got, &want) {
                out.push((
                    json!({"case": "invariance", "file": file, "motion": name}),
                    format!(
                        "{file} {name}: moved, unmoved {}",
                        common::diff(&got, &want)
                    ),
                ));
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect();
    let ran: BTreeSet<String> = parts.into_iter().map(|(file, _)| file).collect();
    check_known("invariance", found, &ran);
}
