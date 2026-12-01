"""Builds twisted-ribbon-unconverged.step (gzipped with `gzip -9 -n`) with build123d 0.11.0.

A bicubic B-spline surface interpolated through a 400 x 4 grid: a ribbon 40 mm long and 1 mm
wide that waves (amplitude 4 mm) and twists (up to 8 rad) thirty half-periods along its length.
"""
import math
import sys

from build123d import Face, export_step

n, m, L, W, amp, twist, freq = 400, 4, 40.0, 1.0, 4.0, 8.0, 30.0
pts = []
for i in range(n):
    t = i / (n - 1)
    row = []
    for j in range(m):
        s = j / (m - 1) - 0.5
        ang = twist * math.sin(freq * math.pi * t)
        row.append((
            L * t,
            W * s * math.cos(ang) + amp * math.sin(freq * 1.5 * math.pi * t),
            W * s * math.sin(ang) + amp * math.cos(freq * math.pi * t)
            + 0.3 * W * s * s * math.sin(5 * freq * t),
        ))
    pts.append(row)
export_step(Face.make_surface_from_array_of_points(pts), sys.argv[1])
