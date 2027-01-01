//! `quiddity serve`: recognition, correspondence, PMI reading and validation over JSON lines, one request per line on
//! the input and one response per line on the output, in order.
//!
//! Requests (every field required unless marked optional, no others):
//!
//! - `{"id": ID, "op": "recognise", "step": PATH, "integration_budget": N, "k_factor": K}`
//!   → `{"id": ID, "result": R}`. Both options can be omitted or set to `null`.
//!   A numeric K must be finite and in (0, 1]. The default is 0.5. The value is reported in each
//!   `flat_pattern.k_factor`. An invalid K-factor returns `bad_request`. `R` is the JSON
//!   `quiddity <file.step>` writes ([`RecognitionOutput`]): each family's records, their
//!   `fingerprints` and the versioned recognition `document`. The part is recognised in its own
//!   frame and the records reported in the file's coordinates
//!   ([`correspondence::recognise`]); the document gives the frame as provenance only.
//! - `{"id": ID, "op": "correspond", "old": REV, "new": REV}` → `{"id": ID, "result": C}`, `C`
//!   the correspondence `quiddity correspond` writes. A revision is a path, to a STEP file
//!   (recognised at K = 0.5) or to a JSON file `quiddity <file.step>` wrote, or a recognise
//!   `result` (or bare fingerprints) inline.
//!
//! - `{"id": ID, "op": "pmi_read", "step": PATH, "part": N}` → `{"id": ID, "result": D}`, `D`
//!   the PMI document `quiddity pmi read` writes (`part` optional: every part when omitted).
//! - `{"id": ID, "op": "validate", "step": PATH}` → `{"id": ID, "result": V}`, `V` the report
//!   `quiddity validate` writes; its violations are a result, not a failure.
//!
//! `recognise` and `correspond` take an optional `part`: one distinct part of an assembly,
//! numbered as `quiddity parts` and Specify number them, an integer or `"pN"`. It is then read
//! with `haecceity::step::read_part` (its own frame and face numbering) instead of the whole
//! placed file. `correspond` takes `part` (both revisions) or `old_part` and `new_part`, not
//! both; a part for a revision that is JSON, not STEP, or one the file lacks, is `bad_request`.
//!
//! `ID` is a string or an integer, echoed as given. Paths are relative to the server's working
//! directory. A success carries `"warnings"` (after `result`) when a STEP file's geometry did
//! not all resolve, or no frame could be inferred for it (it was then recognised as placed in
//! the file): the CLI's stderr warnings, which here have no stderr to go to.
//!
//! A failure is `{"id": ID, "error": {"code": CODE, "message": TEXT}}`, `ID` `null` when the
//! request has none to echo. Codes: `bad_json` (the line is not UTF-8 JSON), `bad_request`
//! (not an object, a repeated key, an `id` that is not a string or integer, a field of the wrong
//! type, an unknown field), `missing_field`, `unknown_op`, `unreadable` (a file cannot be
//! read), `broken_step` (the kernel refuses the STEP file: [`StepError`]'s parse, unsupported
//! and incomplete refusals), `broken_f3d` (Fusion conversion refused or the feature is disabled),
//! `bad_document` (a revision without valid fingerprints, or fingerprints `correspond` finds
//! malformed), `unreadable_version` (fingerprints of a format this quiddity does not read:
//! re-fingerprint the part from its geometry) and `internal` (a panic, caught per request; the server
//! keeps serving). Blank lines are skipped.
//!
//! Output is deterministic: the same request gives the same bytes.
//!
//! Correspondence here matches two whole recognitions (`docs/correspondence.md`) rather than
//! resolving opaque receipts issued from one evidence view against another; the correspondence
//! and recognition document are kept as the CLI writes them. Requests are strict: closed
//! request shapes, unknown fields refused, failures explicit.

use std::io::{self, BufRead, Write};
use std::panic::{self, AssertUnwindSafe};

use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::correspondence::{self, Fingerprints, Recognition, RecognitionOptions};
use crate::frames::RecordFrame;
use crate::kernel::brep::Part;
use crate::kernel::step::{
    IDENTITY, Placement, StepError, decode_step_file_bytes, read_part, read_part_definitions,
    read_pmi_part_definitions, read_step_placed_owned,
};
use crate::part_input;
use crate::recognition::{self, RecognitionDocument};

/// What `quiddity <file.step>` writes and `recognise` returns.
#[derive(Serialize)]
#[non_exhaustive]
pub struct RecognitionOutput {
    #[serde(flatten)]
    pub recognition: Recognition,
    pub document: RecognitionDocument,
}

impl RecognitionOutput {
    pub fn new(recognition: Recognition, document: RecognitionDocument) -> Self {
        Self {
            recognition,
            document,
        }
    }
}

/// A refused request: its error code and message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}

impl Failure {
    fn new(code: &'static str, message: impl Into<String>) -> Failure {
        Failure {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// A read failure as a refusal: the kernel's refusals of the STEP file are `broken_step`.
fn read_failure(path: &str, e: &(dyn std::error::Error + 'static)) -> Failure {
    let code = if e.is::<StepError>() {
        "broken_step"
    } else {
        "unreadable"
    };
    Failure::new(code, format!("{path}: {e}"))
}

/// Parse a part selector: the index of a distinct part as `quiddity parts` and Specify number
/// them, written `7` or `p7` (the manifest's product id for the same part).
pub fn parse_part(text: &str) -> Result<usize, String> {
    let digits = text.strip_prefix('p').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("a part is an index like 7 or p7, not {text:?}"));
    }
    digits
        .parse()
        .map_err(|_| format!("part {text:?} is out of range"))
}

/// The distinct part *part* of the STEP text *step*, read as Specify reads it: with
/// `haecceity::step::read_part`, in the part's own frame and its own face numbering. Refused
/// as `bad_request` when the file has no such part.
pub fn read_selected_part(path: &str, step: &[u8], part: usize) -> Result<Part, Failure> {
    let definitions = read_part_definitions(step).map_err(|e| read_failure(path, &e))?;
    let definition = definitions.get(part).ok_or_else(|| {
        Failure::new(
            "bad_request",
            format!(
                "{path}: the file has {} part(s) (0 to {}); there is no part {part}",
                definitions.len(),
                definitions.len().saturating_sub(1)
            ),
        )
    })?;
    read_part(step, definition).map_err(|e| read_failure(path, &e))
}

/// The part of the file *path*, whose bytes are *bytes*: the whole file as placed (`part`
/// `None`), or one distinct part as [`read_selected_part`] reads it.
pub fn load_part_bytes(path: &str, bytes: Vec<u8>, part: Option<usize>) -> Result<Part, Failure> {
    let step = if part_input::is_f3d(path) {
        part_input::fusion_step(&bytes)
            .map_err(|e| Failure::new("broken_f3d", format!("{path}: {e}")))?
    } else {
        decode_step_file_bytes(std::path::Path::new(path), bytes)
            .map_err(|e| read_failure(path, &e))?
    };
    match part {
        None => read_step_placed_owned(step, &IDENTITY).map_err(|e| read_failure(path, &e)),
        Some(n) => read_selected_part(path, &step, n),
    }
}

/// [`load_part_bytes`] of the file at *path*.
pub fn load_part_file(path: &str, part: Option<usize>) -> Result<Part, Failure> {
    let bytes = std::fs::read(path).map_err(|e| read_failure(path, &e))?;
    load_part_bytes(path, bytes, part)
}

/// The STEP text of the file at *path* (gunzipped, or converted from Fusion) and, for `.f3d`,
/// the Fusion archive a PMI document is bound to instead. A Fusion input's warning is added to
/// *warnings*.
fn step_text_file(
    path: &str,
    warnings: &mut Vec<String>,
) -> Result<(Vec<u8>, Option<Vec<u8>>), Failure> {
    let bytes = std::fs::read(path).map_err(|e| read_failure(path, &e))?;
    if part_input::is_f3d(path) {
        let step = part_input::fusion_step(&bytes)
            .map_err(|e| Failure::new("broken_f3d", format!("{path}: {e}")))?;
        warnings.push(part_input::fusion_warning(path));
        return Ok((step, Some(bytes)));
    }
    let step = decode_step_file_bytes(std::path::Path::new(path), bytes)
        .map_err(|e| read_failure(path, &e))?;
    Ok((step, None))
}

/// `pmi_read`: the document `quiddity pmi read` writes, for every part or only *part*.
fn pmi_read_file(
    path: &str,
    part: Option<usize>,
    warnings: &mut Vec<String>,
) -> Result<Value, Failure> {
    let (step, fusion) = step_text_file(path, warnings)?;
    let defs = read_pmi_part_definitions(&step).map_err(|e| read_failure(path, &e))?;
    if let Some(n) = part
        && n >= defs.len()
    {
        return Err(Failure::new(
            "bad_request",
            format!(
                "{path}: the file has {} part(s) (0 to {}); there is no part {n}",
                defs.len(),
                defs.len().saturating_sub(1)
            ),
        ));
    }
    let binding = crate::pmi_json::Binding::of(fusion.as_deref().unwrap_or(&step));
    crate::file_api::pmi_read(step, &defs, binding, part)
        .map_err(|e| Failure::new("broken_step", format!("{path}: {e}")))
}

/// What to tell of a part whose faces or edges the reader could not all resolve: whatever is read
/// from it can be wrong or missing beside them. One warning, however many there are: how many, the
/// first of them, and what names them all. ([`is_unread_geometry`] finds it among others.)
pub fn unread_geometry(path: &str, part: &Part) -> Option<String> {
    unread_line(path, part.unresolved_faces(), part.unresolved_edges())
}

fn unread_line(path: &str, faces: &[usize], edges: &[usize]) -> Option<String> {
    let where_all = if faces.len().max(edges.len()) > TOLD {
        "; `quiddity FILE.STEP` names them all"
    } else {
        ""
    };
    (!faces.is_empty() || !edges.is_empty()).then(|| {
        format!(
            "{path}: warning: {UNREAD} (faces {}, edges {}{where_all}); results beside it can be wrong",
            listed(faces),
            listed(edges)
        )
    })
}

/// Whether a warning is about geometry that did not resolve.
pub fn is_unread_geometry(warning: &str) -> bool {
    warning.contains(UNREAD)
}

/// What to tell of a part's flat faces that bound several regions: one warning for each that
/// recognition splits, and for each that it can't.
pub fn region_warnings(path: &str, part: &Part) -> Vec<String> {
    told_of_regions(path, &crate::regions::Regions::of(part).notes)
}

pub(crate) fn told_of_regions(path: &str, notes: &[String]) -> Vec<String> {
    let notes = notes.iter();
    notes.map(|n| format!("{path}: warning: {n}")).collect()
}

/// Whether a warning is about a face of several regions ([`region_warnings`]).
pub fn is_region_warning(warning: &str) -> bool {
    use crate::regions::{SPLIT, WHOLE};
    warning.contains(SPLIT) || warning.ends_with(WHOLE)
}

const UNREAD: &str = "geometry did not resolve";

/// How many faces or edges a warning names.
const TOLD: usize = 10;

fn listed(all: &[usize]) -> String {
    match all.len().checked_sub(TOLD) {
        Some(more @ 1..) => format!("{}: {:?} and {more} more", all.len(), &all[..TOLD]),
        _ => format!("{all:?}"),
    }
}

/// Diagnostics of what this run actually retained, rather than promising a family was dropped.
fn trust_warning(path: &str, part: &Part, document: &RecognitionDocument) -> Option<String> {
    let mut reasons = Vec::new();
    let (faces, edges) = (part.unresolved_faces(), part.unresolved_edges());
    if !faces.is_empty() || !edges.is_empty() {
        reasons.push(format!("{UNREAD} (faces {faces:?}, edges {edges:?})"));
    }
    if part.solids.is_empty() {
        reasons.push("no solid authority (shell geometry only)".into());
    } else {
        let invalid = |part: &Part| -> Vec<usize> {
            (0..part.solids.len())
                .filter(|&s| !part.solid_is_geometrically_valid(s))
                .collect()
        };
        let mut invalid_solids = invalid(part);
        // A face of several regions is a fault only until it is recognised as those.
        if !invalid_solids.is_empty()
            && let Some(cut) = part.face_regions().part
        {
            invalid_solids = invalid(&cut);
        }
        let invalid = invalid_solids;
        if !invalid.is_empty() {
            reasons.push(format!("solids {invalid:?} fail strict geometric validity"));
        }
    }
    if document.run_mode == recognition::RunMode::LocallyDegraded {
        reasons.push("used local-degradation retry".into());
    }
    let unproved: Vec<_> = document
        .records
        .iter()
        // Refusals already explain a projection failure; they are not failed feature proofs.
        .filter(|r| !r.is_refusal() && r.evidence_status == recognition::EvidenceStatus::Unproved)
        .map(|r| r.id.as_str())
        .collect();
    if reasons.is_empty() && !unproved.is_empty() {
        reasons.push("record evidence is unproved".into());
    }
    (!reasons.is_empty()).then(|| {
        format!(
            "{path}: warning: {}; retained {} records; unproved records {unproved:?}",
            reasons.join("; "),
            document.records.len()
        )
    })
}

/// The default recognition of the STEP file at *path* read under *placement* (the file's own
/// coordinates for [`IDENTITY`]): recognised in the part's own frame
/// ([`correspondence::recognise`]). With the part, and its warnings: geometry that did not
/// resolve, and a frame that could not be inferred.
pub fn recognise_step(
    path: &str,
    placement: &Placement,
) -> Result<(Part, Recognition, Vec<String>), Failure> {
    // Even fingerprint-only callers need the published document's types and statuses for warnings.
    let (part, recognition, _, warnings) =
        recognise_step_document(path, placement, None, &RecognitionOptions::default())?;
    Ok((part, recognition, warnings))
}

type StepRecognition = (Part, Recognition, RecognitionDocument, Vec<String>);

/// Read, recognise, document and diagnose once for both public entry points.
fn recognise_step_document(
    path: &str,
    placement: &Placement,
    part: Option<usize>,
    options: &RecognitionOptions,
) -> Result<StepRecognition, Failure> {
    // Hash and parse one snapshot: a file changed during frame inference cannot mix sources.
    let bytes = std::fs::read(path).map_err(|e| read_failure(path, &e))?;
    recognise_bytes_placed(path, bytes, placement, part, options)
}

/// Recognise a STEP byte snapshot. The source digest covers these exact bytes.
pub fn recognise_bytes(
    path: &str,
    bytes: Vec<u8>,
) -> Result<(RecognitionOutput, Vec<String>), Failure> {
    recognise_bytes_with(path, bytes, &RecognitionOptions::default())
}

/// [`recognise_bytes`] under *options* ([`correspondence::recognise_with`]).
pub fn recognise_bytes_with(
    path: &str,
    bytes: Vec<u8>,
    options: &RecognitionOptions,
) -> Result<(RecognitionOutput, Vec<String>), Failure> {
    recognise_bytes_part(path, bytes, None, options)
}

/// [`recognise_bytes_with`] of one distinct part (*part*, as [`read_selected_part`] reads it)
/// instead of the whole placed file; `None` is the whole file. The source digest still covers
/// the whole file.
pub fn recognise_bytes_part(
    path: &str,
    bytes: Vec<u8>,
    part: Option<usize>,
    options: &RecognitionOptions,
) -> Result<(RecognitionOutput, Vec<String>), Failure> {
    let (_, recognition, document, warnings) =
        recognise_bytes_placed(path, bytes, &IDENTITY, part, options)?;
    Ok((
        RecognitionOutput {
            recognition,
            document,
        },
        warnings,
    ))
}

fn recognise_bytes_placed(
    path: &str,
    bytes: Vec<u8>,
    placement: &Placement,
    selected: Option<usize>,
    options: &RecognitionOptions,
) -> Result<StepRecognition, Failure> {
    let source_sha256 = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let fusion = part_input::is_f3d(path);
    let step_bytes = if fusion {
        part_input::fusion_step(&bytes)
            .map_err(|e| Failure::new("broken_f3d", format!("{path}: {e}")))?
    } else {
        decode_step_file_bytes(std::path::Path::new(path), bytes)
            .map_err(|e| read_failure(path, &e))?
    };
    let mut part = match selected {
        None => {
            read_step_placed_owned(step_bytes, placement).map_err(|e| read_failure(path, &e))?
        }
        Some(n) => read_selected_part(path, &step_bytes, n)?,
    }
    .into_recognition_part();
    if let Some(limit) = options.integration_budget {
        part = part.with_integration_budget(limit);
    }
    let mut recognition = correspondence::recognise_with_k_factor(&part, options.k_factor);
    recognition.source_sha256 = Some(source_sha256);
    let document = recognition::document(&recognition, part.faces.len());
    let mut warnings = recognition_warnings(path, &part, &recognition, &document);
    if fusion {
        warnings.insert(0, part_input::fusion_warning(path));
    }
    Ok((part, recognition, document, warnings))
}

/// Diagnose the completed recognition, including a refusal of the whole recess projection.
pub(crate) fn recognition_warnings(
    path: &str,
    part: &Part,
    recognition: &Recognition,
    document: &RecognitionDocument,
) -> Vec<String> {
    let mut warnings: Vec<String> = trust_warning(path, part, document).into_iter().collect();
    warnings.extend(
        part.input_repairs()
            .iter()
            .map(|repair| format!("{path}: warning: {repair}")),
    );
    warnings.extend(told_of_regions(path, &recognition.face_notes));
    if let Some(bodies) = document.bodies.as_ref().filter(|b| b.solids > 1) {
        warnings.push(format!(
            "{path}: warning: {} solids recognised together as one part; records may pair \
             faces of different solids (see document.bodies.solid_faces)",
            bodies.solids
        ));
    }
    if !document.failures.is_empty() {
        warnings.push(format!("{path}: warning: incomplete recognition ({} failed or blocked families); see document.failures", document.failures.len()));
    }
    if let Some(reason) = &recognition.features.working().section_recess_refusal {
        warnings.push(format!(
            "{path}: warning: section-recess projection refused: {reason}"
        ));
    }
    if let Some(budget) = document.budget.as_ref().filter(|b| b.count > 0) {
        warnings.push(format!(
            "{path}: warning: integration budget of {} work units refused {} faces (see \
             document.budget)",
            budget.limit, budget.count
        ));
    }
    if let RecordFrame::Refused { reason } = &recognition.frame {
        warnings.push(format!(
            "{path}: warning: no part frame ({}); recognised as placed in the file, so the \
             records depend on that placement",
            reason.as_str()
        ));
    }
    warnings
}

/// Recognise the STEP file at *path*: the output and any warnings.
pub fn recognise_file(path: &str) -> Result<(RecognitionOutput, Vec<String>), Failure> {
    recognise_file_with(path, &RecognitionOptions::default())
}

/// [`recognise_file`] under *options* ([`correspondence::recognise_with`]).
pub fn recognise_file_with(
    path: &str,
    options: &RecognitionOptions,
) -> Result<(RecognitionOutput, Vec<String>), Failure> {
    recognise_file_part(path, None, options)
}

/// [`recognise_file_with`] of one distinct part ([`recognise_bytes_part`]).
pub fn recognise_file_part(
    path: &str,
    part: Option<usize>,
    options: &RecognitionOptions,
) -> Result<(RecognitionOutput, Vec<String>), Failure> {
    let (_, recognition, document, warnings) =
        recognise_step_document(path, &IDENTITY, part, options)?;
    let output = RecognitionOutput {
        recognition,
        document,
    };
    Ok((output, warnings))
}

/// Whether *path* names a STEP file (by its extension, as the CLI decides).
pub(crate) fn is_step(path: &str) -> bool {
    let lower = path.to_lowercase();
    [".step", ".stp", ".step.gz", ".stp.gz"]
        .iter()
        .any(|e| lower.ends_with(e))
}

/// A revision's fingerprints from JSON: a recognition result's `fingerprints`, or a bare
/// fingerprints document. *source* names it in the message.
pub fn fingerprints_value(mut value: Value, source: &str) -> Result<Fingerprints, Failure> {
    if let Some(inner) = value.get_mut("fingerprints") {
        value = inner.take();
    }
    let mut fingerprints: Fingerprints = serde_json::from_value(value).map_err(|e| {
        Failure::new(
            "bad_document",
            format!("{source}: no fingerprints ({e}); write it with `quiddity <file.step>`"),
        )
    })?;
    correspondence::fingerprint::merge_legacy_families(&mut fingerprints);
    Ok(fingerprints)
}

/// A revision's fingerprints from the file at *path*: a STEP file recognised, or a JSON file
/// `quiddity <file.step>` wrote. With any warnings.
pub fn fingerprints_file(path: &str) -> Result<(Fingerprints, Vec<String>), Failure> {
    fingerprints_file_with(path, &RecognitionOptions::default())
}

/// [`fingerprints_file`] under *options*. They apply to a STEP file recognised; a JSON
/// document's fingerprints were made already, so an integration budget is refused for one.
pub fn fingerprints_file_with(
    path: &str,
    options: &RecognitionOptions,
) -> Result<(Fingerprints, Vec<String>), Failure> {
    fingerprints_file_part(path, None, options)
}

/// [`fingerprints_file_with`] of one distinct part ([`recognise_bytes_part`]). A part applies
/// only to a STEP file recognised, so it is refused for a JSON document.
pub fn fingerprints_file_part(
    path: &str,
    part: Option<usize>,
    options: &RecognitionOptions,
) -> Result<(Fingerprints, Vec<String>), Failure> {
    if is_step(path) || part_input::is_f3d(path) {
        let (_, recognition, _, warnings) =
            recognise_step_document(path, &IDENTITY, part, options)?;
        return Ok((recognition.fingerprints, warnings));
    }
    if part.is_some() {
        return Err(Failure::new(
            "bad_request",
            format!(
                "{path}: a part applies only to a STEP file recognised, not to fingerprints \
                 read from JSON"
            ),
        ));
    }
    if options.integration_budget.is_some() {
        return Err(Failure::new(
            "bad_request",
            format!(
                "{path}: an integration budget applies only to a STEP file recognised, not to \
                 fingerprints read from JSON"
            ),
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| Failure::new("unreadable", format!("{path}: {e}")))?;
    let value = serde_json::from_str(&text)
        .map_err(|e| Failure::new("bad_document", format!("{path}: not JSON ({e})")))?;
    Ok((fingerprints_value(value, path)?, Vec::new()))
}

/// Match two revisions' fingerprints.
pub fn correspond(
    old: &Fingerprints,
    new: &Fingerprints,
) -> Result<correspondence::Correspondence, Failure> {
    correspondence::correspond(old, new).map_err(|e| {
        let code = match e {
            correspondence::CorrespondError::UnreadableVersion { .. } => "unreadable_version",
            _ => "bad_document",
        };
        Failure::new(code, e.to_string())
    })
}

/// A request's `id`, checked: a string or an integer.
fn request_id(request: &Map<String, Value>) -> Result<Value, Failure> {
    match request.get("id") {
        None => Err(Failure::new("missing_field", "the request has no `id`")),
        Some(id @ Value::String(_)) => Ok(id.clone()),
        Some(id @ Value::Number(n)) if n.is_i64() || n.is_u64() => Ok(id.clone()),
        Some(_) => Err(Failure::new(
            "bad_request",
            "`id` must be a string or an integer",
        )),
    }
}

/// *request*'s field *name*, which must be there.
fn field<'a>(request: &'a Map<String, Value>, name: &str) -> Result<&'a Value, Failure> {
    request
        .get(name)
        .ok_or_else(|| Failure::new("missing_field", format!("the request has no `{name}`")))
}

/// Refuse fields other than `id`, `op` and *fields*.
fn closed(request: &Map<String, Value>, op: &str, fields: &[&str]) -> Result<(), Failure> {
    for key in request.keys() {
        if key != "id" && key != "op" && !fields.contains(&key.as_str()) {
            return Err(Failure::new(
                "bad_request",
                format!(
                    "`{op}` takes no `{key}` (its fields: {})",
                    fields.join(", ")
                ),
            ));
        }
    }
    Ok(())
}

/// The optional part field *name* of a request: an integer, or text as [`parse_part`].
fn part_field(request: &Map<String, Value>, name: &str) -> Result<Option<usize>, Failure> {
    let bad = || {
        Failure::new(
            "bad_request",
            format!("`{name}` must be a non-negative integer or \"pN\""),
        )
    };
    match request.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(bad),
        Some(Value::String(text)) => parse_part(text)
            .map(Some)
            .map_err(|e| Failure::new("bad_request", format!("`{name}`: {e}"))),
        Some(_) => Err(bad()),
    }
}

/// A path field's value.
fn path_field<'a>(request: &'a Map<String, Value>, name: &str) -> Result<&'a str, Failure> {
    field(request, name)?
        .as_str()
        .ok_or_else(|| Failure::new("bad_request", format!("`{name}` must be a path (a string)")))
}

/// A correspond revision: a path, or a recognise result (or bare fingerprints) inline. *part*
/// is the distinct part of a STEP file to recognise; a revision that is JSON refuses one.
fn revision(
    request: &Map<String, Value>,
    name: &str,
    part: Option<usize>,
    warnings: &mut Vec<String>,
) -> Result<Fingerprints, Failure> {
    match field(request, name)? {
        Value::String(path) => {
            let (fingerprints, warning) =
                fingerprints_file_part(path, part, &RecognitionOptions::default())?;
            warnings.extend(warning);
            Ok(fingerprints)
        }
        Value::Object(_) if part.is_some() => Err(Failure::new(
            "bad_request",
            format!("`{name}` is fingerprints already made; a part applies only to a STEP file"),
        )),
        value @ Value::Object(_) => fingerprints_value(value.clone(), &format!("`{name}`")),
        _ => Err(Failure::new(
            "bad_request",
            format!("`{name}` must be a path or a recognise result"),
        )),
    }
}

/// Carry out a request whose `id` checked: the result's JSON and any warnings.
fn execute(request: &Map<String, Value>) -> Result<(String, Vec<String>), Failure> {
    let op = field(request, "op")?
        .as_str()
        .ok_or_else(|| Failure::new("bad_request", "`op` must be a string"))?;
    let mut warnings = Vec::new();
    let json = match op {
        "recognise" => {
            closed(
                request,
                op,
                &["step", "integration_budget", "k_factor", "part"],
            )?;
            let integration_budget = match request.get("integration_budget") {
                None | Some(Value::Null) => None,
                Some(value) => Some(value.as_u64().ok_or_else(|| {
                    Failure::new(
                        "bad_request",
                        "`integration_budget` must be a non-negative integer",
                    )
                })?),
            };
            let mut options = RecognitionOptions {
                integration_budget,
                ..Default::default()
            };
            if let Some(value) = request.get("k_factor").filter(|value| !value.is_null()) {
                let k = value
                    .as_f64()
                    .ok_or_else(|| Failure::new("bad_request", "`k_factor` must be a number"))?;
                options
                    .set_k_factor(k)
                    .map_err(|e| Failure::new("bad_request", e.to_string()))?;
            }
            let part = part_field(request, "part")?;
            let (output, warning) =
                recognise_file_part(path_field(request, "step")?, part, &options)?;
            warnings.extend(warning);
            serde_json::to_string(&output).expect("records serialise")
        }
        "correspond" => {
            closed(request, op, &["old", "new", "part", "old_part", "new_part"])?;
            let both = part_field(request, "part")?;
            let (old_part, new_part) = (
                part_field(request, "old_part")?,
                part_field(request, "new_part")?,
            );
            if both.is_some() && (old_part.is_some() || new_part.is_some()) {
                return Err(Failure::new(
                    "bad_request",
                    "`part` names the part of both revisions; give it, or `old_part` and \
                     `new_part`, not both",
                ));
            }
            let old = revision(request, "old", old_part.or(both), &mut warnings)?;
            let new = revision(request, "new", new_part.or(both), &mut warnings)?;
            serde_json::to_string(&correspond(&old, &new)?).expect("a correspondence serialises")
        }
        "pmi_read" => {
            closed(request, op, &["step", "part"])?;
            let part = part_field(request, "part")?;
            let document = pmi_read_file(path_field(request, "step")?, part, &mut warnings)?;
            serde_json::to_string(&document).expect("JSON serialises")
        }
        "validate" => {
            closed(request, op, &["step"])?;
            let path = path_field(request, "step")?;
            let (step, _) = step_text_file(path, &mut warnings)?;
            let report = crate::file_api::validate(step)
                .map_err(|e| Failure::new("broken_step", format!("{path}: {e}")))?;
            serde_json::to_string(&report).expect("JSON serialises")
        }
        _ => {
            return Err(Failure::new(
                "unknown_op",
                format!("unknown op `{op}` (known: recognise, correspond, pmi_read, validate)"),
            ));
        }
    };
    Ok((json, warnings))
}

/// Run *f*, a panic caught and turned into an `internal` failure.
fn guarded<T>(f: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| {
        let what = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a panic without a message".into());
        Err(Failure::new("internal", format!("panicked: {what}")))
    })
}

/// A failure's response line, `id` first as in a success (a `Value` would sort it after
/// `error`).
fn error_line(id: &Value, failure: &Failure) -> String {
    let error = serde_json::to_string(failure).expect("a failure serialises");
    format!("{{\"id\":{id},\"error\":{error}}}")
}

/// The first key the JSON object *line* repeats at its top level, if any.
fn repeated_key(line: &str) -> Option<String> {
    struct Keys(Option<String>);
    impl<'de> serde::Deserialize<'de> for Keys {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct Visit;
            impl<'de> serde::de::Visitor<'de> for Visit {
                type Value = Keys;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a JSON object")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<Keys, A::Error> {
                    let mut seen = std::collections::BTreeSet::new();
                    let mut repeated = None;
                    while let Some(key) = map.next_key::<String>()? {
                        map.next_value::<serde::de::IgnoredAny>()?;
                        if !seen.insert(key.clone()) && repeated.is_none() {
                            repeated = Some(key);
                        }
                    }
                    Ok(Keys(repeated))
                }
            }
            d.deserialize_map(Visit)
        }
    }
    serde_json::from_str::<Keys>(line).ok().and_then(|k| k.0)
}

/// The response line (without its newline) to one request line, or `None` for a blank line.
pub fn respond(line: &str) -> Option<String> {
    if line.trim().is_empty() {
        return None;
    }
    let request: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(error_line(
                &Value::Null,
                &Failure::new("bad_json", format!("the request is not JSON ({e})")),
            ));
        }
    };
    let Value::Object(request) = request else {
        return Some(error_line(
            &Value::Null,
            &Failure::new("bad_request", "the request is not a JSON object"),
        ));
    };
    // `Value` keeps the last of a repeated key; the request's own keys must be unique.
    if let Some(key) = repeated_key(line) {
        return Some(error_line(
            &Value::Null,
            &Failure::new("bad_request", format!("the request repeats `{key}`")),
        ));
    }
    let id = match request_id(&request) {
        Ok(id) => id,
        Err(failure) => return Some(error_line(&Value::Null, &failure)),
    };
    Some(match guarded(|| execute(&request)) {
        Ok((result, warnings)) => {
            // The result is written as serialised, keeping its fields' order (a `Value` would
            // sort them).
            let mut out = format!("{{\"id\":{id},\"result\":{result}");
            if !warnings.is_empty() {
                out.push_str(",\"warnings\":");
                out.push_str(&Value::from(warnings).to_string());
            }
            out.push('}');
            out
        }
        Err(failure) => error_line(&id, &failure),
    })
}

/// Serve requests from *input* to *output* until the input ends, flushing after each response.
/// A line that is not UTF-8 is refused as `bad_json` and serving goes on; only an I/O error
/// stops it.
pub fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let mut raw = Vec::new();
    loop {
        raw.clear();
        if input.read_until(b'\n', &mut raw)? == 0 {
            return Ok(());
        }
        // The line ending, `\n` or `\r\n`, as `BufRead::lines` strips it.
        if raw.last() == Some(&b'\n') {
            raw.pop();
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
        }
        let response = match std::str::from_utf8(&raw) {
            Ok(line) => respond(line),
            Err(e) => Some(error_line(
                &Value::Null,
                &Failure::new("bad_json", format!("the request is not UTF-8 ({e})")),
            )),
        };
        if let Some(response) = response {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One warning however many faces: their number, the first of them, and where all are listed.
    #[test]
    fn many_unread_faces_make_one_short_warning() {
        let short = |faces: &[usize]| unread_line("a.step", faces, &[]).unwrap();
        let all: Vec<usize> = (0..250).collect();
        assert!(!short(&all[..10]).contains("names them all"));
        assert!(short(&all).contains("; `quiddity FILE.STEP` names them all)"));
        assert_eq!(unread_line("a.step", &[], &[]), None);
        let step = include_str!("../tests/fixtures/broken/unresolved_surface.step");
        let part = crate::kernel::step::read_step(step.as_bytes()).unwrap();
        let warning = unread_geometry("a.step", &part).unwrap();
        assert!(warning.contains("(faces [1], edges [])"), "{warning}");
        assert!(is_unread_geometry(&warning));
        let told = listed(&all);
        assert_eq!(told, "250: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] and 240 more");
        assert_eq!(listed(&all[..10]), format!("{:?}", &all[..10]));
    }

    #[test]
    fn a_placed_step_recognition_spends_only_its_source_frame_budget() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/integration_budget_sheet.step.gz");
        let path = path.to_str().unwrap();
        let mut translated = IDENTITY;
        translated[0][3] = 5.0;
        // Permit entry into quadrature while forcing the expensive face to stop.
        let options = RecognitionOptions {
            integration_budget: Some(1),
            ..Default::default()
        };
        let (file, _, _, _) = recognise_step_document(path, &IDENTITY, None, &options).unwrap();
        let (placed, _, doc, _) =
            recognise_step_document(path, &translated, None, &options).unwrap();
        let work = placed.integration_budget().unwrap();
        let face = 2;
        assert_eq!(placed.face_source(face).unwrap().entity, 1315);
        assert_eq!(work.work, file.integration_budget().unwrap().work);
        assert!(work.work.iter().all(|&units| units <= work.limit + 1));
        assert_eq!(work.work[face], work.limit + 1);
        assert!(doc.budget.unwrap().refused_faces.contains(&face));
        assert!(placed.face_moments(face).is_none());
    }

    #[test]
    fn a_whole_projection_refusal_is_reported_without_a_feature_evidence_warning() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/rejected_cylinder.step");
        let part = crate::read_step_file(&path).unwrap();
        let mut recognition = correspondence::recognise(&part);
        let document = recognition::document(&recognition, part.faces.len());
        assert!(recognition_warnings("part.step", &part, &recognition, &document).is_empty());
        // No corpus fixture reaches this carried error; exercise its diagnostic directly.
        recognition.features.section_recess_refusal = Some(
            crate::features::section_recess_family::SectionRecessFamilyError(
                "source lost its body".into(),
            ),
        );
        assert_eq!(
            recognition_warnings("part.step", &part, &recognition, &document),
            ["part.step: warning: section-recess projection refused: source lost its body"]
        );
    }

    #[test]
    fn a_panic_is_caught_as_an_internal_failure() {
        let caught = guarded::<()>(|| panic!("boom {}", 7));
        assert_eq!(caught, Err(Failure::new("internal", "panicked: boom 7")));
        let caught = guarded::<()>(|| panic!("static"));
        assert_eq!(caught, Err(Failure::new("internal", "panicked: static")));
        assert_eq!(guarded(|| Ok(3)), Ok(3));
    }
}
