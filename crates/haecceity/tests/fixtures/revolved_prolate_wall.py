"""Builds revolved_prolate_wall.step, a 1 mm wall with a reversed cavity shell."""

from spheroid_wall import wall

wall(3, 6, revolved=True)
