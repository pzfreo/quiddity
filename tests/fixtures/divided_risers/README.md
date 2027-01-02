# Steps and ramps whose wall is divided into faces (#714)

Synthetic, made with Open CASCADE by `tools/make_divided_riser_fixtures.py`; no customer geometry is used.
Each is a 40 x 30 x 60 mm block, cut box by box and not unified, so each cut leaves its own faces.

- `wall_across`, `wall_along`: a step with its wall at x 24, from z 24 up. The wall is divided at y 13, or at z 27.
- `ramp_grid`: a ramp over the full width, from x 16, z 60 to x 32, z 24, divided at y 13 and at x 24.
  `ramp_beside_a_wall`: the same between y 8 and 22, divided at x 24.
- `two_floors`: the step's floor is at z 24 up to y 13 and at z 12 beyond, so the two faces of its wall form an L.
- `wall_of_three_faces`: a step's wall divided at y 10 and 20. In `wall_of_two_regions_and_a_face` the outer two
  of the three are one face of the file with two regions (#986).
- `two_steps`: two steps with undivided walls, at x 14 from z 27 up and at x 28 from z 43 up. Measured from the
  part's centre of volume both walls stand at places that change by more than 1e-4 mm when rounded to 0.001.
- In two, the faces must not be joined. `slot_between`: a slot 6 mm wide and as high as the wall parts it.
  `pocket_flush_with_the_wall`: one wall of a pocket in the floor goes on in the step's wall.

The tests are `a_divided_wall_is_one_riser` and `a_wall_goes_on_from_one_region_of_a_face_to_another` in
`src/features/levels.rs`.
