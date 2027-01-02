"""Steps cut into the underside of a block: tests/fixtures/steps_from_below. Needs OCP.

usage: python tools/make_steps_from_below_fixtures.py
"""

import gzip
import pathlib
import re
import tempfile

from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakePolygon
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakePrism
from OCP.gp import gp_Pnt, gp_Vec
from OCP.ShapeUpgrade import ShapeUpgrade_UnifySameDomain
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Writer

OUT = pathlib.Path(__file__).parents[1] / "tests/fixtures/steps_from_below"


def box(x0, y0, z0, x1, y1, z1):
    return BRepPrimAPI_MakeBox(gp_Pnt(x0, y0, z0), gp_Pnt(x1, y1, z1)).Shape()


def less(shape, *cuts):
    for c in cuts:
        shape = BRepAlgoAPI_Cut(shape, c).Shape()
    one = ShapeUpgrade_UnifySameDomain(shape, True, True, False)
    one.Build()
    return one.Shape()


def two_steps(length):
    return less(box(0, 0, 0, length, 40, 58), box(-1, -1, -1, 19, 41, 20), box(-1, -1, -1, 26, 41, 16))


def bent_plate(length):
    """An outline in x and z, 30 mm wide along y: a plate with a wall up at one end and a foot down at the other."""
    wire = BRepBuilderAPI_MakePolygon()
    e = length
    for x, z in ((0, 13), (5, 13), (5, 10), (e - 6, 10), (e - 6, 0), (e, 0), (e, 16), (5, 16), (5, 40), (0, 40)):
        wire.Add(gp_Pnt(x, 0, z))
    wire.Close()
    return BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(wire.Wire()).Face(), gp_Vec(0, 30, 0)).Shape()


PARTS = {
    "stairs": less(box(0, 0, 0, 48, 30, 40), *(box(12 * k, -1, -1, 49, 31, 10 * k) for k in (1, 2, 3))),
    "two_steps_90": two_steps(90),
    "two_steps_91": two_steps(91),
    "bent_plate_66": bent_plate(66),
    "bent_plate_67": bent_plate(67),
}


def write(name, shape):
    writer = STEPControl_Writer()
    writer.Transfer(shape, STEPControl_AsIs)
    with tempfile.TemporaryDirectory() as folder:
        path = pathlib.Path(folder) / "part.step"
        writer.Write(str(path))
        text = re.sub(r"'\d{4}-\d\d-\d\dT[\d:]+'", "'2027-01-01T00:00:00'", path.read_text())
    text = re.sub(r"PRODUCT\('[^']*',(\s*)'[^']*'", rf"PRODUCT('steps_from_below_{name}',\1'steps_from_below_{name}'", text)
    (OUT / f"{name}.step.gz").write_bytes(gzip.compress(text.encode(), mtime=0))


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    for name, shape in PARTS.items():
        write(name, shape)
