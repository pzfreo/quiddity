"""Builds tip.step with build123d 0.11.1 (OCCT 7.9 STEP export).

The first 0.0001 mm of r² = 8z. The plane cut makes a spline rim with pcurves.
"""
import sys
from math import degrees

import build123d as bd

plane = bd.Plane((0, 0, 0), x_dir=(0, 0, 1), z_dir=(-1, 0, 0))
# build123d converts angles to radians. The parabola parameter is the radius in mm.
side = bd.Edge.make_parabola(2, plane, end_angle=degrees(8))
back = bd.Polyline(side @ 1, (0, 0, 8), side @ 0)
solid = bd.Solid.revolve(bd.Wire([side, *back.edges()]), 360, bd.Axis.Z)
# Split the revolved solid so its constant-radius pcurve is the master of the rim.
solid = solid.split(bd.Plane.XY.offset(0.0001), keep=bd.Keep.BOTTOM)
solid.label = "Quiddity tip"
bd.export_step(solid, sys.argv[1], timestamp="2026-12-19T00:00:00")
