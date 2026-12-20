"""Build a 2,000-hole plate from the exported one-hole 100 x 60 x 10 block."""
import argparse
import gzip
import math
from pathlib import Path
import re

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path, nargs="?", default=root / "target/holes_plate.step")
out = parser.parse_args().output
source = root / "tests/fixtures/revisions/block_end_moved.old.step.gz"
with gzip.open(source, "rt") as f:
    header, data = f.read().split("DATA;\n")
records = {int(i): body for i, body in re.findall(r"#(\d+) = ([^;]+);", data)}
# The two face bounds (including planar and cylindrical pcurves), then
# the bore face with its seam edge used twice in opposite orientations.
hole = [*range(262, 293), *range(369, 395), *range(402, 429)]
template = {i: records.pop(i) for i in hole}
bounds = {262: [], 369: [], 402: []}
radius = 0.5
start = max(records) + 1
for row in range(40):
    for col in range(50):
        x, y = 2 * col + 1, 1.5 * row + 0.75
        ids = {n: start + j for j, n in enumerate(hole)}
        start += len(hole)

        def renumber(m):
            n = int(m[1])
            return f"#{ids[n]}" if n in ids else m[0]

        for i in bounds:
            bounds[i].append(f"#{ids[i]}")
        for i, body in template.items():
            if i in (267, 374, 410):
                body = body.replace("55.,30.", f"{x + radius},{y}")
            elif i in (271, 278, 284, 378, 385):
                body = body.replace("50.,30.", f"{x}.,{y}")
            elif i in (269, 276, 282, 376, 383):
                body = body.replace(",5.)", f",{radius})")

            records[ids[i]] = re.sub(r"#(\d+)", renumber, body)

for owner, item in [(213, 262), (342, 369), (16, 402)]:
    records[owner] = records[owner].replace(f"#{item}", ",".join(bounds[item]))
out.parent.mkdir(exist_ok=True)
with out.open("w") as f:
    f.write(header + "DATA;\n")
    for i, body in records.items():
        f.write(f"#{i} = {body};\n")
    f.write("ENDSEC;\nEND-ISO-10303-21;\n")
print(out, "expected 2006 faces, volume", (100 * 60 - 2000 * math.pi * radius**2) * 10)
