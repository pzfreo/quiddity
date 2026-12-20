"""Builds void_repeat_rim.step. The misplaced base repeats the wall's rim direction."""

from void_step import cylinder, write

wall, base, lid = cylinder(4, repeat=True)
write([wall, lid], [[base] + cylinder(1, inner=True)])
