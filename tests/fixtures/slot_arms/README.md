# Two arms of a slot with a gap between them (#998)

Synthetic, made with Open CASCADE as exact booleans of boxes.

- `thin_floor` is a 12 x 24 x 6 mm block, cut right through at x 5 to 7 and y 2 to 10 and 14 to 22. Between
  the two openings a pocket from above leaves a floor of 0.01 mm, 0.2% of the gap. So these are two
  slots, 8 mm long each.
- `crossed` is a 60 x 60 x 6 mm plate, cut right through at x -2 to 2 and y -20 to 20, and at x -20 to 20
  and y -5 to 5. Each cut clears the gap in the other, so these are two slots, 40 mm long each.

- `leaning_channel_six_decimals` is a block with a slot 5.28 x 60 mm whose floor edges are rounded, crossed
  by a deeper channel that leans, written with 6 decimals. Nothing is left in the gap: one slot.

The test is `slot_arms_are_one_slot_only_over_an_empty_gap` in `src/features/slots.rs`.
