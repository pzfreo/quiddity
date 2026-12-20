"""Builds void_split_outer.step. One cavity lid is declared outside."""

from void_step import cylinder, write

wall, base, lid = cylinder(1, inner=True)
write(cylinder(4) + [lid], [[wall, base]])
