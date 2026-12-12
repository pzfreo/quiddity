# A tilted chamfer whose ends meet fillets

Original synthetic Apache-2.0 fixture for quiddity#673, after the issue's reproduction. No
customer geometry is used. Written by build123d 0.14.0 (OpenCascade STEP writer), then
`gzip -9 -n`:

```python
import math
from build123d import Axis, Polygon, chamfer, export_step, extrude, fillet

deg = 6.0
pts = [(0, 0), (60, 0), (60, 60 - 60 * math.tan(math.radians(deg))), (0, 60)]
solid = extrude(Polygon(*pts, align=None), amount=20.0)
edge = max((e for e in solid.edges() if abs(e.center().Z - 20.0) < 1e-6),
           key=lambda e: e.center().Y)
solid = chamfer(edge, length=3.0)
ends = [(0, 60), (60, 60 - 60 * math.tan(math.radians(deg)))]
corners = [e for e in solid.edges().filter_by(Axis.Z)
           if any(math.hypot(e.center().X - x, e.center().Y - y) < 1e-6 for x, y in ends)]
part = fillet(corners, radius=2.0)
part.label = "fillet_ended_chamfer"
export_step(part, "fillet_ended_chamfer.step")
```

A 60 × 60 × 20 mm block whose +Y side is turned 6° about Z (from (0, 60) to
(60, 60 − 60 tan 6°)), with a 3 mm × 3 mm (45°) chamfer on that side's top edge, and the two
vertical corner edges at the chamfer's ends filleted with a 2 mm radius. The bevel is bounded
by its two support edges, two short end edges and two elliptical edges where it meets the
fillets, so it is no plain quadrilateral; before #673 it was not found at all. The expected
record is one chamfer of 3.0 / 3.0 mm at 45°.
