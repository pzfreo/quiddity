"""The manifest facade compared with the Rust CLI on the assembly acceptance pack."""
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys

import pytest
import quiddity

ROOT = Path(__file__).resolve().parents[2]
ASSEMBLIES = sorted((ROOT / "tests/fixtures/ap242/assembly").glob("*.step"))
GRAMIL = Path(os.environ.get("QUIDDITY_GRAMIL", "/Users/paul/repos/gramil/dist/step"))


def inputs():
    paths = list(ASSEMBLIES)
    if GRAMIL.is_dir():
        paths.extend(sorted(GRAMIL.glob("*.step")))
    elif os.environ.get("QUIDDITY_GRAMIL_REQUIRED"):
        raise AssertionError("required gramil pack missing")
    return paths


def cli(*args):
    return subprocess.run([sys.executable, "-m", "quiddity", *map(str, args)], capture_output=True)


@pytest.mark.parametrize("path", inputs(), ids=lambda p: p.stem)
def test_manifest_product_and_iterator_match_rust(path, tmp_path):
    output = tmp_path / "manifest.json"
    m = quiddity.manifest(path)
    assert isinstance(m, dict)
    assert list(tmp_path.iterdir()) == []
    assert quiddity.manifest(path, out=output) == m
    native_manifest = tmp_path / "native.json"
    run = cli("manifest", path, "-o", native_manifest)
    assert run.returncode == 0, run.stderr
    assert json.loads(native_manifest.read_text(encoding="utf-8")) == m
    assert output.read_bytes() == native_manifest.read_bytes()
    results = tmp_path / "results"
    run = cli("recognise", path, "--manifest", native_manifest, "--out-dir", results)
    assert run.returncode == 0, run.stderr
    expected = {p["id"]: json.loads((results / "products" / f'{p["id"]}.json').read_text(encoding="utf-8")) for p in m["products"]}
    for product_id, result in expected.items():
        assert quiddity.recognise_product(path, m, product_id) == result
        assert quiddity.recognise_product(str(path), str(output), product_id) == result
    iterator = quiddity.recognise_products(path, output)
    assert iter(iterator) is iterator
    assert list(iterator) == list(expected.items())
    assert list(quiddity.recognise_products(path, m, parts=[])) == []
    selected = list(expected)[::2]
    assert list(quiddity.recognise_products(path, m, parts=reversed(selected))) == [(p, expected[p]) for p in selected]


def test_refusals_unknown_and_lazy_reads(tmp_path):
    path = tmp_path / "source.step"
    path.write_bytes(ASSEMBLIES[0].read_bytes())
    m = quiddity.manifest(path)
    with pytest.raises(ValueError, match="p999"):
        quiddity.recognise_product(path, m, "p999")
    with pytest.raises(ValueError, match="p999.*p998"):
        list(quiddity.recognise_products(path, m, parts=["p999", "p998"]))
    iterator = quiddity.recognise_products(path, m)
    first = next(iterator)
    assert first[0] == m["products"][0]["id"]
    # Removing the source after the first result proves this is not an eager result list.
    path.unlink()
    with pytest.raises(ValueError):
        next(iterator)


def test_a_damaged_product_is_refused_alone(tmp_path):
    path = tmp_path / "damaged.step"
    source = (ROOT / "tests/fixtures/ap242/assembly/assembly.step").read_text()
    path.write_text(source.replace("('',#979)", "('',$)"))
    m = quiddity.manifest(path)
    sound, damaged = m["products"]
    assert damaged["refused"] is True and "faces" not in damaged and "edge_count" not in damaged
    assert "refused" not in sound and len(sound["faces"]) == 13
    [refusal] = m["refusals"]
    assert refusal["products"] == [damaged["id"]] and refusal["damaged"] is True
    with pytest.raises(ValueError, match="#978 MANIFOLD_SOLID_BREP"):
        quiddity.recognise_product(path, m, damaged["id"])
    readable = [p["id"] for p in m["products"] if not p.get("refused")]
    [(product_id, result)] = quiddity.recognise_products(path, m, parts=readable)
    assert product_id == sound["id"] and result["document"]["face_count"] == 13


def test_compressed_stale_and_versions(tmp_path):
    path = tmp_path / "source.step"
    original = ASSEMBLIES[0].read_bytes()
    path.write_bytes(original)
    m = quiddity.manifest(path)
    p = m["products"][0]
    # Same-size valid name edit must refuse before geometry parsing.
    changed = bytearray(original)
    name = p["name"].encode()
    at = next(start + original[start:end].index(name) for start, end in p["ranges"] if name in original[start:end])
    changed[at] = ord("X") if changed[at] != ord("X") else ord("Y")
    path.write_bytes(changed)
    with pytest.raises(ValueError, match=f'{p["id"]}.*sha256 mismatch'):
        quiddity.recognise_product(path, m, p["id"])
    gz = tmp_path / "source.gz"
    gz.write_bytes(gzip.compress(original))
    compressed = quiddity.manifest(gz)
    assert compressed["source"]["compressed"] is True
    with pytest.raises(ValueError, match="compressed source"):
        quiddity.recognise_product(gz, compressed, p["id"])
    path.write_bytes(original)
    m["reader"]["haecceity"] = "another-version"
    with pytest.raises(ValueError, match="reader"):
        quiddity.recognise_product(path, m, p["id"])


def test_iterator_parses_one_native_manifest_and_keeps_it(tmp_path, monkeypatch):
    from quiddity import _native
    path = ASSEMBLIES[0]
    manifest_path = tmp_path / "manifest.json"
    m = quiddity.manifest(path, out=manifest_path)
    expected = list(quiddity.recognise_products(path, m))
    native = _native.ManifestHandle
    calls = []

    class Counted:
        def __new__(cls, text, *, k_factor=None):
            calls.append(("json", text))
            return native(text, k_factor=k_factor)

        @staticmethod
        def from_path(path, parts=None, *, k_factor=None):
            calls.append(("path", parts))
            return native.from_path(path, parts, k_factor=k_factor)

    monkeypatch.setattr(_native, "ManifestHandle", Counted)
    def no_python_file_read(*args, **kwargs):
        raise AssertionError("manifest paths must stream in Rust")
    monkeypatch.setattr(Path, "read_text", no_python_file_read)
    iterator = quiddity.recognise_products(path, manifest_path)
    first = next(iterator)
    manifest_path.unlink()
    assert [first, *iterator] == expected
    assert calls == [("path", None)]


def test_selected_path_skips_other_bodies_and_validates_every_id(tmp_path):
    path = ASSEMBLIES[0]
    m = quiddity.manifest(path)
    selected = m["products"][0]["id"]
    expected = quiddity.recognise_product(path, m, selected)
    other = m["products"][1]
    m["products"][1] = {"id": other["id"], "faces": "not a product"}
    manifest = tmp_path / "selected.json"
    manifest.write_text(json.dumps(m), encoding="utf-8")
    assert quiddity.recognise_product(path, manifest, selected) == expected
    assert list(quiddity.recognise_products(path, manifest, parts=[selected])) == [(selected, expected)]
    m["products"][1]["id"] = "../bad"
    manifest.write_text(json.dumps(m), encoding="utf-8")
    with pytest.raises(ValueError, match="invalid or duplicate"):
        quiddity.recognise_product(path, manifest, selected)
