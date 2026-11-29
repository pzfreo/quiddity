//! Seat and envelope-passage proofs: placement invariance on the corpus and named fixtures.

use super::common;

use std::collections::BTreeSet;

use quiddity::Part;
use quiddity::features::Context;
use quiddity::features::cylindrical_seats::cylindrical_seat_proofs;
use quiddity::features::plane_envelope_passages::plane_envelope_passage_proofs;
use quiddity::kernel::step::{Placement, read_step_file, read_step_file_placed};
use serde_json::{Value, json};

const KNOWN: &str = "references/section_helper_motion.json";

fn indices(v: &Value) -> Vec<usize> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_u64().unwrap() as usize)
        .collect()
}

/// Checks *found* differences (identity, description) against the listed entries of *case*, and
/// fails on an unlisted difference or a listed entry that no longer differs (of the files *ran*,
/// when given: without the corpus its entries are not checked).
fn check_known(case: &str, found: Vec<(Value, String)>, ran: Option<&BTreeSet<String>>) {
    let known = common::load(KNOWN);
    let known = known.as_array().unwrap();
    common::check_verdicts("known_section_recess_helpers.json", known);
    let listed: Vec<&Value> = known
        .iter()
        .filter(|k| k["case"] == case)
        .filter(|k| ran.is_none_or(|r| k["file"].as_str().is_some_and(|f| r.contains(f))))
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
/// values (the axial length and arc bulge of a seat; the section, the interval's length, the
/// terms' gradients' size and the volume of an envelope passage), sorted.
fn placement_free(part: &Part) -> Value {
    let ctx = Context::new(part);
    let mut seats: Vec<Value> = cylindrical_seat_proofs(&ctx)
        .iter()
        .map(|p| {
            let chord = [0, 1].map(|i| p.boundary[1].point[i] - p.boundary[0].point[i]);
            json!({
                "walls": p.walls,
                "context": p.context,
                "length": p.run_interval.1 - p.run_interval.0,
                "chord": chord[0].hypot(chord[1]),
                "bulge": p.boundary[0].bulge.abs(),
            })
        })
        .collect();
    seats.sort_by_key(|s| indices(&s["walls"]));
    let mut envelopes: Vec<Value> = plane_envelope_passage_proofs(&ctx)
        .iter()
        .map(|p| {
            // Sorted: tied terms are ordered by round-off (see `tied_terms`).
            let mut slopes: Vec<f64> = p.terms.iter().map(|(_, g)| g[0].hypot(g[1])).collect();
            slopes.sort_by(f64::total_cmp);
            json!({
                "walls": p.walls,
                "planar_context": p.planar_context,
                "roof_contexts": p.roof_contexts,
                "area": p.section.area(),
                "sides": p.section.boundary().len(),
                "slopes": slopes,
                "volume": p.volume,
            })
        })
        .collect();
    envelopes.sort_by_key(|e| (e["planar_context"].as_u64(), indices(&e["walls"])));
    json!({"seats": seats, "envelopes": envelopes})
}

/// The seat and envelope-passage proofs of every corpus part and named fixture are the same
/// faces and values however the part is placed.
#[test]
fn proofs_do_not_depend_on_placement() {
    let parts = common::corpus_and_named_fixtures();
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
    check_known("invariance", found, Some(&ran));
}
