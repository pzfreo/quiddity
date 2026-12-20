"""Small AP214 writer for the #786 fixtures. Run a fixture's NAME.py OUT."""

from pathlib import Path
import sys

entities = []


def emit(body):
    ref = f"#{len(entities) + 1}"
    entities.append(f"{ref} = {body};")
    return ref


def seq(items):
    return "(" + ",".join(map(str, items)) + ")"


def coordinates(values):
    # Keep the decimal point required by Part 21 even for integer coordinates.
    return seq(f"{x:.15f}".rstrip("0") for x in values)


def point(xyz):
    return emit(f"CARTESIAN_POINT('',{coordinates(xyz)})")


def direction(xyz):
    return emit(f"DIRECTION('',{coordinates(xyz)})")


def frame(origin, normal=(0, 0, 1), x=(1, 0, 0)):
    return emit(f"AXIS2_PLACEMENT_3D('',{point(origin)},{direction(normal)},{direction(x)})")


def vertex(xyz):
    return emit(f"VERTEX_POINT('',{point(xyz)})")


def edge(a, b, curve):
    return emit(f"EDGE_CURVE('',{a},{b},{curve},.T.)")


def face(surface, uses, sense=True):
    loop = emit("EDGE_LOOP('',%s)" % seq(
        emit(f"ORIENTED_EDGE('',*,*,{e},{'.T.' if forward else '.F.'})")
        for e, forward in uses
    ))
    bound = emit(f"FACE_OUTER_BOUND('',{loop},.T.)")
    return emit(f"ADVANCED_FACE('',({bound}),{surface},{'.T.' if sense else '.F.'})")


def cylinder(r, inner=False, repeat=False):
    """Return the wall, base and lid of a cylinder along X, length 6r."""
    h = 3 * r
    axis, radial = (1, 0, 0), (0, 1, 0)
    axes = frame((0, 0, 0), axis, radial)
    ends = [vertex((x, r, 0)) for x in (-h, h)]
    along = emit(f"VECTOR('',{direction(axis)},1.)")
    seam = edge(*ends, emit(f"LINE('',{point((0, r, 0))},{along})"))
    rims, lids = [], []
    for top, end in enumerate(ends):
        plane = frame((h if top else -h, 0, 0), axis, radial)
        rim = edge(end, end, emit(f"CIRCLE('',{plane},{float(r)})"))
        rims.append(rim)
        positive = bool(top) != inner
        # A full circle closes in either direction. Optionally run the lid
        # the same way as the wall, leaving all surface normals unchanged.
        forward = not positive if not top and repeat else positive
        lids.append(face(emit(f"PLANE('',{plane})"), [(rim, forward)], positive))
    uses = [(rims[0], not inner), (seam, True), (rims[1], inner), (seam, False)]
    wall = face(emit(f"CYLINDRICAL_SURFACE('',{axes},{float(r)})"), uses, not inner)
    return [wall, *lids]


def write(outer, voids, reverse=False):
    script = Path(sys.argv[0])
    name = f"Haecceity {script.stem}"
    shell = emit(f"CLOSED_SHELL('outside',{seq(outer)})")
    cavities = []
    for faces in voids:
        inner = emit(f"CLOSED_SHELL('cavity',{seq(faces)})")
        cavities.append(emit(f"ORIENTED_CLOSED_SHELL('',*,{inner},{'.F.' if reverse else '.T.'})"))
    solid = emit(f"BREP_WITH_VOIDS('{name}',{shell},{seq(cavities)})")

    mm = emit("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))")
    rad = emit("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))")
    sr = emit("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())")
    ctx = emit(f"(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT(({mm},{rad},{sr})) REPRESENTATION_CONTEXT('','3D'))")
    rep = emit(f"ADVANCED_BREP_SHAPE_REPRESENTATION('{name}',({solid}),{ctx})")
    app = emit("APPLICATION_CONTEXT('mechanical design')")
    pc = emit(f"PRODUCT_CONTEXT('',{app},'mechanical')")
    product = emit(f"PRODUCT('{script.stem}','{name}','',({pc}))")
    form = emit(f"PRODUCT_DEFINITION_FORMATION('','',{product})")
    dc = emit(f"PRODUCT_DEFINITION_CONTEXT('',{app},'design')")
    definition = emit(f"PRODUCT_DEFINITION('','',{form},{dc})")
    shape = emit(f"PRODUCT_DEFINITION_SHAPE('','',{definition})")
    emit(f"SHAPE_DEFINITION_REPRESENTATION({shape},{rep})")

    header = f"""ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('{name}'),'2;1');
FILE_NAME('{script.name}','2026-12-19T00:00:00',('Quiddity'),('Quiddity'),'void_step.py','Haecceity','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
"""
    Path(sys.argv[1]).write_text(header + "\n".join(entities) + "\nENDSEC;\nEND-ISO-10303-21;\n")
