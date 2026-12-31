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

from build123d import Align, Box, Cylinder, Location, export_step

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

comb = gzip.decompress((FIXTURES / "fine_pitch_comb.step.gz").read_bytes()).decode()
# The ends of the three teeth at one side.
comb = group(comb, [1110, 1978, 2082])
write("comb_three_teeth_as_one_face", named(comb, "comb_three_teeth_as_one_face"))
