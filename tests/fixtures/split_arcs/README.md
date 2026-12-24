# Slots whose walls end in an arc of two pieces

Original synthetic Apache-2.0 fixture for quiddity#858. No customer geometry is used.
`tools/make_split_arc_slots_fixture.py` (build123d 0.12.0) writes `split_arc_slots.step.gz`: a round
bar with three slots across it. The bar's seam runs through two of them, so the file has the arcs of
those slots' walls in two pieces each. The arcs of the third slot are whole.

The test is `tests/internal/split_arcs.rs`.
