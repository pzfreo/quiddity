# post_foot_ball_pole.py OUT R x0 x1 y0 y1 [south]: a seam-only ball of radius R with a square
# post x0..x1, y0..y1 standing 3 mm proud of it (foot at the north pole, or the south with
# 'south'), written as AP214 STEP. The header entities (#1-#20: product, units, context) are those
# of post_feet_ball_pole.step beside this script; run from any directory.
import sys, math
out = sys.argv[1]; R, x0, x1, y0, y1 = map(float, sys.argv[2:7]); south = len(sys.argv) > 7
E = []
def ent(s): E.append(s); return "#%d" % (len(E) + 20)
f = lambda v: "%.17E" % v
def P(p): return ent("CARTESIAN_POINT('',(%s))" % ",".join(f(c) for c in p))
def D(d): return ent("DIRECTION('',(%s))" % ",".join(f(c) for c in d))
def A(p, z, x): return ent("AXIS2_PLACEMENT_3D('',%s,%s,%s)" % (P(p), D(z), D(x)))
s = -1.0 if south else 1.0
# south: mirror in z, which reverses orientation; compensate by mirroring y too (rotation about x by 180)
def T(p): return (p[0], s * p[1], s * p[2])
sph = ent("SPHERICAL_SURFACE('',%s,%s)" % (A((0,0,0),(0,0,1),(1,0,0)), f(R)))
vs, vn = ent("VERTEX_POINT('',%s)" % P((0,0,-R))), ent("VERTEX_POINT('',%s)" % P((0,0,R)))
seam = ent("EDGE_CURVE('',%s,%s,%s,.T.)" % (vs, vn, ent("CIRCLE('',%s,%s)" % (A((0,0,0),(0,-1,0),(0,0,-1)), f(R)))))
outer = ent("FACE_OUTER_BOUND('',%s,.T.)" % ent("EDGE_LOOP('',(%s,%s))" % (ent("ORIENTED_EDGE('',*,*,%s,.F.)" % seam), ent("ORIENTED_EDGE('',*,*,%s,.T.)" % seam))))
zt = R + 3.0
corners = [(x1,y0),(x0,y0),(x0,y1),(x1,y1)]  # hole order, CW from above
foot = lambda c: T((c[0], c[1], math.sqrt(R*R - c[0]**2 - c[1]**2)))
top = lambda c: T((c[0], c[1], zt))
FV = [ent("VERTEX_POINT('',%s)" % P(foot(c))) for c in corners]
TV = [ent("VERTEX_POINT('',%s)" % P(top(c))) for c in corners]
# foot circles: (axis, ref, centre, radius) per side A->B
def fc(i):
    (ax, ay), (bx, by) = corners[i], corners[(i+1)%4]
    if ay == by:  # plane y = ay
        y = ay; r = math.sqrt(R*R - y*y)
        axis, ref = ((0,-1,0),(1,0,0)) if bx < ax else ((0,1,0),(-1,0,0))
        c = (0, y, 0)
    else:
        x = ax; r = math.sqrt(R*R - x*x)
        axis, ref = ((-1,0,0),(0,-1,0)) if by > ay else ((1,0,0),(0,1,0))
        c = (x, 0, 0)
    return ent("CIRCLE('',%s,%s)" % (A(T(c), T(axis), T(ref)), f(r)))
def line(a, b):
    d = [b[k]-a[k] for k in range(3)]; n = math.sqrt(sum(x*x for x in d)); d = [x/n for x in d]
    return ent("LINE('',%s,%s)" % (P(a), ent("VECTOR('',%s,1.)" % D(d))))
FE = [ent("EDGE_CURVE('',%s,%s,%s,.T.)" % (FV[i], FV[(i+1)%4], fc(i))) for i in range(4)]
UP = [ent("EDGE_CURVE('',%s,%s,%s,.T.)" % (FV[i], TV[i], line(foot(corners[i]), top(corners[i])))) for i in range(4)]
TE = [ent("EDGE_CURVE('',%s,%s,%s,.T.)" % (TV[i], TV[(i+1)%4], line(top(corners[i]), top(corners[(i+1)%4])))) for i in range(4)]
O = lambda e, t: ent("ORIENTED_EDGE('',*,*,%s,%s)" % (e, ".T." if t else ".F."))
hole = ent("FACE_BOUND('',%s,.T.)" % ent("EDGE_LOOP('',(%s))" % ",".join(O(e, True) for e in FE)))
faces = [ent("ADVANCED_FACE('sph',(%s,%s),%s,.T.)" % (outer, hole, sph))]
for i in range(4):
    a, b = corners[i], corners[(i+1)%4]
    if a[1] == b[1]: nrm = (0, -1 if a[1] == y0 else 1, 0)
    else: nrm = (-1 if a[0] == x0 else 1, 0, 0)
    ref = (0, 0, 1)
    pl = ent("PLANE('',%s)" % A(T((a[0], a[1], 0)), T(nrm), T(ref)))
    lp = ent("EDGE_LOOP('',(%s,%s,%s,%s))" % (O(FE[i], False), O(UP[i], True), O(TE[i], True), O(UP[(i+1)%4], False)))
    faces.append(ent("ADVANCED_FACE('side',(%s),%s,.T.)" % (ent("FACE_OUTER_BOUND('',%s,.T.)" % lp), pl)))
pl = ent("PLANE('',%s)" % A(T((0, 0, zt)), T((0, 0, 1)), T((1, 0, 0))))
lp = ent("EDGE_LOOP('',(%s))" % ",".join(O(TE[i], False) for i in (3, 2, 1, 0)))
faces.append(ent("ADVANCED_FACE('top',(%s),%s,.T.)" % (ent("FACE_OUTER_BOUND('',%s,.T.)" % lp), pl)))
brep = ent("MANIFOLD_SOLID_BREP('',%s)" % ent("CLOSED_SHELL('',(%s))" % ",".join(faces)))
rep = ent("ADVANCED_BREP_SHAPE_REPRESENTATION('conformance',(#18,%s),#14)" % brep)
ent("SHAPE_DEFINITION_REPRESENTATION(#9,%s)" % rep)
import os
hdr = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "post_feet_ball_pole.step")).read().split("#19=")[0]
hdr = hdr.replace("FILE_DESCRIPTION(('springrep solid'),'2;1');", "FILE_DESCRIPTION(('post_foot_ball_pole.py'),'2;1');")
hdr = hdr.replace("FILE_NAME('conformance','',(''),(''),'','springrep','');", "FILE_NAME('post_foot_ball_pole','',(''),(''),'','post_foot_ball_pole.py','');")
open(out, "w").write(hdr + "".join("#%d=%s;\n" % (i + 21, e) for i, e in enumerate(E)) + "ENDSEC;\nEND-ISO-10303-21;\n")
