"""Builds cap.step, the upper sheet z²/9 - r²/16 = 1 from its pole to z = 6."""
from math import sqrt

from brep import plane, revolve, write

_, rim = revolve("HYPERBOLA", (3, 4), (0, 3), (sqrt(48), 6))
plane(6, [rim])
write()
