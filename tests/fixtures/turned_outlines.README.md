# Turned outlines whose faces are level with a cylinder's end

Original synthetic Apache-2.0 fixture for quiddity#880. No customer geometry is used.
Seven turned bodies 150 mm apart. In each, flat faces lie level with the end of a wider cylinder,
or an edge break away from it, so rounding used to decide whether they start a step:

1. to 3. a 95 mm rim with a 1 mm chamfer round a recess 1, 0.5 and 2 mm deep: one 5 mm step;
4. a floor 0.8 mm deep beside a 1.5 mm chamfer: the same;
5. a dished 80 mm flange with a sharp edge, level with the hub inside it: a 6 mm step;
6. a hub 0.5 mm proud of the rim round it: a step of its own;
7. a hub level with the sharp edge of the rim round it, where a 40 mm shaft starts.

Made with build123d 0.11.0, then compressed with gzip:

```python
from build123d import *
def turned(*points):
    return revolve(make_face(Plane.XZ * Polyline(*[(r, z) for r, z in points], close=True)), Axis.Z)
shaft = [(60, 5), (60, 13), (30, 13), (30, 58), (0, 58)]
def rim(depth):  # 95 x 5 with a 1 mm chamfer, and a recess round a 60 mm hub
    return turned((0, 0), (30, 0), (30, depth), (38, depth), (38, 0), (46.5, 0), (47.5, 1), (47.5, 5), *shaft)
parts = [
    rim(1), rim(0.5), rim(2),
    # a floor 0.8 mm deep beside a 1.5 mm chamfer
    turned((0, 0.8), (30, 0.8), (30, 0), (46, 0), (47.5, 1.5), (47.5, 5), *shaft),
    # a dished 80 mm flange with a sharp edge, level with the hub inside it, on a 20 mm shaft
    turned((0, 0), (20, 0), (20, 20), (40, 20), (40, 26), (25, 23), (15, 23), (15, 26), (10, 26), (10, 60), (0, 60)),
    # a hub 0.5 mm proud of the rim round it
    turned((0, 0), (50, 0), (50, 10), (45, 10), (45, 5), (15, 5), (15, 10.5), (0, 10.5)),
    # a hub level with the sharp edge of the rim round it, with a shaft on it
    turned((0, 0), (50, 0), (50, 10), (40, 5), (30, 5), (30, 10), (20, 10), (20, 50), (0, 50)),
]
export_step(Compound(children=[Pos(150 * i, 0, 0) * p for i, p in enumerate(parts)]), "turned_outlines.step")
```

The test is `faces_level_with_a_cylinders_end_read_the_same_in_every_position` in
`tests/internal/turned_steps.rs`.
