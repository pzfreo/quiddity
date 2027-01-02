"""Steps and ramps whose wall is divided into faces (#714): tests/fixtures/divided_risers. Needs OCP.

usage: python tools/make_divided_riser_fixtures.py
"""

import gzip
import pathlib
import re
import tempfile

from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakePolygon
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakePrism
from OCP.gp import gp_Pnt, gp_Vec
from OCP.Bnd import Bnd_Box
from OCP.BRepBndLib import BRepBndLib
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Writer
from OCP.TopAbs import TopAbs_FACE
from OCP.TopExp import TopExp_Explorer

OUT = pathlib.Path(__file__).parents[1] / "tests/fixtures/divided_risers"


def box(x0, y0, z0, x1, y1, z1):
    return BRepPrimAPI_MakeBox(gp_Pnt(x0, y0, z0), gp_Pnt(x1, y1, z1)).Shape()


def prism(y0, y1, *section):
    """A section in x and z, swept along y."""
    wire = BRepBuilderAPI_MakePolygon()
    for x, z in section:
        wire.Add(gp_Pnt(x, y0, z))
    wire.Close()
    face = BRepBuilderAPI_MakeFace(wire.Wire()).Face()
    return BRepPrimAPI_MakePrism(face, gp_Vec(0, y1 - y0, 0)).Shape()


def cut(*tools):
    # Cut one by one and not unified, so that each cut leaves its own faces.
    shape = box(0, 0, 0, 40, 30, 60)
    for tool in tools:
        shape = BRepAlgoAPI_Cut(shape, tool).Shape()
    return shape


def upper(y0, y1):
    return prism(y0, y1, (16, 60), (24, 42), (41, 42), (41, 61), (16, 61))


def lower(y0, y1):
    return prism(y0, y1, (24, 42), (32, 24), (41, 24), (41, 42))


PARTS = {
    "two_steps": cut(box(-1, -1, 27, 14, 31, 61), box(28, -1, 43, 41, 31, 61)),
    "wall_across": cut(box(24, -1, 24, 41, 13, 61), box(24, 13, 24, 41, 31, 61)),
    "wall_along": cut(box(24, -1, 27, 41, 31, 61), box(24, -1, 24, 41, 31, 27)),
    "ramp_grid": cut(upper(-1, 13), upper(13, 31), lower(-1, 13), lower(13, 31)),
    "ramp_beside_a_wall": cut(upper(8, 22), lower(8, 22)),
    "two_floors": cut(box(24, -1, 24, 41, 13, 61), box(24, 13, 12, 41, 31, 61)),
    "wall_of_three_faces": cut(*(box(24, a, 24, 41, b, 61) for a, b in ((-1, 10), (10, 20), (20, 31)))),
    "slot_between": cut(box(24, -1, 24, 41, 31, 61), box(10, 12, 24, 24, 18, 61)),
    "pocket_flush_with_the_wall": cut(box(24, -1, 24, 41, 31, 61), box(24, 10, 10, 34, 20, 25)),
}


def group(text, first, other):
    """The faces *first* and *other* (their #numbers) as one face, the first, with both bounds."""
    face = re.compile(r"#(\d+) = ADVANCED_FACE\('[^']*',\(([^)]*)\),#\d+,\.\w\.\);\n")
    bounds = {int(m[1]): m[2] for m in face.finditer(text)}
    text = text.replace(f"{bounds[other]} = FACE_OUTER_BOUND(", f"{bounds[other]} = FACE_BOUND(")
    text = text.replace(f"({bounds[first]})", f"({bounds[first]},{bounds[other]})", 1)
    text = re.sub(rf"#{other} = ADVANCED_FACE\([^;]*;\n", "", text)
    return re.sub(rf",#{other}(?=[,)])", "", text, count=1)


def outer_regions(shape, text):
    """The first and last of the wall's three faces as one face with two regions."""
    at = {}
    faces = TopExp_Explorer(shape, TopAbs_FACE)
    k = 0
    while faces.More():
        bounds = Bnd_Box()
        BRepBndLib.AddOptimal_s(faces.Current(), bounds, False, False)
        x0, y0, _, x1, _, _ = bounds.Get()
        if abs(x0 - 24) < 1e-3 and abs(x1 - 24) < 1e-3:
            at[y0] = k
        k += 1
        faces.Next()
    shell = re.search(r"= CLOSED_SHELL\('',\(([^)]*)\)", text)
    numbers = [int(f[1:]) for f in re.findall(r"#\d+", shell[1])]
    wall = [numbers[at[y]] for y in sorted(at)]
    assert len(wall) == 3
    return group(text, wall[0], wall[2])


def write(name, shape, change=lambda shape, text: text):
    writer = STEPControl_Writer()
    writer.Transfer(shape, STEPControl_AsIs)
    with tempfile.TemporaryDirectory() as folder:
        path = pathlib.Path(folder) / "part.step"
        writer.Write(str(path))
        text = re.sub(r"'\d{4}-\d\d-\d\dT[\d:]+'", "'2027-01-01T00:00:00'", path.read_text())
    product = f"divided_risers_{name}"
    text = re.sub(r"PRODUCT\('[^']*',(\s*)'[^']*'", rf"PRODUCT('{product}',\1'{product}'", text)
    (OUT / f"{name}.step.gz").write_bytes(gzip.compress(change(shape, text).encode(), mtime=0))


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    for name, shape in PARTS.items():
        write(name, shape)
    write("wall_of_two_regions_and_a_face", PARTS["wall_of_three_faces"], outer_regions)
