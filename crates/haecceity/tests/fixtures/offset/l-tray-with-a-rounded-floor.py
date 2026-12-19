"""Builds l-tray-with-a-rounded-floor.step with build123d 0.11.1 (OCCT 7.9 STEP export).

An open L tray 20 mm tall with 2 mm walls. Round the six upright edges
to radius 5 and the bottom perimeter to radius 4 before hollowing it out.
"""
import sys

from build123d import Axis, Polygon, export_step, extrude, fillet

outline = Polygon((0, 0), (60, 0), (60, 20), (20, 20), (20, 40), (0, 40), align=None)
block = extrude(outline, amount=20)
block = fillet(block.edges().filter_by(Axis.Z), radius=5)
block = fillet(block.faces().sort_by(Axis.Z)[0].edges(), radius=4)
tray = block.solid().offset_3d([block.faces().sort_by(Axis.Z)[-1]], -2, tolerance=1e-7)
export_step(tray, sys.argv[1])
