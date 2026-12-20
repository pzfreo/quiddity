"""Builds waist.step, a hyperboloid of one sheet between two radius-√32 rims."""
from math import sqrt

from brep import plane, revolve, write

r = sqrt(32)
bottom, top = revolve("HYPERBOLA", (4, 6), (r, -6), (r, 6), axial=False)
plane(-6, [-bottom], normal=(0, 0, -1))
plane(6, [top])
write()
