"""Regenerate two slot fixtures in tests/fixtures with build123d (quiddity#708, #709).

`fine_pitch_obround.step.gz` (#708): a 2 mm plate with four obround through-slots, each
0.3 mm wide with its cap centres 10 mm apart, on a 0.45 mm pitch: finer than the 0.5 mm
absolute tolerance the end-cap matching used, so each slot's caps competed with its
neighbours' and every slot was dropped.

`split_wall_slots.step.gz` (#709): a 2 mm plate with four closed rectangular through-openings,
each 2 mm wide and 10 mm long between 1 mm teeth. Each opening is cut as four boxes with raw
Open CASCADE cuts (no face unification): its x-low half split at 30% of its length and its
x-high half at 60%, so each long wall is two coplanar faces split at a different point on each
side, and each end wall is two faces.

Original synthetic Apache-2.0 geometry; no external model is used.

Usage: uv run --no-project --python 3.12 --with build123d \
    python tools/make_split_slot_fixtures.py [output-directory]
"""

import gzip
import sys
import tempfile
from pathlib import Path

from build123d import Align, Box, Location, Shape, SlotCenterToCenter, export_step, extrude
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut

out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "tests" / "fixtures"
T = 2.0


def write(shape, name):
    with tempfile.TemporaryDirectory() as tmp:
        step = Path(tmp) / "part.step"
        export_step(shape, str(step))
        data = step.read_bytes()
    with gzip.GzipFile(out / name, "wb", mtime=0) as f:
        f.write(data)
    print(f"{out / name}: {len(shape.faces())} faces")


def through_box(x0, x1, y0, y1):
    return Box(x1 - x0, y1 - y0, T + 2, align=(Align.MIN, Align.MIN, Align.CENTER)).moved(
        Location((x0, y0, T / 2))
    )


# Four obround slots 0.3 wide, cap centres 10 apart along y, on a 0.45 pitch along x.
N, W, PITCH, L = 4, 0.3, 0.45, 10.0
plate = Box(PITCH * N + 2, 24, T, align=(Align.MIN,) * 3)
for i in range(N):
    x = 1 + PITCH * i + PITCH / 2
    plate = plate - extrude(SlotCenterToCenter(L, W).locate(Location((x, 12, -1), (0, 0, 90))), 4)
write(plate, "fine_pitch_obround.step.gz")

# Four closed openings 2 x 10 (y 3..13) between 1 mm teeth, long walls split unequally.
N, W, TOOTH, L, Y0 = 4, 2.0, 1.0, 10.0, 3.0
shape = Box(N * W + (N + 1) * TOOTH, 24, T, align=(Align.MIN,) * 3).wrapped
for i in range(N):
    x = TOOTH + i * (W + TOOTH)
    for (xa, xb), split in (((x, x + W / 2), 0.3), ((x + W / 2, x + W), 0.6)):
        for ya, yb in ((Y0, Y0 + split * L), (Y0 + split * L, Y0 + L)):
            cut = BRepAlgoAPI_Cut(shape, through_box(xa, xb, ya, yb).wrapped)
            cut.Build()
            shape = cut.Shape()
write(Shape.cast(shape), "split_wall_slots.step.gz")
