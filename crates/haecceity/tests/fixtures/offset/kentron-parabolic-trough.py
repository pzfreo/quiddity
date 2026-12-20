"""Write a trough with approximate spatial rims and no pcurves, as in kentron.

The two long faces share one exact quadratic basis. Only the upper end
curves are approximate, so the offset face is measurable but the solid
has a gap larger than the declared 1e-7 mm uncertainty.
"""
import math
from pathlib import Path
import sys


entities = []


def add(record):
    ref = f"#{len(entities) + 1}"
    entities.append(f"{ref}={record};")
    return ref


def point(x, y, z):
    return add(f"CARTESIAN_POINT('',({x:.16E},{y:.16E},{z:.16E}))")


def plane(origin, normal, axis):
    n = add(f"DIRECTION('',{normal})")
    x = add(f"DIRECTION('',{axis})")
    frame = add(f"AXIS2_PLACEMENT_3D('',{origin},{n},{x})")
    return add(f"PLANE('',{frame})")


def spline(degree, poles):
    spans = (len(poles) - 1) // degree
    mult = [degree + 1] + [degree] * (spans - 1) + [degree + 1]
    knots = ",".join(f"{i}." for i in range(spans + 1))
    return add(f"B_SPLINE_CURVE_WITH_KNOTS('',{degree},({','.join(poles)}),"
               f".UNSPECIFIED.,.F.,.F.,{tuple(mult)},({knots}),.UNSPECIFIED.)")


def edge(a, b, curve=None):
    if curve is None:
        curve = spline(1, [points[a], points[b]])
    return add(f"EDGE_CURVE('',{vertices[a]},{vertices[b]},{curve},.T.)")


def face(surface, sides, sense=".T."):
    loop = ",".join(add(f"ORIENTED_EDGE('',*,*,{e},{s})") for e, s in sides)
    wire = add(f"EDGE_LOOP('',({loop}))")
    bound = add(f"FACE_OUTER_BOUND('',{wire},.T.)")
    return add(f"ADVANCED_FACE('',({bound}),{surface},{sense})")


def upper(t, y, step=0):
    # x = 4t, z = 2t². Add the unit normal (-t, 0, 1)/sqrt(1+t²).
    # A cubic Hermite handle lies one third of a span along the derivative.
    c = 1 / math.hypot(1, t)
    dx = step * (4 - c**3) / 3
    return point(4*t - t*c + dx, y, 2*t*t + c + t*dx)


def rim(y, start, end, direction):
    # Sixteen cubic spans interpolate positions and tangents, but miss
    # the offset between knots by more than 1e-7 mm.
    poles = [start]
    step = direction / 8
    for i in range(16):
        a, b = (i - 8) * step, (i - 7) * step
        poles.extend([upper(a, y, step), upper(b, y, -step), end if i == 15 else upper(b, y)])
    return spline(3, poles)


# Both rings run counterclockwise from the front left, viewed from above.
points = [point(x, y, 2) for x, y in [(-4, 0), (4, 0), (4, 10), (-4, 10)]]
points += [upper(-1, 0), upper(1, 0), upper(1, 10), upper(-1, 10)]
vertices = [add(f"VERTEX_POINT('',{p})") for p in points]
mid = [point(0, y, -2) for y in (0, 10)]
rows = f"({points[0]},{points[3]}),({mid[0]},{mid[1]}),({points[1]},{points[2]})"
basis = add(f"B_SPLINE_SURFACE_WITH_KNOTS('',2,1,({rows}),.UNSPECIFIED.,"
            ".F.,.F.,.F.,(3,3),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)")
offset = add(f"OFFSET_SURFACE('',{basis},1.,.F.)")
bottom = [edge(0, 1, spline(2, [points[0], mid[0], points[1]])), edge(1, 2),
          edge(2, 3, spline(2, [points[2], mid[1], points[3]])), edge(3, 0)]
top = [edge(4, 5, rim(0, points[4], points[5], 1)), edge(5, 6),
       edge(6, 7, rim(10, points[6], points[7], -1)), edge(7, 4)]
up = [edge(i, i + 4) for i in range(4)]
faces = [face(basis, [(e, ".F.") for e in reversed(bottom)], ".F."),
         face(offset, [(e, ".T.") for e in top])]
normals = [(0., -1., 0.), (1., 0., 1.), (0., 1., 0.), (-1., 0., 1.)]
for i, normal in enumerate(normals):
    side = plane(points[i], normal, (0., 1., 0.) if i % 2 else (1., 0., 0.))
    faces.append(face(side, [(bottom[i], ".T."), (up[(i + 1) % 4], ".T."),
                             (top[i], ".F."), (up[i], ".F.")]))
shell = add(f"CLOSED_SHELL('',({','.join(faces)}))")
solid = add(f"MANIFOLD_SOLID_BREP('Trough',{shell})")

mm = add("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))")
rad = add("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))")
sr = add("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())")
tol = add(f"UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),{mm},'distance','')")
context = add(f"(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({tol})) "
              f"GLOBAL_UNIT_ASSIGNED_CONTEXT(({mm},{rad},{sr})) REPRESENTATION_CONTEXT('','3D'))")
rep = add(f"ADVANCED_BREP_SHAPE_REPRESENTATION('',({solid}),{context})")
app = add("APPLICATION_CONTEXT('automotive design')")
add(f"APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,{app})")
pc = add(f"PRODUCT_CONTEXT('',{app},'mechanical')")
product = add(f"PRODUCT('Q788','Quiddity parabolic strip','',({pc}))")
version = add(f"PRODUCT_DEFINITION_FORMATION('1','',{product})")
design = add(f"PRODUCT_DEFINITION_CONTEXT('part',{app},'design')")
part = add(f"PRODUCT_DEFINITION('design','',{version},{design})")
shape = add(f"PRODUCT_DEFINITION_SHAPE('','',{part})")
add(f"SHAPE_DEFINITION_REPRESENTATION({shape},{rep})")

header = """ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Offset sheet with cubic end trims'),'2;1');
FILE_NAME('kentron-parabolic-trough.py','2026-12-19T00:00:00',('Quiddity'),('Quiddity'),'Python','Quiddity','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
"""
Path(sys.argv[1]).write_text(header + "\n".join(entities) + "\nENDSEC;\nEND-ISO-10303-21;\n")
