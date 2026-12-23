# Rim with a recess as deep as its chamfer

Original synthetic Apache-2.0 fixture for quiddity#880. No customer geometry is used.
A 95 mm rim, 5 mm long with a 1 mm chamfer, on a 120 mm flange with a 60 mm shaft. An annular
recess 1 mm deep in the rim's face leaves a 60 mm hub; its floor is level with the end of the
rim's cylinder but does not reach the rim's radius. Made with build123d 0.11.0:

```python
from build123d import *
A = (Align.CENTER, Align.CENTER, Align.MIN)
rim = Cylinder(47.5, 5, align=A)
rim = chamfer(rim.edges().group_by(Axis.Z)[0], 1)
recess = Cylinder(38, 1, align=A) - Cylinder(30, 1, align=A)
part = rim - recess + Pos(0, 0, 5) * Cylinder(60, 8, align=A) + Pos(0, 0, 13) * Cylinder(30, 45, align=A)
export_step(part, "recessed_rim.step")
```

The test is `a_recess_level_with_the_rims_end_is_no_shoulder` in `tests/internal/turned_steps.rs`.
