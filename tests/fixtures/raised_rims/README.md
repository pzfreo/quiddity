# Raised rims (#977)

Synthetic, made with Open CASCADE; no customer geometry is used. A 40 x 30 x 5 mm plate with a 20 x 12 mm
rim standing 2 mm above it, and in the rim: `pocket`, a 16 x 8 mm pocket 4 mm deep; `opening`, the same
right through; `bore`, an 8 mm bore right through. `tube` has a 15 mm high rim with the opening. The
outside of each is a closed ring of walls, but no pocket. `island` is the other case: a 20 x 12 mm pocket
2 mm deep in the plate, with an island left standing in it; its walls are a pocket's. `inside_out` (from
the review of that change) is an eight-sided rim with an eight-sided pocket in it, its solid stored inside
out, so all its faces look the wrong way: the pocket must stay, and the rim is none. `pane` (from the same
review) is an open case, 84 x 54 x 25 mm with 2 mm walls, four posts on its floor and a window in one wall,
and a 2 mm pane as a second solid against that wall inside: the case's own pocket must stay.

The test is `the_outside_of_a_rim_is_no_pocket` in `src/features/prismatic_pockets.rs`.
