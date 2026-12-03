"""Inclined 19-sided blind pocket, without and with bores below its floor (#470, #474).

Regenerate with the project's build123d environment:
    python tools/make_inclined_pocket_fixtures.py
Each part starts from tests/fixtures/golden_triangular_and_hex_pockets.step, cut a 15° facet
over x in [-20, 12] and sink a 19-sided blind pocket (circumradius 9, depth 6) normal to it.
The second part adds 16 Ø1.5 bores along x, in two rows parallel to the floor, whose walls
stay at least 1.25 mm below it. An all-planar probe under that floor has an axis-aligned box
reaching the bores, though the probe itself does not. The third keeps four of those bores, every
other one of the upper row: through the block along x, they lie along the integration lines of a
probe filling the block's outer walls (#474). They sit in tests/fixtures/inclined_pocket,
outside the named fixture set that whole-part tests and the snapshot run over.
"""
import gzip
import math
from pathlib import Path

from build123d import (Box, Cylinder, Location, Plane, Pos, RegularPolygon, Rot, Vector,
                       export_step, extrude, import_step)

fixtures = Path(__file__).resolve().parents[1] / 'tests/fixtures'
base = import_step(str(fixtures / 'golden_triangular_and_hex_pockets.step'))
out = fixtures / 'inclined_pocket'
tilt = math.radians(15)
n = Vector(0, -math.sin(tilt), math.cos(tilt))  # facet and pocket-axis normal, outward
e = Vector(0, math.cos(tilt), math.sin(tilt))  # in the facet, across the tilt
facet_pt = Vector(0, 0, 5)
# Remove everything above the plane through facet_pt over x in [-20, 12].
cutter = (Location(Plane(origin=facet_pt + Vector(-4, 0, 0), x_dir=(1, 0, 0), z_dir=n))
          * Pos(0, 0, 30) * Box(32, 200, 60))
part = base - cutter
mouth_c = facet_pt + e * (-5 / math.cos(tilt))
pl = Plane(origin=mouth_c, x_dir=(1, 0, 0), z_dir=n)
pocket = extrude(pl * RegularPolygon(9, 19), amount=-6)
pocket = pocket + extrude(pl * RegularPolygon(9, 19), amount=3)  # clear above the facet
pocket_part = part - pocket
floor_c = mouth_c - n * 6
r = 0.75


def bores_below(depths, slots):
    """The pocket part with Ø1.5 through bores along x, centred *depths* below the floor at
    *slots* of eight 3 mm steps across it."""
    bored = pocket_part
    for d in depths:
        for k in slots:
            c = floor_c - n * d + e * (-10.5 + 3.0 * k)
            assert d - r >= 1.18, d  # the wall's clearance below the floor plane
            bored = bored - Pos(0, c.Y, c.Z) * Rot(0, 90, 0) * Cylinder(r, 130)
    return bored


def write_fixture(shape, name):
    path = out / (name + '.step')
    export_step(shape, str(path))
    path.with_suffix('.step.gz').write_bytes(gzip.compress(path.read_bytes(), mtime=0))
    path.unlink()


write_fixture(pocket_part, 'inclined_polygon_pocket')
write_fixture(bores_below((2.0, 3.6), range(8)), 'inclined_polygon_pocket_bores_below')
write_fixture(bores_below((2.0,), range(0, 8, 2)), 'inclined_polygon_pocket_four_bores')
