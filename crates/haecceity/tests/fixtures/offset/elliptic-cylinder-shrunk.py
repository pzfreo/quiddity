"""Builds elliptic-cylinder-shrunk.step with build123d 0.11.1 (OCCT 7.9 STEP export).

Shrink a 10 mm extrusion of the ellipse with semi-axes 5 and 3 by 1 mm.
The inward parallel wall meets the caps at z = 1 and z = 9.
"""
import sys

from build123d import Ellipse, export_step, extrude

# Fit the non-conic rim at 10× scale to keep its 3D spline within 1e-7 mm
# of the parallel wall after scaling back.
scale = 10
cylinder = extrude(Ellipse(5 * scale, 3 * scale), amount=10 * scale).solid()
shrunk = cylinder.offset_3d([], -scale, tolerance=1e-7).scale(1 / scale)
export_step(shrunk, sys.argv[1])
