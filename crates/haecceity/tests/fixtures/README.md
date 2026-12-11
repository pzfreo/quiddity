# Fusion fixture

`generated_unit_cube.f3d` is copied unchanged from
[`cadmpeg/cadmpeg`](https://github.com/cadmpeg/cadmpeg), source path
`crates/cadmpeg-codec-f3d/tests/golden/fixtures/generated_unit_cube.f3d`.
It is an encoder-generated 10 × 10 × 10 mm cube, distributed under Apache-2.0
(see cadmpeg's root `LICENSE`). SHA-256:
`f582967230959a5bb58f9364e4203052adecd7dee0cd37abdfe7de64dd1c62ff`.

No user designs or Fusion Gallery files are included.

## Legacy PMI plate

`xcaf/plate-legacy-datum-location.step.gz` reuses the committed plate geometry,
trimmed before its material/presentation records, with synthetic PMI: datum A
identifies face #360; a linear dimension forwards through a faceless ordinary
aspect and plain SAR. It exercises legacy reading and migration to direct datum
linking without requiring the git-excluded cadgen/XCAF plate exports.

`xcaf/plate-legacy-datum-location.step.gz` also includes the older multi-face form:
a faceless `DIMENSION` composite duplicates a datum's two per-face members. It
includes a flatness tolerance on datum A and a position control referring to A/B.
`xcaf/plate-datum-features.step.gz` is its conformant counterpart; both dimensions
reference their datum features directly. The default CI matrix checks both files,
including datum-face dimension and tolerance targets, without excluded local plates.

`tests/fixtures/references/pmi_geometry_exemptions.json` pins the exact private
functional endpoint instances authorized for ambiguous shared-carrier SARs
(PMI §5.1), read as composition by both OCCT 7.9.3 XCAF and NIST SFA 5.41.
Keys name the structural condition; tuples are private aspect,
original carrier and functional association. The independent Part 21 checker
verifies those structures before comparing the per-file list.
Semantic face/item GISU ownership remains unique. The separately pinned
`shared-carrier-graphical-presentation` retains only a presentation-only carrier
whose merge would make XCAF suppress its callout; it has no semantic consumer.

The writer's `thumbwheel_notes_add` golden uses `canonical_thumbwheel_input` in
`pmi_write.rs` to coalesce duplicated producer carriers and state the three
legacy face-note owners explicitly before Add, retaining the one required
independent graphical context. It asserts the same semantic PMI
as the original Specify fixture, which remains unchanged. The full 16 goldens in
each writer directory run both the ownership/forwarding check and the exact
exemption check. A real §6.5.3 combined dimension has an independent semantic
definition; an unrepresented typed shell still fails the checker.

## Explicit master trim

`selected-knot-bump.step` and `selected-fallback-pair.step` are original synthetic
STEP fixtures derived from the header of `master-trim-square.step`, under Apache-2.0.
The first places a quadratic bump inside half of a uniform mesh parameter interval.
In the second, a hole forces a shared straight trim to give way to a bowed spatial
edge. The neighbouring strip then needs its other edge switched as well.

`master-trim-square.step` is an original analytic fixture under Apache-2.0.
It defines a 1 mm square on a bilinear B-spline surface. The lower 3D edge
is straight and its master pcurve is a quadratic Bézier with middle pole
at (0.5, 0.0004). The other three edges agree exactly.

`selected-affine-strip.step` is an original 1 × 0.001 mm planar strip. Its lower
master pcurve lies 0.00004 mm above the spatial edge. Pinning the two mesh
endpoints to the STEP vertices leaves the interior of that pcurve offset.

## Unconverged ribbon

`twisted-ribbon-unconverged.step.gz` is an original synthetic fixture under Apache-2.0:
one bicubic B-spline face in an open shell, a 40 × 1 mm ribbon that waves and twists
along its length, built by `twisted-ribbon-unconverged.py` (build123d 0.11.0, OCCT 7.9
STEP export, then `gzip -9 -n`). At deflection 0.04612 mm and 0.3 rad refinement stops at
its vertex cap, unconverged, as in 0.6.0; `an_unconverged_ribbon_is_meshed_once` in
`tests/mesh.rs` bounds how often `Part::mesh` meshes it.

## Spherical cap with a seam to its pole

`sphere-cap-seam.step` is face 29 of `planex2d_cleanroom/control-knob.step` in the
quiddity corpus (Apache-2.0), cut down to one face: a cap of radius 57.25 mm from z = 16
to the pole at z = 18, closed by a seam meridian. Its seam circle's start vertex lies a
rounding error short of a turn, which once meshed the whole sphere (#501).

## Side net (#591)

`side_net/*.step` are synthetic analytic solids written by small Python generators in the
PR #605 review, no third-party geometry. `bead_backAB.step` is a bead (two sphere caps,
two seamed torus bands, both bands written backwards as OpenCascade writes them),
volume 207.9147839…; `vd_b3_back.step` is a 10 mm box with that bead (three bands) as a
void, volume 1000 − 207.9147839…; `box_flip1.step` is a 1 × 2 × 3 box whose top face sense
alone is flipped (read naively, volume 4 instead of 6). `void_b3_back.step` (#607) is
`vd_b3_back.step` with the void's faces and wires reversed under the same
`ORIENTED_CLOSED_SHELL .F.`, from the same review's generator (read naively, 1000 + bead). `ball_wrong.step`
and `inv_c.step` come from the #607 review's generator (`gen.py`, synthetic): a 40 mm box
with a spherical void (r = 7) facing into the material, and the box with its outer shell
inward and two cube voids (10 mm facing inward, 6 mm outward); read naively 65436.76 and
−63216 for 62563.24 and 62784. `m3_135.step`, from the same review's `gen3.py`, is the box
with a 10 mm cube void (centre (1, 2, 3)) three of whose faces are flipped with their wires;
read naively 64200 for 63000. `bs1_flip.step` and `bs-1_flip.step` (#610) come from the #605
review's `bsph.py` (synthetic): a rational B-spline sphere (r = 2) cut by the plane z = 1
or z = −1, whose cap's sense alone is flipped, so it bounds the other side of its circle.
`bs1_flip` is then the cap below z = 1 facing inward (signed −28.274), which the import cannot
prove inverted; `bs-1_flip` is the small cap below z = −1 facing inward, which it repairs
(5.236). `ho_TOR_T_F.step` (#610), from the #598 review's `gen.py`, is the upper half of the
outer sheet of a spindle torus (R = 1, r = 2), seamed and closed by a disk, whose torus sense alone is flipped
(signed −34.481, where as written it is 42.643). `cyl_apple_T.step` and `cyl_apple_F.step`
(#610, from a small synthetic Python generator) are a cylinder (r = 3, height 10) capped
by that half apple, seamed, volume 90π + 42.643…; in `_F` the cap's sense alone is flipped
(read naively 173.495). `cyl_sph_seam_T.step` and `cyl_sph_seam_F.step` (#619, from the #610
review's synthetic generator) cap the same cylinder with a seamed hemisphere (r = 3), volume
108π; in `_F` its sense alone is flipped (read naively 226.19, as the lower hemisphere, which
does not hold its seam). `cylsphband_1.5_two_T.step`, `cylsphband_1.5_two_F.step` and
`cylsphband_1.5_seam_F.step` (#619, from that review's `gen3.py`) cap it with the sphere zone
0 ≤ z ≤ 1.5 (two circles, unseamed or seamed) and a disk, volume 102.375π; in the `_F` files
the zone's sense alone is flipped (read naively 208.52, as the two caps outside the zone).
`cyltorband_1.5_two_T.step` and `cyltorband_1.5_two_F.step` (#619, same `gen3.py`) cap it with
the band 0 ≤ z ≤ 1.5 of the spindle torus (R = 1, r = 2) between two circles and a disk, volume
90π + π∫₀^1.5 (1 + √(4 − z²))² dz = 319.662; in `_F` the band's sense alone is flipped (read
naively 240.705). `cring_-0.5_0.6_two_T.step` and `cring_-0.5_0.6_two_F.step` (#626, from the #619
review's `gen619c.py`, kept in `~/quiddity-refs/ring-torus-band/`) are a cylinder (r = 2 + √0.75,
height 10) capped by the band −0.5 ≤ z ≤ 0.6 of a ring torus (R = 2, r = 1) between two
parallels and a disk, volume 288.045; in `_F` the band's sense alone is flipped (read naively
248.567, the rest of the torus, whose inner side crosses the disk). `p_cyl_0.01_F.step` (#626, from
that review's `gen2.py`) is a cylinder (r = 2 + √(1 − 0.01²), from z = −9.99 to 0.01) capped by
the band 0.01 ≤ z ≤ 0.7 of the same ring torus, a cylinder (r = 2 + √0.51, height 3) and a disk,
volume 370.529, with the band's sense alone flipped: the rest of the tube pokes through the
lower cylinder by 5·10⁻⁵, and it reads naively 331.050.
