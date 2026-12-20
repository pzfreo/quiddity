"""Builds revolved_oblate_wall.step, a 1 mm wall with a reversed cavity shell."""

from spheroid_wall import wall

wall(6, 3, revolved=True)
