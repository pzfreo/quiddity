# Chamfers between faces off square

Original synthetic Apache-2.0 fixtures for quiddity #672 and #676. No customer geometry is
used. Regenerate them with `tools/make_skewed_chamfer_fixtures.py` and build123d 0.14.0
(OpenCascade STEP writer, gzip with `mtime=0`). Each file's PRODUCT name is its stem.

Unless stated, the section lies in the YZ plane, is 60 mm wide (Y) and 20 mm high (Z), and is
extruded 60 mm along X; chamfers are equal-distance.

- `skewed_chamfer_lean_in.step.gz`: the +Y side leans in 25° under a flat top; its top edge
  has a 10 mm chamfer. Expected: one chamfer, 10.0 / 10.0 mm at 45°.
- `skewed_chamfer_tilt_up.step.gz`: the top rises 30° toward a vertical +Y side; that top edge
  has a 0.5 mm chamfer. Expected: one chamfer, 0.5 / 0.5 mm at 45°.
- `skewed_chamfer_broken_corner.step.gz`: the +Y side leans in 15°; both top edges have 3 mm
  chamfers, so the top's square far corner is itself chamfered. Expected: two chamfers,
  3.0 / 3.0 mm at 45°.
- `skewed_chamfer_fillet_corner.step.gz`: the +Y side leans in 15°; the top's far edge (at
  Y = 0) is filleted R2, and the leaning side's top edge has a 3 mm chamfer. Expected: one
  chamfer, 3.0 / 3.0 mm at 45°.
- `skewed_side_all_chamfered.step.gz`: a 60 × 60 × 20 mm block (Z up) whose +Y side is turned
  30° in plan, from (0, 60) to (60, 60 − 60 tan 30°); all four edges of that side have 2 mm
  chamfers. Expected: four chamfers, 2.0 / 2.0 mm at 45°, and no reading of the side itself.
- `skewed_faceted_corner.step.gz`: a 60 × 40 × 20 mm block (Z up) whose (+X, +Y) vertical
  corner is cut by two equal facets, 45° apart, through the points of an R8 round at 0°, 45°
  and 90°. Expected: no chamfer; neither facet is a chamfer resting on the other.
