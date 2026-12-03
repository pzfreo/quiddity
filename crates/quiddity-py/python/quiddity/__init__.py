"""Rust STEP recognition. Every function returns Python objects (dicts and lists); PMI interchange is
available in quiddity.pmi. A refused call raises ``QuiddityError``, a ``ValueError`` whose ``code`` is
one of ``quiddity serve``'s error codes."""
import json as _json
import os as _os

from . import _native
from ._native import QuiddityError, PmiError, __version__

__all__ = ["QuiddityError", "PmiError", "__version__", "anchor", "anchors", "capabilities", "correspond", "evidence", "fingerprints", "parts", "recognise", "recognise_with_evidence", "solid_inertia", "step_entities", "validate"]


def _source(value):
    """A STEP path or bytes as given; a dict (fingerprints, or a recognition result holding
    them) as its JSON text."""
    return _json.dumps(value) if isinstance(value, dict) else value


def recognise(step, integration_budget=None, *, k_factor=None, part=None):
    """The recognition of a STEP file (path or bytes) as a dict. ``part`` (an index or ``"pN"``)
    recognises that one distinct part of an assembly in its own frame and face numbering, as
    Specify reads it."""
    return _json.loads(_native.recognise(_source(step), integration_budget, k_factor=k_factor, part=part))


def recognise_with_evidence(step, *, k_factor=None):
    """Recognition and evidence in one analysis, as a dict."""
    return _json.loads(_native.recognise_with_evidence(_source(step), k_factor=k_factor))


def evidence(step, framed=False, integration_budget=None, *, k_factor=None, part=None):
    """The recognition evidence, as a dict. ``part`` as for ``recognise``."""
    return _json.loads(_native.evidence(_source(step), framed, integration_budget, k_factor=k_factor, part=part))


def anchor(step, face, *, part=None):
    """A proved point on a face, as a dict. ``part`` as for ``recognise``."""
    return _json.loads(_native.anchor(_source(step), face, part=part))


def anchors(step, faces=None, *, part=None):
    """Proved points on several faces from one parse, as a list of dicts. ``part`` as for ``recognise``."""
    return _json.loads(_native.anchors(_source(step), faces, part=part))


def fingerprints(step, integration_budget=None, *, part=None):
    """The feature fingerprints, as a dict. ``part`` as for ``recognise``."""
    return _json.loads(_native.fingerprints(_source(step), integration_budget, part=part))


def correspond(old, new, *, part=None, old_part=None, new_part=None):
    """Match the old revision's features and faces to the new one's, as a dict.

    Each revision is STEP (a path or bytes), or fingerprints already made: ``fingerprints``' dict,
    a recognition result holding them, or their JSON text. ``part`` is the distinct part of both
    revisions, or ``old_part`` and ``new_part`` of each (not both); only a STEP revision takes one.
    """
    return _json.loads(_native.correspond(_source(old), _source(new), part=part, old_part=old_part, new_part=new_part))


def parts(step):
    """The file's distinct parts and the binding their face and edge numbers refer to, as a dict."""
    return _json.loads(_native.parts(_source(step)))


def solid_inertia(step, solid=0, point=None):
    """Signed volume, centroid and inertia tensor of one solid, as a dict."""
    return _json.loads(_native.solid_inertia(_source(step), solid, point))


def step_entities(step):
    """Every STEP entity's id, types and references, as a list of dicts."""
    return _json.loads(_native.step_entities(_source(step)))


def validate(step):
    """The STEP file (path or bytes) checked against the AP242 EXPRESS schema, as ``quiddity
    validate`` prints it: a dict whose ``violations`` list each instance's ``id``, ``entity``,
    ``kind``, ``attribute``, ``rule`` and ``detail``, and ``valid`` when there are none.
    Violations do not raise; an unreadable file raises QuiddityError."""
    return _json.loads(_native.validate(_source(step)))


def capabilities():
    """This build's versioned capabilities, as a dict."""
    return _json.loads(_native.capabilities())


def manifest(path, out=None):
    """Scan a STEP path into a dict; write only ``out`` when supplied (paths accept PathLike)."""
    return _json.loads(_native._manifest(_os.fspath(path), None if out is None else _os.fspath(out)))


def _product_id(product_id):
    """A manifest product id: ``"p7"``, or the integer ``7`` (or ``"7"``) for the same product."""
    if isinstance(product_id, int) and not isinstance(product_id, bool):
        return f"p{product_id}"
    if isinstance(product_id, str) and product_id.isascii() and product_id.isdigit():
        return f"p{product_id}"
    return product_id


def _manifest_handle(manifest, parts, k_factor):
    if isinstance(manifest, dict):
        return _native.ManifestHandle(_json.dumps(manifest), k_factor=k_factor)
    return _native.ManifestHandle.from_path(_os.fspath(manifest), parts, k_factor=k_factor)


def recognise_product(path, manifest, product_id, *, k_factor=None):
    """Recognise one product into a dict. ``manifest`` is a dict or a JSON file path;
    ``product_id`` is ``"p7"`` or ``7``.

    The sheet-metal K-factor defaults to 0.5. Shared geometry raises QuiddityError.
    Use the CLI's explicit whole-file fallback if needed.
    """
    product_id = _product_id(product_id)
    handle = _manifest_handle(manifest, [product_id], k_factor)
    return _json.loads(handle.recognise(_os.fspath(path), product_id))


def recognise_products(path, manifest, parts=None, *, k_factor=None):
    """Yield (id, result_dict) in manifest order, reading one product per iteration.

    ``parts`` is an optional iterable of manifest ids (``"p7"`` or ``7``); unknown ids raise
    QuiddityError before any product is read. A refused product raises QuiddityError at that
    iteration. The sheet-metal K-factor defaults to 0.5.
    """
    selected = None if parts is None else [_product_id(p) for p in parts]
    handle = _manifest_handle(manifest, selected, k_factor)
    ids = handle.product_ids(selected)
    source = _os.fspath(path)
    for product_id in ids:
        yield product_id, _json.loads(handle.recognise(source, product_id))


__all__ += ["manifest", "recognise_product", "recognise_products"]
