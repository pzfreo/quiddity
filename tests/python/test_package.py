"""The installed wheel on committed STEP fixtures; no CAD Python dependency."""
import gzip
import hashlib
import importlib.metadata
import json
from math import radians
import os
from pathlib import Path
import re
import subprocess
import sys
import warnings
from collections import Counter

import pytest
import quiddity

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests" / "fixtures"
PLATE = FIXTURES / "filleted_plate_with_holes.step"


def cli(*args):
    return subprocess.run([sys.executable, "-m", "quiddity", *map(str, args)], capture_output=True)


@pytest.mark.parametrize("fixture", ["filleted_plate_with_holes.step", "turned_body_disc.step", "golden_oriented_slots.step"])
def test_recognise_matches_cli(fixture):
    path = FIXTURES / fixture
    data = quiddity.recognise(str(path))
    run = cli(path)
    assert run.returncode == 0, run.stderr
    assert data == json.loads(run.stdout)
    assert quiddity.recognise(path.read_bytes()) == data
    document = data["document"]
    assert document["schema_version"] == "quiddity-rust/recognition/7"
    assert document["coordinate_space"] == "file"
    assert document["source_sha256"] == hashlib.sha256(path.read_bytes()).hexdigest()
    assert document["records"]
    native_cli = os.environ.get("QUIDDITY_CLI")
    if native_cli:
        native = subprocess.run([native_cli, str(path)], capture_output=True, check=True)
        assert data == json.loads(native.stdout)


@pytest.mark.parametrize("framed", [False, True])
def test_evidence(framed):
    data = quiddity.evidence(PLATE.read_bytes(), framed=framed)
    assert data == quiddity.evidence(str(PLATE), framed=framed)
    assert data["schema_version"] == "quiddity-rust/evidence/2"
    assert data["coordinate_space"] == ("part" if framed else "file")
    assert (data["frame"] is not None) == framed
    assert len(data["face_sources"]) == data["face_count"]
    assert all(source["entity"] > 0 for source in data["face_sources"])
    assert data["features"]
    for feature in data["features"]:
        assert isinstance(feature["index"], int)
        assert isinstance(feature["family"], str)
        assert isinstance(feature["record"], dict)
        for faces in [feature["defining_faces"], feature["constituent_faces"], feature["host_faces"], *feature["instance_faces"]]:
            assert faces == sorted(set(faces))
            assert all(0 <= face < data["face_count"] for face in faces)
        assert all(0 <= member < len(data["features"]) for member in feature["members"])
    holes = [f for f in data["features"] if f["family"] == "holes"]
    assert holes
    for hole in holes:
        assert set(("bottom", "cbore", "spotface", "csink", "diameter", "axis", "location", "depth")) <= hole["record"].keys()
        assert hole["defining_faces"]
    run = cli("evidence", PLATE, *(["--framed"] if framed else []))
    assert run.returncode == 0, run.stderr
    assert json.loads(run.stdout) == data


def test_evidence_sources_name_step_entities():
    data = quiddity.evidence(str(PLATE))
    types = {row["id"]: row["types"] for row in quiddity.step_entities(str(PLATE))}
    (part,) = quiddity.parts(str(PLATE))["parts"]
    assert len(data["edge_sources"]) == part["edges"] and part["edges"] > 0
    assert len(data["face_sources"]) == part["faces"]
    assert all(types[source["entity"]] == ["ADVANCED_FACE"] for source in data["face_sources"])
    assert all(types[source["entity"]] == ["EDGE_CURVE"] for source in data["edge_sources"])
    assert len({source["entity"] for source in data["edge_sources"]}) == part["edges"]
    assert all(source["instance"] == 0 for source in data["edge_sources"])


@pytest.mark.parametrize("fixture", [PLATE, FIXTURES / "ap242/specify/assembly_plate_pin.step.gz"])
def test_parts_matches_cli(fixture):
    data = quiddity.parts(str(fixture))
    run = cli("parts", fixture)
    assert run.returncode == 0, run.stderr
    assert data == json.loads(run.stdout)
    assert data["format"] == "quiddity-parts"
    assert [p["part"] for p in data["parts"]] == list(range(len(data["parts"])))
    raw = fixture.read_bytes()
    assert quiddity.parts(gzip.decompress(raw) if fixture.suffix == ".gz" else raw) == data


@pytest.mark.parametrize("fixture,code", [("presentation-placement/plate.step.gz", 0), ("rules/invalid.stp", 1)])
def test_validate_matches_cli(fixture, code):
    path = FIXTURES / "ap242" / fixture
    data = quiddity.validate(str(path))
    run = cli("validate", path)
    assert run.returncode == code, run.stderr
    assert data == json.loads(run.stdout)
    assert data["valid"] == (code == 0) == (not data["violations"])
    raw = path.read_bytes()
    assert quiddity.validate(gzip.decompress(raw) if path.suffix == ".gz" else raw) == data


def test_solid_inertia_uses_the_signed_volume_and_parallel_axis():
    cube = FIXTURES / "ties/cube.step"
    centroidal = quiddity.solid_inertia(str(cube))
    assert centroidal["volume"] == pytest.approx(1000.0, rel=1e-12)
    assert centroidal["centroid"] == pytest.approx([0.0, 0.0, 0.0], abs=1e-12)
    i = 1000.0 * 200.0 / 12.0
    for row, expected in zip(centroidal["tensor"], [[i, 0, 0], [0, i, 0], [0, 0, i]], strict=True):
        assert row == pytest.approx(expected, rel=1e-12, abs=1e-10)
    shifted = quiddity.solid_inertia(cube.read_bytes(), point=(2.0, 3.0, -4.0))
    assert shifted["tensor"][0] == pytest.approx([i + 25000.0, -6000.0, 8000.0], rel=1e-12)
    assert quiddity.solid_inertia(str(cube), solid=1) is None


def test_solid_inertia_is_none_for_a_solid_missing_a_face():
    # The slot's back wall isn't in the file. Recognition still finds the slot.
    path = FIXTURES / "slot_without_back_wall.step"
    assert quiddity.solid_inertia(str(path)) is None
    assert quiddity.solid_inertia(path.read_bytes()) is None
    records = quiddity.recognise(str(path))["document"]["records"]
    assert [r["record_type"] for r in records].count("Slot") == 1


def test_step_entities_in_file_order():
    text = PLATE.read_bytes()
    rows = quiddity.step_entities(str(PLATE))
    assert rows == quiddity.step_entities(text)
    # An independent scan, with strings emptied (this fixture has no comments).
    data = re.sub(rb"'(?:[^']|'')*'", b"''", text[text.index(b"\nDATA;") + 6:text.rindex(b"ENDSEC;")])
    scanned = re.findall(rb"#(\d+)\s*=\s*([^;]*);", data)
    assert [row["id"] for row in rows] == [int(number) for number, _ in scanned]
    assert [row["refs"] for row in rows] == [[int(r) for r in re.findall(rb"#(\d+)", body)] for _, body in scanned]
    for row, (_, body) in zip(rows, scanned):
        if not body.lstrip().startswith(b"("):
            assert row["types"] == [re.match(rb"\s*(\w+)", body).group(1).decode()]
    assert ["GEOMETRIC_REPRESENTATION_CONTEXT", "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT",
            "GLOBAL_UNIT_ASSIGNED_CONTEXT", "REPRESENTATION_CONTEXT"] in [row["types"] for row in rows]
    # File order, not id order; complex leaves as written; a '#' in a string is no reference.
    small = b"""ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_NAME('','',(''),(''),'','','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));
ENDSEC;
DATA;
#5=CARTESIAN_POINT('#9;',(0.,0.,0.));
#2=( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );
#3=vertex_point('',#5);
#1=SHAPE_ASPECT('',(#5,#3),#3);
ENDSEC;
END-ISO-10303-21;
"""
    assert quiddity.step_entities(small) == [
        {"id": 5, "types": ["CARTESIAN_POINT"], "refs": []},
        {"id": 2, "types": ["LENGTH_UNIT", "NAMED_UNIT", "SI_UNIT"], "refs": []},
        {"id": 3, "types": ["VERTEX_POINT"], "refs": [5]},
        {"id": 1, "types": ["SHAPE_ASPECT"], "refs": [5, 3, 3]},
    ]


def test_framed_evidence_refusal():
    sphere = FIXTURES / "parts/frames/sphere.step"
    with pytest.raises(ValueError, match="no part frame"):
        quiddity.evidence(str(sphere), framed=True)


def test_anchor_and_fingerprints():
    anchor = quiddity.anchor(str(PLATE), 0)
    assert anchor == quiddity.anchor(PLATE.read_bytes(), 0)
    assert anchor["face"] == 0
    assert len(anchor["point"]) == 3 and len(anchor["uv"]) == 2
    fp = quiddity.fingerprints(str(PLATE))
    assert fp["fingerprint_version"] == "quiddity-rust/fingerprint/6"
    assert fp == quiddity.fingerprints(PLATE.read_bytes())
    assert fp == quiddity.recognise(str(PLATE))["fingerprints"]
    assert fp == json.loads(cli("fingerprints", PLATE).stdout)
    with pytest.raises(ValueError, match="out of range"):
        quiddity.anchor(str(PLATE), 100000)
    with pytest.raises(OverflowError):
        quiddity.anchor(str(PLATE), -1)


def test_anchors_batch_equals_single_calls():
    rows = quiddity.anchors(str(PLATE))
    assert len(rows) > 10
    assert rows == quiddity.anchors(PLATE.read_bytes())
    for face, row in enumerate(rows):
        assert row == quiddity.anchor(str(PLATE), face)
    picked = quiddity.anchors(str(PLATE), [3, 0, 3])
    assert [r["face"] for r in picked] == [3, 0, 3]
    assert picked == [rows[3], rows[0], rows[3]]
    assert quiddity.anchors(str(PLATE), []) == []
    with pytest.raises(ValueError, match="out of range"):
        quiddity.anchors(str(PLATE), [0, 100000])
    with pytest.raises(OverflowError):
        quiddity.anchors(str(PLATE), [-1])


def test_anchors_refused_face_row():
    open_step = FIXTURES / "unmeasured_face_open.step"
    with pytest.raises(ValueError) as why:
        quiddity.anchor(str(open_step), 6)
    (row,) = quiddity.anchors(str(open_step), [6])
    assert row == {"face": 6, "point": None, "uv": None, "refused": str(why.value)}


def test_integration_budget_round_trip():
    sheet = FIXTURES / "integration_budget_sheet.step.gz"
    plain = quiddity.recognise(str(sheet))
    assert quiddity.recognise(str(sheet), integration_budget=None) == plain
    assert "budget" not in plain["document"]
    # The B-spline sheet (face 2) takes far more work than the bore or the planes.
    budgeted = quiddity.recognise(gzip.decompress(sheet.read_bytes()), integration_budget=400_000)
    assert budgeted["document"]["budget"] == {"limit": 400_000, "refused_faces": [2], "count": 1, "frame_refused": True}
    (refusal,) = [r for r in budgeted["document"]["records"] if r["family"] == "integration_budget_refusals"]
    assert refusal["faces"] == [2] and refusal["parameters"]["reason"] == "integration_budget"
    run = cli(sheet, "--integration-budget", 400_000)
    assert run.returncode == 0, run.stderr
    assert json.loads(run.stdout)["document"]["budget"] == budgeted["document"]["budget"]
    evidence = quiddity.evidence(str(sheet), integration_budget=400_000)
    assert evidence["budget"]["refused_faces"] == [2]
    assert quiddity.fingerprints(str(sheet), integration_budget=400_000) == budgeted["fingerprints"]
    assert quiddity.fingerprints(str(sheet)) == quiddity.fingerprints(str(sheet), integration_budget=None)


def test_k_factor_sets_bend_allowance():
    path = FIXTURES / "sheet-metal/coaxial-flanges.step.gz"
    result = quiddity.recognise(str(path), k_factor=0.45)
    (sheet,) = result["sheet_metal_bodies"]
    assert sheet["flat_pattern"]["k_factor"] == 0.45
    assert len(sheet["bends"]) == 4
    for bend in sheet["bends"]:
        expected = radians(bend["angle_degrees"]) * (bend["inner_radius"] + 0.45 * sheet["thickness"])
        assert bend["bend_allowance"] == pytest.approx(expected, rel=0, abs=1e-9)


def test_correspond():
    before = gzip.decompress((FIXTURES / "revisions/hole_moved.old.step.gz").read_bytes())
    after = gzip.decompress((FIXTURES / "revisions/hole_moved.new.step.gz").read_bytes())
    result = quiddity.correspond(before, after)
    assert result == json.loads(cli("correspond", FIXTURES / "revisions/hole_moved.old.step.gz", FIXTURES / "revisions/hole_moved.new.step.gz").stdout)
    assert result["features"]
    assert result["verdict"] == "changed"


def test_correspond_takes_fingerprints_json_or_a_recognition_result():
    old = FIXTURES / "revisions/hole_moved.old.step.gz"
    new = FIXTURES / "revisions/hole_moved.new.step.gz"
    expected = quiddity.correspond(str(old), str(new))
    stored = quiddity.fingerprints(str(old))
    recognition = quiddity.recognise(str(new))
    # A revision is the dict a call returned, or its JSON text.
    assert quiddity.correspond(stored, str(new)) == expected
    assert quiddity.correspond(json.dumps(stored), str(new)) == expected
    assert quiddity.correspond(json.dumps(stored).encode(), recognition) == expected
    assert quiddity.correspond(json.dumps(stored).encode(), json.dumps(recognition)) == expected
    # Saved recognition/6 results carry /5 fingerprints.
    previous = quiddity.recognise(str(old))
    previous["document"]["schema_version"] = "quiddity-rust/recognition/6"
    previous["fingerprints"]["fingerprint_version"] = "quiddity-rust/fingerprint/5"
    assert quiddity.correspond(previous, recognition)["verdict"] == "changed"
    same = quiddity.correspond(stored, stored)
    assert same["verdict"] == "unchanged"


def test_capabilities_version_and_console_script():
    assert quiddity.__version__ == "0.7.8-rc.1"
    assert not importlib.metadata.requires("quiddity")
    assert importlib.metadata.metadata("quiddity")["Requires-Python"] == ">=3.11"
    caps = quiddity.capabilities()
    assert caps["evidence"] == "quiddity-rust/evidence/2"
    assert caps["fingerprints"] == "quiddity-rust/fingerprint/6"
    assert caps["pmi_json_import"] is True
    assert caps == json.loads(cli("capabilities").stdout)
    executable = Path(sys.executable).parent / ("quiddity.exe" if os.name == "nt" else "quiddity")
    run = subprocess.run([str(executable), "--help"], capture_output=True)
    assert run.returncode == 0 and b"Usage: quiddity" in run.stdout and b"\n  evidence " in run.stdout
    assert cli("evidence").returncode == 2


@pytest.mark.parametrize("input", [b"", b"this is not STEP", (FIXTURES / "broken/empty_data.step").read_bytes(), str(FIXTURES / "does-not-exist.step")])
@pytest.mark.parametrize("operation", [quiddity.recognise, quiddity.evidence, quiddity.fingerprints, lambda step: quiddity.anchor(step, 0), lambda step: quiddity.correspond(step, str(PLATE))])
def test_refusals(input, operation):
    with pytest.raises(ValueError, match=r".+"):
        operation(input)


def test_input_type_refused():
    with pytest.raises(TypeError, match="str path or STEP bytes"):
        quiddity.recognise(object())


def test_nist_ctc_counts():
    corpus = os.environ.get("QUIDDITY_CORPUS")
    if not corpus:
        if os.environ.get("QUIDDITY_CORPUS_REQUIRED"):
            pytest.fail("QUIDDITY_CORPUS_REQUIRED requires QUIDDITY_CORPUS")
        pytest.skip("set QUIDDITY_CORPUS for NIST CTC counts")
    # The caller-space family counts from recognition_evidence.json.gz at ce7ed62a,
    # before the full replay snapshots were retired in d3e9cc30. The corpus summary
    # counts published records, which merge some of these families.
    cases = {
        "nist/nist_ctc_01_asme1_rd.stp": {
            "blends": 3, "chamfers": 3, "fillet_chains": 36, "fillet_groups": 5, "fillets": 36,
            "hole_patterns": 2, "holes": 10, "oriented_chamfers": 4, "plates": 1,
            "polygonal_bosses": 1, "section_recesses": 4, "slots": 2, "step_levels": 5,
        },
        "nist/nist_ctc_02_asme1_rc.stp": {
            "blends": 3, "fillet_chains": 65, "fillet_groups": 8, "fillets": 113,
            "freeform_surfaces": 34, "hole_patterns": 13, "holes": 85, "section_recesses": 8,
            "step_levels": 21,
        },
        "nist/nist_ctc_03_asme1_rc.stp": {
            "blends": 8, "chamfers": 6, "fillet_chains": 19, "fillet_groups": 5, "fillets": 19,
            "hole_patterns": 3, "holes": 15, "risers": 2, "section_recesses": 4, "slots": 2,
            "step_levels": 3, "thin_wall_bodies": 1,
        },
        "nist/nist_ctc_04_asme1_rd.stp": {
            "blends": 3, "chamfers": 8, "fillet_chains": 42, "fillet_groups": 10, "fillets": 130,
            "hole_patterns": 12, "holes": 56, "oriented_chamfers": 4, "risers": 2,
            "section_recesses": 4, "slots": 6, "step_levels": 24,
        },
        "nist/nist_ctc_05_asme1_rd.stp": {
            "blends": 3, "chamfers": 4, "fillet_chains": 14, "fillet_groups": 2, "fillets": 20,
            "flats": 4, "freeform_surfaces": 9, "hole_patterns": 2, "holes": 21,
            "section_recesses": 6, "step_levels": 13, "turned_steps": 3,
        },
    }
    assert len(cases) == 5
    for file, expected in cases.items():
        actual = quiddity.evidence(str(Path(corpus) / file))
        assert Counter(feature["family"] for feature in actual["features"]) == expected, file
        recognised = quiddity.recognise(str(Path(corpus) / file))
        assert recognised["document"]["face_count"] == actual["face_count"]


def test_helical_spring_record():
    data = quiddity.recognise(str(FIXTURES / "helical_springs/segmented.step.gz"))
    spring, = data["helical_springs"]
    assert spring["wire_diameter"] == pytest.approx(1.5)
    assert spring["mean_diameter"] == pytest.approx(24)
    assert spring["pitch"] == pytest.approx(4)
    assert spring["active_coils"] is None
    assert "unknown" in spring["active_coils_basis"]
    records = [r for r in data["document"]["records"] if r["family"] == "helical_springs"]
    record, = records
    assert record["record_type"] == "HelicalSpring"
    assert record["faces"] == spring["faces"]
    assert record["evidence_status"] == "verified"
    assert not data["holes"] and not data["bosses"] and not data["fillets"]


@pytest.mark.parametrize("fixture", [
    "golden_simple_through_hole_no_bounds.step", "kissing_cylinders_knife_no_bounds.step",
    *[f"golden_complex_{case}.step" for case in [
        "loop_edges", "bound_loop", "oriented_edge", "inner_bound",
        "outer_bound", "edge_element", "face_surface",
    ]],
])
@pytest.mark.parametrize("operation", [
    quiddity.recognise, quiddity.evidence, quiddity.fingerprints,
    quiddity.recognise_with_evidence,
])
def test_boundless_face_is_refused(fixture, operation):
    owner, slot = {
        "loop_edges": ("EDGE_LOOP", "edge_list"),
        "bound_loop": ("FACE_BOUND", "bound"),
        "oriented_edge": ("EDGE_LOOP", "edge_list"),
        "inner_bound": ("ADVANCED_FACE", "bounds"),
        "outer_bound": ("ADVANCED_FACE", "bounds"),
        "edge_element": ("ORIENTED_EDGE", "edge_element"),
        "face_surface": ("ADVANCED_FACE", "face_geometry"),
    }.get(fixture.removeprefix("golden_complex_").removesuffix(".step"), ("ADVANCED_FACE", "bounds"))
    with pytest.raises(ValueError, match=f"NonstandardReference: {owner}: '{slot}' references"):
        operation((FIXTURES / "broken" / fixture).read_bytes())


def test_internal_panic_is_an_exception():
    # CI also builds a dedicated fault-injection extension. Release wheels do
    # not contain the hook; the required test build must not silently skip it.
    from quiddity import _native
    if not hasattr(_native, "_test_panic"):
        assert os.environ.get("QUIDDITY_TEST_PANIC") != "1", "build with --features test-panic"
        return
    for kind, message in enumerate(["forced internal panic", "forced owned panic", "non-string panic payload"]):
        try:
            _native._test_panic(kind)
        except Exception as error:
            assert type(error) is quiddity.QuiddityError
            assert str(error) == f"internal: {message}"
        else:
            pytest.fail("internal panic did not raise QuiddityError")


ASSEMBLY = FIXTURES / "ap242/specify/assembly_plate_pin.step.gz"


def test_a_part_of_an_assembly_is_read_in_its_own_frame_and_numbering():
    listed = quiddity.parts(str(ASSEMBLY))["parts"]
    assert len(listed) > 1
    for entry in listed:
        n = entry["part"]
        whole = quiddity.recognise(str(ASSEMBLY), part=n)
        # The face count and numbering are the part's own (`quiddity parts`, Specify's read_part).
        assert whole["document"]["face_count"] == entry["faces"]
        evidence = quiddity.evidence(str(ASSEMBLY), part=n)
        assert len(evidence["face_sources"]) == entry["faces"]
        rows = quiddity.anchors(str(ASSEMBLY), part=n)
        assert [row["face"] for row in rows] == list(range(entry["faces"]))
        # "pN" and N name the same part, whatever the call.
        assert quiddity.recognise(str(ASSEMBLY), part=f"p{n}") == whole
        assert quiddity.recognise(str(ASSEMBLY), part=str(n)) == whole
        assert quiddity.evidence(str(ASSEMBLY), part=f"p{n}") == evidence
        assert quiddity.anchors(str(ASSEMBLY), part=f"p{n}") == rows
        assert quiddity.anchor(str(ASSEMBLY), 0, part=n) == quiddity.anchor(str(ASSEMBLY), 0, part=f"p{n}") == rows[0]
        fp = quiddity.fingerprints(str(ASSEMBLY), part=n)
        assert fp == whole["fingerprints"] == quiddity.fingerprints(str(ASSEMBLY), part=f"p{n}")
        # The same through the CLI.
        run = cli(ASSEMBLY, "--part", f"p{n}")
        assert run.returncode == 0, run.stderr
        assert json.loads(run.stdout) == whole


def test_part_is_refused_when_absent_or_malformed():
    count = len(quiddity.parts(str(ASSEMBLY))["parts"])
    for bad in (count, f"p{count}"):
        with pytest.raises(quiddity.QuiddityError, match="no part") as why:
            quiddity.recognise(str(ASSEMBLY), part=bad)
        assert why.value.code == "bad_request"
    for bad in ("seven", "p", -1):
        with pytest.raises(quiddity.QuiddityError) as why:
            quiddity.fingerprints(str(ASSEMBLY), part=bad)
        assert why.value.code == "bad_request"
    with pytest.raises(TypeError):
        quiddity.recognise(str(ASSEMBLY), part=1.5)
    with pytest.raises(TypeError):
        quiddity.recognise(str(ASSEMBLY), part=True)


def test_correspond_parts():
    expected = quiddity.correspond(str(ASSEMBLY), str(ASSEMBLY), part=1)
    assert expected["verdict"] == "unchanged"
    assert quiddity.correspond(str(ASSEMBLY), str(ASSEMBLY), old_part="p1", new_part=1) == expected
    stored = quiddity.fingerprints(str(ASSEMBLY), part=1)
    assert quiddity.correspond(stored, str(ASSEMBLY), new_part="p1") == expected
    with pytest.raises(quiddity.QuiddityError, match="both") as why:
        quiddity.correspond(str(ASSEMBLY), str(ASSEMBLY), part=1, old_part=1)
    assert why.value.code == "bad_request"
    with pytest.raises(quiddity.QuiddityError, match="already made") as why:
        quiddity.correspond(stored, str(ASSEMBLY), part=1)
    assert why.value.code == "bad_request"


def test_errors_are_quiddity_errors_with_serve_codes():
    assert issubclass(quiddity.QuiddityError, ValueError)
    cases = [
        (lambda: quiddity.recognise(str(FIXTURES / "does-not-exist.step")), "unreadable"),
        (lambda: quiddity.recognise(b"this is not STEP"), "broken_step"),
        (lambda: quiddity.anchor(str(PLATE), 100000), "bad_request"),
        (lambda: quiddity.correspond("{}", str(PLATE)), "bad_document"),
        (lambda: quiddity.recognise_with_evidence(str(FIXTURES / "nope.step")), "unreadable"),
        (lambda: quiddity.step_entities(str(FIXTURES / "nope.step")), "unreadable"),
        (lambda: quiddity.step_entities(b"garbage"), "broken_step"),
        (lambda: quiddity.recognise_with_evidence(b"garbage"), "broken_step"),
        (lambda: quiddity.parts(b"garbage"), "broken_step"),
    ]
    for call, code in cases:
        with pytest.raises(quiddity.QuiddityError) as why:
            call()
        assert why.value.code == code, why.value
        with pytest.raises(ValueError):
            call()


UNREAD = FIXTURES / "broken" / "unresolved_surface.step"


@pytest.mark.parametrize(
    "call",
    [
        quiddity.recognise,
        quiddity.recognise_with_evidence,
        quiddity.evidence,
        quiddity.fingerprints,
        lambda step: quiddity.correspond(step, step),
    ],
)
def test_a_face_that_could_not_be_read_is_told(call):
    for step in (str(UNREAD), UNREAD.read_bytes()):
        with pytest.warns(UserWarning, match=r"geometry did not resolve \(faces \[1\], edges \[\]\)") as told:
            call(step)
        assert len(told) == 1, [str(w.message) for w in told]
        assert told[0].filename == __file__, "told at the caller"


def test_a_part_read_whole_is_told_nothing(recwarn):
    for call in (quiddity.recognise, quiddity.recognise_with_evidence, quiddity.evidence, quiddity.fingerprints):
        call(str(PLATE))
    assert not recwarn.list


@pytest.mark.parametrize("command", [[], ["evidence"], ["fingerprints"]])
def test_the_command_line_tells_of_a_face_that_could_not_be_read(command):
    run = cli(*command, UNREAD)
    assert run.returncode == 0 and json.loads(run.stdout)
    assert b"geometry did not resolve (faces [1], edges [])" in run.stderr
    assert b"did not resolve" not in cli(*command, PLATE).stderr


REGIONS = FIXTURES / "face_regions"


def told(call):
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        call()
    return [str(w.message) for w in caught]


def test_a_split_face_is_told_by_every_call():
    path = REGIONS / "open_pocket_with_post.step.gz"
    for call in [quiddity.recognise, quiddity.recognise_with_evidence, quiddity.evidence, quiddity.fingerprints]:
        messages = told(lambda: call(str(path)))
        assert len(messages) == 1, messages
        assert "face 2: its loops bound 2 separate regions" in messages[0]
    assert len(told(lambda: quiddity.correspond(str(path), str(path)))) == 1
    other = REGIONS / "comb_three_teeth_as_one_face.step.gz"
    assert len(told(lambda: quiddity.correspond(str(path), str(other)))) == 2
    run = cli("evidence", path)
    assert run.returncode == 0 and b"2 separate regions" in run.stderr


@pytest.mark.filterwarnings("ignore::UserWarning")
def test_stored_fingerprints_keep_the_regions():
    """A bevel's continuation in a face of several is the same from STEP and from JSON."""
    old, new = (REGIONS / f"bevels_{n}.step.gz" for n in ["before_rounding", "round_a_corner"])
    expected = quiddity.correspond(str(old), str(new))
    assert len(expected["continuations"]) == 1
    a, b = quiddity.fingerprints(str(old)), quiddity.fingerprints(str(new))
    assert "regions" in a and "regions" not in quiddity.fingerprints(str(PLATE))
    forms = [lambda d: d, json.dumps, lambda d: json.dumps(d).encode()]
    for form in forms:
        assert quiddity.correspond(form(a), str(new)) == expected
        assert quiddity.correspond(str(old), form(b)) == expected
        assert quiddity.correspond(form(a), form(b)) == expected
    a["regions"]["faces"].pop()
    with pytest.raises(quiddity.QuiddityError):
        quiddity.correspond(a, str(new))
