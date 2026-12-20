"""Builds parabolic-trough.step with build123d 0.11.1 (OCCT 7.9 STEP export).

Thicken z = x²/8 over [-4, 4] × [0, 10] by 1 mm towards the focus.
The quadratic control polygon has middle height -2 so the vertex is at z = 0.
"""
import sys

from build123d import Face, Solid, export_step
from OCP.BRepOffset import BRepOffset_MakeOffset
from OCP.TopoDS import TopoDS

sheet = Face.make_bezier_surface(
    [[(x, y, z) for y in (0, 10)] for x, z in [(-4, 2), (0, -2), (4, 2)]]
)
# Solid.thicken fixes the fitting tolerance at 1e-5. Ask its OCCT builder
# for a closer fit of the two curved rims to the parallel surface.
builder = BRepOffset_MakeOffset()
builder.Initialize(sheet.wrapped, 1, 1e-7, Thickening=True)
builder.MakeOffsetShape()
export_step(Solid(TopoDS.Solid_s(builder.Shape())), sys.argv[1])
