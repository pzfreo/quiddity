//! The `quiddity` command line: usage, its output (the recognition document beside the records
//! and fingerprints), and honest failure on broken STEP files.
//!
//! The broken files under `tests/fixtures/broken/` are derived from `rejected_cylinder.step`
//! (a three-face cylinder): an empty DATA section, a write cut off mid-entity, a file cut at an
//! entity boundary and closed, one `ADVANCED_FACE` deleted, a closed edge's circle replaced by
//! a hyperbola (which the kernel does not model), and, read but reported, an open edge's line
//! replaced by a hyperbola.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn quiddity(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quiddity"))
        .args(args)
        .output()
        .expect("quiddity runs")
}

fn native_pmi(path: &Path) -> haecceity::pmi::PmiRead {
    let raw = std::fs::read(path).unwrap();
    let bytes = if path.extension().is_some_and(|e| e == "gz") {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(raw.as_slice()),
            &mut bytes,
        )
        .unwrap();
        bytes
    } else {
        raw
    };
    let doc = haecceity::p21::Document::parse(bytes.clone()).unwrap();
    let parts = haecceity::step::read_part_definitions(&bytes).unwrap();
    haecceity::pmi::read(&doc, &parts).unwrap()
}

fn broken(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/broken")
        .join(name)
}

/// Runs `quiddity <file>` and returns its stderr, asserting it failed with nothing on stdout.
fn refused(name: &str) -> String {
    let out = quiddity(&[broken(name).to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(1), "{name}: {stderr}");
    assert!(out.stdout.is_empty(), "{name} printed a result");
    stderr
}

#[test]
fn help_prints_usage_and_succeeds() {
    for flag in ["-h", "--help"] {
        let out = quiddity(&[flag]);
        assert!(out.status.success(), "{flag}");
        let usage = String::from_utf8_lossy(&out.stdout);
        // `[OPTIONS]`: `--integration-budget N` (#307 item 3).
        assert!(
            usage.contains("Usage: quiddity [OPTIONS] [FILE.STEP]"),
            "{usage}"
        );
        for command in [
            "correspond",
            "evidence",
            "fingerprints",
            "capabilities",
            "serve",
            "parts",
            "pmi",
            "brep",
            "validate",
            "completions",
        ] {
            assert!(
                usage.contains(&format!("\n  {command} ")),
                "{flag}: {usage}"
            );
        }
        assert!(out.stderr.is_empty());
    }
    // Each command's own help names its arguments.
    for (command, expected) in [
        (
            &["correspond"][..],
            &["Usage: quiddity correspond [OPTIONS] <OLD.JSON|OLD.STEP> <NEW.JSON|NEW.STEP>"][..],
        ),
        (&["parts"], &["Usage: quiddity parts <FILE.STEP>"]),
        (
            &["evidence"],
            &["Usage: quiddity evidence [OPTIONS] <FILE.STEP>", "--framed"],
        ),
        (
            &["pmi", "read"],
            &[
                "Usage: quiddity pmi read [OPTIONS] <FILE.STEP>",
                "--part <N>",
            ],
        ),
        (
            &["pmi", "check"],
            &["Usage: quiddity pmi check <FILE.STEP> <PMI.JSON>"],
        ),
        (
            &["pmi", "write"],
            &[
                "Usage: quiddity pmi write [OPTIONS] --output <OUT.STEP> <FILE.STEP> <PMI.JSON>",
                "--mode <add|replace|remove>",
                "--presentation <refuse|remove>",
            ],
        ),
    ] {
        for flag in ["-h", "--help"] {
            let out = quiddity(&[command, &[flag]].concat());
            assert_eq!(out.status.code(), Some(0), "{command:?} {flag}");
            assert!(out.stderr.is_empty(), "{command:?} {flag}");
            let help = String::from_utf8_lossy(&out.stdout);
            for text in expected {
                assert!(help.contains(text), "{command:?} {flag}: {help}");
            }
        }
    }
    let write = quiddity(&["pmi", "write", "--help"]);
    assert_eq!(
        String::from_utf8_lossy(&write.stdout).contains("--source-presentation <FILE>"),
        cfg!(feature = "json-import")
    );
}

/// `completions` prints a script naming the program and its commands for each shell; `--version`
/// the version.
#[test]
fn completions_and_version_are_printed() {
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let out = quiddity(&["completions", shell]);
        assert_eq!(out.status.code(), Some(0), "{shell}");
        assert!(out.stderr.is_empty(), "{shell}");
        let script = String::from_utf8_lossy(&out.stdout);
        for word in ["quiddity", "correspond", "brep", "presentation"] {
            assert!(script.contains(word), "{shell}: {word}");
        }
    }
    let out = quiddity(&["completions", "tcsh"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid value 'tcsh'"));
    let out = quiddity(&["--version"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("quiddity {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn the_usage_lists_serve() {
    let out = quiddity(&["--help"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("quiddity serve"));
}

#[test]
fn serve_on_an_empty_input_succeeds_silently() {
    let out = Command::new(env!("CARGO_BIN_EXE_quiddity"))
        .arg("serve")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("quiddity runs");
    assert!(out.status.success());
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}

#[test]
fn bad_arguments_print_usage_and_fail() {
    let step = broken("../rejected_cylinder.step");
    let step = step.to_str().unwrap();
    for args in [
        &[][..],
        &["parts"],
        &["parts", step, "extra"],
        &["pmi"],
        &["pmi", step],
        &["pmi", "read"],
        &["pmi", "write", step],
        &["pmi", "read", step, "--part"],
        &["pmi", "read", step, "--part", "-1"],
        &["pmi", "read", step, "--parts", "0"],
        &["pmi", "check", step],
        &["pmi", "write", step, "pmi.json"],
        &["pmi", "write", step, "-o", "out.step"],
        &["pmi", "write", step, "pmi.json", "-o"],
        &["pmi", "write", step, "pmi.json", "extra", "-o", "out.step"],
        &[
            "pmi", "write", step, "pmi.json", "-o", "a.step", "-o", "b.step",
        ],
        &[
            "pmi", "write", step, "pmi.json", "-o", "out.step", "--mode", "merge",
        ],
        &["pmi", "write", step, "pmi.json", "-o", "out.step", "--mode"],
        &[
            "pmi",
            "write",
            step,
            "pmi.json",
            "-o",
            "out.step",
            "--presentation",
            "keep",
        ],
        &[
            "pmi",
            "write",
            step,
            "pmi.json",
            "-o",
            "out.step",
            "--presentation",
            "remove",
        ],
        &[
            "pmi", "write", step, "pmi.json", "-o", "out.step", "--force",
        ],
        &["correspond"],
    ] {
        let out = quiddity(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        // clap's usage, or (a flag missing its value) its pointer to `--help`.
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("Usage: quiddity") || err.contains("For more information, try '--help'"),
            "{args:?}: {err}"
        );
    }
    for k in ["0", "-0.1", "1.1", "NaN", "inf"] {
        let out = quiddity(&[step, "--k-factor", k]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{stderr}");
        assert!(out.stdout.is_empty());
        assert!(
            stderr.contains("k_factor must be finite and in (0, 1]"),
            "{stderr}"
        );
    }
}

#[test]
fn parts_and_pmi_read_refuse_a_broken_file() {
    for name in ["truncated.step", "deleted_face.step"] {
        let path = broken(name);
        let path = path.to_str().unwrap();
        for args in [&["parts", path][..], &["pmi", "read", path]] {
            let out = quiddity(args);
            assert_eq!(out.status.code(), Some(1), "{args:?}");
            assert!(out.stdout.is_empty(), "{args:?}");
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(err.starts_with("quiddity: "), "{args:?}: {err}");
        }
    }
    let missing = broken("no_such_file.step");
    let out = quiddity(&["pmi", "read", missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn a_sound_file_is_recognised() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rejected_cylinder.step");
    let out = quiddity(&[path.to_str().unwrap()]);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(json.get("fingerprints").is_some());
    let document = &json["document"];
    assert_eq!(
        document["schema_version"],
        quiddity::recognition::SCHEMA_VERSION
    );
    assert!(document["records"].is_array());
    // Recognised in its own frame, reported in the file's coordinates.
    assert_eq!(document["coordinate_space"], "file");
    assert_eq!(document["frame"]["status"], "inferred");
}

#[test]
fn custom_k_factor_sets_the_flat_patterns_bend_allowance() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sheet-metal/coaxial-flanges.step.gz");
    let path = path.to_str().unwrap();
    for (k, args) in [(0.5, vec![path]), (0.45, vec![path, "--k-factor", "0.45"])] {
        let out = quiddity(&args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let sheet = &json["sheet_metal_bodies"][0];
        assert_eq!(sheet["flat_pattern"]["k_factor"], k);
        let thickness = sheet["thickness"].as_f64().unwrap();
        let bends = sheet["bends"].as_array().unwrap();
        assert_eq!(bends.len(), 4);
        for bend in bends {
            let angle = bend["angle_degrees"].as_f64().unwrap().to_radians();
            let radius = bend["inner_radius"].as_f64().unwrap();
            let expected = angle * (radius + k * thickness);
            let allowance = bend["bend_allowance"].as_f64().unwrap();
            assert!(
                (allowance - expected).abs() < 1e-9,
                "{allowance} vs {expected}"
            );
        }
        let record = json["document"]["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|record| record["family"] == "sheet_metal_bodies")
            .unwrap();
        assert_eq!(record["parameters"]["flat_pattern"]["k_factor"], k);
    }
}

/// A part with no plane or cylinder has no frame: it is recognised as placed in the file, and
/// says so on stderr and in the document.
#[test]
fn a_part_without_a_frame_is_recognised_as_placed_with_a_warning() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parts/frames/sphere.step");
    let out = quiddity(&[path.to_str().unwrap()]);
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("warning: no part frame (no-analytic-direction); recognised as placed"),
        "{stderr}"
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        json["document"]["frame"],
        serde_json::json!({"status": "refused", "reason": "no-analytic-direction"})
    );
}

#[test]
fn the_document_lists_each_feature_with_its_record_type_and_faces() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/filleted_plate_with_holes.step");
    let out = quiddity(&[path.to_str().unwrap()]);
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let records: Vec<(&str, &str, &serde_json::Value)> = json["document"]["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap(),
                r["record_type"].as_str().unwrap(),
                &r["faces"],
            )
        })
        .collect();
    let faces = |v: &[usize]| serde_json::json!(v);
    // Records are in the part's frame's order (its x is the file's z, its y the file's -y and
    // its z the file's x; #503: the orthogonal gauge's signs come from the part's faces), which
    // does not depend on where the part is placed.
    assert_eq!(
        records,
        [
            ("fillets/0", "Fillet", &faces(&[3])),
            ("fillets/1", "Fillet", &faces(&[8])),
            ("fillets/2", "Fillet", &faces(&[2])),
            ("fillets/3", "Fillet", &faces(&[7])),
            ("holes/0", "HoleRecord", &faces(&[10])),
            ("holes/1", "HoleRecord", &faces(&[11])),
            ("holes/2", "HoleRecord", &faces(&[12])),
            ("hole_patterns/0", "LinearArray", &faces(&[10, 11, 12])),
            // Fillet chains are physical-face views; the equal-radius group collects all four.
            ("fillet_chains/0", "FilletChain", &faces(&[2])),
            ("fillet_chains/1", "FilletChain", &faces(&[3])),
            ("fillet_chains/2", "FilletChain", &faces(&[7])),
            ("fillet_chains/3", "FilletChain", &faces(&[8])),
            ("fillet_groups/0", "FilletGroup", &faces(&[2, 3, 7, 8])),
            // recognise_blends finds the fillets' faces too (4 blends), and
            // reconciliation rejects each as a chain every face of which is a fillet's
            // (`blend.chain_superseded_by_fillet`).
        ]
    );
    // The existing keys are kept: the records at the top level, the fingerprints beside them.
    assert_eq!(
        json["fillets"][0],
        json["document"]["records"][0]["parameters"]
    );
    assert!(json["fingerprints"]["features"].is_array());
}

#[test]
fn a_header_only_step_is_refused() {
    let err = refused("header_only.step");
    assert!(err.contains("STEP parse error"), "{err}");
}

#[test]
fn an_empty_data_section_is_refused() {
    let err = refused("empty_data.step");
    assert!(err.contains("no solid or shell"), "{err}");
}

#[test]
fn a_file_cut_off_mid_entity_is_refused() {
    let err = refused("truncated.step");
    assert!(err.contains("parse error"), "{err}");
}

#[test]
fn a_file_cut_at_an_entity_and_closed_is_refused() {
    let err = refused("truncated_closed.step");
    assert!(
        err.contains("#105 is referenced but not in the file"),
        "{err}"
    );
    assert!(
        err.contains("#109 is referenced but not in the file"),
        "{err}"
    );
}

#[test]
fn a_deleted_face_is_refused() {
    let err = refused("deleted_face.step");
    assert!(
        err.contains("#109 is referenced but not in the file"),
        "{err}"
    );
}

#[test]
fn an_unresolvable_closed_edge_curve_is_refused() {
    let err = refused("unresolved_closed_curve.step");
    assert!(err.contains("closed edge's curve (Hyperbola"), "{err}");
}

#[test]
fn an_unresolved_open_edge_curve_is_reported() {
    let out = quiddity(&[broken("unresolved_open_curve.step").to_str().unwrap()]);
    assert!(out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("geometry did not resolve (faces [], edges [1])"),
        "{err}"
    );
}

#[test]
fn brep_writes_the_part_and_reports() {
    let usage = String::from_utf8_lossy(&quiddity(&["brep", "--help"]).stdout).into_owned();
    for text in [
        "Usage: quiddity brep [OPTIONS] --output <OUT.STEP> <FILE.STEP>",
        "-o, --output <OUT.STEP>",
        "--pmi <PMI.JSON>",
    ] {
        assert!(usage.contains(text), "{usage}");
    }
    let dir = std::env::temp_dir().join(format!("quiddity-cli-brep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden_simple_through_hole.step");
    let out_path = dir.join("hole.step");
    let out = quiddity(&[
        "brep",
        input.to_str().unwrap(),
        "-o",
        out_path.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let before = quiddity::read_step_file(&input).unwrap();
    let after = quiddity::read_step_file(&out_path).unwrap();
    assert_eq!(report["faces"], before.faces.len());
    assert_eq!(after.faces.len(), before.faces.len());
    assert_eq!(after.edges.len(), before.edges.len());
    assert_eq!(report["face_order_preserved"], true);
    assert!(report.get("solid_inertias").is_none());
    assert!(report.get("solid_inertia_volumes").is_none());

    // Its edges stop short of their vertices, so the shell is a little open, and the volumes
    // about its two reference points differ.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let inertia_report = |input: &Path| -> serde_json::Value {
        let out = quiddity(&[
            "brep",
            input.to_str().unwrap(),
            "--inertia",
            "-o",
            out_path.to_str().unwrap(),
        ]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let gappy = fixtures.join("quarter_cylinder_short_edges.step");
    let report = inertia_report(&gappy);
    let gappy = quiddity::read_step_file(&gappy).unwrap();
    let mass = gappy.solid_mass(0).unwrap().0;
    let inertia = gappy.solid_inertia(0).unwrap();
    assert!((mass - inertia.volume).abs() > 1e-8);
    assert_eq!(report["solid_volumes"], serde_json::json!([mass]));
    assert_eq!(
        report["solid_inertia_volumes"],
        serde_json::json!([inertia.volume])
    );
    assert_eq!(
        report["solid_inertias"],
        serde_json::json!([inertia.tensor])
    );

    // The first file leaves out its block's whole 30 x 40 base, the second a slot's back wall:
    // missing faces, not gaps.
    for open in [
        "parts/cd34a5e4c9ce13b2.step.gz",
        "slot_without_back_wall.step",
    ] {
        let report = inertia_report(&fixtures.join(open));
        for key in ["solid_volumes", "solid_inertia_volumes", "solid_inertias"] {
            assert_eq!(report[key], serde_json::json!([null]), "{open} {key}");
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn brep_carries_the_parts_pmi_and_names_what_it_does_not() {
    let dir = std::env::temp_dir().join(format!("quiddity-cli-brep-pmi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ap242");
    // All CTC-01 requirements are carried, including its four dimensions without a value.
    let input = fixtures.join("nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let out_path = dir.join("ctc01.step");
    let out = quiddity(&[
        "brep",
        input.to_str().unwrap(),
        "-o",
        out_path.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        report["pmi"]["carried_items"].as_u64().unwrap() > 40,
        "{report}"
    );
    let refused = report["pmi"]["refused"].as_array().unwrap();
    assert!(refused.is_empty(), "{report}");
    let read = quiddity(&["pmi", "read", out_path.to_str().unwrap()]);
    assert!(read.status.success());
    let after: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
    let dimensions = after["parts"][0]["pmi"]["dimensions"].as_array().unwrap();
    assert_eq!(dimensions.len(), 12);
    assert_eq!(
        dimensions
            .iter()
            .filter(|d| d.get("nominal").is_none())
            .count(),
        4
    );
    let expected = native_pmi(&input);
    let actual = native_pmi(&out_path);
    let differences = haecceity::pmi::write::differences(
        &haecceity::pmi::write::standard_form(&expected.parts[0]),
        &actual.parts[0],
    );
    assert!(differences.is_empty(), "{differences:?}");
    // Several parts: their PMI is listed as not carried.
    let input = fixtures.join("write/editor_assembly_pin_alone.step.gz");
    let out_path = dir.join("assembly.step");
    let out = quiddity(&[
        "brep",
        input.to_str().unwrap(),
        "-o",
        out_path.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        !report["pmi"]["parts_not_carried"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{report}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn brep_writes_the_pmi_document_given_in_place_of_the_files() {
    let dir = std::env::temp_dir().join(format!("quiddity-cli-brep-doc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ap242");
    let input = fixtures.join("nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let input = input.to_str().unwrap();
    let tolerances = |path: &str| -> usize {
        let read = quiddity(&["pmi", "read", path]);
        assert!(
            read.status.success(),
            "{}",
            String::from_utf8_lossy(&read.stderr)
        );
        let doc: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
        doc["parts"][0]["pmi"]["tolerances"]
            .as_array()
            .map_or(0, Vec::len)
    };
    // Edit the file's PMI as JSON: keep two of its six tolerances.
    let read = quiddity(&["pmi", "read", input]);
    let mut doc: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
    assert_eq!(tolerances(input), 6);
    doc["parts"][0]["pmi"]["tolerances"]
        .as_array_mut()
        .unwrap()
        .truncate(2);
    let edited = dir.join("edited.json");
    std::fs::write(&edited, doc.to_string()).unwrap();
    let out_path = dir.join("ctc01.step");
    let out = quiddity(&[
        "brep",
        input,
        "-o",
        out_path.to_str().unwrap(),
        "--pmi",
        edited.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        report["pmi"]["carried_items"].as_u64().unwrap() > 0,
        "{report}"
    );
    assert_eq!(tolerances(out_path.to_str().unwrap()), 2);
    // A document bound to another file is refused, and nothing is written.
    let other = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden_simple_through_hole.step");
    let refused_path = dir.join("refused.step");
    let out = quiddity(&[
        "brep",
        other.to_str().unwrap(),
        "-o",
        refused_path.to_str().unwrap(),
        "--pmi",
        edited.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("not the file's sha256"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!refused_path.exists());
    // Usage errors.
    assert_eq!(quiddity(&["brep", input]).status.code(), Some(2));
    assert_eq!(
        quiddity(&["brep", input, "-o", "x.step", "--pmi"])
            .status
            .code(),
        Some(2)
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// Genuine schema-5/v3 captures from v0.1.1 (a27b706): default golden recognition
/// and caller-space 10252 recognition. Since fingerprint/4 they are refused with a
/// re-fingerprint instruction instead of being migrated.
#[test]
fn v011_fingerprint3_captures_are_refused() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let bytes = include_bytes!("fixtures/recognition011_oriented.json.gz");
    let capture: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(&bytes[..])).unwrap();
    assert_eq!(capture["source_tag"], "v0.1.1");
    assert_eq!(
        capture["source_commit"],
        "a27b7064a65358563f0168e97cb50d558397ece7"
    );
    let captured_oriented = capture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            assert_eq!(
                case["document"]["schema_version"],
                "quiddity-rust/recognition/5"
            );
            assert_eq!(case["document"]["package"]["version"], "0.1.1");
            assert_eq!(
                case["fingerprints"]["fingerprint_version"],
                "quiddity-rust/fingerprint/3"
            );
            case["fingerprints"]["features"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|f| f["family"].as_str().unwrap().starts_with("oriented_"))
                .count()
        })
        .sum::<usize>();
    assert_eq!(
        captured_oriented, 5,
        "three slots, one pattern, one chamfer"
    );
    // fingerprint/4 (#254): stored /3 fingerprints are refused, not migrated; the caller
    // re-fingerprints the part from its geometry. The fixture case needs no corpus.
    let temporary = std::env::temp_dir().join(format!("quiddity-v011-{}", std::process::id()));
    std::fs::create_dir_all(&temporary).unwrap();
    let mut refused = 0;
    for case in capture["cases"].as_array().unwrap() {
        if case["kind"] != "fixture" {
            continue;
        }
        let step = root
            .join("tests/fixtures")
            .join(case["path"].as_str().unwrap());
        let old = temporary.join("v011.json");
        std::fs::write(&old, serde_json::to_vec(case).unwrap()).unwrap();
        let output = quiddity(&["correspond", old.to_str().unwrap(), step.to_str().unwrap()]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(
            stderr.contains("\"quiddity-rust/fingerprint/3\"")
                && stderr.contains("re-fingerprint the part from its geometry"),
            "{stderr}"
        );
        refused += 1;
    }
    assert!(refused > 0, "the capture has a fixture case");
    std::fs::remove_dir_all(temporary).unwrap();
}

#[cfg(not(feature = "json-import"))]
#[test]
fn source_presentation_flag_requires_json_import() {
    let out = quiddity(&[
        "pmi",
        "write",
        "geometry.step",
        "pmi.json",
        "-o",
        "out.step",
        "--source-presentation",
        "source.json",
    ]);
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("unexpected argument") && error.contains("--source-presentation"));
}

#[test]
fn brep_carries_portable_derived_units_from_nist() {
    let dir = std::env::temp_dir().join(format!("quiddity-cli-brep-units-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ap242/nist");
    for model in ["07", "10"] {
        let input = fixtures.join(format!("nist_ftc_{model}_asme1_ap242-e2.stp.gz"));
        let output = dir.join(format!("ftc{model}.step"));
        let result = quiddity(&[
            "brep",
            input.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ]);
        assert!(
            result.status.success(),
            "FTC-{model}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(
            report["pmi"]["refused"].as_array().unwrap().is_empty(),
            "{report}"
        );
        let before = native_pmi(&input);
        let after = native_pmi(&output);
        assert!(
            before
                .findings
                .iter()
                .all(|f| f.kind != haecceity::pmi::FindingKind::Unitless),
            "{:?}",
            before.findings
        );
        let units = |read: &haecceity::pmi::PmiRead| {
            let mut units: Vec<_> = read
                .parts
                .iter()
                .flat_map(|p| &p.attributes)
                .flat_map(|a| &a.items)
                .filter_map(|(_, value)| match value {
                    haecceity::pmi::AttributeValue::OtherMeasure { measure, unit, .. } => {
                        Some((measure.clone(), unit.clone()))
                    }
                    _ => None,
                })
                .collect();
            units.sort();
            units
        };
        let expected = units(&before);
        assert_eq!(expected.len(), 13);
        assert_eq!(
            expected
                .iter()
                .filter(|(_, unit)| unit.starts_with("step-unit:"))
                .count(),
            12
        );
        assert_eq!(units(&after), expected, "FTC-{model}");
        // Freshly emitted unit graphs can share equal named units at different ids.
        // A subsequent native replacement must reuse equal content without ambiguity.
        let bytes = std::fs::read(&output).unwrap();
        let doc = haecceity::p21::Document::parse(bytes.clone()).unwrap();
        let parts = haecceity::step::read_part_definitions(&bytes).unwrap();
        let requested: Vec<_> = after
            .parts
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, p)| (haecceity::pmi::PartId(i), p))
            .collect();
        let (edit, _) = haecceity::pmi::write(
            &doc,
            &parts,
            &requested,
            haecceity::pmi::Mode::Replace,
            haecceity::pmi::write::PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        let written = doc.apply(&edit).unwrap().bytes;
        let defs = haecceity::step::read_part_definitions(&written).unwrap();
        let doc = haecceity::p21::Document::parse(written).unwrap();
        let again = haecceity::pmi::read(&doc, &defs).unwrap();
        assert_eq!(units(&again), expected, "FTC-{model}: second write");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn validate_reports_schema_and_rule_violations() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ap242");
    let run = |path: PathBuf| {
        let out = quiddity(&["validate", path.to_str().unwrap()]);
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        (
            out.status.code(),
            report,
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    // A gzipped edition 4 file: no violation.
    let (code, report, stderr) = run(fixtures.join("presentation-placement/plate.step.gz"));
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(report["valid"], true);
    assert_eq!(report["violations"], serde_json::json!([]));
    assert_eq!(
        report["checked_against"],
        "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 7 1 4 }"
    );
    // An edition 1 file is held only to the rules edition 1 declares: no
    // item_identified_representation_usage UR1, which edition 1 does not have.
    let (_, report, _) = run(fixtures.join("nist/nist_ctc_01_asme1_ap242-e1.stp.gz"));
    assert_eq!(report["note"], serde_json::Value::Null);
    assert!(
        report["violations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["kind"] != "rule")
    );
    // The rules fixture: a schema violation (with its attribute) and the rules' violations,
    // ordered by instance, with the JSON still on stdout.
    let (code, report, stderr) = run(fixtures.join("rules/invalid.stp"));
    assert_eq!(code, Some(1));
    assert!(stderr.contains("violations"), "{stderr}");
    assert_eq!(report["valid"], false);
    let violations = report["violations"].as_array().unwrap();
    let ids: Vec<u64> = violations
        .iter()
        .map(|v| v["id"].as_u64().unwrap())
        .collect();
    assert!(ids.is_sorted());
    assert!(violations.contains(&serde_json::json!({
        "id": 830,
        "entity": "perpendicularity_tolerance",
        "kind": "reference",
        "attribute": "geometric_tolerance_with_datum_reference.datum_system",
        "rule": null,
        "detail": "[1]: #701 is datum_reference_compartment, not an entity type of SELECT \
                   datum_system_or_reference",
    })));
    assert!(violations.iter().any(|v| v["id"] == 300
        && v["kind"] == "rule"
        && v["rule"] == "thread.WR1"
        && v["attribute"].is_null()));
}

#[test]
fn brep_says_why_a_solid_has_no_volume() {
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/unmeasured_face_closed.step"
    );
    let path = std::env::temp_dir().join(format!("quiddity-why-{}.step", std::process::id()));
    let out = quiddity(&["brep", input, "-o", path.to_str().unwrap()]);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(out.status.code(), Some(0));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["solid_volumes"], serde_json::json!([null]));
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        said,
        "quiddity: solid 0 has no volume: face 7 can't be measured\n"
    );
}
