//! One part of an assembly in the caller's frame: `--part`, serve's `part` and the wheel's `part=`
//! read the distinct part as Specify does (`haecceity::step::read_part`), so face indices and
//! coordinates agree with it, and `7` and `p7` name the same part.

use std::io::Read;
use std::path::Path;
use std::process::Command;

use quiddity::kernel::step::{read_part, read_part_definitions};
use quiddity::serve::respond;
use serde_json::{Value, json};

const ASSEMBLY: &str = "tests/fixtures/ap242/specify/assembly_plate_pin.step.gz";

fn path() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ASSEMBLY)
        .to_str()
        .unwrap()
        .to_owned()
}

fn step_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path()).unwrap())
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_quiddity"))
        .args(args)
        .output()
        .unwrap()
}

fn cli_json(args: &[&str]) -> Value {
    let out = cli(args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn ask(request: Value) -> Value {
    serde_json::from_str(&respond(&request.to_string()).unwrap()).unwrap()
}

#[test]
fn a_part_is_read_as_specify_reads_it_by_every_surface() {
    let bytes = step_bytes();
    let definitions = read_part_definitions(&bytes).unwrap();
    assert!(definitions.len() > 1, "the fixture is an assembly");
    let path = path();
    for (n, definition) in definitions.iter().enumerate() {
        let part = read_part(&bytes, definition).unwrap();
        let n_text = n.to_string();
        let p_text = format!("p{n}");

        // The numbering: the evidence's face sources are the part's faces in `read_part` order.
        let evidence = cli_json(&["evidence", &path, "--part", &n_text]);
        let entities: Vec<u64> = evidence["face_sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["entity"].as_u64().unwrap())
            .collect();
        assert_eq!(entities, definition.faces, "part {n}");
        assert_eq!(entities.len(), part.faces.len());
        // The frame: the evidence is the one `read_part`'s part gives, unframed and framed.
        for framed in [false, true] {
            let expected: Value = serde_json::from_str(
                quiddity::file_api::evidence_with(&part, framed, &Default::default())
                    .unwrap()
                    .trim_end(),
            )
            .unwrap();
            let mut args = vec!["evidence", &path, "--part", &p_text];
            if framed {
                args.push("--framed");
            }
            assert_eq!(cli_json(&args), expected, "part {n}, framed {framed}");
        }

        // `7` and `p7` agree, across the CLI and serve, for recognise and fingerprints.
        let recognised = cli_json(&[&path, "--part", &n_text]);
        assert_eq!(
            recognised["document"]["face_count"].as_u64().unwrap() as usize,
            part.faces.len()
        );
        assert_eq!(recognised, cli_json(&[&path, "--part", &p_text]));
        for part_value in [json!(n), json!(p_text), json!(n_text)] {
            let response =
                ask(json!({"id": 1, "op": "recognise", "step": path, "part": part_value}));
            assert_eq!(response["result"], recognised, "part {n} as {part_value}");
        }
        assert_eq!(
            cli_json(&["fingerprints", &path, "--part", &n_text]),
            recognised["fingerprints"]
        );
    }
}

#[test]
fn a_part_the_file_lacks_or_cannot_name_is_refused() {
    let path = path();
    let count = read_part_definitions(&step_bytes()).unwrap().len();
    let response = ask(json!({"id": 1, "op": "recognise", "step": path, "part": count}));
    assert_eq!(response["error"]["code"], "bad_request");
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no part"),
        "{response}"
    );
    for bad in [json!(-1), json!("seven"), json!(1.5), json!(true)] {
        let response = ask(json!({"id": 1, "op": "recognise", "step": path, "part": bad}));
        assert_eq!(response["error"]["code"], "bad_request", "{bad}");
    }
    assert_eq!(cli(&[&path, "--part", "seven"]).status.code(), Some(2));
    assert_eq!(
        cli(&[&path, "--part", &count.to_string()]).status.code(),
        Some(1)
    );
    assert_eq!(cli(&["capabilities", "--part", "0"]).status.code(), Some(2));
}

#[test]
fn correspond_takes_one_part_for_both_or_one_for_each() {
    let path = path();
    let same = cli_json(&["correspond", &path, &path, "--part", "p1"]);
    assert_eq!(same["verdict"], "unchanged");
    assert_eq!(
        same,
        cli_json(&[
            "correspond",
            &path,
            &path,
            "--old-part",
            "1",
            "--new-part",
            "p1"
        ])
    );
    let request = |extra: Value| {
        let mut request = json!({"id": 1, "op": "correspond", "old": path, "new": path});
        request
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        ask(request)
    };
    assert_eq!(request(json!({"part": 1}))["result"], same);
    assert_eq!(
        request(json!({"old_part": "p1", "new_part": 1}))["result"],
        same
    );
    // Both at once is ambiguous; a part for a JSON revision has nothing to read.
    assert_eq!(
        request(json!({"part": 1, "old_part": 1}))["error"]["code"],
        "bad_request"
    );
    let fingerprints = cli_json(&["fingerprints", &path, "--part", "1"]);
    let response =
        ask(json!({"id": 1, "op": "correspond", "old": fingerprints, "new": path, "old_part": 1}));
    assert_eq!(response["error"]["code"], "bad_request");
    let response =
        ask(json!({"id": 1, "op": "correspond", "old": fingerprints, "new": path, "new_part": 1}));
    assert_eq!(response["result"]["verdict"], "unchanged");
    assert_eq!(
        cli(&["correspond", &path, &path, "--part", "1", "--old-part", "1"])
            .status
            .code(),
        Some(2)
    );
}
