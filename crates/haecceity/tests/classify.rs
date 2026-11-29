//! Point classification: the probe rays behind `classify::Classifier`'s answer agree on
//! parity at every point of `tests/fixtures/classify.json.gz` (points spread over each corpus
//! part), and named points classify as they must in every placement.

mod common;

use std::io::Read;

use haecceity::classify::{Classifier, State};
use haecceity::read_step_file;
use haecceity::step::read_step_file_placed;
use serde_json::Value;

/// The 2026-10-08 review's H7 point: OpenCascade answers OUT; a B-spline thread flank (face 60)
/// whose crossing the seed grid missed made a rotated placement answer In.
#[test]
fn thread_flank_point_is_out_in_every_placement() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let path = dir.join("cadgenbench/threaded_connector_109.step");
    let p = [-54.258, -12.391, 397.522];
    let rotations = [
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[0.6, -0.8, 0.0], [0.8, 0.6, 0.0], [0.0, 0.0, 1.0]],
        [[0.36, 0.48, -0.8], [-0.8, 0.6, 0.0], [0.48, 0.64, 0.6]],
    ];
    for r in rotations {
        let placement = [0, 1, 2].map(|i| [r[i][0], r[i][1], r[i][2], 0.0]);
        let part = read_step_file_placed(&path, &placement).unwrap();
        let q = [0, 1, 2].map(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2]);
        let state = Classifier::new(&part).classify(q);
        assert!(
            matches!(state, State::Out | State::Unknown),
            "{state:?} under {r:?}"
        );
    }
}

fn captured() -> Value {
    let path = common::fixtures().join("classify.json.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The points whose clean rays disagree on parity, with the crossings each ray counts: two on
/// cgb203, where faces 45 and 46 (and the faces about 71) do not close the shell exactly, and the
/// rest on 13975, a deliberately malformed part whose shell is not orientable.
const PARITY_EXCEPTIONS: [(&str, u64, &str); 13] = [
    ("cadgenbench_inputs/cgb203.step", 238, "4,4,2,3,0,0,4"),
    ("cadgenbench_inputs/cgb203.step", 270, "5,5,4,2,1,2,4"),
    ("inventory_refusal/13975.step.gz", 126, "1,1,2,1,1,1,1"),
    ("inventory_refusal/13975.step.gz", 132, "3,1,1,1,1,1,2"),
    ("inventory_refusal/13975.step.gz", 202, "2,2,2,3,2,2,2"),
    ("inventory_refusal/13975.step.gz", 203, "2,2,2,1,1,1,2"),
    ("inventory_refusal/13975.step.gz", 217, "1,1,3,2,1,1,3"),
    ("inventory_refusal/13975.step.gz", 219, "2,2,2,1,1,1,2"),
    ("inventory_refusal/13975.step.gz", 220, "2,2,2,1,1,1,2"),
    ("inventory_refusal/13975.step.gz", 225, "3,1,1,2,2,2,1"),
    ("inventory_refusal/13975.step.gz", 231, "2,2,2,2,3,2,2"),
    ("inventory_refusal/13975.step.gz", 240, "2,2,2,2,3,2,2"),
    ("inventory_refusal/13975.step.gz", 273, "1,1,1,2,2,2,1"),
];

/// Every clean ray through a point sees the same parity of crossings, whatever the vote decides,
/// except at the listed points, whose counts are pinned.
#[test]
fn clean_rays_agree_on_parity() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let mut found = Vec::new();
    let mut points = 0usize;
    for f in captured()["files"].as_array().unwrap() {
        let file = f["file"].as_str().unwrap();
        let part = read_step_file(&dir.join(file)).unwrap();
        let classifier = Classifier::new(&part);
        for (i, p) in f["points"].as_array().unwrap().iter().enumerate() {
            let p: [f64; 3] = serde_json::from_value(p.clone()).unwrap();
            points += 1;
            let rays = classifier.explain(p);
            let parities: Vec<usize> = rays.iter().flatten().map(|n| n % 2).collect();
            if parities.windows(2).any(|w| w[0] != w[1]) {
                let counts: Vec<String> = rays
                    .iter()
                    .map(|r| r.map_or("-".to_string(), |n| n.to_string()))
                    .collect();
                found.push((file.to_string(), i as u64, counts.join(",")));
            }
        }
    }
    eprintln!(
        "{points} points; clean rays disagree on parity at {}",
        found.len()
    );
    let mut listed: Vec<(String, u64, String)> = PARITY_EXCEPTIONS
        .iter()
        .map(|&(f, i, o)| (f.to_string(), i, o.to_string()))
        .collect();
    found.sort();
    listed.sort();
    assert_eq!(found, listed);
}

/// cgb242 point 299: B-spline face 715's side u = 1 collapses to a point, the corner where its
/// edges 968 and 494 meet. The corner's v is arbitrary there, and its loop took the v it arrived
/// with (1), so the boundary cut straight from (1, 1) to edge 494's far end (0, 0) and the
/// trimming domain lost the face's lower half: ray 6's crossing at uv (0.384, 0.052) was dropped
/// (4 crossings; OpenCascade 5). Run along the collapsed side, every clean ray agrees.
#[test]
fn a_loop_runs_along_a_collapsed_side() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let file = "cadgenbench_inputs/cgb242.step.gz";
    let part = read_step_file(&dir.join(file)).unwrap();
    assert!(part.domain(715).unwrap().contains(0.384, 0.052));
    let captured = captured();
    let entry = captured["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["file"] == file)
        .unwrap();
    let p: [f64; 3] = serde_json::from_value(entry["points"][299].clone()).unwrap();
    let rays = Classifier::new(&part).explain(p);
    assert_eq!(rays, [1, 1, 3, 1, 1, 3, 5].map(Some), "{rays:?}");
}
