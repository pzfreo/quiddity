# Fusion fixture

`generated_unit_cube.f3d` is copied unchanged from
[`cadmpeg/cadmpeg`](https://github.com/cadmpeg/cadmpeg), source path
`crates/cadmpeg-codec-f3d/tests/golden/fixtures/generated_unit_cube.f3d`.
It is an encoder-generated 10 × 10 × 10 mm cube, distributed under Apache-2.0
(see cadmpeg's root `LICENSE`). SHA-256:
`f582967230959a5bb58f9364e4203052adecd7dee0cd37abdfe7de64dd1c62ff`.

No user designs or Fusion Gallery files are included.

## Planar mass regressions (#792)

The unit tests in `src/mass.rs` generate original STEP entities in memory.
`planar_point_loop_has_zero_mass` closes one quadratic spline at (2, 1, 5)
and varies its middle control point, with line and vertex-loop controls.
`planar_bands` places two squares and two circles on z = 5, varying the
bore position and winding to test nesting, crossing and tangency. Only the
topologies come from the issue description. No brep-bench data is included.

The review probes in `review_square` generate an 18 mm square with either
a constant rational quadratic spline at (2, 1, 5) or a triangular hole of
area 36 sharing its lower left vertex. The triangle coordinates and the
crossing, overlapping and out-and-back controls are original. The declared
gap test adds a circular hole to the synthetic `master-trim-square.step`
and separates two pcurve ends within the vertex uncertainty.

`planar_spool_holes_share_vertices_with_the_central_bore` builds an original
STEP face on z = 5. Six unit holes touch the radius-6 bore at shared
vertices inside a radius-12 rim. It reproduces the loop and arc counts of
the reported spool face with independent dimensions and geometry.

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
(signed −34.481, where as written it is 42.643; the import repairs it, #915).
`thin_plate_F.step` (#915, own Python generator) is a 10 × 10 × 1e-6 mm plate with every face and wire
turned inwards: too thin to prove its material side, so it is refused (signed −1e-4). `cyl_apple_T.step` and `cyl_apple_F.step`
(#610, from a small synthetic Python generator) are a cylinder (r = 3, height 10) capped
by that half apple, seamed, volume 90π + 42.643…; in `_F` the cap's sense alone is flipped
(read naively 173.495). `cyl_sph_seam_T.step` and `cyl_sph_seam_F.step` (#619, from the #610
review's synthetic generator) cap the same cylinder with a seamed hemisphere (r = 3), volume
108π; in `_F` its sense alone is flipped (read naively 226.19, as the lower hemisphere, which
does not hold its seam). `cylsphband_1.5_two_T.step`, `cylsphband_1.5_two_F.step` and
`cylsphband_1.5_seam_F.step` (#619, from that review's `gen3.py`) cap it with the sphere zone
0 ≤ z ≤ 1.5 (two circles, unseamed or seamed) and a disk, volume 102.375π; in the `_F` files
the zone's sense alone is flipped (read naively 208.52, as the two caps outside the zone).
`spindles/*.step` (#915, own Python generator) are solids with faces on a spindle torus's outer
sheet, named `<shape>_<major>_<minor>`: a dome stands on a disk at z = 0 and ends in one at
z = minor, a nose in its tip; an apple (major > 0) and a lemon (major < 0) are whole. The cavity
is a dome in a 120 mm cube. `turned` ones are turned and moved off the axes. Exact inside:
`(rho − major)² + z² < minor²`, and what lies under a dome's upper disk.
The `whole_*` ones are one face, bounded by its seam from pole to pole, and turned; two are written
with six decimals, as is `thin_cap_6_decimals`, a ball cap of less than 0.02 rad on its disk. So is
`ball_with_flats_6_decimals`, a ball cut by planes.

For #786, `band_with_pole_seams` in `tests/side_net.rs` generates both senses from those
synthetic `cylsphband_1.5_two_*` files. It adds a meridian traversed both ways from each
rim to the north pole at z = 3. The seams overlap above the band. No benchmark data is used.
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
For #609, from the #607 and #609 reviews' generators (`rv607g/gen.py`, `rv609/gen.py`, synthetic):
`cross_ok.step` is the box with a correctly oriented void from (−10, −5, −5) to (25, 5, 5),
crossing the wall at x = 20 (read naively 60500); `cross_ok_rz30.step` is it turned 30° about z.
`ball_cross.step` is the box with an inward ball void (r = 8, centre (0, 15, 0), one
seam-and-pole face, `ORIENTED_CLOSED_SHELL .T.`) crossing the wall at y = 20 (read naively
61855.34). `spline_cap_cross.step` (`mid_scap`) is the box with a rational B-spline sphere cap
void (r = 19.9, centre (0.3, 0.7, 0.1), z ≥ −16.9, bounded by one circle), crossing the walls at
x = 20 and y = 20 (read naively 31490.06). `near_wall_void.step` is the box with a correctly
oriented void from (−10, −10, −10) to (20 − 1e-6, 10, 10) (volume 52000.0004).
`hemi_wall_rx45.step` (`hemi_wall0` turned 45° about x) is the box with a hemisphere void
(r = 5) whose flat face lies 1e-3 mm from the wall (volume 64000 − 250π/3). `ball18_cross_y.step` (the
#609 review's `rv609b/gen3.py`, `b18_y1.5`) is the box with a ball void (r = 18, centre (0, 3.5, 0))
crossing the wall at y = 20 by 1.5 mm; `ball18_wall_rx45.step` (`f609b/gen7.py`, `b18_py_ok1e-3_rx45`)
is that ball 1e-3 mm short of the wall (centre (0, 1.999, 0)), turned 45° about x (volume
64000 − 4/3·π·18³). `sphere_zone_void.step` (`f609b/gen619.py`, `cylsphband_two_inband`, after
the #610 review's `rv610/g/gen3.py`) is a cylinder (r = 3, z from −10 to 0) capped by the zone of
the sphere r = 3 between z = 0 and 1.5, bounded by its two circles alone and closed by a disk,
with a ball void (r = 0.5, centre (0, 0, 0.75)); volume 90π + 12.375π − π/6 = 321.0969….

## Far-from-origin cylinder (#616)

`far_cylinder.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`booleans/scale/far-from-origin-cone-and-cylinder`, file
`far-from-origin-15c5c23c752467eb.3e9bbee43a680323.step`, written by springrep 2.2.1
(adapter `54d8ab2e`), unchanged: a cylinder of radius 0.5 and length 2 about 1.85e5 mm from
the origin. springrep reads it back as volume π/2, area 2.5π.

`far_thin_tube.step` comes from the #616 review's synthetic generator (`tube.py`, no
third-party geometry): a tube of outer radius 0.5, wall 1e-5 and length 2 along the same axis,
its base centre at about 1.85e5 mm from the origin. Its volume (6.28e-5) is far below what the
coordinates' round-off times its area allows, so the solid is refused.

## Seam-only ball (#623)

`seam_ball.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`queries/curvature-on-spheres`, file `curvatures-587ac19254253518.3ab04099d5927852.step`, written
by springrep, unchanged: a ball of radius 4.394143392056794 whose one face is bounded by a seam
meridian alone, used once each way from pole to pole (area 4πr² = 242.64, volume 355.40).

## Post feet on a ball, one along its pole line (#637)

`post_feet_ball_pole.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`fillets/posts-on-a-ball`, file `fillet-post-feet-on-a-ball-c5ac99ffad1f48c8.e86b8a27fdd42506.step`,
written by springrep, unchanged (SHA-256
`be5891c2b806e96b9ac6e2537787c37d513d3566836d2730e0abbf1dd4a10415`): a seam-only ball of radius
8.30 with a filleted square post on it, whose foot passes 0.014 mm beside the seam and within a
degree of the north pole, so its loop is routed through the pole (ball face area 858.71).

`post_foot_ball_south_pole.step` and `post_foot_ball_pole_r60.step` are original synthetic
fixtures under Apache-2.0, written by `post_foot_ball_pole.py` here (Python 3, no dependencies;
the header entities, product and units are `post_feet_ball_pole.step`'s), from the #637
review's generator. Each is a seam-only ball with a 2 x 2 mm square post standing 3 mm proud,
its foot x in [-1, 1], y in [0.01, 2], so its near side passes 0.01 mm beside the pole:
`python3 post_foot_ball_pole.py post_foot_ball_south_pole.step 8 -1 1 0.01 2 south` (radius 8,
foot at the south pole; meshes clean) and `python3 post_foot_ball_pole.py
post_foot_ball_pole_r60.step 60 -1 1 0.01 2` (radius 60: the foot's near corners lie within a
degree of the pole, so the routed stretch cuts across the hole, and the ball face is refused).
SHA-256: `f7c3db6899c472e82708d12fe748afedbe41419c1c3a5d3a92043db712a6d6bd` and
`38f77c42008d77e235933466a63340f999c52224ea96e41169df5fd106f494d4`.

## Paraboloid tip and half lemon (#599)

Both are brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) cases written by springrep 2.2.1
(adapter `54d8ab2e`), unchanged.

`paraboloid_tip.step` is case `booleans/degenerate/conic-meridian-cut-near-its-pole`, file
`paraboloid-tips-44786d56e997a44c.0d5d145bf97ad721.step`: the paraboloid ρ² = 8z (a degree-2
B-spline meridian swept by SURFACE_OF_REVOLUTION) cut by a plane normal to its axis 1e-4 from
the apex (9.9999999999943962e-5 from the written numbers), with a seam to the apex. Volume
π·8h²/2 = 1.2566370614345e-7, area 0.0050265796613987.

`half_lemon.step` is case `booleans/lemon-and-apple`, file
`lemons-and-apples-dccd907bf4b71bc5.4da3b71c4e7b8701.step`: a circle of radius 5 whose centre lies
3 from the axis, its arc between the poles (4 either side) revolved as a rational B-spline, halved
by a plane through the axis. Its one loop is the two meridians, pole to pole, with no seam.
Volume 28.649833738686298, area 60.632951706188067 (closed forms in the test).

`horn_181_noisy.step` comes from the #599 review's synthetic generator
(`~/quiddity-refs/horn-revolve-winding/gen.py`, saved as `repro_horn181_branch_wrong.step`, no
third-party geometry): the disc of radius 1.5 tangent to the axis (centre 1.5 from it), as one
rational B-spline circle from the axis point, swept by SURFACE_OF_REVOLUTION and revolved 181°,
closed by two planes. Its edges' control points and vertices are offset by up to 1e-9 (inside the
file's 1e-7 tolerance). Volume 181°·1.5·π·1.5² = 33.49496993619701, area 58.797126856083416.

`horn_1_noisy.step` (#651) comes from the same generator, unchanged (`NOISE=1e-12 SEED=1
ONLY=horn`, file `horn_a1_b37_z-1.step`, no third-party geometry): the same disc revolved 1°
from 37° about −z, its edges' control points and vertices offset by up to 1e-12. Volume
1°·1.5·π·1.5² = 0.18505508252042546, area 14.383907051181303.

`tangent_to_axis_270.step` (#599) is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`constructions/revolve-tangent-to-axis`, file
`tangent-to-axis-561faa1207cd6a22.4839bda87344c39c.step`, written by springrep, unchanged: a
profile that touches the axis at an interior knot, revolved 270°. Volume 2131.8345506353020,
area 1024.7673898409352 by an independent 40-digit (mpmath) integration of the file's profile;
the suite's reference agrees (2131.834550635302, 1024.7673898409355).

`lemon_stack_225_noisy.step` (#660) comes from the #599 review's variant of that generator
(`~/quiddity-refs/horn-revolve-winding/gen651.py`, run as `NOISE=1e-9 SEED=3
ONLY=sph2,sph3,lem2,ring ANGLES=1,45,90,135,179,180,181,200,225,270,300,315,359 python3 gen651.py
S/M_1e-9`, file `lem2_a225_b0_z1.step`, unchanged, no third-party geometry): two lemons stacked
on the axis (arcs of radius 5 whose centres lie 3 from it, poles at z = −4, 4 and 12) as one
rational B-spline profile touching the axis at an angle at its interior knot, swept by
SURFACE_OF_REVOLUTION and revolved 225°, closed by two planes. Its edges' control points and
vertices are offset by up to 1e-9. Volume 71.62458434671565, area 140.39999881542974 (40-digit
mpmath on the exact profile; closed forms in the test).

`lemon_stack_180.step` (#666), `lemon_stack4_270_noisy.step`, `lemon_stack_open_225_noisy.step`
and `lemon_stack4_open_90_noisy.step` (#660) come from
`~/quiddity-refs/horn-revolve-winding/gen660.py` (`gen651.py` with three more profiles: `lem3`,
`lem4` and `sph4`, stacks of three and four lemons and of four spheres; no third-party geometry),
unchanged, each run in its own output directory:

- `lemon_stack_180.step`: `NOISE=0 ONLY=lem2 ANGLES=180 python3 gen660.py M_0`, file
  `lem2_a180_b300_z1.step`. The two stacked lemons above revolved 180° from 300°, no noise.
  Volume 57.299667477372516, area 121.26590341237603.
- `lemon_stack4_270_noisy.step`: `NOISE=1e-9 SEED=2 ONLY=lem4 ANGLES=90,200,270 python3
  gen660.py P_1e-9_2`, file `lem4_a270_b0_z1.step`. Four lemons stacked on the axis (poles at
  z = −4, 4, 12, 20 and 28) as one rational B-spline profile touching the axis at its three
  interior knots, revolved 270°, closed by two planes, edges off by up to 1e-9. Volume
  171.89900243211756, area 319.06818843696686.
- `lemon_stack_open_225_noisy.step`: `OPEN=1 NOISE=1e-9 SEED=3 ONLY=lem2,lem4 ANGLES=90,225
  python3 gen660.py O_1e-9_3`, file `lem2_a225_b0_z1.step`. The two stacked lemons' revolved
  face alone over 225°, an open shell (SHELL_BASED_SURFACE_MODEL), edges off by up to 1e-9.
  Area 95.67047701526852.
- `lemon_stack4_open_90_noisy.step`: `OPEN=1 NOISE=1e-9 SEED=2 ONLY=lem2,lem4 ANGLES=90,225
  python3 gen660.py O_1e-9_2`, file `lem4_a90_b300_z1.step`. The four stacked lemons' revolved
  face alone over 90° from 300°, an open shell, edges off by up to 1e-9. Area
  76.53638161221481.

Volumes and areas by 40-digit mpmath on the exact profile; closed forms in the test.

`lemon_stack_knots_90.step`, `lemon_stack_knots_90_300.step` and `lemon_stack_knots_open_90.step`
(#660) come from `~/quiddity-refs/horn-revolve-winding/rv666/gen666.py` (the #660 review's
generator; profile `lem2k`: the two stacked lemons above as one rational B-spline whose knot
spans beside each pole cover 1e-4 and 1e-6 radians), unchanged, each run in its own output
directory:

- `lemon_stack_knots_90.step`: `NOISE=0 ONLY=lem2k python3 gen666.py K_0`, file
  `lem2k_a90_b0_z1.step`. Revolved 90°, closed by two planes, no noise. Volume
  28.649833738686258, area 82.99771260626864.
- `lemon_stack_knots_90_300.step`: the same run, file `lem2k_a90_b300_z1.step`: revolved 90°
  from 300°. Volume and area as above.
- `lemon_stack_knots_open_90.step`: `OPEN=1 NOISE=0 ONLY=lem2k python3 gen666.py O_K_0`, file
  `lem2k_a90_b0_z1.step`: the revolved face alone, an open shell. Area 38.268190806107405.

`bow_apple_noisy.step` (#659) comes from the same review's bow generator
(`~/quiddity-refs/horn-revolve-winding/bow.py`, beside `gen.py` and `head.txt`, run as
`NOISE=1e-10 SEED=1 python3 bow.py B_1e-10`, file `bow_apple_a90_c200_b37.step`, unchanged, no
third-party geometry): one face of the apple (an arc of radius 5 whose centre lies 3 from the
axis, the long way round between poles at z = ±4) over two 90° sectors, from 37° and from 237°,
whose one loop reaches each pole twice, closed by four planes. Its edges' control points and
vertices are offset by up to 1e-10. Volume 768.8701638203881, area 603.7860663976063 (40-digit
mpmath on the exact profile).

`crescent_225.step` (#677) comes from the #660 review's crescent generator
(`~/quiddity-refs/horn-revolve-winding/rv666/gen666-moons.py`, run as
`NOISE=0 ONLY=moon33 python3 gen666-moons.py M_0`, file `moon33_a225_b0_z1.step`, unchanged, no
third-party geometry): one face whose profile runs out from the pole at z = −4 to the pole at
z = 4 on the lemon's arc (radius 5, centre 3 from the axis) and back on a second arc (radius
√(3.3² + 16), centre 3.3 from the axis), one rational B-spline touching the axis at its middle
knot, revolved 225° and closed by two planes. No noise. Volume 4.201195822009214, area
93.72320520767818 (40-digit mpmath on the exact profile).

## Noisy seam on a closed B-spline tube (#600)

`seam_tube_noisy.step` is an original synthetic Apache-2.0 fixture written by
`seam_tube_noisy.py` (`python3 seam_tube_noisy.py seam_tube_noisy.step`, no third-party
geometry), after the twisted sweeps of brep-conformance 3.0.1
`constructions/sweep-heavily-twisted`: a straight tube of radius 1 and length 10 along +z, capped
by two planes. Its side is one rational B-spline face, an exact circle round v (closed,
clockwise seen from +z, so S_u × S_v points out) and a clamped uniform cubic with 40 spans along
u, bounded by its two rim circles and a seam edge walked out along v = 0 and back along v = 1.
The seam edge is the surface's v = 0 row with its inner control points nudged ±1e-11 mm round
the tube, alternately, as a sweep's separately fitted seam curve strays from the iso-line.
Volume 10π = 31.41592653589793, area 22π = 69.11503837897544.

## Cylinder sliver (#670)

`cylinder_sliver.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`booleans/tolerance/crossing-cylinders-overlapping-by-a-hair`, file
`crossing-near-tangent-3fa5af7a9fbb45fe.289c92b260eec16d.step`, written by springrep, unchanged
(SHA-256 `fd35ede1fca93f51126e08e8b9df829c2b365812a17d27c0c508ca103bf82a96`): the lens where two
perpendicular cylinders (radii 5.343465483890151 and 5.142610477007706, axes
10.486043828802815 apart) overlap by about 3.2e-5 mm. Its two faces share one closed B-spline
edge, each with its own pcurve; the two lifts lie about 1e-11 mm apart.

The exact values in `a_cylinder_sliver_is_its_exact_lens` are the lens of the two cylinders as
written, computed with mpmath at 50 digits (closed-form inner integrals, tanh-sinh outer) by the
independent #670 checker (`compute_lib.cyl_mp` and `assemble`), for the file as written and for
the copy whose CARTESIAN_POINTs are moved by (−40, 25, 7) and written back as shortest
round-trip decimals, as the test does. Volumes 1.7003197999544108e-8 and 1.7003198001660769e-8
(the translated copy's coordinates round differently).

## Tiny caps beside a collapsed side (#643, #644)

`lemon_tip.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`booleans/lemon-and-apple`, file `lemons-and-apples-da3ba929a2cc7544.b653a296929b0df1.step`,
written by springrep, unchanged (SHA-256
`169e60c2f89d7667fb7db0661eddeef95919aa0b2700e348a67c6ca681c88229`): a lemon's arc (a circle of
radius 5) revolved as a B-spline surface and cut by a plane beside its pole, leaving a cap whose
rim has radius 0.0133, bounded by its seam used both ways and the rim circle (cap area
6.9447e-4 by `Part::face_moments`). `paraboloid_tip.step` (#599, above) is the same shape on a
paraboloid.

## Spheroid cap with a filleted rim (#647)

`spheroid_cap_rim.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`fillets/turned-rim-on-a-sphere-spheroid-or-torus`, file
`fillet-spheroid-cap-rim-93d82ce2bac75c52.5ec5136dd98b0c7e.step`, written by springrep, unchanged
(SHA-256 `bf21c939193a134f3cabafdd2671bc8148d34934166b04814c479af941cdaa75`): a spheroid (an
ellipse of semi-axes 3 and 2 revolved as a B-spline surface) cut by a plane, its rim filleted
with a torus. The spheroid face's one loop runs from its pole down its seam, round the fillet's
rim and back up the seam (face 0 area 11.804 by `Part::face_moments`).

## Seam beside a collapsed side (#645)

`tangent_to_axis_seam_crack.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`constructions/revolve-tangent-to-axis`, file
`tangent-to-axis-7bca68f69e2ebafe.cb61bebd20ce6106.step`, written by springrep, unchanged
(SHA-256 `49e4c5e0058ce6b8ba317841bec816f74ef37e0e56f0e48bf5e47b8426f84241`): a profile
touching the axis, revolved as B-spline surfaces; faces 2 and 3 (area 22.4253 each by
`Part::face_moments`) each run along a seam to a side collapsed to a point.

## Small quarter ball (#686)

`quarter_sphere_small.step` is an original synthetic fixture under Apache-2.0, built by
`quarter_sphere_small.py` (build123d 0.11.0, OCCT 7.9 STEP export): a ball of radius 0.5 less
the half-spaces x < 0 and y < 0. Its sphere face (area π/4 = 0.7853981634) is bounded by two
half-meridian edges running from pole to pole, each shared with a plane face (half-discs of
area π/8 = 0.3926990817).

## 270° spheroid (#689)

`spheroid_270.step` is an original synthetic fixture under Apache-2.0, built by
`spheroid_270.py` (build123d 0.11.1, OCCT 7.9 STEP export): half an ellipse of semi-axes 0.5
across the z axis and 1 along it, revolved 270° about z. Its curved face (area 4.0272066240 by
`Part::face_moments` and the prolate spheroid's closed form × 3/4) lies on a surface of
revolution of the whole ellipse and runs from pole to pole between two meridian edges, each
shared with a plane face (half-ellipses of area π/4 = 0.7853981634).

## Slab under a B-spline top with a repeated control row (#717)

`slab_top_still_row.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`step/read-each-kind-of-spline-surface`, file
`fixture-slab-top-still-row-733b4aff4f0289b6.1792a23d36a0bb68.step`, written by springrep,
unchanged (SHA-256 `fc2f1977f9dac2b8b82c9a146c954bb5ed618812e79e59d8653b867433a5eb92`): a
20 × 20 slab whose top is a degree (2, 1) B-spline face over its whole domain, its first two
control rows equal, so x = 20u² up to u = 0.5 along each row. The top is flat, its normal
(−2, −1, 20): its area is 20√405 = 402.4922359…, and the slab's volume 2600. Its edges along x
are straight lines, and their parameter curves run as √x.

## Sphere cut through its pole (#635)

`sphere_cut_through_pole.step` is brep-conformance 3.0.1 (MIT/Apache-2.0, synthetic) case
`booleans/degenerate/sphere-cut-beside-or-through-a-pole`, file
`sphere-pole-cuts-5aab06beb325a672.e27c39020ee2dc7f.step`, written by springrep, unchanged
(SHA-256 `9e7de6170190a5f0f3afbae206401e4912fbf02e9855e97a60909d21624a9a32`): a ball of radius
10 cut by a plane 7.071 from its centre whose circle (radius 7.071) runs through the sphere's
pole, where its one vertex lies. Face 0 is the spherical cap, face 1 the plane disc.

## Spherical cap with a seam (#735)

`mesh_spherical_cap.step` is copied unchanged from specify-core's test parts,
`tests/fixtures/parts/mesh_spherical_cap.step` (build123d, Open CASCADE 8.0 STEP export): a
spherical cap of radius 60 mm (centre (0, 0, −54), rim radius 36 mm at z = −6 to the pole at z = 6,
area 1440π = 4523.89342117) closed by a seam meridian edge used twice in face 0's loop, and its
planar base disc (face 1, area 1296π = 4071.50407905).

## Closed spline skins and shared shell edges (#786)

These eight STEP files are original Apache-2.0 fixtures. Regenerate each with
`python3 NAME.py NAME.step` here. The scripts use only the standard library and the
helpers beside them in `void_step.py` and `spheroid_wall.py`.

Each spheroid has a single pole-to-pole seam used in both directions. The oblate
and prolate radii (equatorial, polar) are (6, 3) and (3, 6) mm. The cavity profile
interpolates the meridian moved 1 mm inward along its unit normals. The tests use
the closed forms for the parallel body.

- `revolved_oblate_wall.step` and `revolved_prolate_wall.step` revolve spline profiles.
  An `ORIENTED_CLOSED_SHELL` with orientation false reverses the cavity.
- `spline_oblate_wall.step` and `spline_prolate_wall.step` use rational B-spline
  surfaces with two pcurves per seam. The cavity face itself is reversed.
- `grown_box_void.step` lists the eight spherical corners of a 20 mm cube grown by
  1 mm with the oblate cavity. Shared edges uniquely attach them to the outside.

The three refusal cases use concentric capped cylinders of radius 4 mm and length
24 mm outside, radius 1 mm and length 6 mm inside. Each has two edge-connected components.

- `void_split_outer.step` puts a cavity lid in the declared outer shell.
- `void_repeat_rim.step` puts the outer base in the void and runs its circular edge
  in the same direction on the base and wall.
- `void_two_shared.step` puts one outer lid in each of two declared voids.

## Void shells and lenient records (#789)

The files in `q789/` are copied unchanged from
[bmander/brep-bench](https://github.com/bmander/brep-bench), whose harness, cases and
implementations are MIT OR Apache-2.0 at the user's option. Each is the brep-bench case of the same
name, as written by the named writer:

| File | brep-bench case | Writer |
|---|---|---|
| `box-hollowed.step` | `shell/box-hollowed` | kentron adapter (MIT) |
| `cube-spun-on-its-diagonal-inside-a-block.step` | `swept/cube-spun-on-its-diagonal-inside-a-block` | kentron adapter (MIT) |
| `drum-leaning-across-a-turn.step` | `swept/drum-leaning-across-a-turn` | kentron adapter (MIT) |
| `nested-shells.step` | `boolean/nested-shells` | kentron adapter (MIT) |
| `post-up-to-dome.step` | `feature/post-up-to-dome` | kentron adapter (MIT) |
| `sphere-hollowed.step` | `shell/sphere-hollowed` | kentron adapter (MIT) |
| `sphere-skin.step` | `thicken/sphere-skin` | kentron adapter (MIT) |
| `torus-hollowed.step` | `shell/torus-hollowed` | kentron adapter (MIT) |
| `ctc-03-metric-enclosure.step` | `integration/ctc-03-metric-enclosure` | the case's reference file: a metric re-authoring of NIST PMI Complex Test Case 3, reconstructed in Firmament by Aetheris (brep-bench, MIT OR Apache-2.0). NIST's own CTC-03 file is not included. |

`plain-void-assembly.step` is the #789 review case `mixed3_int.step` with trailing blanks removed.
It combines `q789/box-hollowed.step` with the repository's `tests/fixtures/prismatic_translated.step`,
offsetting the assembly ids by 100000 and writing the translation at #100016 as integers.

## STEP offset surfaces (#788)

The six `offset/*.step` files are original fixtures under Apache-2.0. Each was
generated by the Python script beside it (`python NAME.py NAME.step`). Five use
build123d 0.11.1 with OCCT 7.9, with trailing whitespace stripped from the exports.
OCCT can reorder faces and renumber entities on export. Check the face indices
and the edits to the STEP text in `tests/offset.rs` when regenerating them.

- `elliptic-cylinder-grown.step` has a 1 mm outward `OFFSET_SURFACE` on a
  `SURFACE_OF_LINEAR_EXTRUSION` of a 5 × 3 semi-axis ellipse. The fitted rims
  leave a gap, so only the wall area is checked numerically.
- `flat-elliptic-cylinder-grown.step` repeats that gap with semi-axes 10 and 2.
  The outward offset stays regular beyond the minimum curvature radius of 0.4 mm.
- `elliptic-cylinder-shrunk.step` offsets the 5 × 3 ellipse inward by 1 mm.
  The seamed wall meets two plane caps. The tests also tilt the upper rim and
  increase the offset to and beyond the first cusp at 1.8 mm.
- `parabolic-trough.step` thickens a quadratic-by-linear B-spline sheet by 1 mm
  on its concave side. One test repeats the first control row of the offset
  basis to make the normal undefined along an edge.
- `kentron-parabolic-trough.step` is a standard-library reconstruction of the
  same sheet with cubic 3D rims and no pcurves. The rims miss the offset by
  more than the stated uncertainty. The face still has its exact area, but
  the reader must refuse the solid's mass and inertia.
- `l-tray-with-a-rounded-floor.step` has five inward offsets of
  `SURFACE_OF_REVOLUTION` faces with B-spline meridians where the rounded
  floor meets the convex corners.

## Tilted intersection of perpendicular cylinders (#779)

`cylinder_intersection.step` is a synthetic part created for this repository (Apache-2.0)
with Open CASCADE 7.9. Intersect two length-12 cylinders centred at the origin, radius 2
along Z and radius 1.5 along X. Rotate the unit direction of (1, b, 1) onto Z, where
b = y₀ (1/√(4 − y₀²) + 1/√(2.25 − y₀²)) and y₀ = 0.643. The highest point is then
inside a B-spline trim at the original y = y₀. For a shallow cut above rotated height H,
the original constant-y sections are right triangles with legs equal to the positive part
of √(4 − y²) + √(2.25 − y²) + by − H√(2 + b²). The test reference integrates half the
square of that length from −1.5 to 1.5.

## Common volumes of curved parts (#779)

These synthetic parts were made with build123d and exported to STEP by Open CASCADE 7.9.
Lengths are in mm. The references below are common volumes in mm³ for the tests in
`src/volume.rs`.

`domed_box.step` starts with B = [−1, 1]² × [−3, 2]. Fuse B intersected with a ball of
radius 2 at the origin and B intersected with [−5, 5]² × [−10, 0].
`a_dome_can_continue_below_the_ball` uses 18.8721497126, the integral of
2.9 + min(1.95, √(4 − x² − y²)) over [−1, 1]².

Each cross fuses two cylinders, length 10 and centred at the origin unless stated
otherwise. The first has radius 1 along X. Rotations of the second are about Y from Z.
The slab references integrate the union of the two rectangular sections at fixed y,
clipped to the probe's XZ rectangle.

`equal_cross.step` has a second unit cylinder along Z. For the square [−5, 5]²,
`thin_slabs_through_equal_barrels` uses F(hi) − F(lo) on [−0.001, 0.001], [0, 0.001]
and [−5e−7, 5e−7], where F(y) = 20(asin y + y√(1 − y²)) − 4(y − y³/3).

`oblique_cross.step` rotates the second unit cylinder by 90° − 89.9°.
`thin_slabs_through_oblique_barrels` uses [−3, 3]² and the same endpoint difference on
[−5e−5, 5e−5], [0, 1e−4] and [1 − 3e−6, 1], now with c = cos(0.1°) and
F(y) = (6 + 6/c)(asin y + y√(1 − y²)) − 4(y − y³/3)/c.

`offset_cross.step` translates the radius-0.8 Z cylinder by 0.5 along Y before fusion.
`a_narrow_box_through_offset_barrels` uses 1.2031657691822553, the integral from 0.3
to 0.6 of 1.7h + 2.4w − hw, with h = 2√(1 − y²) and w = 2√(0.64 − (y − 0.5)²).

`unequal_cross.step` rotates the radius-0.7 cylinder by 60°.
`unequal_barrels_have_straight_sides_in_a_common_normal_slice` uses 4.815377158882874
from independent polygon clipping and mpmath integration over [−0.15, 0.15] in y
with XZ square [−3, 3]².

`rotated_cross.step` rotates the second unit cylinder by 60° before fusion.
`rotated_slab.step` is the box [−3, 3] × [0, 1e−6] × [−3, 3]. Apply build123d
`Rotation(13, -29, 41)` to each solid separately. In both roles,
`a_rotated_slab_keeps_its_projected_thickness` uses 1.816580753730735e−5 from the
same clipped polygon integral before the common rotation.

`miter_cross.step` fuses two length-8 unit cylinders, the second along
(cos 89.9°, 0, sin 89.9°). Clean the union, then split it and keep the side
(x − 0.3) cos 45° + 0.2y + z sin 45° ≤ 0.
`a_miter_cut_through_a_cross_keeps_the_end_disk_tip` uses 0.16301630321160332 from
independent integration of the sections clipped by this plane and [−4, 4]² in XZ
for 0.95 ≤ y ≤ 1.

`short_curved_chords_keep_their_relative_volume` uses both of the following in both roles.
`pointed_cone.step` is a cone along +Z with base radius 1000 at z = 0 and height 2000.
For the tip above z = 1999.99999 the reference is πt²(1000/t − 1999.99999)³/3,
where t = tan(0.463647609001) uses the STEP semi-angle in radians.

`chip_ring.step` is `Torus(0.003, 0.001)` at the origin with build123d
`Rotation(-80.99817077895966, 142.9177644874913, -106.54525873829195)`.
For the ball of radius 0.0006159787654459 centred at
(0.0006441933633608, 0.0005794083188243, 0.004450209043011), the reference
1.9863612464155267e−17 comes from 50-digit mpmath integration normal to the parsed
torus axis, subtracting the inner circular lens area from the outer one at each height.

## Folded B-spline faces (#791)

Both STEP fixtures are gzip-compressed Open CASCADE 8.0 builds of the
[bmander/brep-bench](https://github.com/bmander/brep-bench) cases at
`d75971ae`. The case definitions supply the reference integrals.

- `folded-patch-notched-at-its-rim.step.gz` from `bmander/brep-bench`, case `nurbs/folded-patch-notched-at-its-rim`, MIT OR Apache-2.0.
- `patch-over-a-near-layer-pierced.step.gz` from `bmander/brep-bench`, case `nurbs/patch-over-a-near-layer-pierced`, MIT OR Apache-2.0.

## Full turns of conics (#787)

All 13 STEP files in `revolved/` are original Quiddity fixtures under Apache-2.0.
Each is generated from dimensions by the script beside it. Run `python NAME.py NAME.step`
in the corresponding directory. The generators take no input files.

* `occt/` uses build123d 0.11.1 and OCCT 7.9. Each `SURFACE_OF_REVOLUTION`
  has a `SEAM_CURVE` with pcurves at 0 and 2π. The parabola parameter is a length.
* `spatial/` uses only the Python standard library and the adjacent `brep.py`.
  Each face of revolution uses one 3D meridian edge in both directions and a
  circular edge at each non-pole end, without pcurves. The seam and swept
  conic are separate entities so their agreement can be tested.

Both directories cover the following six solids. Dimensions are in millimetres.

| Script and STEP stem | Construct |
| --- | --- |
| `waist` | Hyperbola about its conjugate axis, two rims at z = ±6 and a waist of radius 4. |
| `cap` | Hyperbola about its transverse axis, one pole at z = 3 and a disk at z = 6. |
| `bowl` | Parabola r² = 8z from its pole to a circular rim of radius 8. |
| `cup` | Parabola r² = 10z sharing a planar annulus with a radius-5 hemisphere. |
| `tip` | Parabola r² = 8z cut at z = 0.0001. The OCCT spline rim has a full-turn pcurve at constant v = √0.0008. |
| `block` | Parabolic band on a square block, with no pole. The OCCT lower rim is a spline at v = √80 and the upper rim is a circle of radius 10. |

`spatial/oblate` revolves an ellipse with semi-axes 6 and 3 about its short axis.
The pole-to-pole seam is the entire boundary. `revolved_conics.rs` also changes
just the seam's equatorial radius to 7 to test refusal despite matching poles.

## Spline rims across narrow knot bands

`chamfer_sweep_caps.step.gz` is brep-conformance 3.1.0 (MIT/Apache-2.0, synthetic) case
`chamfers/loft-and-sweep-caps`, file
`chamfer-sweep-path-caps-0ab92278b69f219f.600c55fd95ec2d31.step`, written by springrep 2.3.0,
unchanged before compression (SHA-256 `e54c41c43f6dc02d362ff34ab9185565413e5340b5ca52227d47448bb838b4c6`).

`chamfer_repeated_knot.step.gz` is brep-conformance 3.1.0 (MIT/Apache-2.0, synthetic) case
`chamfers/across-a-repeated-knot`, file
`chamfer-across-a-repeated-knot-891ffde71817d1a3.25bda5a1cace487a.step`, written by springrep 2.3.0,
unchanged before compression (SHA-256 `8d4ef8211cfaf1729dc0c37fd4fba6943ccf10657c95036673a441ee1ce86739`).

`fillet_repeated_knot.step.gz` is brep-conformance 3.1.0 (MIT/Apache-2.0, synthetic) case
`fillets/across-a-repeated-knot`, file
`fillet-across-a-repeated-knot-0d4415b821c9336f.17d64fb8275be87b.step`, written by springrep 2.3.0,
unchanged before compression (SHA-256 `1401ca9532394ab1778fda8005ccdd5bf0219355027c009f7a71181800580d4f`).

## Swept faces (#790)

These gzip-compressed STEP files come from
[bmander/brep-bench](https://github.com/bmander/brep-bench) (MIT OR Apache-2.0).

- `coin-turned-about-a-line-through-its-rim.step.gz` is the step-next.BREP export of `swept/coin-turned-about-a-line-through-its-rim`.
- `round-cornered-pipe.step.gz` is the Open CASCADE 8.0 export of `sweep/round-cornered-pipe`.
- `pin-swung-through-ring-sector.step.gz` is `swept/pin-swung-through-ring-sector` at brep-bench 53325bee, written by Open CASCADE 8.0.

## brep-bench spline trims

The following STEP files are unchanged before compression.

- `nb-tee.step.gz` — bmander/brep-bench 53325bee (MIT OR Apache-2.0), `fillet/tee-of-two-cylinders`, next.BREP.
- `nb-bull-nose.step.gz` — bmander/brep-bench 53325bee (MIT OR Apache-2.0), `swept/bull-nose-carried-along-a-spline`, next.BREP.
- `oc-vane.step.gz` — bmander/brep-bench 53325bee (MIT OR Apache-2.0), `fillet/vane-on-a-spherical-crown`, Open CASCADE 8.0.
- `sr-lens.step.gz` — bmander/brep-bench 53325bee (MIT OR Apache-2.0), `nurbs/lens-of-two-nurbs-balls`, springrep 2.5.0.
- `oc-meissner-corner.step.gz` — bmander/brep-bench 53325bee (MIT OR Apache-2.0), `boolean/meissner-body-round-a-corner`, written by Open CASCADE.
- `oc-meissner-face.step.gz` — bmander/brep-bench 53325bee (MIT OR Apache-2.0), `boolean/meissner-body-round-a-face`, written by Open CASCADE.
- `ke-ball-swung.step.gz` — bmander/brep-bench 53325bee (MIT OR Apache-2.0), `swept/ball-swung-across-its-own-center-line`, written by kentron.

## Lemon sectors with poles inside knot spans

`lemon_sector_230.step` and `lemon_sector_230_cut.step` are original Quiddity fixtures under
Apache-2.0, written from dimensions by a standard-library Python script. A whole CIRCLE of
radius 5 with its centre 3 from the axis is revolved by SURFACE_OF_REVOLUTION; the face is its
inner arc over 230 degrees, from z = -4 to the pole at z = 4 or to a plane at z = 2. The
circle's reference direction is turned 200 degrees from the lower pole.

`lemon-rims-from-tips.step` is an original synthetic fixture under Apache-2.0, written from
dimensions by a standard-library Python script. A square sheet runs from a tip of half-width
1e-10 to half-width 1 and back over a height of 2, on one degree-1 spline patch closed in v.
Both rims start at a tip and swing out over the walls; the seam between them is one edge with
two parameter curves.

`hollow-spike-with-an-open-tip.step` is an original synthetic fixture under Apache-2.0, written
from dimensions by a Python script. A square spike of half-width 3 and height 60 has a wall 0.01
thick. Its outer face stops at a half-width of 0.0012, so its tip is open by 0.0096 mm around,
within the file's uncertainty; the inner face ends in an exact apex.

Made for this repository, by the scripts of the review of #815:

- `dome_hole_reversed.step.gz`, `vase_side_loop_reversed.step.gz` — build123d solids written by Open CASCADE 7.8, one face bound's flag turned.
- `hairpin_fin_senses_turned.step.gz` — a 50 mm cube with a fin 0.02 mm thick, every face's sense turned.
- `thin_fin_moments_lose_a_strip.step.gz`, `thin_fold_quarter_turn.step.gz`, `tube_rims_miss_closing.step.gz`, `thin_hairpin_far_away.step.gz` — a fin 0.02 mm thick on a trimmed skin, a quarter turn of a fold 0.01 mm wide, a tube whose surface misses closing by 1e-8 mm, and a hairpin 0.03 mm thick, 400 mm from the origin. Made for these tests.
- `thin_fold_five_flats.step`, `thin_skin_smooth_bends.step`, `thin_hairpin_in_one_span.step` — a closed skin of five flat pieces 0.011 mm apart, a smooth one 0.9 mm thick and a hairpin 0.6 mm thick of one knot span, each between two flat caps whose edges run beside the skin's own. Written from random dimensions by a Python script.

## Conic prisms and a ball with no edges

`tests/conic_prisms.rs` works their volumes out by hand.

- `parabola_prism_slanted.step`, `parabola_prism_oblique.step`, `hyperbola_prism_slanted.step` — segments of a parabola and a hyperbola, extruded with Open CASCADE. Two are cut off on a slant, and one is extruded at an angle.
- `ball_between_two_points.step` — a ball of radius 4 written by hand, its one face bounded by a `VERTEX_LOOP` at each pole.

## Probes beside curved faces whose turning points are not known

`spline_dome_block.step`, `spline_round_bar.step`, `hexagon_socket_straight.step` and
`hexagon_socket_turned.step` are original Quiddity fixtures under Apache-2.0, written from
dimensions by a standard-library Python script. The dome is a 40 x 20 mm block under one
biquadratic B-spline face, z = 10 + 1e-4 x (40 - x) y (20 - y). The bar has radius 15 and height
40; its round side is one rational B-spline surface, closed in u. The socket parts have a collar of
radius 12 with a 2 mm rounded rim, and on it a chamfered head of radius 6 with a hexagon socket, 6 mm
across corners and 8 mm deep: in line with the collar, or turned 7 degrees from it, that part then
turned and moved about 2 m from the origin.

`spline_spike_block.step`, `two_humps_one_cut_open.step`, `dome_with_opening.step`,
`arch_with_pocket.step` and `leaning_lead_in_socket.step` come from the same script and licence.
They are 40 x 20 mm blocks under one B-spline face: with a spike 0.6 mm wide; with two equal humps,
the first cut open by a 7 x 8 mm opening right through; under the same dome with a 14 x 5 mm opening
through it; and under z = 10 + 0.01 x (40 - x) with a 12 x 6 mm pocket down to z = 5. The last is a
head of radius 10 with a hexagon socket, 8 mm across corners, whose conical lead-in leans by one
degree.

`spline_halves_bar.step` is the same bar with its side in two B-spline faces, neither surface closed.
`arch_rim_off_the_face.step` is the block with the 12 x 6 mm pocket, the pocket's rim lying up to
0.00999 mm above the curved face; `arch_lip_in_the_mouth.step` has instead a lip 0.005 mm wide along
one side of the pocket from z = 8 up. Both declare an uncertainty of 0.01 mm.
`arch_face_off_its_edges_8.step` and `arch_face_off_its_edges_2.step` have a 14 x 8 mm opening right
through instead, and their curved face lies 0.008 and 0.002 mm above its own edges.

`pin_across_post_1_a.step`, `pin_across_post_1_b.step`, `pin_across_post_2_a.step` and
`pin_across_post_2_b.step`: original STEP fixtures under Apache-2.0, written by a script for #861.
In each pair a box overlaps a plate, and a pin of the one solid crosses a post of the other
elsewhere. The volumes they share, 44.657322 and 0.1242387 mm³, were found by integration outside
the library.

`mitred_tubes_overlapping.step.gz`: original STEP fixture under Apache-2.0, written by a script for #954.
Two rectangular tubes with rounded corners are mitred and overlap at the corner. The volume they share,
472.599284 mm³, was found by integration outside the library.

`ball_bored_askew.step`, `bar_into_the_bored_ball.step`: original STEP fixtures under Apache-2.0, written by
scripts for #954 (the bar with Open CASCADE). A ball of radius 10 mm with a bore of radius 1.8 mm,
written with two circles and no seam, and a bar that reaches into it. They share about 46.6 mm³.

`wire_grid_dipping_into_a_frame.step.gz`: an original STEP fixture under Apache-2.0, written by a script
with Open CASCADE for #954. Seven crossed wires of radius 1.5 mm, one body, dip 0.1 mm into a flat frame
2 mm thick. They share 15.181944383824 mm³: a circle segment 0.1 mm high along 210 mm in all.

`touching/`: original STEP fixtures under Apache-2.0, made by a script with Open CASCADE for #954. Each
has two solids that touch in many places and share nothing: an equal pipe tee in a block shaped
round it, a tab with shoulders in a slot with round ends, and a block that fills another's cavity.
In `wire_under_a_face.step.gz` a wire 0.0008 mm thick lies just under the top of a block, inside it.
In `thin_rod_under_a_face.step.gz` it is a rod 0.003 mm thick.
The rod of `rod_with_round_cut_ends.step.gz`, of radius 5 mm, lies 2e-5 mm deep in a block; its ends are
cut round, and no sample point of its edges lies as low.
In `small_tee.step.gz` and `split_rod.step.gz`, a rod on a block with its side split into three faces, two
small solids only touch. For the tee, turned out of the axes, that can't be shown.
The rods of `crossed_rods.step.gz`, of radius 5 and 3 mm at a right angle, are 1e-5 mm into each other.
In `chamfered_nut_on_a_rod.step.gz` a rod with a round head fills the bore of a hexagon nut whose corners
and bore are cut by cones. In `grooved_ring_clear_of_a_plate.step.gz` a ring of radius 16.8 mm with a round
groove stands in the middle of a plate's hole of radius 26 mm. Neither pair shares anything.
In `tube_cut_to_a_rounded_bar.step.gz` a tube of radius 11 mm with a wall of 3 mm stands on a bar 31 mm wide
whose edges are rounded with 5.5 mm; its end is cut to the bar's shape, rounds and all. They share nothing.
In `pin_beside_a_round.step.gz` a pin of radius 0.4 mm stands over the round and beside a bar 3 x 1 x 0.5 mm whose
edges are rounded with 0.02 mm. Its near side is at the line where the round runs out of the top.

`second_meeting/`: pairs of original STEP fixtures under Apache-2.0, written by scripts for #861. The
two solids cross at one place and meet slightly at another. In the `cylinders` pairs a box has two
pins; `cone` and `ball` have such a face near the crossing, `ball_elsewhere` has its ball away from
it.

`sharp_cone.step` and `leaning_ball.step`: original STEP fixtures under Apache-2.0, made by a script
from the dimensions in #982, the cone with Open CASCADE: a cone that ends in a point and a whole ball,
both leaning. `quarter_ball.step`: an original STEP fixture under
Apache-2.0, made by a script with Open CASCADE for #982: a quarter of a ball of radius 10.7148 mm,
cut along two meridians.

`ball_cut_beside_its_pole.step.gz`, `ball_piece_beside_its_pole.step.gz` and
`ball_cut_through_its_pole.step.gz`: original STEP fixtures under Apache-2.0, made by a script with
Open CASCADE for #982: balls of radius 3 and 25 mm cut by a plane 0.01 and 0.001 mm beside the axis,
and by one that leans 20 degrees and goes through the pole. `ball_beside_rod.step.gz` (#981) is
brep-conformance 3.1.0 (MIT/Apache-2.0, synthetic) case `booleans/overlap/ball-and-rod-off-axis`, file
`ball-beside-rod-aac6c3c7be12ce8f.e51f413aca185837.step`, unchanged but compressed: what a ball of
radius 2 and a cylinder of radius 3 mm share, whose wall passes 0.000001 mm beside both poles.
`cone_cut_below_its_tip.step.gz`: an original STEP fixture under Apache-2.0, made by a script with
Open CASCADE for #982: a cone cut off 0.0001 mm below its tip.
`ball_with_a_flat_five_decimals.step`: an original STEP fixture under Apache-2.0, made by a script with
Open CASCADE for #982: a ball of radius 10 mm with a flat, its numbers rounded to 5 decimals, so that
its seam ends a little beside the poles. `half_ball_two_decimals.step`,
`tiny_ball_with_a_bore_one_decimal.step.gz` and `tiny_ball_with_a_bore_one_decimal_2.step.gz` are from
the same script: half a ball of radius 3.06 mm, points and directions at 2 decimals, and two balls of
radius 0.05 mm with a bore, points at 1 decimal, where an edge has collapsed onto the centre.

`closed_tube.step` and `turned_bulb.step`: original STEP fixtures under Apache-2.0, made by a script
with Open CASCADE for #994: a loft through three closed splines, about 20 mm across, and a spline
turned round an axis it doesn't meet, about 25 mm high.

`knob_across.step`, `knob_with_a_seam.step`, `flat_across.step` and `ball_on_two_stems.step`: original
STEP fixtures under Apache-2.0, made by a script with Open CASCADE for #999: a ball of radius 5 mm with
a stem of radius 2 mm, with a flat 3 mm below its centre, and with a stem on either side. The ball's
axis lies across the stem or flat. Only the one with a seam has an edge from pole to pole. `dome_beside_a_pole.step`
is such a ball cut off 0.09 mm above its centre: the rim passes a degree beside the ball's poles.

`bead_of_circles.step`, `flat_of_a_circle.step` and `half_ball_of_a_circle.step`: original STEP
fixtures under Apache-2.0, written by a script for #933: a ball of radius 5 mm with a bore of radius
2 mm, with a flat 3 mm above its centre, and half of it. The ball's face is bounded by circles alone,
and its axis lies across the bore or flat. `flat_and_bore.step`, made by a script with Open CASCADE,
has that flat and bore together, and a point at one pole of the ball instead of an edge between them.
`half_a_ball_between_flats.step` lies between two flats 2.5 mm above and below the centre, which leave
exactly half the ball's surface. `ball_with_a_pit.step`, made by a script with Open CASCADE, has a
rounded pit, a turned spline, from the top to 0.5 mm above the centre, and a flat 3 mm below it.
`turned_tip.step`, `turned_tip_six_decimals.step`, `turned_lens_six_decimals.step`,
`turned_lobe_six_decimals.step` and `drilled_lens.step.gz`: original STEP fixtures under Apache-2.0,
made by scripts for #983, the last one with Open CASCADE. Their profile runs from its axis back to it.
The tips are cones with a rounded end whose arc is centred 0.00001 mm off the axis; the
lens is that arc alone; the lobe is one of the two parts of a profile that touches its axis in between;
the drilled lens has a hole through its seam. `bored_ball_six_decimals.step` is a ball of 100 mm with a
bore of 0.46 mm along its axis. `ball_with_a_tiny_flat.step` is a ball of 0.1 mm with a flat of 0.0043 mm at its pole.
`dropper_with_a_slim_tube.step` is a bulb of 1,200 mm with a long slim tube, `window_bridged_to_a_rim.step.gz` a
turned face of two lobes, one edge of which joins a window to the rim and is used both ways.
`lip_past_a_neck.step` is a profile that turns back at a neck of 0.006 mm and ends in a lip just past it.
`slit_short_of_a_neck.step.gz` and `window_on_a_neck.step` are faces of two lobes with a rim in the lower
one and no seam: an edge runs into the first and back to within 0.01 mm of the neck, and the second has a
window with a piece of the neck's ring for an edge.
`two_lobes_in_three_decimals.step` is a whole face of two lobes and its seam, 0.2 mm in size, written with three decimals.
`upper_lobe_of_two.step` and `upper_two_of_four_lobes.step` are turned faces of some of their profile's
lobes, with their seam, and `seam_wound_round_a_tiny_shell.step.gz` is a whole one of 0.05 mm whose seam winds round it,
`seam_wound_in_three_decimals.step.gz` another of 0.2 mm.
`horn_of_two_lobes_cut_at_its_neck.step` is a bent horn, `needle_with_a_waist_cut_there.step` a needle of radius 0.03 mm with a
waist of 0.004; the seam of each is cut short at the narrow place. In `lobe_with_half_its_seam_off_the_surface.step` and
`lobe_with_a_hidden_piece_of_seam.step` the seam is in two edges, and one of them lies off the surface. All four are solids made
with Open CASCADE whose seam was edited by hand.

`mesh_folds/`: two synthetic bodies made with Open CASCADE for #983, squeezed differently along x, y and z (so that
their faces are splines) and turned out of the axes. Meshed coarsely, 3 rad between normals, both have triangles that
fold over. `turned_profile_squeezed` is a curved profile turned about z, `torus_squeezed` a torus. In the first a swap
without regard to sides that are there already makes doubled triangles at 0.02 of the diagonal. The second has folds
left after the swaps at 0.04 and stays refused.
