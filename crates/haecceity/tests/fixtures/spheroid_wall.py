"""Meridians and closed spline skins for the #786 spheroids."""

from math import comb, cos, hypot, pi, sin, sqrt

from void_step import direction, edge, emit, face, frame, point, seq, vertex, write


def bezier(samples):
    # Interpolate at Chebyshev extrema in the Bernstein basis. Solve for
    # radius and height together, with the two endpoints already fixed.
    n = len(samples) - 1
    rows = []
    for t, r, z in samples:
        rows.append([comb(n, i) * t**i * (1-t)**(n-i) for i in range(n+1)] + [r, z])
    for i, row in enumerate(rows):
        pivot = row[i]
        row[:] = [x / pivot for x in row]
        for j, other in enumerate(rows):
            if j != i:
                other[:] = [x - other[i] * y for x, y in zip(other, row)]
    return [(row[-2], row[-1], 1.0) for row in rows]


def profile(a, c, inner):
    if not inner:
        # Two exact rational quarter ellipses, south to north.
        w = sqrt(0.5)
        return 2, [(0, -c, 1.), (a, -c, w), (a, 0, 1.), (a, c, w), (0, c, 1.)]

    # Subtract the *unit normal* at (a sin t, -c cos t). The parallel
    # curve isn't an ellipse. Approximate it by short Bezier arcs.
    degree, arcs = 10, 12
    controls = []
    for j in range(arcs):
        samples = []
        for i in range(degree + 1):
            t = (1 - cos(pi * i / degree)) / 2
            angle = pi * (j + t) / arcs
            s, b = sin(angle), cos(angle)
            length = hypot(c * s, a * b)
            samples.append((t, a * s - c * s / length, -c * b + a * b / length))
        controls.extend(bezier(samples)[bool(j):])
    controls[-1] = (0, c - 1, 1.)
    return degree, controls


def knots(degree, count):
    spans = (count - 1) // degree
    mult = [degree + 1] + [degree] * (spans - 1) + [degree + 1]
    return seq(mult), seq(i / spans for i in range(spans + 1))


def skin(a, c, inner, revolved=False):
    degree, controls = profile(a, c, inner)
    poles = [vertex((0, 0, z)) for z in (controls[0][1], controls[-1][1])]
    refs = seq(point((r, 0, z)) for r, z, _ in controls)
    mult, values = knots(degree, len(controls))
    weights = seq(w for _, _, w in controls)
    curve = emit(f"(BOUNDED_CURVE() B_SPLINE_CURVE({degree},{refs},.UNSPECIFIED.,.F.,.F.) "
                 f"B_SPLINE_CURVE_WITH_KNOTS({mult},{values},.UNSPECIFIED.) CURVE() "
                 f"GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE({weights}) REPRESENTATION_ITEM(''))")
    if revolved:
        axis = emit(f"AXIS1_PLACEMENT('',{point((0, 0, 0))},{direction((0, 0, 1))})")
        surface = emit(f"SURFACE_OF_REVOLUTION('',{curve},{axis})")
        if not inner:
            major = (1, 0, 0) if a > c else (0, 0, 1)
            plane = frame((0, 0, 0), (0, -1, 0), major)
            curve = emit(f"ELLIPSE('',{plane},{float(max(a,c))},{float(min(a,c))})")
    else:
        # Tensor product with three 120-degree arcs. Reuse the meridian
        # at both ends of u, with one pcurve on each side of the rectangle.
        h = sqrt(3)
        ring = [(1, h, .5), (-.5, h/2, 1.), (-2, 0, .5), (-.5, -h/2, 1.), (1, -h, .5)]
        rows = [refs]
        grid = [weights]
        for x, y, weight in ring:
            rows.append(seq(point((r*x, r*y, z)) for r, z, _ in controls))
            grid.append(seq(weight*w for _, _, w in controls))
        um, uv = knots(2, 7)
        net, ws = seq(rows + [refs]), seq(grid + [weights])
        surface = emit(f"(BOUNDED_SURFACE() B_SPLINE_SURFACE(2,{degree},{net},.UNSPECIFIED.,.T.,.F.,.F.) "
                       f"B_SPLINE_SURFACE_WITH_KNOTS({um},{mult},{uv},{values},.UNSPECIFIED.) "
                       f"GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE({ws}) "
                       "REPRESENTATION_ITEM('') SURFACE())")
        ctx = emit("(GEOMETRIC_REPRESENTATION_CONTEXT(2) REPRESENTATION_CONTEXT('','UV'))")
        up = emit(f"VECTOR('',{direction((0, 1))},1.)")
        pcurves = []
        for u in (0, 1):
            line = emit(f"LINE('',{point((u, 0))},{up})")
            rep = emit(f"DEFINITIONAL_REPRESENTATION('',({line}),{ctx})")
            pcurves.append(emit(f"PCURVE('',{surface},{rep})"))
        curve = emit(f"SEAM_CURVE('',{curve},{seq(pcurves)},.CURVE_3D.)")
    seam = edge(*poles, curve)
    return face(surface, [(seam, False), (seam, True)], revolved or not inner)


def wall(a, c, revolved):
    outside = skin(a, c, False, revolved)
    inside = skin(a, c, True, revolved)
    write([outside], [[inside]], reverse=revolved)
