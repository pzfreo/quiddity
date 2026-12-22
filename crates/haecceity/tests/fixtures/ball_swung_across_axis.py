"""A ball of radius R, its centre at distance d < R from the z axis, swung about the axis by a.

    python3 ball_swung_across_axis.py > ball_swung_across_axis.step

The solid is the union of the balls: a wedge of a torus that crosses its own axis, and beside
each end the part of the end ball nearer to it than to the other. Its five faces are the two
balls' ends and three pieces of the surface the meridian circle sweeps, where that circle crosses
the axis inside its parameter range. `exact` integrates the volume from that description alone.
"""
from math import asin, cos, pi, radians, sin, sqrt

D, R, A = 1.2, 2.5, radians(135)


def simpson(f, a, b, n=2000):
    h = (b - a) / n
    return h / 3 * (f(a) + f(b) + 4 * sum(f(a + i * h) for i in range(1, n, 2))
                    + 2 * sum(f(a + i * h) for i in range(2, n, 2)))


def exact():
    def slice_(p):  # the end ball's height over the ray at angle p, r = c + k sin u
        c = D * cos(p)
        k = sqrt(R * R - D * D + c * c)
        return simpson(lambda u: 2 * (c + k * sin(u)) * (k * cos(u)) ** 2, -asin(c / k), pi / 2, 400)
    wedge = A * simpson(lambda u: 2 * (D + R * sin(u)) * (R * cos(u)) ** 2, -asin(D / R), pi / 2)
    return wedge + 2 * simpson(slice_, 0, pi - A / 2, 400)


lines = []


def add(body):
    lines.append(body)
    return f"#{len(lines)}"


def real(x):
    t = repr(float(x)).replace("e", "E")
    return t if "." in t else t.replace("E", ".E")


def vector(kind, v):
    return add(f"{kind}('',({','.join(map(real, v))}))")


def frame(o, z, x):
    return add(f"AXIS2_PLACEMENT_3D('',{vector('CARTESIAN_POINT', o)},{vector('DIRECTION', z)},{vector('DIRECTION', x)})")


def circle(o, z, x, r):
    return add(f"CIRCLE('',{frame(o, z, x)},{real(r)})")


c, s, h = cos(A), sin(A), sqrt(R * R - D * D)
first, last = [D, 0, 0], [D * c, D * s, 0]
points = {"low": [D, 0, -R], "high": [D, 0, R], "bottom": [0, 0, -h], "top": [0, 0, h],
          "low2": [D * c, D * s, -R], "high2": [D * c, D * s, R]}
vertices = {k: add(f"VERTEX_POINT('',{vector('CARTESIAN_POINT', p)})") for k, p in points.items()}


def edge(a, b, curve):
    return add(f"EDGE_CURVE('',{vertices[a]},{vertices[b]},{curve},.T.)")


middle = [D * (1 + c) / 2, D * s / 2, 0]
out, into = [cos(A / 2), sin(A / 2), 0], [-cos(A / 2), -sin(A / 2), 0]
across = [-sin(A / 2), cos(A / 2), 0]
outer1 = edge("low", "high", circle(first, [0, -1, 0], [1, 0, 0], R))
top1 = edge("top", "high", circle(first, [0, 1, 0], [-1, 0, 0], R))
bottom1 = edge("low", "bottom", circle(first, [0, 1, 0], [-1, 0, 0], R))
between = edge("bottom", "top", circle(middle, across, into, sqrt(R * R - (D * sin(A / 2)) ** 2)))
low = edge("low", "low2", circle([0, 0, -R], [0, 0, 1], [1, 0, 0], D))
high = edge("high", "high2", circle([0, 0, R], [0, 0, 1], [1, 0, 0], D))
outer2 = edge("low2", "high2", circle(last, [s, -c, 0], [c, s, 0], R))
bottom2 = edge("low2", "bottom", circle(last, [-s, c, 0], [-c, -s, 0], R))
top2 = edge("top", "high2", circle(last, [-s, c, 0], [-c, -s, 0], R))


def ball(centre, x):
    return add(f"SPHERICAL_SURFACE('',{frame(centre, [0, 0, 1], x)},{real(R)})")


def swept(z, x):
    axis = add(f"AXIS1_PLACEMENT('',{vector('CARTESIAN_POINT', [0, 0, 0])},{vector('DIRECTION', [0, 0, 1])})")
    return add(f"SURFACE_OF_REVOLUTION('',{circle(first, z, x, R)},{axis})")


def face(surface, sense, *uses):
    # The two inner pieces are written with the face and its bound both reversed.
    oriented = [add(f"ORIENTED_EDGE('',*,*,{e},.{f}.)") for e, f in uses]
    loop = add(f"EDGE_LOOP('',({','.join(oriented)}))")
    bound = add(f"FACE_OUTER_BOUND('',{loop},.{sense}.)")
    return add(f"ADVANCED_FACE('',({bound}),{surface},.{sense}.)")


inner = [0, 1, 0], [-1, 0, 0]
faces = [
    face(ball(first, [1, 0, 0]), "T", (outer1, "T"), (top1, "F"), (between, "F"), (bottom1, "F")),
    face(swept([0, -1, 0], [1, 0, 0]), "T", (low, "T"), (outer2, "T"), (high, "F"), (outer1, "F")),
    face(swept(*inner), "F", (low, "T"), (bottom2, "T"), (bottom1, "F")),
    face(swept(*inner), "F", (top2, "T"), (high, "F"), (top1, "F")),
    face(ball(last, [c, s, 0]), "T", (outer2, "F"), (bottom2, "T"), (between, "T"), (top2, "T")),
]
shell = add(f"CLOSED_SHELL('',({','.join(faces)}))")
solid = add(f"MANIFOLD_SOLID_BREP('',{shell})")
mm = add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )")
rad = add("( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) )")
sr = add("( NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT() )")
fuzz = add(f"UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),{mm},'distance_accuracy_value','')")
context = add(f"( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({fuzz})) GLOBAL_UNIT_ASSIGNED_CONTEXT(({mm},{rad},{sr})) REPRESENTATION_CONTEXT('','3D') )")
shape = add(f"ADVANCED_BREP_SHAPE_REPRESENTATION('',({solid}),{context})")
design = add("APPLICATION_CONTEXT('automotive design')")
add(f"APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,{design})")
mechanical = add(f"PRODUCT_CONTEXT('',{design},'mechanical')")
product = add(f"PRODUCT('ball_swung_across_axis','ball_swung_across_axis',$,({mechanical}))")
formation = add(f"PRODUCT_DEFINITION_FORMATION('',$,{product})")
part = add(f"PRODUCT_DEFINITION_CONTEXT('part definition',{design},'design')")
definition = add(f"PRODUCT_DEFINITION('design',$,{formation},{part})")
whole = add(f"PRODUCT_DEFINITION_SHAPE('',$,{definition})")
add(f"SHAPE_DEFINITION_REPRESENTATION({whole},{shape})")

print(f"""ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('A ball swung across its axis. Exact volume {exact():.11f}.'),'2;1');
FILE_NAME('ball_swung_across_axis.step','',(''),(''),'ball_swung_across_axis.py','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));
ENDSEC;
DATA;""")
for i, body in enumerate(lines, 1):
    print(f"#{i}={body};")
print("ENDSEC;\nEND-ISO-10303-21;")
