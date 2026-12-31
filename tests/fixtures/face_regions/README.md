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

The tests are in `src/regions.rs`.
