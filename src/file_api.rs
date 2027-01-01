//! File/byte entry points shared by the Python wheel and additive CLI commands.
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{
    Part, RecognitionOptions, evidence_view,
    kernel::{
        p21::{self, Attribute, RawEntity},
        step,
    },
    pmi_json, serve,
};

/// Pretty JSON with the CLI's terminating newline.
pub fn json<T: Serialize>(value: &T) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    text.try_reserve_exact(1).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// Recognition on a snapshot of STEP bytes, with the same digest and output as a file.
pub fn recognise_bytes(bytes: Vec<u8>) -> Result<String, String> {
    recognise_bytes_with(bytes, &RecognitionOptions::default())
}

/// [`recognise_bytes`] under *options* ([`crate::recognise_with`]).
pub fn recognise_bytes_with(
    bytes: Vec<u8>,
    options: &RecognitionOptions,
) -> Result<String, String> {
    let (output, _) =
        serve::recognise_bytes_with("<bytes>", bytes, options).map_err(|e| e.to_string())?;
    json(&output)
}

/// File recognition, identical to stdout from `quiddity <path>`.
pub fn recognise_file(path: &str) -> Result<String, String> {
    recognise_file_with(path, &RecognitionOptions::default())
}

/// [`recognise_file`] under *options* ([`crate::recognise_with`]).
pub fn recognise_file_with(path: &str, options: &RecognitionOptions) -> Result<String, String> {
    let (output, _) = serve::recognise_file_with(path, options).map_err(|e| e.to_string())?;
    json(&output)
}

/// A single STEP snapshot, inventory and recess projection, with both existing documents.
///
/// Evidence automatically uses part coordinates when a frame is inferred, and file
/// coordinates otherwise. There is no independent `framed` argument; use [`evidence`]
/// to select a fixed coordinate mode. Recognition document parameters remain in file
/// coordinates. A refused evidence view is retained as an explicit error beside the
/// recognition; it must never be mistaken for an empty view.
pub fn recognise_with_evidence_bytes(bytes: Vec<u8>) -> Result<String, String> {
    recognise_with_evidence_bytes_options(bytes, &RecognitionOptions::default())
}

/// [`recognise_with_evidence_bytes`] under *options*.
pub fn recognise_with_evidence_bytes_options(
    bytes: Vec<u8>,
    options: &RecognitionOptions,
) -> Result<String, String> {
    recognise_with_evidence_warned("<bytes>", bytes, options).map(|(json, _)| json)
}

/// Read a STEP file once, including gzip inputs, before analysing both views.
///
/// Evidence automatically uses inferred part coordinates, falling back to file
/// coordinates when the frame is refused. Like [`recognise_with_evidence_bytes`],
/// this function has no independent `framed` argument; use [`evidence`] for an explicit
/// coordinate mode. Recognition document parameters remain in file coordinates.
pub fn recognise_with_evidence_file(path: &str) -> Result<String, String> {
    recognise_with_evidence_file_options(path, &RecognitionOptions::default())
}

/// [`recognise_with_evidence_file`] under *options*.
pub fn recognise_with_evidence_file_options(
    path: &str,
    options: &RecognitionOptions,
) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    recognise_with_evidence_warned(path, bytes, options).map(|(json, _)| json)
}

/// The STEP snapshot as a recognition part. Recognition and evidence read only the recognition
/// caches, so the part is converted in place rather than holding a second copy of its geometry in
/// the recognition view (#527).
fn read_recognition_part(path: &str, bytes: Vec<u8>) -> Result<Part, String> {
    let step_bytes = step::decode_step_file_bytes(std::path::Path::new(path), bytes)
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(step::read_step_owned(step_bytes)
        .map_err(|e| format!("{path}: {e}"))?
        .into_recognition_part())
}

/// [`recognise_with_evidence_bytes_options`] of the bytes read from *path*, with a warning where the
/// part has geometry that did not resolve ([`serve::unread_geometry`]).
pub fn recognise_with_evidence_warned(
    path: &str,
    bytes: Vec<u8>,
    options: &RecognitionOptions,
) -> Result<(String, Option<String>), String> {
    let (json, warnings) = recognise_with_evidence_all_warned(path, bytes, options)?;
    Ok((json, unread(warnings)))
}

fn unread(warnings: Vec<String>) -> Option<String> {
    warnings.into_iter().find(|w| serve::is_unread_geometry(w))
}

/// [`recognise_with_evidence_warned`], with a warning too for each face that was split into its
/// regions or could not be ([`serve::region_warnings`]).
pub fn recognise_with_evidence_all_warned(
    path: &str,
    bytes: Vec<u8>,
    options: &RecognitionOptions,
) -> Result<(String, Vec<String>), String> {
    let digest = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let part = read_recognition_part(path, bytes)?;
    let mut warnings: Vec<String> = serve::unread_geometry(path, &part).into_iter().collect();
    let crate::correspondence::RecognitionWithEvidence {
        mut recognition,
        evidence,
        ..
    } = crate::correspondence::recognise_with_evidence_options(&part, options);
    recognition.source_sha256 = Some(digest);
    warnings.extend(serve::told_of_regions(path, &recognition.face_notes));
    let document = crate::recognition::document(&recognition, part.faces.len());
    let (evidence, evidence_error) = match evidence {
        Ok(document) => (Some(document), None),
        Err(error) => (None, Some(error.to_string())),
    };
    json(&json!({
        "schema_version": "quiddity-rust/analysis/1",
        "recognition": serve::RecognitionOutput { recognition, document },
        "evidence": evidence,
        "evidence_error": evidence_error,
    }))
    .map(|json| (json, warnings))
}

/// The evidence of a loaded part.
pub fn evidence(part: &Part, framed: bool) -> Result<String, String> {
    evidence_with(part, framed, &RecognitionOptions::default())
}

/// [`evidence`] under *options* ([`crate::evidence_with`]).
pub fn evidence_with(
    part: &Part,
    framed: bool,
    options: &RecognitionOptions,
) -> Result<String, String> {
    json(&evidence_view::evidence_with(part, framed, options).map_err(|e| e.to_string())?)
}

/// Evidence from a STEP path (gzip is supported by the existing STEP reader).
pub fn evidence_file(path: &str, framed: bool) -> Result<String, String> {
    evidence_file_with(path, framed, &RecognitionOptions::default())
}

/// [`evidence_file`] under *options* ([`crate::evidence_with`]).
pub fn evidence_file_with(
    path: &str,
    framed: bool,
    options: &RecognitionOptions,
) -> Result<String, String> {
    evidence_file_part(path, None, framed, options)
}

/// [`evidence_file_with`] of one distinct part (`serve::read_selected_part`: Specify's frame and
/// face numbering) instead of the whole placed file; `None` is the whole file.
pub fn evidence_file_part(
    path: &str,
    part: Option<usize>,
    framed: bool,
    options: &RecognitionOptions,
) -> Result<String, String> {
    evidence_file_warned(path, part, framed, options).map(|(json, _)| json)
}

/// [`evidence_file_part`], with a warning where the part has geometry that did not resolve
/// ([`serve::unread_geometry`]).
pub fn evidence_file_warned(
    path: &str,
    part: Option<usize>,
    framed: bool,
    options: &RecognitionOptions,
) -> Result<(String, Option<String>), String> {
    let (json, warnings) = evidence_file_all_warned(path, part, framed, options)?;
    Ok((json, unread(warnings)))
}

/// [`evidence_file_warned`], with a warning too for each face that was split into its regions or
/// could not be ([`serve::region_warnings`]).
pub fn evidence_file_all_warned(
    path: &str,
    part: Option<usize>,
    framed: bool,
    options: &RecognitionOptions,
) -> Result<(String, Vec<String>), String> {
    let part = load_recognition_part(path, part)?;
    let json = evidence_with(&part, framed, options)?;
    let mut warnings: Vec<String> = serve::unread_geometry(path, &part).into_iter().collect();
    warnings.extend(serve::region_warnings(path, &part));
    Ok((json.trim_end_matches('\n').to_owned(), warnings))
}

/// [`serve::load_part_file`] as a recognition part: evidence reads only the recognition caches,
/// so no second copy of the geometry is held (#527).
fn load_recognition_part(path: &str, part: Option<usize>) -> Result<Part, String> {
    Ok(serve::load_part_file(path, part)
        .map_err(|e| e.to_string())?
        .into_recognition_part())
}

/// A proved point on a face; out-of-range indices are refused before entering the kernel.
pub fn anchor(part: &Part, face: usize) -> Result<String, String> {
    if face >= part.faces.len() {
        return Err(format!(
            "face {face}: out of range ({} faces)",
            part.faces.len()
        ));
    }
    let anchor = part.face_anchor(face).map_err(|e| e.to_string())?;
    json(&json!({"face": face, "point": anchor.point, "uv": anchor.uv}))
}

/// Proved points on several faces of one parsed part: a JSON array with one row per requested
/// face, in the order asked (every face in index order when `faces` is `None`; repeats kept).
/// A face that [`anchor`] answers gets the same `{face, point, uv}`; a face with no provable point
/// gets `{face, point: null, uv: null, refused}` carrying the message [`anchor`] would have
/// failed with, so one refused face does not hide the others. An out-of-range index refuses the
/// whole call, as it refuses [`anchor`].
pub fn anchors(part: &Part, faces: Option<&[usize]>) -> Result<String, String> {
    let all: Vec<usize>;
    let faces = match faces {
        Some(faces) => faces,
        None => {
            all = (0..part.faces.len()).collect();
            &all
        }
    };
    if let Some(&face) = faces.iter().find(|&&f| f >= part.faces.len()) {
        return Err(format!(
            "face {face}: out of range ({} faces)",
            part.faces.len()
        ));
    }
    let rows: Vec<_> = faces
        .iter()
        .map(|&face| match part.face_anchor(face) {
            Ok(a) => json!({"face": face, "point": a.point, "uv": a.uv}),
            Err(e) => json!({"face": face, "point": null, "uv": null, "refused": e.to_string()}),
        })
        .collect();
    json(&rows)
}

/// Existing fingerprints/3 from a STEP file.
pub fn fingerprints_file(path: &str) -> Result<String, String> {
    fingerprints_file_with(path, &RecognitionOptions::default())
}

/// [`fingerprints_file`] under *options* ([`crate::fingerprints_with`]).
pub fn fingerprints_file_with(path: &str, options: &RecognitionOptions) -> Result<String, String> {
    fingerprints_file_part(path, None, options)
}

/// [`fingerprints_file_with`] of one distinct part (`serve::read_selected_part`); `None` is the
/// whole file.
pub fn fingerprints_file_part(
    path: &str,
    part: Option<usize>,
    options: &RecognitionOptions,
) -> Result<String, String> {
    fingerprints_file_warned(path, part, options).map(|(json, _)| json)
}

/// [`fingerprints_file_part`], with the warnings of the recognition they come from.
pub fn fingerprints_file_warned(
    path: &str,
    part: Option<usize>,
    options: &RecognitionOptions,
) -> Result<(String, Vec<String>), String> {
    if options.integration_budget.is_some()
        && !(serve::is_step(path) || crate::part_input::is_f3d(path))
    {
        return Err(format!(
            "{path}: an integration budget applies only to a STEP file recognised, not to \
             fingerprints read from JSON"
        ));
    }
    let (output, warnings) =
        serve::recognise_file_part(path, part, options).map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&output.recognition.fingerprints)
        .map(|json| (json, warnings))
        .map_err(|e| e.to_string())
}

/// `quiddity parts`: the distinct parts of the STEP text *step* (index, name, face and edge
/// counts, placements) and the binding of *binding*, the bytes the caller read (the same as
/// *step* unless converted, as from Fusion). Pretty JSON without the CLI's trailing newline.
pub fn parts(step: &[u8], binding: &[u8]) -> Result<String, String> {
    let defs = step::read_part_definitions(step).map_err(|e| e.to_string())?;
    let json = pmi_json::parts_json(&defs, &pmi_json::Binding::of(binding));
    serde_json::to_string_pretty(&json).map_err(|e| e.to_string())
}

/// Every DATA instance of the Part 21 text *step*, in file order, as compact JSON: its `id`
/// (`#N`), its `types` (the upper-case entity name, or each leaf of a complex instance in the
/// order written) and the instances it `refs`erences, in attribute order with repeats.
pub fn step_entities(step: Vec<u8>) -> Result<String, String> {
    let doc = p21::Document::parse(step).map_err(|e| e.to_string())?;
    let mut ids: Vec<u64> = doc.ids().collect();
    ids.sort_by_key(|&id| doc.span(id).map(|span| span.start));
    let rows: Vec<_> = ids
        .into_iter()
        .filter_map(|id| {
            let entity = doc.get(id)?;
            let types: Vec<&str> = match entity {
                RawEntity::Simple { name, .. } => vec![name],
                RawEntity::Complex { parts, .. } => parts.iter().map(|p| p.name.as_str()).collect(),
            };
            let mut refs = Vec::new();
            p21::visit_attributes(entity, &mut |a| {
                if let Attribute::EntityRef(target) = a {
                    refs.push(*target);
                }
            });
            Some(json!({"id": id, "types": types, "refs": refs}))
        })
        .collect();
    serde_json::to_string(&rows).map_err(|e| e.to_string())
}

/// `quiddity pmi read`: the PMI document of the Part 21 text *step*, whose distinct parts are
/// *defs* (`step::read_pmi_part_definitions`), bound by *binding*; only part *part* when given,
/// which the caller has checked is one of *defs*. The CLI and `quiddity serve` share it.
pub fn pmi_read(
    step: Vec<u8>,
    defs: &[step::PartDefinition],
    binding: pmi_json::Binding,
    part: Option<usize>,
) -> Result<serde_json::Value, String> {
    let doc = p21::Document::parse(step).map_err(|e| e.to_string())?;
    let read = crate::kernel::pmi::read(&doc, defs).map_err(|e| e.to_string())?;
    Ok(pmi_json::document_to_json(&pmi_json::read_document(
        &read, defs, binding, part,
    )))
}

/// `quiddity validate`: the Part 21 text *step* checked against the AP242 EXPRESS schema, as
/// JSON. The DATA instances are checked by `express::Edition::validate_document` against the
/// table of the file's `FILE_SCHEMA` edition (`express::edition`), or edition 4
/// (`express::TARGET`) when the file names no edition with a table; then the rules of
/// `express_rules::check_edition` are evaluated. Those rules are transcribed from edition 4: against
/// another edition only the WHERE and UNIQUE rules that edition declares on the same entity are
/// kept, with the INVERSE and global rules when the edition declares their entities. `note` says when the file names an edition with no
/// table, and is null otherwise. `violations` lists both, ordered by instance:
/// `id`, `entity`, `kind` (`express::Kind::as_str`, or `rule`), `attribute` (`entity.attribute`
/// or null), `rule` (`entity.label` for a rule, else null) and `detail`. `valid` is true when
/// the list is empty.
pub fn validate(step: Vec<u8>) -> Result<serde_json::Value, String> {
    use crate::kernel::{express, express_rules};
    let doc = p21::Document::parse(step).map_err(|e| e.to_string())?;
    let file_schema = doc.file_schema().ok().and_then(|s| s.into_iter().next());
    let declared = file_schema.as_deref().and_then(express::edition);
    let edition = declared.unwrap_or(express::TARGET);
    let note = match (&file_schema, declared) {
        (Some(s), None) => Some(format!(
            "the file declares {s}, an edition with no table here; it is checked as {}, so a reported rule may not exist in its own edition",
            express::TARGET.file_schema
        )),
        _ => None,
    };
    let mut rows: Vec<(u64, u8, serde_json::Value)> = edition
        .validate_document(&doc)
        .into_iter()
        .map(|v| {
            (
                v.id,
                0,
                json!({"id": v.id, "entity": v.entity, "kind": v.kind.as_str(),
                       "attribute": v.attribute, "rule": null, "detail": v.detail}),
            )
        })
        .collect();
    rows.extend(
        express_rules::check_edition(&doc, edition)
            .into_iter()
            .map(|v| {
                (
                    v.id,
                    1,
                    json!({"id": v.id, "entity": v.entity, "kind": "rule",
                   "attribute": null, "rule": v.rule, "detail": v.message}),
                )
            }),
    );
    // Stable: each source keeps its own order within an instance.
    rows.sort_by_key(|(id, source, _)| (*id, *source));
    let violations: Vec<_> = rows.into_iter().map(|(_, _, row)| row).collect();
    Ok(json!({
        "format": "quiddity-validate",
        "version": 1,
        "file_schema": file_schema,
        "checked_against": edition.file_schema,
        "note": note,
        "valid": violations.is_empty(),
        "violations": violations,
    }))
}

/// Versioned capabilities, with no Python or OpenCascade dependency.
pub fn capabilities() -> String {
    serde_json::to_string_pretty(&json!({
        "schema_version": "quiddity-rust/capabilities/1",
        "package": {"name": "quiddity-rust", "version": env!("CARGO_PKG_VERSION")},
        "recognition": crate::recognition::SCHEMA_VERSION,
        "evidence": crate::evidence_view::SCHEMA_VERSION,
        "analysis": "quiddity-rust/analysis/1",
        "fingerprints": crate::correspondence::fingerprint::FINGERPRINT_VERSION,
        "inputs": ["step-path", "step-bytes"],
        "functions": ["recognise", "evidence", "recognise_with_evidence", "anchor", "fingerprints", "correspond", "capabilities"],
        "pmi_json_import": cfg!(feature = "json-import"),
    })).expect("capabilities serialise")
}

/// Recognition of an already read part in its own coordinates, bound to the original source.
/// Uses the same envelope and serialization as whole-file recognition.
pub fn recognise_part(part: &Part, source_sha256: &str) -> Result<String, String> {
    recognise_part_with_warnings(part, source_sha256, "<part>").map(|(json, _)| json)
}

/// The standard part envelope and the same diagnostics as whole-file recognition.
pub fn recognise_part_with_warnings(
    part: &Part,
    source_sha256: &str,
    label: &str,
) -> Result<(String, Vec<String>), String> {
    recognise_part_with_options(part, source_sha256, label, &RecognitionOptions::default())
}

/// [`recognise_part_with_warnings`] under *options* ([`crate::recognise_with`]).
pub fn recognise_part_with_options(
    part: &Part,
    source_sha256: &str,
    label: &str,
    options: &RecognitionOptions,
) -> Result<(String, Vec<String>), String> {
    let part = part.recognition_part();
    let mut recognition = crate::correspondence::recognise_with(part, options);
    recognition.source_sha256 = Some(source_sha256.to_owned());
    let document = crate::recognition::document(&recognition, part.faces.len());
    let warnings = serve::recognition_warnings(label, part, &recognition, &document);
    let output = serve::RecognitionOutput {
        recognition,
        document,
    };
    Ok((json(&output)?, warnings))
}

/// Scan a replayable STEP file (including gzip) without writing any sidecars.
#[cfg(feature = "manifest")]
pub fn manifest(
    path: &str,
    options: &step::manifest::ScanOptions,
) -> Result<step::manifest::Manifest, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    step::manifest::scan(file, options).map_err(|e| format!("{path}: {e}"))
}

/// Read just one product's ranges and recognise it using the whole-file JSON contract.
/// Shared-geometry refusals are returned; this never silently parses the whole source.
#[cfg(feature = "manifest")]
pub fn recognise_product(
    path: &str,
    manifest: &step::manifest::Manifest,
    id: &str,
) -> Result<String, String> {
    recognise_product_with_warnings(path, manifest, id).map(|(json, _)| json)
}

/// Product recognition and diagnostics, shared by the CLI and the dict-returning Python API.
#[cfg(feature = "manifest")]
pub fn recognise_product_with_warnings(
    path: &str,
    manifest: &step::manifest::Manifest,
    id: &str,
) -> Result<(String, Vec<String>), String> {
    recognise_product_with_options(path, manifest, id, &RecognitionOptions::default())
}

/// [`recognise_product_with_warnings`] under *options* ([`crate::recognise_with`]).
#[cfg(feature = "manifest")]
pub fn recognise_product_with_options(
    path: &str,
    manifest: &step::manifest::Manifest,
    id: &str,
    options: &RecognitionOptions,
) -> Result<(String, Vec<String>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let part = manifest
        .read_product(&file, id)
        .map_err(|e| format!("{path}: {e}"))?;
    recognise_part_with_options(&part, &manifest.source.sha256, path, options)
}

/// Validate a worker's selection before any output is written. Results follow manifest order.
#[cfg(feature = "manifest")]
pub fn product_ids(
    manifest: &step::manifest::Manifest,
    parts: Option<&[String]>,
) -> Result<Vec<String>, String> {
    let mut known = std::collections::HashSet::with_capacity(manifest.products.len());
    for p in &manifest.products {
        if !p.id.starts_with('p')
            || p.id.len() < 2
            || !p.id[1..].bytes().all(|b| b.is_ascii_digit())
            || !known.insert(p.id.as_str())
        {
            return Err(format!("invalid or duplicate manifest product id {}", p.id));
        }
    }
    if let Some(parts) = parts {
        let unknown: Vec<_> = parts
            .iter()
            .filter(|id| !known.contains(id.as_str()))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            return Err(format!(
                "unknown manifest product ids: {}",
                unknown.join(", ")
            ));
        }
    }
    let selected = parts.map(|parts| {
        parts
            .iter()
            .map(String::as_str)
            .collect::<std::collections::HashSet<_>>()
    });
    Ok(manifest
        .products
        .iter()
        .filter(|p| {
            selected
                .as_ref()
                .is_none_or(|selected| selected.contains(p.id.as_str()))
        })
        .map(|p| p.id.clone())
        .collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn pretty_json_escapes_embedded_newlines_and_ends_with_one_line_feed() {
        let value = serde_json::json!({"text": "a\nb"});
        let text = super::json(&value).unwrap();
        assert_eq!(text, "{\n  \"text\": \"a\\nb\"\n}\n");
    }

    /// #527: the file and byte entry points must not hold a master-trim part's geometry twice.
    /// A part with STEP master trims keeps its recognition geometry in a separate view; the
    /// entry points convert it in place, so the recognition part is the loaded part itself.
    #[test]
    fn entry_points_hold_one_copy_of_master_trim_geometry() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/crates/haecceity/tests/fixtures/master-trim-square.step"
        );
        let bytes = std::fs::read(path).unwrap();
        let loaded = super::step::read_step_owned(bytes.clone()).unwrap();
        assert_ne!(
            loaded.recognition_part().faces.as_ptr(),
            loaded.faces.as_ptr(),
            "fixture must have master trims, or this test proves nothing"
        );
        for part in [
            super::read_recognition_part(path, bytes).unwrap(),
            super::load_recognition_part(path, None).unwrap(),
        ] {
            assert_eq!(part.recognition_part().faces.as_ptr(), part.faces.as_ptr());
        }
    }
}
