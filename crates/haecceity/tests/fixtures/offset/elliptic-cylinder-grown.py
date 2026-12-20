"""Builds elliptic-cylinder-grown.step with build123d 0.11.1 (OCCT 7.9 STEP export).

Grow a 10 mm extrusion of the ellipse with semi-axes 5 and 3 by 1 mm,
leaving a parallel wall and a quarter-round along each rim.
"""
import sys

from build123d import Ellipse, export_step, extrude

cylinder = extrude(Ellipse(5, 3), amount=10).solid()
grown = cylinder.offset_3d([], 1, tolerance=1e-7)
export_step(grown, sys.argv[1])
