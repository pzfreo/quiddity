"""In-process haecceity PMI JSON ↔ AP242 STEP, with verified byte-buffer writes."""
import json
from copy import deepcopy
import os
from importlib.resources import files

from ._native import PmiError, pmi_read, pmi_validate, pmi_write

SCHEMA = json.loads(files(__package__).joinpath("schema/haecceity.pmi-1.json").read_text(encoding="utf-8"))
PRESENTATION_SCHEMA = json.loads(files(__package__).joinpath("schema/haecceity.presentation-1.json").read_text(encoding="utf-8"))


def _document(document: str | dict) -> str:
    if isinstance(document, str):
        return document
    try:
        if not isinstance(document, dict):
            raise ValueError("document must be a JSON string or dict")
        return json.dumps(document, allow_nan=False)
    except (TypeError, ValueError) as error:
        failure = PmiError(str(error))
        failure.findings = []
        raise failure from error


def _step(step: str | os.PathLike | bytes) -> str | bytes:
    return step if isinstance(step, bytes) else os.fsdecode(os.fspath(step))


def _part(part: "int | str | None") -> int | None:
    if isinstance(part, str) and part[:1] == "p" and part[1:].isascii() and part[1:].isdigit():
        part = int(part[1:])  # the manifest's id for the same part
    if part is not None and (type(part) is not int or not 0 <= part < 2**64):
        failure = PmiError("part must be a non-negative part index")
        failure.findings = []
        raise failure
    return part


def _writer_findings(writer: dict) -> list[dict]:
    """Project canonical writer diagnostics without renaming their fields or values."""
    findings = []
    for category in (
        "long_strings", "preserved_normalizations", "kept_unconsumed",
        "preexisting_violations", "preexisting_rule_violations", "practice_schema_conflicts",
        "repairs", "edition_rewrites", "left_unreferenced", "note_migrations",
        "note_presentation_removed",
    ):
        items = writer.get(category)
        if isinstance(items, list):
            findings.extend({**deepcopy(item), "category": category} for item in items)
    messages = writer.get("presentation_warnings")
    if isinstance(messages, list):
        findings.extend({"category": "presentation_warnings", "message": message} for message in messages)
    if "edition_undetermined" in writer:
        findings.append({"category": "edition_undetermined", "file_schema": writer["edition_undetermined"],
                         "validated_against": writer.get("validated_against")})
    return findings


def write(geometry: str | os.PathLike | bytes, document: str | dict, *, part: int | str | None = None, report: bool = False, presentation: str | dict | None = None) -> bytes | tuple[bytes, dict]:
    """Return verified AP242 bytes, or (bytes, import-report dict) with report=True; no files written."""
    output, details = pmi_write(_step(geometry), _document(document), _part(part), report, None if presentation is None else _document(presentation))
    if not report:
        return output
    details = json.loads(details)
    details["writer_findings"] = _writer_findings(details["writer"])
    return output, details


def read(step: str | os.PathLike | bytes, *, part: int | str | None = None, anchors: str = "index", findings: bool = False) -> dict | tuple[dict, list[dict]]:
    """Read haecceity.pmi/1. Name mode refuses missing or ambiguous referenced face names.

    With findings=True, return (document, findings): the reader's findings on this part or on
    no part (repairs, lenient reads, items not read), as ``quiddity pmi read --part`` lists them."""
    if anchors not in ("index", "name"):
        failure = PmiError("anchors must be 'index' or 'name'")
        failure.findings = []
        raise failure
    document, found = pmi_read(_step(step), _part(part), names=anchors == "name", findings=bool(findings))
    document = json.loads(document)
    return (document, json.loads(found)) if findings else document


def presentation(step: str | os.PathLike | bytes, *, part: int | str | None = None) -> dict:
    """Read the file's haecceity.presentation/1 document, including generated callouts."""
    return json.loads(pmi_read(_step(step), _part(part), presentation=True)[0])


def without_instances(document: dict) -> dict:
    """A copy of a haecceity.pmi/1 document without its items' read-only "instances" (the STEP
    instance numbers a read states). A file that is written and read again states its own, so
    compare a document read back after a write as without_instances(read_back) ==
    without_instances(written). Nothing else is removed."""
    document = deepcopy(document)
    for collection in ("datum_targets", "datums", "dimensions", "tolerances"):
        for item in document.get("pmi", {}).get(collection, []):
            if isinstance(item, dict):
                item.pop("instances", None)
    return document


def validate(document: str | dict) -> None:
    """Validate schema, references and geometry-independent authoring refusals."""
    pmi_validate(_document(document))
