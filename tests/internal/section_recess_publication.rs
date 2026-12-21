//! Section-recess publication on 30 quality parts and the pattern parts: inferred-frame,
//! additivity, pattern membership and geometry checks.

use super::common;

use quiddity::correspondence;
use quiddity::kernel::step::IDENTITY;
use quiddity::recognition::{self, RecognitionDocument};
use quiddity::serve;
use serde_json::{Value, json};

struct Run {
    baseline: Value,
    caller_unpublished: RecognitionDocument,
    framed_unpublished: RecognitionDocument,
    caller: RecognitionDocument,
    framed: RecognitionDocument,
    framed_recesses: Value,
}

fn runs() -> Vec<Run> {
    let Some(corpus) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
        return Vec::new();
    };
    let baseline = common::load("section_recess_publication_baseline.json");
    let rows = baseline["runs"].as_array().unwrap();
    assert_eq!(rows.len(), 30);
    common::parallel::map(rows, |baseline| {
        let file = baseline["file"].as_str().unwrap();
        let path = corpus.join(file);
        let part = quiddity::read_step_file(&path).unwrap();
        let caller = correspondence::caller_space_recognise(&part);
        assert!(caller.features.section_recess_refusal.is_none(), "{file}");
        let caller_doc = recognition::document(&caller, part.faces.len());
        let (_, framed, _) = serve::recognise_step(path.to_str().unwrap(), &IDENTITY).unwrap();
        Run {
            baseline: baseline.clone(),
            caller_unpublished: without_section_recess_publication(&caller, part.faces.len()),
            framed_unpublished: without_section_recess_publication(&framed, part.faces.len()),
            caller: caller_doc,
            framed: recognition::document(&framed, part.faces.len()),
            framed_recesses: json!(
                recognition::families(&framed.features)
                    .into_iter()
                    .find(|(f, _)| f == "section_recesses")
                    .unwrap()
                    .1
            ),
        }
    })
}

fn recesses(doc: &RecognitionDocument) -> Vec<Value> {
    doc.records
        .iter()
        .filter(|r| r.family == "section_recesses")
        .enumerate()
        .map(|(index, r)| {
            assert_eq!(r.id, format!("section_recesses/{index}"));
            assert_eq!(
                r.record_type,
                if r.parameters.contains_key("reason") {
                    "SectionRecessRefusal"
                } else {
                    "SectionRecess"
                }
            );
            assert_eq!(json!(r.faces), r.parameters["evidence"]["defining_faces"]);
            Value::Object(r.parameters.clone())
        })
        .collect()
}

/// On the quality parts, each published section recess is well formed (`recesses`) and has its
/// expected kind, section shape and run length (`section_recess_publication_baseline.json`), the framed
/// document publishes the framed records, and publication only adds to the document.
#[test]
fn quality_section_recesses_are_published_additively() {
    let runs = runs();
    if runs.is_empty() {
        return;
    }
    for run in &runs {
        let file = run.baseline["file"].as_str().unwrap();
        let mut got: Vec<Value> = recesses(&run.caller)
            .iter()
            .map(|r| match r.get("reason") {
                Some(reason) => json!(["refusal", reason, null]),
                None => {
                    let c = &r["classification"];
                    let i = &r["geometry"]["run_interval"];
                    let length = i[1].as_f64().unwrap() - i[0].as_f64().unwrap();
                    json!([c["feature_kind"], c["section_shape"], length])
                }
            })
            .collect();
        got.sort_by(|a, b| {
            let key = |v: &Value| {
                (
                    v[0].to_string(),
                    v[1].to_string(),
                    v[2].as_f64().unwrap_or(0.0),
                )
            };
            key(a).partial_cmp(&key(b)).unwrap()
        });
        assert!(
            common::snapshot::close(&json!(got), &run.baseline["recesses"], 1e-6),
            "{file}: section recesses {}, expected {}",
            json!(got),
            run.baseline["recesses"]
        );
    }
    inferred_frame_section_recesses_are_published(&runs);
    section_recess_publication_is_additive(&runs);
}

fn inferred_frame_section_recesses_are_published(runs: &[Run]) {
    let mut published = 0;
    for run in runs {
        let file = run.baseline["file"].as_str().unwrap();
        let got = json!(recesses(&run.framed));
        assert_eq!(
            got, run.framed_recesses,
            "{file}: framed records lost or changed"
        );
        published += got.as_array().unwrap().len();
        let bytes = serde_json::to_vec(&run.framed).unwrap();
        let back: RecognitionDocument = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back, run.framed, "{file}: document round trip");
    }
    assert!(published > 0, "no framed section recesses published");
}

/// Build through the normal document builder with only section-recess publication disabled.
/// Recognition, numeric measurements, fingerprints and frame mapping are the same run's.
fn without_section_recess_publication(
    recognition: &correspondence::Recognition,
    face_count: usize,
) -> RecognitionDocument {
    let mut unpublished = recognition.clone();
    unpublished.features.section_recesses.clear();
    unpublished.features.section_recess_refusals.clear();
    unpublished.features.section_recess_patterns.clear();
    recognition::document(&unpublished, face_count)
}

/// Project both documents onto the pre-publication contract. Later additive trust fields
/// and void diagnostics have their own payload checks; no measured field is normalised.
/// Keep record order, IDs, face claims, parameters, local paths, frame and package version.
fn existing_document_bytes(document: &RecognitionDocument) -> Vec<u8> {
    let mut value = serde_json::to_value(document).unwrap();
    let object = value.as_object_mut().unwrap();
    // Accounting depends on the published records, so omit it in this legacy projection.
    object.remove("face_accounting");
    object.remove("source_sha256");
    object.remove("run_mode");
    let records = object["records"].as_array_mut().unwrap();
    records.retain(|r| {
        !matches!(
            r["family"].as_str().unwrap(),
            "section_recesses" | "section_recess_patterns"
        ) && r["record_type"] != "InteriorVoidRefusal"
    });
    for record in records {
        record.as_object_mut().unwrap().remove("evidence_status");
    }
    serde_json::to_vec(&value).unwrap()
}

fn section_recess_publication_is_additive(runs: &[Run]) {
    for run in runs {
        let file = run.baseline["file"].as_str().unwrap();
        for (name, published, unpublished) in [
            ("caller", &run.caller, &run.caller_unpublished),
            ("framed", &run.framed, &run.framed_unpublished),
        ] {
            assert!(
                unpublished.records.iter().all(|r| !matches!(
                    r.family.as_str(),
                    "section_recesses" | "section_recess_patterns"
                )),
                "{file}: {name} unpublished path emitted section recesses"
            );
            assert_eq!(
                existing_document_bytes(published),
                existing_document_bytes(unpublished),
                "{file}: {name} section-recess publication changed existing document bytes"
            );
        }
    }
}

/// A section-recess pattern's shape: an array of `count` members at `pitch`, or a grid.
#[derive(Debug)]
enum Pattern {
    Array {
        count: usize,
        pitch: f64,
    },
    Grid {
        rows: u64,
        cols: u64,
        row_pitch: f64,
        col_pitch: f64,
    },
}

/// The pattern parts (under `tests/fixtures/parts`): rectangular, obround and rounded profiles,
/// arrays and grids, each publishing one section-recess pattern of this shape.
const PATTERN_PARTS: [(&str, Pattern); 20] = [
    (
        "09a1faf2f58f8e05.step.gz",
        Pattern::Array {
            count: 3,
            pitch: 25.0,
        },
    ),
    (
        "267b61485f4c4b6a.step.gz",
        Pattern::Grid {
            rows: 3,
            cols: 2,
            row_pitch: 30.000221206700182,
            col_pitch: 15.000070296131579,
        },
    ),
    (
        "29cd4ef2681bfe08.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 50.0,
            col_pitch: 25.0,
        },
    ),
    (
        "67d3c96dc4132861.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 50.0,
            col_pitch: 25.0,
        },
    ),
    (
        "73a78b007f77889a.step.gz",
        Pattern::Grid {
            rows: 3,
            cols: 2,
            row_pitch: 29.999819340135094,
            col_pitch: 14.999577727389529,
        },
    ),
    (
        "7a8d17c9e32c8dfa.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 50.0,
            col_pitch: 25.0,
        },
    ),
    (
        "7cfefae2958556ec.step.gz",
        Pattern::Grid {
            rows: 3,
            cols: 2,
            row_pitch: 30.000221206700182,
            col_pitch: 15.000070296131579,
        },
    ),
    (
        "7efc94f6bcc54066.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 30.000235590851222,
            col_pitch: 14.999909683061428,
        },
    ),
    (
        "88994bc5b6848c14.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 50.0,
            col_pitch: 25.0,
        },
    ),
    (
        "9a5f38a8c0fbe938.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 60.0,
            col_pitch: 30.0,
        },
    ),
    (
        "a15a67951a64db7c.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 30.000140588992675,
            col_pitch: 14.999989683329787,
        },
    ),
    (
        "ac3de918d2210edf.step.gz",
        Pattern::Grid {
            rows: 3,
            cols: 2,
            row_pitch: 30.000221206700182,
            col_pitch: 15.000070296131579,
        },
    ),
    (
        "ae8a679329e2e685.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 30.000235590851222,
            col_pitch: 14.999909683061428,
        },
    ),
    (
        "b68e274751f3f057.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 30.000140588992675,
            col_pitch: 14.999989683329787,
        },
    ),
    (
        "c02d35e28235feee.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 50.0,
            col_pitch: 25.0,
        },
    ),
    (
        "c399f88f6d13505a.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 30.000235590851222,
            col_pitch: 14.999909683061428,
        },
    ),
    (
        "c40fe5b93b383c88.step.gz",
        Pattern::Grid {
            rows: 3,
            cols: 2,
            row_pitch: 29.999819340135094,
            col_pitch: 14.999577727389529,
        },
    ),
    (
        "ce6d9950a73a6beb.step.gz",
        Pattern::Grid {
            rows: 3,
            cols: 2,
            row_pitch: 29.999819340135094,
            col_pitch: 14.999577727389529,
        },
    ),
    (
        "e66bb72e930f6a46.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 60.0,
            col_pitch: 30.0,
        },
    ),
    (
        "ef7e51c60e7131c4.step.gz",
        Pattern::Grid {
            rows: 2,
            cols: 3,
            row_pitch: 30.000140588992675,
            col_pitch: 14.999989683329787,
        },
    ),
];

/// On each pattern part the document publishes one section-recess pattern, whose faces are its
/// members' faces.
#[test]
fn pattern_publication_claims_the_member_faces() {
    let mut checked = 0;
    for (file, want) in &PATTERN_PARTS {
        let part = quiddity::read_step_file(&common::fixtures().join("parts").join(file)).unwrap();
        let rec = correspondence::caller_space_recognise(&part);
        let doc = recognition::document(&rec, part.faces.len());
        assert_eq!(doc.schema_version, "quiddity-rust/recognition/7");
        let patterns: Vec<Value> = doc
            .records
            .iter()
            .filter(|r| r.family == "section_recess_patterns")
            .map(|r| Value::Object(r.parameters.clone()))
            .collect();
        assert_eq!(patterns.len(), 1, "{file}");
        let p = &patterns[0];
        let near = |key: &str, want: f64| (p[key].as_f64().unwrap() - want).abs() <= 1e-6;
        let shaped = match *want {
            Pattern::Array { count, pitch } => {
                p["members"].as_array().unwrap().len() == count && near("pitch", pitch)
            }
            Pattern::Grid {
                rows,
                cols,
                row_pitch,
                col_pitch,
            } => {
                p["rows"] == rows
                    && p["cols"] == cols
                    && near("row_pitch", row_pitch)
                    && near("col_pitch", col_pitch)
            }
        };
        assert!(shaped, "{file}: {p}, want {want:?}");
        for p in doc
            .records
            .iter()
            .filter(|r| r.family == "section_recess_patterns")
        {
            let mut faces: Vec<usize> = Vec::new();
            for m in p.parameters["members"].as_array().unwrap() {
                let member = doc
                    .records
                    .iter()
                    .find(|r| {
                        r.family == "section_recesses"
                            && r.record_type == "SectionRecess"
                            && r.parameters["index"] == *m
                    })
                    .unwrap();
                faces.extend(&member.faces);
            }
            faces.sort_unstable();
            faces.dedup();
            assert_eq!(p.faces, faces);
        }
        checked += 1;
    }
    assert_eq!(checked, PATTERN_PARTS.len());
}

#[test]
fn k3_degraded_records_keep_their_geometry_in_the_published_document() {
    let Some(corpus) = common::corpus_dir() else {
        return;
    };
    for (name, count) in [("13975", 0), ("14052", 1)] {
        let part =
            quiddity::read_step_file(&corpus.join(format!("inventory_refusal/{name}.step.gz")))
                .unwrap();
        let rec = correspondence::caller_space_recognise(&part);
        assert!(rec.features.section_recess_refusal.is_none());
        let doc = recognition::document(&rec, part.faces.len());
        let records: Vec<_> = doc
            .records
            .iter()
            .filter(|r| r.family == "section_recesses" && r.record_type == "SectionRecess")
            .collect();
        assert_eq!(records.len(), count, "{name}");
        if count == 1 {
            assert_eq!(
                records[0].parameters["geometry"]["profile"]["boundary"]
                    .as_array()
                    .unwrap()
                    .len(),
                3
            );
        }
    }
}

#[test]
fn exact_recess_sources_survive_publication_and_motion() {
    let Some(corpus) = common::corpus_dir() else {
        return;
    };
    let base = quiddity::read_step_file(&corpus.join("mfcadpp/1000.step")).unwrap();
    let (s, c) = 0.37_f64.sin_cos();
    for placement in [
        IDENTITY,
        [[c, 0., s, 123.456], [0., 1., 0., -78.9], [-s, 0., c, 41.3]],
    ] {
        let part = base.transformed(&placement).unwrap();
        let rec = correspondence::caller_space_recognise(&part);
        let doc = recognition::document(&rec, part.faces.len());
        let duplicate = doc
            .records
            .iter()
            .find(|r| r.id == "section_recesses/5")
            .unwrap();
        assert_eq!(duplicate.parameters["source"], "section_passages/0");
        let source = doc
            .records
            .iter()
            .find(|r| r.id == "section_passages/0")
            .unwrap();
        assert_eq!(duplicate.faces, source.faces);
        // A partial overlap is retained, without pretending to be an identical source.
        let partial = doc
            .records
            .iter()
            .find(|r| r.id == "section_recesses/0")
            .unwrap();
        assert!(!partial.parameters.contains_key("source"));
        assert!(
            doc.records
                .iter()
                .filter(|r| r.family != "section_recesses")
                .all(|r| r.faces != partial.faces)
        );
    }
}

#[test]
fn recess_only_record_has_no_source_reference() {
    let Some(corpus) = common::corpus_dir() else {
        return;
    };
    let part = quiddity::read_step_file(&corpus.join("inventory_refusal/14052.step.gz")).unwrap();
    let rec = correspondence::caller_space_recognise(&part);
    assert_eq!(rec.features.section_recesses.len(), 1);
    assert!(rec.features.section_recesses[0].source.is_none());
    let doc = recognition::document(&rec, part.faces.len());
    let recess = doc
        .records
        .iter()
        .find(|r| r.id == "section_recesses/0")
        .unwrap();
    assert!(!recess.parameters.contains_key("source"));
    assert!(
        doc.records
            .iter()
            .filter(|r| r.family != "section_recesses")
            .all(|r| r.faces != recess.faces)
    );
}

#[test]
fn rounded_pocket_survives_every_start_of_its_floor_loop() {
    use std::io::Read;

    let bytes = include_bytes!("../fixtures/multi_solid/rounded_pocket.stp.gz");
    let mut step = String::new();
    flate2::read::GzDecoder::new(&bytes[..])
        .read_to_string(&mut step)
        .unwrap();

    // Only the first edge of loop #1016 on face #1014 changes (#823).
    let mut edges = [
        "#1017", "#1018", "#1019", "#1020", "#1021", "#1022", "#1023", "#1024",
    ];
    let original = edges.join(",");
    assert_eq!(step.matches(&original).count(), 1);
    for _ in 0..edges.len() {
        let input = step.replace(&original, &edges.join(","));
        let json = quiddity::file_api::recognise_bytes(input.into_bytes()).unwrap();
        let output: Value = serde_json::from_str(&json).unwrap();
        let pockets = output["section_recesses"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["classification"]["feature_kind"] == "pocket")
            .count();
        assert_eq!(pockets, 1, "first edge {}", edges[0]);
        edges.rotate_left(1);
    }
}
