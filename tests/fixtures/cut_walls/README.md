# Recesses with a round cut in a wall (#714)

Synthetic, made with Open CASCADE by `tools/make_cut_wall_fixtures.py`; no customer geometry is used.
The first are 15 x 13 x 20 mm blocks.

- A 2 mm wide recess with a round hole that cuts one long wall into two strips. `pocket`: 7 mm long, 6 deep,
  hole 2 mm. `pocket_turned_6_decimals`: the same turned by 37 degrees about (1, 2, 3), moved and written
  with six decimals. `pocket_cut_by_two_halves`: the hole is drawn as two half cylinders. `channel` and
  `through_slot`: open at both ends, and right through.
- `pocket_barely_cut`: 2 x 3 mm, the hole cuts 0.02 mm deep into the wall. It was 2 x 2 mm at first, where the
  hole also just touches both end walls; that one waits for a change to how faces are split into regions (#986).
- `pocket_cut_in_both_walls`: 9 mm long, one hole in each long wall, at different places.
- In two, a 2.4 mm hole 0.3 mm off centre of a 2 x 2 mm pocket cuts three walls and takes most of the floor.
  `pocket_floor_mostly_gone` is 1 mm deep, `pocket_end_walls_cut` 4 mm.
- In two, the strips must not be joined. `land_left_between`: two pockets in line, a 3.6 mm hole that ends on
  a wall of each, and a passage 0.1 mm wide along the opposite wall; land is left between hole and passage.
  `two_keyways`: a 6 mm bore with two blind keyways opposite each other.

The others are 40 x 30 x 24 mm blocks.

- `round_floor`: a 12 x 16 x 5 mm pocket with a 1 mm round along its floor, a 4 mm hole in a long wall. In
  `round_floor_below_the_cut` (8 x 14 x 10) the hole enters so little that the round runs on below it.
  `round_floor_countersunk` and `round_floor_counterbored` (8 x 16 x 10) have a 3.3 mm screw hole with a
  countersink, its axis 0.8 mm outside the wall, or a counterbore. `round_floor_square` is 10 x 10 mm, and `chamfered_floor` (8 x 16 x 10) has a
  chamfer in place of the round: both are square rings of walls that end above the floor.
- `narrow_chamfered_floor`: 0.6 x 3 mm, 1 deep, with a 0.25 mm chamfer along its floor and a 1 mm hole in a wall. Little
  more than a tenth of the floor is flat. It is no slot that is open below.
- `hexagonal_pocket`: 14 mm across, 8 deep, a 3 mm hole in a side. `small_round_floor`: 2 x 5 x 4 mm with a 0.3 mm round,
  a 2 mm hole that also takes from the round of an end wall.
- `divided_across_the_cut`: a 5 x 16 x 8 mm pocket whose walls are drawn in two pieces, one above the other,
  with a 2 mm hole.
- `opening_with_a_wall_mostly_gone`: an 8.5 x 10.5 mm opening right through. One hole cuts a long wall, two that
  overlap leave only the ends of a short one.
- `staggered_holes`: a 6 x 26 x 9 mm pocket in a wider one, 8.5 x 22 x 6, and a hole in each long wall, so that
  the gaps overlap along the walls.
- `small_divided_pocket` has no hole: 2.79 x 3.092 x 1.5 mm, its long walls and floor drawn in two pieces.
  Its ends lie off the hundredths of a millimetre that are published.
- `blind_slot`: 8 x 20 x 12 mm, open at one edge of the block, a 4 mm hole in a side.
- `pocket_beside_a_groove`: a 9 x 12 x 8 mm pocket below a shallower groove, a 3 mm hole in an end wall.
- `recess_across_a_groove` has no hole and no divided wall: a shallow recess that a deeper groove crosses.
- `three_holes_one_at_a_corner`: three holes in one long wall, the last at its end. Only the first two gaps
  could be joined, so none is.

The tests are in `cut_wall_tests` in `src/features/recess_core.rs`, and
`a_passage_keeps_its_ring_where_a_hole_cuts_a_wall` in `src/features/section_passages.rs`.
