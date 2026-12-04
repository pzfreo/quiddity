"""The control for tests/fixtures/ap242/no-solid/pmi_no_solid.stp: the same two dimensions on a
real solid, so that each shape aspect names faces of the part.

Regenerate with: uv run --no-project --python 3.12 --with build123d \
    python tools/make_pmi_no_solid_control.py

An 80 x 40 x 20 block (x 0..80, y 0..40, z 0..20) with a d10 through bore along z at x=50,
y=20. The PMI, AP242 edition 1 (written by hand after the export, as in pmi_no_solid.stp):
  "bore"      the bore's cylindrical face
  "left end"  the plane face at x=0
  "bore axis" a derived shape aspect from "bore"
  diameter 10 +0.05/-0.1 on "bore"; linear distance 50 from "left end" to "bore axis".
  datum A on a datum feature on the plane face at x=0; perpendicularity 0.02 of "bore" to A.
"""
import gzip
import re
import tempfile
from pathlib import Path

from build123d import Align, Box, Cylinder, Pos, export_step

block = Box(80, 40, 20, align=(Align.MIN, Align.MIN, Align.MIN))
block -= Pos(50, 20, 10) * Cylinder(5, 40)
block.label = "block"

with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp) / "control.step"
    export_step(block, str(out))
    text = out.read_text()

head, data = text.split("DATA;\n", 1)
data = data[: data.rindex("ENDSEC;")]
records = {
    int(m.group(1)): " ".join(m.group(2).split())
    for m in re.finditer(r"#(\d+)\s*=\s*(.*?);\s*(?=#\d+\s*=|$)", data, re.S)
}


def ids(pattern):
    return [i for i, r in records.items() if re.fullmatch(pattern, r)]


def refs(record):
    return [int(x) for x in re.findall(r"#(\d+)", record)]


def point(i):
    return [float(x) for x in re.search(r"\(([^()]*)\)\s*\)$", records[i]).group(1).split(",")]


(pds,) = ids(r"PRODUCT_DEFINITION_SHAPE\(.*")
(brep,) = ids(r"ADVANCED_BREP_SHAPE_REPRESENTATION\(.*")
(ctx,) = ids(r"\( GEOMETRIC_REPRESENTATION_CONTEXT\(3\).*")
(mm,) = ids(r"\( LENGTH_UNIT\(\) NAMED_UNIT\(\*\) SI_UNIT\(\.MILLI\.,\.METRE\.\) \)")


def face_on(surface_test):
    found = []
    for f in ids(r"ADVANCED_FACE\(.*"):
        surface = refs(records[f])[-1]
        if surface_test(records[surface]):
            found.append(f)
    assert len(found) == 1, found
    return found[0]


def left_plane(r):
    if not r.startswith("PLANE("):
        return False
    origin, axis, _ = refs(records[refs(r)[0]])
    return point(origin)[0] == 0.0 and [abs(c) for c in point(axis)] == [1.0, 0.0, 0.0]


bore_face = face_on(lambda r: r.startswith("CYLINDRICAL_SURFACE(") and r.endswith(",5.)"))
left_face = face_on(left_plane)

n = (max(records) // 100 + 1) * 100
pmi = f"""#{n}=SHAPE_ASPECT('bore','',#{pds},.T.);
#{n+1}=SHAPE_ASPECT('left end','',#{pds},.T.);
#{n+2}=DERIVED_SHAPE_ASPECT('bore axis','',#{pds},.F.);
#{n+3}=SHAPE_ASPECT_DERIVING_RELATIONSHIP('',$,#{n+2},#{n});
#{n+4}=GEOMETRIC_ITEM_SPECIFIC_USAGE('','',#{n},#{brep},#{bore_face});
#{n+5}=GEOMETRIC_ITEM_SPECIFIC_USAGE('','',#{n+1},#{brep},#{left_face});
#{n+10}=DIMENSIONAL_SIZE(#{n},'diameter');
#{n+11}=(LENGTH_MEASURE_WITH_UNIT()MEASURE_REPRESENTATION_ITEM()MEASURE_WITH_UNIT(LENGTH_MEASURE(10.),#{mm})REPRESENTATION_ITEM('nominal value'));
#{n+12}=SHAPE_DIMENSION_REPRESENTATION('',(#{n+11}),#{ctx});
#{n+13}=DIMENSIONAL_CHARACTERISTIC_REPRESENTATION(#{n+10},#{n+12});
#{n+14}=PLUS_MINUS_TOLERANCE(#{n+15},#{n+10});
#{n+15}=TOLERANCE_VALUE(#{n+16},#{n+17});
#{n+16}=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(-0.1),#{mm});
#{n+17}=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.05),#{mm});
#{n+20}=DIMENSIONAL_LOCATION('linear distance','',#{n+1},#{n+2});
#{n+21}=(LENGTH_MEASURE_WITH_UNIT()MEASURE_REPRESENTATION_ITEM()MEASURE_WITH_UNIT(LENGTH_MEASURE(50.),#{mm})REPRESENTATION_ITEM('nominal value'));
#{n+22}=SHAPE_DIMENSION_REPRESENTATION('',(#{n+21}),#{ctx});
#{n+23}=DIMENSIONAL_CHARACTERISTIC_REPRESENTATION(#{n+20},#{n+22});
#{n+30}=DATUM_FEATURE('datum feature A','',#{pds},.T.);
#{n+31}=GEOMETRIC_ITEM_SPECIFIC_USAGE('','',#{n+30},#{brep},#{left_face});
#{n+32}=DATUM('','',#{pds},.F.,'A');
#{n+33}=SHAPE_ASPECT_RELATIONSHIP('','',#{n+30},#{n+32});
#{n+34}=DATUM_REFERENCE_COMPARTMENT('',$,#{pds},.F.,#{n+32},$);
#{n+35}=DATUM_SYSTEM('A',$,#{pds},.F.,(#{n+34}));
#{n+36}=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.02),#{mm});
#{n+37}=PERPENDICULARITY_TOLERANCE('perpendicularity','',#{n+36},#{n},(#{n+35}));
"""

header = """ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Block with a bore, two semantic dimensions, a datum and a tolerance: control for pmi_no_solid.stp'),'2;1');
FILE_NAME('pmi_no_solid_control.step','2026-12-04T00:00:00',(''),(''),'tools/make_pmi_no_solid_control.py','','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));
ENDSEC;
DATA;
"""
body = data.replace(
    "'automotive_design',2000,", "'ap242_managed_model_based_3d_engineering',2014,"
).replace(
    "'core data for automotive mechanical design processes'",
    "'managed model based 3d engineering'",
)
step = header + body + pmi + "ENDSEC;\nEND-ISO-10303-21;\n"
target = (
    Path(__file__).resolve().parents[1]
    / "tests/fixtures/ap242/no-solid/pmi_no_solid_control.step.gz"
)
target.parent.mkdir(parents=True, exist_ok=True)
target.write_bytes(gzip.compress(step.encode(), compresslevel=9, mtime=0))
print(target, "bore face", bore_face, "left face", left_face, "pmi from", n)
