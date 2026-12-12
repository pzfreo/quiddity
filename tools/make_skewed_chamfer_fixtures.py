"""Write the #672 / #676 chamfers-between-faces-off-square STEP fixtures (build123d 0.14.0).

Original synthetic Apache-2.0 geometry; no external model. Each section lies in the YZ plane
and is extruded 60 mm along X, except the #676 block, whose +Y side is turned in plan.
"""

import gzip
import math
import tempfile
from pathlib import Path

import build123d as bd

H, W = 20.0, 60.0


def prism(pts):
    return bd.extrude(bd.Plane.YZ * bd.Polygon(*pts, align=None), amount=60.0)


def x_edge(solid, y, z):
    """The X-parallel edge nearest the section point (y, z)."""
    return min(
        (e for e in solid.edges() if abs(e.tangent_at(0.5).X) > 0.999),
        key=lambda e: math.hypot(e.center().Y - y, e.center().Z - z),
    )


def lean_in(deg):
    t = math.tan(math.radians(deg))
    return [(0, 0), (W, 0), (W - H * t, H), (0, H)]


def make_parts():
    # The +Y side leans in 25 degrees, top flat; its top edge chamfered 10 mm.
    pts = lean_in(25)
    yield "skewed_chamfer_lean_in", bd.chamfer(x_edge(prism(pts), *pts[2]), 10.0)

    # The top rises 30 degrees toward +Y, side vertical; the +Y top edge chamfered 0.5 mm.
    t = math.tan(math.radians(30))
    pts = [(0, 0), (W, 0), (W, H + W * t), (0, H)]
    yield "skewed_chamfer_tilt_up", bd.chamfer(x_edge(prism(pts), *pts[2]), 0.5)

    # Lean in 15 degrees; both top edges chamfered 3 mm, so the square support's far corner
    # is itself broken by a chamfer.
    pts = lean_in(15)
    s = prism(pts)
    yield "skewed_chamfer_broken_corner", bd.chamfer([x_edge(s, 0, H), x_edge(s, *pts[2])], 3.0)

    # Lean in 15 degrees; the square support's far corner filleted R2, the leaning side's top
    # edge chamfered 3 mm.
    s = bd.fillet(x_edge(prism(pts), 0, H), 2.0)
    yield "skewed_chamfer_fillet_corner", bd.chamfer(x_edge(s, *pts[2]), 3.0)

    # #676: a 60 x 60 x 20 block whose +Y side is turned 30 degrees in plan, every edge of
    # that side chamfered 2 mm.
    pts = [(0, 0), (60, 0), (60, 60 - 60 * math.tan(math.radians(30))), (0, 60)]
    s = bd.extrude(bd.Polygon(*pts, align=None), amount=20.0)
    side = max(
        s.faces().filter_by(lambda f: abs(f.normal_at().Z) < 1e-6),
        key=lambda f: f.center().Y + 0.001 * f.center().X,
    )
    yield "skewed_side_all_chamfered", bd.chamfer(side.edges(), 2.0)

    # A 60 x 40 x 20 block whose (+X, +Y) vertical corner is cut by two equal facets, at 45
    # degrees to each other, approximating an R8 round: not chamfers of each other.
    r = 8.0
    c = (60 - r + r * math.cos(math.radians(45)), 40 - r + r * math.sin(math.radians(45)))
    pts = [(0, 0), (60, 0), (60, 40 - r), c, (60 - r, 40), (0, 40)]
    yield "skewed_faceted_corner", bd.extrude(bd.Polygon(*pts, align=None), amount=20.0)


if __name__ == "__main__":
    fixtures = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
    with tempfile.TemporaryDirectory() as tmp:
        for name, part in make_parts():
            assert part.is_valid and len(part.solids()) == 1
            part.label = name
            step = Path(tmp) / f"{name}.step"
            bd.export_step(part, step)
            (fixtures / f"{name}.step.gz").write_bytes(gzip.compress(step.read_bytes(), mtime=0))
