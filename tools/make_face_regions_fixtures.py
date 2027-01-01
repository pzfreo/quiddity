"""Regenerate tests/fixtures/face_regions/ (quiddity#986).

Some systems write faces that share a plane as one ADVANCED_FACE, though nothing joins them. The
shapes are made with build123d, or taken from this repository's own comb, and the faces are then
grouped in the STEP text: the first keeps its number and gets the others' bounds, the others leave
the shell. No edge or loop changes. Original synthetic Apache-2.0 geometry; no external model is
used.

Usage: python tools/make_face_regions_fixtures.py   (with build123d installed)
"""

import gzip
import re
import tempfile
from pathlib import Path

from build123d import (
    Align,
    Box,
    Cylinder,
    GeomType,
    Location,
    Rotation,
    chamfer,
    export_step,
    fillet,
)

FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
OUT = FIXTURES / "face_regions"
FACE = re.compile(r"#(\d+) = ADVANCED_FACE\('[^']*',\(([^)]*)\),#(\d+),\.(\w)\.\);")


def write(name, text):
    with gzip.GzipFile(OUT / f"{name}.step.gz", "wb", mtime=0) as f:
        f.write(text.encode())


def named(text, name):
    return re.sub(r"= PRODUCT\('[^']*',\s*'[^']*'", f"= PRODUCT('{name}','{name}'", text)


def group(text, faces):
    """*faces* (their #numbers) as one face: the first."""
    bounds = {int(m[1]): m[2] for m in FACE.finditer(text)}
    first, rest = faces[0], faces[1:]
    for bound in ",".join(bounds[f] for f in rest).split(","):
        text = text.replace(f"{bound} = FACE_OUTER_BOUND(", f"{bound} = FACE_BOUND(")
    text = text.replace(
        f"#{first} = ADVANCED_FACE('',({bounds[first]})",
        f"#{first} = ADVANCED_FACE('',({','.join(bounds[f] for f in faces)})",
    )
    shell = re.search(r"= CLOSED_SHELL\('',\(([^)]*)\)", text)
    kept = [f for f in re.findall(r"#\d+", shell[1]) if int(f[1:]) not in rest]
    text = text[: shell.start(1)] + ",".join(kept) + text[shell.end(1) :]
    for f in rest:
        text = re.sub(rf"#{f} = ADVANCED_FACE\([^;]*;\n", "", text)
    return text


def on_top(text, z):
    """The #numbers of the flat faces at height *z* that face up."""
    out = []
    for m in FACE.finditer(text):
        plane = re.search(rf"#{m[3]} = PLANE\('',#(\d+)\)", text)
        if not plane:
            continue
        place = re.search(rf"#{plane[1]} = AXIS2_PLACEMENT_3D\('',#(\d+),#(\d+)", text)
        at, axis = (
            [float(v) for v in re.search(rf"#{n} = \w+\('',\(([^)]*)\)\)", text)[1].split(",")]
            for n in place.groups()
        )
        up = axis[2] * (1 if m[4] == "T" else -1)
        if up > 0.9 and abs(at[2] - z) < 1e-9:
            out.append(int(m[1]))
    return out


def loop_edges(text, face):
    """How many edges the first loop of face *face* has."""
    bound = next(m[2] for m in FACE.finditer(text) if int(m[1]) == face).split(",")[0]
    loop = re.search(rf"{bound} = FACE_\w*BOUND\('',#(\d+)", text)[1]
    return re.search(rf"#{loop} = EDGE_LOOP\('',\(([^)]*)\)", text)[1].count("#")


def coplanar(text, wanted):
    """The flat faces that share a plane, where *wanted* takes its outward normal."""
    planes = {}
    for m in FACE.finditer(text):
        plane = re.search(rf"#{m[3]} = PLANE\('',#(\d+)\)", text)
        if not plane:
            continue
        place = re.search(rf"#{plane[1]} = AXIS2_PLACEMENT_3D\('',#(\d+),#(\d+)", text)
        at, axis = (
            [float(v) for v in re.search(rf"#{n} = \w+\('',\(([^)]*)\)\)", text)[1].split(",")]
            for n in place.groups()
        )
        axis = [round(v * (1 if m[4] == "T" else -1), 6) for v in axis]
        if wanted(axis):
            level = round(sum(a * b for a, b in zip(at, axis)), 6)
            planes.setdefault((*axis, level), []).append(int(m[1]))
    return [faces for faces in planes.values() if len(faces) > 1]


def exported(shape):
    with tempfile.TemporaryDirectory() as tmp:
        step = Path(tmp) / "shape.step"
        export_step(shape, str(step))
        # One statement to a line: the patterns here read whole ones.
        return re.sub(r"\n +", "", step.read_text())


def both(text, name, wanted):
    """*text* with each face for itself, and with the *wanted* coplanar ones as one."""
    write(f"{name}_apart", named(text, f"{name}_apart"))
    for faces in coplanar(text, wanted):
        text = group(text, faces)
    write(name, named(text, name))


def with_datums(text, faces):
    """A datum feature and its datum on each face: *faces* maps the letters to #numbers."""
    shape = re.search(r"#(\d+) = PRODUCT_DEFINITION_SHAPE", text)[1]
    model = re.search(r"#(\d+) = ADVANCED_BREP_SHAPE_REPRESENTATION", text)[1]
    n = max(int(i) for i in re.findall(r"^#(\d+) =", text, re.M))
    lines = []
    for letter, face in faces.items():
        lines += [
            f"#{n + 1} = DATUM_FEATURE('','',#{shape},.T.);",
            f"#{n + 2} = GEOMETRIC_ITEM_SPECIFIC_USAGE('','',#{n + 1},#{model},#{face});",
            f"#{n + 3} = DATUM('','',#{shape},.F.,'{letter}');",
            f"#{n + 4} = SHAPE_ASPECT_RELATIONSHIP('','',#{n + 1},#{n + 3});",
        ]
        n += 4
    # Datums on faces need AP242.
    text = re.sub(r"FILE_SCHEMA\(\('[^']*'\)\)", "FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'))", text)
    at = text.rindex("ENDSEC;")
    return text[:at] + "\n".join(lines) + "\n" + text[at:]


# A 36 x 28 x 14 mm block with an open pocket, 2 mm walls and floor, and in it a round post,
# 12 mm across, up to the top, with a 7 mm hole down its axis right through.
low = (Align.CENTER, Align.CENTER, Align.MIN)
block = Box(36, 28, 14, align=low) - Location((0, 0, 2)) * Box(32, 24, 14, align=low)
block = block + Location((3, 1, 0)) * Cylinder(6, 14, align=low)
block = block - Location((3, 1, -1)) * Cylinder(3.5, 16, align=low)
with tempfile.TemporaryDirectory() as tmp:
    step = Path(tmp) / "block.step"
    export_step(block, str(step))
    apart = step.read_text()
top = on_top(apart, 14.0)
assert len(top) == 2, top
write("open_pocket_with_post_apart", named(apart, "open_pocket_with_post_apart"))
write("open_pocket_with_post", named(group(apart, top), "open_pocket_with_post"))

# A 70 x 34 mm block, 22 mm high, with a step at 12 mm, and a flat blind hole, 9 mm across, from the
# top down to the step's level. Datum A is on the step, datum B on the hole's wall.
corner = (Align.MIN, Align.MIN, Align.MIN)
block = Box(70, 34, 22, align=corner) - Location((45, 0, 12)) * Box(25, 34, 10, align=corner)
block = block - Location((20, 15, 12)) * Cylinder(4.5, 10, align=low)
with tempfile.TemporaryDirectory() as tmp:
    step = Path(tmp) / "block.step"
    export_step(block, str(step))
    apart = step.read_text()
# The step's face first: it has one bound, and so has the floor, but the floor's is a circle.
edges = {f: loop_edges(apart, f) for f in on_top(apart, 12.0)}
stepped, floor = sorted(edges, key=lambda f: -edges[f])
assert edges[stepped] == 4 and edges[floor] == 1, edges
wall = next(int(m[1]) for m in FACE.finditer(apart) if f"#{m[3]} = CYLINDRICAL" in apart)
apart = with_datums(apart, {"A": stepped, "B": wall})
write("blind_hole_level_with_step_apart", named(apart, "blind_hole_level_with_step_apart"))
one = group(apart, [stepped, floor])
write("blind_hole_level_with_step", named(one, "blind_hole_level_with_step"))

# A 64 x 30 x 20 mm block with a slot from either end, 20 mm long, 10 mm wide and with a round
# bottom. The slots' side walls lie in line.
block = Box(64, 30, 20, align=corner)
for x in (-1, 44):
    block = block - Location((x, 10, 14)) * Box(21, 10, 7, align=corner)
    block = block - Location((x, 15, 14)) * Rotation(0, 90, 0) * Cylinder(5, 21, align=low)
both(exported(block), "round_slots_in_line", lambda n: abs(n[1]) == 1)


def bevels(count, radius):
    """A 100 mm long block whose upper edge is cut in four, *count* of the pieces bevelled."""
    block = Box(100, 40, 20, align=corner)
    for x in (30, 60, 80):
        block = block - Location((x, -1, 8)) * Box(6, 42, 20, align=corner)
    at = [(e, e.center()) for e in block.edges()]
    top = [(c.X, e) for e, c in at if abs(c.Y - 40) < 1e-6 and abs(c.Z - 20) < 1e-6]
    block = chamfer([e for _, e in sorted(top, key=lambda t: t[0])[:count]], 3)
    if radius:
        at = [(e, e.center()) for e in block.edges()]
        end = [e for e, c in at if abs(c.Y - 40) < 1e-6 and abs(c.X - 100) < 1e-6]
        block = fillet([e for e in end if abs(e.tangent_at(0.5).Z) > 0.9], radius)
    return exported(block)


# The fourth bevel is new in the second, and so is the rounding of the corner it ends at.
slanted = lambda n: n[1] > 0.1 and n[2] > 0.1
both(bevels(3, 0), "three_bevels_in_line", slanted)
both(bevels(4, 3), "four_bevels_in_line", slanted)

def round_a_corner(corner):
    """Three bevels in line on a 100 mm long block. With *corner* both uprights of the last piece
    are rounded, 8 mm, and its bevel goes on round them and along the sides."""
    block = Box(100, 40, 20, align=(Align.MIN,) * 3)
    for x in (30, 70):
        block = block - Location((x, -1, 8)) * Box(6, 42, 20, align=(Align.MIN,) * 3)
    near = lambda a, b: abs(a - b) < 1e-6
    if corner:
        at = [(e, e.center()) for e in block.edges()]
        ends = [e for e, c in at if near(c.Y, 40) and (near(c.X, 76) or near(c.X, 100))]
        block = fillet([e for e in ends if abs(e.tangent_at(0.5).Z) > 0.9], 8)
    top = [e for e in block.edges() if near(e.start_point().Z, 20) and near(e.end_point().Z, 20)]
    pick = [e for e in top if near(e.start_point().Y, 40) and near(e.end_point().Y, 40)]
    if corner:
        pick += [e for e in top if e.geom_type == GeomType.CIRCLE]
        for x in (76, 100):
            pick += [e for e in top if near(e.start_point().X, x) and near(e.end_point().X, x)]
    return exported(chamfer(pick, 3))


along = lambda n: slanted(n) and abs(n[0]) < 1e-6
both(round_a_corner(False), "bevels_before_rounding", along)
both(round_a_corner(True), "bevels_round_a_corner", along)



def bar(radius):
    """A 62 x 36 x 18 mm bar, its upper edge cut in two and bevelled, 2 mm. With *radius* both
    uprights of the first piece are rounded, and its bevel goes on round them."""
    block = Box(62, 36, 18, align=corner)
    block = block - Location((24, -1, 8)) * Box(6, 38, 11, align=corner)
    near = lambda a, b: abs(a - b) < 1e-6
    if radius:
        at = [(e, e.center()) for e in block.edges()]
        ends = [e for e, c in at if near(c.Y, 36) and (near(c.X, 0) or near(c.X, 24))]
        block = fillet([e for e in ends if abs(e.tangent_at(0.5).Z) > 0.9], radius)
    at = [(e, e.start_point(), e.end_point()) for e in block.edges()]
    top = [(e, a, b) for e, a, b in at if near(a.Z, 18) and near(b.Z, 18)]
    pick = [e for e, a, b in top if near(a.Y, 36) and near(b.Y, 36)]
    if radius:
        pick += [e for e, _, _ in top if e.geom_type == GeomType.CIRCLE]
        for x in (0, 24):
            pick += [e for e, a, b in top if near(a.X, x) and near(b.X, x)]
    return exported(chamfer(pick, 2))


# The bevels are one face, and so are the two tops.
level = lambda n: along(n) or n[2] == 1
both(bar(0), "bar_before_rounding", level)
both(bar(5), "bar_with_rounded_end", level)

# An 80 x 40 x 30 mm channel with 2 mm walls and a groove, 0.5 mm deep, down the inside of one.
channel = Box(80, 40, 2, align=corner)
for y in (0, 38):
    channel = channel + Location((0, y, 0)) * Box(80, 2, 30, align=corner)
channel = channel - Location((35, 1.5, 2)) * Box(10, 1, 30, align=corner)
both(exported(channel), "channel_with_a_groove", lambda n: abs(n[1]) == 1)

comb = gzip.decompress((FIXTURES / "fine_pitch_comb.step.gz").read_bytes()).decode()
# The ends of the three teeth at one side.
comb = group(comb, [1110, 1978, 2082])
write("comb_three_teeth_as_one_face", named(comb, "comb_three_teeth_as_one_face"))
