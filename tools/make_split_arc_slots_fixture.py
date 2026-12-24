"""Original analytic round bar with three slots across it; no external model (#858).

Regenerate with: uv run --no-project --python 3.12 --with build123d \
    python tools/make_split_arc_slots_fixture.py
The bar is 37 across and 83 long, along x. Two slots, 7 wide and 9 deep and 12 wide and 6 deep, are
cut from the side its seam runs along, so the seam ends in the middle of each of their walls' arcs
and the file has every such arc in two pieces. The arcs of the third slot, 5 wide and 8 deep and a
quarter turn round, are whole.
"""
import gzip
import sys
from pathlib import Path

from build123d import *

out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "tests" / "fixtures" / "split_arcs"
RADIUS = 18.5


def slot(x, width, depth, turn):
    cutter = Box(width, 60, 20, align=(Align.CENTER, Align.CENTER, Align.MIN))
    return Rot(turn, 0, 0) * Pos(x, 0, RADIUS - depth) * cutter


bar = Rot(180, 0, 0) * Rot(0, 90, 0) * Cylinder(RADIUS, 83)
bar = bar - slot(-25, 7, 9, 0) - slot(3, 12, 6, 0) - slot(27, 5, 8, 90)
tmp = out / "split_arc_slots.tmp.step"
export_step(bar, str(tmp))
(out / "split_arc_slots.step.gz").write_bytes(gzip.compress(tmp.read_bytes(), mtime=0))
tmp.unlink()
