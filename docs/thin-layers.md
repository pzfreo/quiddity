# Thin layers left out beside a height where a round wall is only touched

This is the argument behind the layers in `crates/haecceity/src/volume.rs` (#954). The code names its
marks, L1 to L6. Change neither without the other.

**What fails.** `common_volume` cuts what two solids A and B share into slices and adds up their areas.
Beside a height where a slice only just touches a round wall, the wall shows as a strip far narrower
than it is long: `2 √(2 r d)` at a distance d. At d = 1e-13 mm that is a millionth of a millimetre,
and its sides are known to a thousandth of that. The sum over such slices never settles, and the
whole answer was thrown away, though those slices hold next to nothing. The slices of a sum lie
closest at the ends of its range, so it always asks some of them.

**L1. The layers.** A cylinder whose axis lies in the slices turns at two heights, its axis' height
less and plus the radius. At each of them that lies on a face near what is shared, a layer is left
out: 1e-8 mm to the axis' side, where the wall is, and 1e-9 mm to the other for round-off. That
holds at the ends of the range and inside it. Layers that overlap are one.

**L2. What a layer can hold.** At most its thickness times the largest section, by a level plane, of
what A and B share. That section lies in A's and in B's. A solid's section is at most half its
surface: straight up from each point of it the way leaves the solid through a wall above the plane,
straight down through one below, and seen from above neither wall looks larger than it is. So each
pass books the thickness of all its layers together times half the smaller surface.

**L3. The rest is measured as before.** Between the layers every break stays where it was, and the
argument of `sliced_whole` holds: a piece of what is shared begins and ends at a break. One that
begins in a layer and reaches out of it is met by the slices outside. One that lies wholly in a layer
is booked with it. The range is measured in as many parts as the layers leave, and they share the
allowance for error that the whole range had.

**L4. The agreement.** Two passes along different axes must still agree. Each can be short by what it
booked, and by no more on account of the layers. So their difference and both bookings together must
stay within the agreement asked before: a millionth of the smaller solid. The volume given is then
short by at most what its pass booked.

**L5. Never none, never all.** No volume is given that is within the agreement of 0 or of the whole
probe. With layers left out neither could be told.

**L6. Asked last.** Only after every other way had no answer, and only if a pass stopped at a slice
within 1e-4 mm of a layer, because a sum didn't settle there. (Elsewhere layers don't help, and the
question would only take longer.) So no answer that was given before can change. Both solids must be
whole and valid, with a known volume and surface, and not too thin (as where the question is
asked the other way round).

## Known limits

- Only cylinders whose axes lie in the slices have layers. Cones, balls, tori and splines have none.
- Many layers on a small solid can book too much: for a rod of radius r, some 50 r of them in both
  passes together (r in mm). Then there is no answer.
