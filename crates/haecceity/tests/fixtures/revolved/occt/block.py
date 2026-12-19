"""Builds block.step with build123d 0.11.1 (OCCT 7.9 STEP export).

A 20 × 20 × 10 block with the part of r² = 8z above z = 10 up to z = 12.5.
"""
import sys
from math import degrees

import build123d as bd

plane = bd.Plane((0, 0, 0), x_dir=(0, 0, 1), z_dir=(-1, 0, 0))
# build123d converts angles to radians. The parabola parameter is the radius in mm.
side = bd.Edge.make_parabola(2, plane, end_angle=degrees(10))
back = bd.Polyline(side @ 1, (0, 0, 12.5), side @ 0)
solid = bd.Solid.revolve(bd.Wire([side, *back.edges()]), 360, bd.Axis.Z)
block = bd.Box(20, 20, 10, align=(bd.Align.CENTER, bd.Align.CENTER, bd.Align.MIN))
solid = solid.fuse(block).clean()
solid.label = "Quiddity block"
bd.export_step(solid, sys.argv[1], timestamp="2026-12-19T00:00:00")
