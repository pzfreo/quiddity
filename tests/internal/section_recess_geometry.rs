//! Section-recess candidates: discovery consistency and rigid-motion references on the corpus and
//! named fixtures.

use super::common;
use super::slices;

use std::cmp::Ordering;
use std::collections::BTreeSet;

use quiddity::features::Context;
use quiddity::features::effective_surfaces::EffectiveFaces;
use quiddity::features::passages::PassageSectionVertex;
use quiddity::features::section_recess::open_profile_material_side;
use quiddity::features::section_recess_discovery::section_recesses_of;
use quiddity::features::section_recess_geometry::{
    Candidate, candidates, candidates_and_floor_readings,
};
use quiddity::features::sections::{LocalFrame, PlanarSection, SectionVertex};
use quiddity::kernel::step::{Placement, read_step_file, read_step_file_placed};
use serde_json::{Value, json};

const KNOWN: &str = "references/recess_geometry_motion.json";

fn floats<const N: usize>(v: &Value) -> [f64; N] {
    let a = v.as_array().unwrap();
    assert_eq!(a.len(), N, "{v}");
    std::array::from_fn(|i| a[i].as_f64().unwrap())
}

fn candidate_json(c: &Candidate) -> Value {
    json!({
        "defining": c.defining_faces,
        "constituent": c.constituent_faces,
        "mouth": c.mouth,
        "body": c.body,
        "section_shape": c.section_shape,
        "feature_kind": c.feature_kind,
        "geometry": serde_json::to_value(&c.geometry).unwrap(),
    })
}

/// Checks *found* differences (identity, description) against the listed entries of *case*, and
/// fails on an unlisted difference or a listed entry that no longer differs (of the files *ran*:
/// without the corpus its entries are not checked).
fn check_known(case: &str, found: Vec<(Value, String)>, ran: &BTreeSet<String>) {
    let known = common::load(KNOWN);
    let known = known.as_array().unwrap();
    common::check_verdicts("section_recess_geometry/known_differences.json", known);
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

fn require_corpus() {
    if common::corpus_dir().is_none() {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
    }
}

/// On every corpus part and named fixture, discovery keeps each candidate's claims and numbering,
/// and the floor readings are of the planar faces, in order, each once.
#[test]
fn candidate_discovery_and_floor_readings_are_consistent() {
    require_corpus();
    let parts = common::corpus_and_named_fixtures();
    common::parallel::map(&parts, |(file, path)| {
        let part = read_step_file(path).unwrap_or_else(|e| panic!("{file}: {e}"));
        let ctx = Context::new(&part);
        let surfaces = EffectiveFaces::new(&ctx);
        let (found, floor_readings) = candidates_and_floor_readings(&ctx, &surfaces);
        if let Ok(candidates) = &found {
            let expected: Vec<Value> = candidates
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let v = candidate_json(c);
                    json!({"index":i,"defining":v["defining"],"constituent":v["constituent"]})
                })
                .collect();
            let occurrences = section_recesses_of(candidates.clone()).unwrap();
            let got: Vec<Value> = occurrences
                .iter()
                .map(|o| {
                    let mut all = o.defining.clone();
                    all.extend(&o.context);
                    all.sort_unstable();
                    json!({"index":o.record.index(),"defining":o.defining,"constituent":all})
                })
                .collect();
            assert_eq!(
                got, expected,
                "{file}: discovery preserves candidate evidence"
            );
        }
        let mut readings = floor_readings.into_iter();
        for floor in 0..part.faces.len() {
            if !quiddity::features::graph::is_planar(&part, floor) {
                continue;
            }
            let (read, _) = readings.next().expect("a reading of every planar face");
            assert_eq!(read, floor, "{file}: planar faces read in order");
        }
        assert!(readings.next().is_none(), "{file}: only planar faces read");
    });
}

// --- rigid motions ----------------------------------------------------------------------------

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

/// Two projections of one geometry each move it by at most 0.002.
const PLACEMENT_TOL: f64 = 0.004;

type V3 = [f64; 3];
type V2 = [f64; 2];

fn rotate(r: &[[f64; 3]; 3], v: V3) -> V3 {
    [0, 1, 2].map(|i| r[i][0] * v[0] + r[i][1] * v[1] + r[i][2] * v[2])
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn round(value: f64, digits: i32) -> f64 {
    let scale = 10f64.powi(digits);
    (value * scale).round() / scale
}

fn point(v: &Value) -> V2 {
    floats::<2>(v)
}

fn vertex_list(boundary: &Value) -> Vec<(V2, f64)> {
    boundary
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (point(&v["point"]), v["bulge"].as_f64().unwrap()))
        .collect()
}

fn vertex_json(list: &[(V2, f64)]) -> Value {
    json!(
        list.iter()
            .map(|(p, b)| json!({"point": p, "bulge": b}))
            .collect::<Vec<_>>()
    )
}

/// One end surface carried into the moved frame: *m* maps the old section coordinates to the
/// new, a run coordinate t becomes `s t + k`.
fn moved_surface(surface: &Value, m: [[f64; 2]; 2], s: f64, k: f64) -> Value {
    let map = |p: V2| {
        [
            m[0][0] * p[0] + m[0][1] * p[1],
            m[1][0] * p[0] + m[1][1] * p[1],
        ]
    };
    let gradient = |g: V2| map(g).map(|c| s * c);
    match surface["type"].as_str().unwrap() {
        "plane" => json!({"type": "plane", "gradient": gradient(point(&surface["gradient"]))}),
        "plane_envelope" => {
            let mut terms: Vec<(f64, V2)> = surface["terms"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| {
                    (
                        s * t["height"].as_f64().unwrap() + k,
                        gradient(point(&t["gradient"])),
                    )
                })
                .collect();
            terms.sort_by(|a, b| {
                (a.0, a.1[0], a.1[1])
                    .partial_cmp(&(b.0, b.1[0], b.1[1]))
                    .unwrap_or(Ordering::Equal)
            });
            let operator = match (surface["operator"].as_str().unwrap(), s > 0.0) {
                (op, true) => op.to_owned(),
                ("min", false) => "max".to_owned(),
                _ => "min".to_owned(),
            };
            json!({"type": "plane_envelope", "operator": operator,
                   "terms": terms.iter().map(|(h, g)| json!({"height": h, "gradient": g}))
                       .collect::<Vec<_>>()})
        }
        "cylinder" => {
            let p = floats::<3>(&surface["axis_point"]);
            let xy = map([p[0], p[1]]);
            let mut d = map(point(&surface["axis_direction"]));
            let dominant = if d[0].abs() > d[1].abs() { 0 } else { 1 };
            if d[dominant] < 0.0 {
                d = [-d[0], -d[1]];
            }
            let branch = match (surface["branch"].as_str().unwrap(), s > 0.0) {
                (b, true) => b.to_owned(),
                ("positive", false) => "negative".to_owned(),
                _ => "positive".to_owned(),
            };
            json!({"type": "cylinder", "axis_point": [xy[0], xy[1], s * p[2] + k],
                   "axis_direction": d, "radius": surface["radius"], "branch": branch})
        }
        other => panic!("unknown end surface {other}"),
    }
}

/// The geometry carried by the motion and re-expressed in its moved run's canonical frame.
fn moved_geometry(g: &Value, r: &[[f64; 3]; 3], t: V3) -> Value {
    let f = &g["frame"];
    let o = rotate(r, floats::<3>(&f["origin"]));
    let o = [0, 1, 2].map(|i| o[i] + t[i]);
    let (d, u, v) = (
        rotate(r, floats::<3>(&f["run"])),
        rotate(r, floats::<3>(&f["u"])),
        rotate(r, floats::<3>(&f["v"])),
    );
    let c = LocalFrame::canonical(d, o).unwrap();
    let s = dot(d, c.run).signum();
    let k = dot(t, c.run);
    let m = [[dot(u, c.u), dot(v, c.u)], [dot(u, c.v), dot(v, c.v)]];
    let map = |p: V2| {
        [
            m[0][0] * p[0] + m[0][1] * p[1],
            m[1][0] * p[0] + m[1][1] * p[1],
        ]
    };
    let [lo, hi] = floats::<2>(&g["run_interval"]);
    let run_interval = if s > 0.0 {
        [lo + k, hi + k]
    } else {
        [-hi + k, -lo + k]
    };
    let ends = &g["ends"];
    let end = |e: &Value| {
        json!({"condition": e["condition"],
               "surface": moved_surface(&e["surface"], m, s, k)})
    };
    let (low, high) = if s > 0.0 {
        (end(&ends["low"]), end(&ends["high"]))
    } else {
        (end(&ends["high"]), end(&ends["low"]))
    };
    let profile = &g["profile"];
    let mapped: Vec<(V2, f64)> = vertex_list(&profile["boundary"])
        .into_iter()
        .map(|(p, b)| (map(p), s * b))
        .collect();
    let profile = if profile["closure"] == "closed" {
        let section = PlanarSection::new(
            mapped
                .iter()
                .map(|&(p, b)| SectionVertex::new(p, b).unwrap())
                .collect(),
        )
        .unwrap();
        let list: Vec<(V2, f64)> = section
            .boundary()
            .iter()
            .map(|v| (v.point, v.bulge))
            .collect();
        json!({"closure": "closed", "boundary": vertex_json(&list)})
    } else {
        let n = mapped.len();
        let reversed: Vec<(V2, f64)> = (0..n)
            .map(|i| {
                let bulge = if i < n - 1 { -mapped[n - 2 - i].1 } else { 0.0 };
                (mapped[n - 1 - i].0, bulge)
            })
            .collect();
        let serial = |l: &[(V2, f64)]| -> Vec<f64> {
            l.iter()
                .flat_map(|(p, b)| [round(p[0], 4), round(p[1], 4), *b])
                .collect()
        };
        let chain = if serial(&reversed).partial_cmp(&serial(&mapped)) == Some(Ordering::Less) {
            reversed
        } else {
            mapped
        };
        let vertices: Vec<PassageSectionVertex> = chain
            .iter()
            .map(|&(point, bulge)| PassageSectionVertex { point, bulge })
            .collect();
        json!({"closure": "open", "boundary": vertex_json(&chain),
               "opening": [chain[chain.len() - 1].0, chain[0].0],
               "material_side": open_profile_material_side(&vertices).unwrap()})
    };
    json!({"type": "section_recess",
           "frame": {"origin": c.origin, "run": c.run, "u": c.u, "v": c.v},
           "run_interval": run_interval, "profile": profile,
           "ends": {"low": low, "high": high}})
}

/// Structural equality with numbers within *tol*.
fn close(a: &Value, b: &Value, tol: f64) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= tol
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| close(p, q, tol))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| close(v, w, tol)))
        }
        _ => a == b,
    }
}

/// A closed profile's boundary agrees up to its start vertex (the canonical start is the
/// least serialized vertex, which two placements may round to different sides of a tie).
fn same_geometry(got: &Value, want: &Value) -> bool {
    if close(got, want, PLACEMENT_TOL) {
        return true;
    }
    if got["profile"]["closure"] != "closed" || want["profile"]["closure"] != "closed" {
        return false;
    }
    let boundary = got["profile"]["boundary"].as_array().unwrap();
    (1..boundary.len()).any(|shift| {
        let mut turned = got.clone();
        let rotated: Vec<Value> = boundary[shift..]
            .iter()
            .chain(&boundary[..shift])
            .cloned()
            .collect();
        turned["profile"]["boundary"] = json!(rotated);
        close(&turned, want, PLACEMENT_TOL)
    })
}

/// The files the invariance test reads, each once: the corpus parts and named fixtures. It is
/// sliced by file, so every listed entry of a file is in one slice.
fn moved_files() -> Vec<String> {
    common::corpus_and_named_fixtures()
        .into_iter()
        .map(|(file, _)| file)
        .collect()
}

/// The candidates under every motion: one test per slice of the moved runs' files
/// (`tests/support/slices.rs`).
fn candidates_invariant(k: usize, n: usize) {
    require_corpus();
    let mine = slices::slice(&moved_files(), k, n);
    let runs: Vec<(String, std::path::PathBuf)> = common::corpus_and_named_fixtures()
        .into_iter()
        .filter(|(file, _)| mine.contains(file))
        .collect();
    assert!(!runs.is_empty());
    // Every run's part unmoved and under every motion, all spread over every core at once (so a
    // costly part's readings run side by side); the candidates come back in run order, motion by
    // motion. A part the corpus does not have reads as `None`.
    let readings: Vec<(usize, Option<&Motion>)> = (0..runs.len())
        .flat_map(|i| {
            std::iter::once(None)
                .chain(MOTIONS.iter().map(Some))
                .map(move |m| (i, m))
        })
        .collect();
    let mut read_all = common::parallel::map(&readings, |&(i, motion)| {
        let (file, path) = &runs[i];
        let part = match motion {
            None => read_step_file(path).unwrap_or_else(|e| panic!("{file}: {e}")),
            Some((_, r, t)) => {
                let placement: Placement = [0, 1, 2].map(|i| [r[i][0], r[i][1], r[i][2], t[i]]);
                read_step_file_placed(path, &placement).unwrap_or_else(|e| panic!("{file}: {e}"))
            }
        };
        let ctx = Context::new(&part);
        let surfaces = EffectiveFaces::new(&ctx);
        candidates(&ctx, &surfaces)
    })
    .into_iter();
    let found: Vec<(Value, String)> = runs
        .iter()
        .flat_map(|(file, _)| {
            let want = read_all.next().unwrap().unwrap();
            let moved: Vec<_> = read_all.by_ref().take(MOTIONS.len()).collect();
            let mut out = Vec::new();
            for ((name, r, t), got) in MOTIONS.iter().zip(moved) {
                let problem = match got {
                    Err(e) => Some(format!("refused: {}", e.0)),
                    Ok(got) if got.len() != want.len() => Some(format!(
                        "{} candidates moved, {} unmoved: moved {:?}, unmoved {:?}",
                        got.len(),
                        want.len(),
                        got.iter().map(|c| &c.constituent_faces).collect::<Vec<_>>(),
                        want.iter()
                            .map(|c| &c.constituent_faces)
                            .collect::<Vec<_>>()
                    )),
                    Ok(got) => got.iter().zip(&want).find_map(|(g, w)| {
                        let mut gj = candidate_json(g);
                        let mut wj = candidate_json(w);
                        let expected = moved_geometry(&wj["geometry"], r, *t);
                        let geometry = gj["geometry"].take();
                        wj["geometry"] = Value::Null;
                        if gj != wj {
                            Some(format!("faces or class moved {gj}, unmoved {wj}"))
                        } else if !same_geometry(&geometry, &expected) {
                            Some(format!(
                                "{:?} geometry\n  moved    {geometry}\n  expected {expected}",
                                g.constituent_faces
                            ))
                        } else {
                            None
                        }
                    }),
                };
                if let Some(text) = problem {
                    out.push((
                        json!({"case": "invariance", "file": file, "motion": name}),
                        format!("{file} {name}: {text}"),
                    ));
                }
            }
            out
        })
        .collect();
    let ran: BTreeSet<String> = runs.into_iter().map(|(file, _)| file).collect();
    check_known("invariance", found, &ran);
}

sliced!(
    candidates_do_not_depend_on_placement,
    super::candidates_invariant,
    files: super::moved_files,
    [0 => slice_0, 1 => slice_1, 2 => slice_2, 3 => slice_3]
);
