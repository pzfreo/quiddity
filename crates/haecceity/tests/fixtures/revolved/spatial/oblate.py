"""Builds oblate.step, a 6 × 6 × 3 semi-axis spheroid with only a doubled seam."""
from brep import revolve, write

revolve("ELLIPSE", (6, 3), (0, -3), (0, 3), axial=False)
write()
