"""Recesses with a round cut in a wall (#714): tests/fixtures/cut_walls. Needs OCP.

usage: python tools/make_cut_wall_fixtures.py
"""

import gzip
import math
import pathlib
import re
import sys
import tempfile

from OCP.BRepAdaptor import BRepAdaptor_Curve
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakePolygon
from OCP.BRepFilletAPI import BRepFilletAPI_MakeChamfer, BRepFilletAPI_MakeFillet
from OCP.BRepPrimAPI import (
    BRepPrimAPI_MakeBox,
    BRepPrimAPI_MakeCone,
    BRepPrimAPI_MakeCylinder,
    BRepPrimAPI_MakePrism,
)
from OCP.gp import gp_Ax2, gp_Dir, gp_Pnt, gp_Vec
from OCP.ShapeUpgrade import ShapeUpgrade_UnifySameDomain
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Writer
from OCP.TopAbs import TopAbs_EDGE
from OCP.TopExp import TopExp
from OCP.TopoDS import TopoDS
from OCP.TopTools import TopTools_IndexedMapOfShape

OUT = pathlib.Path(__file__).parents[1] / "tests/fixtures/cut_walls"


def box(x0, y0, z0, x1, y1, z1):
    return BRepPrimAPI_MakeBox(gp_Pnt(x0, y0, z0), gp_Pnt(x1, y1, z1)).Shape()


def hole(x, y, d, half=None):
    """A cylinder along z right through, or the half of one that looks to x +1 or -1."""
    axis = gp_Ax2(gp_Pnt(x, y, -1), gp_Dir(0, 0, 1), gp_Dir(half or 1, 0, 0))
    size = (d / 2, 60) if half is None else (d / 2, 60, math.pi)
    return BRepPrimAPI_MakeCylinder(axis, *size).Shape()


def hexagon(x, y, across, z):
    """A hexagonal prism up from *z*, two of its sides across x."""
    wire = BRepBuilderAPI_MakePolygon()
    for i in range(6):
        a = math.radians(30 + 60 * i)
        r = across / math.sqrt(3)
        wire.Add(gp_Pnt(x + r * math.cos(a), y + r * math.sin(a), z))
    wire.Close()
    return BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(wire.Wire()).Face(), gp_Vec(0, 0, 20)).Shape()


def block(*cuts):
    shape = box(0, 0, 0, 15, 13, 20)
    for c in cuts:
        shape = BRepAlgoAPI_Cut(shape, c).Shape()
    return shape


def plate(*cuts):
    """A 40 x 30 x 24 block less *cuts*, each flat face in one piece."""
    shape = box(0, 0, 0, 40, 30, 24)
    for c in cuts:
        shape = BRepAlgoAPI_Cut(shape, c).Shape()
    one = ShapeUpgrade_UnifySameDomain(shape, True, True, False)
    one.Build()
    return one.Shape()


def less(shape, *cuts):
    for c in cuts:
        shape = BRepAlgoAPI_Cut(shape, c).Shape()
    return shape


def floor_edges(maker, shape, size, z):
    """*maker* (a fillet or a chamfer) on every edge at height *z*."""
    made = maker(shape)
    edges = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, TopAbs_EDGE, edges)
    for i in range(1, edges.Extent() + 1):
        edge = TopoDS.Edge_s(edges.FindKey(i))
        curve = BRepAdaptor_Curve(edge)
        ends = [curve.Value(t).Z() for t in (curve.FirstParameter(), curve.LastParameter())]
        if all(abs(e - z) < 1e-6 for e in ends):
            made.Add(size, edge)
    return made.Shape()


def pocket(y0, y1, floor=14, x0=5, x1=7):
    return box(x0, y0, floor, x1, y1, 21)


def turned(text):
    """Turned by 37 degrees about (1, 2, 3), moved and written with six decimals."""
    n = math.sqrt(14)
    x, y, z = 1 / n, 2 / n, 3 / n
    c, s = math.cos(math.radians(37)), math.sin(math.radians(37))
    k = 1 - c
    turn = [
        [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
        [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
        [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
    ]
    move = (12.3456789, -7.1234567, 3.9876543)

    def put(m):
        v = [float(a) for a in m[3].split(",")]
        if len(v) == 3:
            shift = move if m[1] == "CARTESIAN_POINT" else (0, 0, 0)
            v = [sum(a * b for a, b in zip(r, v)) + d for r, d in zip(turn, shift)]
        return f"{m[1]}({m[2]},({','.join(f'{a:.6f}' for a in v)}))"

    return re.sub(r"(CARTESIAN_POINT|DIRECTION)\s*\(('[^']*'),\s*\(([^()]*)\)\)", put, text)


PARTS = {
    "pocket": block(pocket(3, 10), hole(7, 6.5, 2)),
    "pocket_barely_cut": block(pocket(4.5, 7.5), hole(6.02, 6, 2)),
    "pocket_cut_in_both_walls": block(pocket(2, 11), hole(7, 4.5, 2), hole(5, 8.5, 2)),
    "pocket_cut_by_two_halves": block(
        pocket(3, 10), hole(7, 6.5, 2, 1), hole(7, 6.5, 2, -1)
    ),
    "pocket_floor_mostly_gone": block(pocket(5, 7, 19), hole(6.3, 6, 2.4)),
    "pocket_end_walls_cut": block(pocket(5, 7, 16), hole(6.3, 6, 2.4)),
    "channel": block(pocket(-1, 14), hole(7, 6.5, 2)),
    "through_slot": block(pocket(3, 10, -1), hole(7, 6.5, 2)),
    "land_left_between": block(
        pocket(1, 5), pocket(7, 11), hole(7, 6, 3.6), box(5, 4, 14, 5.1, 8, 21)
    ),
    "three_holes_one_at_a_corner": less(
        plate(box(12, 8, 14, 20, 24, 40)), hole(20, 11, 2), hole(20, 15, 2), hole(20, 22.5, 4)
    ),
    "round_floor": less(
        floor_edges(BRepFilletAPI_MakeFillet, plate(box(10, 7, 19, 22, 23, 40)), 1, 19), hole(22, 15, 4)
    ),
    "round_floor_below_the_cut": less(
        floor_edges(BRepFilletAPI_MakeFillet, plate(box(10, 7, 14, 18, 21, 40)), 1, 14), hole(19.6, 14, 4)
    ),
    "round_floor_countersunk": less(
        floor_edges(BRepFilletAPI_MakeFillet, plate(box(12, 8, 14, 20, 24, 40)), 1, 14),
        hole(20.8, 15, 3.3),
        BRepPrimAPI_MakeCone(gp_Ax2(gp_Pnt(20.8, 15, 22), gp_Dir(0, 0, 1)), 1.65, 3.65, 2).Shape(),
    ),
    "round_floor_counterbored": less(
        floor_edges(BRepFilletAPI_MakeFillet, plate(box(12, 8, 14, 20, 24, 40)), 1, 14),
        hole(20, 15, 3.3),
        BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(20, 15, 20), gp_Dir(0, 0, 1)), 3, 20).Shape(),
    ),
    "divided_across_the_cut": less(
        box(0, 0, 0, 40, 30, 24), box(8, 6, 18, 13, 22, 40), box(8, 6, 16, 13, 22, 18), hole(13, 14, 2)
    ),
    "opening_with_a_wall_mostly_gone": less(
        plate(box(15.5, 6.5, -1, 24, 17, 40)), hole(15.5, 11.5, 2), hole(18, 6.5, 2.4), hole(21, 6.5, 5)
    ),
    "staggered_holes": less(
        plate(box(12, 4, 18, 20.5, 26, 40), box(14, 2, 15, 20, 28, 40)), hole(20, 16, 4), hole(12, 18.5, 4)
    ),
    "small_divided_pocket": less(
        box(0, 0, 0, 40, 30, 24), box(8.676, 8.73, 22.5, 10.2, 11.52, 40), box(10.2, 8.73, 22.5, 11.768, 11.52, 40)
    ),
    "round_floor_square": less(
        floor_edges(BRepFilletAPI_MakeFillet, plate(box(10, 7, 16, 20, 17, 40)), 1, 16), hole(20, 12, 3)
    ),
    "hexagonal_pocket": plate(hexagon(20, 15, 14, 16), hole(27, 15, 3)),
    "small_round_floor": less(
        floor_edges(BRepFilletAPI_MakeFillet, plate(box(5, 3.5, 20, 7, 8.5, 40)), 0.3, 20), hole(7, 7.4, 2)
    ),
    "chamfered_floor": less(
        floor_edges(BRepFilletAPI_MakeChamfer, plate(box(12, 8, 14, 20, 24, 40)), 1, 14), hole(20, 15, 4)
    ),
    "narrow_chamfered_floor": less(
        floor_edges(BRepFilletAPI_MakeChamfer, plate(box(10, 7, 23, 10.6, 10, 40)), 0.25, 23), hole(10.9, 8.5, 1)
    ),
    "blind_slot": less(plate(box(12, -1, 12, 20, 20, 40)), hole(20, 10, 4)),
    "pocket_beside_a_groove": less(
        plate(box(20, 14, 6, 29, 26, 40), box(16, -1, 14, 20, 31, 40)), hole(24.5, 26, 3)
    ),
    "recess_across_a_groove": plate(box(20, 14, 20, 29, 23.5, 40), box(22.5, 6, 18, 25.5, 28, 40)),
    "two_keyways": block(hole(7, 6, 6), box(6, 1.5, 12, 8, 10.5, 21)),
}


def write(name, shape, change=lambda text: text):
    writer = STEPControl_Writer()
    writer.Transfer(shape, STEPControl_AsIs)
    with tempfile.TemporaryDirectory() as folder:
        path = pathlib.Path(folder) / "part.step"
        writer.Write(str(path))
        text = re.sub(r"'\d{4}-\d\d-\d\dT[\d:]+'", "'2027-01-01T00:00:00'", path.read_text())
    text = re.sub(r"PRODUCT\('[^']*',(\s*)'[^']*'", rf"PRODUCT('cut_walls_{name}',\1'cut_walls_{name}'", text)
    (OUT / f"{name}.step.gz").write_bytes(gzip.compress(change(text).encode(), mtime=0))


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    for name, shape in PARTS.items():
        write(name, shape)
    write("pocket_turned_6_decimals", PARTS["pocket"], turned)
    sys.exit(0)
