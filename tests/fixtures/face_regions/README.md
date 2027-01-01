# One STEP face that bounds separate regions (#986)

Synthetic, made by `tools/make_face_regions_fixtures.py` (build123d 0.11.0 on Open CASCADE 7.9; the
comb comes from `fine_pitch_comb.step.gz` beside this folder). ISO 10303-42 asks that a face be
connected; some systems still write faces that share a plane as one.

- `open_pocket_with_post` is a 36 x 28 x 14 mm block with an open pocket, walls and floor 2 mm thick.
  In the pocket stands a round post, 12 mm across, as high as the block, with a 7 mm hole right
  through. The block's rim and the post's rim are one face with four loops.
- `open_pocket_with_post_apart` is the same shape with the two rims as two faces.
- `comb_three_teeth_as_one_face` is the comb with the ends of three teeth at one side as one face.
- `blind_hole_level_with_step` is a 70 x 34 x 22 mm block with a step at 12 mm and a flat blind hole,
  9 mm across, from the top down to the step's level. The step and the hole's floor are one face, with
  datum A on it; datum B is on the hole's wall. `blind_hole_level_with_step_apart` has them as two
  faces, with datum A on the step alone.
- `round_slots_in_line` is a 64 x 30 x 20 mm block with a slot 20 mm long from either end, 10 mm wide
  with a round bottom. The two slots' walls on each side are one face.
- `three_bevels_in_line` is a 100 x 40 x 20 mm block whose upper edge is cut in four, three of the pieces
  with a 3 mm bevel, all one face. `four_bevels_in_line` is its next revision: the fourth piece is
  bevelled in the same face, and the corner it ends at is rounded.
- `bevels_before_rounding` is such a block with three bevelled pieces. In `bevels_round_a_corner`, its next
  revision, the uprights at both ends of the last piece are rounded and its bevel goes on round them.
- `channel_with_a_groove` is an 80 x 40 x 30 mm channel with 2 mm walls and a groove 10 mm wide and 0.5 mm
  deep down the inside of one. The wall's inside on both sides of the groove is one face.
- `bar_before_rounding` is a 62 x 36 x 18 mm bar whose upper edge is cut in two, both pieces with a 2 mm
  bevel. Both bevels are one face, and so are both tops. In `bar_with_rounded_end` both uprights of the first piece are rounded and its
  bevel goes on round them.
- The same names with `_apart` have these faces as separate ones.

The tests are in `src/regions.rs`.
