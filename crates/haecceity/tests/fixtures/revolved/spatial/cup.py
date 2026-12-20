"""Builds cup.step, a paraboloid joined to a hemisphere by a flat annulus."""
from math import sqrt

from brep import band, emit, frame, parallel, plane, revolve, write

_, rim = revolve("PARABOLA", (2.5,), (0, 0), (sqrt(50), 5))
equator = parallel(5, 5)
plane(5, [rim], [-equator[1]])
centre = (0, 0, 5)
sphere = emit(f"SPHERICAL_SURFACE('',{frame(centre)},5.)")
arc = emit(f"CIRCLE('',{frame(centre, (0, -1, 0))},5.)")
band(sphere, arc, equator, parallel(0, 10))
write()
