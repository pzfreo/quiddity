"""Builds block.step, a square block topped by the band 10 ≤ z ≤ 12.5 of r² = 8z."""
from math import sqrt

from brep import Z, direction, edge, emit, face, frame, plane, point, revolve, vertex, write


def line(a, b, start, tangent):
    vector = emit(f"VECTOR('',{direction(tangent)},1.)")
    return edge(a, b, emit(f"LINE('',{point(start)},{vector})"))


foot, rim = revolve("PARABOLA", (2,), (sqrt(80), 10), (10, 12.5))
plane(12.5, [rim])
corners = [(-10, -10), (10, -10), (10, 10), (-10, 10)]
bottom = [vertex((x, y, 0)) for x, y in corners]
top = [vertex((x, y, 10)) for x, y in corners]
up = [line(bottom[i], top[i], (x, y, 0), Z) for i, (x, y) in enumerate(corners)]
base, lid = [], []
for i, (x, y) in enumerate(corners):
    j = (i + 1) % 4
    dx, dy = ((corners[j][0] - x) / 20, (corners[j][1] - y) / 20)
    tangent = (dx, dy, 0)
    base.append(line(bottom[i], bottom[j], (x, y, 0), tangent))
    lid.append(line(top[i], top[j], (x, y, 10), tangent))
    wall = frame((x, y, 0), (dy, -dx, 0), tangent)
    face(emit(f"PLANE('',{wall})"), [base[i], up[j], -lid[i], -up[i]])
plane(0, [-e for e in reversed(base)], normal=(0, 0, -1))
plane(10, lid, [-foot])
write()
