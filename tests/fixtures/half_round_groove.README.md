# Half-round groove

Original synthetic Apache-2.0 fixture for quiddity#879. No customer geometry is used.
A 60 x 40 x 20 mm block with a round-bottomed groove 12 mm wide, open at one end: exactly half a
turn, so its measured sweep falls on either side of pi by rounding. Made with build123d 0.11.0:

```python
from build123d import *
A = (Align.CENTER, Align.CENTER, Align.MIN)
block = Box(60, 40, 20, align=A) - Pos(-20, 0, 20) * Rot(0, 90, 0) * Cylinder(6, 50)
export_step(block, "half_round_groove.step")
```

The test is `a_half_round_groove_is_a_profile_in_every_pose` in
`tests/internal/cylindrical_profiles.rs`.
