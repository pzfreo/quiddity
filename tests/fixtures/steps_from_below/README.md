# Steps cut into the underside of a block

Synthetic, made with Open CASCADE by `tools/make_steps_from_below_fixtures.py`; no customer geometry is used.

- `stairs`: a 48 x 30 x 40 mm block whose underside rises by 10 mm every 12 mm, three times. With the top that is four
  equal heights. Measured from the part's centre of volume its edges lie on the 0.001 mm grid.
- `two_steps_90`, `two_steps_91`: a block 90 or 91 x 40 x 58 mm with two steps in the underside of one end, 19 mm long and
  20 high, and 26 long and 16 high. Only the second lies on that grid.
- `bent_plate_66`, `bent_plate_67`: a plate 66 or 67 mm long and 30 wide, its top at z 16, with a wall up to z 40 at one end
  and a foot down to z 0 at the other. Only the first lies on that grid.
