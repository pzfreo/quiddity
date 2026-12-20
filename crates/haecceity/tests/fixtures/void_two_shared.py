"""Builds void_two_shared.step. Each void declares one of the outside lids."""

from void_step import cylinder, write

wall, base, lid = cylinder(4)
write([wall], [[base], [lid] + cylinder(1, inner=True)])
