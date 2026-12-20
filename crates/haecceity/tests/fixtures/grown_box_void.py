"""Builds grown_box_void.step. Grow a 20 mm cube with an oblate cavity by 1 mm.

Deliberately list the eight spherical octants with the cavity. Their shared
arcs still join them unambiguously to the outside.
"""

from itertools import product

from spheroid_wall import skin
from void_step import direction, edge, emit, face, frame, point, vertex, write


def sub(a, b):
    return tuple(x-y for x, y in zip(a, b))


def cross(a, b):
    return tuple(a[i-2]*b[i-1] - a[i-1]*b[i-2] for i in range(3))


def dot(a, b):
    return sum(x*y for x, y in zip(a, b))


# Each cube corner has three new vertices, one on each offset plane.
corners = list(product((-10, 10), repeat=3))
tips = {p: [tuple(x + (x//10 if i == j else 0) for i, x in enumerate(p))
            for j in range(3)] for p in corners}
vertices = {q: vertex(q) for qs in tips.values() for q in qs}
edges = {}


def patch(surface, loop, normal):
    a, b, c = loop[:3]
    if dot(cross(sub(b, a), sub(c, b)), normal) < 0:
        loop.reverse()
    uses = []
    for a, b in zip(loop, loop[1:] + loop[:1]):
        if (b, a) in edges:
            uses.append((edges.pop((b, a)), False))
            continue
        if dot(sub(b, a), sub(b, a)) == 2:
            centre = tuple(max(-10, min(10, x)) for x in a)
            x, y = sub(a, centre), sub(b, centre)
            axes = frame(centre, cross(x, y), x)
            curve = emit(f"CIRCLE('',{axes},1.)")
        else:
            vector = emit(f"VECTOR('',{direction(sub(b, a))},1.)")
            curve = emit(f"LINE('',{point(a)},{vector})")
        edges[a, b] = edge(vertices[a], vertices[b], curve)
        uses.append((edges[a, b], True))
    return face(surface, uses)


outer = []
for i in range(3):
    j, k = (i+1) % 3, (i+2) % 3
    for side in (-10, 10):
        a, b, c, d = [p for p in corners if p[i] == side]
        loop = [tips[p][i] for p in (a, b, d, c)]
        normal = sub(loop[0], a)
        axes = frame(loop[0], normal, sub(loop[1], loop[0]))
        outer.append(patch(emit(f"PLANE('',{axes})"), loop, normal))
    for a in corners:
        if a[i] > 0:
            continue
        b = tuple(-x if m == i else x for m, x in enumerate(a))
        loop = [tips[a][j], tips[a][k], tips[b][k], tips[b][j]]
        normal = tuple(0 if m == i else x for m, x in enumerate(a))
        axes = frame(a, sub(b, a), sub(loop[0], a))
        outer.append(patch(emit(f"CYLINDRICAL_SURFACE('',{axes},1.)"), loop, normal))

void = [skin(6, 3, True)]
for p in corners:
    sphere = emit(f"SPHERICAL_SURFACE('',{frame(p)},1.)")
    void.append(patch(sphere, tips[p], p))
assert not edges
write(outer, [void])
