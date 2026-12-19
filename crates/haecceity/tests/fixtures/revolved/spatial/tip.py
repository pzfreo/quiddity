"""Builds tip.step, a 0.0001 mm high paraboloid with a circular rim."""
from math import sqrt

from brep import plane, revolve, write

h = 0.0001
_, rim = revolve("PARABOLA", (2,), (0, 0), (sqrt(8 * h), h))
plane(h, [rim])
write()
