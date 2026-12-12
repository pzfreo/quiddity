# quiddity#600 fixture: a straight tube closed by two planar caps, its side one rational
# B-spline face closed in v (a circle, clockwise seen from +z so S_u x S_v points out) with
# many knot spans along u (the axis), bounded by its two rim circles and a seam edge walked
# out along v = 0 and back along v = 1. The seam edge is the surface's v = 0 row with its
# control points nudged by +-1e-11 mm round the tube, alternately, as a sweep's separately
# fitted seam curve strays from the iso-line: its foot points then lie 1e-12 of the period
# off the seam, far inside the file's tolerance, but their motion across it exceeds 1e-12 of
# their motion along it.
#
# Exact: volume pi r^2 L, area 2 pi r L + 2 pi r^2 (the circles are exact rational ones).
# Usage: python3 seam_tube_noisy.py OUT.step [spans]
import math, os, sys

R, L = 1.0, 10.0
SPANS = int(sys.argv[2]) if len(sys.argv) > 2 else 40
DEG = 3
NUDGE = 1e-11


class E:
    def __init__(s):
        s.lines = []

    def add(s, t):
        s.lines.append(t)
        return len(s.lines)

    def pt(s, p):
        return s.add("CARTESIAN_POINT('',(%s))" % ",".join("%.17E" % float(x) for x in p))

    def vtx(s, p):
        return s.add("VERTEX_POINT('',#%d)" % s.pt(p))


fmt = lambda xs: ",".join("%.17E" % float(x) for x in xs)
fmti = lambda xs: ",".join(str(int(x)) for x in xs)
h = math.sqrt(0.5)
# Clockwise seen from +z, starting at (R, 0).
circle = [(1, 0, 1), (1, -1, h), (0, -1, 1), (-1, -1, h), (-1, 0, 1), (-1, 1, h), (0, 1, 1), (1, 1, h), (1, 0, 1)]
cw = [c[2] for c in circle]
cm, ck = (3, 2, 2, 2, 3), (0.0, 0.25, 0.5, 0.75, 1.0)
# u: clamped uniform cubic, control points at the Greville abscissae, so z = L u exactly.
n = SPANS + DEG
um = [DEG + 1] + [1] * (SPANS - 1) + [DEG + 1]
uk = [i / SPANS for i in range(SPANS + 1)]
U = [0.0] * DEG + [i / SPANS for i in range(SPANS + 1)] + [1.0] * DEG
z = [L * sum(U[i + 1 : i + 1 + DEG]) / DEG for i in range(n)]

e = E()


def curve(P, W, deg, mults, knots):
    ids = ",".join("#%d" % e.pt(p) for p in P)
    if W is None:
        return e.add(
            "B_SPLINE_CURVE_WITH_KNOTS('',%d,(%s),.UNSPECIFIED.,.F.,.F.,(%s),(%s),.UNSPECIFIED.)"
            % (deg, ids, fmti(mults), fmt(knots))
        )
    return e.add(
        "( BOUNDED_CURVE() B_SPLINE_CURVE(%d,(%s),.UNSPECIFIED.,.F.,.F.) B_SPLINE_CURVE_WITH_KNOTS((%s),(%s),.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE((%s)) REPRESENTATION_ITEM('') )"
        % (deg, ids, fmti(mults), fmt(knots), fmt(W))
    )


net = [[(R * c[0], R * c[1], zi) for c in circle] for zi in z]
rows = ",".join("(" + ",".join("#%d" % e.pt(p) for p in row) + ")" for row in net)
wr = ",".join("(" + fmt(cw) + ")" for _ in net)
srf = e.add(
    "( BOUNDED_SURFACE() B_SPLINE_SURFACE(%d,2,(%s),.UNSPECIFIED.,.F.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS((%s),(%s),(%s),(%s),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE((%s)) REPRESENTATION_ITEM('') SURFACE() )"
    % (DEG, rows, fmti(um), fmti(cm), fmt(uk), fmt(ck), wr)
)
# The seam: row v = 0, nudged round the tube (along y at x = R) alternately; its ends exact.
seam_pts = [
    (R, 0.0 if i in (0, n - 1) else (NUDGE if i % 2 else -NUDGE), zi) for i, zi in enumerate(z)
]
seam = curve(seam_pts, None, DEG, um, uk)
c0 = curve(net[0], cw, 2, cm, ck)  # u = 0, z = 0
c1 = curve(net[-1], cw, 2, cm, ck)  # u = 1, z = L
V0, V1 = e.vtx((R, 0, 0)), e.vtx((R, 0, L))


def ec(a, b, c):
    return e.add("EDGE_CURVE('',#%d,#%d,#%d,.T.)" % (a, b, c))


def oe(edge, forward):
    return e.add("ORIENTED_EDGE('',*,*,#%d,.%s.)" % (edge, "T" if forward else "F"))


def face(edges, surface, sense):
    lp = e.add("EDGE_LOOP('',(%s))" % ",".join("#%d" % x for x in edges))
    b = e.add("FACE_OUTER_BOUND('',#%d,.T.)" % lp)
    return e.add("ADVANCED_FACE('',(#%d),#%d,.%s.)" % (b, surface, "T" if sense else "F"))


E_seam, E0, E1 = ec(V0, V1, seam), ec(V0, V0, c0), ec(V1, V1, c1)
# Anticlockwise round the domain: seam out (v = 0), rim u = 1, seam back (v = 1), rim u = 0.
side = face([oe(E_seam, True), oe(E1, True), oe(E_seam, False), oe(E0, False)], srf, True)


def plane(zc):
    o, a, r = e.pt((0, 0, zc)), e.add("DIRECTION('',(0.,0.,1.))"), e.add("DIRECTION('',(1.,0.,0.))")
    return e.add("PLANE('',#%d)" % e.add("AXIS2_PLACEMENT_3D('',#%d,#%d,#%d)" % (o, a, r)))


# Bottom cap faces -z: its rim runs clockwise seen from +z (the circle's own way); top: +z.
bottom = face([oe(E0, True)], plane(0.0), False)
top = face([oe(E1, False)], plane(L), True)
sh = e.add("CLOSED_SHELL('',(#%d,#%d,#%d))" % (side, bottom, top))
m = e.add("MANIFOLD_SOLID_BREP('',#%d)" % sh)
k = len(e.lines)
ctx = e.add(
    "( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#%d)) GLOBAL_UNIT_ASSIGNED_CONTEXT((#%d,#%d,#%d)) REPRESENTATION_CONTEXT('c','3D') )"
    % (k + 6, k + 3, k + 4, k + 5)
)
rep = e.add("ADVANCED_BREP_SHAPE_REPRESENTATION('',(#%d),#%d)" % (m, ctx))
e.add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )")
e.add("( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) )")
e.add("( NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT() )")
e.add("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#%d,'distance_accuracy_value','')" % (k + 3))
ac = e.add("APPLICATION_CONTEXT('')")
pc = e.add("PRODUCT_CONTEXT('',#%d,'mechanical')" % ac)
pr = e.add("PRODUCT('seam_tube','seam_tube','',(#%d))" % pc)
pdf = e.add("PRODUCT_DEFINITION_FORMATION('','',#%d)" % pr)
pdc = e.add("PRODUCT_DEFINITION_CONTEXT('part definition',#%d,'design')" % ac)
pd = e.add("PRODUCT_DEFINITION('design','',#%d,#%d)" % (pdf, pdc))
pds = e.add("PRODUCT_DEFINITION_SHAPE('','',#%d)" % pd)
e.add("SHAPE_DEFINITION_REPRESENTATION(#%d,#%d)" % (pds, rep))
body = "".join("#%d=%s;\n" % (i + 1, t) for i, t in enumerate(e.lines))
open(sys.argv[1], "w").write(
    ("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('quiddity#600 seam tube'),'2;1');\nFILE_NAME('%s','',(''),(''),'seam_tube_noisy.py','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n" % os.path.basename(sys.argv[1]))
    + body
    + "ENDSEC;\nEND-ISO-10303-21;\n"
)
print("volume", math.pi * R * R * L, "area", 2 * math.pi * R * L + 2 * math.pi * R * R)
