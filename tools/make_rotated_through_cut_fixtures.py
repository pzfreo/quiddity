"""A 19-sided through-cut, axis-aligned and under a generic rigid motion, with the prisms the
through-cut proof probes them with (#476).

Regenerate with the project's build123d environment:
    python -I tools/make_rotated_through_cut_fixtures.py
The part is tests/internal/prismatic_through_cuts.rs `control(19, false)`: stock -5..5 square,
z 0..10, a 19-sided through-hole of circumradius 2 with a vertex on +x, and an edge step over
x >= 0.5, z >= 7. The moved copy has that file's rigid-motion matrix (0.37 rad). Each tool is
the hole's section swept along its run over the part's box corners projected on the run, 4e-6
beyond at each end, as `prismatic_through_cuts` builds it. They sit in
tests/fixtures/rotated_through_cut, outside the named fixture set that whole-part tests and the
snapshot run over.
"""
import gzip
import math
from itertools import product
from pathlib import Path

from build123d import Box, Location, Plane, Polygon, Pos, export_step, extrude

out = Path(__file__).resolve().parents[1] / 'tests/fixtures/rotated_through_cut'
out.mkdir(exist_ok=True)
sides = 19
poly = [(2 * math.cos(math.tau * i / sides), 2 * math.sin(math.tau * i / sides))
        for i in range(sides)]
section = Polygon(*poly, align=None)
stock = Pos(0, 0, 5) * Box(10, 10, 10)
step = Pos(2.75 + 1, 0, 8.5 + 1) * Box(4.5 + 2, 12, 3 + 2)
part = stock - step - extrude(Pos(0, 0, -1) * section, amount=12)

s, c = math.sin(0.37), math.cos(0.37)
motion = [[c, 0, s, 123.456], [s * s, c, -s * c, -78.9], [-s * c, s, c * c, 41.3], [0, 0, 0, 1]]


def apply(m, p):
    return tuple(sum(m[r][k] * p[k] for k in range(3)) + m[r][3] for r in range(3))


def tool(m):
    """The section swept over the moved part's box, projected on the moved run."""
    run = tuple(m[r][2] for r in range(3))
    corners = [apply(m, (x, y, z)) for x, y, z in product((-5, 5), (-5, 5), (0, 10))]
    box = [(min(p[k] for p in corners), max(p[k] for p in corners)) for k in range(3)]
    ts = [sum(b[k] * run[k] for k in range(3)) for b in product(*box)]
    lo, hi = min(ts) - 4e-6, max(ts) + 4e-6
    # In the part's own frame: the run is z, and the moved origin projects to t0.
    t0 = sum(m[r][3] * run[r] for r in range(3))
    return Pos(0, 0, lo - t0) * extrude(section, amount=hi - lo)


identity = [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1]]
poses = {'base': identity, 'moved': motion}


def write_fixture(shape, name):
    path = out / (name + '.step')
    export_step(shape, str(path))
    path.with_suffix('.step.gz').write_bytes(gzip.compress(path.read_bytes(), mtime=0))
    path.unlink()


for name, m in poses.items():
    frame = Plane(origin=[m[r][3] for r in range(3)], x_dir=[m[r][0] for r in range(3)],
                  z_dir=[m[r][2] for r in range(3)])
    placed = lambda shape: Location(frame) * shape  # noqa: E731
    write_fixture(placed(part), f'through_cut_19_{name}')
    write_fixture(placed(tool(m)), f'through_cut_19_{name}_tool')
