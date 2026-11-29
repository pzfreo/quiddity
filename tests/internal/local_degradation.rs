//! The locally degraded retry: which corpus parts reach it, what it publishes there, and
//! placement invariance.

use super::common;

use std::path::PathBuf;

use quiddity::Part;
use quiddity::features::evidence::EvidenceError;
use quiddity::features::{Context, countersinks, holes, pockets};
use quiddity::kernel::step::{Placement, read_step_file, read_step_file_placed};

/// The corpus parts the locally degraded paths are checked on: the two the recogniser retries on, and
/// cgb202, whose locally degraded paths run without a retry.
const RETRY_INPUTS: [&str; 3] = [
    "cadgenbench_inputs/cgb202.step.gz",
    "inventory_refusal/13975.step.gz",
    "inventory_refusal/14052.step.gz",
];

/// The corpus parts the recogniser retries on.
const RETRIED: [&str; 2] = [
    "inventory_refusal/13975.step.gz",
    "inventory_refusal/14052.step.gz",
];

fn corpus() -> Option<PathBuf> {
    let corpus = common::corpus_dir();
    if corpus.is_none() {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
    }
    corpus
}

/// The strict and locally degraded hole evidence paths over one part, countersinks composed.
fn hole_paths(part: &Part) -> (Result<usize, EvidenceError>, Vec<Vec<usize>>) {
    let ctx = Context::new(part);
    let seats = countersinks::discover(&ctx);
    let strict = holes::discover_verified(&ctx, &seats).map(|found| found.len());
    let degraded = holes::discover_locally_degraded(&ctx, &seats)
        .unwrap_or_else(|e| panic!("locally degraded holes refused: {e}"))
        .into_iter()
        .map(|o| {
            let mut faces = o.defining;
            faces.sort_unstable();
            faces
        })
        .collect();
    (strict, degraded)
}

/// The locally degraded pocket evidence path over one part: each pocket's defining faces.
fn degraded_pockets(part: &Part) -> Result<Vec<Vec<usize>>, EvidenceError> {
    pockets::discover_locally_degraded(&Context::new(part)).map(|found| {
        found
            .into_iter()
            .map(|o| {
                let mut faces = o.defining;
                faces.sort_unstable();
                faces
            })
            .collect()
    })
}

/// Whether the recogniser reaches the retry on a part: its strict hole evidence refused for want of a
/// valid solid, and its solids not all valid (`BRepCheck_Analyzer(solid).IsValid()`, so faulted
/// faces count).
fn port_retries(part: &Part) -> bool {
    let all_valid = !part.solids.is_empty()
        && (0..part.solids.len()).all(|s| part.solid_is_geometrically_valid(s));
    matches!(hole_paths(part).0, Err(EvidenceError::NoValidSolid)) && !all_valid
}

/// The recogniser retries on exactly the listed corpus parts.
#[test]
fn retry_reaches_exactly_the_listed_parts() {
    let Some(dir) = corpus() else { return };
    let parts = common::corpus_parts(&dir);
    let retried: Vec<String> = common::parallel::map(&parts, |(file, path)| {
        port_retries(&read_step_file(path).unwrap()).then(|| file.clone())
    })
    .into_iter()
    .flatten()
    .collect();
    assert_eq!(retried, RETRIED);
}

/// On every retry input, `features::recognise` publishes the section-recess projection rather
/// than refusing it for want of a valid solid: 14052's one section recess, none elsewhere.
#[test]
fn retry_publishes_the_section_recess_projection() {
    let Some(dir) = corpus() else { return };
    let found = common::parallel::map(&RETRY_INPUTS, |file| {
        let part = read_step_file(&dir.join(file)).unwrap();
        let features = quiddity::features::recognise(&part);
        (
            features.section_recess_refusal.map(|e| e.to_string()),
            features.section_recesses.len(),
            features.section_recess_refusals.len(),
        )
    });
    assert_eq!(
        found,
        [(None, 0, 0), (None, 0, 0), (None, 1, 0)],
        "{RETRY_INPUTS:?}"
    );
}

/// Two of `tests/invariance.rs`'s rigid motions: one moving every axis and the origin, and one
/// reversing two axes.
const MOTIONS: [(&str, Placement); 2] = [
    (
        "rot_zx_moved",
        [
            [0.0, 0.0, 1.0, 123.456],
            [1.0, 0.0, 0.0, -78.9],
            [0.0, 1.0, 0.0, 41.3],
        ],
    ),
    (
        "rot_y180",
        [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
        ],
    ),
];

/// On every retry input, the locally degraded holes and pockets (and whether the recogniser
/// retries) are the same faces however the part is placed.
#[test]
fn locally_degraded_paths_are_placement_independent() {
    let Some(dir) = corpus() else { return };
    for file in RETRY_INPUTS {
        let path = dir.join(file);
        let base = read_step_file(&path).unwrap();
        let want = (
            port_retries(&base),
            hole_paths(&base).1,
            degraded_pockets(&base),
        );
        for (motion, placement) in &MOTIONS {
            let moved = read_step_file_placed(&path, placement).unwrap();
            let got = (
                port_retries(&moved),
                hole_paths(&moved).1,
                degraded_pockets(&moved),
            );
            assert_eq!(got, want, "{file} {motion}");
        }
    }
}
