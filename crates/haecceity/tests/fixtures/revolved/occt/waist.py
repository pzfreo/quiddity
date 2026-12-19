"""Builds waist.step with build123d 0.11.1 (OCCT 7.9 STEP export).

The branch r = 4 cosh(t), z = 6 sinh(t) between two end disks at z = ±6.
"""
import sys
from math import asinh

import build123d as bd
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeEdge
from OCP.gp import gp_Hypr

# Specify the axes directly: Edge.make_hyperbola swaps radii when the second is larger.
curve = gp_Hypr(bd.Plane.YZ.to_gp_ax2(), 4, 6)
t = asinh(1)
side = bd.Edge(BRepBuilderAPI_MakeEdge(curve, -t, t).Edge())
back = bd.Polyline(side @ 1, (0, 0, 6), (0, 0, -6), side @ 0)
solid = bd.Solid.revolve(bd.Wire([side, *back.edges()]), 360, bd.Axis.Z)
solid.label = "Quiddity waist"
bd.export_step(solid, sys.argv[1], timestamp="2026-12-19T00:00:00")
