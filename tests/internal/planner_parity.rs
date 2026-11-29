//! The dimensioning planner's output, `Input::from_recognition` then `plan`, for every part
//! Specify's planner tests read: its own test parts (copied from specify-core
//! `tests/fixtures`, into `tests/fixtures/specify`; assembly and spindle-sample at 9963b6df) and its corpus selection (specify-core
//! `tests/common/corpus.rs` `SUBSET`). Ports of Specify's planner rules into `plan` are checked
//! against this record: an intended difference is reviewed in the decompressed diff and
//! re-recorded, as every Rust snapshot is.

use super::common;

use quiddity::dimensioning::{Input, Policy, plan};
use serde_json::{Value, json};

/// Specify's own test parts.
const SPECIFY: &[&str] = &[
    "GRM-02_shaft.step.gz",
    "assembly.step.gz",
    "general_locations_plate.step.gz",
    "nist_ctc_05_asme1_ap242.stp.gz",
    "pin.step.gz",
    "plate.step.gz",
    "spindle-sample.step.gz",
];

/// specify-core `tests/common/corpus.rs` `SUBSET` (7269279b), as corpus paths without extension.
const SUBSET: &[&str] = &[
    "cadgenbench/flanged_spool_132",
    "cadgenbench/threaded_connector_109",
    "cadgenbench_inputs/cgb202",
    "cadgenbench_inputs/cgb203",
    "cadgenbench_inputs/cgb217",
    "cadgenbench_inputs/cgb241",
    "cadgenbench_inputs/cgb243",
    "gramel/GRM-03_thumbwheel_drive_screw",
    "gramel/GRM-05_depth_lock_bolt",
    "gramel/string_post",
    "inventory_refusal/13975",
    "mfcadpp/1000",
    "mfcadpp/10033",
    "mfcadpp/1004",
    "mfcadpp/10047",
    "mfcadpp/1007",
    "mfcadpp/10092",
    "mfcadpp/10103",
    "mfcadpp/10127",
    "mfcadpp/10156",
    "mfcadpp/10163",
    "mfcadpp/10224",
    "mfcadpp/10252",
    "mfcadpp_holdout/118",
    "mfcadpp_holdout/18016",
    "mfcadpp_holdout/275",
    "mfcadpp_holdout/363",
    "mfcadpp_holdout/408",
    "mfcadpp_holdout/467",
    "nist/nist_ctc_01_asme1_rd",
    "nist/nist_ctc_02_asme1_rc",
    "nist/nist_ctc_03_asme1_rc",
    "nist/nist_ctc_04_asme1_rd",
    "nist/nist_ctc_05_asme1_rd",
    "nist/nist_ftc_06_asme1_rd",
    "nist/nist_ftc_07_asme1_rd",
    "nist/nist_ftc_08_asme1_rc",
    "nist/nist_ftc_09_asme1_rd",
    "nist/nist_ftc_10_asme1_rb",
    "ttt_inputs/sm-hanger",
];

/// The one corpus file a selection names (any STEP extension, compressed or not).
fn corpus_file(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let (folder, stem) = name.rsplit_once('/').unwrap();
    let found: Vec<_> = std::fs::read_dir(dir.join(folder))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let file = p.file_name().unwrap().to_str().unwrap();
            let file = file.strip_suffix(".gz").unwrap_or(file);
            std::path::Path::new(file)
                .file_stem()
                .and_then(|s| s.to_str())
                == Some(stem)
        })
        .collect();
    assert_eq!(found.len(), 1, "{name}: {found:?}");
    found.into_iter().next().unwrap()
}

/// The planner's requirements and conveyed items, or the reason it plans nothing.
fn planned(path: &std::path::Path) -> Value {
    let part = quiddity::read_step_file(path).unwrap();
    match Input::from_recognition(&part, vec![], Policy::default()) {
        Ok(input) => {
            let (required, conveyed) = plan(&input);
            json!({"required": required, "conveyed": conveyed})
        }
        Err(reason) => json!({"refused": reason}),
    }
}

#[test]
fn rust_snapshot_planner_parity() {
    let Some(dir) = common::corpus_dir() else {
        eprintln!("skipped: no corpus (set QUIDDITY_CORPUS)");
        return;
    };
    let mut paths: Vec<(String, std::path::PathBuf)> = SPECIFY
        .iter()
        .map(|f| {
            (
                format!("specify/{f}"),
                common::fixtures().join("specify").join(f),
            )
        })
        .collect();
    paths.extend(
        SUBSET
            .iter()
            .map(|name| (format!("corpus/{name}"), corpus_file(&dir, name))),
    );
    let plans = common::parallel::map(&paths, |(_, path)| planned(path));
    let record: serde_json::Map<String, Value> = paths
        .iter()
        .map(|(name, _)| name.clone())
        .zip(plans)
        .collect();
    common::snapshot::check(
        &common::fixtures(),
        "planner_parity",
        &Value::Object(record),
    );
}
