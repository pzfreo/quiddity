"""Small STEP writer for a single revolved solid with 3D edges and no pcurves."""
import sys
from pathlib import Path

X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)
O = (0, 0, 0)
entities = []
faces = []


def emit(record):
    entities.append(record)
    return f"#{len(entities)}"


def coords(values):
    return ",".join(str(float(v)).upper() for v in values)


def point(p):
    return emit(f"CARTESIAN_POINT('',({coords(p)}))")


def direction(d):
    return emit(f"DIRECTION('',({coords(d)}))")


def frame(origin=O, normal=Z, ref=X):
    return emit(f"AXIS2_PLACEMENT_3D('',{point(origin)},{direction(normal)},{direction(ref)})")


def vertex(p):
    return emit(f"VERTEX_POINT('',{point(p)})")


def edge(a, b, curve):
    # Signed edge numbers let adjacent faces share an edge with opposite senses.
    return int(emit(f"EDGE_CURVE('',{a},{b},{curve},.T.)")[1:])


def bound(edges, outer):
    uses = []
    for i in edges:
        sense = ".T." if i > 0 else ".F."
        uses.append(emit(f"ORIENTED_EDGE('',*,*,#{abs(i)},{sense})"))
    loop = emit(f"EDGE_LOOP('',({','.join(uses)}))")
    kind = "FACE_OUTER_BOUND" if outer else "FACE_BOUND"
    return emit(f"{kind}('',{loop},.T.)")


def face(surface, outline, hole=None):
    bounds = bound(outline, True)
    if hole:
        bounds += "," + bound(hole, False)
    faces.append(emit(f"ADVANCED_FACE('',({bounds}),{surface},.T.)"))


def plane(z, outline, hole=None, normal=Z):
    face(emit(f"PLANE('',{frame((0, 0, z), normal)})"), outline, hole)


def parallel(r, z):
    v = vertex((r, 0, z))
    if not r:
        return v, None
    circle = emit(f"CIRCLE('',{frame((0, 0, z))},{float(r)})")
    return v, edge(v, v, circle)


def band(surface, curve, lower, upper):
    a, bottom = lower
    b, top = upper
    seam = edge(a, b, curve)
    loop = ([bottom] if bottom else []) + [seam] + ([-top] if top else []) + [-seam]
    face(surface, loop)


def revolve(kind, axes, start, end, axial=True):
    # In the meridian plane local (x,y) is (z,r) or (r,z).
    placement = frame(O, Y, Z) if axial else frame(O, (0, -1, 0), X)
    parameters = f"{placement},{coords(axes)}"
    profile = emit(f"{kind}('profile',{parameters})")
    axis = emit(f"AXIS1_PLACEMENT('',{point(O)},{direction(Z)})")
    surface = emit(f"SURFACE_OF_REVOLUTION('',{profile},{axis})")
    lower, upper = parallel(*start), parallel(*end)
    curve = emit(f"{kind}('meridian',{parameters})")
    band(surface, curve, lower, upper)
    return lower[1], upper[1]


def write():
    script = Path(sys.argv[0])
    name = f"Quiddity {script.stem}"
    shell = emit(f"CLOSED_SHELL('',({','.join(faces)}))")
    solid = emit(f"MANIFOLD_SOLID_BREP('{name}',{shell})")
    mm = emit("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))")
    rad = emit("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))")
    sr = emit("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())")
    context = emit(f"(GEOMETRIC_REPRESENTATION_CONTEXT(3) "
                   f"GLOBAL_UNIT_ASSIGNED_CONTEXT(({mm},{rad},{sr})) "
                   "REPRESENTATION_CONTEXT('','3D'))")
    rep = emit(f"ADVANCED_BREP_SHAPE_REPRESENTATION('{name}',({frame()},{solid}),{context})")
    app = emit("APPLICATION_CONTEXT('automotive design')")
    emit(f"APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,{app})")
    pc = emit(f"PRODUCT_CONTEXT('',{app},'mechanical')")
    product = emit(f"PRODUCT('{name}','{name}','',({pc}))")
    version = emit(f"PRODUCT_DEFINITION_FORMATION('1','',{product})")
    dc = emit(f"PRODUCT_DEFINITION_CONTEXT('part definition',{app},'design')")
    part = emit(f"PRODUCT_DEFINITION('design','',{version},{dc})")
    shape = emit(f"PRODUCT_DEFINITION_SHAPE('','',{part})")
    emit(f"SHAPE_DEFINITION_REPRESENTATION({shape},{rep})")
    with Path(sys.argv[1]).open("w", encoding="ascii") as out:
        out.write(f"""ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Quiddity revolved conic test'),'2;1');
FILE_NAME('{script.name}','2026-12-19T00:00:00',('Quiddity'),('Quiddity'),'brep.py','Quiddity','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
""")
        for i, record in enumerate(entities, 1):
            out.write(f"#{i}={record};\n")
        out.write("ENDSEC;\nEND-ISO-10303-21;\n")
