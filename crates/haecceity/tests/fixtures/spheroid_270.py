"""Builds spheroid_270.step with build123d 0.11.1 (OCCT 7.9 STEP export).

Half an ellipse of semi-axes 0.5 (across the axis) and 1 (along it), on the +x side of the z
axis, revolved 270° about z: one face on a surface of revolution of the whole ellipse, from pole
to pole, bounded by two meridian edges each shared with a plane face (#689).
"""
import sys

from build123d import Align, Axis, BuildPart, BuildSketch, Ellipse, Mode, Plane, Rectangle
from build123d import export_step, revolve

r = 0.5
with BuildPart() as part:
    with BuildSketch(Plane.XZ):
        Ellipse(r, 2 * r)
        Rectangle(r, 4 * r, align=(Align.MAX, Align.CENTER), mode=Mode.SUBTRACT)
    revolve(axis=Axis.Z, revolution_arc=270)
export_step(part.part, sys.argv[1])
