"""Builds cap.step with build123d 0.11.1 (OCCT 7.9 STEP export).

Upper sheet z = 3 cosh(t), r = 4 sinh(t), from its pole to z = 6.
"""
import sys
from math import acosh

import build123d as bd
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeEdge
from OCP.gp import gp_Hypr

# Keep the transverse radius 3 even though the conjugate radius is larger.
plane = bd.Plane((0, 0, 0), x_dir=(0, 0, 1), z_dir=(-1, 0, 0))
curve = gp_Hypr(plane.to_gp_ax2(), 3, 4)
side = bd.Edge(BRepBuilderAPI_MakeEdge(curve, 0, acosh(2)).Edge())
back = bd.Polyline(side @ 1, (0, 0, 6), side @ 0)
solid = bd.Solid.revolve(bd.Wire([side, *back.edges()]), 360, bd.Axis.Z)
solid.label = "Quiddity cap"
bd.export_step(solid, sys.argv[1], timestamp="2026-12-19T00:00:00")
