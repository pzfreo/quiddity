The `gramil_shaft.*` STEP files and recipe are Paul Fremantle's gramil production
shaft at `9171ef6` (https://github.com/pzfreo/gramil), supplied for #134. The only
old/new change is `shaft.end_chamfer: 0 -> 1.5`. `shorter` additionally sets length
to 35.6; `flat_moved` additionally sets flat depth to 0.8. The geometry and recipe
are OCL v1, with the full licence in [LICENSE-gramil](LICENSE-gramil).

`q134_plate.*` are original Apache-2.0 controls: a 100 × 60 × 4 base joined to a
100 × 8 × 30 wall, then the base thinned to 2 or removed entirely. The recipe is
[make_edge_treatment_fixtures.py](../../../tools/make_edge_treatment_fixtures.py).
`expected.json` checks the feature classes, changed dimensions and surviving
trimmed face partners. All other revision pairs retain their existing recipe,
`tools/make_revision_fixtures.py`.

`symplate.*` (#427) is a 100 × 60 × 10 plate with four Ø6 through holes at (10, 10), (90, 10),
(10, 50) and (90, 50), symmetric under half turns about X, Y and Z through its centre; the new
revision enlarges all four to Ø8. Its recipe is the `symplate` case of
`tools/make_revision_fixtures.py`; its two files were written alone (build123d 0.13.0) and its
`expected.json` case added by hand, so the other pairs' files and the cases from other recipes
are unchanged.

`shaft_chamfered.*` (#434) is a Ø20 × 60 shaft along z with a Ø30 × 10 collar at z 10 to 20; the
new revision adds a 1.5 mm chamfer on the top end. Its recipe is the `shaft_chamfered` case of
`tools/make_revision_fixtures.py`; like `symplate`, its two files were written alone (build123d
0.13.0) and its `expected.json` case added by hand.

`block_end_moved.*` (#466) are original Apache-2.0 fixtures: a 100 × 60 × 10 block with a Ø10 through hole at (50, 30); the new
revision moves only its -X end face 2 mm outward. `block_end_rounded.*` (#466) is the same block
bored through along X on its mid-line (Ø4, counterbored Ø6 × 3 at the +X end); the new revision
moves the -X end face 2 mm outward and rounds its four edges (R2), so every anchor left lies on
the bore's line. Their recipes are the `block_end_moved` and `block_end_rounded` cases of
`tools/make_revision_fixtures.py`; like `symplate`, their files were written alone (build123d
0.13.0) and their `expected.json` cases added from the recipe, so the other pairs' files are
unchanged.

The `generated_holes_plate` manifest test uses
[`tools/make_holes_plate.py`](../../../tools/make_holes_plate.py) to turn
`block_end_moved.old.step.gz` into a 100 × 60 × 10 mm plate with 2,000 Ø1 mm through
holes. Its 4,000 closed circular edges and the seam on each bore exercise the manifest
scan. The plate is covered by the project's Apache-2.0 licence. The test generates the
STEP file in a temporary directory and the file is never committed.
