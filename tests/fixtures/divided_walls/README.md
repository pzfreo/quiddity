# Walls divided into several faces (#714)

Synthetic, made with Open CASCADE; no customer geometry is used.

- `diagonal` and `curved_spline` are `../split_wall_slots.step.gz` with one edge changed, the one that
  divides the x-low wall of the first slot: it runs askew (y 6 to 7.5), or is a quadratic spline.
  `diagonal_turned_6_decimals` is `diagonal` turned by 37 degrees about (1, 2, 3), moved and written
  with six decimals, so the pieces of a wall don't lie in quite the same plane.
- The others are a 12 x 24 x 6 mm block, cut box by box and not unified, so each cut leaves its own
  faces. `grid_slot`: a 2 x 10 mm through slot in four boxes, its long walls divided both ways.
  `split_pocket`: a 4 x 10 x 3 mm blind pocket in four, its walls and its floor divided.
- In four, a wall must not be joined over more than its own rectangle. `step`: the wall steps by 0.5 mm.
  `gap`: two slots in line, 3 mm apart. `groove_between_same_width`: two slots in line, their walls
  joined only by those of a shallow groove. `two_depths`: a through slot that goes on as a blind one.
- `stepped_pocket` (from the review of that change) is a 40 x 30 x 10 mm block with a five-sided pocket
  4 mm deep and a rectangular one, 3 mm deeper, in its floor. The deeper one's walls go on in walls of
  the upper one, which still has a floor of its own.
- `pocket_in_pocket` (from the same review) is such a block with a 20 x 12 mm pocket 4 mm deep and one
  of 10 x 12 mm, 3 mm deeper, in its floor, all walls divided several ways.

The test is `walls_however_divided_are_one` in `src/features/slots.rs`.
