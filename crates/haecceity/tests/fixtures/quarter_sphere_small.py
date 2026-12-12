"""Builds quarter_sphere_small.step with build123d 0.11.0 (OCCT 7.9 STEP export).

A ball of radius 0.5 less the half-spaces x < 0 and y < 0: one sphere face bounded by two
half-meridian edges running from pole to pole, each shared with a plane face (#686).
"""
import sys

from build123d import Align, Box, Sphere, export_step

r = 0.5
part = (
    Sphere(r)
    - Box(2 * r, 4 * r, 4 * r, align=(Align.MAX, Align.CENTER, Align.CENTER))
    - Box(4 * r, 2 * r, 4 * r, align=(Align.CENTER, Align.MAX, Align.CENTER))
)
export_step(part, sys.argv[1])
