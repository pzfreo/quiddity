"""Builds cup.step with build123d 0.11.1 (OCCT 7.9 STEP export).

A cup r² = 10z up to z = 5, with the exposed half of a radius-5 ball above it.
"""
import sys
from math import degrees, sqrt

import build123d as bd

plane = bd.Plane((0, 0, 0), x_dir=(0, 0, 1), z_dir=(-1, 0, 0))
# build123d converts angles to radians. The parabola parameter is the radius in mm.
side = bd.Edge.make_parabola(2.5, plane, end_angle=degrees(sqrt(50)))
back = bd.Polyline(side @ 0, (0, 0, 5), side @ 1)
cup = bd.Solid.revolve(bd.Wire([side, *back.edges()]), 360, bd.Axis.Z)
dome = bd.Solid.make_sphere(5, bd.Plane((0, 0, 5)), angle1=0)
solid = cup.fuse(dome)
solid.label = "Quiddity cup"
bd.export_step(solid, sys.argv[1], timestamp="2026-12-19T00:00:00")
