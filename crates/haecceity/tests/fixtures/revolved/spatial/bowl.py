"""Builds bowl.step, the paraboloid r² = 8z with a radius-8 disk."""
from brep import plane, revolve, write

_, rim = revolve("PARABOLA", (2,), (0, 0), (8, 8))
plane(8, [rim])
write()
