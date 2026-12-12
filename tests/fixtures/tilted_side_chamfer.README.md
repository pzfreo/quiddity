# A chamfer on the top edge of a side tilted 2° in plan

Original synthetic Apache-2.0 fixture for quiddity#664, after the issue's reproduction. No
customer geometry is used. Written by build123d 0.14.0 (OpenCascade STEP writer), then
`gzip -9 -n`:

```python
import math
from build123d import Polygon, chamfer, export_step, extrude

deg = 2.0
pts = [(0, 0), (60, 0), (60, 60 - 60 * math.tan(math.radians(deg))), (0, 60)]
solid = extrude(Polygon(*pts, align=None), amount=20.0)
edge = max((e for e in solid.edges() if abs(e.center().Z - 20.0) < 1e-6),
           key=lambda e: e.center().Y)
part = chamfer(edge, length=3.0)
part.label = "tilted_side_chamfer"
export_step(part, "tilted_side_chamfer.step")
```

A 60 × 60 × 20 mm block whose +Y side is turned 2° about Z (from (0, 60) to
(60, 60 − 60 tan 2°)), with a 3 mm × 3 mm (45°) chamfer on that side's top edge. The run is
2° off the X axis, inside the old `chamfers` bevel tolerance (about 4°), which reported it
with box legs 5.097 / 3.0 mm. The expected record is one chamfer of 3.0 / 3.0 mm at 45°.
