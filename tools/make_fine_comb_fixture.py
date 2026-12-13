"""Regenerate tests/fixtures/fine_pitch_comb.step.gz with build123d (quiddity#700).

A 2 mm thick comb: rectangular through-openings, each 17 mm long, run in from one edge of a
24 mm deep plate. The committed fixture has eight 0.2 mm openings between 0.2 mm teeth, a
0.4 mm pitch: under the 0.5 mm absolute merge tolerance, so before #700 all eight readings
chained into one group and were dropped. Original synthetic Apache-2.0 geometry; no external
model is used.

Usage: uv run --no-project --python 3.12 --with build123d \
    python tools/make_fine_comb_fixture.py [output.step.gz [opening,opening,... tooth]]

With arguments it writes another comb for checking: the openings' widths, comma-separated,
and the tooth width between them, e.g. `out.step.gz 0.15,0.3,0.15,0.3 0.1`.
"""

import gzip
import sys
import tempfile
from pathlib import Path

from build123d import Align, Box, Location, export_step

FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
out = Path(sys.argv[1]) if len(sys.argv) > 1 else FIXTURES / "fine_pitch_comb.step.gz"
openings = [float(w) for w in sys.argv[2].split(",")] if len(sys.argv) > 2 else [0.2] * 8
tooth = float(sys.argv[3]) if len(sys.argv) > 3 else 0.2
DEPTH, LENGTH, T = 24.0, 17.0, 2.0

width = sum(openings) + tooth * (len(openings) + 1)
comb = Box(width, DEPTH, T, align=(Align.MIN, Align.MIN, Align.MIN))
x = tooth
for w in openings:
    # Each opening runs LENGTH in from the y = DEPTH edge, through the thickness.
    cut = Box(w, LENGTH + 1, T + 2, align=(Align.MIN, Align.MIN, Align.CENTER))
    comb = comb - cut.moved(Location((x, DEPTH - LENGTH, T / 2)))
    x += w + tooth

with tempfile.TemporaryDirectory() as tmp:
    step = Path(tmp) / "comb.step"
    export_step(comb, str(step))
    data = step.read_bytes()
with gzip.GzipFile(out, "wb", mtime=0) as f:
    f.write(data)
print(f"{out}: {len(openings)} openings, width {width:.3f}")
