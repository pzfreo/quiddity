"""Builds flat-elliptic-cylinder-grown.step with build123d 0.11.1 (OCCT 7.9 STEP export).

Grow a 10 mm extrusion of the ellipse with semi-axes 10 and 2 by 1 mm.
This exceeds the minimum radius of curvature but points outwards.
"""
import sys

from build123d import Ellipse, export_step, extrude

cylinder = extrude(Ellipse(10, 2), amount=10).solid()
grown = cylinder.offset_3d([], 1, tolerance=1e-7)
export_step(grown, sys.argv[1])
